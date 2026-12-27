// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world with more than one surface on its level.

use crate::world::{GRASS, ORB, PILLAR, SAND, compiled};
use crate::world_texture;
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Camera, ContactShadow, CornerRule, HeightField, Projection, RetainedWorld, SlopeLight,
    Stretch, WorldObject, WorldView,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// A road that bends over flat ground, with pillars on it, under it and beside
/// it, each with its contact shadow.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn surfaces_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&surfaces_world_view(width, height))
}

pub(crate) fn surfaces_world_view(width: u32, height: u32) -> WorldView {
    let rises = [0, 12, 24, 36, 48, 36, 24, 12, 0];
    let road = HeightField {
        origin: [2, 0],
        width: 2,
        height: 9,
        heights: rises.iter().flat_map(|height| [Some(*height); 2]).collect(),
    };
    let ground = |id, tile, surface, texture| WorldObject {
        surface,
        ..WorldObject::new(
            SemanticId(id),
            tile,
            1,
            Anchor::Ground,
            world_texture(texture),
        )
    };
    let below = (0..9).flat_map(|y| (0..6).map(move |x| [x, y]));
    let above = (0..9).flat_map(|y| (2..4).map(move |x| [x, y]));
    let mut objects: Vec<_> = (1..)
        .zip(below)
        .map(|(id, tile)| ground(id, tile, 0, GRASS))
        .chain(
            (101..)
                .zip(above)
                .map(|(id, tile)| ground(id, tile, 1, SAND)),
        )
        .collect();
    for (id, tile, surface, texture) in [
        (200, [2, 4], 1, PILLAR),
        (201, [3, 6], 1, PILLAR),
        (202, [2, 4], 0, PILLAR),
        (203, [4, 5], 0, PILLAR),
        (204, [1, 6], 0, ORB),
    ] {
        objects.push(WorldObject {
            surface,
            contact: Some(ContactShadow {
                radius: 0.4,
                strength: 0.75,
            }),
            ..WorldObject::new(
                SemanticId(id),
                tile,
                3,
                Anchor::Standing,
                world_texture(texture),
            )
        });
    }
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.0, 4.5],
        zoom: 1.0,
        width,
        height,
        sampling: Sampling::Nearest,
    };
    WorldView {
        revision: 1,
        clear_color: [0.05, 0.05, 0.08, 1.0],
        ground_layer_ranks: 2,
        stretch: Stretch {
            rule: CornerRule::Max,
            cliff_threshold: Some(12),
            linked_corners: true,
            ..Stretch::default()
        },
        slope_light: SlopeLight {
            strength: 0.75,
            ..SlopeLight::default()
        },
        surfaces: BTreeMap::from([((0, 1), Arc::new(road))]),
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

#[cfg(test)]
mod tests {
    use super::surfaces_world_view;
    use crate::ground_picture_tests::with_pictures;
    use crate::world::{GRASS, MEADOW, SAND};
    use crate::{
        FakeResourceProvider, ReferenceRenderer, offscreen_target, texture_envelope,
        world_provider, world_texture,
    };
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_world::{
        Anchor, Camera, CornerRule, HeightField, Projection, RetainedWorld, Stretch, TextureRef,
        WorldObject, WorldView, compile,
    };
    use tilewright_scene::{ResourceId, Sampling, SceneLimits, SemanticId};

    fn render(view: &WorldView) -> FrameOutput {
        render_with(view, world_provider().unwrap())
    }

    fn render_with(view: &WorldView, resources: Arc<FakeResourceProvider>) -> FrameOutput {
        let scene = compile(view, SceneLimits::default()).unwrap();
        ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources,
            })
            .unwrap()
    }

    /// How many pixels show each of the wanted objects.
    fn shown(frame: &FrameOutput, wanted: impl Fn(u32) -> bool) -> usize {
        let ids = frame.semantic_ids.iter();
        ids.filter(|id| wanted(**id)).count()
    }

    #[test]
    fn the_deck_cuts_nobody_on_it_and_hides_who_is_under_it() {
        let deck = |shown: u32| (101..=118).contains(&shown);
        for zoom in [1.0, 2.0] {
            let mut view = surfaces_world_view(576, 448);
            view.camera.zoom = zoom;
            let whole = render(&view);
            let mut alone = |id: u32| {
                let objects = std::mem::take(&mut view.objects);
                view.objects = objects.clone();
                view.objects.retain(|object| object.semantic_id.0 == id);
                let count = shown(&render(&view), |shown| shown == id);
                view.objects = objects;
                count
            };
            // Whole pillars on the road, and in front of it.
            for id in [200, 201, 203] {
                assert_eq!(shown(&whole, |shown| shown == id), alone(id), "{id}");
            }
            let hidden = alone(202);
            // Of somebody under the deck, only what no deck lies over shows.
            view.objects.retain(|object| object.semantic_id.0 != 202);
            let bare = render(&view);
            let pairs = || whole.semantic_ids.iter().zip(&bare.semantic_ids);
            let through = pairs().filter(|(with, without)| **with == 202 && deck(**without));
            assert_eq!(through.count(), 0);
            let under = pairs().filter(|(with, _)| **with == 202).count();
            assert!(under * 2 < hidden, "{under} {hidden}");
            // The ground shows beside the deck.
            assert!(shown(&whole, |shown| (1..=54).contains(&shown)) > 10_000);
            assert!(shown(&whole, deck) > 5_000);
        }
    }

    /// A road four tiles wide through flat ground or over it, and one person.
    #[allow(clippy::struct_excessive_bools)] // Cases of a test.
    struct Walk {
        /// The road's height row by row.
        rows: Vec<i32>,
        /// Whether the rows follow x instead of y.
        along_x: bool,
        /// Whether the road is a further surface.
        bridge: bool,
        stretch: Stretch,
        from_above: bool,
        /// The point of the picture between the feet, if not the default one.
        pivot: Option<[f32; 2]>,
        /// Whether all ground shows parts of a picture.
        pictured: bool,
    }

    /// A 26 × 46 person's picture beside the world's.
    fn person_picture() -> (TextureRef, Arc<FakeResourceProvider>) {
        let (bytes, digest) = texture_envelope(26, 46, &[[230, 60, 60, 255]; 26 * 46]);
        let resources = world_provider().unwrap();
        resources.insert(ResourceId(900), 1, bytes).unwrap();
        let picture = TextureRef {
            id: ResourceId(900),
            revision: 1,
            digest,
            width: 26,
            height: 46,
        };
        (picture, resources)
    }

    impl Walk {
        /// How many pixels of a 26 × 46 person show in `row` of the road, or
        /// before or behind it, moved by a part of a row and by `z`.
        #[allow(clippy::too_many_lines)]
        fn seen(&self, row: i64, on_road: bool, moved: f32, z: i32) -> usize {
            const PERSON: u32 = 5_000;
            let (picture, resources) = person_picture();
            let turned = |[across, along]: [i64; 2]| {
                if self.along_x {
                    [along, across]
                } else {
                    [across, along]
                }
            };
            let count = i64::try_from(self.rows.len()).unwrap();
            let (projection, art) = if self.from_above {
                (Projection::TopDown { tile_size: 16 }, MEADOW)
            } else {
                let (tile_width, tile_height) = (48, 24);
                (
                    Projection::Isometric {
                        tile_width,
                        tile_height,
                    },
                    GRASS,
                )
            };
            #[allow(clippy::cast_precision_loss)]
            let center = turned([4, row]).map(|value| value as f64);
            let camera = Camera {
                projection,
                center,
                zoom: 1.0,
                width: 100,
                height: 220,
                sampling: Sampling::Nearest,
            };
            let mut view = RetainedWorld::new(camera, SceneLimits::default()).view();
            view.revision = 1;
            view.ground_layer_ranks = 2;
            view.stretch = self.stretch;
            let further = u16::from(self.bridge);
            let piece = |tile, surface| WorldObject {
                surface,
                ..WorldObject::new(
                    SemanticId(1),
                    turned(tile),
                    1,
                    Anchor::Ground,
                    world_texture(art),
                )
            };
            // Only what can reach the person.
            for along in row - 4..=row + 5 {
                for across in -1..8 {
                    let road = (2..6).contains(&across) && (0..count).contains(&along);
                    let below = (self.bridge || !road).then_some(0);
                    let above = road.then_some(further);
                    for surface in below.into_iter().chain(above) {
                        let id = SemanticId(u32::try_from(view.objects.len()).unwrap() + 1);
                        let tile = piece([across, along], surface);
                        view.objects.push(WorldObject {
                            semantic_id: id,
                            ..tile
                        });
                    }
                }
            }
            let [width, height] = turned([4, count]);
            let heights = (0..height)
                .flat_map(|y| (0..width).map(move |x| turned([x, y])[1]))
                .map(|along| Some(self.rows[usize::try_from(along).unwrap()]))
                .collect();
            let field = HeightField {
                origin: turned([2, 0]),
                width: u32::try_from(width).unwrap(),
                height: u32::try_from(height).unwrap(),
                heights,
            };
            if self.bridge {
                view.surfaces.insert((0, 1), Arc::new(field));
            } else {
                view.heights = field;
            }
            let step = match (self.from_above, self.along_x) {
                (false, true) => [24.0, 12.0],
                (false, false) => [-24.0, 12.0],
                (true, true) => [16.0, 0.0],
                (true, false) => [0.0, 16.0],
            };
            let mut person = WorldObject {
                surface: if on_road { further } else { 0 },
                offset_px: step.map(|value: f32| value * moved),
                z,
                ..WorldObject::new(
                    SemanticId(PERSON),
                    turned([3, row]),
                    3,
                    Anchor::Standing,
                    picture,
                )
            };
            person.animation.frames[0].pivot = self.pivot;
            view.objects.push(person);
            if self.pictured {
                view = with_pictures(view);
            }
            let frame = render_with(&view, resources);
            shown(&frame, |id| id == PERSON)
        }
    }

    const ROAD: [i32; 18] = [
        0, 8, 16, 24, 32, 40, 48, 48, 48, 48, 48, 48, 40, 32, 24, 16, 8, 0,
    ];

    /// The road that rises and falls, and the same one flat, in every way.
    fn walks(from_above: bool, mut check: impl FnMut(&Walk, &Walk)) {
        for (along_x, bridge) in [(false, false), (false, true), (true, false), (true, true)] {
            for (rule, pictured) in [
                (CornerRule::Max, false),
                (CornerRule::Mean, false),
                (CornerRule::Mean, true),
            ] {
                let walk = |rows: &[i32]| Walk {
                    rows: rows.to_vec(),
                    along_x,
                    bridge,
                    stretch: Stretch {
                        rule,
                        cliff_threshold: Some(8),
                        linked_corners: true,
                        ..Stretch::default()
                    },
                    from_above,
                    pivot: None,
                    pictured,
                };
                check(&walk(&ROAD), &walk(&[0; 18]));
            }
        }
    }

    #[test]
    fn people_show_whole_on_every_row_of_a_road_that_rises_and_falls() {
        for from_above in [false, true] {
            walks(from_above, |road, flat| {
                let context = (road.along_x, road.bridge, road.stretch.rule);
                for row in 0..18 {
                    let seen = road.seen(row, true, 0.0, 0);
                    assert_eq!(seen, 26 * 46, "{context:?} {row}");
                }
                // So do they with their feet to one side of the picture.
                let pivoted = |walk: &Walk, row| {
                    let walk = Walk {
                        rows: walk.rows.clone(),
                        pivot: Some([9.0, 46.0]),
                        ..*walk
                    };
                    walk.seen(row, true, 0.0, 0)
                };
                for row in [1, 3, 8, 13, 16] {
                    assert_eq!(pivoted(road, row), 26 * 46, "{context:?} {row}");
                }
                // Halfway to the next row, as high as the ground is there.
                let feet = |row: i64| {
                    let row = usize::try_from(row).unwrap();
                    let next = ROAD.get(row + 1).copied().unwrap_or(0);
                    match road.stretch.rule {
                        _ if from_above => ROAD[row],
                        CornerRule::Max => ROAD[row].max(next),
                        _ => i32::midpoint(ROAD[row], next),
                    }
                };
                let whole = [0.45, -0.45].map(|moved| flat.seen(8, true, moved, 0));
                for (row, next, moved) in (0..17).flat_map(|row| {
                    let forth = (row, row + 1, 0.45_f32);
                    [forth, (row + 1, row, -0.45)]
                }) {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                    let z = ((feet(next) - feet(row)) as f32 * 0.45).round() as i32;
                    let seen = road.seen(row, true, moved, z);
                    let whole = whole[usize::from(moved < 0.0)];
                    // On the way, the edge of the tile after the next one is
                    // steeper than on flat ground, and may cut two rows more.
                    let missing = whole.saturating_sub(seen);
                    assert!(
                        missing <= 2 * 26,
                        "{context:?} {row} {moved}: {seen} of {whole}"
                    );
                }
            });
        }
    }

    #[test]
    fn a_bridge_cuts_nobody_on_the_banks_it_joins() {
        for from_above in [false, true] {
            walks(from_above, |road, flat| {
                for (row, moved, z) in [(-1, 0.0, 0), (-1, 0.45, 3), (18, 0.0, 0), (18, -0.45, 0)] {
                    let (seen, whole) = (
                        road.seen(row, false, moved, z),
                        flat.seen(row, false, moved, 0),
                    );
                    let missing = whole.saturating_sub(seen);
                    let allowed = if moved == 0.0 { 0 } else { 26 };
                    assert!(missing <= allowed, "{row} {moved}: {seen} of {whole}");
                }
            });
        }
    }

    /// A level bridge between two banks, over water 8 lower, with ground 8
    /// higher along one side of it.
    fn beside_a_bank(stretch: Stretch) -> WorldView {
        let camera = Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [6.0, 6.0],
            zoom: 1.0,
            width: 420,
            height: 260,
            sampling: Sampling::Nearest,
        };
        let mut view = RetainedWorld::new(camera, SceneLimits::default()).view();
        view.revision = 1;
        view.ground_layer_ranks = 2;
        view.stretch = stretch;
        let tiles = || (0..12_i64).flat_map(|y| (0..12_i64).map(move |x| [x, y]));
        let field = |height: &dyn Fn([i64; 2]) -> Option<i32>| HeightField {
            origin: [0, 0],
            width: 12,
            height: 12,
            heights: tiles().map(height).collect(),
        };
        let deck = |[x, y]: [i64; 2]| ((5..7).contains(&x) && (3..9).contains(&y)).then_some(0);
        view.heights = field(&|[x, y]| {
            let bank = if (4..8).contains(&y) { -8 } else { 0 };
            Some(if x >= 7 { 8 } else { bank })
        });
        view.surfaces.insert((0, 1), Arc::new(field(&deck)));
        for (id, tile) in (1..).zip(tiles()) {
            for (id, art, surface) in [(id, GRASS, 0), (id + DECK, SAND, 1)] {
                if surface == 0 || deck(tile).is_some() {
                    let texture = world_texture(art);
                    view.objects.push(WorldObject {
                        surface,
                        ..WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture)
                    });
                }
            }
        }
        view
    }

    const DECK: u32 = 1_000;

    #[test]
    fn nobody_makes_ground_show_through_a_bridge() {
        let (picture, resources) = person_picture();
        for (linked_corners, rule, pictured) in [
            (true, CornerRule::Max, false),
            (true, CornerRule::Mean, false),
            (false, CornerRule::Max, false),
            (false, CornerRule::Mean, false),
            (true, CornerRule::Mean, true),
            (false, CornerRule::Max, true),
        ] {
            let mut view = beside_a_bank(Stretch {
                rule,
                cliff_threshold: Some(8),
                linked_corners,
                ..Stretch::default()
            });
            if pictured {
                view = with_pictures(view);
            }
            let empty = render_with(&view, resources.clone());
            // On every tile near the bridge, and on each of its own.
            let below = (2..11).flat_map(|y| (3..10).map(move |x| ([x, y], 0)));
            let on_it = (3..9).flat_map(|y| (5..7).map(move |x| ([x, y], 1)));
            for (tile, surface) in below.chain(on_it) {
                let person = SemanticId(5_000);
                view.objects.push(WorldObject {
                    surface,
                    ..WorldObject::new(person, tile, 3, Anchor::Standing, picture)
                });
                let frame = render_with(&view, resources.clone());
                view.objects.pop();
                let pairs = empty.semantic_ids.iter().zip(&frame.semantic_ids);
                let lost = pairs
                    .filter(|(was, is)| **was > DECK && **is < DECK)
                    .count();
                assert_eq!(lost, 0, "{tile:?} on {surface}, {linked_corners} {rule:?}");
            }
        }
    }

    #[test]
    fn a_cliff_in_front_hides_feet_as_without_linked_corners() {
        for (along_x, bridge) in [(false, false), (false, true), (true, false), (true, true)] {
            let seen = [false, true].map(|linked_corners| {
                let walk = Walk {
                    rows: vec![0, 0, 0, 0, 24, 24, 24],
                    along_x,
                    bridge,
                    stretch: Stretch {
                        cliff_threshold: Some(8),
                        linked_corners,
                        ..Stretch::default()
                    },
                    from_above: false,
                    pivot: None,
                    pictured: false,
                };
                walk.seen(3, true, 0.0, 0)
            });
            assert_eq!(seen[0], seen[1]);
            assert!(seen[1] < 26 * 46 * 3 / 5, "{seen:?}");
        }
    }
}
