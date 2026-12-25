// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! More ground on the tiles of a level: [`WorldView::surfaces`].

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, AnimationFrame, Camera, CliffArt, ContactShadow, CornerRule, Cutaway, Error,
    FogField, HeightField, Level, MAXIMUM_HEIGHT_FIELD_CELLS, MAXIMUM_SURFACES, Projection,
    Projector, RetainedWorld, SlopeLight, Stretch, TextureRef, UpdateError, Visibility,
    WorldObject, WorldUpdate, WorldView, compile, face_tests::south,
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{Digest256, Quad, ResourceId, Sampling, SceneLimits, SemanticId};

const TOP_DOWN: Projection = Projection::TopDown { tile_size: 32 };

/// A road that climbs, crosses and falls again, one height a row.
const ROAD: [i32; 18] = [
    0, 8, 16, 24, 32, 40, 48, 48, 48, 48, 48, 48, 40, 32, 24, 16, 8, 0,
];
const ROAD_IDS: u32 = 1_000;

fn camera() -> Camera {
    Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.0, 9.0],
        zoom: 1.0,
        width: 900,
        height: 600,
        sampling: Sampling::Nearest,
    }
}

fn texture(id: u64, width: u32, height: u32) -> TextureRef {
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256([7; 32]),
        width,
        height,
    }
}

fn ground(id: u32, tile: [i64; 2], surface: u16) -> WorldObject {
    WorldObject {
        surface,
        ..WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(1, 48, 23))
    }
}

fn person(id: u32, tile: [i64; 2], surface: u16) -> WorldObject {
    WorldObject {
        surface,
        contact: Some(ContactShadow {
            radius: 0.4,
            strength: 0.5,
        }),
        ..WorldObject::new(
            SemanticId(id),
            tile,
            3,
            Anchor::Standing,
            texture(2, 30, 46),
        )
    }
}

/// The road's heights on its own four columns, x from 1 to 4.
fn road() -> HeightField {
    HeightField {
        origin: [1, 0],
        width: 4,
        height: 18,
        heights: ROAD.iter().flat_map(|height| [Some(*height); 4]).collect(),
    }
}

/// Water at height 0 on 6 by 18 tiles, numbered from 1 row by row, and a road
/// over it from [`ROAD_IDS`] on.
fn bridge(stretch: Stretch) -> WorldView {
    let mut view = RetainedWorld::new(camera(), SceneLimits::default()).view();
    view.revision = 1;
    view.ground_layer_ranks = 2;
    view.stretch = stretch;
    view.surfaces.insert((0, 1), Arc::new(road()));
    let tiles = |across: std::ops::Range<i64>| {
        (0..18).flat_map(move |y| across.clone().map(move |x| [x, y]))
    };
    view.objects = (1..)
        .zip(tiles(0..6))
        .map(|(id, tile)| ground(id, tile, 0))
        .chain(
            (ROAD_IDS..)
                .zip(tiles(1..5))
                .map(|(id, tile)| ground(id, tile, 1)),
        )
        .collect();
    view
}

fn road_id([x, y]: [i64; 2]) -> u32 {
    ROAD_IDS + u32::try_from(y * 4 + x - 1).unwrap()
}

fn water_id([x, y]: [i64; 2]) -> u32 {
    1 + u32::try_from(y * 6 + x).unwrap()
}

fn mean() -> Stretch {
    Stretch {
        cliff_threshold: Some(26),
        ..Stretch::default()
    }
}

fn highest() -> Stretch {
    Stretch {
        rule: CornerRule::Max,
        cliff_threshold: Some(8),
        linked_corners: true,
        ..Stretch::default()
    }
}

fn quads(view: &WorldView) -> Vec<Quad> {
    compile(view, SceneLimits::default())
        .unwrap()
        .quads()
        .to_vec()
}

/// Which of these objects draws first, from the back.
fn order(view: &WorldView, ids: &[u32]) -> Vec<u32> {
    let mut order = Vec::new();
    for quad in quads(view) {
        let id = quad.semantic_id.0;
        if ids.contains(&id) && !order.contains(&id) {
            order.push(id);
        }
    }
    order
}

