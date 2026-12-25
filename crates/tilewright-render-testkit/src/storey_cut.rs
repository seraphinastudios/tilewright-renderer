// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world whose floors cut off what stands under them.

use crate::world::{GRASS, PILLAR, SAND, STONE, compiled};
use crate::world_texture;
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Camera, ContactShadow, GlowEffect, HeightField, Level, ObjectFace, Projection,
    RetainedWorld, TextureRef, WorldObject, WorldView,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// A house with an upper floor and a deck beside it. Under them stand tall
/// pillars, one glowing, one turned and one half outside, and a block.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn storey_cut_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&storey_cut_world_view(width, height))
}

pub(crate) fn storey_cut_world_view(width: u32, height: u32) -> WorldView {
    let ground = |id, tile, texture| {
        WorldObject::new(
            SemanticId(id),
            tile,
            1,
            Anchor::Ground,
            world_texture(texture),
        )
    };
    let pillar = |id, tile, scale| WorldObject {
        scale,
        ..WorldObject::new(
            SemanticId(id),
            tile,
            3,
            Anchor::Standing,
            world_texture(PILLAR),
        )
    };
    let lawn = (0..7).flat_map(|y| (0..7).map(move |x| [x, y]));
    let floor = (1..4).flat_map(|y| (1..4).map(move |x| [x, y]));
    let mut objects: Vec<_> = (1..)
        .zip(lawn)
        .map(|(id, tile)| ground(id, tile, GRASS))
        .collect();
    objects.extend((101..).zip(floor).map(|(id, tile)| WorldObject {
        level: 1,
        ..ground(id, tile, SAND)
    }));
    objects.extend((201..).zip(1..4).map(|(id, y)| WorldObject {
        surface: 1,
        ..ground(id, [5, y], SAND)
    }));
    objects.extend([
        WorldObject {
            glow: Some(GlowEffect {
                color: [1.0, 0.75, 0.25, 0.5],
                radius_px: 6.0,
                pulse_millis: 0,
            }),
            contact: Some(ContactShadow {
                radius: 0.5,
                strength: 0.75,
            }),
            ..pillar(301, [3, 3], [1.0, 2.0])
        },
        WorldObject {
            rotation_degrees: 15.0,
            ..pillar(302, [2, 3], [2.0, 2.0])
        },
        WorldObject {
            footprint: [2, 2],
            ..pillar(303, [3, 1], [4.0, 2.0])
        },
        pillar(304, [5, 2], [1.0, 1.0]),
        WorldObject {
            level: 1,
            ..pillar(305, [2, 2], [1.0, 1.0])
        },
        pillar(306, [5, 5], [1.0, 2.0]),
        WorldObject {
            faces: block(world_texture(STONE), 52.0),
            ..pillar(307, [1, 3], [1.0, 1.0])
        },
    ]);
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.5, 3.0],
        zoom: 1.0,
        width,
        height,
        sampling: Sampling::Nearest,
    };
    let deck = HeightField {
        origin: [5, 1],
        width: 1,
        height: 3,
        heights: vec![Some(30); 3],
    };
    let storey = Level {
        elevation: 40,
        heights: HeightField::empty(),
    };
    WorldView {
        revision: 1,
        clear_color: [0.05, 0.05, 0.08, 1.0],
        ground_layer_ranks: 2,
        cut_at_floors: true,
        surfaces: BTreeMap::from([((0, 1), Arc::new(deck))]),
        levels: BTreeMap::from([(1, Arc::new(storey))]),
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

/// A block over a whole tile: its two sides towards the viewer and its top.
fn block(texture: TextureRef, height: f32) -> Vec<ObjectFace> {
    let face = |corners| ObjectFace {
        texture,
        rect: None,
        corners,
        uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        normals: [[0.0; 3]; 4],
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: [0, 0],
    };
    vec![
        face([
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, height],
            [0.0, 1.0, height],
        ]),
        face([
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, height],
            [1.0, 1.0, height],
        ]),
        face([
            [0.0, 0.0, height],
            [1.0, 0.0, height],
            [1.0, 1.0, height],
            [0.0, 1.0, height],
        ]),
    ]
}

