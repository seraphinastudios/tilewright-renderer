// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What quads with a relief map draw with besides others.

use crate::{LightVertex, Vertex};
use bytemuck::{Pod, Zeroable};
use std::sync::{Arc, LazyLock};
use tilewright_render_resources::packed_way;
use tilewright_scene::{LightField, Quad, SceneBundle};

/// Follows the shared shader in one module.
pub const SHADER: &str = concat!(include_str!("shader.wgsl"), include_str!("relief.wgsl"));

/// The smallest field there is. The relief pipelines always bind one, so a
/// scene without light that has relief gets this one; its quads use none.
static NO_LIGHT: LazyLock<Option<Arc<LightField>>> = LazyLock::new(|| {
    LightField::from_squares([1, 1], 1, 2, [0, 0], vec![None])
        .ok()
        .map(Arc::new)
});

/// The field a scene draws with, if any.
pub fn light_of(scene: &SceneBundle) -> Option<&Arc<LightField>> {
    scene
        .light()
        .or_else(|| NO_LIGHT.as_ref().filter(|_| has_relief(scene)))
}

pub fn has_relief(scene: &SceneBundle) -> bool {
    !scene.reliefs().is_empty() && scene.quads().iter().any(|quad| quad.relief.is_some())
}

/// What the vertices of quads with a relief map carry besides [`Vertex`] and
/// the light's. Other quads have none, so the buffer holds such quads alone,
/// in the scene's order.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ReliefVertex {
    /// Per colour, as [`packed_way`] stores it.
    ways: [[i16; 4]; 3],
    origin: [u16; 2],
}

impl ReliefVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 4] =
        wgpu::vertex_attr_array![11 => Sint16x4, 12 => Sint16x4, 13 => Sint16x4, 14 => Uint16x2];
}

/// [`Vertex`] as the relief pipelines read it: without the glow, and with the
/// effect and greyscale in one.
const ATTRIBUTES: [wgpu::VertexAttribute; 8] = {
    const fn at(
        shader_location: u32,
        format: wgpu::VertexFormat,
        offset: usize,
    ) -> wgpu::VertexAttribute {
        wgpu::VertexAttribute {
            format,
            offset: offset as wgpu::BufferAddress,
            shader_location,
        }
    }
    use std::mem::offset_of;
    use wgpu::VertexFormat::{Float32x2, Float32x3, Float32x4, Uint16x4, Uint32};
    [
        at(0, Float32x3, offset_of!(Vertex, position)),
        at(1, Float32x4, offset_of!(Vertex, color)),
        at(2, Float32x2, offset_of!(Vertex, uv)),
        at(3, Float32x2, offset_of!(Vertex, effect)),
        at(4, Uint32, offset_of!(Vertex, flags)),
        at(5, Uint16x4, offset_of!(Vertex, frame)),
        at(6, Float32x4, offset_of!(Vertex, screen_rect)),
        at(7, Float32x4, offset_of!(Vertex, uv_rect)),
    ]
};

/// The light's vertices as the relief pipelines read them.
const LIGHT_ATTRIBUTES: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![8 => Float32x3, 9 => Uint16x4, 10 => Uint16x2];

/// The vertex buffers of the relief pipelines.
pub fn layouts() -> [wgpu::VertexBufferLayout<'static>; 3] {
    const fn layout<V>(
        attributes: &'static [wgpu::VertexAttribute],
    ) -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<V>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes,
        }
    }
    [
        layout::<Vertex>(&ATTRIBUTES),
        layout::<LightVertex>(&LIGHT_ATTRIBUTES),
        layout::<ReliefVertex>(&ReliefVertex::ATTRIBUTES),
    ]
}

pub fn vertices(scene: &SceneBundle) -> Vec<ReliefVertex> {
    let bent = |quad: &Quad| {
        let relief = scene.relief_of(quad)?;
        // A map's part lies inside a texture, whose sides fit 16 bits.
        let origin = relief.origin.map(|at| u16::try_from(at).unwrap_or(0));
        Some([0, 1, 2, 0, 2, 3].map(|corner| ReliefVertex {
            ways: relief.ways[corner].map(packed_way),
            origin,
        }))
    };
    scene.quads().iter().filter_map(bent).flatten().collect()
}