#[test]
fn every_row_of_a_bridge_ends_where_the_next_begins() {
    // Rows of the road, with their corners from the back clockwise.
    let table = [
        (0, [0., 0., 4., 4.], [0., 0., 8., 8.]),
        (1, [4., 4., 12., 12.], [8., 8., 16., 16.]),
        (6, [44., 44., 48., 48.], [48., 48., 48., 48.]),
        (11, [48., 48., 44., 44.], [48., 48., 48., 48.]),
        (12, [44., 44., 36., 36.], [48., 48., 40., 40.]),
        (17, [4., 4., 0., 0.], [8., 8., 0., 0.]),
    ];
    for (stretch, column) in [(mean(), 0), (highest(), 1)] {
        let view = bridge(stretch);
        let projector = Projector::new(&view, SceneLimits::default());
        let corners = |tile, surface| projector.ground_corners(&view, &ground(1, tile, surface));
        for (row, mean, highest) in table {
            for x in 1..5 {
                assert_eq!(corners([x, row], 1), [mean, highest][column], "{x} {row}");
            }
        }
        for row in 0..17 {
            let ([.., right, left], [back, beside, ..]) =
                (corners([2, row], 1), corners([2, row + 1], 1));
            assert_eq!((left, right), (back, beside), "{row}");
        }
        // The water does not notice.
        for (x, y) in (0..18).flat_map(|y| (0..6).map(move |x| (x, y))) {
            assert_eq!(corners([x, y], 0), [0.0; 4]);
        }
    }
}

/// What a surface draws is what a level with these heights would, in all but
/// its place in the order; and the level's ground draws as without it.
#[test]
fn a_surface_bends_shades_and_casts_like_a_level() {
    for (stretch, projection) in [
        (mean(), camera().projection),
        (highest(), camera().projection),
        (mean(), TOP_DOWN),
    ] {
        let mut both = bridge(stretch);
        both.camera.projection = projection;
        both.slope_light = SlopeLight {
            strength: 0.5,
            ..SlopeLight::default()
        };
        both.objects.extend([
            person(2_000, [2, 3], 1),
            person(2_001, [3, 9], 1),
            // Off the road, a surface's height is 0, as a level's is.
            person(2_002, [0, 9], 1),
        ]);
        for object in &mut both.objects {
            object.cliff = (object.anchor == Anchor::Ground).then_some(CliffArt {
                texture: texture(3, 16, 16),
                rect: None,
            });
        }
        // A step in the road, for its cliffs.
        let mut heights = road();
        heights.heights[4 * 9..4 * 11].fill(Some(10));
        both.surfaces.insert((0, 1), Arc::new(heights.clone()));

        let mut alone = both.clone();
        alone.surfaces.clear();
        alone.objects.retain(|object| object.surface == 1);
        alone
            .objects
            .iter_mut()
            .for_each(|object| object.surface = 0);
        alone.heights = heights;
        let mut water = both.clone();
        water.surfaces.clear();
        water.objects.retain(|object| object.surface == 0);

        let parts = |view: &WorldView, road: bool| {
            let mut quads = quads(view);
            quads.retain(|quad| (quad.semantic_id.0 >= ROAD_IDS) == road);
            for quad in &mut quads {
                quad.painter_order = 0;
            }
            quads.sort_by_key(|quad| (quad.semantic_id, quad.part));
            quads
        };
        assert_eq!(parts(&both, true), parts(&alone, true));
        assert_eq!(parts(&both, false), parts(&water, false));
        assert!(parts(&both, true).iter().any(|quad| quad.spot));
        let bent = parts(&both, true).len();
        assert!(bent > 72 * 2 || projection == TOP_DOWN, "{bent}");
    }
}

#[test]
fn nothing_of_the_deck_cuts_who_stands_on_it() {
    for stretch in [mean(), highest()] {
        let mut view = bridge(stretch);
        let tile = [2, 8];
        view.objects.push(person(2_000, tile, 1));
        // Under the deck, in the water beside it and in front of it.
        view.objects.push(person(2_001, tile, 0));
        view.objects.push(person(2_002, [5, 8], 0));
        view.objects.push(person(2_003, [4, 8], 1));
        let next = [road_id([3, 8]), road_id([2, 9])];
        // The deck in front of the feet draws first, and covers who is under
        // it: that deck lies over the upper half of their picture.
        let ids = [2_000, 2_001, next[0], next[1]];
        assert_eq!(order(&view, &ids), [2_001, next[1], next[0], 2_000]);
        // Whoever stands nearer the viewer, in the water, covers the deck.
        assert_eq!(
            order(&view, &[2_002, 2_003, road_id([4, 8])]),
            [road_id([4, 8]), 2_003, 2_002]
        );
        // Water in front draws before the deck behind it on the same slot.
        assert_eq!(
            order(&view, &[water_id([3, 8]), next[0]]),
            [water_id([3, 8]), next[0]]
        );
    }
}

#[test]
fn somebody_on_a_deck_has_their_shadow_there() {
    let mut view = bridge(highest());
    // The top of the shadow and of the picture.
    let mut tops = |object: WorldObject| {
        view.objects.retain(|object| object.semantic_id.0 != 2_000);
        view.objects.push(object);
        let quads = quads(&view);
        [true, false].map(|spot| {
            let mut own = quads
                .iter()
                .filter(|quad| quad.semantic_id.0 == 2_000 && quad.spot == spot);
            own.next().unwrap().positions[0][1]
        })
    };
    let [shadow, art] = tops(person(2_000, [2, 8], 0));
    assert_eq!(tops(person(2_000, [2, 8], 1)), [shadow - 48.0, art - 48.0]);
    // Lifted by `z` alone, the shadow stays on the water.
    let lifted = WorldObject {
        z: 48,
        ..person(2_000, [2, 8], 0)
    };
    assert_eq!(tops(lifted), [shadow, art - 48.0]);
}

