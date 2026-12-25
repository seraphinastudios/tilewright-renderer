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
    LightField::new(1, 1, 1, 2, vec![[0; 4]; 8])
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
    use tilewright_render_api::{Error, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        FakeResourceProvider, LEVEL_MAP_ID, RELIEF_ART_ID, RELIEF_MAP_ID, ReferenceRenderer,
        digest_of, level_map, leveled, lit_show_through_world_scene, offscreen_target, relief_art,
        relief_map, relief_provider, relief_scene, sky_world_scene, with_quads, with_reliefs,
        world_provider,
    };
    use tilewright_scene::{
        Bloom, Quad, QuadRelief, ResourceId, Reveal, Sampling, SceneBundle, SceneTables,
    };

    fn reference_error(scene: &SceneBundle, resources: &Arc<FakeResourceProvider>) -> Error {
        let viewport = scene.viewport();
        ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height))
            .unwrap()
            .render(RenderRequest {
                scene,
                resources: resources.clone(),
            })
            .unwrap_err()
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
                light: None,
                reliefs: scene.reliefs().to_vec(),
            },
            scene.quads().iter().map(|quad| Quad {
                light: None,
                ..*quad
            }),
            tilewright_scene::SceneLimits::default(),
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
                tilewright_scene::Layer::Interface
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
                },
                world.quads().iter().map(|quad| {
                    let plain = quad.glow.is_none() && !quad.spot && quad.water.is_none();
                    count += u32::from(plain);
                    Quad {
                        relief: plain.then_some(0),
                        ..*quad
                    }
                }),
                tilewright_scene::SceneLimits::default(),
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
        for (scene, resources) in [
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
}
