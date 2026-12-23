// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The passes over a finished world that add its bloom, fade it around a
//! vignette and grade it.

use crate::{DEPTH_FORMAT, OUTPUT_FORMAT};
use std::{borrow::Cow, collections::HashMap};
use tilewright_render_resources::{
    BLOOM_BLOCK, BloomKernel, GradeMatrix, MAXIMUM_BLOOM_REACH, VignetteKernel,
};
use tilewright_scene::{Bloom, SceneBundle};

const BLOCK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Uint;
/// Where the grade starts in the kernel in `finish.wgsl`: after four values and
/// the weights, four at a time.
const GRADE_WORD: usize = 4 + (MAXIMUM_BLOOM_REACH + 1).next_multiple_of(4);
/// Where the vignette starts, after the grade.
const VIGNETTE_WORD: usize = GRADE_WORD + 12;
const KERNEL_WORDS: usize = VIGNETTE_WORD + 20;
/// The bloom of a scene that has none.
const DARK: Bloom = Bloom {
    threshold: 1.0,
    strength: 0.0,
    radius: 0.0,
};

/// What bloom, vignettes and grading keep between frames; made when a scene
/// first asks for one of them.
pub(crate) struct FinishPasses {
    shader: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    bright: wgpu::RenderPipeline,
    across: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    /// The last pass, per format and channels it writes.
    screen: HashMap<(wgpu::TextureFormat, wgpu::ColorWrites), wgpu::RenderPipeline>,
    kernel: wgpu::Buffer,
    targets: Option<Targets>,
}

struct Targets {
    size: wgpu::Extent3d,
    world: wgpu::TextureView,
    /// The blocks, and the blur across them.
    blocks: [wgpu::TextureView; 2],
    /// The world with each of `blocks`.
    bindings: [wgpu::BindGroup; 2],
}

/// What one frame's bloom, vignette and grade draw with.
pub(crate) struct FinishFrame {
    /// Where the world is drawn, in [`OUTPUT_FORMAT`].
    pub(crate) world: wgpu::TextureView,
    blocks: [wgpu::TextureView; 2],
    bindings: [wgpu::BindGroup; 2],
    bright: wgpu::RenderPipeline,
    across: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    screen: wgpu::RenderPipeline,
    /// Whether any light spreads.
    spreads: bool,
    /// Bytes of targets allocated for this frame.
    pub(crate) allocated: u64,
}

impl FinishPasses {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Tilewright finish shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("finish.wgsl"))),
        });
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Tilewright finish layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(1, wgpu::TextureSampleType::Float { filterable: false }),
                texture(2, wgpu::TextureSampleType::Uint),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Tilewright finish pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry| {
            create_pipeline(
                device,
                &shader,
                &pipeline_layout,
                entry,
                BLOCK_FORMAT,
                wgpu::ColorWrites::ALL,
                None,
            )
        };
        Self {
            bright: pipeline("bright"),
            across: pipeline("blur_across"),
            down: pipeline("blur_down"),
            screen: HashMap::new(),
            kernel: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Tilewright finish kernel"),
                size: (KERNEL_WORDS * 4) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            targets: None,
            shader,
            layout,
            pipeline_layout,
        }
    }

    /// Prepares a frame of `scene` and `size` that ends in a target of `format`.
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scene: &SceneBundle,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
    ) -> FinishFrame {
        let kernel = BloomKernel::new(&scene.bloom().unwrap_or(DARK));
        let mut words = [0_u32; KERNEL_WORDS];
        words[..3].copy_from_slice(&[kernel.threshold, kernel.strength, kernel.reach]);
        words[4..4 + kernel.weights.len()].copy_from_slice(&kernel.weights);
        let grade = GradeMatrix::new(&scene.grade().unwrap_or_default());
        let rows = grade.rows.as_flattened();
        words[GRADE_WORD..VIGNETTE_WORD].copy_from_slice(bytemuck::cast_slice(rows));
        if let Some(vignette) = scene.vignette() {
            let kernel = VignetteKernel::new(&vignette);
            let [red, green, blue] = kernel.rows.map(|[red, green, blue]| [red, green, blue, 0]);
            words[VIGNETTE_WORD..].copy_from_slice(
                [
                    [
                        kernel.center[0].cast_unsigned(),
                        kernel.center[1].cast_unsigned(),
                        kernel.clear,
                        1,
                    ],
                    [
                        kernel.radius[0],
                        kernel.radius[1],
                        kernel.scale[0],
                        kernel.scale[1],
                    ],
                    red,
                    green,
                    blue,
                ]
                .as_flattened(),
            );
        }
        queue.write_buffer(&self.kernel, 0, bytemuck::cast_slice(&words));
        let screen = self
            .screen
            .entry((format, writes))
            .or_insert_with(|| {
                create_pipeline(
                    device,
                    &self.shader,
                    &self.pipeline_layout,
                    "screen",
                    format,
                    writes,
                    // The interface draws in the same pass, against its own depth.
                    Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Always),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                )
            })
            .clone();
        let kept = self.targets.take().filter(|targets| targets.size == size);
        let (targets, allocated) = kept.map_or_else(
            || create_targets(device, &self.layout, &self.kernel, size),
            |targets| (targets, 0),
        );
        let frame = FinishFrame {
            world: targets.world.clone(),
            blocks: targets.blocks.clone(),
            bindings: targets.bindings.clone(),
            bright: self.bright.clone(),
            across: self.across.clone(),
            down: self.down.clone(),
            screen,
            spreads: kernel.strength != 0,
            allocated,
        };
        self.targets = Some(targets);
        frame
    }

    /// Frees the targets, which grow with the picture.
    pub(crate) fn release(&mut self) {
        self.targets = None;
    }
}

impl FinishFrame {
    /// Finds and blurs what is bright in the drawn world.
    pub(crate) fn encode_blocks(&self, encoder: &mut wgpu::CommandEncoder) {
        if !self.spreads {
            return;
        }
        // Each pass reads the blocks it does not write.
        for (pipeline, to) in [(&self.bright, 0), (&self.across, 1), (&self.down, 0)] {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Tilewright finish pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.blocks[to],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &self.bindings[1 - to], &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Draws the world, with its bloom and vignette and graded, over a whole
    /// target.
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.screen);
        pass.set_bind_group(0, &self.bindings[0], &[]);
        pass.draw(0..3, 0..1);
    }
}

fn create_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    entry: &str,
    format: wgpu::TextureFormat,
    writes: wgpu::ColorWrites,
    depth_stencil: Option<wgpu::DepthStencilState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Tilewright finish pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("cover"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: writes,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn create_targets(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    kernel: &wgpu::Buffer,
    size: wgpu::Extent3d,
) -> (Targets, u64) {
    let mut allocated = 0;
    let mut texture = |label, size: wgpu::Extent3d, format| {
        let bytes = if format == BLOCK_FORMAT { 8 } else { 4 };
        allocated += u64::from(size.width) * u64::from(size.height) * bytes;
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    };
    let world = texture("Tilewright world target", size, OUTPUT_FORMAT);
    let small = wgpu::Extent3d {
        width: size.width.div_ceil(BLOOM_BLOCK),
        height: size.height.div_ceil(BLOOM_BLOCK),
        depth_or_array_layers: 1,
    };
    let blocks = [(); 2].map(|()| texture("Tilewright finish target", small, BLOCK_FORMAT));
    let bindings = [0, 1].map(|index: usize| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Tilewright finish binding"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: kernel.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&world),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&blocks[index]),
                },
            ],
        })
    });
    (
        Targets {
            size,
            world,
            blocks,
            bindings,
        },
        allocated,
    )
}