#[test]
fn feet_are_as_high_as_the_front_corner_of_their_tile() {
    // Rows of 0 8 16 16 8 0, as in the pull request that added surfaces.
    let mut view = bridge(highest());
    let rows = [0, 8, 16, 16, 8, 0].map(Some);
    let field = HeightField {
        origin: [2, 0],
        width: 1,
        height: 6,
        heights: rows.to_vec(),
    };
    view.surfaces.insert((0, 1), Arc::new(field));
    let feet = |view: &WorldView| {
        let projector = Projector::new(view, SceneLimits::default());
        [0, 1, 2, 3, 4, 5].map(|y| projector.standing_height(view, &person(1, [2, y], 1)))
    };
    assert_eq!(feet(&view), [8.0, 16.0, 16.0, 16.0, 8.0, 0.0]);
    view.stretch.rule = CornerRule::Mean;
    assert_eq!(feet(&view), [4.0, 12.0, 16.0, 12.0, 4.0, 0.0]);
    view.stretch.linked_corners = false;
    assert_eq!(feet(&view), [0.0, 8.0, 16.0, 16.0, 8.0, 0.0]);

    // Art of several tiles stands at the front of the last one, here behind a
    // cliff and past one; what has faces or is seen from above at its tile's
    // own height; and all of it on the elevation of its level.
    let mut view = bridge(highest());
    let level = Level {
        elevation: 100,
        heights: HeightField::empty(),
    };
    view.levels.insert(1, Arc::new(level));
    let rows = [0, 8, 16, 60, 68].map(Some);
    let field = HeightField {
        origin: [2, 0],
        width: 1,
        height: 5,
        heights: rows.to_vec(),
    };
    view.surfaces.insert((1, u16::MAX), Arc::new(field));
    let long = |rows: u16| WorldObject {
        level: 1,
        footprint: [1, rows],
        ..person(1, [2, 0], u16::MAX)
    };
    let height = |view: &WorldView, object| {
        Projector::new(view, SceneLimits::default()).standing_height(view, &object)
    };
    assert_eq!(
        [1, 2, 3, 4].map(|rows| height(&view, long(rows))),
        [108.0, 116.0, 116.0, 168.0]
    );
    let faced = WorldObject {
        faces: vec![south(9.0)],
        ..long(2)
    };
    assert_eq!(height(&view, faced), 100.0);
    view.camera.projection = TOP_DOWN;
    assert_eq!(height(&view, long(2)), 100.0);
}

#[test]
fn a_figure_with_pivots_walks_up_a_ramp() {
    // Frames of other sizes, each naming the point between its feet.
    let frames = [
        (33, 48, [24.0, 48.0]),
        (29, 47, [24.0, 47.0]),
        (36, 40, [9.0, 30.0]),
    ];
    let mut figure = person(2_000, [2, 0], 1);
    figure.animation.frames = (10..)
        .zip(frames)
        .map(|(id, (width, height, pivot))| AnimationFrame {
            pivot: Some(pivot),
            ..AnimationFrame::whole(texture(id, width, height), 100)
        })
        .collect();
    for tile in [[2, 0], [2, 3], [2, 6], [2, 11], [2, 14]] {
        let mut view = bridge(highest());
        view.objects.push(WorldObject {
            tile,
            ..figure.clone()
        });
        let projector = Projector::new(&view, SceneLimits::default());
        let own = projector.ground_corners(&view, &ground(1, tile, 1));
        #[allow(clippy::cast_precision_loss)]
        let corner = tile.map(|value| (value + 1) as f64);
        let [x, y] = projector.screen(projector.world(corner[0], corner[1], own[2]));
        let mut shadows = Vec::new();
        for (clock, (.., [right, down])) in [0, 100, 200].into_iter().zip(frames) {
            view.clock_millis = clock;
            let (shadow, art): (Vec<_>, Vec<_>) = quads(&view)
                .into_iter()
                .filter(|quad| quad.semantic_id.0 == 2_000)
                .partition(|quad| quad.spot);
            let [left, top] = art[0].positions[0].map(f64::from);
            let foot = [left + f64::from(right), top + f64::from(down)];
            assert!(
                (foot[0] - x).abs() <= 0.5 && (foot[1] - y).abs() <= 1.0,
                "{tile:?} {clock}: {foot:?}, not {x} {y}"
            );
            shadows.push(shadow[0].positions);
        }
        assert!(shadows.iter().all(|shadow| *shadow == shadows[0]));
    }
}

