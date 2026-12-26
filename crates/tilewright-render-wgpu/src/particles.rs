// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draws the particles of a scene, in runs between its quads.

use crate::{
    DEPTH_FORMAT, OUTPUT_FORMAT, TextureKey, VertexCache, WgpuRenderer, create_texture_binding,
    fill_vertex_buffer, has_finish,
};
use bytemuck::{Pod, Zeroable};
use std::{borrow::Cow, collections::HashMap};
use tilewright_render_api::Error;
use tilewright_scene::{Particle, ParticleShape, ParticleTexture, SceneBundle};

/// One particle on the GPU.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    center: [i32; 2],
    half: [u16; 2],
    turn: [i16; 2],
    /// The texel rectangle of art, else zeros.
    frame: [u16; 4],
    color: [u8; 4],
    shine: u8,
    shape: u8,
    unused: [u8; 2],
}

const INSTANCE_BYTES: u64 = std::mem::size_of::<Instance>() as u64;

impl Instance {
    const ATTRIBUTES: [wgpu::VertexAttribute; 6] = wgpu::vertex_attr_array![
        0 => Sint32x2, 1 => Uint16x2, 2 => Sint16x2, 3 => Uint16x4, 4 => Uint8x4, 5 => Uint8x4
    ];

    fn new(particle: &Particle) -> Self {
        let particle = particle.drawn();
        let mut frame = [0; 4];
        let shape = match particle.shape {
            ParticleShape::Spot => 0,
            ParticleShape::Ring => 1,
            ParticleShape::Streak => 2,
            ParticleShape::Flake => 3,
            ParticleShape::Art(rect) => {
                // It lies inside a texture, whose sides fit 16 bits.
                frame = [rect.x, rect.y, rect.width, rect.height]
                    .map(|value| u16::try_from(value).unwrap_or(0));
                4
            }
        };
        Self {
            center: particle.center,
            half: particle.half,
            turn: particle.turn,
            frame,
            color: particle.color,
            shine: particle.shine,
            shape,
            unused: [0; 2],
        }
    }
}

type PipelineKey = (wgpu::TextureFormat, wgpu::ColorWrites, u32);

/// What particles draw with, kept between frames.
pub(crate) struct ParticlePasses {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    /// By format, what is written and samples a pixel.
    pipelines: HashMap<PipelineKey, wgpu::RenderPipeline>,
    /// The view's size.
    view: wgpu::Buffer,
    view_binding: wgpu::BindGroup,
    /// Stands in for the texture of a run without one.
    blank: wgpu::BindGroup,
    instances: Option<VertexCache>,
}

/// One frame's particles.
pub(crate) struct ParticleDraws {
    pipeline: wgpu::RenderPipeline,
    view: wgpu::BindGroup,
    instances: wgpu::Buffer,
    runs: Vec<Run>,
    /// Bytes allocated for `instances` this frame.
    pub(crate) allocated: u64,
}

struct Run {
    /// How many quads are drawn before it.
    quads: usize,
    /// Its bytes of the instances.
    bytes: std::ops::Range<u64>,
    count: u32,
    texture: wgpu::BindGroup,
}

/// The texture identity a run names.
pub(crate) const fn key_of_run(texture: &ParticleTexture) -> TextureKey {
    (
        texture.resource_id,
        texture.resource_revision,
        texture.resource_digest,
    )
}

impl ParticlePasses {
    fn new(
        device: &wgpu::Device,
        texture_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
    ) -> Self {
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Tilewright particle view layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let view = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Tilewright particle view"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Tilewright particle view binding"),
            layout: &view_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: view.as_entire_binding(),
            }],
        });
        let blank = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Tilewright blank particle texture"),
                size: wgpu::Extent3d::default(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            shader: device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Tilewright particle shader"),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("particles.wgsl"))),
            }),
            layout: device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Tilewright particle pipeline layout"),
                bind_group_layouts: &[Some(texture_layout), Some(&view_layout)],
                immediate_size: 0,
            }),
            pipelines: HashMap::new(),
            view,
            view_binding,
            blank: create_texture_binding(device, texture_layout, &blank, sampler),
            instances: None,
        }
    }

    fn pipeline(&mut self, device: &wgpu::Device, key: PipelineKey) -> wgpu::RenderPipeline {
        self.pipelines
            .entry(key)
            .or_insert_with(|| create_pipeline(device, &self.shader, &self.layout, key))
            .clone()
    }
}

