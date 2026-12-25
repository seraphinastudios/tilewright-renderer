// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{
    Anchor, Camera, Error, Projection, RetainedWorld, WorldObject, WorldUpdate, WorldView, compile,
    tests::{field, texture},
};
use tilewright_scene::{Quad, Sampling, SceneLimits, SemanticId};

fn view(objects: Vec<WorldObject>) -> WorldView {
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [2.0, 2.0],
        zoom: 1.0,
        width: 640,
        height: 480,
        sampling: Sampling::Nearest,
    };
    WorldView {
        revision: 1,
        ground_layer_ranks: 2,
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

fn thing(id: u32, tile: [i64; 2], footprint: [u16; 2], size: [u32; 2]) -> WorldObject {
    let picture = texture(u64::from(id), size[0], size[1]);
    WorldObject {
        footprint,
        ..WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, picture)
    }
}

fn quads(view: &WorldView) -> Vec<Quad> {
    compile(view, SceneLimits::default())
        .unwrap()
        .quads()
        .to_vec()
}

fn middle(quad: &Quad) -> [f32; 2] {
    [0, 1].map(|axis| quad.positions.iter().map(|at| at[axis]).sum::<f32>() / 4.0)
}

/// Whether every quad of `front` that overlaps one of `behind` draws later.
fn covers(quads: &[Quad], front: u32, behind: u32) -> [bool; 2] {
    let bounds = |quad: &Quad, axis: usize| {
        let at = quad.positions.map(|at| at[axis]);
        [
            at.into_iter().fold(f32::MAX, f32::min),
            at.into_iter().fold(f32::MIN, f32::max),
        ]
    };
    let mut met = false;
    let mut always = true;
    for a in quads.iter().filter(|quad| quad.semantic_id.0 == front) {
        for b in quads.iter().filter(|quad| quad.semantic_id.0 == behind) {
            let over = (0..2).all(|axis| {
                let (a, b) = (bounds(a, axis), bounds(b, axis));
                a[0].max(b[0]) + 1.0 < a[1].min(b[1])
            });
            met |= over;
            always &= !over || a.painter_order > b.painter_order;
        }
    }
    [met, always]
}

#[test]
fn who_stands_before_the_rear_of_large_art_covers_it() {
    for (footprint, tile) in [([3, 1], [0, 1]), ([1, 3], [1, 0])] {
        // As high as a person only, and so not over their feet.
        let mut view = view(vec![
            thing(1, [0, 0], footprint, [160, 60]),
            thing(2, tile, [1, 1], [20, 40]),
        ]);
        let shown = |view: &WorldView| covers(&quads(view), 2, 1);
        view.objects[0].offset_px[0] = if footprint[0] == 3 { -24.0 } else { 24.0 };
        let all = quads(&view);
        let person = all.iter().position(|quad| quad.semantic_id.0 == 2).unwrap();
        let beside = |quad: &&Quad| {
            (middle(quad)[0] - middle(&all[person])[0]).abs() < 13.0 && quad.semantic_id.0 == 1
        };
        assert!(
            all[..person].iter().any(|quad| beside(&quad)),
            "{footprint:?}"
        );
        // Behind it, it covers them.
        view.objects[1].tile = [tile[0] - tile[0].signum(), tile[1] - tile[1].signum()];
        view.objects[1].tile = view.objects[1].tile.map(|at| at - 1);
        let [met, _] = shown(&view);
        assert!(met);
        assert_eq!(covers(&quads(&view), 1, 2), [true, true], "{footprint:?}");
    }
}

#[test]
fn art_of_one_tile_or_no_wider_than_the_front_one_stays_whole() {
    for (footprint, size) in [([1, 1], [200, 90]), ([3, 3], [40, 90])] {
        let view = view(vec![thing(1, [0, 0], footprint, size)]);
        assert_eq!(quads(&view).len(), 1, "{footprint:?}");
        assert_eq!(quads(&view)[0].part, 2);
    }
    let mut above = view(vec![thing(1, [0, 0], [3, 1], [160, 60])]);
    above.camera.projection = Projection::TopDown { tile_size: 32 };
    assert_eq!(quads(&above).len(), 1);
}

#[test]
fn strips_draw_after_the_ground_under_them_and_before_what_rises_in_front() {
    let ground =
        |id, tile| WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(9, 48, 23));
    let tiles = (0..5).flat_map(|y| (0..5).map(move |x| [x, y]));
    let mut view = view(
        (100..)
            .zip(tiles)
            .map(|(id, tile)| ground(id, tile))
            .collect(),
    );
    let mut large = thing(1, [1, 1], [3, 1], [96, 60]);
    large.offset_px = [-24.0, 0.0];
    view.objects.push(large);
    // All ground is level: no tile covers any of the art but in front.
    let all = quads(&view);
    let last = |quad: &Quad| {
        let [x, y] = middle(quad);
        all.iter()
            .filter(|other| {
                other.semantic_id.0 >= 100 && other.painter_order > quad.painter_order && {
                    let [a, b] = middle(other);
                    (a - x).abs() / 24.0 + (b - y).abs() / 12.0 < 0.9
                }
            })
            .count()
    };
    for quad in all.iter().filter(|quad| quad.semantic_id.0 == 1) {
        assert_eq!(last(quad), 0, "{:?}", quad.positions);
    }
    // A raised tile before the rear one covers the art there.
    let mut heights = [Some(0); 25];
    heights[5 * 2 + 1] = Some(20);
    view.heights = field([0, 0], 5, 5, &heights);
    view.stretch.enabled = false;
    assert!(covers(&quads(&view), 100 + 11, 1)[0]);
    let all = quads(&view);
    let raised = all.iter().find(|quad| quad.semantic_id.0 == 111).unwrap();
    for quad in all.iter().filter(|quad| quad.semantic_id.0 == 1) {
        if (middle(quad)[0] - middle(raised)[0]).abs() < 13.0 && quad.part < 0x0802 {
            assert!(raised.painter_order > quad.painter_order);
        }
    }
}