#[test]
fn the_shadow_of_a_large_piece_lies_where_it_stands() {
    let parts = |heights: HeightField| {
        let mut view = bridge(highest());
        view.surfaces.insert((0, 1), Arc::new(heights));
        view.objects = vec![WorldObject {
            footprint: [2, 2],
            ..person(2_000, [2, 0], 1)
        }];
        let standing = quads(&view);
        // Lifting the art leaves its shadow on the ground.
        view.objects[0].z = 20;
        let lifted = quads(&view);
        assert_eq!(lifted[0], standing[0]);
        assert_ne!(lifted[1], standing[1]);
        standing
    };
    let flat = HeightField {
        heights: vec![Some(16); 72],
        ..road()
    };
    let (slope, flat) = (parts(road()), parts(flat));
    assert_eq!(slope.len(), 2);
    assert_eq!(slope, flat);
}

#[test]
fn ground_hides_only_who_stands_lower() {
    let mut view = bridge(highest());
    // On the water right behind the road, which begins at the same height; on
    // the road's first tile; and beside its middle, where it is 48 up.
    view.objects.push(ground(3_000, [2, -1], 0));
    view.objects.push(person(2_000, [2, -1], 0));
    view.objects.push(person(2_001, [2, 0], 1));
    view.objects.push(person(2_002, [0, 8], 0));
    let first = [road_id([2, 0]), road_id([2, 1]), road_id([1, 8])];
    let ids = [2_000, 2_001, 2_002, first[0], first[1], first[2]];
    let order = order(&view, &ids);
    let place = |id| order.iter().position(|other| *other == id).unwrap();
    assert!(place(first[0]) < place(2_000));
    assert!(place(first[1]) < place(2_001));
    assert!(place(2_002) < place(first[2]));

    // A bank of the lower surface that rises in front of the road hides who is
    // on it, and nobody else's floor changes.
    let hills = [(5, 8), (0, 10)];
    let hill = |x: i64, y: i64| Some(if hills.contains(&(x, y)) { 90 } else { 0 });
    view.heights = HeightField {
        origin: [0, 0],
        width: 6,
        height: 18,
        heights: (0..18)
            .flat_map(|y| (0..6).map(move |x| hill(x, y)))
            .collect(),
    };
    view.objects.push(person(2_003, [4, 8], 1));
    view.objects.push(person(2_004, [4, 8], 0));
    let (hill, floor) = (water_id([5, 8]), road_id([4, 9]));
    // It hides them both, so it comes after the higher one, however wide their
    // art is and whoever is listed first.
    let count = view.objects.len();
    for widths in [[30, 30], [1_000, 30], [30, 1_000], [1_000, 1_000]] {
        for _ in 0..2 {
            for object in &mut view.objects[count - 2..] {
                let width = widths[usize::from(object.surface)];
                object.animation = Animation::still(texture(3, width, 46));
            }
            assert_eq!(
                self::order(&view, &[2_004, 2_003, hill, floor]),
                [2_004, floor, 2_003, hill],
                "{widths:?}"
            );
            view.objects.swap(count - 2, count - 1);
        }
    }

    // Another hides somebody on the road as soon as somebody below it.
    view.objects.truncate(count - 2);
    let mut hidden = [0; 2];
    for width in (30..300).step_by(10) {
        let seen = [0, 1].map(|surface| {
            view.objects.push(WorldObject {
                contact: None,
                animation: Animation::still(texture(3, width, 46)),
                ..person(2_006, [1, 8], surface)
            });
            let hill = water_id([0, 10]);
            let last = self::order(&view, &[2_006, hill])[1];
            view.objects.pop();
            last == hill
        });
        assert_eq!(seen[0], seen[1], "{width}");
        hidden[usize::from(seen[0])] += 1;
    }
    assert!(hidden[0] > 0 && hidden[1] > 0, "{hidden:?}");

    // Three tiles wide, somebody still has the next row for a floor. Without
    // linked corners, whatever rises there is in front, as on any level.
    view.objects.push(WorldObject {
        footprint: [3, 1],
        ..person(2_005, [1, 1], 1)
    });
    let next = road_id([3, 2]);
    assert_eq!(self::order(&view, &[2_005, next]), [next, 2_005]);
    view.stretch.linked_corners = false;
    assert_eq!(self::order(&view, &[2_005, next]), [2_005, next]);
}

