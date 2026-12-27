// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::many_single_char_names
)]

use super::{
    Anchor, AnimationFrame, Camera, CliffArt, ContactShadow, Cutaway, EffectStyle, Error, FogField,
    FogStyle, GlowEffect, GroundPicture, GroundPictureError, HeightField, Level, Lighting,
    MAXIMUM_OBJECT_FACES, Projection, RetainedWorld, UpdateError, Visibility, WorldObject,
    WorldUpdate, WorldView, compile,
    face_tests::south,
    tests::{field, texture},
};
use crate::{
    repair::{MOST_NEAR, REPAIRED, keeps_place},
    storeys::{CHARGED, Charges},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{MAXIMUM_SCENE_TEXTURES, Quad, Sampling, SceneLimits, SemanticId};

const LIMIT: Error = Error::Scene(tilewright_scene::Error::LimitExceeded);
const STOREY: i32 = 48;
const ART: u32 = 900;

fn camera(center: [f64; 2]) -> Camera {
    Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center,
        zoom: 1.0,
        width: 400,
        height: 300,
        sampling: Sampling::Nearest,
    }
}

/// The front corner of tile (2, 2) is in the middle of the picture.
fn view(objects: Vec<WorldObject>) -> WorldView {
    let storey = Level {
        elevation: STOREY,
        heights: HeightField::empty(),
    };
    let deck = field([0, 0], 5, 5, &[Some(30); 25]);
    WorldView {
        revision: 1,
        ground_layer_ranks: 2,
        cut_at_floors: true,
        levels: [(1, Arc::new(storey))].into(),
        surfaces: [((0, 1), Arc::new(deck))].into(),
        objects,
        ..RetainedWorld::new(camera([3.0, 3.0]), SceneLimits::default()).view()
    }
}

fn floor(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject {
        level: 1,
        ..WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(1, 48, 23))
    }
}

fn deck(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject {
        level: 0,
        surface: 1,
        ..floor(id, tile)
    }
}

fn art(width: u32, height: u32) -> WorldObject {
    let picture = texture(2, width, height);
    WorldObject::new(SemanticId(ART), [2, 2], 3, Anchor::Standing, picture)
}

/// The view's quads in order. Their numbers leave room for draws that show
/// nothing.
fn quads(view: &WorldView) -> Vec<Quad> {
    let scene = compile(view, SceneLimits::default()).unwrap();
    let quads = scene.quads().iter().copied();
    quads
        .map(|quad| Quad {
            painter_order: 0,
            ..quad
        })
        .collect()
}

fn uncut(view: &WorldView) -> Vec<Quad> {
    let mut view = view.clone();
    view.cut_at_floors = false;
    quads(&view)
}

/// The art's quads before and after the last floor.
fn around_floor(quads: &[Quad]) -> [Vec<Quad>; 2] {
    let last = quads.iter().rposition(|quad| quad.semantic_id.0 != ART);
    let (before, after) = quads.split_at(last.unwrap());
    [before, after].map(|part| {
        let art = part.iter().filter(|quad| quad.semantic_id.0 == ART);
        art.copied().collect()
    })
}

/// How far each corner of the quads lies below the edge of a floor this high
/// whose front corner is that of tile (2, 2).
fn below(quads: &[Quad], height: i32) -> Vec<f32> {
    let front = 150.0 - height as f32;
    let corners = quads.iter().flat_map(|quad| quad.positions);
    corners
        .map(|[x, y]| y - front + (x - 200.0).abs() / 2.0)
        .collect()
}

fn highest(quads: &[Quad], height: i32) -> f32 {
    below(quads, height).into_iter().fold(f32::MAX, f32::min)
}

fn area(quads: &[Quad]) -> f32 {
    let triangle = |[a, b, c]: [[f32; 2]; 3]| {
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
    };
    let quads = quads.iter().map(|quad| {
        let [a, b, c, d] = quad.positions;
        triangle([a, b, c]) + triangle([a, c, d])
    });
    quads.sum()
}

#[test]
fn walls_one_storey_high_do_not_show_on_the_floor_above() {
    let wall = WorldObject {
        faces: vec![south(48.0)],
        ..art(1, 1)
    };
    // A picture of a block one storey high, and a shape's side.
    for art in [art(48, 72), wall, art(26, 200)] {
        let view = view(vec![art, floor(1, [2, 2])]);
        let [before, after] = around_floor(&uncut(&view));
        assert!(before.is_empty() && highest(&after, STOREY) < 0.5);
        let [before, after] = around_floor(&quads(&view));
        // The last pixel lies before the floor, everything else below it.
        assert!(!before.is_empty() && !after.is_empty());
        let edge = below(&before, STOREY);
        assert!(
            edge.iter().all(|below| (-1.1..=1.1).contains(below)),
            "{edge:?}"
        );
        // A little more than a pixel, off the middle of any.
        assert!((1.01..=1.1).contains(&highest(&after, STOREY)));
    }
}

#[test]
fn art_ends_at_a_deck_of_its_own_level_too() {
    let mut view = view(vec![art(26, 60), deck(1, [2, 2])]);
    let [before, after] = around_floor(&quads(&view));
    assert!(!before.is_empty() && highest(&after, 30) > 0.9);
    // Who is on the deck, or stands as high as it, is not under it.
    let plain = |view: &WorldView| assert_eq!(quads(view), uncut(view));
    view.objects[0].surface = 1;
    plain(&view);
    view.objects[0].surface = 0;
    view.objects[0].z = 30;
    plain(&view);
    view.objects[0].z = 0;
    view.stretch.enabled = false;
    view.heights = field([2, 2], 1, 1, &[Some(30)]);
    plain(&view);
    view.heights = field([2, 2], 1, 1, &[Some(29)]);
    assert_ne!(quads(&view), uncut(&view));
}

#[test]
fn the_lowest_floor_that_is_drawn_cuts() {
    let mut view = view(vec![art(26, 100), floor(1, [2, 2]), deck(2, [2, 2])]);
    let cut_at = |view: &WorldView| {
        let [_, after] = around_floor(&quads(view));
        [30, STOREY].map(|height| highest(&after, height) > 0.9)
    };
    assert_eq!(cut_at(&view), [true, true]);
    view.objects[2].alpha = 0.49;
    assert_eq!(cut_at(&view), [false, true]);
    view.objects[1].alpha = 0.49;
    assert_eq!(quads(&view), uncut(&view));
    view.objects[1].alpha = 0.5;
    assert_eq!(cut_at(&view), [false, true]);
}

#[test]
fn floors_that_the_cutaway_opens_or_fog_hides_cut_nothing() {
    let mut view = view(vec![art(26, 100), floor(1, [2, 2])]);
    assert_ne!(quads(&view), uncut(&view));
    for opacity in [0.0, 0.75] {
        view.cutaway = Some(Cutaway {
            tile: [2, 2],
            opacity,
            level: 0,
        });
        assert_eq!(quads(&view), uncut(&view), "{opacity}");
    }
    view.cutaway = None;
    let fog = FogField {
        origin: [2, 2],
        width: 1,
        height: 1,
        tiles: vec![Visibility::Unseen],
    };
    view.fog.insert(1, Arc::new(fog));
    assert_eq!(quads(&view), uncut(&view));
}

#[test]
fn overhead_art_is_a_floor_and_other_standing_art_is_not() {
    let roof = |level, z| WorldObject {
        overhead: true,
        level,
        z,
        ..WorldObject::new(
            SemanticId(1),
            [2, 2],
            3,
            Anchor::Standing,
            texture(1, 48, 23),
        )
    };
    let mut view = view(vec![art(26, 200), roof(1, 10)]);
    let cut = quads(&view);
    let kept: Vec<_> = cut
        .iter()
        .filter(|quad| quad.semantic_id.0 == ART && quad.part < 0x8000)
        .copied()
        .collect();
    assert!((0.9..=1.1).contains(&highest(&kept, STOREY + 10)));
    // On the art's own level it only hangs beside it.
    view.objects[1] = roof(0, 48);
    assert_eq!(quads(&view), uncut(&view));
    // Also with something below them both.
    for object in &mut view.objects {
        object.level = 1;
    }
    view.objects.push(WorldObject {
        semantic_id: SemanticId(2),
        tile: [0, 0],
        ..art(26, 20)
    });
    assert_eq!(quads(&view), uncut(&view));
    view.objects.pop();
    view.objects[0].level = 0;
    view.objects[1] = roof(1, 10);
    view.objects[1].overhead = false;
    assert_eq!(quads(&view), uncut(&view));
}

#[test]
fn a_roof_over_several_tiles_of_art_cuts_each_part_once() {
    for (tile, footprint) in [([1, 2], [2, 1]), ([1, 1], [2, 2])] {
        let wall = WorldObject {
            tile,
            footprint,
            ..art(96, 120)
        };
        let roof = WorldObject {
            overhead: true,
            level: 1,
            footprint: [3, 3],
            ..WorldObject::new(
                SemanticId(1),
                [0, 0],
                3,
                Anchor::Standing,
                texture(1, 144, 72),
            )
        };
        let cut = quads(&view(vec![wall, roof]));
        let mut parts: Vec<_> = cut
            .iter()
            .filter(|quad| quad.semantic_id.0 == ART)
            .map(|quad| quad.part)
            .collect();
        let all = parts.len();
        assert!(all > 4, "{all}");
        parts.sort_unstable();
        parts.dedup();
        assert_eq!(parts.len(), all, "{footprint:?}");
    }
}

/// The last pixels of an object, by their places in the picture's order.
fn last_pixels(quads: &[Quad], id: u32) -> Vec<usize> {
    let own = |quad: &Quad| quad.semantic_id.0 == id && quad.part >= 0x8000;
    (0..quads.len()).filter(|at| own(&quads[*at])).collect()
}

#[test]
fn last_pixels_follow_each_other_as_the_parts_of_large_art_do() {
    // Somebody before the rear of large art, under the floor over them both.
    let large = WorldObject {
        tile: [1, 1],
        footprint: [2, 2],
        ..art(96, 120)
    };
    let person = WorldObject {
        semantic_id: SemanticId(5),
        tile: [2, 1],
        layer_rank: 4,
        ..art(26, 90)
    };
    let view = view(vec![large, person, floor(1, [2, 1])]);
    let quads = quads(&view);
    let [large, person] = [ART, 5].map(|id| last_pixels(&quads, id));
    assert!(!large.is_empty() && !person.is_empty());
    assert!(large.last() < person.first(), "{large:?} {person:?}");
}

#[test]
fn only_the_part_under_a_floor_is_cut() {
    let mut tree = art(96, 160);
    tree.tile = [1, 1];
    tree.footprint = [2, 2];
    let left = [floor(1, [1, 2]), floor(2, [2, 2])];
    let right = [floor(1, [2, 1]), floor(2, [2, 2])];
    for (floors, side) in [(left, 0), (right, 1)] {
        let mut view = view(vec![tree.clone()]);
        view.objects.extend(floors[..1].to_vec());
        let all = quads(&view);
        let art = |quad: &&Quad| quad.semantic_id.0 == ART && quad.part < 0x8000;
        let kept: Vec<Quad> = all.iter().filter(art).copied().collect();
        // Half tiles from the left: only the outer one of the covered side.
        let tops = [0, 1, 2, 3].map(|half| {
            let from = 152.0 + 24.0 * half as f32;
            let inside = |[x, _]: &[f32; 2]| *x > from + 1.0 && *x < from + 23.0;
            let in_half = |quad: &&Quad| {
                let middle = quad.positions.map(|[x, _]| x).iter().sum::<f32>() / 4.0;
                inside(&[middle, 0.0])
            };
            let quads: Vec<Quad> = kept.iter().filter(in_half).copied().collect();
            quads
                .iter()
                .flat_map(|quad| quad.positions)
                .map(|[_, y]| y)
                .fold(f32::MAX, f32::min)
        });
        let covered = if side == 0 { 0 } else { 3 };
        for (half, top) in tops.into_iter().enumerate() {
            assert_eq!(top > 60.0, half == covered, "{side}: {tops:?}");
        }
        view.objects.push(floors[1].clone());
        let all = quads(&view);
        let kept: Vec<Quad> = all.iter().filter(art).copied().collect();
        assert!(area(&kept) < 96.0 * 160.0 * 0.75);
    }
}

#[test]
fn every_part_of_art_ends_there_and_keeps_its_place() {
    let glowing = WorldObject {
        glow: Some(GlowEffect {
            color: [1.0; 4],
            radius_px: 8.0,
            pulse_millis: 0,
        }),
        contact: Some(ContactShadow {
            radius: 0.5,
            strength: 1.0,
        }),
        ..art(26, 100)
    };
    let turned = WorldObject {
        rotation_degrees: 30.0,
        scale: [2.0, 1.0],
        offset_px: [5.0, -7.0],
        ..art(26, 100)
    };
    for art in [glowing, turned] {
        let view = view(vec![art, floor(1, [2, 2])]);
        let whole = uncut(&view);
        let [before, after] = around_floor(&quads(&view));
        assert!(highest(&after, STOREY) > 0.9);
        assert!(!before.is_empty());
        // Every texture coordinate lies where it did.
        for piece in before.iter().chain(&after) {
            let from = whole.iter().filter(|quad| {
                quad.semantic_id.0 == ART
                    && (quad.resource_id, quad.spot) == (piece.resource_id, piece.spot)
            });
            let fits = from.clone().any(|quad| {
                let [a, b, _, d] = quad.positions;
                let edge = |to: [f32; 2]| [to[0] - a[0], to[1] - a[1]];
                let (u, v) = (edge(b), edge(d));
                let det = u[0] * v[1] - u[1] * v[0];
                piece.positions.iter().zip(piece.uvs).all(|(at, uv)| {
                    let [x, y] = edge(*at);
                    let s = (x * v[1] - y * v[0]) / det;
                    let t = (u[0] * y - u[1] * x) / det;
                    let expected = [0, 1].map(|axis| {
                        let [a, b, _, d] = quad.uvs.map(|uv| uv[axis]);
                        a + s * (b - a) + t * (d - a)
                    });
                    (expected[0] - uv[0]).abs() < 1.0e-3 && (expected[1] - uv[1]).abs() < 1.0e-3
                })
            });
            assert!(fits, "{piece:?}");
        }
    }
}

#[test]
fn what_is_cut_away_does_not_show_through() {
    let mut person = art(26, 100);
    person.show_through = 0.5;
    let view = view(vec![person, floor(1, [2, 2])]);
    let shown: Vec<Quad> = quads(&view)
        .into_iter()
        .filter(|quad| quad.part & 0xC000 == 0x4000)
        .collect();
    assert!(!shown.is_empty());
    assert!(highest(&shown, STOREY) > 0.9);
}

#[test]
fn a_bent_floor_cuts_along_its_drawn_edge() {
    let mut view = view(vec![art(48, 100), floor(1, [2, 2])]);
    let bent = Level {
        elevation: STOREY,
        heights: field([2, 2], 2, 1, &[Some(0), Some(12)]),
    };
    view.levels.insert(1, Arc::new(bent));
    // The tile's front and right corner are 6 higher than its left one.
    let [_, after] = around_floor(&quads(&view));
    let below = after.iter().flat_map(|quad| quad.positions).map(|[x, y]| {
        let across = x - 200.0;
        let slope = if across < 0.0 { 0.25 } else { -0.5 };
        y - (96.0 + across * slope)
    });
    let nearest = below.fold(f32::MAX, f32::min);
    assert!((0.9..=1.1).contains(&nearest), "{nearest}");
}

#[test]
fn nothing_changes_without_the_option_a_higher_level_or_seen_from_above() {
    let mut view = view(vec![art(26, 40), floor(1, [2, 2])]);
    // Art that does not reach the floor.
    assert_eq!(quads(&view), uncut(&view));
    view.objects[0] = art(26, 200);
    assert_ne!(quads(&view), uncut(&view));
    view.objects[1].tile = [3, 3];
    assert_eq!(quads(&view), uncut(&view));
    view.objects[1].tile = [2, 2];
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    assert_eq!(quads(&view), uncut(&view));
    view.camera = camera([3.0, 3.0]);
    view.objects[1].level = 0;
    assert_eq!(quads(&view), uncut(&view));
}

/// All of a view but its camera, as one update.
fn update(view: &WorldView) -> WorldUpdate {
    let levels = view.levels.iter();
    let objects = view.objects.iter();
    WorldUpdate {
        ground_layer_ranks: Some(view.ground_layer_ranks),
        cut_at_floors: Some(view.cut_at_floors),
        levels: levels
            .map(|(level, field)| (*level, Some(field.clone())))
            .collect(),
        objects: objects
            .map(|object| (object.semantic_id, Some(object.clone())))
            .collect(),
        slope_light: Some(view.slope_light),
        ground_pictures: pictures_towards(&BTreeMap::new(), &view.ground_pictures),
        ..WorldUpdate::default()
    }
}

/// Every number whose picture is another one, or none any more.
fn pictures_towards(
    last: &BTreeMap<u16, GroundPicture>,
    next: &BTreeMap<u16, GroundPicture>,
) -> BTreeMap<u16, Option<GroundPicture>> {
    let numbers = last.keys().chain(next.keys());
    numbers
        .filter(|number| last.get(number) != next.get(number))
        .map(|number| (*number, next.get(number).copied()))
        .collect()
}

/// Opens or closes what covers the art.
fn cutaway(on: bool) -> WorldUpdate {
    WorldUpdate {
        cutaway: Some(on.then_some(Cutaway {
            tile: [2, 2],
            level: 0,
            opacity: 0.0,
        })),
        ..WorldUpdate::default()
    }
}