fn create_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    (format, writes, samples): PipelineKey,
) -> wgpu::RenderPipeline {
    // The shader hands over colour that is already multiplied, and how much of
    // what is behind goes as alpha.
    let blend = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Tilewright particle pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vertex_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: INSTANCE_BYTES,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &Instance::ATTRIBUTES,
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fragment_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState {
                    color: blend,
                    alpha: blend,
                }),
                write_mask: writes,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..wgpu::PrimitiveState::default()
        },
        // The order of drawing decides, and marks stay as they are.
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..wgpu::MultisampleState::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

impl WgpuRenderer {
    /// Puts a scene's particles on the GPU, for a frame that ends in a target
    /// of `format`. The textures of its runs must be in the cache.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn ensure_particles(
        &mut self,
        scene: &SceneBundle,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
    ) -> Result<Option<ParticleDraws>, Error> {
        if scene.particles().is_empty() {
            return Ok(None);
        }
        let passes = self.particles.get_or_insert_with(|| {
            ParticlePasses::new(&self.device, &self.texture_layout, &self.samplers[0])
        });
        // Particles belong to the world, which has a target of its own when
        // something changes the finished world.
        let (format, writes) = if has_finish(scene) {
            (OUTPUT_FORMAT, wgpu::ColorWrites::ALL)
        } else {
            (format, writes)
        };
        let pipeline = passes.pipeline(&self.device, (format, writes, self.smooth.samples()));
        let viewport = scene.viewport();
        self.queue.write_buffer(
            &passes.view,
            0,
            bytemuck::cast_slice(&[viewport.width as f32, viewport.height as f32, 0.0, 0.0]),
        );
        let instances: Vec<Instance> = scene.particles().iter().map(Instance::new).collect();
        let (instances, allocated) = fill_vertex_buffer(
            &self.device,
            &self.queue,
            &mut passes.instances,
            bytemuck::cast_slice(&instances),
            self.device.limits().max_buffer_size,
        )?;
        let mut from = 0;
        let runs = scene
            .particle_runs()
            .iter()
            .map(|run| {
                let texture = match &run.texture {
                    None => passes.blank.clone(),
                    Some(texture) => self
                        .textures
                        .get(&key_of_run(texture))
                        .map(|cached| cached.nearest.clone())
                        .ok_or_else(|| {
                            Error::Internal("texture cache insertion failed".to_owned())
                        })?,
                };
                let count = u32::try_from(run.count).map_err(|_| Error::LimitExceeded)?;
                let start = from;
                from += u64::from(count) * INSTANCE_BYTES;
                Ok(Run {
                    quads: run.quads,
                    bytes: start..from,
                    count,
                    texture,
                })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Some(ParticleDraws {
            pipeline,
            view: passes.view_binding.clone(),
            instances,
            runs,
            allocated,
        }))
    }
}

impl ParticleDraws {
    /// How many quads are drawn before each run.
    pub(crate) fn places(&self) -> impl Iterator<Item = usize> {
        self.runs.iter().map(|run| run.quads)
    }

    /// Draws one run. It changes the pipeline, both bind groups and the first
    /// vertex buffer.
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, run: usize) {
        let run = &self.runs[run];
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &run.texture, &[]);
        pass.set_bind_group(1, &self.view, &[]);
        // Its own part of the buffer instead of a first instance, which WebGL2
        // does not have.
        pass.set_vertex_buffer(0, self.instances.slice(run.bytes.clone()));
        pass.draw(0..4, 0..run.count);
    }
}

#[cfg(test)]
mod tests;