#[test]
fn nobody_holds_back_what_lies_under_level_ground() {
    // Water that its neighbour bends up on the side of somebody's feet, under
    // a deck as high as they are.
    for (tile, hill) in [([5, 6], [4, 6]), ([2, 9], [2, 8])] {
        let mut view = bridge(highest());
        view.heights = HeightField {
            origin: hill,
            width: 1,
            height: 1,
            heights: vec![Some(8)],
        };
        let deck = HeightField {
            origin: tile,
            width: 1,
            height: 1,
            heights: vec![Some(0)],
        };
        view.surfaces.insert((0, 1), Arc::new(deck));
        view.objects.retain(|object| object.surface == 0);
        view.objects.push(ground(3_000, tile, 1));
        view.objects.push(WorldObject {
            contact: None,
            animation: Animation::still(texture(3, 300, 46)),
            ..person(2_000, [3, 7], 0)
        });
        let ids = [2_000, 3_000, water_id(tile)];
        assert_eq!(order(&view, &ids), [ids[2], ids[1], ids[0]]);
        // Without the deck they do.
        view.objects.retain(|object| object.semantic_id.0 != 3_000);
        assert_eq!(order(&view, &ids), [ids[0], ids[2]]);
    }
    // The uppermost of two decks frees the one below it, and that the water.
    let tile = [2, 9];
    let mut view = bridge(highest());
    let bent = HeightField {
        origin: [2, 8],
        width: 1,
        height: 2,
        heights: vec![Some(8), Some(0)],
    };
    let level = HeightField {
        origin: tile,
        height: 1,
        heights: vec![Some(0)],
        ..bent
    };
    view.heights = bent.clone();
    view.surfaces.insert((0, 1), Arc::new(bent));
    view.surfaces.insert((0, 2), Arc::new(level));
    view.objects.retain(|object| object.surface == 0);
    view.objects.push(ground(3_000, tile, 1));
    view.objects.push(ground(3_001, tile, 2));
    view.objects.push(WorldObject {
        contact: None,
        animation: Animation::still(texture(3, 300, 46)),
        ..person(2_000, [3, 7], 0)
    });
    let ids = [water_id(tile), 3_000, 3_001, 2_000];
    assert_eq!(order(&view, &ids), ids);
}

#[test]
fn only_the_next_tile_with_linked_corners_counts_by_one_corner() {
    // Ground that is flat for a tile past the feet and then rises.
    let mut view = bridge(highest());
    view.surfaces.clear();
    view.objects.retain(|object| object.surface == 0);
    view.heights = HeightField {
        origin: [0, 0],
        width: 6,
        height: 18,
        heights: (0..108)
            .map(|at| Some(if at < 60 { 0 } else { 8 }))
            .collect(),
    };
    view.objects.push(WorldObject {
        double_draw: true,
        contact: None,
        ..person(2_000, [2, 8], 0)
    });
    // Whether the second copy of the art comes after ground.
    let covers = |view: &WorldView, tile| {
        let quads = quads(view);
        let last = |id| quads.iter().rposition(|quad| quad.semantic_id.0 == id);
        last(2_000) > last(water_id(tile))
    };
    assert_eq!(order(&view, &[2_000, water_id([2, 9])])[1], 2_000);
    assert!(!covers(&view, [3, 9]));
    view.stretch.linked_corners = false;
    assert_eq!(order(&view, &[2_000, water_id([2, 9])])[0], 2_000);
}

#[test]
fn higher_ground_draws_after_lower_ground_whatever_its_rank() {
    for projection in [camera().projection, TOP_DOWN] {
        let mut view = bridge(highest());
        view.camera.projection = projection;
        for object in &mut view.objects {
            object.layer_rank = 1 - object.surface;
        }
        let ids = [water_id([2, 8]), road_id([2, 8])];
        assert_eq!(order(&view, &ids), ids);
    }
}

#[test]
fn from_above_a_deck_covers_who_is_under_it_and_nobody_else() {
    let mut view = bridge(mean());
    view.camera.projection = TOP_DOWN;
    view.objects.push(person(2_000, [2, 8], 1));
    view.objects.push(person(2_001, [2, 8], 0));
    view.objects.push(person(2_002, [2, 0], 0));
    view.objects.push(person(2_003, [5, 9], 0));
    let (deck, water) = (road_id([2, 9]), water_id([2, 17]));
    let ids = [2_000, 2_001, 2_002, 2_003, deck, water];
    // The road's first tile is as high as the water, and covers nobody.
    let expected = [water, 2_001, deck, 2_002, 2_000, 2_003];
    assert_eq!(order(&view, &ids), expected);
    // One large piece covers as single tiles do.
    view.objects
        .retain(|object| object.surface == 0 || object.anchor == Anchor::Standing);
    view.objects.push(WorldObject {
        footprint: [4, 18],
        ..ground(deck, [1, 0], 1)
    });
    assert_eq!(order(&view, &ids), expected);
}