#[test]
fn who_stands_on_a_bed_covers_it() {
    for footprint in [[1, 2], [2, 1]] {
        let bed = |underfoot| {
            let mut bed = thing(1, [1, 1], footprint, [72, 50]);
            bed.offset_px[0] = if footprint[0] == 2 { -12.0 } else { 12.0 };
            WorldObject { underfoot, ..bed }
        };
        let person = |tile| WorldObject {
            layer_rank: 4,
            ..thing(2, tile, [1, 1], [20, 40])
        };
        for tile in [[1, 1], [footprint[0].into(), footprint[1].into()]] {
            let view = view(vec![person(tile), bed(true)]);
            assert_eq!(
                covers(&quads(&view), 2, 1),
                [true, true],
                "{footprint:?} {tile:?}"
            );
        }
        let front = view(vec![person([1, 1]), bed(false)]);
        assert!(!covers(&quads(&front), 2, 1)[1]);
        // Behind it, it covers them.
        for tile in [[0, 0], [0, 1], [1, 0]] {
            let view = view(vec![person(tile), bed(true)]);
            assert!(covers(&quads(&view), 1, 2)[1], "{footprint:?} {tile:?}");
        }
    }
    let mut ground = thing(1, [0, 0], [1, 1], [48, 23]);
    (ground.anchor, ground.underfoot) = (Anchor::Ground, true);
    assert_eq!(
        compile(&view(vec![ground]), SceneLimits::default()),
        Err(Error::InvalidValue)
    );
}

#[test]
fn everybody_on_large_ground_covers_it() {
    let mut floor = thing(1, [0, 0], [4, 3], [168, 84]);
    (floor.anchor, floor.layer_rank) = (Anchor::Ground, 0);
    for x in 0..4 {
        for y in 0..3 {
            let person = thing(2, [x, y], [1, 1], [20, 40]);
            let mut view = view(vec![floor.clone(), person]);
            assert_eq!(covers(&quads(&view), 2, 1), [true, true], "{x} {y}");
            let heights = (0..12).map(|at| Some(at % 4 * 5)).collect::<Vec<_>>();
            view.heights = field([0, 0], 4, 3, &heights);
            view.stretch.linked_corners = true;
            assert!(quads(&view).len() > 100);
        }
    }
    floor.footprint = [16, 17];
    assert_eq!(
        compile(&view(vec![floor]), SceneLimits::default()),
        Err(Error::InvalidValue)
    );
}