#[cfg(test)]
mod tests {
    use crate::{
        WgpuRenderer,
        tests::{assert_matches_reference, assert_matches_reference_with_allowance},
    };
    use std::sync::Arc;
    use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        FakeResourceProvider, LEVEL_MAP_ID, RELIEF_ART_ID, RELIEF_MAP_ID, ReferenceRenderer,
        digest_of, level_map, leveled, lit_show_through_world_scene, offscreen_target, relief_art,
        relief_map, relief_provider, relief_scene, sky_world_scene, with_quads, with_reliefs,
        world_provider,
    };
    use tilewright_scene::{
        Bloom, Layer, LightField, Particle, ParticleRun, ParticleShape, ParticleTexture, Quad,
        QuadCover, QuadLight, QuadRelief, ResourceId, Reveal, Sampling, SceneBundle, SceneLimits,
        SceneTables, SemanticId, TextureRect, Viewport,
    };

    fn reference_error(scene: &SceneBundle, resources: &Arc<FakeResourceProvider>) -> Error {
        reference_frame(scene, resources).unwrap_err()
    }

    fn reference_frame(
        scene: &SceneBundle,
        resources: &Arc<FakeResourceProvider>,
    ) -> Result<FrameOutput, Error> {
        let viewport = scene.viewport();
        ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height))
            .unwrap()
            .render(RenderRequest {
                scene,
                resources: resources.clone(),
            })
    }

    fn scene() -> SceneBundle {
        relief_scene(192, 128).unwrap()
    }

    #[test]
    fn relief_matches_the_reference_with_every_kind_of_quad() {
        let resources = relief_provider().unwrap();
        assert_matches_reference(&scene(), &resources);
        // Linear sampling rounds art to whole bytes, and a slanted quad's
        // texture coordinates differ in their last digits. Whatever makes such
        // art brighter, as shade above 1 does too, makes that step larger.
        for (sampling, allowance) in [(Sampling::Nearest, 1), (Sampling::Linear, 2)] {
            for lit in [true, false] {
                for reveals in [true, false] {
                    let scene = with_quads(&scene(), |quad| Quad {
                        sampling,
                        light: quad.light.filter(|_| lit),
                        reveal: if reveals { quad.reveal } else { Reveal::None },
                        ..quad
                    });
                    let scene = scene.unwrap();
                    assert_matches_reference_with_allowance(&scene, &resources, allowance);
                }
            }
        }
    }

    #[test]
    fn scenes_without_a_light_field_have_relief_too() {
        let scene = scene();
        let unlit = SceneBundle::from_tables(
            1,
            0,
            scene.viewport(),
            [0.0, 0.0, 0.0, 1.0],
            SceneTables {
                reliefs: scene.reliefs().to_vec(),
                ..SceneTables::default()
            },
            scene.quads().iter().map(|quad| Quad {
                light: None,
                ..*quad
            }),
            SceneLimits::default(),
        )
        .unwrap();
        assert!(unlit.light().is_none());
        assert_matches_reference(&unlit, &relief_provider().unwrap());
    }

    #[test]
    fn relief_draws_under_bloom_and_beside_an_interface() {
        let bloom = Bloom {
            threshold: 0.4,
            strength: 1.0,
            radius: 6.0,
        };
        let scene = with_quads(&scene(), |quad| Quad {
            layer: if quad.semantic_id.0 == 7 {
                Layer::Interface
            } else {
                quad.layer
            },
            ..quad
        });
        let scene = scene.unwrap().with_bloom(Some(bloom)).unwrap();
        assert_matches_reference(&scene, &relief_provider().unwrap());
    }

    #[test]
    fn a_level_map_draws_the_same_bytes_as_none() {
        let scene = scene();
        let viewport = scene.viewport();
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(viewport.width, viewport.height))
        else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        // One renderer draws scenes with and without relief in turn.
        let mut draw = |scene: &SceneBundle| {
            renderer
                .render(RenderRequest {
                    scene,
                    resources: relief_provider().unwrap(),
                })
                .unwrap()
        };
        let none = with_quads(&scene, |quad| Quad {
            relief: None,
            ..quad
        })
        .unwrap();
        let bent = draw(&scene);
        assert_eq!(bent.metrics.resource_requests, 2);
        let without = draw(&none);
        let level = draw(&leveled(&scene).unwrap());
        assert_eq!(level.rgba8, without.rgba8);
        let again = draw(&scene);
        assert_eq!(again.rgba8, bent.rgba8);
        assert_ne!(again.rgba8, without.rgba8);
        assert_eq!(again.metrics.resource_requests, 0);
        assert_eq!(again.metrics.vertex_allocation_bytes, 0);
    }

    #[test]
    fn whole_worlds_with_relief_match_the_reference() {
        let resources = world_provider().unwrap();
        // Heights of a coarse, uneven pattern, as large as any frame.
        let side = 128_u32;
        let heights = (0..side * side)
            .map(|index| f32::from(u8::try_from(index * 37 % 101 / 25).unwrap()))
            .collect::<Vec<_>>();
        let map = tilewright_render_resources::relief_from_heights(
            &heights,
            side,
            side,
            tilewright_render_resources::HeightRelief::default(),
        )
        .unwrap();
        let resource_digest = digest_of(&map.envelope());
        resources
            .insert(ResourceId(900), 1, map.envelope())
            .unwrap();
        let relief = QuadRelief {
            resource_id: ResourceId(900),
            resource_revision: 1,
            resource_digest,
            origin: [3, 5],
            ways: [
                [
                    [-2.0, 1.0, 1.0, 1.0],
                    [0.0, 1.0, 0.5, 0.5],
                    [0.0, 0.0, 1.0, 2.0],
                ],
                [
                    [1.0, 1.0, 1.0, 1.0],
                    [0.0, 1.0, 0.5, 0.5],
                    [0.0, 0.0, 1.0, 2.0],
                ],
                [
                    [1.0, -2.0, 1.0, 1.0],
                    [0.0, 1.0, 0.5, 0.5],
                    [0.5, 0.0, 1.0, 2.0],
                ],
                [
                    [-2.0, -2.0, 1.0, 1.0],
                    [0.0, 1.0, 0.5, 0.5],
                    [0.0, 0.0, 1.0, 2.0],
                ],
            ],
        };
        for world in [
            lit_show_through_world_scene(224, 160).unwrap(),
            sky_world_scene(256, 192).unwrap(),
        ] {
            let mut count = 0;
            let scene = SceneBundle::from_tables(
                world.revision(),
                world.clock_millis(),
                world.viewport(),
                world.clear_color(),
                SceneTables {
                    light: world.light().cloned(),
                    reliefs: vec![relief],
                    lines: world.lines().to_vec(),
                    cover: None,
                },
                world.quads().iter().map(|quad| {
                    let plain = quad.glow.is_none() && !quad.spot && quad.water.is_none();
                    count += u32::from(plain);
                    Quad {
                        relief: plain.then_some(0),
                        ..*quad
                    }
                }),
                SceneLimits::default(),
            );
            assert!(count > 10);
            assert_matches_reference(&scene.unwrap(), &resources);
        }
    }

    #[test]
    fn failures_come_in_the_order_of_the_reference() {
        let scene = scene();
        let viewport = scene.viewport();
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(viewport.width, viewport.height))
        else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        let origin =
            |origin| with_reliefs(&scene, |relief| QuadRelief { origin, ..relief }).unwrap();
        let provider = |ids: &[ResourceId]| {
            let provider = Arc::new(FakeResourceProvider::default());
            for id in ids {
                let bytes = match *id {
                    RELIEF_ART_ID => relief_art(),
                    RELIEF_MAP_ID => relief_map().unwrap(),
                    _ => level_map(),
                };
                provider.insert(*id, 1, bytes).unwrap();
            }
            provider
        };
        let all = [RELIEF_ART_ID, RELIEF_MAP_ID, LEVEL_MAP_ID];
        // Two things are wrong in each of these. Textures of particles come
        // before any quad's, and a quad's art before its map.
        let large = TextureRect::whole(4_000, 1);
        let map = scene.reliefs()[0].texture();
        let particle = Particle {
            center: [60, 60],
            half: [60, 60],
            turn: Particle::UPRIGHT,
            color: [255; 4],
            shine: 0,
            shape: ParticleShape::Art(large),
        };
        let run = ParticleRun {
            quads: 1,
            count: 1,
            texture: Some(ParticleTexture {
                resource_id: map.0,
                resource_revision: map.1,
                resource_digest: map.2,
            }),
        };
        let limits = SceneLimits::default();
        let run_first = scene
            .clone()
            .with_particles(vec![particle], vec![run], limits);
        let art_first = with_quads(&scene, |quad| Quad {
            frame: Some(large),
            ..quad
        });
        // The map of a run's first quad comes before the art of its second.
        let map_first = row(vec![scene.reliefs()[0]], &[Some(0), None], |quad| Quad {
            frame: quad.relief.map_or(Some(large), |_| quad.frame),
            ..quad
        });
        for (scene, resources) in [
            (&run_first.unwrap(), provider(&[RELIEF_MAP_ID])),
            (&art_first.unwrap(), provider(&[RELIEF_ART_ID])),
            (&map_first, provider(&[RELIEF_ART_ID])),
            (&scene, provider(&[RELIEF_ART_ID])),
            (&scene, provider(&[RELIEF_MAP_ID])),
            (&origin([40, 0]), provider(&all)),
            (&origin([40, 0]), provider(&[RELIEF_ART_ID])),
        ] {
            let expected = reference_error(scene, &resources);
            let request = RenderRequest {
                scene,
                resources: resources.clone(),
            };
            let error = renderer.render(request).unwrap_err();
            assert!(matches!(error, Error::Resource(_)));
            assert_eq!(error, expected);
        }
        // A map in the cache is checked as one that is not.
        let request = |scene| RenderRequest {
            scene,
            resources: provider(&all),
        };
        renderer.render(request(&scene)).unwrap();
        let outside = origin([40, 0]);
        assert_eq!(
            renderer.render(request(&outside)).unwrap_err(),
            reference_error(&outside, &provider(&all))
        );
    }

    /// A map as large as the relief art's, of blocks of these texels.
    fn blocks(leans: [[u8; 2]; 4]) -> Vec<u8> {
        let mut bytes = b"ATX1".to_vec();
        bytes.extend_from_slice(&48_u32.to_le_bytes());
        bytes.extend_from_slice(&24_u32.to_le_bytes());
        for y in 0..24 {
            for x in 0..48 {
                let [right, up] = leans[x / 3 % 2 + y / 3 % 2 * 2];
                bytes.extend_from_slice(&[right, up, 0, 255]);
            }
        }
        bytes
    }

    const OTHER_MAP: ResourceId = ResourceId(404);

    /// The relief scene's resources, and this map.
    fn with_map(map: Vec<u8>) -> (Arc<FakeResourceProvider>, QuadRelief) {
        let relief = QuadRelief {
            resource_id: OTHER_MAP,
            resource_digest: digest_of(&map),
            ..scene().reliefs()[0]
        };
        let resources = relief_provider().unwrap();
        resources.insert(OTHER_MAP, 1, map).unwrap();
        (resources, relief)
    }

    /// The relief scene's first quad once for each entry, side by side in
    /// rows of five, with an ID and order by its place.
    fn row(
        reliefs: Vec<QuadRelief>,
        places: &[Option<u32>],
        change: impl Fn(Quad) -> Quad,
    ) -> SceneBundle {
        let base = scene();
        let art = *base.quads().iter().find(|q| q.semantic_id.0 == 1).unwrap();
        let quads = (0_u8..).zip(places).map(|(index, relief)| {
            let [left, top] = [f32::from(index % 5) * 34.0, f32::from(index / 5) * 34.0];
            change(Quad {
                semantic_id: SemanticId(u32::from(index) + 1),
                painter_order: u32::from(index),
                positions: art.positions.map(|[x, y]| [x + left, y + top]),
                color: [1.0, 1.0 - f32::from(index) * 0.1, 1.0, 1.0],
                relief: *relief,
                ..art
            })
        });
        SceneBundle::from_tables(
            1,
            999,
            base.viewport(),
            [0.0, 0.0, 0.0, 1.0],
            SceneTables {
                reliefs,
                ..SceneTables::default()
            },
            quads,
            SceneLimits::default(),
        )
        .unwrap()
    }

    /// Batches with and without relief in turns, and two maps on the same art.
    #[test]
    fn neighbours_draw_with_their_own_map_or_none() {
        let (resources, other) = with_map(blocks([[230, 128], [128, 230], [26, 128], [128, 26]]));
        let reliefs = vec![scene().reliefs()[0], other];
        let places = [None, Some(0), None, Some(0), Some(1), None];
        assert_matches_reference(&row(reliefs, &places, |quad| quad), &resources);
    }

    /// Runs of two pictures, each with a map of its own size and leans, on some
    /// quads of the run or on all.
    #[test]
    fn runs_of_other_art_draw_with_their_own_maps() {
        let (resources, other) = with_map(blocks([[230, 128], [128, 230], [26, 128], [128, 26]]));
        // A picture and a map larger than the scene's.
        let texels = |change: u32| {
            let texels = (0..60 * 40).map(|index| {
                let [red, green, blue, _] =
                    (index * change).wrapping_mul(2_654_435_761).to_le_bytes();
                [red, green, blue, 255]
            });
            tilewright_render_testkit::texture_envelope(60, 40, &texels.collect::<Vec<_>>())
        };
        let ((art, art_digest), (map, map_digest)) = (texels(1), texels(7));
        let bytes = [&art, &map].map(|envelope| envelope.len() as u64 - 12);
        resources.insert(ResourceId(501), 1, art).unwrap();
        resources.insert(ResourceId(502), 1, map).unwrap();
        let large = QuadRelief {
            resource_id: ResourceId(502),
            resource_digest: map_digest,
            origin: [0; 2],
            ways: [[[2.0, -1.0, 0.5, 1.0]; 3]; 4],
            ..other
        };
        let first = scene().reliefs()[0];
        // Its last quad's part reaches to the end of the map, for which the frame
        // before is too large.
        let corner = QuadRelief {
            origin: [10, 10],
            ..large
        };
        let places = [Some(0), Some(1), None, None, Some(2), Some(3)];
        let scene = row(vec![first, other, large, corner], &places, |quad| {
            if quad.semantic_id.0 <= 3 {
                return quad;
            }
            Quad {
                resource_id: ResourceId(501),
                resource_digest: art_digest,
                frame: (quad.semantic_id.0 != 5).then_some(TextureRect {
                    x: 7,
                    y: 5,
                    width: 50,
                    height: 30,
                }),
                ..quad
            }
        });
        assert_matches_reference(&scene, &resources);
        let viewport = scene.viewport();
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(viewport.width, viewport.height))
        else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        let scene = &scene;
        let frame = renderer.render(RenderRequest { scene, resources }).unwrap();
        let small = [relief_art(), relief_map().unwrap(), blocks([[0; 2]; 4])];
        let small = small.map(|envelope| envelope.len() as u64 - 12);
        // The least light field there is comes with every relief. It is dark, so
        // nothing of it is written.
        assert_eq!(frame.metrics.resource_requests, 5);
        assert_eq!(
            frame.metrics.uploaded_bytes,
            bytes.iter().chain(&small).sum::<u64>()
        );
    }

    /// Particles change what a pass has bound, and split the batches.
    #[test]
    fn particles_between_quads_with_relief_match_the_reference() {
        let resources = relief_provider().unwrap();
        let first = scene().reliefs()[0].texture();
        for lit in [true, false] {
            let scene = with_quads(&scene(), |quad| Quad {
                light: quad.light.filter(|_| lit),
                ..quad
            });
            let scene = scene.unwrap();
            let world = scene.world_quads();
            // One behind every quad and one before all, in turn a spot and
            // a piece of the first map.
            let runs = (0..=world).map(|quads| ParticleRun {
                quads,
                count: 1,
                texture: (quads % 2 == 1).then_some(ParticleTexture {
                    resource_id: first.0,
                    resource_revision: first.1,
                    resource_digest: first.2,
                }),
            });
            let particles = (0_i32..).zip(0..=world).map(|(index, quads)| Particle {
                center: [index * 150 + 60, index * 90 + 60],
                half: [160, 120],
                turn: Particle::turn_toward([3.0, 1.0]),
                color: [250, 180, 90, 200],
                shine: 100,
                shape: if quads % 2 == 1 {
                    ParticleShape::Art(TextureRect {
                        x: 1,
                        y: 2,
                        width: 5,
                        height: 4,
                    })
                } else {
                    ParticleShape::Spot
                },
            });
            let plain = scene.clone();
            let limits = SceneLimits::default();
            let scene = scene.with_particles(particles.collect(), runs.collect(), limits);
            let scene = scene.unwrap();
            assert_matches_reference(&scene, &resources);
            assert_ne!(
                reference_frame(&scene, &resources).unwrap().rgba8,
                reference_frame(&plain, &resources).unwrap().rgba8
            );
        }
    }

    /// Texels that lean further than 1, steep points at a share of 2, lights
    /// nearer than any that counts, and the clocked colours of effects.
    #[test]
    fn limits_match_the_reference() {
        let (resources, map) = with_map(blocks([[255, 255], [1, 1], [255, 128], [60, 200]]));
        let near = |long: f32| {
            [
                [long, 0.0, 0.0, 2.0],
                [0.0, long, 0.0, 1.5],
                [0.0, 0.0, long, 2.0],
            ]
        };
        let reliefs = [
            [
                [3.0, 0.5, 0.0, 2.0],
                [-3.0, 3.0, 0.1, 2.0],
                [0.0, -1.0, 1.0, 2.0],
            ],
            near(0.03),
            near(0.09),
        ]
        .map(|ways| QuadRelief {
            ways: [ways; 4],
            ..map
        });
        for layer in [Layer::World, Layer::Effect] {
            let places = [Some(0), Some(1), Some(2)];
            let scene = row(reliefs.to_vec(), &places, |quad| Quad { layer, ..quad });
            assert_matches_reference(&scene, &resources);
        }
    }

    /// Mirrored by its corners, a slanted quad winds the other way.
    #[test]
    fn quads_mirrored_by_their_positions_match_the_reference() {
        let slanted = with_quads(&scene(), |quad| {
            let [first, second, third, fourth] = quad.positions;
            Quad {
                positions: if quad.semantic_id.0 == 4 {
                    [second, first, fourth, third]
                } else {
                    quad.positions
                },
                // Linear art may differ by more than a step.
                sampling: Sampling::Nearest,
                ..quad
            }
        });
        // Other lights at each corner, one of them behind the art.
        let corners = [
            [2.0, 0.5, 0.5],
            [-1.0, 1.0, 0.5],
            [-2.0, -2.0, -0.5],
            [0.5, -1.0, 0.5],
        ];
        let slanted = with_reliefs(&slanted.unwrap(), |relief| QuadRelief {
            ways: corners.map(|[right, up, out]| [[right, up, out, 1.0]; 3]),
            ..relief
        });
        assert_matches_reference(&slanted.unwrap(), &relief_provider().unwrap());
    }

    /// Linear art is rounded across and then down, and each time a tie can go
    /// to the next byte on some cards: 2 steps. Shade, light and relief each
    /// multiply them by up to 2.
    #[test]
    fn straight_linear_art_stays_within_the_documented_steps() {
        // With 33 texels a real card comes near all three bounds; with 48 it
        // stays at half of them.
        let side = 33_u32;
        let noise = |index: u32| (index.wrapping_mul(2_654_435_761) >> 13).to_le_bytes()[0];
        let mut art = b"ATX1".to_vec();
        art.extend_from_slice(&side.to_le_bytes());
        art.extend_from_slice(&side.to_le_bytes());
        for index in 0..side * side {
            // Neighbours differ by 2, which makes ties both ways where the
            // art is drawn twice as large. Dark, so that nothing is cut off
            // at white.
            let ties = u8::from(index % 2 == 1) * 2 + u8::from(index / side % 2 == 1) * 2;
            art.extend((0..3).map(|channel| noise(index * 3 + channel) / 32 * 4 + ties));
            art.push(255);
        }
        let heights = (0..side * side)
            .map(|index| f32::from(noise(index + 9_001)) / 128.0)
            .collect::<Vec<_>>();
        let map = tilewright_render_resources::relief_from_heights(
            &heights,
            side,
            side,
            tilewright_render_resources::HeightRelief::default(),
        )
        .unwrap()
        .envelope();
        let resources = Arc::new(FakeResourceProvider::default());
        let base = scene();
        let quad = Quad {
            resource_id: ResourceId(1),
            resource_digest: digest_of(&art),
            frame: None,
            sampling: Sampling::Linear,
            ..base.quads()[0]
        };
        let relief = QuadRelief {
            resource_id: OTHER_MAP,
            resource_digest: digest_of(&map),
            origin: [0; 2],
            ..base.reliefs()[0]
        };
        resources.insert(ResourceId(1), 1, art).unwrap();
        resources.insert(OTHER_MAP, 1, map).unwrap();
        // Light 2 everywhere.
        let light = LightField::new(1, 1, 1, 2, vec![[u16::MAX, u16::MAX, u16::MAX, 0]; 8]);
        let light = Arc::new(light.unwrap());
        for (shade, lit, allowance) in [(1.0, false, 4), (2.0, false, 8), (2.0, true, 16)] {
            let lamps = [[1.0, 0.25], [-0.5, 1.0], [-1.0, -0.75], [0.25, -1.0]];
            let quads = (0_u8..).zip(lamps).map(|(index, _)| {
                let [left, top] = [index % 2, index / 2].map(|at| 8.0 + f32::from(at) * 66.0);
                let [right, bottom] = [left + 66.0, top + 66.0];
                Quad {
                    semantic_id: SemanticId(u32::from(index) + 1),
                    positions: [[left, top], [right, top], [right, bottom], [left, bottom]],
                    shade: [shade; 4],
                    light: lit.then_some(QuadLight {
                        level: 0,
                        tiles: [0, 0, 1, 1],
                        at: [[0.5, 0.5, 0.0]; 4],
                        cover: QuadCover::NONE,
                    }),
                    relief: Some(u32::from(index)),
                    ..quad
                }
            });
            let scene = SceneBundle::from_tables(
                1,
                0,
                Viewport {
                    width: 208,
                    height: 208,
                    scale_milli: 1_000,
                },
                [0.0, 0.0, 0.0, 1.0],
                SceneTables {
                    light: lit.then(|| light.clone()),
                    reliefs: lamps
                        .map(|[right, up]| QuadRelief {
                            ways: [[[right, up, 0.5, 2.0]; 3]; 4],
                            ..relief
                        })
                        .to_vec(),
                    ..SceneTables::default()
                },
                quads,
                SceneLimits::default(),
            );
            assert_matches_reference_with_allowance(&scene.unwrap(), &resources, allowance);
        }
    }

    /// A scene's cached maps stay when a full cache makes room for its art.
    #[test]
    fn needed_maps_are_not_evicted() {
        let scene = scene();
        let viewport = scene.viewport();
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(viewport.width, viewport.height))
        else {
            eprintln!("skipping GPU cache test: no supported adapter");
            return;
        };
        let resources = relief_provider().unwrap();
        let request = RenderRequest {
            scene: &scene,
            resources,
        };
        let expected = renderer.render(request.clone()).unwrap().rgba8;
        // Forget the art, and fill the cache with textures nobody needs.
        let art = scene.quads()[0].texture();
        let entry = renderer.textures.remove(&art).unwrap();
        assert_eq!(renderer.textures.len(), 1);
        for index in 1..crate::MAXIMUM_CACHED_TEXTURES as u64 {
            renderer.textures.insert(
                (ResourceId(1_000 + index), 1, art.2),
                crate::TextureCacheEntry {
                    image: entry.image.clone(),
                    nearest: entry.nearest.clone(),
                    linear: entry.linear.clone(),
                },
            );
        }
        let frame = renderer.render(request).unwrap();
        assert_eq!(frame.rgba8, expected);
        assert_eq!(frame.metrics.resource_requests, 1);
        assert_eq!(renderer.textures.len(), 2);
    }
}