#[test]
fn from_above_only_what_lies_above_somebody_covers_them() {
    // A ledge right behind somebody, and a road over the road.
    let mut view = bridge(mean());
    view.camera.projection = TOP_DOWN;
    let ledge = HeightField {
        heights: vec![Some(8); 4],
        height: 1,
        origin: [1, 7],
        ..road()
    };
    let lower = view.surfaces.insert((0, 1), Arc::new(ledge)).unwrap();
    view.surfaces.insert((0, 2), lower);
    view.objects.retain(|object| object.surface == 0);
    let (ledge, deck) = (3_000, 3_001);
    view.objects.push(ground(ledge, [2, 7], 1));
    view.objects.push(ground(deck, [2, 8], 2));
    let mut seen = |object: WorldObject| {
        view.objects.push(object);
        let order = order(&view, &[2_000, ledge, deck]);
        view.objects.pop();
        order
    };
    let under = person(2_000, [2, 8], 0);
    assert_eq!(seen(under.clone()), [ledge, 2_000, deck]);
    // Lifted over it, or with only the first of two tiles under it.
    let lifted = WorldObject {
        z: 49,
        ..under.clone()
    };
    assert_eq!(seen(lifted), [ledge, deck, 2_000]);
    let wide = |tile| WorldObject {
        tile,
        footprint: [2, 1],
        ..under.clone()
    };
    assert_eq!(seen(wide([4, 8])), [ledge, deck, 2_000]);
    assert_eq!(seen(wide([0, 8])), [ledge, 2_000, deck]);
    // Nobody is under the ground they stand on.
    let sunk = WorldObject {
        z: -10,
        ..person(2_000, [2, 8], 2)
    };
    assert_eq!(seen(sunk), [ledge, deck, 2_000]);
    // Of two surfaces above somebody, the lower one follows them.
    let ledge_above = HeightField {
        heights: vec![Some(8); 4],
        height: 1,
        origin: [1, 8],
        ..road()
    };
    view.surfaces.insert((0, 1), Arc::new(ledge_above));
    view.objects.retain(|object| object.semantic_id.0 != ledge);
    view.objects.push(ground(ledge, [2, 8], 1));
    view.objects.push(under);
    assert_eq!(order(&view, &[2_000, ledge, deck]), [2_000, ledge, deck]);
}

#[test]
fn a_storey_covers_every_surface_below_it() {
    let mut view = bridge(highest());
    view.levels.insert(
        1,
        Arc::new(Level {
            elevation: 60,
            heights: HeightField::empty(),
        }),
    );
    // The floor right in front of somebody on the road, which draws first of
    // its own level's part.
    let floor = WorldObject {
        level: 1,
        ..ground(3_000, [2, 9], 0)
    };
    view.objects.push(floor);
    view.objects.push(person(2_000, [2, 8], 1));
    assert_eq!(order(&view, &[2_000, 3_000]), [2_000, 3_000]);
}

#[test]
fn from_above_ground_of_a_surface_draws_by_its_first_row() {
    for surface in [0, 1] {
        let mut view = bridge(mean());
        view.camera.projection = TOP_DOWN;
        // A patch on one large piece shows, as on the level's own ground.
        view.objects = vec![
            ground(1, [2, 8], surface),
            WorldObject {
                footprint: [4, 18],
                ..ground(2, [1, 0], surface)
            },
        ];
        assert_eq!(order(&view, &[1, 2]), [2, 1]);
    }
}

#[test]
fn corners_link_through_nothing_beyond_a_surface() {
    // Beyond a level's own field, ground at height 0 would link the two.
    let field = Arc::new(HeightField {
        origin: [0, 0],
        width: 2,
        height: 1,
        heights: vec![Some(5), Some(-5)],
    });
    let mut view = bridge(highest());
    view.objects.clear();
    view.surfaces.insert((0, 1), field);
    let projector = Projector::new(&view, SceneLimits::default());
    let corners = |x| projector.ground_corners(&view, &ground(1, [x, 0], 1));
    assert_eq!([corners(0), corners(1)], [[5.0; 4], [-5.0; 4]]);
}

#[test]
fn art_repeats_only_with_no_surface_above_it() {
    let mut view = bridge(mean());
    view.levels = BTreeMap::from([(
        -1,
        Arc::new(Level {
            elevation: -60,
            heights: HeightField::empty(),
        }),
    )]);
    let twice = |id, surface| WorldObject {
        double_draw: true,
        contact: None,
        ..person(id, [2, 8], surface)
    };
    view.objects = vec![twice(1, 0), twice(2, 1)];
    let count = |view: &WorldView, id| {
        let quads = quads(view);
        quads.iter().filter(|quad| quad.semantic_id.0 == id).count()
    };
    assert_eq!((count(&view, 1), count(&view, 2)), (1, 2));
    // The second copy comes after ground that hides only who stands lower.
    let mut hill = view.clone();
    hill.heights = HeightField {
        origin: [0, 12],
        width: 1,
        height: 1,
        heights: vec![Some(30)],
    };
    hill.objects.push(ground(3, [0, 12], 0));
    hill.objects.push(person(4, [0, 11], 0));
    assert_eq!(order(&hill, &[3, 4]), [4, 3]);
    assert_eq!(quads(&hill).last().unwrap().semantic_id.0, 2);
    // One that lies nowhere, or on another level, is no cover.
    let road = view.surfaces.remove(&(0, 1)).unwrap();
    view.surfaces.insert((0, 1), Arc::new(HeightField::empty()));
    let nowhere = HeightField {
        origin: [0, 0],
        width: 2,
        height: 1,
        heights: vec![None; 2],
    };
    view.surfaces.insert((0, 2), Arc::new(nowhere));
    assert_eq!(count(&view, 1), 2);
    view.surfaces.clear();
    view.surfaces.insert((-1, 1), road);
    view.objects.pop();
    assert_eq!(count(&view, 1), 2);
}

