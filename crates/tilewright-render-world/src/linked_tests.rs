// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Corners that join by linked neighbours: [`Stretch::linked_corners`].

#![allow(clippy::float_cmp)]

use super::{
    Anchor, AnimationFrame, Camera, CliffArt, CornerRule, HeightField, Projection, Projector,
    RetainedWorld, SlopeLight, Stretch, TextureRef, WorldObject, WorldUpdate, WorldView, compile,
    tests::{quads_of, texture},
};
use tilewright_scene::{Digest256, ResourceId, Sampling, SceneLimits, SemanticId, TextureRect};

const RULES: [CornerRule; 3] = [CornerRule::Mean, CornerRule::Max, CornerRule::Min];

fn camera() -> Camera {
    Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.0, 3.0],
        zoom: 1.0,
        width: 480,
        height: 360,
        sampling: Sampling::Nearest,
    }
}

fn ground(id: u32, tile: [i64; 2]) -> WorldObject {
    let texture = TextureRef {
        id: ResourceId(1),
        revision: 1,
        digest: Digest256([7; 32]),
        width: 48,
        height: 23,
    };
    WorldObject::new(SemanticId(id), tile, 0, Anchor::Ground, texture)
}

/// Ground on every tile of a field from [0, 0] that has some, and on the
/// tiles around the field, which count as height 0.
fn land(width: u32, heights: &[Option<i32>], stretch: Stretch) -> WorldView {
    let mut view = RetainedWorld::new(camera(), SceneLimits::default()).view();
    view.revision = 1;
    view.heights = HeightField {
        origin: [0, 0],
        width,
        height: u32::try_from(heights.len()).unwrap() / width,
        heights: heights.to_vec(),
    };
    view.stretch = stretch;
    let (across, down) = (i64::from(width), i64::from(view.heights.height));
    let tiles = (-1..=down).flat_map(|y| (-1..=across).map(move |x| [x, y]));
    view.objects = tiles
        .filter(|[x, y]| view.heights.index(*x, *y).is_none() || view.heights.get(*x, *y).is_some())
        .zip(1..)
        .map(|(tile, id)| ground(id, tile))
        .collect();
    view
}

/// Slopes to every side look different in it.
fn slope_light() -> SlopeLight {
    SlopeLight {
        strength: 0.5,
        ..SlopeLight::default()
    }
}

/// The shade of an even slope that climbs this much a tile along x and y.
fn shade(along_x: i32, along_y: i32) -> f32 {
    let slope = |tile| Some(tile % 3 * along_x + tile / 3 * along_y);
    let mut view = land(
        3,
        &(0..9).map(slope).collect::<Vec<_>>(),
        Stretch::default(),
    );
    view.slope_light = slope_light();
    let projector = Projector::new(&view, SceneLimits::default());
    let shades = projector.corner_shades(&view, &ground(1, [1, 1]));
    shades.map_or(1.0, |shades| shades[0])
}

fn linked(rule: CornerRule, threshold: i32) -> Stretch {
    Stretch {
        rule,
        cliff_threshold: Some(threshold),
        linked_corners: true,
        ..Stretch::default()
    }
}

/// Pairs of side neighbours at most `threshold` apart, how many there are and
/// how many of them do not meet along their whole edge.
fn edges(view: &WorldView) -> (usize, usize) {
    let projector = Projector::new(view, SceneLimits::default());
    let threshold = view.stretch.cliff_threshold.unwrap_or(i32::MAX);
    let height = |[x, y]: [i64; 2]| view.heights.get(x, y).unwrap_or(0);
    let (mut pairs, mut cracks) = (0, 0);
    for object in &view.objects {
        let [x, y] = object.tile;
        let own = projector.ground_corners(view, object);
        // Corners go clockwise from the back.
        for (next, here, there) in [([x + 1, y], [1, 2], [0, 3]), ([x, y + 1], [3, 2], [0, 1])] {
            let Some(other) = view.objects.iter().find(|other| other.tile == next) else {
                continue;
            };
            if height(next).abs_diff(height(object.tile)) > threshold.unsigned_abs() {
                continue;
            }
            let other = projector.ground_corners(view, other);
            pairs += 1;
            cracks += usize::from(here.map(|at| own[at]) != there.map(|at| other[at]));
        }
    }
    (pairs, cracks)
}

