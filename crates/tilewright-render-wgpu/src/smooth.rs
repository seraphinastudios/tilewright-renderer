// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Smooth edges: the world drawn with four samples a pixel.

use crate::{
    DEPTH_FORMAT, OUTPUT_FORMAT, SceneDraws, ScenePipelines, WgpuRenderer, begin_pass, clear_color,
    has_finish, target_extent,
};
use tilewright_render_api::Error;
use tilewright_scene::SceneBundle;

/// Samples a pixel while edges are smooth, which every backend has.
const SAMPLES: u32 = 4;
/// Bytes a pixel of four samples: colour, and depth with marks in 4 bytes.
const BYTES: u64 = SAMPLES as u64 * 8;

/// The option for smooth edges and the targets it draws into.
pub struct SmoothEdges {
    on: bool,
    adapter: wgpu::Adapter,
    /// Colour, then depth and marks.
    targets: Option<(wgpu::Extent3d, wgpu::TextureFormat, [wgpu::TextureView; 2])>,
}

impl SmoothEdges {
    pub fn new(adapter: &wgpu::Adapter) -> Self {
        Self {
            on: false,
            adapter: adapter.clone(),
            targets: None,
        }
    }

    pub const fn on(&self) -> bool {
        self.on
    }

    /// Samples a pixel of the world.
    pub const fn samples(&self) -> u32 {
        if self.on { SAMPLES } else { 1 }
    }

    /// Turns the option off if the adapter cannot draw with it into a target
    /// of `format`.
    pub fn check(&mut self, format: wgpu::TextureFormat) {
        let flags = |format| self.adapter.get_texture_format_features(format).flags;
        self.on = self.on && can_smooth([format, OUTPUT_FORMAT].map(flags), flags(DEPTH_FORMAT));
        if !self.on {
            self.release();
        }
    }

    /// Frees the targets, which grow with the picture.
    pub fn release(&mut self) {
        self.targets = None;
    }
}

/// Whether formats with these features do: colour that four samples can be
/// drawn into and resolved from, and depth of as many.
fn can_smooth(
    colors: [wgpu::TextureFormatFeatureFlags; 2],
    depth: wgpu::TextureFormatFeatureFlags,
) -> bool {
    let resolves = wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE;
    colors
        .iter()
        .all(|color| color.contains(resolves) && color.sample_count_supported(SAMPLES))
        && depth.sample_count_supported(SAMPLES)
}

/// What a frame with smooth edges draws its world into.
pub struct SmoothDraws {
    views: [wgpu::TextureView; 2],
    /// Draws the world, unless a finish brings its own.
    pipelines: Option<ScenePipelines>,
    /// How many quads, from the first, are the world.
    world: usize,
}

impl SmoothDraws {
    /// Begins the world's pass, whose mean ends up in `to`.
    pub fn begin_world<'encoder>(
        &self,
        encoder: &'encoder mut wgpu::CommandEncoder,
        to: &wgpu::TextureView,
        clear: [f32; 4],
    ) -> wgpu::RenderPass<'encoder> {
        let [color, depth] = &self.views;
        let load = wgpu::LoadOp::Clear(clear_color(clear));
        begin_pass(encoder, [color, depth], Some(to), load)
    }

    /// Draws a scene without a finish: its world, then the interface over it
    /// with one sample a pixel, so that text stays as it is.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        interface: &ScenePipelines,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        draws: &SceneDraws<'_>,
        clear: [f32; 4],
    ) -> Result<(), Error> {
        let Some(pipelines) = &self.pipelines else {
            return Err(Error::Internal("smooth pipelines missing".to_owned()));
        };
        {
            let mut pass = self.begin_world(encoder, color_view, clear);
            draws.encode(&mut pass, pipelines, 0..self.world)?;
        }
        let count = draws.sprites.len();
        if self.world < count {
            let views = [color_view, depth_view];
            let mut pass = begin_pass(encoder, views, None, wgpu::LoadOp::Load);
            draws.encode(&mut pass, interface, self.world..count)?;
        }
        Ok(())
    }
}

impl WgpuRenderer {
    /// Turns smooth edges on or off, and returns whether they are on now. They
    /// are off at first, and stay off on an adapter that cannot draw them.
    ///
    /// While on, the world, but not the interface, is drawn with four samples
    /// a pixel. That smooths the edges of quads, not those within their art.
    /// Compile worlds with
    /// `WorldView::smooth_edges` set to what [`Self::smooth_edges`] says.
    /// Semantic, depth and coverage planes stay those of pixel centres. The
    /// samples take 32 to 48 bytes a pixel more, freed when turned off.
    pub fn set_smooth_edges(&mut self, on: bool) -> bool {
        self.smooth.on = on;
        self.smooth.check(OUTPUT_FORMAT);
        self.smooth.on
    }

    /// Whether smooth edges are on. Presenting to a surface whose format
    /// cannot have them turns them off.
    #[must_use]
    pub const fn smooth_edges(&self) -> bool {
        self.smooth.on()
    }

    /// What a frame that ends in a target of `format` draws its world into, if
    /// edges are smooth, and the bytes allocated for it.
    pub(crate) fn ensure_smooth(
        &mut self,
        scene: &SceneBundle,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
    ) -> (Option<SmoothDraws>, u64) {
        if !self.smooth.on {
            return (None, 0);
        }
        let finish = has_finish(scene);
        let pipelines =
            (!finish).then(|| self.scene_pipelines(scene, format, writes, self.smooth.samples()));
        let format = if finish { OUTPUT_FORMAT } else { format };
        let size = target_extent(self.target);
        let kept = self.smooth.targets.take();
        let kept = kept.filter(|(kept, of, _)| (*kept, *of) == (size, format));
        let allocated = if kept.is_some() {
            0
        } else {
            u64::from(size.width) * u64::from(size.height) * BYTES
        };
        let (.., views) = self.smooth.targets.insert(kept.unwrap_or_else(|| {
            let views =
                [format, DEPTH_FORMAT].map(|format| create_target(&self.device, size, format));
            (size, format, views)
        }));
        let draws = SmoothDraws {
            views: views.clone(),
            pipelines,
            world: scene.world_quads(),
        };
        (Some(draws), allocated)
    }
}