#[test]
fn surfaces_follow_their_level_and_its_fog_and_cutaway() {
    let mut view = bridge(highest());
    let flat = quads(&view);
    view.objects
        .iter_mut()
        .filter(|object| object.surface == 1)
        .for_each(|object| object.level = 2);
    view.levels.insert(
        2,
        Arc::new(Level {
            elevation: 30,
            heights: HeightField::empty(),
        }),
    );
    let road = view.surfaces.remove(&(0, 1)).unwrap();
    view.surfaces.insert((2, 1), road);
    let raised = quads(&view);
    let top = |quads: &[Quad], id: u32| {
        let quads = quads.iter().filter(|quad| quad.semantic_id.0 == id);
        quads
            .flat_map(|quad| quad.positions.map(|point| point[1]))
            .fold(f32::MAX, f32::min)
    };
    let id = road_id([2, 8]);
    assert_eq!(top(&raised, id), top(&flat, id) - 30.0);

    // A cutaway sees a level's surfaces as the level.
    view.cutaway = Some(Cutaway {
        tile: [2, 8],
        level: 0,
        opacity: 0.0,
    });
    assert_eq!(order(&view, &[id, water_id([2, 8])]), [water_id([2, 8])]);
    view.cutaway = None;
    view.fog.insert(
        2,
        Arc::new(FogField {
            origin: [2, 8],
            width: 1,
            height: 1,
            tiles: vec![Visibility::Unseen],
        }),
    );
    let beside = road_id([3, 8]);
    assert_eq!(order(&view, &[id, beside]), [beside]);
}

#[test]
fn a_surface_ends_where_it_has_no_height() {
    let mut view = bridge(highest());
    // Two pieces that touch at a corner only. On a level, ground beyond the
    // field could join them; a surface has none there.
    view.surfaces.insert(
        (0, 1),
        Arc::new(HeightField {
            origin: [1, 1],
            width: 2,
            height: 2,
            heights: vec![Some(4), None, None, Some(8)],
        }),
    );
    view.objects = vec![ground(1, [1, 1], 1), ground(2, [2, 2], 1)];
    let projector = Projector::new(&view, SceneLimits::default());
    assert_eq!(projector.ground_corners(&view, &view.objects[0]), [4.0; 4]);
    assert_eq!(projector.ground_corners(&view, &view.objects[1]), [8.0; 4]);
    assert!(compile(&view, SceneLimits::default()).is_ok());

    // No ground may lie on a hole or beside the field, wherever the camera is.
    for (tile, footprint) in [([2, 1], [1, 1]), ([3, 2], [1, 1]), ([-50, 0], [1, 1])] {
        let mut view = view.clone();
        view.objects[0].tile = tile;
        view.objects[0].footprint = footprint;
        assert_eq!(
            compile(&view, SceneLimits::default()),
            Err(Error::InvalidValue)
        );
        // What stands there does so at height 0.
        view.objects[0].anchor = Anchor::Standing;
        assert!(compile(&view, SceneLimits::default()).is_ok());
    }
    // From above, a wide piece must lie on the surface whole.
    view.camera.projection = TOP_DOWN;
    view.surfaces.insert((0, 1), Arc::new(road()));
    view.objects = vec![WorldObject {
        footprint: [4, 18],
        ..ground(1, [1, 0], 1)
    }];
    assert!(compile(&view, SceneLimits::default()).is_ok());
    for (tile, footprint) in [([1, 0], [5, 18]), ([0, 0], [4, 18]), ([1, 1], [4, 18])] {
        view.objects[0].tile = tile;
        view.objects[0].footprint = footprint;
        assert_eq!(
            compile(&view, SceneLimits::default()),
            Err(Error::InvalidValue)
        );
    }
}

