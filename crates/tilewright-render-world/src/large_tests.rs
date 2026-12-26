// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{
    Anchor, AnimationFrame, Camera, Error, Projection, RetainedWorld, WorldObject, WorldUpdate,
    WorldView, compile, draw_order,
    large::Part,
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
    let mut parts: Vec<_> = all.iter().filter(|quad| quad.semantic_id.0 == 1).collect();
    parts.sort_by_key(|quad| quad.part);
    for quad in &parts[..2] {
        if (middle(quad)[0] - middle(raised)[0]).abs() < 13.0 {
            assert!(raised.painter_order > quad.painter_order);
        }
    }
}

#[test]
fn last_pixels_of_strips_draw_after_the_ground_before_them_and_under_all_who_stand_there() {
    for (footprint, side) in [([3, 1], 0), ([1, 3], 1)] {
        for slot in [1_u16, 2] {
            // On the tile before this strip, somebody of a lower rank.
            let mut tile = [2, 2];
            tile[side] = 3 - i64::from(slot);
            let ground = WorldObject {
                anchor: Anchor::Ground,
                layer_rank: 1,
                ..thing(3, tile, [1, 1], [48, 23])
            };
            let person = WorldObject {
                layer_rank: 2,
                ..thing(2, tile, [1, 1], [20, 40])
            };
            let view = view(vec![person, thing(1, [1, 1], footprint, [160, 60]), ground]);
            let objects: Vec<_> = view.objects.iter().collect();
            let order = draw_order(&view, &objects, false, SceneLimits::default()).unwrap();
            let at = |object, part| {
                let mut draws = order.entries.iter().map(|(.., draw)| draw);
                draws.position(|draw| (draw.object, draw.part) == (object, part))
            };
            let band = at(1, Part::Band(side, slot)).unwrap();
            assert!(at(2, Part::Whole).unwrap() < band, "{tile:?}");
            assert!(band < at(0, Part::Whole).unwrap(), "{tile:?}");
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
fn a_kept_world_draws_the_strips_of_a_fresh_one() {
    let bed = WorldObject {
        underfoot: true,
        ..thing(2, [2, 3], [1, 2], [60, 40])
    };
    let twice = WorldObject {
        double_draw: true,
        ..thing(3, [4, 0], [3, 2], [130, 110])
    };
    let start = view(vec![thing(1, [0, 0], [3, 2], [130, 110]), bed, twice]);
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
}

/// The fewest quads that a view compiles with.
fn least_quads(view: &WorldView) -> usize {
    let fits = |most: &usize| {
        let limits = SceneLimits {
            maximum_quads: *most,
            ..SceneLimits::default()
        };
        compile(view, limits).is_ok()
    };
    (1..2_000).find(fits).unwrap()
}

/// The fewest raster samples that a view compiles with.
pub(crate) fn charge(view: &WorldView) -> u64 {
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
}

#[test]
fn strips_are_charged_alike_wherever_they_lie_and_not_much_more() {
    let turned = WorldObject {
        rotation_degrees: 20.0,
        ..thing(1, [1, 1], [2, 3], [130, 100])
    };
    // By rounding, its sides are upright at some places only, and end in this
    // strip or the next.
    let on_its_side = WorldObject {
        rotation_degrees: 270.0,
        ..turned.clone()
    };
    for (index, art) in [thing(1, [1, 1], [3, 2], [130, 100]), turned, on_its_side]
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
            // Turned art has no rectangles.
            let times = [3, 7, 7][index];
            assert!(
                cost <= times * whole,
                "{index} at {zoom}: {cost} for {whole}"
            );
            let limits = SceneLimits {
                maximum_raster_samples: cost,
                ..SceneLimits::default()
            };
            view.camera.center = [90.0, 3.0];
            let away = charge(&view).abs_diff(cost);
            let most = if index == 2 { cost / 100 } else { 0 };
            assert!(away <= most, "{index} at {zoom}: {away} more or less");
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
fn large_art_is_charged_its_largest_frame_and_what_shows_through() {
    let sizes = [[130, 110], [60, 40], [200, 160]];
    let mut art = thing(1, [1, 1], [3, 2], sizes[2]);
    let alone = charge(&view(vec![art.clone()]));
    let most = least_quads(&view(vec![art.clone()]));
    let frame = art.animation.frames[0];
    art.animation.frames = (10..)
        .zip(sizes)
        .map(|(id, [width, height])| AnimationFrame {
            texture: texture(id, width, height),
            millis: 100,
            ..frame
        })
        .collect();
    assert_eq!(charge(&view(vec![art.clone()])), alone);
    assert_eq!(least_quads(&view(vec![art.clone()])), most);
    art.show_through = 0.5;
    assert_eq!(least_quads(&view(vec![art.clone()])), 2 * most);
}

#[test]
fn the_ground_before_flat_art_may_start_anywhere() {
    // A few pixels high and over 30 strips wide: a move of part of a pixel
    // brings another piece out in every one of them.
    let art = WorldObject {
        offset_px: [19.0, 13.0],
        scale: [1.97, 0.35],
        show_through: 0.5,
        ..thing(1, [1, 1], [1, 2], [144, 35])
    };
    let mut view = view(vec![art.clone()]);
    view.camera.projection = Projection::Isometric {
        tile_width: 16,
        tile_height: 8,
    };
    view.camera.zoom = 0.5;
    let place = |step: u32| {
        let step = f64::from(step);
        [step * 0.373 % 6.0, step * 0.219 % 6.0]
    };
    for start in 0..8 {
        view.camera.center = place(start);
        let limits = SceneLimits {
            maximum_quads: least_quads(&view),
            maximum_raster_samples: charge(&view),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(view.camera, limits);
        let update = WorldUpdate {
            objects: [(art.semantic_id, Some(art.clone()))].into(),
            ..WorldUpdate::default()
        };
        world.frame(update, view.camera, 0).unwrap();
        for step in 0..60 {
            let camera = Camera {
                center: place(step),
                ..view.camera
            };
            let frame = world.frame(WorldUpdate::default(), camera, 0);
            assert!(frame.is_ok(), "{start} {step}");
        }
    }
}

#[test]
fn a_camera_move_brings_out_no_more_of_large_art_than_was_charged() {
    let twice = WorldObject {
        double_draw: true,
        ..thing(1, [0, 0], [2, 2], [96, 100])
    };
    // A pixel wider than its footprint: by rounding, either end lies in one
    // more strip at some places.
    let wide = thing(1, [0, 0], [2, 2], [97, 34]);
    for (art, zoom, centers) in [
        (twice, 1.0, [[90.0, 0.0], [2.0, 2.0]]),
        (wide, 1.25, [[2.848, 0.960], [3.043, 2.474]]),
    ] {
        let mut view = view(vec![art.clone()]);
        (view.camera.zoom, view.camera.center) = (zoom, centers[0]);
        let limits = SceneLimits {
            maximum_quads: least_quads(&view),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(view.camera, limits);
        let update = WorldUpdate {
            objects: [(art.semantic_id, Some(art))].into(),
            ..WorldUpdate::default()
        };
        world.frame(update, view.camera, 0).unwrap();
        view.camera.center = centers[1];
        let frame = world.frame(WorldUpdate::default(), view.camera, 0);
        assert!(frame.is_ok(), "zoom {zoom}: {frame:?}");
    }
}

/// With smooth edges the last pixels reach half a pixel further up and no more.
/// At whole zooms of 2:1 tiles nothing needs that.
#[test]
fn smooth_edges_overlap_strips_by_half_a_pixel() {
    let mut view = view(vec![thing(1, [0, 0], [2, 2], [96, 100])]);
    for (tile_height, zoom, most) in [
        (24, 1.5, 0.5),
        (24, 0.75, 0.5),
        (24, 1.0, 0.0),
        (24, 2.0, 0.0),
        (30, 2.0, 0.5),
    ] {
        view.camera.projection = Projection::Isometric {
            tile_width: 48,
            tile_height,
        };
        view.camera.zoom = zoom;
        view.smooth_edges = false;
        let plain = quads(&view);
        view.smooth_edges = true;
        let smooth = quads(&view);
        assert_eq!(plain.len(), smooth.len());
        let top = |quad: &Quad| {
            let heights = quad.positions.iter().map(|at| at[1]);
            heights.fold(f32::MAX, f32::min)
        };
        let further = plain.iter().zip(&smooth).map(|(plain, smooth)| {
            assert_eq!(plain.part, smooth.part);
            let further = top(plain) - top(smooth);
            assert!(further >= 0.0, "{tile_height} high, zoom {zoom}");
            further
        });
        let further = further.fold(0.0, f32::max);
        assert!(
            (further - most).abs() < 0.01,
            "{tile_height} high, zoom {zoom}: {further}"
        );
    }
}