#[test]
fn a_kept_world_draws_the_strips_of_a_fresh_one() {
    let mut floor = thing(3, [0, 0], [4, 4], [192, 95]);
    (floor.anchor, floor.layer_rank) = (Anchor::Ground, 0);
    let bed = WorldObject {
        underfoot: true,
        ..thing(2, [2, 3], [1, 2], [60, 40])
    };
    let start = view(vec![thing(1, [0, 0], [3, 2], [130, 110]), bed, floor]);
    let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
    let mut update = WorldUpdate {
        ground_layer_ranks: Some(2),
        objects: start
            .objects
            .iter()
            .map(|o| (o.semantic_id, Some(o.clone())))
            .collect(),
        ..WorldUpdate::default()
    };
    for center in [
        [2.0, 2.0],
        [2.3, 1.9],
        [12.0, -7.0],
        [-6.0, 8.0],
        [90.0, 0.0],
    ] {
        let camera = Camera {
            center,
            ..start.camera
        };
        let scene = world.frame(std::mem::take(&mut update), camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
        assert_eq!(scene, fresh, "{center:?}");
    }
    // The tile under a pixel is the one drawn there.
    world
        .frame(WorldUpdate::default(), start.camera, 0)
        .unwrap();
    for (tile, pixel) in [
        ([0, 0], [320, 204]),
        ([3, 0], [392, 240]),
        ([0, 3], [248, 240]),
        ([3, 3], [320, 276]),
    ] {
        assert_eq!(world.ground_tile(SemanticId(3), pixel).unwrap().tile, tile);
    }
}

#[test]
fn strips_are_charged_alike_wherever_they_lie_and_not_much_more() {
    let turned = WorldObject {
        rotation_degrees: 20.0,
        ..thing(1, [1, 1], [2, 3], [130, 100])
    };
    let floor = WorldObject {
        anchor: Anchor::Ground,
        ..thing(1, [1, 1], [2, 3], [120, 60])
    };
    let charge = |view: &WorldView| {
        let fits = |most| {
            let limits = SceneLimits {
                maximum_raster_samples: most,
                ..SceneLimits::default()
            };
            compile(view, limits).is_ok()
        };
        let (mut low, mut high) = (0, 1 << 24);
        while low < high {
            let middle = u64::midpoint(low, high);
            if fits(middle) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        low
    };
    for (index, art) in [thing(1, [1, 1], [3, 2], [130, 100]), turned, floor]
        .into_iter()
        .enumerate()
    {
        for zoom in [1.0, 1.5, 3.0] {
            let mut view = view(vec![art.clone()]);
            view.camera.zoom = zoom;
            let cost = charge(&view);
            let mut plain = view.clone();
            plain.objects[0].footprint = [1, 1];
            let whole = charge(&plain);
            // A floor is charged a box for every tile.
            let times = if index == 2 { 11 } else { 7 };
            assert!(
                cost <= times * whole,
                "{index} at {zoom}: {cost} for {whole}"
            );
            let limits = SceneLimits {
                maximum_raster_samples: cost,
                ..SceneLimits::default()
            };
            view.camera.center = [90.0, 3.0];
            assert_eq!(charge(&view), cost, "{index} at {zoom}: out of view");
            // A kept world is not checked again while the camera moves.
            let mut world = RetainedWorld::new(view.camera, limits);
            let update = WorldUpdate {
                objects: [(art.semantic_id, Some(art.clone()))].into(),
                ..WorldUpdate::default()
            };
            world.frame(update, view.camera, 0).unwrap();
            for step in 0..60 {
                let step = f64::from(step);
                let mut camera = view.camera;
                camera.center = [2.0 + step * 0.0371, 2.0 - step * 0.0573];
                let frame = world.frame(WorldUpdate::default(), camera, 0);
                assert!(frame.is_ok(), "{index} at {zoom}, step {step}");
            }
        }
    }
}

#[test]
fn every_piece_of_large_ground_has_its_own_number() {
    let mut most = [0; 2];
    for footprint in [[1, 2], [2, 1], [2, 2], [3, 3], [1, 7]] {
        for slope in [0, 1, 5] {
            for size in [[72, 36], [144, 72], [250, 170]] {
                let mut view = view(vec![WorldObject {
                    anchor: Anchor::Ground,
                    ..thing(1, [1, 1], footprint, size)
                }]);
                view.camera.width = 4_000;
                view.camera.height = 4_000;
                view.stretch.linked_corners = true;
                view.slope_light.strength = 1.0;
                let heights = (0..100).map(|at| Some((at % 10 * 3 + at / 10 % 3 * 2) * slope));
                view.heights = field([0, 0], 10, 10, &heights.collect::<Vec<_>>());
                let scene = compile(&view, SceneLimits::default()).unwrap();
                let mut parts: Vec<_> = scene.quads().iter().map(|quad| quad.part).collect();
                parts.sort_unstable();
                parts.dedup();
                assert_eq!(
                    parts.len(),
                    scene.quads().len(),
                    "{footprint:?} {slope} {size:?}"
                );
                let mut tiles = std::collections::BTreeMap::new();
                for quad in scene.quads() {
                    *tiles.entry(quad.part / 127).or_insert(0) += 1;
                }
                let most = &mut most[usize::from(slope > 0)];
                *most = tiles.into_values().fold(*most, usize::max);
            }
        }
    }
    assert!(
        most[0] <= super::TILE_QUADS[0] && most[1] <= super::TILE_QUADS[1],
        "{most:?}"
    );
}

#[test]
fn double_drawn_large_art_draws_all_of_it_again() {
    let mut view = view(vec![thing(1, [1, 1], [2, 2], [96, 90])]);
    let once = quads(&view);
    assert!(once.len() > 1);
    view.objects[0].double_draw = true;
    let twice = quads(&view);
    assert_eq!(twice.len(), 2 * once.len());
    let mut parts: Vec<_> = twice.iter().map(|quad| quad.part).collect();
    parts.sort_unstable();
    parts.dedup();
    assert_eq!(parts.len(), twice.len());
}

#[test]
fn bent_large_ground_stays_within_its_picture() {
    let ground = WorldObject {
        anchor: Anchor::Ground,
        layer_rank: 1,
        ..thing(1, [1, 1], [2, 2], [96, 48])
    };
    let mut view = view(vec![ground]);
    let heights: Vec<_> = (0..16).map(|index| Some(index % 3 * 4)).collect();
    view.heights = field([0, 0], 4, 4, &heights);
    let all = quads(&view);
    assert!(all.len() > 16, "{}", all.len());
    for quad in all {
        let inside = |uv: f32| (-0.000_1..=1.000_1).contains(&uv);
        assert!(
            quad.uvs.iter().flatten().all(|uv| inside(*uv)),
            "{:?}",
            quad.uvs
        );
    }
}
