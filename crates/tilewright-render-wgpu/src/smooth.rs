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
            draws.encode_world(&mut pass, pipelines, 0..self.world)?;
        }
        let count = draws.sprites.len();
        if self.world < count {
            let views = [color_view, depth_view];
            let mut pass = begin_pass(encoder, views, None, wgpu::LoadOp::Load);
            draws.encode(&mut pass, interface, self.world..count, &mut None)?;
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
        // A solid world has one sample a pixel, and no quads that need more.
        if !self.smooth.on || scene.solid().is_some() {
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
pub(crate) mod tests {
    use super::{can_smooth, target_extent};
    use crate::WgpuRenderer;
    use crate::tests::open_renderer;
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        FakeResourceProvider, ReferenceRenderer, atlas_provider, atlas_scene, contact_world_scene,
        effects_world_scene, facing_world_scene, fog_world_scene, graded_bloom_world_scene,
        hidden_line_scenes, large_art_world_scene, levels_world_scene,
        lit_show_through_world_scene, lit_water_world_scene, moving_effects_world_scene,
        offscreen_target, particles_scene, relief_provider, relief_scene, shared_ui_provider,
        shared_ui_scene, smooth_world_scene, storey_cut_world_scene, storeys_world_scene,
        synthetic_provider, synthetic_scene, terrain_world_scene, texture_envelope, with_quads,
        world_provider,
    };
    use tilewright_scene::{
        Bloom, Layer, Particle, ParticleRun, ParticleShape, Quad, ResourceId, Sampling,
        SceneBundle, SceneLimits, TextureRect,
    };

    type Resources = Arc<FakeResourceProvider>;

    fn renderer(scene: &SceneBundle) -> Option<WgpuRenderer> {
        let viewport = scene.viewport();
        let renderer = open_renderer(offscreen_target(viewport.width, viewport.height));
        if renderer.is_err() {
            eprintln!("skipping GPU comparison: no supported adapter");
        }
        renderer.ok()
    }

    fn draw(renderer: &mut impl Renderer, scene: &SceneBundle, from: &Resources) -> FrameOutput {
        let resources = from.clone();
        renderer.render(RenderRequest { scene, resources }).unwrap()
    }

    /// Compares a scene drawn with smooth edges with the reference, as it is
    /// and slanted, so that no edge lies on whole pixels or along the samples.
    /// Slanted ones have no bloom, vignette or grade.
    ///
    /// The allowances are measured. Linear sampling, which slanted art needs to
    /// have no ties between texels, makes 2 steps of 1 on lavapipe without
    /// smooth edges too. Lavapipe works out what lies beyond a face's edge
    /// less closely: at zoom 1.5, 3 pixels of the shapes are 2 off. And where a
    /// sample lies within a thousandth of a pixel of an edge, it can give it to
    /// the other side: one pixel of the slanted shapes is 24 off, and one of the
    /// slanted art cut at floors 20. In the interface, 4 pixels are 2 off with
    /// Mesa 25.2, 3 of them in glyphs that are drawn smaller, and just as
    /// far without smooth edges. The RTX 3090 has none of these.
    fn compare(name: &str, scene: &SceneBundle, resources: &Resources) {
        let slanted = with_quads(scene, |quad| Quad {
            positions: quad.positions.map(|[x, y]| {
                let down = x.mul_add(0.1117, 1.213);
                [x.mul_add(0.9313, 3.317), y.mul_add(0.8719, down)]
            }),
            sampling: Sampling::Linear,
            ..quad
        });
        let slanted = slanted.unwrap().with_particles(
            scene.particles().to_vec(),
            scene.particle_runs().to_vec(),
            SceneLimits::default(),
        );
        let straight = match name {
            "interface" => 4,
            _ if name.starts_with("shapes") => 3,
            _ => 0,
        };
        for (scene, allowance, exceptions, most) in
            [(scene, 1, straight, 2), (&slanted.unwrap(), 2, 1, 24)]
        {
            let Some(mut renderer) = renderer(scene) else {
                return;
            };
            assert!(renderer.set_smooth_edges(true));
            let software = renderer.adapter().device_type == "Cpu";
            let frame = draw(&mut renderer, scene, resources);
            let mut reference = ReferenceRenderer::new(renderer.target()).unwrap();
            reference.set_smooth_edges(true);
            let expected = draw(&mut reference, scene, resources);
            assert_eq!(frame.semantic_ids, expected.semantic_ids, "{name}");
            assert_eq!(frame.depth, expected.depth, "{name}");
            assert_eq!(frame.coverage, expected.coverage, "{name}");
            let bytes = frame.rgba8.iter().zip(&expected.rgba8);
            let far: Vec<u8> = bytes
                .map(|(one, other)| one.abs_diff(*other))
                .collect::<Vec<_>>()
                .chunks_exact(4)
                .filter_map(|pixel| pixel.iter().copied().max().filter(|off| *off > allowance))
                .collect();
            let excused = software && far.len() <= exceptions && far.iter().all(|off| *off <= most);
            assert!(
                far.is_empty() || excused,
                "{name}: {far:?} beyond {allowance}"
            );
        }
    }

    /// The world of shapes with particles before, between and after its quads.
    fn sparkling(width: u32, height: u32, zoom: f32) -> SceneBundle {
        let scene = smooth_world_scene(width, height, zoom, true).unwrap();
        let world = scene.world_quads();
        let runs = [0, world / 3, world * 2 / 3, world].map(|quads| ParticleRun {
            quads,
            count: 60,
            texture: None,
        });
        let particles = (0..240_i32).map(|index| Particle {
            center: [index * 977 % 2_048, index * 613 % 1_536],
            half: [40, 60],
            turn: Particle::turn_toward([3.0, 1.0]),
            color: [255, 200, 90, 220],
            shine: 160,
            shape: match index % 4 {
                0 => ParticleShape::Spot,
                1 => ParticleShape::Ring,
                2 => ParticleShape::Streak,
                _ => ParticleShape::Flake,
            },
        });
        let limits = SceneLimits::default();
        let drawn = scene.with_particles(particles.collect(), runs.to_vec(), limits);
        drawn.unwrap()
    }

    #[test]
    fn worlds_match_the_reference() {
        let world = world_provider().unwrap();
        for (name, scene) in [
            ("terrain", terrain_world_scene(224, 192)),
            ("cutaway", levels_world_scene(224, 160)),
            ("storeys", storeys_world_scene(256, 192)),
            ("facing", facing_world_scene(256, 192)),
            ("lit show-through", lit_show_through_world_scene(224, 160)),
            ("contact", contact_world_scene(192, 128)),
            ("water", lit_water_world_scene(192, 128)),
            ("bloom and grade", graded_bloom_world_scene(256, 192)),
            ("round fog", fog_world_scene(256, 192)),
            ("effects", effects_world_scene(288, 224)),
            ("moving effects", moving_effects_world_scene(288, 224)),
            ("large art", large_art_world_scene(320, 224)),
            ("cut at floors", storey_cut_world_scene(256, 192)),
            ("shapes 1", smooth_world_scene(256, 192, 1.0, true)),
            ("shapes 1.5", smooth_world_scene(256, 192, 1.5, true)),
            ("shapes 2", smooth_world_scene(256, 192, 2.0, true)),
            ("shapes 3", smooth_world_scene(256, 192, 3.0, true)),
        ] {
            compare(name, &scene.unwrap(), &world);
        }
        let (people, scenes) = hidden_line_scenes().unwrap();
        // Some of each kind, with every zoom and sampling among them.
        for (name, scene) in scenes.into_iter().step_by(3) {
            compare(&name, &scene, &people);
        }
        compare(
            "particles",
            &particles_scene(200, 120).unwrap(),
            &atlas_provider().unwrap(),
        );
        compare("shapes with particles", &sparkling(256, 192, 1.5), &world);
        let bloomed = sparkling(256, 192, 1.0).with_bloom(Some(Bloom {
            radius: 9.0,
            threshold: 0.4,
            strength: 0.7,
        }));
        compare("shapes with particles and bloom", &bloomed.unwrap(), &world);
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

    /// Presents a scene into a texture of `format` and reads it back.
    pub(crate) fn present(
        renderer: &mut WgpuRenderer,
        scene: &SceneBundle,
        from: &Resources,
        format: wgpu::TextureFormat,
    ) -> Vec<u8> {
        let size = target_extent(renderer.target());
        let resources = from.clone();
        let acquire = |renderer: &mut WgpuRenderer| {
            let texture = renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            Ok((texture, view))
        };
        let (mut encoder, texture, _) = renderer
            .encode_presented(&RenderRequest { scene, resources }, format, acquire)
            .unwrap();
        let row = (size.width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * size.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let layout = wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(row),
            rows_per_image: None,
        };
        let to = wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout,
        };
        encoder.copy_texture_to_buffer(texture.as_image_copy(), to, size);
        renderer.submit(encoder);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let wait = wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        };
        renderer.device.poll(wait).unwrap();
        renderer.check_device().unwrap();
        let mapped = buffer.slice(..).get_mapped_range().unwrap();
        let line = size.width as usize * 4;
        let rows = mapped.chunks(row as usize);
        rows.flat_map(|row| row[..line].to_vec()).collect()
    }

    /// Frames of a surface, in turn with frames read back, which have another
    /// format, show the same colours.
    #[test]
    fn presented_frames_match_those_read_back() {
        let resources = world_provider().unwrap();
        let shapes = smooth_world_scene(192, 128, 1.5, true).unwrap();
        let Some(mut renderer) = renderer(&shapes) else {
            return;
        };
        assert!(renderer.set_smooth_edges(true));
        let format = wgpu::TextureFormat::Bgra8Unorm;
        for scene in [
            shapes,
            sparkling(192, 128, 1.5),
            graded_bloom_world_scene(192, 128).unwrap(),
            lit_show_through_world_scene(192, 128).unwrap(),
        ] {
            let read = draw(&mut renderer, &scene, &resources).rgba8;
            for _ in 0..2 {
                let shown = present(&mut renderer, &scene, &resources, format);
                for (shown, read) in shown.chunks_exact(4).zip(read.chunks_exact(4)) {
                    assert_eq!([shown[2], shown[1], shown[0]], read[..3]);
                    assert_eq!(shown[3], 255);
                }
                assert_eq!(draw(&mut renderer, &scene, &resources).rgba8, read);
            }
        }
    }

    #[test]
    fn turned_off_they_leave_no_trace() {
        let scene = smooth_world_scene(128, 96, 1.5, false).unwrap();
        let resources = world_provider().unwrap();
        let Some(mut renderer) = renderer(&scene) else {
            return;
        };
        assert!(!renderer.smooth_edges());
        let before = draw(&mut renderer, &scene, &resources);
        for _ in 0..2 {
            assert!(renderer.set_smooth_edges(true));
            let smooth = draw(&mut renderer, &scene, &resources);
            assert_ne!(smooth.rgba8, before.rgba8);
            assert_eq!(smooth.metrics.target_allocation_bytes, 128 * 96 * 32);
            // Kept, not made again.
            let again = draw(&mut renderer, &scene, &resources);
            assert_eq!(again.metrics.target_allocation_bytes, 0);
            assert!(!renderer.set_smooth_edges(false));
            assert!(renderer.smooth.targets.is_none());
            let after = draw(&mut renderer, &scene, &resources);
            assert_eq!(after.rgba8, before.rgba8);
            assert_eq!(after.metrics.target_allocation_bytes, 0);
        }
        // Targets follow a new size.
        assert!(renderer.set_smooth_edges(true));
        renderer.resize(96, 64).unwrap();
        let scene = smooth_world_scene(96, 64, 1.0, true).unwrap();
        let bytes = draw(&mut renderer, &scene, &resources).metrics;
        assert_eq!(bytes.target_allocation_bytes, 96 * 64 * (32 + 12));
    }

    #[test]
    fn adapters_that_cannot_stay_off_and_say_so() {
        use wgpu::TextureFormatFeatureFlags as Flags;
        let good = Flags::MULTISAMPLE_X4 | Flags::MULTISAMPLE_RESOLVE;
        assert!(can_smooth([good; 2], Flags::MULTISAMPLE_X4));
        assert!(!can_smooth([good, Flags::MULTISAMPLE_X4], good));
        assert!(!can_smooth([Flags::MULTISAMPLE_RESOLVE, good], good));
        assert!(!can_smooth([good; 2], Flags::MULTISAMPLE_X2));

        let scene = smooth_world_scene(64, 48, 1.0, false).unwrap();
        let resources = world_provider().unwrap();
        let Some(mut renderer) = renderer(&scene) else {
            return;
        };
        let before = draw(&mut renderer, &scene, &resources);
        assert!(renderer.set_smooth_edges(true));
        // A surface of a format that no adapter resolves.
        renderer.smooth.check(wgpu::TextureFormat::Bc1RgbaUnorm);
        assert!(!renderer.smooth_edges());
        assert_eq!(draw(&mut renderer, &scene, &resources).rgba8, before.rgba8);
    }

    #[test]
    fn the_interface_keeps_its_bytes() {
        for (scene, resources) in [
            (shared_ui_scene(400, 240), shared_ui_provider()),
            (synthetic_scene(31, 17), synthetic_provider()),
        ] {
            let scene = with_quads(&scene.unwrap(), |quad| Quad {
                layer: Layer::Interface,
                ..quad
            });
            let (scene, resources) = (scene.unwrap(), resources.unwrap());
            let Some(mut renderer) = renderer(&scene) else {
                return;
            };
            let before = draw(&mut renderer, &scene, &resources);
            renderer.set_smooth_edges(true);
            assert_eq!(draw(&mut renderer, &scene, &resources).rgba8, before.rgba8);
        }
    }

    /// Where a pixel's centre lies outside a quad, its art goes on as at its
    /// edge: neither the next frame of the sheet nor a clear dot shows.
    #[test]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn frames_of_a_sheet_never_show_their_neighbours() {
        let (green, red) = ([0, 255, 0, 255], [255, 0, 0, 255]);
        let row = [red, red, green, green, red, red];
        let (sheet, digest) = texture_envelope(6, 4, &row.repeat(4));
        let resources = Arc::new(FakeResourceProvider::default());
        resources.insert(ResourceId(1), 1, sheet).unwrap();
        // Two halves that meet along a slanted line.
        let points = [
            [[4.2, 7.3], [30.4, 1.9], [33.1, 14.6], [6.9, 20.1]],
            [[6.9, 20.1], [33.1, 14.6], [30.2, 28.8], [9.7, 26.4]],
        ];
        let plain = synthetic_scene(40, 32).unwrap();
        for sampling in [Sampling::Nearest, Sampling::Linear] {
            let quads = [0, 1].map(|part| Quad {
                positions: points[usize::from(part)],
                part,
                resource_digest: digest,
                frame: Some(TextureRect {
                    x: 2,
                    y: 1,
                    width: 2,
                    height: 2,
                }),
                color: [1.0; 4],
                sampling,
                ..plain.quads()[0]
            });
            let limits = SceneLimits::default();
            let clear = [0.0, 0.0, 0.0, 1.0];
            let scene = SceneBundle::from_quads(1, 0, plain.viewport(), clear, quads, limits);
            let scene = scene.unwrap();
            let mut reference = ReferenceRenderer::new(offscreen_target(40, 32)).unwrap();
            reference.set_smooth_edges(true);
            let mut frames = vec![draw(&mut reference, &scene, &resources)];
            if let Some(mut renderer) = renderer(&scene) {
                renderer.set_smooth_edges(true);
                frames.push(draw(&mut renderer, &scene, &resources));
            }
            for frame in &frames {
                assert!(frame.rgba8.chunks_exact(4).all(|pixel| pixel[0] == 0));
                // Along the middle of the line both halves meet in.
                for x in 9..31 {
                    let y = (14.6 - 20.1_f32).mul_add((x as f32 + 0.5 - 6.9) / 26.2, 20.1);
                    let index = (y as usize * 40 + x) * 4;
                    assert_eq!(frame.rgba8[index + 1], 255, "a gap at {x}");
                }
                assert!(frame.rgba8.chunks_exact(4).any(|pixel| pixel[1] == 64));
            }
            let [first, last] = [&frames[0], &frames[frames.len() - 1]];
            let mut bytes = first.rgba8.iter().zip(&last.rgba8);
            assert!(bytes.all(|(one, other)| one.abs_diff(*other) <= 1));
        }
    }

    /// Where pixels' centres fall right between two texels, a straight quad
    /// takes the same one as the reference, though its shade changes. That holds
    /// between those of its corners, also in a sliver.
    #[test]
    fn straight_quads_with_uneven_shade_keep_to_their_texels() {
        let noise = |index: u32| (index.wrapping_mul(2_654_435_761) >> 13).to_le_bytes();
        let pixels: Vec<_> = (0..32 * 32)
            .map(|index| {
                let [red, green, blue, _] = noise(index);
                [red, green, blue, 255]
            })
            .collect();
        let (art, resource_digest) = texture_envelope(32, 32, &pixels);
        let resources = Arc::new(FakeResourceProvider::default());
        resources.insert(ResourceId(1), 1, art).unwrap();
        let plain = synthetic_scene(200, 104).unwrap();
        for [width, height] in [[20.0_f32; 2], [40.0; 2], [48.0; 2], [40.0, 0.25]] {
            let quads = (0_u8..6).map(|index| {
                let left = f32::from(index % 3) * 53.0 + 7.0;
                let top = f32::from(index / 3) * 51.0 + 2.0;
                let (right, bottom) = (left + width, top + height);
                Quad {
                    semantic_id: tilewright_scene::SemanticId(u32::from(index) + 1),
                    painter_order: index.into(),
                    positions: [[left, top], [right, top], [right, bottom], [left, bottom]],
                    shade: if index % 2 == 0 {
                        [1.0, 1.0, 0.5, 0.5]
                    } else {
                        [0.9, 1.0, 1.0, 0.9]
                    },
                    resource_digest,
                    frame: None,
                    color: [1.0; 4],
                    sampling: Sampling::Nearest,
                    layer: Layer::World,
                    ..plain.quads()[0]
                }
            });
            let (clear, limits) = ([0.0, 0.0, 0.0, 1.0], SceneLimits::default());
            let scene = SceneBundle::from_quads(1, 0, plain.viewport(), clear, quads, limits);
            let scene = scene.unwrap();
            let Some(mut renderer) = renderer(&scene) else {
                return;
            };
            let mut reference = ReferenceRenderer::new(renderer.target()).unwrap();
            for on in [false, true] {
                assert_eq!(renderer.set_smooth_edges(on), on);
                reference.set_smooth_edges(on);
                let [frame, expected] = [
                    draw(&mut renderer, &scene, &resources),
                    draw(&mut reference, &scene, &resources),
                ];
                let bytes = frame.rgba8.iter().zip(&expected.rgba8);
                let far = bytes.filter(|(one, other)| one.abs_diff(**other) > 1);
                assert_eq!(far.count(), 0, "{width} by {height}, smooth edges {on}");
            }
        }
    }
}