/// Falls 6 a tile along both axes, so tiles across a corner are 12 apart.
fn hillside() -> Vec<Option<i32>> {
    (0..36)
        .map(|tile| Some(6 * (tile % 6 + tile / 6)))
        .collect()
}

#[test]
fn a_hillside_falling_both_ways_has_no_crack() {
    for rule in RULES {
        let mut view = land(6, &hillside(), linked(rule, 8));
        assert_eq!(edges(&view).1, 0, "{rule:?}");
        // The middle corner of a slope takes all four tiles.
        let corners =
            Projector::new(&view, SceneLimits::default()).ground_corners(&view, &ground(1, [2, 2]));
        let expected = match rule {
            CornerRule::Mean => [18.0, 24.0, 30.0, 24.0],
            CornerRule::Max => [24.0, 30.0, 36.0, 30.0],
            CornerRule::Min => [12.0, 18.0, 24.0, 18.0],
        };
        assert_eq!(corners, expected, "{rule:?}");
        // Comparing with the drawn tile alone tears it open, or used to.
        view.stretch.linked_corners = false;
        assert!(edges(&view).1 > 0, "{rule:?}");
    }
}

#[test]
fn neighbours_meet_whatever_lies_around_them() {
    // A small generator, so the fields are the same everywhere.
    let mut state = 7_u32;
    let mut next = |bound: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % bound
    };
    let mut pairs = 0;
    for round in 0..200 {
        let heights: Vec<Option<i32>> = (0..36)
            .map(|_| (next(6) > 0).then(|| i32::try_from(next(9)).unwrap() * 4 - 16))
            .collect();
        let threshold = i32::try_from(next(5)).unwrap() * 4;
        let mut view = land(6, &heights, linked(RULES[round % 3], threshold));
        let (met, cracks) = edges(&view);
        assert_eq!(cracks, 0, "{threshold} {heights:?}");
        pairs += met;

        // Their light meets too, where both have a height of their own.
        view.slope_light = SlopeLight {
            strength: 1.0,
            ..SlopeLight::default()
        };
        let projector = Projector::new(&view, SceneLimits::default());
        let shades = |tile| {
            projector
                .corner_shades(&view, &ground(1, tile))
                .unwrap_or([1.0; 4])
        };
        for (x, y) in (0..5).flat_map(|y| (0..6).map(move |x| (x, y))) {
            let (own, below) = (view.heights.get(x, y), view.heights.get(x, y + 1));
            if let (Some(own), Some(below)) = (own, below)
                && own.abs_diff(below) <= threshold.unsigned_abs()
            {
                let (own, below) = (shades([x, y]), shades([x, y + 1]));
                assert_eq!((own[3], own[2]), (below[0], below[1]));
            }
        }
    }
    assert!(pairs > 1_000, "{pairs}");
}

#[test]
fn a_step_past_the_threshold_stays_sharp() {
    let step: Vec<Option<i32>> = (0..36)
        .map(|tile| Some(if tile % 6 < 3 { 24 } else { 0 }))
        .collect();
    let mut view = land(6, &step, linked(CornerRule::Max, 8));
    for object in &mut view.objects {
        object.cliff = Some(CliffArt {
            texture: object.animation.frames[0].texture,
            rect: None,
        });
    }
    let projector = Projector::new(&view, SceneLimits::default());
    for (tile, height) in [([2, 2], 24.0), ([3, 2], 0.0)] {
        let tile = ground(1, tile);
        assert_eq!(projector.ground_corners(&view, &tile), [height; 4]);
    }
    // The cliff between them has one face, and level ground none.
    let faces = |tile: [i64; 2]| {
        let tile = view.objects.iter().find(|object| object.tile == tile);
        projector
            .faces(&view, tile.unwrap())
            .map(|face| face.is_some())
    };
    assert_eq!(faces([2, 2]), [false, true]);
    assert_eq!(faces([1, 2]), [false, false]);
    assert_eq!(faces([3, 2]), [false, false]);
}