#[cfg(test)]
mod tests {
    use super::block;
    use crate::world::GRASS;
    use crate::{
        FakeResourceProvider, ReferenceRenderer, offscreen_target, texture_envelope,
        world_provider, world_texture,
    };
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_world::{
        Anchor, Camera, CornerRule, HeightField, Level, Projection, RetainedWorld, Stretch,
        TextureRef, WorldObject, WorldView, compile,
    };
    use tilewright_scene::{ResourceId, Sampling, SceneLimits, SemanticId};

    const ART: u32 = 900;
    const STOREY: i32 = 50;

    fn render(view: &WorldView, resources: &Arc<FakeResourceProvider>) -> FrameOutput {
        let scene = compile(view, SceneLimits::default()).unwrap();
        ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: resources.clone(),
            })
            .unwrap()
    }

    /// One solid picture beside the corpus's own.
    fn solid(width: u32, height: u32) -> (TextureRef, Arc<FakeResourceProvider>) {
        let pixels = vec![[200, 90, 40, 255]; (width * height) as usize];
        let (bytes, digest) = texture_envelope(width, height, &pixels);
        let resources = world_provider().unwrap();
        resources.insert(ResourceId(900), 1, bytes).unwrap();
        let texture = TextureRef {
            id: ResourceId(900),
            revision: 1,
            digest,
            width,
            height,
        };
        (texture, resources)
    }

    /// Floors of level 1 on `tiles`, over nothing but a bright background.
    fn floors(tiles: &[[i64; 2]], zoom: f32, center: [f64; 2]) -> WorldView {
        let camera = Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center,
            zoom,
            width: 420,
            height: 420,
            sampling: Sampling::Nearest,
        };
        let mut view = RetainedWorld::new(camera, SceneLimits::default()).view();
        view.revision = 1;
        view.clear_color = [1.0, 0.0, 1.0, 1.0];
        view.ground_layer_ranks = 2;
        view.cut_at_floors = true;
        let level = Level {
            elevation: STOREY,
            heights: HeightField::empty(),
        };
        view.levels.insert(1, Arc::new(level));
        view.objects = (1..)
            .zip(tiles)
            .map(|(id, tile)| WorldObject {
                level: 1,
                ..WorldObject::new(
                    SemanticId(id),
                    *tile,
                    1,
                    Anchor::Ground,
                    world_texture(GRASS),
                )
            })
            .collect();
        view
    }

    /// Asserts that `art` shows under the floors right up to their edge and
    /// nowhere above it, and that it hides no pixel of them.
    fn ends_at_the_floor(
        view: &WorldView,
        art: &WorldObject,
        resources: &Arc<FakeResourceProvider>,
        case: &str,
    ) {
        let floors = render(view, resources);
        let mut scene = view.clone();
        scene.objects.push(art.clone());
        let both = render(&scene, resources);
        scene.objects = vec![art.clone()];
        let alone = render(&scene, resources);
        scene.objects = view.objects.clone();
        scene.objects.push(art.clone());
        scene.cut_at_floors = false;
        let before = render(&scene, resources);
        let (width, height) = (view.camera.width as usize, view.camera.height as usize);
        let count = |frame: &FrameOutput| {
            let ids = frame.semantic_ids.iter();
            ids.filter(|id| **id == ART).count()
        };
        assert!(count(&both) > 100, "{case}: nothing shows");
        assert!(count(&before) > count(&both), "{case}: nothing is cut");
        for x in 0..width {
            let column = (0..height).map(|y| y * width + x);
            let lowest = column.clone().rfind(|at| floors.semantic_ids[*at] != 0);
            let Some(lowest) = lowest else { continue };
            for at in column {
                let place = [x, at / width];
                let floor = floors.semantic_ids[at];
                let expected = if floor != 0 {
                    floor
                } else if at > lowest {
                    alone.semantic_ids[at]
                } else {
                    0
                };
                assert_eq!(both.semantic_ids[at], expected, "{case}: {place:?}");
                let same = if floor != 0 { &floors } else { &alone };
                if expected != 0 {
                    let color = |frame: &FrameOutput| frame.rgba8[at * 4..at * 4 + 4].to_vec();
                    assert_eq!(color(&both), color(same), "{case}: colour at {place:?}");
                }
            }
        }
    }

    const ZOOMS: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 0.75];

    /// Floors behind tile (3, 3) and to both sides of it.
    fn hall() -> Vec<[i64; 2]> {
        let tiles = (0..7).flat_map(|y| (0..7).map(move |x| [x, y]));
        tiles.filter(|[x, y]| x + y <= 6).collect()
    }

    #[test]
    fn art_goes_on_right_up_to_the_floor_above_it() {
        let tile = [3, 3];
        for zoom in ZOOMS {
            for center in [[3.0, 3.0], [3.3, 2.9]] {
                for around in [vec![tile], hall()] {
                    let view = floors(&around, zoom, center);
                    for (width, height) in [(26, 96), (48, 74), (16, 90), (110, 90)] {
                        if width > 48 && around.len() == 1 {
                            continue;
                        }
                        let (texture, resources) = solid(width, height);
                        let art =
                            WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture);
                        let case = format!("{width}x{height} {zoom} {center:?} {}", around.len());
                        ends_at_the_floor(&view, &art, &resources, &case);
                    }
                }
            }
        }
    }

    #[test]
    fn shapes_go_on_right_up_to_the_floor_above_them() {
        let tile = [3, 3];
        let (texture, resources) = solid(48, 48);
        for zoom in ZOOMS {
            for center in [[3.0, 3.0], [3.3, 2.9]] {
                for around in [vec![tile], hall()] {
                    let view = floors(&around, zoom, center);
                    for height in [50.0, 80.0] {
                        let art = WorldObject {
                            faces: block(texture, height),
                            ..WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture)
                        };
                        let case = format!("{height} {zoom} {center:?} {}", around.len());
                        ends_at_the_floor(&view, &art, &resources, &case);
                    }
                }
            }
        }
    }

    #[test]
    fn large_art_goes_on_right_up_to_every_floor_above_it() {
        for zoom in ZOOMS {
            // As wide as the footprint, to both sides of its front corner.
            for (footprint, aside) in [([2, 2], 0.0), ([3, 1], -24.0), ([1, 3], 24.0)] {
                let (texture, resources) = solid(96, 120);
                let [x, y] = footprint.map(i64::from);
                let art = WorldObject {
                    footprint,
                    offset_px: [aside, 0.0],
                    ..WorldObject::new(
                        SemanticId(ART),
                        [4 - x, 4 - y],
                        3,
                        Anchor::Standing,
                        texture,
                    )
                };
                // No floor lies before its rear tiles: it draws after those.
                let mut tiles = hall();
                tiles.retain(|[x, y]| *x <= 3 && *y <= 3);
                let view = floors(&tiles, zoom, [3.0, 3.0]);
                ends_at_the_floor(&view, &art, &resources, &format!("{footprint:?} {zoom}"));
            }
        }
    }

    #[test]
    fn art_goes_on_right_up_to_a_floor_that_bends() {
        let (texture, resources) = solid(48, 100);
        for zoom in ZOOMS {
            let mut view = floors(&hall(), zoom, [3.0, 3.0]);
            view.stretch = Stretch {
                rule: CornerRule::Max,
                cliff_threshold: Some(8),
                linked_corners: true,
                ..Stretch::default()
            };
            let heights = (0..7).flat_map(|y| (0..7).map(move |x| Some(4 * ((x * 2 + y) % 3))));
            let level = Level {
                elevation: STOREY,
                heights: HeightField {
                    origin: [0, 0],
                    width: 7,
                    height: 7,
                    heights: heights.collect(),
                },
            };
            view.levels.insert(1, Arc::new(level));
            for tile in [[3, 3], [4, 2], [2, 4]] {
                let art = WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture);
                ends_at_the_floor(&view, &art, &resources, &format!("{tile:?} {zoom}"));
            }
        }
    }
}