fn create_target(
    device: &wgpu::Device,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Tilewright smooth target"),
        size,
        mip_level_count: 1,
        sample_count: SAMPLES,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: if cfg!(target_arch = "wasm32") {
            // Not every browser knows the other yet.
            wgpu::TextureUsages::RENDER_ATTACHMENT
        } else {
            // Nothing but the mean is kept, so tiled GPUs may do without memory.
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TRANSIENT_ATTACHMENT
        },
        view_formats: &[],
    });
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

#[cfg(test)]
mod tests {
    use super::can_smooth;
    use crate::{WgpuRenderer, tests::assert_matches_reference};
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        FakeResourceProvider, ReferenceRenderer, atlas_provider, atlas_scene, bloom_world_scene,
        contact_world_scene, facing_world_scene, fog_world_scene, grade_world_scene,
        graded_bloom_world_scene, iso_world_scene, levels_world_scene,
        lit_show_through_world_scene, lit_water_world_scene, offscreen_target, relief_provider,
        relief_scene, shared_ui_provider, shared_ui_scene, show_through_world_scene,
        sky_world_scene, smooth_world_scene, storeys_world_scene, synthetic_provider,
        synthetic_scene, terrain_world_scene, top_down_world_scene, with_quads, world_provider,
    };
    use tilewright_scene::{Quad, Reveal, SceneBundle};

    type Resources = Arc<FakeResourceProvider>;

    fn renderer(scene: &SceneBundle) -> Option<WgpuRenderer> {
        let viewport = scene.viewport();
        let renderer = WgpuRenderer::new(offscreen_target(viewport.width, viewport.height));
        if renderer.is_err() {
            eprintln!("skipping GPU comparison: no supported adapter");
        }
        renderer.ok()
    }

    fn draw(renderer: &mut impl Renderer, scene: &SceneBundle, from: &Resources) -> FrameOutput {
        let resources = from.clone();
        renderer.render(RenderRequest { scene, resources }).unwrap()
    }

    /// Draws a scene with smooth edges on the GPU and with the reference, and
    /// counts the pixels that are more than a step apart, and by how much.
    fn compare(name: &str, scene: &SceneBundle, resources: &Resources) {
        let Some(mut renderer) = renderer(scene) else {
            return;
        };
        assert!(renderer.set_smooth_edges(true));
        let frame = draw(&mut renderer, scene, resources);
        let mut reference = ReferenceRenderer::new(renderer.target()).unwrap();
        let hard = draw(&mut reference, scene, resources);
        reference.set_smooth_edges(true);
        let smooth = draw(&mut reference, scene, resources);
        assert_eq!(frame.semantic_ids, hard.semantic_ids, "{name}");
        assert_eq!(frame.depth, hard.depth, "{name}");
        assert_eq!(frame.coverage, hard.coverage, "{name}");
        let pixels = frame
            .rgba8
            .chunks_exact(4)
            .zip(smooth.rgba8.chunks_exact(4));
        let off = pixels.map(|(one, other)| {
            let channels = one.iter().zip(other);
            channels
                .map(|(one, other)| one.abs_diff(*other))
                .max()
                .unwrap_or(0)
        });
        let far: Vec<u8> = off.filter(|off| *off > 1).collect();
        println!(
            "{name}: {} beyond 1, most {:?}",
            far.len(),
            far.iter().max()
        );
    }

    #[test]
    fn worlds_match_the_reference() {
        let world = world_provider().unwrap();
        for (name, scene) in [
            ("terrain", terrain_world_scene(224, 192)),
            ("iso", iso_world_scene(192, 128)),
            ("top-down", top_down_world_scene(96, 64)),
            ("cutaway", levels_world_scene(224, 160)),
            ("storeys", storeys_world_scene(256, 192)),
            ("facing", facing_world_scene(256, 192)),
            ("sky", sky_world_scene(256, 192)),
            ("show-through", show_through_world_scene(224, 160)),
            ("lit show-through", lit_show_through_world_scene(224, 160)),
            ("contact", contact_world_scene(192, 128)),
            ("water", lit_water_world_scene(192, 128)),
            ("bloom", bloom_world_scene(255, 190)),
            ("grade", grade_world_scene(256, 192)),
            ("bloom and grade", graded_bloom_world_scene(256, 192)),
            ("round fog", fog_world_scene(256, 192)),
            ("shapes 1", smooth_world_scene(256, 192, 1.0, true)),
            ("shapes 1.5", smooth_world_scene(256, 192, 1.5, true)),
            ("shapes 2", smooth_world_scene(256, 192, 2.0, true)),
            ("shapes 3", smooth_world_scene(256, 192, 3.0, true)),
        ] {
            compare(name, &scene.unwrap(), &world);
        }
        compare(
            "sheet",
            &atlas_scene(112, 64).unwrap(),
            &atlas_provider().unwrap(),
        );
        compare(
            "relief",
            &relief_scene(192, 128).unwrap(),
            &relief_provider().unwrap(),
        );
        compare(
            "plain",
            &synthetic_scene(31, 17).unwrap(),
            &synthetic_provider().unwrap(),
        );
        compare(
            "interface",
            &shared_ui_scene(400, 240).unwrap(),
            &shared_ui_provider().unwrap(),
        );
    }
}