#[test]
fn a_cliff_runs_out_where_a_slope_leads_around_its_end() {
    // The slope climbs along the front; the tiles behind it are 24 apart.
    #[rustfmt::skip]
    let heights = [
        0, 0, 24, 24,
        0, 0, 24, 24,
        0, 8, 16, 24,
    ].map(Some);
    let mut view = land(4, &heights, linked(CornerRule::Max, 8));
    view.slope_light = slope_light();
    let projector = Projector::new(&view, SceneLimits::default());
    let corners = |tile| projector.ground_corners(&view, &ground(1, tile));
    // Sharp at the back of the edge between them, closed at its front.
    assert_eq!(corners([1, 1]), [0.0, 0.0, 24.0, 8.0]);
    assert_eq!(corners([2, 1]), [24.0; 4]);
    assert_eq!(edges(&view).1, 0);
    // At the cliff's end all four tiles see the slope in front, which climbs
    // 8, and not the 24 of the cliff.
    let shades = |tile| projector.corner_shades(&view, &ground(1, tile)).unwrap();
    for (tile, corner) in [([1, 1], 2), ([2, 1], 3), ([2, 2], 0), ([1, 2], 1)] {
        assert_eq!(shades(tile)[corner], shade(8, 0), "{tile:?}");
    }
    assert_ne!(shade(8, 0), shade(16, 0));
}

#[test]
fn without_the_option_a_tile_sees_all_that_it_blends_with() {
    assert!(!Stretch::default().linked_corners);
    // In front of the first tile lie 0 and 16, which both blend with its 8
    // but not with each other.
    let stretch = Stretch {
        linked_corners: false,
        ..linked(CornerRule::Mean, 8)
    };
    let mut view = land(2, &[8, 8, 0, 16].map(Some), stretch);
    view.slope_light = slope_light();
    let shades = |view: &WorldView| {
        let projector = Projector::new(view, SceneLimits::default());
        projector.corner_shades(view, &ground(1, [0, 0])).unwrap()[2]
    };
    // Along x they climb 0 and 16; along y -8 and 8.
    assert_eq!(shades(&view), shade(8, 0));
    view.stretch.linked_corners = true;
    assert_eq!(shades(&view), shade(0, 0));
}

#[test]
fn a_wide_piece_is_shaded_as_the_tiles_it_covers() {
    let ramp: Vec<Option<i32>> = (0..24).map(|tile| Some(tile % 6 * 4)).collect();
    let mut view = land(6, &ramp, linked(CornerRule::Mean, 8));
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.slope_light = slope_light();
    let projector = Projector::new(&view, SceneLimits::default());
    let shades = |tile, footprint| {
        let object = WorldObject {
            footprint,
            ..ground(1, tile)
        };
        projector.corner_shades(&view, &object).unwrap()
    };
    let wide = shades([2, 1], [2, 1]);
    let (first, last) = (shades([2, 1], [1, 1]), shades([3, 1], [1, 1]));
    assert_eq!(wide, [first[0], last[1], last[2], first[3]]);
    assert!(wide.iter().all(|shade| *shade != 1.0 && *shade == wide[0]));
}