#[test]
fn a_kept_world_cuts_as_a_fresh_one() {
    let mut start = view(vec![art(200, 100), floor(1, [2, 2]), floor(2, [2, 1])]);
    start.cut_at_floors = false;
    let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
    let mut last = Vec::new();
    let option = |on| WorldUpdate {
        cut_at_floors: Some(on),
        ..WorldUpdate::default()
    };
    let steps = [
        (update(&start), camera([3.0, 3.0])),
        (option(true), camera([3.0, 3.0])),
        (WorldUpdate::default(), camera([3.3, 2.8])),
        // The art hangs over the left and the right edge of the picture.
        (WorldUpdate::default(), camera([7.0, -1.0])),
        (WorldUpdate::default(), camera([-1.0, 7.0])),
        (cutaway(true), camera([3.3, 2.8])),
        (cutaway(false), camera([3.3, 2.8])),
        (option(false), camera([3.3, 2.8])),
    ];
    for (step, (update, camera)) in steps.into_iter().enumerate() {
        let scene = world.frame(update, camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
        assert_eq!(scene, fresh, "{step}");
        assert_ne!(scene.quads(), last, "{step}");
        last = scene.quads().to_vec();
    }
}

#[test]
fn cuts_count_against_the_limits() {
    // More strips than there are part numbers for.
    let mut wide = view(vec![art(2_000, 200), floor(1, [2, 2])]);
    wide.objects[0].scale = [4.0, 1.0];
    wide.stretch.enabled = false;
    assert!(compile(&wide, SceneLimits::default()).is_ok());
    wide.camera.projection = Projection::Isometric {
        tile_width: 16,
        tile_height: 8,
    };
    assert_eq!(compile(&wide, SceneLimits::default()).unwrap_err(), LIMIT);
    let fits = view(vec![art(26, 100), floor(1, [2, 2])]);
    let count = quads(&fits).len();
    let limits = |maximum_quads| SceneLimits {
        maximum_quads,
        ..SceneLimits::default()
    };
    assert_eq!(compile(&fits, limits(count - 1)).unwrap_err(), LIMIT);
    assert!(compile(&fits, limits(200)).is_ok());
    // Floors over a large area, with the front sides of what stands there.
    let mut plain = WorldObject {
        anchor: Anchor::Standing,
        overhead: true,
        ..floor(1, [0, 0])
    };
    plain.footprint = [511, 511];
    let mut large = view(vec![art(26, 100), plain.clone()]);
    assert!(compile(&large, SceneLimits::default()).is_ok());
    plain.semantic_id = SemanticId(2);
    plain.footprint = [4, 1];
    large.objects.push(plain);
    assert_eq!(compile(&large, SceneLimits::default()).unwrap_err(), LIMIT);
}

/// The least raster samples a view fits into.
fn charge(view: &WorldView) -> u64 {
    let fits = |maximum_raster_samples| {
        let limits = SceneLimits {
            maximum_raster_samples,
            ..SceneLimits::default()
        };
        compile(view, limits).is_ok()
    };
    let (mut below, mut fitting) = (0, SceneLimits::default().maximum_raster_samples);
    while below + 1 < fitting {
        let middle = u64::midpoint(below, fitting);
        if fits(middle) {
            fitting = middle;
        } else {
            below = middle;
        }
    }
    fitting
}

#[test]
fn cut_art_is_charged_alike_wherever_it_lies_and_not_much_more() {
    let wall = WorldObject {
        faces: vec![south(48.0)],
        ..art(1, 1)
    };
    let turned = WorldObject {
        rotation_degrees: 20.0,
        ..art(60, 100)
    };
    for (index, art) in [
        wall,
        art(48, 72),
        art(200, 90),
        turned,
        art(40, 46),
        art(40, 47),
        art(40, 48),
    ]
    .into_iter()
    .enumerate()
    {
        for zoom in [1.0, 1.5, 3.0] {
            let mut view = view(vec![art.clone(), floor(1, [2, 2])]);
            view.camera.zoom = zoom;
            let cut = charge(&view);
            let mut plain = view.clone();
            plain.cut_at_floors = false;
            let whole = charge(&plain);
            view.camera.center = [90.0, 3.0];
            assert_eq!(charge(&view), cut, "{index} at {zoom}: out of view");
            view.camera.center = [3.0, 3.0];
            assert!(cut <= 7 * whole, "{index} at {zoom}: {cut} for {whole}");
            // A world kept while the camera moves is not checked again, so its
            // scene must stay within what the first frame was charged.
            let limits = SceneLimits {
                maximum_raster_samples: cut,
                ..SceneLimits::default()
            };
            // Nor does it matter whether the art is in view at first.
            let mut world = RetainedWorld::new(view.camera, limits);
            let mut away = view.camera;
            away.center = [90.0, 3.0];
            world.frame(update(&view), away, 0).unwrap();
            for step in 0..60 {
                let step = f64::from(step);
                let mut moved = view.camera;
                moved.center = [3.0 + step * 0.0371, 3.0 - step * 0.0573];
                let frame = world.frame(WorldUpdate::default(), moved, 0);
                assert!(frame.is_ok(), "{index} at {zoom}, step {step}");
            }
        }
    }
}

#[test]
fn art_far_out_of_sight_is_refused_as_that_in_view_is() {
    let large = WorldObject {
        semantic_id: SemanticId(7),
        footprint: [2, 2],
        ..art(110, 90)
    };
    for art in [art(48, 72), large] {
        let view = view(vec![art.clone(), floor(1, [2, 2])]);
        let fits = SceneLimits {
            maximum_quads: least_quads(&view),
            maximum_raster_samples: charge(&view),
            ..SceneLimits::default()
        };
        let fewer = [
            SceneLimits {
                maximum_quads: fits.maximum_quads - 1,
                ..fits
            },
            SceneLimits {
                maximum_raster_samples: fits.maximum_raster_samples - 1,
                ..fits
            },
        ];
        for center in [[3.0, 3.0], [60.0, 3.0], [-900.0, 70_000.0]] {
            let mut view = view.clone();
            view.camera.center = center;
            assert!(compile(&view, fits).is_ok(), "{center:?}");
            for limits in fewer {
                assert!(compile(&view, limits).is_err(), "{center:?}");
                // Nor does a kept world take in what it never showed.
                let mut world = RetainedWorld::new(view.camera, limits);
                let mut whole = update(&view);
                whole.remove(art.semantic_id);
                world.frame(whole, view.camera, 0).unwrap();
                let mut arrives = WorldUpdate::default();
                arrives.put(art.clone());
                let refused = world.frame(arrives, view.camera, 0);
                assert!(refused.is_err(), "{center:?}");
            }
        }
    }
}

#[test]
fn corners_of_a_cut_face_keep_their_own_shade() {
    // Its corners do not change evenly, so its two triangles are cut apart.
    let mut face = south(80.0);
    face.shade = [1.0, 0.25, 1.0, 1.0];
    let wall = WorldObject {
        faces: vec![face],
        ..art(1, 1)
    };
    let view = view(vec![wall, floor(1, [2, 2])]);
    let whole = uncut(&view);
    let whole = whole.iter().find(|quad| quad.semantic_id.0 == ART).unwrap();
    let [a, b, c, d] = [0, 1, 2, 3].map(|corner| (whole.positions[corner], whole.shade[corner]));
    let at = |[p, q, r]: [([f32; 2], f32); 3], [x, y]: [f32; 2]| {
        let edge = |to: [f32; 2]| [to[0] - p.0[0], to[1] - p.0[1]];
        let (u, v, w) = (edge(q.0), edge(r.0), edge([x, y]));
        let det = u[0] * v[1] - u[1] * v[0];
        let s = (w[0] * v[1] - w[1] * v[0]) / det;
        let t = (u[0] * w[1] - u[1] * w[0]) / det;
        let inside = s > -0.01 && t > -0.01 && s + t < 1.01;
        inside.then_some(p.1 + s * (q.1 - p.1) + t * (r.1 - p.1))
    };
    for piece in quads(&view).iter().filter(|quad| quad.semantic_id.0 == ART) {
        for (point, shade) in piece.positions.iter().zip(piece.shade) {
            let shades = [at([a, b, c], *point), at([a, c, d], *point)];
            let fits = shades
                .iter()
                .flatten()
                .any(|own| (own - shade).abs() < 0.01);
            assert!(fits, "{point:?}: {shade} for {shades:?}");
        }
        // A piece lies in one triangle: its middle has the mean of its shades.
        let mean = |values: [f32; 3]| values.iter().sum::<f32>() / 3.0;
        let [x, y] = [0, 1].map(|axis| mean([0, 1, 2].map(|i| piece.positions[i][axis])));
        let shades = [at([a, b, c], [x, y]), at([a, c, d], [x, y])];
        let shade = mean([0, 1, 2].map(|corner| piece.shade[corner]));
        let fits = shades
            .iter()
            .flatten()
            .any(|own| (own - shade).abs() < 0.01);
        assert!(fits, "{shade} for {shades:?}");
    }
}

#[test]
fn closing_a_floor_is_charged_at_once() {
    let mut view = view(vec![art(200, 90), floor(1, [2, 2])]);
    let closed = charge(&view);
    view.cutaway = cutaway(true).cutaway.unwrap();
    let open = charge(&view);
    assert!(open < closed);
    let limits = SceneLimits {
        maximum_raster_samples: closed - 1,
        ..SceneLimits::default()
    };
    view.cutaway = None;
    let mut world = RetainedWorld::new(view.camera, limits);
    let first = WorldUpdate {
        cutaway: cutaway(true).cutaway,
        ..update(&view)
    };
    world.frame(first, view.camera, 0).unwrap();
    assert!(world.frame(cutaway(false), view.camera, 0).is_err());
}

#[test]
fn pieces_out_of_view_count_against_the_quads() {
    let mut view = view(vec![art(200, 90), floor(1, [2, 2])]);
    view.camera.center = [90.0, 3.0];
    let limits = SceneLimits {
        maximum_quads: 4,
        ..SceneLimits::default()
    };
    assert_eq!(compile(&view, limits).unwrap_err(), LIMIT);
    view.cut_at_floors = false;
    assert!(compile(&view, limits).is_ok());
}

#[test]
fn every_frame_of_an_animation_has_all_part_numbers() {
    let mut art = art(300, 100);
    let sizes = (0..1_024).map(|size| texture(2, 300 + size % 40, 100 + size / 40));
    art.animation.frames = sizes
        .map(|texture| super::AnimationFrame::whole(texture, 1))
        .collect();
    assert!(compile(&view(vec![art, floor(1, [2, 2])]), SceneLimits::default()).is_ok());
}

#[test]
fn a_contact_shadow_ends_at_a_low_deck() {
    let low = WorldObject {
        contact: Some(ContactShadow {
            radius: 0.5,
            strength: 1.0,
        }),
        ..art(10, 4)
    };
    let mut view = view(vec![low, deck(1, [2, 2])]);
    let deck = field([2, 2], 1, 1, &[Some(12)]);
    view.surfaces.insert((0, 1), Arc::new(deck));
    let [before, after] = around_floor(&quads(&view));
    assert!(!before.is_empty());
    assert!(highest(&after, 12) > 0.9);
}

#[test]
fn the_last_pixels_lie_on_what_is_behind_the_art() {
    // Right under the floor, and so over whoever stands there.
    let behind = WorldObject {
        semantic_id: SemanticId(5),
        tile: [2, 1],
        ..art(26, 60)
    };
    let mut view = view(vec![art(48, 90), behind, floor(1, [2, 2])]);
    let order = |view: &WorldView| {
        let mut ids: Vec<u32> = quads(view).iter().map(|quad| quad.semantic_id.0).collect();
        ids.dedup();
        ids
    };
    assert_eq!(order(&view), [5, ART, 1, ART]);
    // Each under its own floor: the rear one draws first.
    view.objects[0].tile = [1, 1];
    view.objects[0].footprint = [2, 2];
    view.objects[0].animation = art(96, 140).animation;
    view.objects.remove(1);
    view.objects.push(floor(2, [2, 1]));
    assert_eq!(order(&view), [ART, 2, ART, 1, ART]);
}

/// What a screen shows of a town and a little around it: houses of 9 x 7 tiles,
/// streets of 2, a wall on each tile of a house's edge, a picture without
/// `faces`.
fn town([width, height]: [u32; 2], zoom: f32, storeys: i16, faces: usize) -> WorldView {
    let mut objects = Vec::new();
    let mut put = |object: WorldObject| {
        let id = SemanticId(u32::try_from(objects.len()).unwrap() + 1);
        objects.push(WorldObject {
            semantic_id: id,
            ..object
        });
    };
    let [across, down] = [width, height].map(|size| f64::from(size) / 2.0 / f64::from(zoom) + 72.0);
    let on_screen = |x: i64, y: i64| {
        ((x - y).abs() * 24) as f64 <= across && ((x + y).abs() * 12) as f64 <= down
    };
    let reach = ((across / 48.0 + down / 24.0) as i64) + 1;
    for (x, y) in (-reach..reach).flat_map(|x| (-reach..reach).map(move |y| (x, y))) {
        if !on_screen(x, y) {
            continue;
        }
        let ground = |level| WorldObject {
            level,
            ..floor(1, [x, y])
        };
        put(ground(0));
        let [a, b] = [x.rem_euclid(11), y.rem_euclid(9)];
        if a >= 9 || b >= 7 {
            continue;
        }
        for level in 0..storeys {
            put(ground(level + 1));
            if a == 0 || b == 0 || a == 8 || b == 6 {
                put(WorldObject {
                    tile: [x, y],
                    level,
                    faces: vec![south(48.0); faces],
                    ..art(48, 72)
                });
            }
        }
    }
    let mut view = view(objects);
    for level in 1..=storeys {
        let storey = Level {
            elevation: STOREY * i32::from(level),
            heights: HeightField::empty(),
        };
        view.levels.insert(level, Arc::new(storey));
    }
    view.camera = Camera {
        center: [0.0, 0.0],
        zoom,
        width,
        height,
        ..view.camera
    };
    view
}

#[test]
fn ordinary_towns_fit_the_default_limits() {
    let full_hd = [1_920, 1_080];
    for (size, storeys, faces) in [
        (full_hd, 1, 0),
        (full_hd, 2, 0),
        (full_hd, 2, 2),
        ([2_560, 1_440], 2, 2),
    ] {
        let view = town(size, 1.0, storeys, faces);
        let scene = compile(&view, SceneLimits::default());
        let drawn = scene.expect("the town fits").quads().len();
        assert!(drawn > uncut(&view).len(), "{size:?}, {storeys}, {faces}");
    }
    // Nor does zooming out a little refuse what fits.
    for (storeys, faces) in [(2, 3), (3, 2)] {
        let mut view = town(full_hd, 1.0, storeys, faces);
        for zoom in [1.0, 0.99, 0.75] {
            view.camera.zoom = zoom;
            let scene = compile(&view, SceneLimits::default());
            assert!(scene.is_ok(), "{storeys}, {faces}, zoom {zoom}");
        }
    }
}

/// Faces of a sign that hangs between two heights.
fn hanging(low: f32, high: f32) -> Vec<super::ObjectFace> {
    let mut face = south(high);
    face.corners[0][2] = low;
    face.corners[1][2] = low;
    vec![face]
}

#[test]
fn a_cut_lies_alike_at_every_scale_of_heights() {
    let roof = WorldObject {
        overhead: true,
        level: 1,
        faces: hanging(30.0, 31.0),
        ..WorldObject::new(SemanticId(1), [2, 2], 3, Anchor::Standing, texture(1, 1, 1))
    };
    let sign = WorldObject {
        faces: hanging(30.0, 70.0),
        ..art(1, 1)
    };
    let large = WorldObject {
        tile: [1, 1],
        footprint: [2, 2],
        ..art(96, 120)
    };
    let picture = WorldObject {
        faces: Vec::new(),
        z: 0,
        ..roof.clone()
    };
    // The third one stands on high ground and only just reaches the floor.
    for (ground, objects) in [
        (0, vec![art(26, 120), roof]),
        (0, vec![sign, floor(1, [2, 2])]),
        (40, vec![art(26, 18), floor(1, [2, 2])]),
        (12, vec![large.clone(), floor(1, [2, 2]), floor(2, [2, 1])]),
        (12, vec![large, picture]),
    ] {
        let mut view = view(objects);
        view.surfaces.clear();
        let mut at = |scale: f32| {
            let units = |pixels: i32| (pixels as f32 / scale) as i32;
            view.heights = field([0, 0], 5, 5, &[Some(units(ground)); 25]);
            let storey = Level {
                elevation: units(48),
                heights: HeightField::empty(),
            };
            view.levels.insert(1, Arc::new(storey));
            view.stretch.pixels_per_unit = scale;
            (quads(&view), uncut(&view))
        };
        let (cut, whole) = at(1.0);
        assert_ne!(cut, whole);
        assert_eq!(at(0.5).0, cut);
        assert_eq!(at(2.0).0, cut);
    }
    // Without height, a level floor lies above nothing.
    let mut flat = view(vec![art(26, 120), floor(1, [2, 2])]);
    flat.stretch.pixels_per_unit = 0.0;
    assert_eq!(quads(&flat), uncut(&flat));
}

#[test]
fn a_picture_overhead_cuts_where_it_is_drawn_on_uneven_ground() {
    let mut heights = [Some(16); 9];
    heights[4] = Some(0);
    let uneven = field([1, 1], 3, 3, &heights);
    let roof = |level, surface| WorldObject {
        overhead: true,
        level,
        surface,
        ..WorldObject::new(
            SemanticId(1),
            [2, 2],
            3,
            Anchor::Standing,
            texture(1, 48, 23),
        )
    };
    let mut view = view(vec![art(26, 120), roof(1, 0)]);
    view.stretch.enabled = true;
    view.stretch.linked_corners = true;
    view.stretch.cliff_threshold = Some(16);
    view.stretch.rule = super::CornerRule::Max;
    let storey = Level {
        elevation: STOREY,
        heights: uneven.clone(),
    };
    view.levels.insert(1, Arc::new(storey));
    let cut = quads(&view);
    let kept: Vec<_> = cut
        .into_iter()
        .filter(|quad| quad.semantic_id.0 == ART && quad.part < 0x8000)
        .collect();
    let nearest = highest(&kept, STOREY + 16);
    assert!((0.9..=1.1).contains(&nearest), "{nearest}");
    // So does each part of large art.
    view.objects[0] = WorldObject {
        tile: [1, 1],
        footprint: [2, 2],
        ..art(96, 120)
    };
    let under: Vec<_> = quads(&view)
        .into_iter()
        .filter(|quad| quad.semantic_id.0 == ART)
        .filter(|quad| {
            let across = quad.positions.map(|[x, _]| (x - 200.0).abs());
            across.into_iter().fold(0.0, f32::max) <= 24.0
        })
        .collect();
    let last = under.iter().map(|quad| highest(&[*quad], STOREY + 16));
    let shown = last.clone().filter(|nearest| *nearest > 0.0);
    let nearest = shown.fold(f32::MAX, f32::min);
    assert!((0.9..=1.1).contains(&nearest), "{nearest}");
    assert!(last.fold(f32::MAX, f32::min) >= -1.1);
    // Who stands level with a deck on such ground is not under it.
    view.objects[0] = art(26, 120);
    view.heights = uneven.clone();
    view.levels.clear();
    view.surfaces = [((0, 1), Arc::new(uneven))].into();
    view.objects[1] = roof(0, 1);
    assert_eq!(quads(&view), uncut(&view));
}

#[test]
fn moving_the_camera_never_refuses_a_kept_world() {
    // The art touches the strip under the floor by less than a pixel, or not.
    let edge = WorldObject {
        tile: [1, 1],
        footprint: [2, 2],
        ..art(49, 100)
    };
    // The narrow one stays whole wherever no floor reaches it.
    let narrow = WorldObject {
        animation: art(48, 100).animation,
        ..edge.clone()
    };
    let places = [[3.001_37, 2.999_29], [3.0, 3.0]];
    for (art, center) in [&edge, &narrow]
        .into_iter()
        .flat_map(|art| places.map(|center| (art, center)))
    {
        let mut view = view(vec![art.clone(), floor(1, [2, 1])]);
        view.surfaces.clear();
        view.camera.center = center;
        let limits = SceneLimits {
            maximum_quads: least_quads(&view),
            maximum_raster_samples: charge(&view),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(view.camera, limits);
        world.frame(update(&view), view.camera, 0).unwrap();
        for step in 0..400 {
            let by = f64::from(step) * 0.000_37;
            let camera = camera([2.95 + by, 3.0 - by * 0.7]);
            let kept = world.frame(WorldUpdate::default(), camera, 0);
            assert!(kept.is_ok(), "{center:?}, {step}");
        }
    }
}

#[test]
fn a_move_that_brings_out_more_of_wide_art_is_charged_before() {
    // Both found by search: the first view shows less than the second one.
    let halo = WorldObject {
        footprint: [2, 2],
        scale: [1.04, 0.81],
        offset_px: [16.0, 16.0],
        glow: Some(GlowEffect {
            color: [1.0; 4],
            radius_px: 8.0,
            pulse_millis: 0,
        }),
        ..art(111, 74)
    };
    let under_halo = [
        [0, 0],
        [0, 2],
        [1, 0],
        [2, 1],
        [2, 3],
        [3, 0],
        [3, 1],
        [3, 3],
        [4, 1],
        [4, 3],
        [4, 4],
    ];
    let small = WorldObject {
        footprint: [3, 2],
        scale: [1.27, 0.35],
        offset_px: [-18.0, -14.0],
        ..art(189, 123)
    };
    let under_small = [
        [0, 0],
        [0, 2],
        [0, 3],
        [1, 2],
        [1, 4],
        [2, 0],
        [3, 0],
        [4, 1],
        [4, 2],
        [4, 4],
    ];
    let cases = [
        (
            halo,
            &under_halo[..],
            (1.25, 241, 220),
            [[0.173, 1.157], [0.545, 4.502]],
        ),
        (
            small,
            &under_small[..],
            (0.35, 259, 200),
            [[3.205, 0.911], [1.968, 3.056]],
        ),
    ];
    for (art, floors, (zoom, width, height), [from, to]) in cases {
        let mut objects = vec![WorldObject {
            tile: [1, 1],
            ..art
        }];
        objects.extend((1..).zip(floors).map(|(id, tile)| floor(id, *tile)));
        let mut view = view(objects);
        view.camera = Camera {
            projection: Projection::Isometric {
                tile_width: 16,
                tile_height: 8,
            },
            center: from,
            zoom,
            width,
            height,
            ..view.camera
        };
        let limits = SceneLimits {
            maximum_quads: least_quads(&view),
            maximum_raster_samples: charge(&view),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(view.camera, limits);
        world.frame(update(&view), view.camera, 0).unwrap();
        let camera = Camera {
            center: to,
            ..view.camera
        };
        let kept = world.frame(WorldUpdate::default(), camera, 0);
        assert!(kept.is_ok(), "zoom {zoom}");
    }
}

#[test]
fn piles_under_many_floors_are_refused_before_they_are_ordered() {
    let pile = |count: u32| {
        let things = (0..count).map(|index| WorldObject {
            semantic_id: SemanticId(10_000 + index),
            ..art(26, 100)
        });
        let floors = (0..count).map(|index| floor(1 + index, [2, 2]));
        view(things.chain(floors).collect())
    };
    let limits = SceneLimits::default();
    assert!(compile(&pile(100), limits).is_ok());
    let pile = pile(400);
    let objects: Vec<_> = pile.objects.iter().collect();
    let error = super::draw_order(&pile, &objects, false, limits).unwrap_err();
    assert_eq!(error, LIMIT);
}

#[test]
fn a_floor_that_the_fog_uncovers_is_charged_at_once() {
    let fog = |sight| {
        let tile = FogField {
            origin: [2, 2],
            width: 1,
            height: 1,
            tiles: vec![sight],
        };
        [(1, Arc::new(tile))]
    };
    let mut view = view(vec![art(48, 100), floor(1, [2, 2])]);
    let seen = least_quads(&view);
    view.fog = fog(Visibility::Unseen).into();
    let hidden = least_quads(&view);
    assert!(hidden < seen);
    let limits = SceneLimits {
        maximum_quads: seen - 1,
        ..SceneLimits::default()
    };
    let cover = |sight| WorldUpdate {
        fog: fog(sight).map(|(level, tile)| (level, Some(tile))).into(),
        ..WorldUpdate::default()
    };
    let mut world = RetainedWorld::new(view.camera, limits);
    let first = WorldUpdate {
        fog: cover(Visibility::Unseen).fog,
        ..update(&view)
    };
    world.frame(first, view.camera, 0).unwrap();
    let uncovered = world.frame(cover(Visibility::Visible), view.camera, 0);
    assert!(uncovered.is_err());
}

#[test]
fn last_pixels_under_a_roof_or_a_deck_lie_on_the_art_behind() {
    let roof = WorldObject {
        semantic_id: SemanticId(1),
        surface: 1,
        overhead: true,
        ..art(48, 23)
    };
    let behind = WorldObject {
        semantic_id: SemanticId(5),
        tile: [2, 1],
        ..art(26, 20)
    };
    // A deck draws after who stands behind it, and so do they.
    for floor in [roof, deck(1, [2, 2])] {
        let quads = quads(&view(vec![art(48, 90), behind.clone(), floor]));
        let at = |wanted: &dyn Fn(&Quad) -> bool| quads.iter().position(wanted).unwrap();
        let last = at(&|quad| quad.semantic_id.0 == ART && quad.part >= 0x8000);
        assert!(at(&|quad| quad.semantic_id.0 == 5) < last);
        assert!(last < at(&|quad| quad.semantic_id.0 == 1));
    }
}

/// The least limit of quads a view fits into.
fn least_quads(view: &WorldView) -> usize {
    let (mut below, mut fitting) = (0, 20_000);
    while below + 1 < fitting {
        let middle = usize::midpoint(below, fitting);
        let limits = SceneLimits {
            maximum_quads: middle,
            ..SceneLimits::default()
        };
        if compile(view, limits).is_ok() {
            fitting = middle;
        } else {
            below = middle;
        }
    }
    fitting
}

#[test]
fn copies_of_cut_art_count_wherever_they_lie() {
    let wide = WorldObject {
        show_through: 0.5,
        ..art(384, 120)
    };
    let mut view = view(vec![wide, floor(1, [2, 2])]);
    let drawn = quads(&view).len();
    let near = least_quads(&view);
    let center = std::mem::replace(&mut view.camera.center, [1_000.0, 0.0]);
    assert!(quads(&view).is_empty());
    assert_eq!(least_quads(&view), near);
    view.camera.center = center;
    view.objects[0].show_through = 0.0;
    let copies = drawn - quads(&view).len();
    let charged = near - least_quads(&view);
    assert!(copies > 10 && charged >= copies, "{charged} {copies}");
}

#[test]
fn the_frame_with_most_pieces_counts() {
    let mut view = view(vec![art(200, 90), floor(1, [2, 2])]);
    let most = least_quads(&view);
    let frames = [(20, 60), (200, 90), (60, 60)];
    view.objects[0].animation.frames = frames
        .map(|(width, height)| AnimationFrame::whole(texture(2, width, height), 100))
        .to_vec();
    for clock in [0, 100, 200] {
        view.clock_millis = clock;
        assert_eq!(least_quads(&view), most, "{clock}");
    }
}

/// Numbers that look random and are the same in every run.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, end: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from((self.0 >> 11) % u64::from(end)).unwrap()
    }

    fn one_in(&mut self, count: u32) -> bool {
        self.below(count) == 0
    }
}

/// Some art under some floors.
fn random_view(numbers: &mut Numbers) -> WorldView {
    let mut art = art(10 + numbers.below(180), 20 + numbers.below(160));
    art.tile = [1, 1];
    art.footprint = [0; 2].map(|_| 1 + u16::try_from(numbers.below(3)).unwrap());
    if numbers.one_in(4) {
        art.faces = vec![south(20.0 + numbers.below(60) as f32)];
        art.footprint = [1, 1];
    } else {
        if numbers.one_in(3) {
            art.rotation_degrees = numbers.below(360) as f32;
        }
        art.glow = numbers.one_in(3).then_some(GlowEffect {
            color: [1.0; 4],
            radius_px: 8.0,
            pulse_millis: 0,
        });
        art.contact = numbers.one_in(3).then_some(ContactShadow {
            radius: 0.5,
            strength: 1.0,
        });
        if numbers.one_in(3) {
            art.show_through = 0.5;
        }
        if art.show_through == 0.0 && numbers.one_in(3) {
            art.hidden_line = Some(super::HiddenLine {
                inner: [0.0, 0.0, 0.0, 0.5],
                ..super::HiddenLine::default()
            });
        }
    }
    let mut objects = vec![art];
    for (id, tile) in (1..).zip((0..5).flat_map(|x| (0..5).map(move |y| [x, y]))) {
        if numbers.one_in(2) {
            objects.push(floor(id, tile));
        }
    }
    let mut view = view(objects);
    view.camera.zoom = [1.0, 2.0, 1.37, 0.6][numbers.below(4) as usize];
    view.camera.width = 161 + numbers.below(200);
    view.camera.height = 121 + numbers.below(100);
    view.lighting = numbers.one_in(2).then(|| Lighting {
        ambient: [0.5; 3],
        ..Lighting::default()
    });
    view
}

#[test]
fn a_kept_world_is_a_fresh_one_wherever_the_camera_goes() {
    let mut numbers = Numbers(7);
    for case in 0..300 {
        let view = random_view(&mut numbers);
        // Only what the first frame needs, so that it must have counted all.
        let limits = SceneLimits {
            maximum_quads: least_quads(&view),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(view.camera, limits);
        let start = WorldUpdate {
            lighting: Some(view.lighting),
            ..update(&view)
        };
        world.frame(start, view.camera, 0).unwrap();
        for frame in 0..30 {
            let mut camera = view.camera;
            camera.center = [0; 2].map(|_| f64::from(numbers.below(6_000)) / 1_000.0);
            let kept = world.frame(WorldUpdate::default(), camera, 0);
            let kept = kept.unwrap_or_else(|_| panic!("{case}, {frame}: refused"));
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(kept == fresh, "{case}, {frame}: {:?}", camera.center);
        }
    }
}

#[test]
fn frames_of_one_size_are_charged_by_where_they_reach() {
    // Only the second one reaches the floor.
    let mut art = art(200, 30);
    let frame = |down| AnimationFrame {
        pivot: Some([100.0, down]),
        ..AnimationFrame::whole(texture(2, 200, 30), 100)
    };
    art.animation.frames = vec![frame(30.0), frame(66.0)];
    let mut view = view(vec![art, floor(1, [2, 2])]);
    let charges = [0, 100].map(|clock| {
        view.clock_millis = clock;
        charge(&view)
    });
    assert_eq!(charges[0], charges[1]);
}

#[test]
fn double_drawn_art_under_a_surface_that_lies_nowhere_stays_whole() {
    let wall = WorldObject {
        double_draw: true,
        ..art(48, 100)
    };
    let roof = WorldObject {
        surface: 1,
        z: 40,
        overhead: true,
        ..WorldObject::new(
            SemanticId(1),
            [2, 2],
            3,
            Anchor::Standing,
            texture(1, 48, 23),
        )
    };
    let mut view = view(vec![wall, roof]);
    view.levels.clear();
    let nowhere = field([2, 2], 1, 1, &[None]);
    view.surfaces.insert((0, 1), Arc::new(nowhere));
    assert_eq!(quads(&view), uncut(&view));
}

#[test]
fn tiles_without_a_floor_take_no_draws() {
    let long = WorldObject {
        tile: [2, -997],
        footprint: [1, 1_000],
        ..art(48, 100)
    };
    let view = view(vec![long, floor(1, [2, 2])]);
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let last = scene.quads().iter().map(|quad| quad.painter_order).max();
    // The strips of the art and the floor.
    assert!(last < Some(10), "{last:?}");
}

#[test]
fn faces_stand_as_high_as_their_lowest_corner() {
    // A roof high above its level leaves all under it whole.
    let mut roof = WorldObject {
        level: 1,
        overhead: true,
        faces: vec![super::ObjectFace {
            corners: [
                [0.0, 0.0, 50.0],
                [1.0, 0.0, 50.0],
                [1.0, 1.0, 50.0],
                [0.0, 1.0, 50.0],
            ],
            ..south(0.0)
        }],
        ..art(1, 1)
    };
    roof.semantic_id = SemanticId(1);
    let mut view = view(vec![art(26, 80), roof]);
    assert_eq!(quads(&view), uncut(&view));
    view.objects[0] = art(26, 120);
    assert_ne!(quads(&view), uncut(&view));
    // A wall that hangs above a floor is not under it.
    let mut wall = south(48.0);
    for corner in &mut wall.corners {
        corner[2] += 48.0;
    }
    let hanging = WorldObject {
        faces: vec![wall],
        ..art(1, 1)
    };
    view.objects = vec![hanging, floor(1, [2, 2])];
    assert_eq!(quads(&view), uncut(&view));
}

#[test]
fn a_contact_shadow_on_a_slope_ends_at_a_low_deck() {
    let low = WorldObject {
        contact: Some(ContactShadow {
            radius: 0.5,
            strength: 1.0,
        }),
        ..art(8, 6)
    };
    let mut view = view(vec![low, deck(1, [2, 2])]);
    // The ground rises by 30 behind the tile.
    let heights = (0..5).flat_map(|y| (0..5).map(move |x| Some(if x + y < 4 { 30 } else { 0 })));
    view.heights = field([0, 0], 5, 5, &heights.collect::<Vec<_>>());
    view.stretch.rule = super::CornerRule::Max;
    view.stretch.linked_corners = true;
    let deck = field([2, 2], 1, 1, &[Some(34)]);
    view.surfaces.insert((0, 1), Arc::new(deck));
    let [before, after] = around_floor(&quads(&view));
    assert!(!before.is_empty());
    assert!(highest(&after, 34) > 0.9, "{}", highest(&after, 34));
}

/// Any object of a small town: a floor, a wall, a window or somebody.
fn anything(numbers: &mut Numbers, id: u32) -> WorldObject {
    let tile = [0; 2].map(|_| i64::from(numbers.below(5)));
    let level = i16::try_from(numbers.below(3)).unwrap();
    let mut object = match numbers.below(8) {
        0..3 => WorldObject {
            level: level.max(1),
            ..floor(id, tile)
        },
        3 => deck(id, tile),
        // A window: its bars lie over its panes, and floors reach only some.
        4 => WorldObject {
            faces: (0..=numbers.below(4))
                .map(|_| south(10.0 + numbers.below(50) as f32))
                .collect(),
            ..art(48, 48)
        },
        5 => WorldObject {
            faces: vec![super::ObjectFace {
                corners: [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]
                    .map(|[x, y]| [x, y, 50.0]),
                ..south(0.0)
            }],
            footprint: [2, 2],
            overhead: true,
            ..art(1, 1)
        },
        _ => {
            let mut art = art(20 + numbers.below(90), 40 + numbers.below(90));
            art.footprint = [0; 2].map(|_| 1 + u16::from(numbers.one_in(3)));
            art.offset_px = [0; 2].map(|_| numbers.below(40) as f32 - 20.0);
            if numbers.one_in(3) {
                let other = texture(3, 30, 60 + numbers.below(60));
                art.animation.frames.push(AnimationFrame::whole(other, 100));
                art.animation.frames[0].millis = 100;
            }
            art.show_through = if numbers.one_in(4) { 0.5 } else { 0.0 };
            art.underfoot = numbers.one_in(8);
            art
        }
    };
    object.semantic_id = SemanticId(id);
    if object.anchor == Anchor::Standing {
        object.surface = u16::from(level == 0 && numbers.one_in(3));
        (object.tile, object.level) = (tile, level);
    }
    if numbers.one_in(6) {
        object.alpha = [0.3, 0.7][numbers.below(2) as usize];
    }
    object
}

/// What a kept world counts for its objects in pieces is what a fresh one does.
fn assert_charged_afresh(world: &RetainedWorld, what: &str) {
    // After a refused frame, nothing is counted until something changes.
    if *world.charges() == Charges::default() {
        return;
    }
    let mut fresh = RetainedWorld::new(world.view().camera, SceneLimits::default());
    let view = world.view();
    let mut whole = update(&view);
    whole.lighting = Some(view.lighting);
    whole.stretch = Some(view.stretch);
    whole.heights = Some(view.heights.clone());
    whole.surfaces = view
        .surfaces
        .iter()
        .map(|(at, field)| (*at, Some(field.clone())))
        .collect();
    whole.fog = view
        .fog
        .iter()
        .map(|(level, fog)| (*level, Some(fog.clone())))
        .collect();
    whole.cutaway = Some(view.cutaway);
    // Seen from elsewhere, and at another time.
    let mut camera = view.camera;
    camera.center = camera.center.map(|at| at * 0.7 + 1.3);
    fresh.frame(whole, camera, 12_345).unwrap();
    assert_eq!(world.charges(), fresh.charges(), "{what}");
}

#[test]
fn what_fits_at_one_place_fits_wherever_the_camera_is() {
    let mut numbers = Numbers(77);
    for world in 0..200 {
        let mut view = random_view(&mut numbers);
        let limits = SceneLimits {
            maximum_quads: least_quads(&view),
            maximum_raster_samples: charge(&view),
            ..SceneLimits::default()
        };
        for _ in 0..12 {
            view.camera.center = [0; 2].map(|_| f64::from(numbers.below(6_000)) / 1_000.0);
            let place = view.camera.center;
            assert!(compile(&view, limits).is_ok(), "{world}, {place:?}");
        }
    }
}

#[test]
fn art_in_two_triangles_fits_wherever_the_camera_is() {
    // Its edges lie on those of tiles, where moving it takes one strip more.
    let wall = WorldObject {
        faces: vec![super::ObjectFace {
            shade: [1.0, 1.0, 1.0, 0.5],
            ..south(48.0)
        }],
        ..art(1, 1)
    };
    let uneven = WorldObject {
        footprint: [1, 2],
        faces: vec![super::ObjectFace {
            corners: [[0.0, 70.0], [2.0, 70.0], [2.0, 0.0], [0.0, 0.0]].map(|[x, z]| [x, 1.0, z]),
            shade: [1.0, 1.0, 1.0, 0.5],
            ..south(0.0)
        }],
        ..art(1, 1)
    };
    // One flat picture here and two triangles there, as its light bends.
    let turned = WorldObject {
        footprint: [4, 1],
        rotation_degrees: 105.0,
        scale: [0.77, 2.0],
        offset_px: [22.58, 9.36],
        z: -11,
        ..art(59, 196)
    };
    let mut numbers = Numbers(5);
    let kinds = [vec![wall, floor(1, [2, 2])], vec![uneven], vec![turned]];
    for (index, objects) in kinds.into_iter().enumerate() {
        for (zoom, tile_width, tile_height) in
            [(0.9, 48, 24), (1.37, 48, 24), (1.85, 48, 24), (1.85, 10, 6)]
        {
            let mut view = view(objects.clone());
            view.lighting = Some(Lighting::default());
            view.camera = Camera {
                projection: Projection::Isometric {
                    tile_width,
                    tile_height,
                },
                zoom,
                width: 1_500,
                height: 1_200,
                ..view.camera
            };
            let limits = SceneLimits {
                maximum_quads: least_quads(&view),
                maximum_raster_samples: charge(&view),
                ..SceneLimits::default()
            };
            for _ in 0..100 {
                view.camera.center = [0; 2].map(|_| f64::from(numbers.below(6_000)) / 1_000.0);
                let place = view.camera.center;
                assert!(compile(&view, limits).is_ok(), "{index}, {zoom}, {place:?}");
            }
        }
    }
}

#[test]
fn turned_art_in_light_counts_little_more_than_it_draws() {
    let pillar = |turn: f32, [width, height]: [u32; 2]| {
        let mut view = view(vec![WorldObject {
            footprint: [1, 3],
            rotation_degrees: turn,
            ..art(width, height)
        }]);
        view.lighting = Some(Lighting::default());
        view
    };
    // Turned by quarters it is one flat picture wherever it lies, as upright
    // art of that shape is, though none of it is upright rectangles.
    let [tall, wide] = [[48, 144], [144, 48]].map(|size| least_quads(&pillar(0.0, size)));
    for (turn, upright) in [(90.0, wide), (180.0, tall), (270.0, wide), (-90.0, wide)] {
        let counted = least_quads(&pillar(turn, [48, 144]));
        assert!(2 * counted < 3 * upright, "{turn}: {counted}, {upright}");
    }
    // Otherwise it counts as a picture or as two triangles, not as both.
    let mut view = pillar(45.0, [48, 144]);
    let counted = least_quads(&view);
    let mut numbers = Numbers(9);
    let drawn = (0..100).map(|_| {
        view.camera.center = [0; 2].map(|_| 2.0 + f64::from(numbers.below(2_000)) / 1_000.0);
        quads(&view).len()
    });
    let most = drawn.max().unwrap();
    assert!((most..=2 * most).contains(&counted), "{counted}, {most}");
}

#[test]
fn nothing_is_missing_at_the_edges_of_the_view() {
    // What lies beside a small view is in the middle of a larger one.
    const MORE: u32 = 100;
    let mut numbers = Numbers(21);
    for case in 0..400 {
        let mut small = random_view(&mut numbers);
        small.camera.center = [0; 2].map(|_| f64::from(numbers.below(9_000)) / 1_000.0 - 2.0);
        let mut large = small.clone();
        large.camera.width += 2 * MORE;
        large.camera.height += 2 * MORE;
        let size = [small.camera.width, small.camera.height].map(|size| size as f32);
        let mut wanted = quads(&large);
        for quad in &mut wanted {
            quad.positions = quad.positions.map(|at| at.map(|at| at - MORE as f32));
        }
        // Not what only touches it, nor pieces too thin for any pixel.
        let inside = |quad: &Quad| {
            [0, 1].into_iter().all(|axis| {
                let at = quad.positions.map(|at| at[axis]);
                let low = at.into_iter().fold(f32::MAX, f32::min);
                let high = at.into_iter().fold(f32::MIN, f32::max);
                high > 0.01 && low < size[axis] - 0.01 && high - low > 0.01
            })
        };
        let of = |quads: Vec<Quad>| -> Vec<_> {
            let quads = quads.into_iter().filter(inside);
            quads
                .map(|quad| (quad.semantic_id, quad.positions))
                .collect()
        };
        let [found, wanted] = [quads(&small), wanted].map(of);
        assert_eq!(found.len(), wanted.len(), "{case}: {:?}", small.camera);
        for (found, wanted) in found.iter().zip(&wanted) {
            let corners = found.1.iter().flatten().zip(wanted.1.iter().flatten());
            let near = corners.into_iter().all(|(a, b)| (a - b).abs() < 0.001);
            assert!(near && found.0 == wanted.0, "{case}: {found:?} {wanted:?}");
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_kept_town_is_a_fresh_one_whatever_changes() {
    let mut numbers = Numbers(11);
    let mut cut = 0;
    for town in 0..12 {
        let mut start = view((1..90).map(|id| anything(&mut numbers, id)).collect());
        let second = Level {
            elevation: 2 * STOREY,
            heights: HeightField::empty(),
        };
        start.levels.insert(2, Arc::new(second));
        let mut camera = start.camera;
        camera.zoom = [1.0, 1.5, 2.0][town % 3];
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        let surfaces = start.surfaces.iter();
        let first = WorldUpdate {
            surfaces: surfaces
                .map(|(at, field)| (*at, Some(field.clone())))
                .collect(),
            ..update(&start)
        };
        world.frame(first, camera, 0).unwrap();
        let mut clock = 0;
        for frame in 0..160 {
            let mut update = WorldUpdate::default();
            for _ in 0..numbers.below(4) {
                let id = 1 + numbers.below(100);
                let next = anything(&mut numbers, id);
                match world.object(SemanticId(id)) {
                    // Most only move.
                    Some(known) if !numbers.one_in(4) => update.put(WorldObject {
                        tile: next.tile,
                        offset_px: if known.anchor == Anchor::Ground {
                            [0.0; 2]
                        } else {
                            [numbers.below(9) as f32, 0.0]
                        },
                        ..known.clone()
                    }),
                    Some(_) if numbers.one_in(3) => update.remove(SemanticId(id)),
                    _ => update.put(next),
                }
            }
            if numbers.one_in(6) {
                let open = Cutaway {
                    tile: [numbers.below(6), numbers.below(6)].map(i64::from),
                    level: 0,
                    opacity: [0.0, 0.6][numbers.below(2) as usize],
                };
                update.cutaway = Some(numbers.one_in(2).then_some(open));
            }
            if numbers.one_in(6) {
                let seen = [
                    Visibility::Visible,
                    Visibility::Remembered,
                    Visibility::Unseen,
                ];
                let fog = FogField {
                    origin: [0, 0],
                    width: 6,
                    height: 6,
                    tiles: (0..36).map(|_| seen[numbers.below(3) as usize]).collect(),
                };
                let level = 1 + i16::try_from(numbers.below(2)).unwrap();
                update
                    .fog
                    .insert(level, (!numbers.one_in(3)).then(|| Arc::new(fog)));
            }
            if numbers.one_in(12) {
                let heights: Vec<_> = (0..36)
                    .map(|_| Some(i32::try_from(numbers.below(3)).unwrap() * 6))
                    .collect();
                let heights = field([0, 0], 6, 6, &heights);
                if numbers.one_in(2) {
                    update.heights = Some(heights);
                } else {
                    let level = Level {
                        elevation: STOREY,
                        heights,
                    };
                    update.levels.insert(1, Some(Arc::new(level)));
                }
            }
            if numbers.one_in(20) {
                update.lighting = Some(numbers.one_in(2).then(|| Lighting {
                    ambient: [0.5; 3],
                    fade_height: 48.0 + numbers.below(2) as f32,
                    ..Lighting::default()
                }));
            }
            if numbers.one_in(40) {
                camera.width = [60, 240, 280][numbers.below(3) as usize];
            }
            if numbers.one_in(40) {
                camera.projection = Projection::Isometric {
                    tile_width: 48,
                    tile_height: [24, 32][numbers.below(2) as usize],
                };
            }
            if numbers.one_in(40) {
                update.stretch = Some(crate::Stretch {
                    pixels_per_unit: [1.0, 0.9][numbers.below(2) as usize],
                    linked_corners: numbers.one_in(2),
                    ..view(Vec::new()).stretch
                });
            }
            if numbers.one_in(40) {
                let heights: Vec<_> = (0..36)
                    .map(|_| Some(i32::try_from(numbers.below(3)).unwrap() * 6))
                    .collect();
                let heights = field([0, 0], 6, 6, &heights);
                update.surfaces.insert((0, 1), Some(Arc::new(heights)));
            }
            if numbers.one_in(30) {
                camera.zoom = [1.0, 1.5, 2.0, 0.8][numbers.below(4) as usize];
            }
            if numbers.one_in(30) {
                update.cut_at_floors = Some(!numbers.one_in(4));
            }
            if numbers.one_in(15) {
                // One that is refused leaves nothing behind.
                let mut refused = update.clone();
                refused.put(floor(1, [0, 0]));
                refused.clear_color = Some([f32::NAN; 4]);
                assert!(world.frame(refused, camera, clock).is_err());
            }
            camera.center = [0; 2].map(|_| f64::from(numbers.below(6_000)) / 1_000.0);
            clock += u64::from(numbers.below(90));
            let what = format!("{town}, {frame}");
            let scene = world.frame(update, camera, clock).unwrap();
            let view = world.view();
            let fresh = compile(&view, SceneLimits::default()).unwrap();
            assert!(scene == fresh, "{what}");
            world.assert_order(&what);
            if view.cut_at_floors {
                cut += usize::from(scene.quads() != uncut(&view));
            }
            if frame % 8 == 0 {
                assert_charged_afresh(&world, &what);
            }
        }
    }
    assert!(cut > 1_000, "{cut}");
}

/// Somebody after a step: elsewhere, or with other art, frames, sorting or
/// strength, but on the same surface.
fn step(numbers: &mut Numbers, projection: Projection, known: &WorldObject) -> WorldObject {
    let mut next = known.clone();
    for axis in 0..2 {
        next.tile[axis] = (next.tile[axis] + i64::from(numbers.below(3)) - 1).clamp(0, 6);
    }
    next.offset_px = [0; 2].map(|_| numbers.below(32) as f32 - 16.0);
    match numbers.below(8) {
        0 => next.sub_layer = i16::try_from(numbers.below(5)).unwrap() - 2,
        1 => next.layer_rank = 1 + u16::try_from(numbers.below(4)).unwrap(),
        2 => {
            let id = 20 + u64::from(numbers.below(9));
            let size = [20 + numbers.below(60), 40 + numbers.below(60)];
            let art = texture(id, size[0], size[1]);
            next.animation.frames = vec![AnimationFrame::whole(art, 100)];
            if numbers.one_in(2) {
                let art = texture(30, 90, 50);
                next.animation.frames.push(AnimationFrame::whole(art, 100));
            }
        }
        3 => next.z = 6 * i32::try_from(numbers.below(4)).unwrap(),
        4 => next.double_draw = numbers.one_in(2),
        5 => next.alpha = [0.4, 1.0][numbers.below(2) as usize],
        6 => {
            let kind = numbers.below(4);
            next.show_through = if kind == 1 { 0.5 } else { 0.0 };
            next.hidden_line = (kind == 2).then(super::HiddenLine::default);
            next.hides = kind != 3;
        }
        _ => {}
    }
    // Not everything goes together with faces, or seen from above.
    let ok = super::object_ok(&next, projection, SceneLimits::default());
    if ok {
        next
    } else {
        step(numbers, projection, known)
    }
}

/// Uneven ground, some walls and people; and unless it is `flat`, a deck and
/// floors.
fn crowd(numbers: &mut Numbers, flat: bool, top_down: bool) -> WorldView {
    let people = 1..40;
    let mut objects: Vec<_> = people.map(|id| anything(numbers, id)).collect();
    for object in &mut objects {
        let plain = object.anchor == Anchor::Standing && object.faces.is_empty();
        if plain && object.show_through == 0.0 && object.semantic_id.0 % 3 == 0 {
            object.hidden_line = Some(super::HiddenLine {
                inner: [0.0, 0.0, 0.0, 0.5],
                ..super::HiddenLine::default()
            });
        }
        object.hides = object.anchor != Anchor::Standing || object.semantic_id.0 % 7 != 0;
    }
    let tiles = (0..7).flat_map(|x| (0..7).map(move |y| [x, y]));
    for (id, tile) in (100..).zip(tiles) {
        let mut ground = floor(id, tile);
        ground.level = 0;
        ground.double_draw = numbers.one_in(6);
        objects.push(ground);
        if tile[0] < 5 && tile[1] < 5 && numbers.one_in(2) {
            objects.push(WorldObject {
                sub_layer: 1,
                ..deck(id + 100, tile)
            });
        }
    }
    if flat {
        // Where nothing lies above, art may draw twice.
        objects.retain(|object| object.level == 0 && object.surface == 0);
        for object in &mut objects {
            if object.anchor == Anchor::Standing {
                let whole = object.alpha >= 1.0 && object.faces.is_empty();
                object.double_draw = whole && !object.overhead;
            }
        }
    }
    if top_down {
        // Faces and shadows are for the other projection.
        objects.retain(|object| object.faces.is_empty());
    }
    let mut view = view(objects);
    let mut uneven = |size: usize, base: i32| -> Vec<_> {
        let height = |_| Some(base + 5 * i32::try_from(numbers.below(5)).unwrap());
        (0..size * size).map(height).collect()
    };
    let (ground, deck) = (uneven(9, 0), uneven(6, 8));
    view.heights = field([0, 0], 9, 9, &ground);
    let deck = field([0, 0], 6, 6, &deck);
    let second = Level {
        elevation: 2 * STOREY,
        heights: HeightField::empty(),
    };
    if flat {
        (view.levels, view.surfaces) = Default::default();
    } else {
        view.surfaces.insert((0, 1), Arc::new(deck));
        view.levels.insert(2, Arc::new(second));
    }
    if top_down {
        view.camera.projection = Projection::TopDown { tile_size: 32 };
    }
    view
}

/// All of a view as an update.
fn all_of(view: &WorldView) -> WorldUpdate {
    let surfaces = view.surfaces.iter();
    WorldUpdate {
        surfaces: surfaces
            .map(|(at, field)| (*at, Some(field.clone())))
            .collect(),
        heights: Some(view.heights.clone()),
        ..update(view)
    }
}

/// Some that may be repaired, of a kept world.
fn walkers(world: &RetainedWorld) -> Vec<WorldObject> {
    let view = world.view();
    let stands = |object: &&WorldObject| object.anchor == Anchor::Standing && !object.overhead;
    view.objects.iter().filter(stands).cloned().collect()
}

#[test]
fn the_order_after_steps_is_a_new_one() {
    let mut numbers = Numbers(23);
    let before = REPAIRED.get();
    let mut frames = 0;
    for town in 0..60 {
        let start = crowd(&mut numbers, town % 3 == 2, town % 5 == 4);
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        world.frame(all_of(&start), start.camera, 0).unwrap();
        if walkers(&world).is_empty() {
            continue;
        }
        for frame in 0..60 {
            let mut update = WorldUpdate::default();
            let people = walkers(&world);
            for _ in 0..=numbers.below(3) {
                let known = &people[numbers.below(people.len() as u32) as usize];
                update.put(step(&mut numbers, start.camera.projection, known));
            }
            frames += usize::from(!only_looks(&world, &update));
            let mut camera = start.camera;
            camera.center = [0; 2].map(|_| f64::from(numbers.below(7_000)) / 1_000.0);
            let what = format!("{town}, {frame}");
            let scene = world.frame(update, camera, frame * 37).unwrap();
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(scene == fresh, "{what}");
            world.assert_order(&what);
        }
    }
    // Every one of them that puts somebody elsewhere.
    assert!(frames > 50 * 60, "{frames}");
    assert_eq!(REPAIRED.get() - before, frames);
}

/// Whether an update leaves every draw of a kept world where it is.
fn only_looks(world: &RetainedWorld, update: &WorldUpdate) -> bool {
    update.objects.iter().all(|(id, next)| {
        let pair = world.object(*id).zip(next.as_ref());
        pair.is_some_and(|(before, next)| keeps_place(before, next))
    })
}

/// Anything with other looks where it is, such as ground that fades in.
fn looks(numbers: &mut Numbers, projection: Projection, known: &WorldObject) -> WorldObject {
    let share = |numbers: &mut Numbers| numbers.below(5) as f32 / 4.0;
    let mut next = known.clone();
    match numbers.below(8) {
        0..=2 => next.alpha = share(numbers),
        3 => next.tint = [0; 3].map(|_| share(numbers)),
        4 => next.grayscale = share(numbers),
        5 => {
            next.hides = numbers.one_in(2);
            next.pickable = numbers.one_in(2);
        }
        6 => {
            next.shadow = numbers.one_in(2).then(|| super::Shadow {
                height: 10.0 + share(numbers),
                radius: 0.4,
                strength: share(numbers),
            });
            next.water = numbers.one_in(2).then(super::Water::default);
        }
        _ => {
            if next.show_through > 0.0 {
                next.show_through = 0.25 + share(numbers) / 2.0;
            }
            if let Some(line) = &mut next.hidden_line {
                line.inner[3] = share(numbers);
                line.width = 1.0 + share(numbers);
            }
        }
    }
    // Not all of it goes with everything.
    if super::object_ok(&next, projection, SceneLimits::default()) {
        next
    } else {
        looks(numbers, projection, known)
    }
}

#[test]
fn other_looks_keep_the_order() {
    let mut numbers = Numbers(37);
    let [mut kept, mut repaired] = [0, 0];
    for town in 0..60 {
        let mut start = crowd(&mut numbers, town % 3 == 2, town % 5 == 4);
        if town % 2 == 0 {
            start.lighting = Some(Lighting {
                ambient: [0.5; 3],
                ..Lighting::default()
            });
        }
        if town % 4 == 1 {
            start.cutaway = Some(Cutaway {
                tile: [2, 2],
                level: 0,
                opacity: 0.6,
            });
        }
        let mut camera = start.camera;
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        let mut first = all_of(&start);
        first.lighting = Some(start.lighting);
        first.cutaway = Some(start.cutaway);
        world.frame(first, camera, 0).unwrap();
        for frame in 0..60 {
            let mut update = WorldUpdate::default();
            let one_in = [1, 2, 9, 40][numbers.below(4) as usize];
            for known in &world.view().objects {
                if !numbers.one_in(one_in) {
                    continue;
                }
                update.put(if numbers.one_in(5) {
                    known.clone()
                } else {
                    looks(&mut numbers, camera.projection, known)
                });
            }
            // Nobody leaves who is not here.
            update.remove(SemanticId(9_000));
            let people = walkers(&world);
            let walks = numbers.one_in(4) && !people.is_empty();
            if walks {
                let known = &people[numbers.below(people.len() as u32) as usize];
                update.put(step(&mut numbers, camera.projection, known));
            }
            update.objects.remove(&SemanticId(9_000));
            let moves = !only_looks(&world, &update);
            update.remove(SemanticId(9_000));
            if numbers.one_in(3) {
                camera.center = [0; 2].map(|_| f64::from(numbers.below(7_000)) / 1_000.0);
            }
            let (before, place) = (REPAIRED.get(), world.order_place());
            let what = format!("{town}, {frame}");
            let scene = world.frame(update, camera, frame * 37).unwrap();
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(scene == fresh, "{what}");
            world.assert_order(&what);
            assert_eq!(REPAIRED.get() - before, usize::from(moves), "{what}");
            assert!(moves || world.order_place() == place, "{what}");
            *(if moves { &mut repaired } else { &mut kept }) += 1;
            if frame % 8 == 0 {
                assert_charged_afresh(&world, &what);
            }
        }
    }
    assert!(kept > 2_000 && repaired > 300, "{kept}, {repaired}");
}

/// The same ground in another window of the world, with a few new heights in
/// it. It covers all that [`crowd`] puts on it.
fn window(numbers: &mut Numbers, last: &HeightField, step: i32) -> HeightField {
    let mut near = |from: i64| from + i64::from(numbers.below(4));
    let (first, end) = ([near(-3), near(-3)], [near(7), near(7)]);
    let size = [0, 1].map(|axis| u32::try_from(end[axis] - first[axis]).unwrap());
    let tiles = (first[1]..end[1]).flat_map(|y| (first[0]..end[0]).map(move |x| [x, y]));
    let heights: Vec<_> = tiles
        .map(|[x, y]| {
            let edge = last.get(x, y).is_none();
            // Where nothing lies there may be holes.
            let bare = ![x, y].iter().all(|side| (0..7).contains(side));
            if bare && edge && numbers.one_in(3) {
                return None;
            }
            let other = edge || numbers.one_in(40);
            let height = last.get(x, y).filter(|_| !other);
            Some(height.unwrap_or(step * i32::try_from(numbers.below(5)).unwrap()))
        })
        .collect();
    field(first, size[0], size[1], &heights)
}

#[test]
fn ground_that_changes_leaves_the_charges_elsewhere() {
    let mut numbers = Numbers(43);
    let [mut charged, mut all] = [0, 0];
    for town in 0..40 {
        let mut start = crowd(&mut numbers, false, false);
        start.stretch.linked_corners = town % 2 == 0;
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        let mut first = all_of(&start);
        first.stretch = Some(start.stretch);
        world.frame(first, start.camera, 0).unwrap();
        for frame in 0..60 {
            let mut update = WorldUpdate::default();
            let view = world.view();
            if numbers.one_in(2) {
                update.heights = Some(window(&mut numbers, &view.heights, 5));
            }
            if numbers.one_in(2) {
                let deck = window(&mut numbers, &view.surfaces[&(0, 1)], 3);
                update.surfaces.insert((0, 1), Some(Arc::new(deck)));
            }
            let level = &view.levels[&1];
            // Now and then the storey itself moves.
            let raised = i32::from(numbers.one_in(30));
            if raised > 0 || numbers.one_in(3) {
                let next = Level {
                    elevation: level.elevation + raised,
                    heights: window(&mut numbers, &level.heights, 4),
                };
                update.levels.insert(1, Some(Arc::new(next)));
            }
            let known = &view.objects[numbers.below(view.objects.len() as u32) as usize];
            if numbers.one_in(3) {
                update.remove(known.semantic_id);
            } else if known.anchor == Anchor::Standing {
                update.put(step(&mut numbers, start.camera.projection, known));
            }
            let what = format!("{town}, {frame}");
            let before = CHARGED.get();
            let scene = world.frame(update, start.camera, 0).unwrap();
            if raised == 0 {
                charged += CHARGED.get() - before;
            }
            let before = CHARGED.get();
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            if raised == 0 {
                all += CHARGED.get() - before;
            }
            assert!(scene == fresh, "{what}");
            assert_charged_afresh(&world, &what);
        }
    }
    assert!(charged > 1_000 && charged * 2 < all, "{charged} of {all}");
}

/// Fields are compared before the view is checked, so one that says it is
/// larger than it is must not be taken at its word.
#[test]
fn a_field_that_lies_about_its_size_is_refused() {
    let start = view(vec![art(20, 40)]);
    let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
    world.frame(all_of(&start), start.camera, 0).unwrap();
    for [width, height] in [[u32::MAX; 2], [1 << 20, 1 << 20], [0, 1], [7, 6]] {
        let wrong = HeightField {
            width,
            height,
            heights: vec![Some(0); 5],
            ..start.heights.clone()
        };
        let level = Level {
            elevation: STOREY,
            heights: wrong.clone(),
        };
        let updates = [
            WorldUpdate {
                levels: [(1, Some(Arc::new(level)))].into(),
                ..WorldUpdate::default()
            },
            WorldUpdate {
                surfaces: [((0, 1), Some(Arc::new(wrong.clone())))].into(),
                ..WorldUpdate::default()
            },
            WorldUpdate {
                heights: Some(wrong),
                ..WorldUpdate::default()
            },
        ];
        for update in updates {
            let refused = world.frame(update, start.camera, 0).unwrap_err();
            assert_eq!(refused, UpdateError::World(Error::InvalidValue));
        }
    }
    let same = world.frame(WorldUpdate::default(), start.camera, 0);
    let fresh = compile(&world.view(), SceneLimits::default());
    assert!(same.unwrap() == fresh.unwrap(), "nothing of them stays");
}

/// A surface that lies nowhere counts for no art, but something may stand on it.
/// Without it, that is refused, whatever was kept.
#[test]
fn a_surface_of_holes_that_goes_takes_its_objects_along() {
    let standing = WorldObject {
        level: 1,
        surface: 1,
        ..art(20, 40)
    };
    let ground = WorldObject {
        surface: 1,
        ..floor(2, [1, 1])
    };
    let holes = Arc::new(field([20, 20], 1, 1, &[None]));
    let level = view(Vec::new()).levels[&1].clone();
    let gone = [
        WorldUpdate {
            surfaces: [((1, 1), None)].into(),
            ..WorldUpdate::default()
        },
        WorldUpdate {
            levels: [(1, None)].into(),
            ..WorldUpdate::default()
        },
    ];
    let come = [
        WorldUpdate {
            surfaces: [((1, 1), Some(holes.clone()))].into(),
            ..WorldUpdate::default()
        },
        WorldUpdate {
            levels: [(1, Some(level))].into(),
            ..WorldUpdate::default()
        },
    ];
    for (gone, come) in gone.into_iter().zip(come) {
        let mut start = view(vec![standing.clone()]);
        start.surfaces.insert((1, 1), holes.clone());
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        world.frame(all_of(&start), start.camera, 0).unwrap();
        // Ground cannot lie on holes.
        let mut laid = WorldUpdate::default();
        laid.put(ground.clone());
        assert!(world.frame(laid, start.camera, 0).is_err());
        world
            .frame(WorldUpdate::default(), start.camera, 0)
            .unwrap();
        assert!(world.frame(gone.clone(), start.camera, 0).is_err());
        world
            .frame(WorldUpdate::default(), start.camera, 0)
            .unwrap();
        // It may go together with who stands there, and come back.
        let mut both = gone;
        both.remove(standing.semantic_id);
        world.frame(both, start.camera, 0).unwrap();
        world.assert_order("gone");
        let mut again = come;
        again.put(standing.clone());
        let scene = world.frame(again, start.camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default());
        assert!(scene == fresh.unwrap(), "back");
        world.assert_order("back");
    }
}

/// Where ground draws depends on what stands on other surfaces of its level.
#[test]
fn a_deck_that_rises_under_somebody_moves_the_ground_beside_it() {
    let mut numbers = Numbers(53);
    let mut moved = 0;
    for _ in 0..40 {
        let mut objects: Vec<_> = (0..49)
            .map(|at| WorldObject {
                level: 0,
                ..floor(100 + at, [at % 7, at / 7].map(i64::from))
            })
            .collect();
        objects.push(WorldObject {
            surface: 1,
            tile: [0; 2].map(|_| 1 + i64::from(numbers.below(4))),
            ..art(60, 90)
        });
        let mut start = view(objects);
        let hills: Vec<_> = (0..49)
            .map(|_| Some(i32::try_from(numbers.below(4)).unwrap() * 12))
            .collect();
        start.heights = field([0, 0], 7, 7, &hills);
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        world.frame(all_of(&start), start.camera, 0).unwrap();
        for step in 0..8 {
            let height = i32::try_from(numbers.below(4)).unwrap() * 12;
            let deck = field([0, 0], 7, 7, &[Some(height); 49]);
            let update = WorldUpdate {
                surfaces: [((0, 1), Some(Arc::new(deck)))].into(),
                ..WorldUpdate::default()
            };
            let before = world.ground_places();
            let scene = world.frame(update, start.camera, 0).unwrap();
            let fresh = compile(&world.view(), SceneLimits::default());
            assert!(scene == fresh.unwrap(), "{step}");
            world.assert_order(&format!("{step}"));
            moved += usize::from(world.ground_places() != before);
        }
    }
    assert!(moved > 40, "{moved}");
}

/// Art draws twice only where no level or surface lies above its own. A surface
/// of holes only lies nowhere, and one tile of it anywhere is enough.
#[test]
fn a_storey_that_comes_or_goes_charges_art_that_draws_twice() {
    let wide = WorldObject {
        double_draw: true,
        footprint: [3, 2],
        ..art(200, 100)
    };
    let mut view = view(vec![wide]);
    let (level, surface) = (view.levels[&1].clone(), view.surfaces[&(0, 1)].clone());
    view.levels.clear();
    view.surfaces.clear();
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    world.frame(all_of(&view), view.camera, 0).unwrap();
    let alone = world.charges().clone();
    let far = |height| Some(Arc::new(field([20, 20], 1, 1, &[height])));
    let [tile, holes] = [far(Some(40)), far(None)];
    let there = [&Some(surface), &None, &tile, &holes, &tile, &None];
    let changes = there.map(|surface| WorldUpdate {
        surfaces: [((0, 1), surface.clone())].into(),
        ..WorldUpdate::default()
    });
    let raised = |on: bool| on.then(|| level.clone());
    let levels = [true, false].map(|on| WorldUpdate {
        levels: [(1, raised(on))].into(),
        ..WorldUpdate::default()
    });
    for (step, update) in changes.into_iter().chain(levels).enumerate() {
        let scene = world.frame(update, view.camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
        assert!(scene == fresh, "{step}");
        assert_charged_afresh(&world, &format!("{step}"));
        assert_eq!(*world.charges() == alone, step % 2 == 1, "{step}");
    }
}

/// What a world is cleared of is no longer there, however it is put again.
#[test]
fn a_cleared_world_takes_the_same_objects_again() {
    let mut numbers = Numbers(47);
    let start = crowd(&mut numbers, false, false);
    let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
    world.frame(all_of(&start), start.camera, 0).unwrap();
    let mut again = WorldUpdate {
        clear: true,
        ..WorldUpdate::default()
    };
    let kept = start.objects.iter().step_by(2);
    kept.clone().for_each(|object| again.put(object.clone()));
    let scene = world.frame(again, start.camera, 0).unwrap();
    assert_eq!(world.view().objects.len(), kept.len());
    let fresh = compile(&world.view(), SceneLimits::default());
    assert!(scene == fresh.unwrap(), "the same objects");
}

/// Ground, floors and roofs that fade cut and hide more or less of others,
/// which counts towards the limits.
#[test]
fn other_looks_are_refused_like_a_new_world() {
    let mut numbers = Numbers(41);
    let mut refused = [0; 2];
    for town in 0..60 {
        let start = crowd(&mut numbers, false, false);
        let limits = SceneLimits {
            maximum_quads: least_quads(&start),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(start.camera, limits);
        world.frame(all_of(&start), start.camera, 0).unwrap();
        for frame in 0..30 {
            let mut view = world.view();
            view.revision += 1;
            let mut update = WorldUpdate::default();
            for object in &mut view.objects {
                if numbers.one_in(4) {
                    *object = looks(&mut numbers, start.camera.projection, object);
                    update.put(object.clone());
                }
            }
            let place = world.order_place();
            let kept = world.frame(update, start.camera, 0);
            let fresh = compile(&view, limits);
            refused[usize::from(fresh.is_err())] += 1;
            let what = format!("{town}, {frame}");
            assert!(kept == fresh.map_err(UpdateError::World), "{what}");
            if kept.is_ok() {
                world.assert_order(&what);
                assert!(place.is_none() || world.order_place() == place, "{what}");
            }
        }
    }
    assert!(refused.iter().all(|count| *count > 30), "{refused:?}");
}

/// What a draw's place, its cuts or the limits go by is no matter of looks.
#[test]
fn all_that_places_a_draw_changes_the_order() {
    type Change = fn(&mut WorldObject);
    let known = WorldObject {
        show_through: 0.5,
        ..art(20, 40)
    };
    let cases: [(&str, Change); 23] = [
        ("tile", |o| o.tile[0] += 1),
        ("footprint", |o| o.footprint = [2, 1]),
        ("layer", |o| o.layer_rank += 1),
        ("sub-layer", |o| o.sub_layer += 1),
        ("anchor", |o| o.anchor = Anchor::Ground),
        ("frames", |o| {
            o.animation.frames = vec![AnimationFrame::whole(texture(31, 20, 41), 100)];
        }),
        ("offset", |o| o.offset_px[0] += 1.0),
        ("z", |o| o.z += 1),
        ("scale", |o| o.scale[1] = 2.0),
        ("rotation", |o| o.rotation_degrees = 5.0),
        ("glow", |o| {
            o.glow = Some(GlowEffect {
                color: [1.0; 4],
                radius_px: 2.0,
                pulse_millis: 0,
            });
        }),
        ("double draw", |o| o.double_draw = true),
        ("level", |o| o.level = 1),
        ("surface", |o| o.surface = 1),
        ("overhead", |o| o.overhead = true),
        ("underfoot", |o| o.underfoot = true),
        ("cliff", |o| {
            o.cliff = Some(CliffArt {
                texture: texture(32, 48, 24),
                rect: None,
            });
        }),
        ("emissive", |o| o.emissive = true),
        ("contact", |o| {
            o.contact = Some(ContactShadow {
                radius: 0.4,
                strength: 0.5,
            });
        }),
        ("no copy", |o| o.show_through = 0.0),
        ("lines", |o| {
            o.hidden_line = Some(super::HiddenLine::default());
        }),
        ("faces", |o| o.faces = vec![south(1.0)]),
        ("picture", |o| o.picture = Some(1)),
    ];
    for (what, change) in cases {
        let mut next = known.clone();
        change(&mut next);
        assert!(!keeps_place(&known, &next), "{what}");
        assert!(!keeps_place(&next, &known), "{what}");
    }
}

#[test]
fn steps_are_refused_like_a_new_world() {
    let mut numbers = Numbers(29);
    let mut refused = [0; 2];
    for town in 0..120 {
        let start = crowd(&mut numbers, false, false);
        let most = least_quads(&start) + numbers.below(6) as usize;
        let limits = SceneLimits {
            maximum_quads: most,
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(start.camera, limits);
        world.frame(all_of(&start), start.camera, 0).unwrap();
        for frame in 0..30 {
            let people = walkers(&world);
            let known = &people[numbers.below(people.len() as u32) as usize];
            let next = step(&mut numbers, start.camera.projection, known);
            let mut view = world.view();
            view.revision += 1;
            let at = view
                .objects
                .iter()
                .position(|o| o.semantic_id == next.semantic_id);
            view.objects[at.unwrap()] = next.clone();
            let mut update = WorldUpdate::default();
            update.put(next);
            let kept = world.frame(update, start.camera, 0);
            let fresh = compile(&view, limits);
            refused[usize::from(fresh.is_err())] += 1;
            match (kept, fresh) {
                (Ok(kept), Ok(fresh)) => {
                    assert!(kept == fresh, "{town}, {frame}");
                    world.assert_order(&format!("{town}, {frame}"));
                }
                (Err(_), Err(_)) => {}
                (kept, _) => panic!("{town}, {frame}: refused {}", kept.is_err()),
            }
        }
    }
    assert!(refused.iter().all(|count| *count > 300), "{refused:?}");
}

/// What of a town shows around a tile: what lies there, and the heights.
fn part_of(town: &WorldView, [left, top]: [i64; 2], side: u32) -> WorldView {
    let inside = |[x, y]: [i64; 2]| {
        let there = |at: i64, from: i64| (from..from + i64::from(side)).contains(&at);
        there(x, left) && there(y, top)
    };
    let cut = |heights: &HeightField| {
        let tiles = (0..side).flat_map(|y| (0..side).map(move |x| [x, y].map(i64::from)));
        let heights: Vec<_> = tiles.map(|[x, y]| heights.get(left + x, top + y)).collect();
        field([left, top], side, side, &heights)
    };
    let mut part = town.clone();
    // Ground lies only where all of it has heights.
    part.objects.retain(|object| {
        let [x, y] = object.tile;
        let [across, down] = object.footprint.map(i64::from);
        inside(object.tile) && inside([x + across - 1, y + down - 1])
    });
    part.heights = cut(&town.heights);
    for level in part.levels.values_mut() {
        let heights = cut(&level.heights);
        *level = Arc::new(Level { heights, ..**level });
    }
    for heights in part.surfaces.values_mut() {
        *heights = Arc::new(cut(heights));
    }
    part
}

/// What makes a kept world that shows one view show another, with all heights
/// sent again.
fn towards(last: &WorldView, next: &WorldView) -> WorldUpdate {
    let mut update = WorldUpdate {
        heights: Some(next.heights.clone()),
        levels: (next.levels.iter())
            .map(|(level, field)| (*level, Some(field.clone())))
            .collect(),
        surfaces: (next.surfaces.iter())
            .map(|(at, heights)| (*at, Some(heights.clone())))
            .collect(),
        ground_pictures: pictures_towards(&last.ground_pictures, &next.ground_pictures),
        ..WorldUpdate::default()
    };
    let ids = |view: &WorldView| -> BTreeMap<SemanticId, WorldObject> {
        let objects = view.objects.iter();
        objects.map(|o| (o.semantic_id, o.clone())).collect()
    };
    let (before, after) = (ids(last), ids(next));
    before
        .keys()
        .filter(|id| !after.contains_key(id))
        .for_each(|id| update.remove(*id));
    after
        .iter()
        .filter(|(id, object)| before.get(id) != Some(object))
        .for_each(|(_, object)| update.put(object.clone()));
    update
}

/// Somebody walks through a town of which only the part around them is there:
/// land, walls and roofs come at one edge and go at the other, and all heights
/// are sent again with a new corner.
#[test]
#[allow(clippy::too_many_lines)] // The town, and one step after another.
fn the_order_follows_land_that_comes_and_goes() {
    const SIDE: u32 = 28;
    let mut numbers = Numbers(47);
    let (mut repaired, mut cut, mut holes) = (0, 0, 0);
    for walk in 0_u32..10 {
        let mut town = view(Vec::new());
        let hills = |numbers: &mut Numbers| {
            let heights: Vec<_> = (0..SIDE * SIDE)
                .map(|_| Some(i32::try_from(numbers.below(3)).unwrap() * 6))
                .collect();
            field([0, 0], SIDE, SIDE, &heights)
        };
        town.heights = hills(&mut numbers);
        let heights = hills(&mut numbers);
        let second = Level {
            elevation: 2 * STOREY,
            heights: hills(&mut numbers),
        };
        town.levels.insert(2, Arc::new(second));
        let elevation = STOREY;
        town.levels
            .insert(1, Arc::new(Level { elevation, heights }));
        for surface in town.surfaces.values_mut() {
            *surface = Arc::new(hills(&mut numbers));
        }
        // The ground, and all else in no order of its own.
        let mut ids: Vec<u32> = (1..3_000).collect();
        for at in (1..ids.len()).rev() {
            ids.swap(at, numbers.below(at as u32 + 1) as usize);
        }
        let mut ids = ids.into_iter();
        for at in 0..SIDE * SIDE {
            town.objects.push(WorldObject {
                level: 0,
                ..floor(ids.next().unwrap(), [at % SIDE, at / SIDE].map(i64::from))
            });
        }
        for id in ids.take(1_200) {
            let object = anything(&mut numbers, id);
            let tile = [0; 2].map(|_| i64::from(numbers.below(SIDE - 2)));
            town.objects.push(WorldObject { tile, ..object });
        }
        let mut camera = town.camera;
        camera.zoom = [1.0, 2.0][walk as usize % 2];
        if walk % 5 == 4 {
            camera.projection = Projection::TopDown { tile_size: 48 };
        }
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        let mut at = [4, 4];
        let mut last = part_of(&town, at, 20);
        world.frame(all_of(&last), camera, 0).unwrap();
        for frame in 0..40_u32 {
            at = at.map(|side: i64| (side + i64::from(numbers.below(3)) - 1).clamp(0, 8));
            for _ in 0..numbers.below(4) {
                let one = numbers.below(town.objects.len() as u32) as usize;
                let known = &mut town.objects[one];
                if known.anchor == Anchor::Standing {
                    *known = step(&mut numbers, camera.projection, known);
                }
            }
            if numbers.one_in(6) {
                let one = numbers.below(SIDE * SIDE) as usize;
                let other = Some(i32::try_from(numbers.below(3)).unwrap() * 6);
                match numbers.below(3) {
                    0 => town.heights.heights[one] = other,
                    1 => {
                        let level = town.levels.get_mut(&1).unwrap();
                        Arc::make_mut(level).heights.heights[one] = other;
                    }
                    _ => {
                        let surface = town.surfaces.get_mut(&(0, 1)).unwrap();
                        Arc::make_mut(surface).heights[one] = other;
                    }
                }
            }
            let next = part_of(&town, at, 20);
            camera.center = at.map(|side| side as f64 + 9.0);
            // A hole may open under something: then nothing of it stays.
            let mut wrong = next.clone();
            let hole = numbers.below(400) as usize;
            match numbers.below(3) {
                0 => wrong.heights.heights[hole] = None,
                1 => {
                    let level = wrong.levels.get_mut(&1).unwrap();
                    Arc::make_mut(level).heights.heights[hole] = None;
                }
                _ => {
                    let surface = wrong.surfaces.get_mut(&(0, 1)).unwrap();
                    Arc::make_mut(surface).heights[hole] = None;
                }
            }
            wrong.camera = camera;
            if numbers.one_in(4)
                && let Err(error) = compile(&wrong, SceneLimits::default())
            {
                let refused = world.frame(towards(&last, &wrong), camera, 0);
                assert_eq!(refused.unwrap_err(), UpdateError::World(error));
                holes += 1;
            }
            let update = towards(&last, &next);
            let before = REPAIRED.get();
            let what = format!("{walk}, {frame}");
            let scene = world.frame(update, camera, u64::from(frame) * 37).unwrap();
            repaired += REPAIRED.get() - before;
            let view = world.view();
            let fresh = compile(&view, SceneLimits::default()).unwrap();
            assert!(scene == fresh, "{what}");
            world.assert_order(&what);
            assert_charged_afresh(&world, &what);
            cut += usize::from(scene.quads() != uncut(&view));
            last = next;
        }
    }
    let numbers = [repaired, cut, holes];
    assert!(repaired > 120 && cut > 300 && holes > 30, "{numbers:?}");
}

/// The numbers of the pictures in [`pictured_town`].
const PICTURES: u32 = 5;

/// A picture that lies over a few tiles.
fn any_picture(numbers: &mut Numbers, projection: Projection) -> GroundPicture {
    let tile = match projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => [tile_width, tile_height],
        Projection::TopDown { tile_size } => [tile_size; 2],
    };
    let [across, down] = [0; 2].map(|_| 1 + numbers.below(4));
    let id = 1_000 + 100 * numbers.below(3) + 10 * across + down;
    let art = texture(id.into(), tile[0] * across, tile[1] * down);
    GroundPicture {
        mirrored: numbers.one_in(2),
        ..GroundPicture::new(art, tile)
    }
}

/// Lets ground show this picture, or art of its own.
fn show(ground: &mut WorldObject, picture: Option<u16>) {
    ground.picture = picture;
    ground.animation.frames = match picture {
        Some(_) => Vec::new(),
        None => floor(1, [0, 0]).animation.frames,
    };
}

/// A town with level, evenly sloping and bent ground, which shows pictures: `all` of it
/// or much.
fn pictured_town(numbers: &mut Numbers, side: u32, projection: Projection, all: bool) -> WorldView {
    let mut town = view(Vec::new());
    town.camera.projection = projection;
    let hills = |numbers: &mut Numbers, base: u32| {
        let heights: Vec<_> = (0..side * side)
            .map(|at| {
                let [x, y] = [at % side, at / side];
                let height = if x + y < side {
                    0
                } else if x > y {
                    x * 3
                } else {
                    numbers.below(3) * 6
                };
                Some((base + height).cast_signed())
            })
            .collect();
        field([0, 0], side, side, &heights)
    };
    town.heights = hills(numbers, 0);
    let heights = hills(numbers, 0);
    let elevation = STOREY;
    town.levels
        .insert(1, Arc::new(Level { elevation, heights }));
    let heights = hills(numbers, 0);
    let elevation = 2 * STOREY;
    town.levels
        .insert(2, Arc::new(Level { elevation, heights }));
    town.surfaces.insert((0, 1), Arc::new(hills(numbers, 30)));
    for number in 0..PICTURES as u16 - 1 {
        let picture = any_picture(numbers, projection);
        town.ground_pictures.insert(number, picture);
    }
    // The ground, and all else in no order of its own.
    let mut ids: Vec<u32> = (1..2_000).collect();
    for at in (1..ids.len()).rev() {
        ids.swap(at, numbers.below(at as u32 + 1) as usize);
    }
    let mut ids = ids.into_iter();
    for at in 0..side * side {
        town.objects.push(WorldObject {
            level: 0,
            ..floor(ids.next().unwrap(), [at % side, at / side].map(i64::from))
        });
    }
    for id in ids.take(500) {
        let object = anything(numbers, id);
        let tile = [0; 2].map(|_| i64::from(numbers.below(side - 3)));
        town.objects.push(WorldObject { tile, ..object });
    }
    let above = matches!(projection, Projection::TopDown { .. });
    // Faces are for the other projection.
    town.objects
        .retain(|object| !above || object.faces.is_empty());
    for object in &mut town.objects {
        if object.anchor == Anchor::Ground && (all || !numbers.one_in(3)) {
            show(object, Some(numbers.below(PICTURES - 1) as u16));
            if above && numbers.one_in(4) {
                object.footprint = [0; 2].map(|_| 1 + numbers.below(4) as u16);
            }
        }
    }
    town
}

/// As [`the_order_follows_land_that_comes_and_goes`], where ground shows pictures,
/// and these are set, exchanged and removed under their numbers at any step, with
/// land that comes and goes and without.
#[test]
#[allow(clippy::too_many_lines)] // One step after another.
fn pictures_come_and_go_on_a_walk_as_in_a_new_world() {
    const SIDE: u32 = 20;
    const SEEN: u32 = 13;
    let mut numbers = Numbers(59);
    let [mut repaired, mut turned, mut changed, mut refused] = [[0; 2]; 4];
    let mut cut = 0;
    for walk in 0_u32..12 {
        let above = usize::from(walk % 3 == 2);
        let projection = match above {
            0 => camera([0.0; 2]).projection,
            _ => Projection::TopDown { tile_size: 48 },
        };
        // How far ground reaches then follows from pictures alone.
        let all = walk % 4 == 1;
        let mut town = pictured_town(&mut numbers, SIDE, projection, all);
        town.lighting = (walk % 2 == 0).then(|| Lighting {
            ambient: [0.5; 3],
            ..Lighting::default()
        });
        town.slope_light.strength = [0.0, 0.6][numbers.below(2) as usize];
        let part = |town: &WorldView, at: [i64; 2]| {
            let mut part = part_of(town, at, SEEN);
            if above == 1 {
                // Heights that change make a new order there.
                part.heights.clone_from(&town.heights);
                part.levels.clone_from(&town.levels);
                part.surfaces.clone_from(&town.surfaces);
            }
            part
        };
        let mut camera = town.camera;
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        let mut at = [3, 3];
        let mut last = part(&town, at);
        let mut first = all_of(&last);
        first.lighting = Some(last.lighting);
        world.frame(first, camera, 0).unwrap();
        for frame in 0..40_u32 {
            if !numbers.one_in(3) {
                at = at.map(|side: i64| (side + i64::from(numbers.below(3)) - 1).clamp(0, 6));
            }
            camera.center = at.map(|side| side as f64 + 6.0);
            let what = format!("{walk}, {frame}");
            for _ in 0..numbers.below(4) {
                let one = numbers.below(town.objects.len() as u32) as usize;
                let known = &mut town.objects[one];
                if known.anchor == Anchor::Standing {
                    *known = step(&mut numbers, projection, known);
                }
            }
            if numbers.one_in(6) {
                let one = numbers.below(SIDE * SIDE) as usize;
                town.heights.heights[one] = Some(numbers.below(3).cast_signed() * 6);
            }
            // Ground of the same place shows something else.
            let there: Vec<u16> = town.ground_pictures.keys().copied().collect();
            let any = |numbers: &mut Numbers, there: &[u16]| {
                let end = if all { there.len() as u32 } else { PICTURES };
                there.get(numbers.below(end) as usize).copied()
            };
            let mut turns = 0;
            for _ in 0..numbers.below(16) {
                let one = numbers.below(town.objects.len() as u32) as usize;
                let known = &mut town.objects[one];
                if known.anchor == Anchor::Ground {
                    let next = any(&mut numbers, &there);
                    turns += usize::from(known.picture != next);
                    show(known, next);
                }
            }
            if numbers.one_in(4) {
                let number = numbers.below(PICTURES) as u16;
                if numbers.one_in(3) && there.len() > 2 {
                    // Its ground shows something else from now on.
                    town.ground_pictures.remove(&number);
                    let there: Vec<u16> = town.ground_pictures.keys().copied().collect();
                    for known in &mut town.objects {
                        if known.picture == Some(number) {
                            show(known, any(&mut numbers, &there));
                        }
                    }
                } else {
                    let picture = any_picture(&mut numbers, projection);
                    town.ground_pictures.insert(number, picture);
                }
            }
            let next = part(&town, at);
            // Ground that shows a picture that is not there: then nothing of it
            // stays, whether the picture goes or the ground comes.
            if numbers.one_in(5) {
                let mut wrong = next.clone();
                wrong.camera = camera;
                let number = if numbers.one_in(2) {
                    let ground = wrong.objects.iter_mut();
                    let mut ground = ground.filter(|object| object.anchor == Anchor::Ground);
                    show(ground.nth(numbers.below(40) as usize).unwrap(), Some(99));
                    99
                } else {
                    let number = numbers.below(PICTURES) as u16;
                    wrong.ground_pictures.remove(&number);
                    number
                };
                if wrong.objects.iter().any(|o| o.picture == Some(number)) {
                    let missing = Error::GroundPicture(number, GroundPictureError::Missing);
                    assert_eq!(compile(&wrong, SceneLimits::default()), Err(missing));
                    let update = towards(&last, &wrong);
                    let kept = world.frame(update, camera, 0);
                    assert_eq!(kept, Err(UpdateError::World(missing)), "{what}");
                    refused[above] += 1;
                }
            }
            let update = towards(&last, &next);
            let sets = !update.ground_pictures.is_empty();
            let before = REPAIRED.get();
            let scene = world.frame(update, camera, u64::from(frame) * 37).unwrap();
            let repairs = REPAIRED.get() - before;
            // The numbers say how many quads all of their ground takes.
            assert!(!sets || repairs == 0, "{what}");
            repaired[above] += repairs;
            turned[above] += repairs * turns;
            changed[above] += usize::from(sets);
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(scene == fresh, "{what}");
            world.assert_order(&what);
            assert_charged_afresh(&world, &what);
            cut += usize::from(scene.quads() != uncut(&world.view()));
            last = next;
        }
    }
    assert!(cut > 200, "{cut}");
    let counts = [repaired, turned, changed, refused];
    let least = [[60, 30], [30, 15], [40, 20], [20, 10]];
    let enough = counts.as_flattened().iter().zip(least.as_flattened());
    assert!(
        enough.into_iter().all(|(count, least)| count >= least),
        "{counts:?}"
    );
}

#[test]
fn what_is_repaired() {
    let mut numbers = Numbers(31);
    let start = crowd(&mut numbers, false, false);
    let somebody = WorldObject {
        semantic_id: SemanticId(500),
        ..art(20, 40)
    };
    let step = |change: fn(&mut WorldObject)| {
        let mut next = somebody.clone();
        change(&mut next);
        let mut update = WorldUpdate::default();
        update.put(next);
        update
    };
    let mut leaves = WorldUpdate::default();
    leaves.remove(SemanticId(500));
    let mut comes = step(|_| {});
    comes.put(WorldObject {
        semantic_id: SemanticId(501),
        ..somebody.clone()
    });
    let mut many = step(|next| next.tile = [3, 3]);
    let crowd = (600..600 + MOST_NEAR as u32).map(|id| WorldObject {
        semantic_id: SemanticId(id),
        ..somebody.clone()
    });
    let [mut fading, mut same] = [many.clone(), many.clone()];
    for object in crowd.clone() {
        same.put(object.clone());
        fading.put(WorldObject {
            alpha: 0.5,
            ..object.clone()
        });
        many.put(WorldObject { z: 1, ..object });
    }
    let raised = WorldUpdate {
        heights: Some(HeightField::empty()),
        ..step(|next| next.tile = [3, 3])
    };
    let alone = WorldUpdate {
        clear: true,
        ..step(|next| next.tile = [3, 3])
    };
    let cases = [
        ("a step", step(|next| next.tile = [3, 3]), true),
        ("a wider place", step(|next| next.footprint = [2, 1]), true),
        ("another level", step(|next| next.level = 1), true),
        ("another surface", step(|next| next.surface = 1), true),
        ("overhead", step(|next| next.overhead = true), true),
        ("ground", step(|next| next.anchor = Anchor::Ground), true),
        ("somebody leaves", leaves, true),
        ("somebody comes", comes, true),
        ("many", many, true),
        ("a step while many others fade", fading, true),
        ("a step while others are put again", same, true),
        ("other heights", raised, false),
        ("all others leave", alone, false),
    ];
    for (what, update, repaired) in cases {
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        let mut first = all_of(&start);
        first.put(somebody.clone());
        crowd.clone().for_each(|object| first.put(object));
        world.frame(first, start.camera, 0).unwrap();
        let before = REPAIRED.get();
        world.frame(update, start.camera, 0).unwrap();
        assert_eq!(REPAIRED.get() - before, usize::from(repaired), "{what}");
        world.assert_order(what);
    }
}

/// Applies an update to a kept world, and to its view as a new world has it.
/// Both give the same scene, or refuse it for the same reason.
fn frame_like_new(
    world: &mut RetainedWorld,
    view: &WorldView,
    update: WorldUpdate,
    what: &str,
) -> bool {
    let fresh = compile(view, SceneLimits::default());
    let kept = world.frame(update, view.camera, 0);
    assert!(kept == fresh.map_err(UpdateError::World), "{what}");
    if kept.is_ok() {
        world.assert_order(what);
        assert_charged_afresh(world, what);
    }
    kept.is_ok()
}

/// Whether art draws twice depends on a surface above it that has ground on any
/// tile, however far off.
#[test]
fn the_first_and_last_ground_of_a_surface_change_art_that_draws_twice() {
    let twice = |id: u32, object: WorldObject| WorldObject {
        semantic_id: SemanticId(id),
        level: 0,
        double_draw: true,
        ..object
    };
    let mut wide = twice(3, art(200, 100));
    wide.footprint = [3, 2];
    let objects = vec![
        twice(1, floor(1, [4, 4])),
        twice(2, art(20, 40)),
        wide,
        WorldObject {
            level: 0,
            ..floor(4, [3, 3])
        },
    ];
    let mut view = view(objects);
    view.levels.clear();
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    world.frame(all_of(&view), view.camera, 0).unwrap();
    for (step, height) in [None, Some(30), None].into_iter().enumerate() {
        let mut heights = [None; 25];
        // Nobody is near it.
        heights[0] = height;
        let deck = Arc::new(field([-20, -20], 5, 5, &heights));
        view.surfaces.insert((0, 1), Arc::clone(&deck));
        view.revision = world.view().revision + 1;
        let update = WorldUpdate {
            surfaces: [((0, 1), Some(deck))].into(),
            ..WorldUpdate::default()
        };
        assert!(frame_like_new(&mut world, &view, update, &step.to_string()));
    }
}

#[test]
fn an_order_is_repaired_only_with_what_a_new_one_takes() {
    let other = |id: u32| WorldObject {
        semantic_id: SemanticId(id),
        ..art(20, 40)
    };
    let mut start = view(vec![floor(1, [2, 2]), other(2), other(3), other(4)]);
    start.objects.push(WorldObject {
        level: 1,
        ..other(5)
    });
    let on = |level: i16, surface: u16| WorldObject {
        level,
        surface,
        ..other(2)
    };
    let wide = |id: u32| WorldObject {
        footprint: [u16::MAX; 2],
        ..other(id)
    };
    // One after another. Of three as wide, the sides are too many tiles.
    let cases = [
        ("no such level", on(9, 0), false),
        ("no such surface", on(0, 9), false),
        ("wide", wide(2), true),
        ("two wide", wide(3), true),
        ("three wide", wide(4), false),
    ];
    let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
    world.frame(all_of(&start), start.camera, 0).unwrap();
    for (what, object, fits) in cases {
        // After a refused frame there is no order to repair until the next.
        let again = world.frame(WorldUpdate::default(), start.camera, 0);
        assert!(again.is_ok(), "{what}");
        let mut view = world.view();
        view.revision += 1;
        let at = view
            .objects
            .iter()
            .position(|o| o.semantic_id == object.semantic_id);
        view.objects[at.unwrap()] = object.clone();
        let mut update = WorldUpdate::default();
        update.put(object);
        assert_eq!(
            frame_like_new(&mut world, &view, update, what),
            fits,
            "{what}"
        );
    }
}

/// A floor on the lowest level on which anything stands cuts nothing.
#[test]
fn a_floor_cuts_who_steps_below_it() {
    let mut view = view(vec![floor(1, [2, 2]), art(20, 90)]);
    view.objects[1].level = 1;
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    world.frame(all_of(&view), view.camera, 0).unwrap();
    for level in [0, 1, 0] {
        view.objects[1].level = level;
        view.revision = world.view().revision + 1;
        let mut update = WorldUpdate::default();
        update.put(view.objects[1].clone());
        let before = REPAIRED.get();
        assert!(frame_like_new(
            &mut world,
            &view,
            update,
            &level.to_string()
        ));
        assert_eq!(REPAIRED.get() - before, 1, "{level}");
        assert_eq!(quads(&view) != uncut(&view), level == 0, "{level}");
    }
    // Whom it cut is whole again when it comes down itself, though nothing else
    // about them changed.
    for level in [0, 1] {
        view.objects[0].level = level;
        view.revision += 1;
        let mut update = WorldUpdate::default();
        update.put(view.objects[0].clone());
        let before = REPAIRED.get();
        let what = format!("the floor on {level}");
        assert!(frame_like_new(&mut world, &view, update, &what));
        assert_eq!(REPAIRED.get() - before, 1, "{what}");
    }
}

/// So many tiles of roofs are looked at for what is under them, and no more.
#[test]
fn many_wide_roofs_that_move_make_a_new_order() {
    let roof = |id: u32, by: i64| WorldObject {
        footprint: [64; 2],
        overhead: true,
        semantic_id: SemanticId(id),
        tile: [i64::from(id) + by, 0],
        level: 1,
        ..art(20, 40)
    };
    let mut start = view((1..9).map(|id| roof(id, 0)).collect());
    start.objects.push(art(20, 90));
    for (floors, moved, repaired) in [(true, 2, 1), (true, 3, 0), (false, 3, 1)] {
        start.cut_at_floors = floors;
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        world.frame(all_of(&start), start.camera, 0).unwrap();
        let mut view = world.view();
        view.revision += 1;
        let mut update = WorldUpdate::default();
        for id in 1..=moved {
            view.objects[id as usize - 1] = roof(id, 1);
            update.put(roof(id, 1));
        }
        let before = REPAIRED.get();
        let what = format!("{floors}, {moved}");
        assert!(frame_like_new(&mut world, &view, update, &what));
        assert_eq!(REPAIRED.get() - before, repaired, "{what}");
    }
}

/// Floors limit how wide what stands under them may be. Without the last one
/// anything as wide may come in the same step, and nothing is cut any more.
#[test]
fn the_last_roof_goes_as_wide_things_come() {
    let mut view = view(vec![floor(1, [2, 2]), art(20, 90)]);
    view.objects[1].level = 0;
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    world.frame(all_of(&view), view.camera, 0).unwrap();
    assert_ne!(quads(&view), uncut(&view));
    let mut update = WorldUpdate::default();
    for id in 2..6 {
        let wide = WorldObject {
            semantic_id: SemanticId(id),
            footprint: [u16::MAX; 2],
            ..art(20, 40)
        };
        view.objects.push(wide.clone());
        update.put(wide);
    }
    let roof = view.objects.remove(0);
    view.revision = world.view().revision + 1;
    let before = REPAIRED.get();
    // With the roof they do not fit.
    assert!(world.frame(update.clone(), view.camera, 0).is_err());
    let again = world.frame(WorldUpdate::default(), view.camera, 0);
    assert!(again.is_ok());
    view.revision += 1;
    update.remove(roof.semantic_id);
    assert!(frame_like_new(&mut world, &view, update, "without it"));
    assert_eq!(REPAIRED.get() - before, 1);
}

/// Many changes at once, of which each has a rule of its own: a level and a
/// surface of holes only that come and go, one that gets ground, few and many
/// roofs that move, who stands on what goes, and settings. What is refused is
/// sent again, whole or in part.
#[test]
#[allow(clippy::too_many_lines)]
fn changes_with_rules_of_their_own_come_together() {
    let mut numbers = Numbers(71);
    let holes = |height| Arc::new(field([20, 20], 1, 1, &[height]));
    let roof = |id: u32, by: u32| WorldObject {
        footprint: [64; 2],
        overhead: true,
        semantic_id: SemanticId(id),
        tile: [i64::from(id) + i64::from(by) - 8, 0],
        level: 1,
        ..art(20, 40)
    };
    let mut start = view((1..9).map(|id| roof(id, 0)).collect());
    let wide = WorldObject {
        semantic_id: SemanticId(50),
        footprint: [3, 2],
        double_draw: true,
        ..art(200, 100)
    };
    start.objects.extend([art(20, 90), wide]);
    start.objects.sort_by_key(|object| object.semantic_id);
    start.surfaces.clear();
    let level = Arc::clone(&start.levels[&1]);
    let [mut taken, mut refused, mut repaired, mut anew] = [0; 4];
    for _ in 0..12 {
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        world.frame(all_of(&start), start.camera, 0).unwrap();
        for step in 0..60 {
            let last = world.view();
            let mut next = last.clone();
            next.revision += 1;
            let mut update = WorldUpdate::default();
            if numbers.one_in(3) {
                let there = [None, Some(holes(None)), Some(holes(Some(40)))];
                let there = there[numbers.below(3) as usize].clone();
                let key = [(0, 1), (1, 1)][numbers.below(2) as usize];
                next.surfaces.remove(&key);
                next.surfaces
                    .extend(there.clone().map(|surface| (key, surface)));
                update.surfaces.insert(key, there);
            }
            if numbers.one_in(6) {
                let there = numbers.one_in(2).then(|| level.clone());
                next.levels.remove(&2);
                next.levels.extend(there.clone().map(|level| (2, level)));
                update.levels.insert(2, there);
            }
            if numbers.one_in(12) {
                next.lighting = last.lighting.is_none().then(Lighting::default);
                update.lighting = Some(next.lighting);
            }
            // Three pass the limit on tiles of roofs, two do not.
            let mut puts: Vec<_> = (0..numbers.below(5))
                .map(|_| roof(1 + numbers.below(8), numbers.below(4)))
                .collect();
            if numbers.one_in(3) {
                // Somewhere that may not be there, or go in this very update.
                let [level, surface] = [(0, 0), (0, 1), (1, 1), (2, 0)]
                    .map(|(level, surface)| [level, surface])[numbers.below(4) as usize];
                puts.push(WorldObject {
                    semantic_id: SemanticId(40),
                    level: i16::try_from(level).unwrap(),
                    surface: u16::try_from(surface).unwrap(),
                    ..art(30, 60)
                });
            }
            for object in puts {
                next.objects
                    .retain(|other| other.semantic_id != object.semantic_id);
                next.objects.push(object.clone());
                update.put(object);
            }
            next.objects.sort_by_key(|object| object.semantic_id);
            let before = REPAIRED.get();
            if frame_like_new(&mut world, &next, update.clone(), &format!("{step}")) {
                taken += 1;
                let changes = !update.objects.is_empty();
                let mended = REPAIRED.get() > before;
                repaired += usize::from(mended);
                anew += usize::from(changes && !mended);
                continue;
            }
            refused += 1;
            assert!(world.view() == last, "{step}");
            // Now and then a frame lies between, so that there is an order.
            if numbers.one_in(2) {
                let mut same = last.clone();
                same.revision += 1;
                assert!(frame_like_new(
                    &mut world,
                    &same,
                    WorldUpdate::default(),
                    "the same"
                ));
            }
            // The part that fits: only the things, without the land.
            let mut part = world.view();
            part.revision += 1;
            let roofs = |id: &SemanticId| id.0 < 9;
            update.objects.retain(|id, _| roofs(id));
            for object in update.objects.values().flatten() {
                let id = object.semantic_id;
                let at = part.objects.iter().position(|o| o.semantic_id == id);
                part.objects[at.unwrap()] = object.clone();
            }
            let update = WorldUpdate {
                objects: update.objects,
                ..WorldUpdate::default()
            };
            assert!(frame_like_new(&mut world, &part, update, "in part"));
        }
    }
    let counts = [taken, refused, repaired, anew];
    assert!(counts.iter().all(|count| *count > 50), "{counts:?}");
}

#[test]
fn a_step_past_a_limit_is_refused() {
    let shown = |id: u32, textures: std::ops::Range<u64>| {
        let mut object = art(4, 4);
        object.semantic_id = SemanticId(id);
        // Out of view, where only what is counted before can tell.
        object.tile = [900, 900];
        let frame = |id| AnimationFrame::whole(texture(id, 4, 4), 100);
        object.animation.frames = textures.map(frame).collect();
        object
    };
    let step = |object: WorldObject| {
        let mut update = WorldUpdate::default();
        update.put(object);
        update
    };
    let most = MAXIMUM_SCENE_TEXTURES as u64;
    let few = SceneLimits {
        maximum_quads: 4,
        ..SceneLimits::default()
    };
    // The first two show as many as they may; then one shows one more.
    let cases = [
        (SceneLimits::default(), most - 1, 1..2, 1..3, 2..3),
        (few, 7, 1..2, 1..3, 3..4),
    ];
    for (limits, others, one, more, other) in cases {
        let rest = (100..).zip((10..10 + others).step_by(50));
        let mut objects: Vec<_> = rest
            .map(|(id, from)| shown(id, from..(from + 50).min(10 + others)))
            .collect();
        objects.insert(0, shown(1, one));
        let view = view(objects);
        let mut world = RetainedWorld::new(view.camera, limits);
        world.frame(update(&view), view.camera, 0).unwrap();
        let too_many = world.frame(step(shown(1, more)), view.camera, 0);
        assert!(too_many.is_err(), "{others}");
        // Another instead of it is none more.
        for _ in 0..2 {
            let kept = world.frame(step(shown(1, other.clone())), view.camera, 0);
            assert!(kept.is_ok(), "{others}");
            world.assert_order("another");
        }
    }
}

/// The bars of a window lie over its panes, which reach higher.
#[test]
fn faces_keep_their_order_where_a_floor_reaches_only_some() {
    let wall = WorldObject {
        faces: vec![south(48.0), south(16.0)],
        ..art(48, 48)
    };
    let view = view(vec![wall, floor(1, [2, 2])]);
    let of_art = |quads: Vec<Quad>| {
        let last = |quad: &Quad| quad.semantic_id.0 == ART && quad.part < 0x8000;
        quads.into_iter().rfind(last).unwrap()
    };
    let (bar, last) = (of_art(uncut(&view)), of_art(quads(&view)));
    assert_eq!(last.positions, bar.positions);
}

/// Each face has its number as its shade, which cutting keeps.
#[test]
fn pieces_follow_each_other_as_their_faces_do() {
    let mut numbers = Numbers(41);
    // Whole faces before, between and after cut ones, and faces that are gone.
    let mut seen = [0; 4];
    for case in 0..2_000 {
        let count = 2 + numbers.below(30);
        let faces = (0..count).map(|number| {
            let mut face = south(4.0 + numbers.below(110) as f32);
            let low = numbers.below(90) as f32;
            let left = numbers.below(8) as f32 / 8.0;
            for [across, down, height] in &mut face.corners {
                *across = left + *across * 0.5;
                *down -= if numbers.one_in(3) { 0.25 } else { 0.0 };
                *height += low;
            }
            face.shade = [(number + 1) as f32 / 64.0; 4];
            face
        });
        let wall = WorldObject {
            faces: faces.collect(),
            footprint: [0; 2].map(|_| 1 + u16::from(numbers.one_in(4))),
            tile: [1, 1],
            ..art(48, 48)
        };
        let mut objects = vec![wall];
        for (id, tile) in (1..).zip((0..4).flat_map(|x| (0..4).map(move |y| [x, y]))) {
            if numbers.one_in(2) {
                objects.push(floor(id, tile));
            }
        }
        let mut view = view(objects);
        view.camera.zoom = [1.0, 2.0, 0.7][numbers.below(3) as usize];
        view.camera.center = [0; 2].map(|_| f64::from(numbers.below(4_000)) / 1_000.0);
        // A kept world numbers them alike, though it does not look at what lies
        // beside the view.
        view.camera.width = 60;
        let mut elsewhere = view.camera;
        elsewhere.center = [2.0, 2.0];
        let mut world = RetainedWorld::new(elsewhere, SceneLimits::default());
        world.frame(update(&view), elsewhere, 0).unwrap();
        let kept = world.frame(WorldUpdate::default(), view.camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
        assert!(kept == fresh, "{case}");
        view.camera.width = 400;
        let number = |quad: &Quad| (quad.shade[0] * 64.0).round() as i32;
        let of = |quads: Vec<Quad>, first: u16| -> Vec<Quad> {
            let of_art = |quad: &Quad| quad.semantic_id.0 == ART && quad.part & 0x8000 == first;
            quads.into_iter().filter(of_art).collect()
        };
        let whole = of(uncut(&view), 0);
        for first in [0, 0x8000] {
            // The last pixels under each floor are a draw of their own.
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let drawn = of(scene.quads().to_vec(), first);
            for pair in drawn.windows(2) {
                let same = pair[0].painter_order == pair[1].painter_order;
                assert!(!same || number(&pair[0]) <= number(&pair[1]), "{case}");
                assert!(!same || pair[0].part < pair[1].part, "{case}");
            }
            if first == 0 {
                let kept = |quad: &Quad| {
                    let mut own = drawn.iter().filter(|piece| number(piece) == number(quad));
                    own.any(|piece| piece.positions == quad.positions)
                };
                let kept: Vec<_> = whole.iter().map(kept).collect();
                seen[0] += usize::from(kept.windows(2).any(|pair| pair == [true, false]));
                seen[1] += usize::from(kept.windows(2).any(|pair| pair == [false, true]));
                let gone = |quad: &Quad| drawn.iter().all(|piece| number(piece) != number(quad));
                seen[2] += usize::from(whole.iter().any(gone));
            } else {
                seen[3] += usize::from(drawn.len() > 1);
            }
        }
    }
    assert!(seen.iter().all(|count| *count > 100), "{seen:?}");
}

/// Art with as many faces as there may be, with as few of them cut as many
/// pieces as may be.
#[test]
fn whole_faces_have_numbers_beside_the_most_pieces() {
    let wall = |cut: usize| WorldObject {
        faces: (0..MAXIMUM_OBJECT_FACES)
            .map(|index| south(if index < cut { 60.0 } else { 16.0 }))
            .collect(),
        ..art(48, 48)
    };
    let limits = SceneLimits {
        maximum_quads: 1 << 20,
        maximum_raster_samples: u64::MAX,
        ..SceneLimits::default()
    };
    let mut fits = 0;
    for cut in (0..=MAXIMUM_OBJECT_FACES).step_by(32) {
        let view = view(vec![wall(cut), floor(1, [2, 2])]);
        // Refused before it is drawn, or not at all.
        let projector = super::Projector::new(&view, limits);
        let objects: Vec<_> = view.objects.iter().collect();
        let floors = projector.floors(&view, &objects).unwrap();
        let counted = projector.cuts(&view, &objects, &floors, limits.maximum_quads);
        assert_eq!(compile(&view, limits).is_ok(), counted.is_ok(), "{cut}");
        fits += usize::from(counted.is_ok());
    }
    assert!(fits > 5, "{fits}");
}

/// Whether a kept world takes `next` in the place of who has its identity. A
/// new one does the same, and else names the same error.
fn takes(start: &WorldView, limits: SceneLimits, next: WorldObject) -> bool {
    let mut world = RetainedWorld::new(start.camera, limits);
    world.frame(all_of(start), start.camera, 0).unwrap();
    let mut view = world.view();
    view.revision += 1;
    let known = |object: &&mut WorldObject| object.semantic_id == next.semantic_id;
    *view.objects.iter_mut().find(known).unwrap() = next.clone();
    let mut update = WorldUpdate::default();
    update.put(next);
    let kept = world.frame(update, start.camera, 0);
    let fresh = compile(&view, limits);
    let taken = fresh.is_ok();
    assert_eq!(kept.err(), fresh.err().map(UpdateError::World));
    taken
}

#[test]
fn a_step_past_two_limits_names_the_same_one() {
    // One quad for the floor and one for who stands beside it.
    let limits = SceneLimits {
        maximum_quads: 2,
        ..SceneLimits::default()
    };
    let beside = WorldObject {
        semantic_id: SemanticId(1),
        tile: [5, 5],
        ..art(600, 20)
    };
    // A shadow is one more.
    let shaded = |scale: f32| WorldObject {
        contact: Some(ContactShadow {
            radius: 0.5,
            strength: 1.0,
        }),
        tile: [1, 1],
        scale: [scale; 2],
        ..beside.clone()
    };
    let start = view(vec![beside.clone(), floor(100, [1, 1])]);
    assert!(takes(&start, limits, beside.clone()));
    assert!(!takes(&start, limits, shaded(1.0)));
    // And under the floor, where its pieces are counted before all quads are,
    // it is also larger than any quad may be.
    assert!(!takes(&start, limits, shaded(16.0)));
    assert!(!takes(&start, SceneLimits::default(), shaded(16.0)));
}

#[test]
fn a_step_past_a_limit_hides_no_other_error() {
    let limits = SceneLimits {
        maximum_quads: 2,
        ..SceneLimits::default()
    };
    let one = WorldObject {
        semantic_id: SemanticId(1),
        ..art(20, 90)
    };
    let twice = WorldObject {
        double_draw: true,
        ..one.clone()
    };
    let start = view(vec![one.clone(), floor(100, [5, 5])]);
    let nowhere = camera([f64::NAN, 0.0]);
    let gray = FogStyle {
        grayscale: 3.0,
        ..FogStyle::default()
    };
    let much = EffectStyle {
        amount: 2.0,
        still: false,
    };
    for (next, error) in [(twice, LIMIT), (one, Error::InvalidValue)] {
        for (camera, style, effects) in [
            (nowhere, None, None),
            (start.camera, Some(gray), None),
            (start.camera, None, Some(much)),
        ] {
            let mut world = RetainedWorld::new(start.camera, limits);
            world.frame(all_of(&start), start.camera, 0).unwrap();
            let mut update = WorldUpdate::default();
            update.put(next.clone());
            update.fog_style = style;
            update.effect_style = effects;
            let mut view = world.view();
            view.camera = camera;
            view.fog_style = style.unwrap_or(view.fog_style);
            view.effect_style = effects.unwrap_or(view.effect_style);
            view.objects[0] = next.clone();
            assert_eq!(compile(&view, limits).err(), Some(error));
            let kept = world.frame(update, camera, 0);
            assert_eq!(kept.err(), Some(UpdateError::World(error)));
        }
    }
}

#[test]
fn a_step_into_too_many_pieces_is_refused() {
    // Over far more half tiles than there are part numbers for.
    let wide = |tile: [i64; 2]| WorldObject {
        semantic_id: SemanticId(1),
        tile,
        ..art(2_000, 90)
    };
    let mut start = view(vec![wide([5, 5]), floor(100, [1, 1])]);
    start.camera.projection = Projection::Isometric {
        tile_width: 4,
        tile_height: 2,
    };
    assert!(takes(&start, SceneLimits::default(), wide([4, 4])));
    assert!(!takes(&start, SceneLimits::default(), wide([1, 1])));
}

#[test]
fn a_step_under_too_many_floors_is_refused() {
    let limits = SceneLimits {
        maximum_quads: 200,
        ..SceneLimits::default()
    };
    // Each of them is a floor over the one tile, but only the lowest cuts.
    let mut objects: Vec<_> = (100..160).map(|id| floor(id, [1, 1])).collect();
    objects.extend((1..=5).map(|id| WorldObject {
        semantic_id: SemanticId(id),
        tile: if id <= 2 { [1, 1] } else { [5, 5] },
        ..art(20, 90)
    }));
    let start = view(objects);
    let step = |id: usize| WorldObject {
        tile: [1, 1],
        ..start.objects[59 + id].clone()
    };
    assert!(takes(&start, limits, step(3)));
    let mut three = start.clone();
    three.objects[62] = step(3);
    assert!(!takes(&three, limits, step(4)));
    // What is too short to reach a floor has no last pixels.
    let low = |id: usize| WorldObject {
        animation: art(20, 20).animation,
        ..step(id)
    };
    let mut lows = three.clone();
    lows.objects[63] = low(4);
    let before = REPAIRED.get();
    assert!(takes(&lows, limits, low(5)));
    assert_eq!(REPAIRED.get() - before, 1);
}

#[test]
fn a_step_into_too_many_strips_is_refused() {
    let limits = SceneLimits {
        maximum_quads: 60,
        ..SceneLimits::default()
    };
    let wide = WorldObject {
        semantic_id: SemanticId(1),
        tile: [0, 0],
        footprint: [64, 64],
        ..art(4, 4)
    };
    let aside = |pixels: f32| WorldObject {
        offset_px: [pixels, 0.0],
        ..wide.clone()
    };
    let start = view(vec![wide.clone()]);
    assert!(takes(&start, limits, aside(-600.0)));
    assert!(!takes(&start, limits, aside(-3_000.0)));
}

/// The smallest sample limit that a view fits in.
fn least_samples(view: &WorldView) -> u64 {
    let (mut low, mut high) = (0_u64, 1 << 30);
    while low + 1 < high {
        let middle = u64::midpoint(low, high);
        let limits = SceneLimits {
            maximum_raster_samples: middle,
            ..SceneLimits::default()
        };
        let fits = compile(view, limits).is_ok();
        *(if fits { &mut high } else { &mut low }) = middle;
    }
    high
}

/// Whole art counts what it covers once, whether or not a floor is near that
/// might cut it but does not.
#[test]
fn every_object_counts_towards_the_limits_once() {
    // What these towns counted before any quads were kept, whole and with a
    // cutaway, which draws some floors no more.
    let known = [
        [222_979, 209_651],
        [252_488, 189_317],
        [292_604, 285_046],
        [333_809, 250_795],
        [331_139, 306_911],
        [336_948, 305_886],
    ];
    let mut numbers = Numbers(23);
    for (town, known) in known.into_iter().enumerate() {
        let mut view = view((1..40).map(|id| anything(&mut numbers, id)).collect());
        let second = Level {
            elevation: 2 * STOREY,
            heights: HeightField::empty(),
        };
        view.levels.insert(2, Arc::new(second));
        let all = least_samples(&view);
        let mut open = view.clone();
        open.cutaway = Some(Cutaway {
            tile: [2, 2],
            level: 0,
            opacity: 0.0,
        });
        assert_eq!([all, least_samples(&open)], known, "{town}");
        // Floors cut others, so what one counts shows only for what stands.
        let standing = |index: &usize| view.objects[*index].anchor == Anchor::Standing;
        for index in (0..view.objects.len()).filter(standing) {
            let mut view = view.clone();
            view.objects.remove(index);
            assert!(least_samples(&view) < all, "{town}, {index}");
        }
    }
}

/// Cameras on whole pixels place quads made around their objects, which a kept
/// world does not make again.
#[test]
fn quads_kept_around_their_objects_are_those_of_a_fresh_view() {
    let (whole, found) = (&crate::kept::ALL_WHOLE, &crate::kept::PLACED);
    whole.set(true);
    let before = found.get();
    a_kept_world_is_a_fresh_one_wherever_the_camera_goes();
    a_kept_town_is_a_fresh_one_whatever_changes();
    a_kept_world_cuts_as_a_fresh_one();
    crate::effects_placed_tests::a_kept_world_with_effects_is_a_fresh_one_bit_for_bit();
    whole.set(false);
    assert!(found.get() - before > 10_000, "{}", found.get() - before);
}

/// What is too short for the last floor over it forgets that floor as well.
#[test]
fn what_was_too_short_for_the_last_floor_forgets_it() {
    let low = |id: u32| WorldObject {
        semantic_id: SemanticId(id),
        level: 0,
        ..art(20, 10)
    };
    let mut view = view(vec![floor(1, [2, 2]), low(2), low(3), low(4)]);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    world.frame(all_of(&view), view.camera, 0).unwrap();
    for gone in [1, 3] {
        view.objects.retain(|object| object.semantic_id.0 != gone);
        view.revision = world.view().revision + 1;
        let mut update = WorldUpdate::default();
        update.remove(SemanticId(gone));
        assert!(frame_like_new(
            &mut world,
            &view,
            update,
            &format!("{gone}")
        ));
    }
}

/// Whichever tile of a surface has ground, art below it draws once.
#[test]
fn one_tile_of_a_surface_is_enough_wherever_it_is() {
    let twice = WorldObject {
        level: 0,
        double_draw: true,
        ..art(20, 40)
    };
    let mut view = view(vec![twice]);
    view.levels.clear();
    for (heights, count) in [([None; 2], 2), ([Some(30), None], 1), ([None, Some(30)], 1)] {
        let deck = Arc::new(field([20, 20], 2, 1, &heights));
        view.surfaces.insert((0, 1), deck);
        assert_eq!(quads(&view).len(), count, "{heights:?}");
    }
}

/// Wide ground is left to a new order, which finds the holes under it.
#[test]
fn wide_ground_over_a_hole_is_refused_like_in_a_new_world() {
    let ground = |id: u32, side: u16| WorldObject {
        level: 0,
        footprint: [side, 16],
        ..floor(id, [0, 0])
    };
    let mut start = view((1..5).map(|id| ground(id, 1)).collect());
    start.camera.projection = Projection::TopDown { tile_size: 4 };
    let mut heights = vec![Some(0); 32 * 16];
    heights[15] = None;
    start.heights = field([0, 0], 32, 16, &heights);
    for side in [16, 17] {
        let mut world = RetainedWorld::new(start.camera, SceneLimits::default());
        world.frame(all_of(&start), start.camera, 0).unwrap();
        let mut view = world.view();
        view.revision += 1;
        view.objects[1] = ground(2, side);
        let mut update = WorldUpdate::default();
        update.put(ground(2, side));
        assert!(!frame_like_new(
            &mut world,
            &view,
            update,
            &side.to_string()
        ));
    }
}

/// Art on as many tiles as there may be along a side is cut like any other.
#[test]
fn the_widest_art_under_a_floor_is_cut() {
    for side in [0, 1] {
        let mut wide = art(20, 90);
        wide.level = 0;
        wide.footprint[side] = u16::MAX;
        wide.tile[side] -= i64::from(u16::MAX) - 1;
        let view = view(vec![floor(1, [2, 2]), wide]);
        assert_ne!(quads(&view), uncut(&view), "{side}");
    }
}