#[test]
fn surfaces_are_checked_and_counted() {
    let limits = SceneLimits::default();
    let limit = Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    let view = bridge(mean());
    let compiled = |change: &dyn Fn(&mut WorldView)| {
        let mut view = view.clone();
        change(&mut view);
        compile(&view, limits).map(|_| ())
    };
    let empty = || Arc::new(HeightField::empty());
    assert_eq!(compiled(&|_| {}), Ok(()));
    // Number 0 is the level's own ground, in its own field.
    let own = compiled(&|view| drop(view.surfaces.insert((0, 0), empty())));
    assert_eq!(own, Err(Error::InvalidValue));
    // An object's surface must exist, on its own level.
    let other = compiled(&|view| view.objects[0].surface = 2);
    assert_eq!(other, Err(Error::InvalidValue));
    let elsewhere = compiled(&|view| {
        let road = view.surfaces.remove(&(0, 1)).unwrap();
        view.surfaces.insert((1, 1), road);
    });
    assert_eq!(elsewhere, Err(Error::InvalidValue));
    let unknown = compiled(&|view| {
        view.surfaces.insert((1, 1), empty());
        view.objects.push(WorldObject {
            level: 1,
            ..person(9_000, [0, 0], 1)
        });
    });
    assert_eq!(unknown, Err(Error::InvalidValue));
    // A surface of a level that is not there waits for it.
    let waiting = compiled(&|view| drop(view.surfaces.insert((1, 1), empty())));
    assert_eq!(waiting, Ok(()));

    // The last number is one like any other.
    let last = compiled(&|view| {
        view.surfaces.insert((0, u16::MAX), Arc::new(road()));
        view.objects.push(ground(9_000, [2, 8], u16::MAX));
    });
    assert_eq!(last, Ok(()));

    let malformed = compiled(&|view| {
        let mut heights = road();
        heights.width = 5;
        view.surfaces.insert((0, 2), Arc::new(heights));
    });
    assert_eq!(malformed, Err(Error::InvalidValue));
    let many = |count: usize| {
        compiled(&|view| {
            let numbers = (1..).take(count);
            let more = numbers.map(|number| ((3, number), empty()));
            view.surfaces.extend(more);
        })
    };
    assert_eq!(many(MAXIMUM_SURFACES - 1), Ok(()));
    assert_eq!(many(MAXIMUM_SURFACES), limit);
    let cells = |count: usize| {
        compiled(&|view| {
            let wide = HeightField {
                origin: [0, 0],
                width: u32::try_from(count).unwrap(),
                height: 1,
                heights: vec![Some(0); count],
            };
            view.surfaces.insert((0, 2), Arc::new(wide));
        })
    };
    let spare = MAXIMUM_HEIGHT_FIELD_CELLS - 4 * 18;
    assert_eq!(cells(spare), Ok(()));
    assert_eq!(cells(spare + 1), limit);
}

#[test]
fn a_kept_world_follows_its_surfaces() {
    let whole = |view: &WorldView| {
        let mut update = WorldUpdate {
            heights: Some(view.heights.clone()),
            stretch: Some(view.stretch),
            ground_layer_ranks: Some(view.ground_layer_ranks),
            surfaces: view
                .surfaces
                .iter()
                .map(|(key, heights)| (*key, Some(Arc::clone(heights))))
                .collect(),
            ..WorldUpdate::default()
        };
        for object in &view.objects {
            update.put(object.clone());
        }
        update
    };
    for projection in [camera().projection, TOP_DOWN] {
        let camera = Camera {
            projection,
            ..camera()
        };
        let mut view = bridge(highest());
        view.objects.push(person(2_000, [2, 8], 1));
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        world.frame(whole(&view), camera, 0).unwrap();
        let mut follow = |update: WorldUpdate| {
            let kept = world.frame(update, camera, 0)?;
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert_eq!(kept, fresh);
            let mut anew = RetainedWorld::new(camera, SceneLimits::default());
            let anew = anew.frame(whole(&world.view()), camera, 0).unwrap();
            assert_eq!(kept.quads(), anew.quads());
            Ok(kept)
        };
        let surface = |key, heights: Option<HeightField>| WorldUpdate {
            surfaces: BTreeMap::from([(key, heights.map(Arc::new))]),
            ..WorldUpdate::default()
        };
        let before = follow(WorldUpdate::default()).unwrap();
        // Other heights.
        let mut lower = road();
        lower.heights.iter_mut().for_each(|height| {
            *height = height.map(|height| height / 2);
        });
        let changed = follow(surface((0, 1), Some(lower))).unwrap();
        assert_ne!(changed.quads(), before.quads());
        // One more, and somebody who steps up to it.
        let mut roof = surface((0, 2), Some(road()));
        roof.put(person(2_000, [2, 8], 2));
        roof.put(ground(3_000, [2, 8], 2));
        follow(roof).unwrap();
        // It cannot go while they are on it, and nothing changes then.
        assert_eq!(
            follow(surface((0, 2), None)),
            Err(UpdateError::World(Error::InvalidValue))
        );
        follow(WorldUpdate::default()).unwrap();
        let mut gone = surface((0, 2), None);
        gone.put(person(2_000, [2, 8], 1));
        gone.remove(SemanticId(3_000));
        gone.surfaces.insert((0, 1), Some(Arc::new(road())));
        let after = follow(gone).unwrap();
        assert_eq!(after.quads(), before.quads());
    }
}