#[test]
fn holes_link_nothing_and_the_field_ends_without_sagging() {
    // Around the middle corner lie 0, a hole, a hole and 0.
    let view = land(
        2,
        &[Some(0), None, None, Some(4)],
        linked(CornerRule::Mean, 8),
    );
    let projector = Projector::new(&view, SceneLimits::default());
    let corners = |tile| projector.ground_corners(&view, &ground(1, tile));
    assert_eq!(corners([0, 0]), [0.0; 4]);
    assert_eq!(corners([1, 1])[0], 4.0);
    // The field's edge keeps its height, and ground outside comes to meet it.
    assert_eq!(corners([1, 1]), [4.0; 4]);
    assert_eq!(corners([2, 1]), [4.0, 0.0, 0.0, 4.0]);
}

/// Tile [2, 2] of a linked hillside bends by all its neighbours.
#[test]
fn pivots_place_pictures_on_linked_ground() {
    const ID: u32 = 900;
    for rule in RULES {
        let hill = land(6, &hillside(), linked(rule, 8));
        let quads = |object: WorldObject| {
            let mut view = hill.clone();
            view.objects.push(WorldObject {
                semantic_id: SemanticId(ID),
                tile: [2, 2],
                layer_rank: 5,
                ..object
            });
            quads_of(&view, ID)
        };

        // Two halves of a tile's art, each placed by its pivot, fill the mesh
        // of the whole, which meets its neighbours.
        let whole = quads(ground(ID, [2, 2]));
        assert_eq!(whole.len(), 16, "{rule:?}");
        let halves: Vec<_> = [(0, 24.0), (24, 0.0)]
            .into_iter()
            .flat_map(|(x, pivot)| {
                let half = TextureRect {
                    x,
                    y: 0,
                    width: 24,
                    height: 23,
                };
                let mut object = ground(ID, [2, 2]);
                object.animation.frames = vec![AnimationFrame {
                    pivot: Some([pivot, 23.0]),
                    ..AnimationFrame::part(texture(1, 48, 23), half, 0)
                }];
                quads(object)
            })
            .collect();
        for corner in whole.iter().flat_map(|quad| quad.positions) {
            let mut others = halves.iter().flat_map(|quad| quad.positions);
            assert!(
                others.any(|other| (0..2).all(|axis| (corner[axis] - other[axis]).abs() < 1.0e-3)),
                "{rule:?}: {corner:?}"
            );
        }

        // Standing frames of other sizes hold the point they name where art
        // without a pivot stands.
        let stands = |width, height, pivot: Option<[f32; 2]>| {
            let art = texture(2, width, height);
            let mut object = WorldObject::new(SemanticId(ID), [2, 2], 5, Anchor::Standing, art);
            object.animation.frames[0].pivot = pivot;
            let [left, top] = quads(object)[0].positions[0];
            #[allow(clippy::cast_precision_loss)]
            let [x, y] = pivot.unwrap_or([width as f32 / 2.0, height as f32]);
            [left + x, top + y]
        };
        let foot = stands(20, 40, None);
        assert_eq!(stands(20, 40, Some([10.0, 40.0])), foot, "{rule:?}");
        assert_eq!(stands(33, 48, Some([24.0, 45.0])), foot, "{rule:?}");
        assert_eq!(stands(29, 51, Some([3.0, 50.0])), foot, "{rule:?}");
    }
}

#[test]
fn a_kept_world_follows_the_option() {
    let mut world = RetainedWorld::new(camera(), SceneLimits::default());
    let view = land(6, &hillside(), linked(CornerRule::Max, 8));
    let mut first = WorldUpdate {
        heights: Some(view.heights.clone()),
        stretch: Some(Stretch {
            linked_corners: false,
            ..view.stretch
        }),
        ..WorldUpdate::default()
    };
    view.objects
        .iter()
        .for_each(|object| first.put(object.clone()));
    let before = world.frame(first, camera(), 0).unwrap();
    let update = WorldUpdate {
        stretch: Some(view.stretch),
        ..WorldUpdate::default()
    };
    let after = world.frame(update, camera(), 0).unwrap();
    assert_ne!(before.quads(), after.quads());
    let fresh = compile(&view, SceneLimits::default()).unwrap();
    assert_eq!(after.quads(), fresh.quads());
}
