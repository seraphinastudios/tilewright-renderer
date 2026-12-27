// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Effects in a world: [`WorldView::effects`].

use super::{
    Aim, AmbientField, Anchor, Animation, Births, Camera, CornerRule, Cutaway, Effect, EffectArt,
    EffectMove, EffectPoint, EffectSource, EffectSpec, EffectStyle, EmitterShape, EmitterSpec,
    Error, FogField, HeightField, Landing, Level, Light, Lighting, MAXIMUM_WORLD_EFFECTS,
    PlacedEffect, Projection, RetainedWorld, Stretch, Sway, TextureRef, UpdateError, Visibility,
    WorldObject, WorldUpdate, WorldView, compile,
    effects_placed::{LOOK_AT_ALL, SEARCHES},
    light_tests::{flat, shown, slanted},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{
    Digest256, MAXIMUM_SCENE_PARTICLES, Particle, ParticleShape, ResourceId, Sampling, SceneBundle,
    SceneLimits, SemanticId, TextureRect,
};

pub(super) const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 48,
    tile_height: 24,
};
const TOP_DOWN: Projection = Projection::TopDown { tile_size: 32 };

fn texture(id: u64, width: u32, height: u32) -> TextureRef {
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256([7; 32]),
        width,
        height,
    }
}

pub(super) fn person(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::new(
        SemanticId(id),
        tile,
        3,
        Anchor::Standing,
        texture(2, 30, 46),
    )
}

fn ground_id([x, y]: [i64; 2]) -> u32 {
    1 + u32::try_from(y * 9 + x).unwrap()
}

pub(super) fn ground(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(1, 48, 23))
}

/// Flat ground on 9 × 9 tiles, seen from its middle.
pub(super) fn field(projection: Projection) -> WorldView {
    let camera = Camera {
        projection,
        center: [4.5, 4.5],
        zoom: 1.0,
        width: 640,
        height: 480,
        sampling: Sampling::Nearest,
    };
    let tiles = (0..9).flat_map(|y| (0..9).map(move |x| [x, y]));
    WorldView {
        revision: 1,
        clock_millis: 1_000,
        ground_layer_ranks: 2,
        objects: tiles.map(|tile| ground(ground_id(tile), tile)).collect(),
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

fn effect(emitter: EmitterSpec) -> Arc<Effect> {
    let spec = EffectSpec {
        emitters: vec![emitter],
        still_millis: 400,
    };
    Arc::new(Effect::new(&spec).unwrap())
}

/// One spot that rests where the effect is.
pub(super) fn spot(size: f64) -> EmitterSpec {
    let births = Births::Burst { count: 1, after: 0 };
    EmitterSpec::new(births, [20_000, 20_000], size)
}

pub(super) fn placed(emitter: EmitterSpec, tile: [f64; 2], height: f64) -> PlacedEffect {
    PlacedEffect {
        layer_rank: 3,
        ..PlacedEffect::new(effect(emitter), EffectPoint { tile, height })
    }
}

pub(super) fn with(view: &WorldView, effects: impl IntoIterator<Item = PlacedEffect>) -> WorldView {
    WorldView {
        effects: (1..).zip(effects.into_iter().map(Arc::new)).collect(),
        ..view.clone()
    }
}

/// The scene of a view, which is the same if nothing is passed over to save time.
pub(super) fn scene(view: &WorldView) -> SceneBundle {
    let scene = compile(view, SceneLimits::default()).unwrap();
    if view.effects.is_empty() {
        return scene;
    }
    LOOK_AT_ALL.set(true);
    let all = compile(view, SceneLimits::default()).unwrap();
    LOOK_AT_ALL.set(false);
    assert!(scene == all, "something else was found by looking at all");
    scene
}

/// Whether the only run of particles is drawn after an object.
pub(super) fn over(view: &WorldView, id: u32) -> bool {
    let scene = scene(view);
    let [run] = scene.particle_runs() else {
        panic!("{:?}", scene.particle_runs());
    };
    let quads = scene.quads();
    let first = quads.iter().position(|quad| quad.semantic_id.0 == id);
    first.unwrap() < run.quads
}

#[test]
fn on_its_tile_a_particle_goes_by_rank_and_then_by_side() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut view = field(projection);
        view.objects.push(person(900, [4, 4]));
        let at = |tile, rank| {
            let effect = PlacedEffect {
                layer_rank: rank,
                ..placed(spot(4.0), tile, 20.0)
            };
            over(&with(&view, [effect]), 900)
        };
        let (behind, before) = ([4.5, 4.2], [4.5, 4.8]);
        assert!(!at(behind, 3) && at(before, 3), "{projection:?}");
        assert!(at(behind, 4) && !at(before, 2), "{projection:?}");
    }
}

#[test]
fn from_above_a_particle_goes_by_rank_in_its_whole_row() {
    // In the open, and all of it under a deck.
    for mut view in [field(TOP_DOWN), bridge(TOP_DOWN)] {
        view.objects.push(person(900, [5, 4]));
        let at = |layer_rank, y| {
            let wide = PlacedEffect {
                layer_rank,
                ..placed(spot(60.0), [4.8, y], 0.0)
            };
            over(&with(&view, [wide]), 900)
        };
        assert_eq!([at(2, 4.8), at(3, 4.2)], [false, false]);
        assert_eq!([at(3, 4.8), at(4, 4.2)], [true, true]);
    }
}

#[test]
fn what_stands_on_more_tiles_is_under_a_higher_rank_on_each_of_them() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut view = field(projection);
        view.objects.push(WorldObject {
            footprint: [2, 2],
            ..person(900, [3, 3])
        });
        for (rank, shows) in [(2, false), (4, true)] {
            let effect = PlacedEffect {
                layer_rank: rank,
                ..placed(spot(4.0), [3.4, 3.4], 10.0)
            };
            assert_eq!(over(&with(&view, [effect]), 900), shows, "{projection:?}");
        }
    }
}

#[test]
fn what_stands_on_other_tiles_is_behind_or_in_front() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut view = field(projection);
        view.objects.push(person(900, [4, 3]));
        view.objects.push(person(901, [4, 5]));
        for height in [0.0, 30.0, 200.0] {
            for y in [4.1, 4.9] {
                let view = with(&view, [placed(spot(4.0), [4.5, y], height)]);
                assert!(over(&view, 900) && !over(&view, 901), "{projection:?}");
            }
        }
    }
}

#[test]
fn a_low_particle_lies_on_the_ground_before_it_but_not_on_who_stands_there() {
    let view = field(ISOMETRIC);
    let effect = || placed(spot(40.0), [4.9, 4.9], 0.0);
    // The tile in front of the front corner starts right there.
    assert!(over(&with(&view, [effect()]), ground_id([5, 5])));
    // A small one far above the ground does not need to.
    for size in [4.0, 40.0] {
        let high = placed(spot(size), [4.9, 4.9], 60.0);
        assert!(!over(&with(&view, [high]), ground_id([5, 5])), "{size}");
    }
    let mut view = view;
    view.objects.push(person(900, [5, 4]));
    assert!(!over(&with(&view, [effect()]), 900));
    // Whoever is that near is no matter of some pixels.
    let beside = placed(spot(47.0), [4.1, 4.95], 0.0);
    assert!(!over(&with(&view, [beside]), 900));
}

#[test]
fn ground_that_rises_covers_what_is_low_behind_it() {
    let mut view = field(ISOMETRIC);
    view.stretch = Stretch {
        rule: CornerRule::Max,
        cliff_threshold: Some(12),
        ..Stretch::default()
    };
    // A wall of ground, 60 high, along one row.
    view.heights = HeightField {
        origin: [0, 0],
        width: 9,
        height: 9,
        heights: (0..81)
            .map(|at| Some(if at / 9 == 5 { 60 } else { 0 }))
            .collect(),
    };
    let at = |tile, height| placed(spot(4.0), tile, height);
    let wall = ground_id([4, 5]);
    assert!(!over(&with(&view, [at([4.4, 4.6], 10.0)]), wall));
    assert!(over(&with(&view, [at([4.4, 4.6], 70.0)]), wall));
    // Farther behind, the wall hides less.
    let far = ground_id([4, 5]);
    assert!(!over(&with(&view, [at([2.5, 3.5], 10.0)]), far));
    // On top of it nothing is in the way, and heights count from there.
    let top = scene(&with(&view, [at([4.5, 5.5], 0.0)]));
    let below = scene(&with(&view, [at([4.5, 4.5], 60.0)]));
    let height = |scene: &SceneBundle| scene.particles()[0].center[1];
    assert_eq!(height(&top), height(&below) + 12 * 8);

    // A wide one stops at a rise beside the middle of its way too.
    view.heights.heights = (0..81)
        .map(|at| Some(if at == 4 * 9 + 6 { 60 } else { 0 }))
        .collect();
    let pool = EmitterSpec {
        flat: true,
        ..spot(128.0)
    };
    let pool = with(&view, [placed(pool, [4.5, 4.5], 0.0)]);
    assert!(over(&pool, ground_id([5, 4])) && !over(&pool, ground_id([6, 4])));
}

#[test]
fn a_particle_that_comes_over_higher_ground_goes_no_farther_than_on_it() {
    let mut view = field(ISOMETRIC);
    view.stretch = Stretch {
        rule: CornerRule::Max,
        cliff_threshold: Some(12),
        ..Stretch::default()
    };
    view.heights = HeightField {
        origin: [0, 0],
        width: 9,
        height: 9,
        heights: (0..81)
            .map(|at| Some(if at % 9 >= 5 { 40 } else { 0 }))
            .collect(),
    };
    let moved = EmitterSpec {
        out: [1.0; 2],
        aim: Some(Aim {
            toward: [1.0, 0.0],
            spread: 0.0,
        }),
        ..spot(8.0)
    };
    // A second later it is a tile on, 40 under the ground there.
    let view = with(&view, [placed(moved, [4.5, 4.5], 0.0)]);
    assert!(over(&view, ground_id([5, 4])) && !over(&view, ground_id([6, 6])));
}

#[test]
fn effects_a_million_tiles_apart_need_no_room_for_all_between() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut view = field(projection);
        view.camera.center = [500_000.0; 2];
        view.camera.zoom = 0.000_01;
        let both = [[1.5; 2], [999_998.5; 2]].map(|tile| placed(spot(8.0), tile, 0.0));
        let count = scene(&with(&view, both)).particles().len();
        assert_eq!(count, 2, "{projection:?}");
    }
}

/// The field with a deck 48 above it on two columns.
pub(super) fn bridge(projection: Projection) -> WorldView {
    let mut view = field(projection);
    let deck = HeightField {
        origin: [4, 0],
        width: 2,
        height: 9,
        heights: vec![Some(48); 18],
    };
    view.surfaces.insert((0, 1), Arc::new(deck));
    let tiles = (0..9).flat_map(|y| (4..6).map(move |x| [x, y]));
    view.objects
        .extend((500..).zip(tiles).map(|(id, tile)| WorldObject {
            surface: 1,
            ..ground(id, tile)
        }));
    view
}

fn deck_id([x, y]: [i64; 2]) -> u32 {
    500 + u32::try_from(y * 2 + x - 4).unwrap()
}

#[test]
fn a_deck_covers_what_burns_under_it_and_carries_what_burns_on_it() {
    let view = bridge(ISOMETRIC);
    let at = |height, surface| PlacedEffect {
        surface,
        ..placed(spot(16.0), [4.5, 4.5], height)
    };
    // The part of the deck that hangs in the way draws later.
    for ahead in [[5, 5], [5, 6]] {
        assert!(!over(&with(&view, [at(6.0, 0)]), deck_id(ahead)));
    }
    for own in [[4, 4], [5, 4], [4, 5]] {
        assert!(over(&with(&view, [at(0.0, 1)]), deck_id(own)), "{own:?}");
    }
    // The same place in the view, but on the deck.
    let low = scene(&with(&view, [at(48.0, 0)]));
    let high = scene(&with(&view, [at(0.0, 1)]));
    assert_eq!(low.particles(), high.particles());

    for projection in [ISOMETRIC, TOP_DOWN] {
        // Smoke does not rise through a deck, but beside it.
        let smoke = EmitterSpec {
            rise: [80.0, 80.0],
            ..spot(4.0)
        };
        let count = |x, surface| {
            let smoke = PlacedEffect {
                surface,
                ..placed(smoke.clone(), [x, 4.5], 0.0)
            };
            scene(&with(&bridge(projection), [smoke])).particles().len()
        };
        assert_eq!([count(4.5, 0), count(3.5, 0), count(4.5, 1)], [0, 1, 1]);
    }

    let mut view = bridge(TOP_DOWN);
    view.objects.push(WorldObject {
        surface: 1,
        ..person(900, [4, 4])
    });
    assert!(!over(&with(&view, [at(6.0, 0)]), deck_id([4, 4])));
    assert!(over(&with(&view, [at(60.0, 0)]), deck_id([4, 4])));
    assert!(over(&with(&view, [at(0.0, 1)]), deck_id([4, 4])));
}

/// The sizes of all particles, in the order they draw.
fn sizes(view: &WorldView) -> Vec<u16> {
    let scene = scene(view);
    scene
        .particles()
        .iter()
        .map(|one| one.half[0] / 4)
        .collect()
}

#[test]
fn effects_on_one_tile_keep_their_order_whoever_stands_there() {
    for (projection, people) in [
        (ISOMETRIC, false),
        (ISOMETRIC, true),
        (TOP_DOWN, false),
        (TOP_DOWN, true),
    ] {
        let mut view = field(projection);
        if people {
            view.objects.push(person(900, [4, 4]));
        }
        // What lies on the ground is under what stands, before or behind it.
        for y in [4.4, 4.6] {
            let pool = EmitterSpec {
                flat: true,
                ..spot(40.0)
            };
            let flame = placed(spot(10.0), [4.5, 4.5], 6.0);
            let both = with(&view, [flame, placed(pool, [4.5, y], 0.0)]);
            assert_eq!(sizes(&both), [40, 10], "{projection:?} {people} {y}");
        }
        let rank = |layer_rank, y, size| PlacedEffect {
            layer_rank,
            ..placed(spot(size), [4.5, y], 6.0)
        };
        let both = with(&view, [rank(5, 4.7, 5.0), rank(2, 4.75, 2.0)]);
        assert_eq!(sizes(&both), [2, 5], "{projection:?} {people}");
        let layer = |sub_layer, y, size| PlacedEffect {
            sub_layer,
            ..placed(spot(size), [4.5, y], 6.0)
        };
        let both = with(&view, [layer(5, 4.7, 5.0), layer(2, 4.75, 2.0)]);
        assert_eq!(sizes(&both), [2, 5], "{projection:?} {people}");
        // But one a tile behind is behind.
        let both = with(&view, [rank(2, 4.7, 2.0), rank(5, 3.7, 5.0)]);
        assert_eq!(sizes(&both), [5, 2], "{projection:?} {people}");
    }
}

#[test]
fn wide_and_small_particles_over_one_tile_keep_their_order() {
    for (projection, people) in [
        (ISOMETRIC, false),
        (ISOMETRIC, true),
        (TOP_DOWN, false),
        (TOP_DOWN, true),
    ] {
        let mut view = field(projection);
        if people {
            view.objects.push(person(900, [3, 3]));
        }
        // Near the front corner a small one goes past it already.
        for at in [[3.5, 3.5], [3.8, 3.8], [3.9, 3.9]] {
            for size in [24.0, 40.0, 56.0, 64.0, 96.0, 128.0, 200.0] {
                let case = format!("{projection:?} {people} {at:?} {size}");
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let right = [size as u16, 12];
                let pool = EmitterSpec {
                    flat: true,
                    ..spot(size)
                };
                let flame = |layer_rank| PlacedEffect {
                    layer_rank,
                    ..placed(spot(12.0), at, 6.0)
                };
                let pools = [flame(3), placed(pool.clone(), at, 0.0)];
                assert_eq!(sizes(&with(&view, pools)), right, "{case}");
                for height in [0.0, 6.0] {
                    let cloud = PlacedEffect {
                        layer_rank: 2,
                        ..placed(spot(size), at, height)
                    };
                    let ranks = [flame(5), cloud];
                    assert_eq!(sizes(&with(&view, ranks)), right, "{case} {height}");
                }

                let mut one = placed(pool.clone(), at, 0.0);
                let flame = EmitterSpec {
                    height: 6.0,
                    ..spot(12.0)
                };
                let spec = EffectSpec {
                    emitters: vec![pool, flame],
                    still_millis: 0,
                };
                let alone = scene(&with(&view, [one.clone()]));
                one.effect = Arc::new(Effect::new(&spec).unwrap());
                let both = with(&view, [one]);
                assert_eq!(sizes(&both), right, "{case}, one effect");
                // The small one does not keep the pool from the ground ahead.
                let first = |scene: &SceneBundle| scene.particle_runs()[0].quads;
                assert_eq!(first(&scene(&both)), first(&alone), "{case}");
            }
        }
    }
}

#[test]
fn a_wide_particle_goes_past_who_stands_beside_it() {
    let mut view = field(ISOMETRIC);
    // Their art begins some pixels beyond the edge of the pool.
    view.objects.push(person(900, [6, 2]));
    let at = |emitter| PlacedEffect {
        layer_rank: 0,
        ..placed(emitter, [4.7, 4.7], 0.0)
    };
    for flat in [true, false] {
        let pool = EmitterSpec {
            flat,
            ..spot(128.0)
        };
        assert!(over(&with(&view, [at(pool)]), ground_id([6, 6])), "{flat}");
    }
    // Somebody it touches still stops it, and so does a wide tree far aside.
    assert!(!over(&with(&view, [at(spot(200.0))]), 900));
    let art = texture(3, 90, 46);
    let tree = WorldObject::new(SemanticId(901), [7, 2], 3, Anchor::Standing, art);
    let mut view = field(ISOMETRIC);
    view.objects.push(tree);
    let pool = PlacedEffect {
        layer_rank: 0,
        ..placed(spot(160.0), [4.5, 4.5], 0.0)
    };
    assert!(!over(&with(&view, [pool]), 901));
}

#[test]
fn a_wide_particle_changes_nothing_for_a_small_one_elsewhere() {
    let mut view = field(ISOMETRIC);
    view.objects.push(person(900, [7, 2]));
    let small = placed(spot(60.0), [4.9, 4.9], 0.0);
    let wide = PlacedEffect {
        layer_rank: 0,
        ..placed(spot(200.0), [1.5, 1.5], 0.0)
    };
    let scene = scene(&with(&view, [small, wide]));
    assert_eq!(scene.particles().last().unwrap().half[0], 60 * 4);
    let ahead = |quad: &tilewright_scene::Quad| quad.semantic_id.0 == ground_id([5, 6]);
    let ahead = scene.quads().iter().position(ahead).unwrap();
    assert!(ahead < scene.particle_runs().last().unwrap().quads);
}

#[test]
fn a_streak_across_the_view_is_behind_all_who_stand_in_front() {
    // It is 200 pixels wide and 50 high.
    let across = EmitterSpec {
        shape: EmitterShape::Streak { long: 4.0 },
        out: [1.0; 2],
        aim: Some(Aim {
            toward: [1.0, -1.0],
            spread: 0.0,
        }),
        ..spot(200.0)
    };
    for off in [[2, -1], [-1, 2]] {
        let mut view = field(ISOMETRIC);
        view.objects.push(person(900, off.map(|by| 4 + by)));
        let streak = PlacedEffect {
            start_millis: 999,
            ..placed(across.clone(), [4.5, 4.5], 0.0)
        };
        assert!(!over(&with(&view, [streak]), 900), "{off:?}");
    }
}

#[test]
fn a_wide_particle_is_behind_all_who_stand_in_front() {
    for off in [[2, -1], [-1, 2], [3, 0], [0, 3], [3, -1], [-1, 3]] {
        let mut view = field(ISOMETRIC);
        view.objects.push(person(900, off.map(|by| 4 + by)));
        for (flat, height) in [(true, 0.0), (false, 10.0)] {
            let wide = EmitterSpec {
                flat,
                ..spot(200.0)
            };
            // The small one there does not go on alone.
            let small = placed(spot(4.0), [4.5, 4.5], 0.0);
            let view = with(&view, [placed(wide, [4.5, 4.5], height), small]);
            assert!(!over(&view, 900), "{off:?} {flat}");
            // It lies on the ground there all the same.
            assert!(over(&view, ground_id([5, 5])), "{off:?} {flat}");
        }
    }
}

#[test]
fn what_falls_lands_on_a_deck_or_a_floor() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        // The height is in the emitter or in the effect's place.
        let count = |view: &WorldView, place: f64, height: u32| {
            let flake = EmitterSpec {
                height: 300.0 - place,
                rise: [-100.0; 2],
                ..spot(4.0)
            };
            let flake = PlacedEffect {
                start_millis: 10_000 - u64::from(300 - height) * 10,
                ..placed(flake, [4.5, 4.5], place)
            };
            let mut view = with(view, [flake]);
            view.clock_millis = 10_000;
            scene(&view).particles().len()
        };
        for place in [0.0, 300.0] {
            for (view, shown) in [
                (field(projection), [1, 1, 1, 1, 1]),
                (bridge(projection), [1, 1, 1, 0, 0]),
                (house(projection), [1, 1, 0, 0, 0]),
            ] {
                let seen = [200, 110, 60, 40, 20].map(|height| count(&view, place, height));
                assert_eq!(seen, shown, "{projection:?} from {place}");
            }
        }

        // A tall flame under a deck does not come out above it.
        let births = Births::Burst {
            count: 100,
            after: 0,
        };
        let tall = EmitterSpec {
            from: EffectSource::Line([0.0, 0.0, 100.0]),
            ..EmitterSpec::new(births, [5_000, 5_000], 4.0)
        };
        let tall = placed(tall, [4.5, 4.5], 0.0);
        let open = scene(&with(&field(projection), [tall.clone()]));
        let under = scene(&with(&bridge(projection), [tall]));
        assert_eq!(open.particles().len(), 100);
        assert!((30..60).contains(&under.particles().len()));
        let lowest = open.particles().iter().map(|one| one.center[1]).max();
        let highest = under.particles().iter().map(|one| one.center[1]).min();
        assert!(highest.unwrap() >= lowest.unwrap() - 48 * 8 - 8);
    }
}

#[test]
fn what_starts_above_a_deck_comes_from_above_for_its_whole_life() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let shown = |emitter: &EmitterSpec, x, height, age: u64| {
            let effect = PlacedEffect {
                start_millis: 10_000 - age,
                ..placed(emitter.clone(), [x, 4.5], height)
            };
            let mut view = with(&bridge(projection), [effect]);
            view.clock_millis = 10_000;
            scene(&view).particles().to_vec()
        };
        // Sparks that go up first and down onto the deck, from beside it and
        // over it, with the height in the emitter or in the effect's place.
        for (x, place) in [(3.5, 0.0), (4.5, 0.0), (3.5, 80.0), (4.5, 80.0)] {
            let sparks = EmitterSpec {
                height: 80.0 - place,
                rise: [100.0; 2],
                pull: 200.0,
                out: [0.8; 2],
                aim: Some(Aim {
                    toward: [1.0, 0.0],
                    spread: 0.0,
                }),
                ..spot(4.0)
            };
            let seen = [0, 400, 640, 800, 1_000, 1_200, 1_400, 1_500]
                .map(|age| shown(&sparks, x, place, age).len());
            let right = [1, 1, 1, 1, 1, 1, 0, 0];
            assert_eq!(seen, right, "{projection:?} from {x}, {place}");
        }

        // Embers of a flame under it that is taller than the deck is high.
        let many = |count, up, rise, pull| EmitterSpec {
            from: EffectSource::Line([0.0, 0.0, up]),
            rise,
            pull,
            ..EmitterSpec::new(Births::Burst { count, after: 0 }, [9_000, 9_000], 4.0)
        };
        let embers = many(200, 70.0, [20.0, 60.0], 120.0);
        let foot = shown(&spot(4.0), 3.5, 0.0, 0)[0].center[1];
        let half = i32::from(projection == ISOMETRIC) * 12 * 8;
        for age in [0, 200, 400, 600, 800, 1_000] {
            let all = shown(&embers, 4.5, 0.0, age);
            assert!(all.len() > 50, "{projection:?} {age}");
            let highest = all.iter().map(|one| one.center[1]).min().unwrap();
            assert!(highest >= foot + half - 50 * 8, "{projection:?} {age}");
        }

        // Snow that fills the air from the ground up falls on it.
        let snow = many(300, 300.0, [-60.0, -40.0], 0.0);
        let seen = [0, 1_000, 2_000].map(|age| shown(&snow, 4.5, 0.0, age).len());
        assert!(seen[0] > 230 && seen[1] > 180 && seen[2] > 140, "{seen:?}");
        // Without a deck some of it is still in the air.
        let mut open = with(&field(projection), [placed(snow, [4.5, 4.5], 0.0)]);
        open.effects.values_mut().for_each(|effect| {
            Arc::make_mut(effect).start_millis = 0;
        });
        assert!(scene(&open).particles().len() > seen[1]);
    }
}

#[test]
fn smoke_goes_up_through_what_the_cutaway_opened() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut deck = bridge(projection);
        for object in &mut deck.objects {
            object.overhead = object.surface == 1;
        }
        for (mut view, height) in [(deck, 80.0), (house(projection), 120.0)] {
            let smoke = EmitterSpec {
                rise: [height; 2],
                ..spot(4.0)
            };
            view = with(&view, [placed(smoke, [4.5, 4.5], 0.0)]);
            assert_eq!(scene(&view).particles().len(), 0);
            for opacity in [0.0, 0.5] {
                view.cutaway = Some(Cutaway {
                    tile: [4, 4],
                    level: 0,
                    opacity,
                });
                let shown = scene(&view).particles().len();
                assert_eq!(shown, 1, "{projection:?} {height} {opacity}");
            }
        }
    }
}

#[test]
fn smoke_ends_at_the_floor_of_the_next_level() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let view = house(projection);
        let count = |x, height: u64| {
            let smoke = EmitterSpec {
                rise: [100.0; 2],
                ..spot(8.0)
            };
            let smoke = PlacedEffect {
                start_millis: 10_000 - height * 10,
                ..placed(smoke, [x, 3.5], 0.0)
            };
            let mut view = with(&view, [smoke]);
            view.clock_millis = 10_000;
            scene(&view).particles().len()
        };
        let inside = [50, 100, 150].map(|height| count(4.5, height));
        let beside = [50, 100, 150].map(|height| count(6.5, height));
        assert_eq!((inside, beside), ([1, 0, 0], [1, 1, 1]), "{projection:?}");
    }
}

#[test]
fn from_above_only_the_surface_over_a_particle_covers_it() {
    let mut view = field(TOP_DOWN);
    // A low platform, and a high bridge a row in front of it.
    for (surface, y, height) in [(1, 3, 16), (2, 4, 64)] {
        let strip = HeightField {
            origin: [0, y],
            width: 9,
            height: 1,
            heights: vec![Some(height); 9],
        };
        view.surfaces.insert((0, surface), Arc::new(strip));
        let id = 500 + 10 * u32::from(surface);
        view.objects
            .extend((id..).zip(0..9).map(|(id, x)| WorldObject {
                surface,
                ..ground(id, [x, y])
            }));
    }
    let under = with(&view, [placed(spot(4.0), [4.5, 4.2], 30.0)]);
    assert!(over(&under, 514) && !over(&under, 524));
    let above = with(&view, [placed(spot(4.0), [4.5, 4.2], 70.0)]);
    assert!(over(&above, 514) && over(&above, 524));
}

#[test]
fn from_above_the_lowest_surface_over_a_particle_covers_it() {
    let mut view = field(TOP_DOWN);
    for (surface, height) in [(1, 32), (2, 96)] {
        let deck = HeightField {
            origin: [4, 4],
            width: 1,
            height: 1,
            heights: vec![Some(height)],
        };
        view.surfaces.insert((0, surface), Arc::new(deck));
        view.objects.push(WorldObject {
            surface,
            ..ground(500 + u32::from(surface), [4, 4])
        });
    }
    let above = |surface, height| {
        let effect = PlacedEffect {
            surface,
            ..placed(spot(4.0), [4.5, 4.5], height)
        };
        let view = with(&view, [effect]);
        [501, 502].map(|deck| over(&view, deck))
    };
    assert_eq!(above(0, 10.0), [false, false]);
    assert_eq!(above(0, 60.0), [true, false]);
    assert_eq!(above(0, 110.0), [true, true]);
    assert_eq!(above(1, 10.0), [true, false]);
    assert_eq!(above(1, 80.0), [true, true]);
}

/// The field with a floor 96 above it on 3 × 3 tiles in the middle.
pub(super) fn house(projection: Projection) -> WorldView {
    let mut view = field(projection);
    let level = Level {
        heights: HeightField::empty(),
        elevation: 96,
    };
    view.levels.insert(1, Arc::new(level));
    let tiles = (3..6).flat_map(|y| (3..6).map(move |x| [x, y]));
    view.objects
        .extend((700..).zip(tiles).map(|(id, tile)| WorldObject {
            level: 1,
            ..ground(id, tile)
        }));
    view
}

#[test]
fn an_effect_belongs_to_its_level_and_a_cutaway_takes_it_along() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut view = house(projection);
        let on = |level, tile| PlacedEffect {
            level,
            ..placed(spot(4.0), tile, 0.0)
        };
        // The last tile of the floor above.
        assert!(!over(&with(&view, [on(0, [3.5, 3.5])]), 708));
        assert!(over(&with(&view, [on(1, [5.5, 5.5])]), 708));

        let shown = |view: &WorldView, effect| {
            let scene = scene(&with(view, [effect]));
            scene.particles().first().map(|one| one.color[3])
        };
        assert_eq!(shown(&view, on(1, [4.5, 4.5])), Some(255));
        view.cutaway = Some(Cutaway {
            tile: [4, 4],
            level: 0,
            opacity: 0.25,
        });
        assert_eq!(shown(&view, on(1, [4.5, 4.5])), Some(64));
        // Beside the floor too, as walls are, but not farther off.
        assert_eq!(shown(&view, on(1, [6.5, 4.5])), Some(64));
        assert_eq!(shown(&view, on(1, [7.5, 4.5])), Some(255));
        assert_eq!(shown(&view, on(0, [4.5, 4.5])), Some(255));
        if let Some(cutaway) = &mut view.cutaway {
            cutaway.opacity = 0.0;
        }
        assert_eq!(shown(&view, on(1, [4.5, 4.5])), None);

        // Part of a roof on the level itself.
        let mut view = field(projection);
        view.objects.push(WorldObject {
            overhead: true,
            ..person(900, [4, 4])
        });
        view.cutaway = Some(Cutaway {
            tile: [4, 4],
            level: 0,
            opacity: 0.0,
        });
        let roof = PlacedEffect {
            overhead: true,
            ..on(0, [4.5, 4.5])
        };
        assert_eq!(shown(&view, roof), None);
        assert_eq!(shown(&view, on(0, [4.5, 4.5])), Some(255));
    }
}

#[test]
fn particles_show_over_tiles_in_sight_only() {
    let mut view = field(ISOMETRIC);
    let row = [
        Visibility::Unseen,
        Visibility::Remembered,
        Visibility::Visible,
    ];
    let fog = FogField {
        origin: [3, 4],
        width: 3,
        height: 1,
        tiles: row.to_vec(),
    };
    let count = |view: &WorldView, x| {
        scene(&with(view, [placed(spot(4.0), [x, 4.5], 0.0)]))
            .particles()
            .len()
    };
    view.fog.insert(0, Arc::new(fog));
    assert_eq!([3.5, 4.5, 5.5].map(|x| count(&view, x)), [0, 0, 1]);
}

fn fountain(count: u32) -> EmitterSpec {
    EmitterSpec {
        from: EffectSource::Disc(1.0),
        out: [0.1, 1.0],
        rise: [40.0, 90.0],
        pull: 90.0,
        ground: Landing::Bounce(0.4),
        ..EmitterSpec::new(Births::Burst { count, after: 0 }, [20_000, 20_000], 3.0)
    }
}

#[test]
fn less_of_an_effect_is_a_part_of_all_of_it() {
    let mut view = with(&field(ISOMETRIC), [placed(fountain(500), [4.5, 4.5], 0.0)]);
    let all = scene(&view).particles().to_vec();
    assert_eq!(all.len(), 500);
    view.effect_style.amount = 0.3;
    let few = scene(&view).particles().to_vec();
    assert!((100..200).contains(&few.len()), "{}", few.len());
    assert!(few.iter().all(|one| all.contains(one)));
    view.effect_style.amount = 0.0;
    assert!(scene(&view).particles().is_empty());
}

#[test]
fn too_many_particles_get_fewer_and_never_an_error() {
    let view = field(ISOMETRIC);
    // Forty thousand are asked for; one important effect is far off.
    let many = || placed(fountain(4_000), [4.5, 4.5], 0.0);
    let important = PlacedEffect {
        importance: 1,
        seed: 7,
        ..placed(fountain(4_000), [1.5, 4.5], 0.0)
    };
    let alone = scene(&with(&view, [important.clone()]));
    let effects = (0..9).map(|_| many()).chain([important]);
    let all = scene(&with(&view, effects));
    assert!(all.particles().len() <= MAXIMUM_SCENE_PARTICLES);
    assert!(all.particles().len() > MAXIMUM_SCENE_PARTICLES * 9 / 10);
    let count = |one: &Particle| all.particles().iter().filter(|other| *other == one).count();
    assert!(
        alone
            .particles()
            .iter()
            .step_by(37)
            .all(|one| count(one) > 0)
    );

    // The last one is thin all over, not cut short.
    let last = || PlacedEffect {
        seed: 9,
        ..placed(fountain(4_000), [7.5, 7.5], 0.0)
    };
    let mut alone = with(&view, [last()]);
    alone.effect_style.amount = 768.0 / 4_000.0;
    let alone = scene(&alone);
    let all = scene(&with(&view, (0..8).map(|_| many()).chain([last()])));
    assert_eq!(all.particles().len(), 32_000 + alone.particles().len());
    let mut shown = alone.particles().iter();
    assert!(shown.all(|one| all.particles().contains(one)));

    // A scene without room for their samples does without them.
    let limits = SceneLimits {
        maximum_raster_samples: 150_000,
        ..SceneLimits::default()
    };
    let large = |importance, size| PlacedEffect {
        importance,
        ..placed(spot(size), [4.5, 4.5], 0.0)
    };
    let view = with(&view, [large(0, 200.0), large(1, 230.0), large(0, 9.0)]);
    let some = compile(&view, limits).unwrap();
    let mut halves: Vec<_> = some.particles().iter().map(|one| one.half[0]).collect();
    halves.sort_unstable();
    assert_eq!(halves, [9 * 4, 230 * 4]);
}

#[test]
fn still_effects_show_one_moment_and_fade() {
    let mut view = field(ISOMETRIC);
    view.effect_style.still = true;
    let fire = EmitterSpec {
        rise: [30.0, 60.0],
        ..EmitterSpec::new(
            Births::PerSecond {
                rate: 50.0,
                after: 0,
                lasts: None,
            },
            [500, 900],
            9.0,
        )
    };
    let at = |view: &WorldView, clock| {
        let view = WorldView {
            clock_millis: clock,
            ..view.clone()
        };
        scene(&view).particles().to_vec()
    };
    let lasting = with(&view, [placed(fire.clone(), [4.5, 4.5], 0.0)]);
    let first = at(&lasting, 0);
    assert!(first.len() > 10);
    assert_eq!(first, at(&lasting, 77_777));

    let ending = PlacedEffect {
        end_millis: Some(5_000),
        ..placed(fire, [4.5, 4.5], 0.0)
    };
    let ending = with(&view, [ending]);
    assert_eq!(at(&ending, 5_000), first);
    let half = at(&ending, 5_450);
    assert_eq!(half.len(), first.len());
    assert!(half.iter().zip(&first).all(|(half, full)| {
        half.center == full.center && half.color[3] == u8::midpoint(full.color[3], 1)
    }));
    assert!(at(&ending, 5_900).is_empty());

    // One that ends by itself fades over its length.
    let short = EmitterSpec::new(Births::Burst { count: 9, after: 0 }, [1_000, 1_000], 9.0);
    let short = with(&view, [placed(short, [4.5, 4.5], 0.0)]);
    let shown = [0, 500, 999, 1_000].map(|clock| at(&short, clock).first().map(|one| one.color[3]));
    assert_eq!(shown, [Some(255), Some(128), None, None]);
}

#[test]
fn an_effect_that_ends_before_its_first_birth_never_shows() {
    let shown = |start, end, after, still| {
        let births = Births::Burst { count: 5, after };
        let effect = PlacedEffect {
            start_millis: start,
            end_millis: Some(end),
            ..placed(
                EmitterSpec::new(births, [5_000, 5_000], 4.0),
                [4.5, 4.5],
                0.0,
            )
        };
        let mut view = with(&field(ISOMETRIC), [effect]);
        view.effect_style.still = still;
        scene(&view).particles().len()
    };
    for still in [false, true] {
        assert_eq!(shown(900, 800, 0, still), 0);
        assert_eq!(shown(900, 900, 0, still), 0);
        assert_eq!(shown(500, 600, 300, still), 0);
        assert_eq!(shown(500, 800, 300, still), 0);
        assert_eq!(shown(500, 801, 300, still), 5);
    }
}

#[test]
fn an_effect_starts_with_the_first_of_its_emitters() {
    let births = |after| Births::Burst { count: 1, after };
    let one = |after| EmitterSpec::new(births(after), [5_000, 5_000], 4.0);
    for emitters in [vec![one(0), one(600)], vec![one(600), one(0)]] {
        let spec = EffectSpec {
            emitters,
            still_millis: 0,
        };
        let effect = PlacedEffect {
            effect: Arc::new(Effect::new(&spec).unwrap()),
            end_millis: Some(300),
            ..placed(one(0), [4.5, 4.5], 0.0)
        };
        let view = with(&field(ISOMETRIC), [effect]);
        assert_eq!(scene(&view).particles().len(), 1);
    }
}

#[test]
fn less_keeps_the_first_of_every_burst() {
    let mut view = field(ISOMETRIC);
    let all = |view: &WorldView, seed| {
        let effect = PlacedEffect {
            seed,
            ..placed(fountain(3), [4.5, 4.5], 0.0)
        };
        scene(&with(view, [effect])).particles().to_vec()
    };
    for seed in 0..40 {
        view.effect_style.amount = 1.0;
        let most = all(&view, seed);
        view.effect_style.amount = 0.05;
        let few = all(&view, seed);
        assert!(!few.is_empty(), "{seed}");
        assert!(few.iter().all(|one| most.contains(one)));
        view.effect_style.amount = 0.0;
        assert!(all(&view, seed).is_empty());
    }
}

#[test]
fn lit_particles_take_the_light_of_their_tile() {
    let mut view = field(ISOMETRIC);
    view.lighting = Some(Lighting {
        ambient: [0.5, 0.25, 1.0],
        ..Lighting::default()
    });
    let color = |view: &WorldView, lit| {
        let emitter = EmitterSpec {
            lit,
            color: vec![(0.0, [200, 200, 100, 255])],
            ..spot(4.0)
        };
        let effect = placed(emitter, [4.5, 4.5], 0.0);
        let scene = scene(&with(view, [effect]));
        // Nothing is left of what was added to ask for the light.
        assert_eq!(scene.quads().len(), 81);
        scene.particles()[0].color
    };
    assert_eq!(color(&view, true), [100, 50, 100, 255]);
    assert_eq!(color(&view, false), [200, 200, 100, 255]);
    view.lights
        .insert(1, Light::new([4.5, 4.5], 3.0, [1.0, 0.0, 0.0]));
    let near = color(&view, true);
    assert!(near[0] > 150 && near[1] == 50, "{near:?}");
    let dark = AmbientField {
        origin: [3, 3],
        width: 3,
        height: 3,
        tiles: vec![[0; 3]; 9],
    };
    view.lights.clear();
    view.ambient.insert(0, Arc::new(dark));
    assert_eq!(color(&view, true), [0, 0, 0, 255]);
    view.lighting = None;
    assert_eq!(color(&view, true), [200, 200, 100, 255]);
}

/// The light on tops of walls is one of its own. Smoke there takes the one that
/// other art takes at that height, and neither changes the other.
#[test]
#[allow(
    clippy::cast_possible_truncation, // Small whole heights.
    clippy::float_cmp // The same bits.
)]
fn smoke_over_the_top_of_a_wall_is_lit_as_other_art() {
    let mut darker = 0;
    for height in [0.0, 24.0, 48.0, 90.0] {
        let lit = |wall_top| {
            let faces = vec![flat(height as f32, wall_top)];
            let mut view = slanted([5, 5], faces, [1.0; 3]);
            view.lighting.as_mut().unwrap().facing = true;
            let corners = [[5.0, 5.0], [5.99, 5.0], [5.99, 5.99], [5.0, 5.99]];
            let smoke = corners.map(|tile| {
                let emitter = EmitterSpec {
                    lit: true,
                    color: vec![(0.0, [200, 200, 200, 255])],
                    ..spot(4.0)
                };
                placed(emitter, tile, height)
            });
            let bare = shown(&scene(&view), 0);
            let scene = scene(&with(&view, smoke));
            assert_eq!(shown(&scene, 0), bare);
            let mut colors: Vec<_> = scene.particles().iter().map(|one| one.color).collect();
            colors.sort_unstable();
            (colors, bare)
        };
        let ((smoke, top), (beside, art)) = (lit(true), lit(false));
        assert_eq!(smoke, beside, "at {height}");
        let mut expected = art.map(|light| 200.0 * light);
        expected.sort_unstable_by(f32::total_cmp);
        for (color, expected) in smoke.iter().zip(expected) {
            let color = f32::from(color[0]);
            assert!((color - expected).abs() < 4.0, "{smoke:?} for {expected}");
        }
        darker += usize::from(art[0] + 0.1 < top[0]);
    }
    assert!(darker > 0, "no wall top differs from other art");
}

#[test]
fn lit_particles_need_no_object_to_be_dark() {
    let mut view = field(ISOMETRIC);
    view.objects.clear();
    view.lighting = Some(Lighting {
        ambient: [0.1; 3],
        ..Lighting::default()
    });
    let smoke = EmitterSpec {
        lit: true,
        ..spot(8.0)
    };
    let scene = scene(&with(&view, [placed(smoke, [4.5, 4.5], 0.0)]));
    assert_eq!(scene.particles()[0].color, [26, 26, 26, 255]);
    assert!(scene.quads().is_empty());
}

#[test]
fn pictures_come_from_the_effect_and_change_nothing_else() {
    let view = field(ISOMETRIC);
    let emitter = EmitterSpec {
        shape: EmitterShape::Art {
            name: "leaf".into(),
            frames: 2,
            millis: Some(100),
        },
        ..spot(16.0)
    };
    let frame = |x| TextureRect {
        x,
        y: 0,
        width: 16,
        height: 8,
    };
    let art = |frames: Vec<TextureRect>| {
        let art = EffectArt {
            texture: texture(9, 32, 8),
            frames,
        };
        PlacedEffect {
            art: Arc::new(BTreeMap::from([("leaf".into(), art)])),
            start_millis: 900,
            ..placed(emitter.clone(), [4.5, 4.5], 0.0)
        }
    };
    let seen = scene(&with(&view, [art(vec![frame(0), frame(16)])]));
    assert_eq!(seen.particles()[0].shape, ParticleShape::Art(frame(16)));
    assert_eq!(seen.particles()[0].half, [64, 32]);
    let texture = seen.particle_runs()[0].texture.unwrap();
    assert_eq!(texture.resource_id, ResourceId(9));
    assert_eq!(seen.quads(), scene(&view).quads());
    for frames in [vec![frame(0)], vec![frame(0), frame(17)]] {
        let bad = compile(&with(&view, [art(frames)]), SceneLimits::default());
        assert_eq!(bad, Err(Error::InvalidValue));
    }
}

#[test]
fn a_refused_effect_leaves_the_world_as_it_was() {
    let view = field(ISOMETRIC);
    let good = || placed(spot(4.0), [4.5, 4.5], 0.0);
    let at = |tile, height| PlacedEffect {
        place: EffectPoint { tile, height }.into(),
        ..good()
    };
    let bad = [
        at([f64::NAN, 0.0], 0.0),
        at([0.0, f64::INFINITY], 0.0),
        at([0.0; 2], -1.0),
        at([0.0; 2], f64::NAN),
        PlacedEffect { level: 1, ..good() },
        PlacedEffect {
            surface: 1,
            ..good()
        },
    ];
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let update = || WorldUpdate {
        effects: BTreeMap::from([(1, Some(Arc::new(good())))]),
        ..WorldUpdate::default()
    };
    world.frame(update(), view.camera, 0).unwrap();
    let before = world.view();
    for effect in bad {
        let update = WorldUpdate {
            effects: BTreeMap::from([(2, Some(Arc::new(effect)))]),
            ..WorldUpdate::default()
        };
        let refused = world.frame(update, view.camera, 0);
        assert_eq!(refused, Err(UpdateError::World(Error::InvalidValue)));
    }
    for amount in [-0.1, 1.1, f64::NAN] {
        let update = WorldUpdate {
            effect_style: Some(EffectStyle {
                amount,
                still: false,
            }),
            ..WorldUpdate::default()
        };
        assert!(world.frame(update, view.camera, 0).is_err());
    }
    let one = Arc::new(good());
    let many = 0..=u32::try_from(MAXIMUM_WORLD_EFFECTS).unwrap();
    let update = WorldUpdate {
        effects: many.map(|id| (id, Some(Arc::clone(&one)))).collect(),
        ..WorldUpdate::default()
    };
    let refused = world.frame(update, view.camera, 0);
    let limit = Error::Scene(tilewright_scene::Error::LimitExceeded);
    assert_eq!(refused, Err(UpdateError::World(limit)));
    assert_eq!(world.view(), before);
}

pub(super) struct Random(pub(super) u64);

impl Random {
    pub(super) fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        u32::try_from((value ^ (value >> 31)) % u64::from(sides)).unwrap()
    }

    pub(super) fn part(&mut self) -> f64 {
        f64::from(self.roll(1_000)) / 1_000.0
    }

    pub(super) fn step(&mut self) -> EffectMove {
        EffectMove {
            tile: [0, 1].map(|_| self.part() * 9.0),
            height: (self.roll(2) == 0).then(|| self.part() * 60.0),
            level: (self.roll(4) == 0).then(|| i16::try_from(self.roll(2)).unwrap()),
            sub_layer: (self.roll(4) == 0).then_some(2),
            jump: self.roll(4) == 0,
            ..EffectMove::default()
        }
    }

    fn emitter(&mut self) -> EmitterSpec {
        let life = 100 + self.roll(2_000);
        let births = if self.roll(2) == 0 {
            Births::Burst {
                count: 1 + self.roll(40),
                after: self.roll(300),
            }
        } else {
            Births::PerSecond {
                rate: 1.0 + self.part() * 60.0,
                after: self.roll(300),
                lasts: (self.roll(2) == 0).then_some(500),
            }
        };
        let least = -self.part() * 2.0;
        EmitterSpec {
            from: match self.roll(5) {
                0 => EffectSource::Point,
                1 => EffectSource::Disc(self.part()),
                2 => EffectSource::Ring(self.part()),
                3 => EffectSource::Line([self.part() * 2.0, -self.part(), 40.0]),
                _ => EffectSource::Between,
            },
            height: self.part() * 60.0,
            out: [least, least + self.part() * 4.0],
            rise: [-self.part() * 250.0, self.part() * 90.0],
            pull: self.part() * 100.0,
            drag: self.part() * 3.0,
            sway: Sway {
                tiles: self.part(),
                per_second: self.part() * 2.0,
            },
            spin: [-self.part(), self.part()],
            ground: [Landing::End, Landing::Stay, Landing::Bounce(0.9)][self.roll(3) as usize],
            shape: match self.roll(4) {
                0 => EmitterShape::Spot,
                1 => EmitterShape::Ring,
                2 => EmitterShape::Streak { long: 4.0 },
                _ => EmitterShape::Flake,
            },
            shine: vec![(0.0, self.part())],
            lit: self.roll(2) == 0,
            flat: self.roll(4) == 0,
            carried: self.roll(2) == 0,
            ..EmitterSpec::new(births, [life / 2, life], 1.0 + self.part() * 40.0)
        }
    }

    pub(super) fn effect(&mut self) -> PlacedEffect {
        let emitters = (0..=self.roll(3)).map(|_| self.emitter()).collect();
        let spec = EffectSpec {
            emitters,
            still_millis: self.roll(900),
        };
        let mut point = || EffectPoint {
            tile: [self.part() * 11.0 - 1.0, self.part() * 11.0 - 1.0],
            height: self.part() * 50.0,
        };
        let (at, to) = (point(), point());
        let mut effect = PlacedEffect::new(Arc::new(Effect::new(&spec).unwrap()), at);
        effect.place.to = (self.roll(2) == 0).then_some(to);
        effect.level = i16::from(self.roll(4) == 0);
        effect.surface = u16::from(effect.level == 0 && self.roll(4) == 0);
        effect.overhead = self.roll(4) == 0;
        effect.layer_rank = u16::try_from(self.roll(5)).unwrap();
        effect.start_millis = u64::from(self.roll(3_000));
        effect.end_millis = (self.roll(2) == 0).then(|| u64::from(self.roll(4_000)));
        effect.seed = u64::from(self.roll(100));
        effect.importance = u8::try_from(self.roll(3)).unwrap();
        effect.over = effect.seed < 25;
        effect
    }
}

#[test]
fn every_particle_is_within_the_reach_it_is_left_out_by() {
    let mut random = Random(11);
    // A view so large that only the reach could leave anything out, and one
    // so small that it does.
    for _ in 0..300 {
        let mut view = field(ISOMETRIC);
        view.clock_millis = u64::from(random.roll(4_000));
        let effect = random.effect();
        let effect = PlacedEffect {
            level: 0,
            surface: 0,
            ..effect
        };
        view.camera.center = effect.place.at.tile;
        let wide = scene(&with(&view, [effect.clone()]));
        // Move it off by whole pixels, 100 to a side.
        let tiles = [[4.0, 4.0], [-4.0, -4.0], [4.0, -4.0], [-4.0, 4.0]];
        let away = tiles[random.roll(4) as usize];
        view.camera.center = [0, 1].map(|axis| effect.place.at.tile[axis] + away[axis]);
        view.camera.width = 200;
        view.camera.height = 100;
        let near = scene(&with(&view, [effect]));
        let [x, y] = away;
        #[allow(clippy::cast_possible_truncation)]
        let shift = [(x - y) * 24.0 + 220.0, (x + y) * 12.0 + 190.0].map(|by| by as i32 * 8);
        let expected = wide.particles().iter().filter(|one| {
            let center = [0, 1].map(|axis| one.center[axis] - shift[axis]);
            let moved = Particle { center, ..**one };
            let [from, to] = moved.pixel_bounds(200, 100);
            from[0] < to[0] && from[1] < to[1]
        });
        // The wide view may itself leave out what the near one shows.
        assert!(near.particles().len() >= expected.count());
    }
}

#[test]
fn what_is_thrown_down_may_bounce_into_the_view() {
    // Its place is 60 below the lower edge.
    let ball = EmitterSpec {
        height: 10.0,
        rise: [-250.0; 2],
        pull: 120.0,
        ground: Landing::Bounce(0.9),
        ..spot(4.0)
    };
    let mut view = with(&field(ISOMETRIC), [placed(ball, [17.0, 17.0], 0.0)]);
    view.clock_millis = 1_700;
    assert_eq!(scene(&view).particles().len(), 1);
}

/// Somebody, or something over several tiles, high enough to reach the floors.
fn random_art(random: &mut Random, id: u32) -> WorldObject {
    let tile = [0, 1].map(|_| i64::from(random.roll(9)));
    let footprint = [0, 1].map(|_| u16::try_from(1 + random.roll(3)).unwrap());
    if random.roll(2) == 0 {
        return person(id, tile);
    }
    let art = texture(5, 30 + random.roll(4) * 40, 40 + random.roll(3) * 40);
    WorldObject {
        footprint,
        underfoot: random.roll(4) == 0,
        double_draw: random.roll(6) == 0,
        show_through: if random.roll(6) == 0 { 0.4 } else { 0.0 },
        ..WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, art)
    }
}

/// Every kind of view the order knows, with random effects.
pub(super) fn random_view(random: &mut Random, projection: Projection) -> WorldView {
    let mut view = bridge(projection);
    let upper = house(projection);
    view.levels = upper.levels;
    let floors = upper.objects.into_iter().filter(|object| object.level == 1);
    view.objects.extend(floors);
    view.stretch = Stretch {
        rule: CornerRule::Max,
        cliff_threshold: Some(12),
        linked_corners: true,
        ..Stretch::default()
    };
    let heights = (0..81).map(|_| Some(i32::try_from(random.roll(4) * 8).unwrap()));
    view.heights = HeightField {
        origin: [0, 0],
        width: 9,
        height: 9,
        heights: heights.collect(),
    };
    for id in 0..8 {
        view.objects.push(random_art(random, 900 + id));
    }
    view.cut_at_floors = random.roll(4) > 0;
    view.effects = (0..12).map(|id| (id, Arc::new(random.effect()))).collect();
    view.objects.sort_by_key(|object| object.semantic_id);
    view
}

#[test]
#[allow(clippy::too_many_lines)] // One kind of change after another.
pub(super) fn a_kept_world_with_effects_is_a_fresh_one_bit_for_bit() {
    for (seed, projection) in [(1, ISOMETRIC), (2, TOP_DOWN)] {
        let mut random = Random(seed);
        let view = random_view(&mut random, projection);
        let mut camera = view.camera;
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        let mut update = WorldUpdate {
            heights: Some(view.heights),
            stretch: Some(view.stretch),
            cut_at_floors: Some(view.cut_at_floors),
            ground_layer_ranks: Some(view.ground_layer_ranks),
            levels: view
                .levels
                .into_iter()
                .map(|(id, one)| (id, Some(one)))
                .collect(),
            surfaces: view
                .surfaces
                .into_iter()
                .map(|(id, one)| (id, Some(one)))
                .collect(),
            effects: view
                .effects
                .into_iter()
                .map(|(id, one)| (id, Some(one)))
                .collect(),
            ..WorldUpdate::default()
        };
        for object in view.objects {
            update.put(object);
        }
        let mut particles = 0;
        for step in 0..150 {
            let clock = u64::from(random.roll(5_000));
            if random.roll(8) == 0 {
                // One that is refused leaves no trace, nor do its moves.
                let mut refused = update.clone();
                refused.effect_moves.insert(random.roll(12), random.step());
                refused.effects.insert(
                    99,
                    Some(Arc::new(PlacedEffect {
                        level: 9,
                        ..random.effect()
                    })),
                );
                let before = world.view();
                assert!(world.frame(refused, camera, clock).is_err());
                assert_eq!(world.view(), before);
            }
            let kept = world.frame(update, camera, clock).unwrap();
            assert_eq!(kept, scene(&world.view()), "{projection:?}, step {step}");
            particles += kept.particles().len();
            update = WorldUpdate::default();
            for _ in 0..random.roll(6) {
                // Some are not there.
                update.effect_moves.insert(random.roll(14), random.step());
            }
            if random.roll(6) == 0 {
                update.effect_ends.insert(random.roll(14), clock);
            }
            match random.roll(8) {
                0 | 1 => {
                    let effect = random.effect();
                    let change = (random.roll(3) > 0).then(|| Arc::new(effect));
                    update.effects.insert(random.roll(12), change);
                }
                2 => camera.center = [0, 1].map(|_| random.part() * 9.0),
                3 => {
                    let id = 900 + random.roll(8);
                    update.put(random_art(&mut random, id));
                    if random.roll(4) == 0 {
                        update.cut_at_floors = Some(random.roll(2) == 0);
                    }
                }
                4 => {
                    update.cutaway = Some((random.roll(3) > 0).then_some(Cutaway {
                        tile: [4, 4],
                        level: 0,
                        opacity: 0.5,
                    }));
                }
                5 => {
                    let lighting = Lighting {
                        ambient: [0.5, 0.4, 0.6],
                        ..Lighting::default()
                    };
                    update.lighting = Some((random.roll(3) > 0).then_some(lighting));
                    let light = Light::new([3.5, 4.5], 4.0, [1.0, 0.8, 0.4]);
                    update.lights.insert(1, Some(light));
                }
                6 => {
                    update.effect_style = Some(EffectStyle {
                        amount: random.part().max(0.3),
                        still: random.roll(4) == 0,
                    });
                }
                _ => {
                    let tiles = (0..81).map(|_| {
                        if random.roll(4) == 0 {
                            Visibility::Remembered
                        } else {
                            Visibility::Visible
                        }
                    });
                    let fog = FogField {
                        origin: [0, 0],
                        width: 9,
                        height: 9,
                        tiles: tiles.collect(),
                    };
                    let fog = (random.roll(3) > 0).then(|| Arc::new(fog));
                    update.fog.insert(0, fog);
                }
            }
        }
        assert!(particles > 2_500, "{particles}");
    }
}

#[test]
fn neither_the_view_nor_a_picture_changes_who_stops_a_wide_particle() {
    let pool = |view: &WorldView, size, ahead| {
        let pool = PlacedEffect {
            layer_rank: 0,
            ..placed(spot(size), [4.5, 4.5], 0.0)
        };
        over(&with(view, [pool]), ground_id(ahead))
    };
    // Somebody it touches, first in view and then just past its edge.
    let mut view = field(ISOMETRIC);
    view.objects.push(person(900, [3, 5]));
    view.camera.width = 240;
    view.camera.height = 200;
    let mut shown = Vec::new();
    for step in [43.0, 44.0] {
        view.camera.center = [4.5 + step / 24.0, 4.5 - step / 24.0];
        let scene = scene(&view);
        shown.push(scene.quads().iter().any(|quad| quad.semantic_id.0 == 900));
        assert!(!pool(&view, 128.0, [5, 5]), "{step}");
    }
    assert_eq!(shown, [true, false]);

    // Somebody whose wider picture touches it.
    let mut view = field(ISOMETRIC);
    let pictures = [texture(2, 30, 46), texture(3, 60, 46)];
    view.objects.push(WorldObject {
        animation: Animation::uniform(pictures, 200, 0),
        ..person(900, [6, 3])
    });
    for clock in [1_000, 1_200] {
        view.clock_millis = clock;
        assert!(!pool(&view, 110.0, [5, 6]), "{clock}");
    }
}

#[test]
fn somebody_unseen_in_the_fog_stops_no_particle() {
    let mut view = field(ISOMETRIC);
    view.objects.push(person(900, [5, 5]));
    let wide = with(&view, [placed(spot(128.0), [4.7, 4.7], 0.0)]);
    assert!(!over(&wide, ground_id([6, 6])));
    let fog = FogField {
        origin: [0, 0],
        width: 9,
        height: 9,
        tiles: (0..81)
            .map(|at| match at {
                50 => Visibility::Unseen,
                _ => Visibility::Visible,
            })
            .collect(),
    };
    let mut wide = wide;
    wide.fog.insert(0, Arc::new(fog));
    assert!(over(&wide, ground_id([6, 6])));
}

#[test]
fn only_higher_ground_ends_smoke() {
    let deck = |x: i64, width: u32, heights: [i32; 2]| {
        let row = (0..width).map(move |at| heights[usize::from(at * 2 >= width)]);
        let deck = HeightField {
            origin: [x, 0],
            width,
            height: 9,
            heights: (0..9).flat_map(|_| row.clone()).map(Some).collect(),
        };
        let tiles = (0..9).flat_map(move |y| (0..i64::from(width)).map(move |at| [x + at, y]));
        let tiles = (500..).zip(tiles).map(|(id, tile)| WorldObject {
            surface: 1,
            ..ground(id, tile)
        });
        (Arc::new(deck), tiles.collect::<Vec<_>>())
    };
    for projection in [ISOMETRIC, TOP_DOWN] {
        let hill = |height| HeightField {
            origin: [0, 0],
            width: 9,
            height: 9,
            heights: (0..81)
                .map(|at| Some(if at % 9 >= 6 { height } else { 0 }))
                .collect(),
        };
        let add = |view: &mut WorldView, (deck, tiles)| {
            view.surfaces.insert((0, 1), deck);
            view.objects.extend::<Vec<_>>(tiles);
        };
        let mut above_hill = house(projection);
        above_hill.heights = hill(120);
        let mut above_roof = house(projection);
        add(&mut above_roof, deck(6, 3, [120, 120]));
        let mut step = field(projection);
        add(&mut step, deck(4, 4, [40, 80]));
        let mut beside_hill = field(projection);
        beside_hill.heights = hill(60);
        add(&mut beside_hill, deck(4, 2, [30, 30]));
        // It drifts a tile a second over the higher ground from x 6 on.
        let smoke = EmitterSpec {
            height: 4.0,
            rise: [40.0; 2],
            out: [1.0; 2],
            aim: Some(Aim {
                toward: [1.0, 0.0],
                spread: 0.0,
            }),
            ..spot(8.0)
        };
        for (name, mut view, (level, surface)) in [
            ("a hill below", above_hill, (1, 0)),
            ("a roof below", above_roof, (1, 0)),
            ("its own step", step, (0, 1)),
            ("a hill beside", beside_hill, (0, 1)),
        ] {
            view.stretch = Stretch {
                rule: CornerRule::Max,
                cliff_threshold: Some(12),
                ..Stretch::default()
            };
            let smoke = PlacedEffect {
                level,
                surface,
                ..placed(smoke.clone(), [5.5, 4.5], 0.0)
            };
            // Another effect on the ground must not change it.
            let view = with(&view, [smoke, placed(spot(8.0), [1.5, 1.5], 0.0)]);
            for clock_millis in (0..=2_000).step_by(100) {
                let view = WorldView {
                    clock_millis,
                    ..view.clone()
                };
                let count = scene(&view).particles().len();
                assert_eq!(count, 2, "{projection:?} {name} {clock_millis}");
            }
        }
    }
}

#[test]
fn from_above_who_flies_over_a_deck_lifts_no_fire_from_under_it() {
    let mut view = bridge(TOP_DOWN);
    view.objects.push(WorldObject {
        z: 60,
        ..person(900, [4, 4])
    });
    let fire = PlacedEffect {
        layer_rank: 5,
        ..placed(spot(20.0), [4.5, 4.5], 6.0)
    };
    let view = with(&view, [fire]);
    assert!(!over(&view, deck_id([4, 4])) && !over(&view, 900));
}

#[test]
fn a_particle_is_behind_wide_art_on_one_tile_far_aside() {
    // Its front tile is five half tiles aside, its art reaches 128 px.
    for tile in [[7, 2], [2, 7]] {
        let mut view = field(ISOMETRIC);
        let tree = texture(3, 256, 200);
        let tree = WorldObject::new(SemanticId(900), tile, 3, Anchor::Standing, tree);
        view.objects.push(tree);
        let view = with(&view, [placed(spot(64.0), [4.5, 4.5], 0.0)]);
        assert!(!over(&view, 900), "{tile:?}");
    }
}

fn in_front(effect: PlacedEffect) -> PlacedEffect {
    PlacedEffect {
        over: true,
        ..effect
    }
}

/// How many quads draw before each run of particles, and how many there are.
fn runs(view: &WorldView) -> (Vec<usize>, usize) {
    let scene = scene(view);
    let before = scene.particle_runs().iter().map(|run| run.quads).collect();
    (before, scene.quads().len())
}

/// Every kind of thing that can cover a particle, in the way of one that lies
/// low on the ground of tile 4, 4 under the lowest rank.
#[test]
fn an_effect_over_everything_is_covered_by_nothing() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut views = vec![(bridge(projection), 0), (house(projection), 0)];
        let [mut people, mut on_deck] = [field(projection), bridge(projection)];
        for (id, tile) in (900..).zip([[4, 4], [5, 5], [4, 6]]) {
            for (view, surface) in [(&mut people, 0), (&mut on_deck, 1)] {
                view.objects.push(WorldObject {
                    layer_rank: 9,
                    surface,
                    ..person(id, tile)
                });
            }
        }
        // Copies of what shows through draw after the whole world.
        let mut ghosts = people.clone();
        for ghost in &mut ghosts.objects {
            if ghost.anchor == Anchor::Standing {
                ghost.show_through = 0.4;
            }
        }
        views.extend([(people, 0), (on_deck, 1), (ghosts, 0)]);
        if projection == ISOMETRIC {
            let mut hills = field(projection);
            hills.heights = HeightField {
                origin: [0, 5],
                width: 9,
                height: 4,
                heights: vec![Some(40); 36],
            };
            views.push((hills, 0));
        }
        for (index, (view, surface)) in views.iter().enumerate() {
            for (flat, moved) in [(false, false), (true, false), (false, true)] {
                let emitter = EmitterSpec { flat, ..spot(6.0) };
                let mut low = PlacedEffect {
                    layer_rank: 0,
                    surface: *surface,
                    ..placed(emitter, [4.4, 4.4], 1.0)
                };
                if moved {
                    // What it left behind stays there.
                    let away = EffectMove {
                        tile: [4.4, 2.4],
                        ..EffectMove::default()
                    };
                    low.go(&away, 500, Some(500));
                }
                let (between, all) = runs(&with(view, [low.clone()]));
                assert!(between[0] < all, "{projection:?} {index} covers nothing");
                let (front, all) = runs(&with(view, [in_front(low)]));
                assert_eq!(front, [all], "{projection:?} {index} {flat} {moved}");
            }
        }
    }
}

/// Copies that show through count on after all draws, here up to 66,000.
#[test]
fn an_effect_over_everything_is_in_front_of_a_very_full_world() {
    let mut view = field(ISOMETRIC);
    let crowd = (900..).zip((0..9).cycle()).take(33_000);
    view.objects.extend(crowd.map(|(id, x)| WorldObject {
        show_through: 0.4,
        ..person(id, [x, 4])
    }));
    let rain = in_front(placed(spot(6.0), [4.4, 4.4], 1.0));
    let scene = compile(&with(&view, [rain]), SceneLimits::default()).unwrap();
    let last = scene.quads().last().unwrap().painter_order;
    assert!(last > 1 << 16, "{last}");
    assert_eq!(scene.particle_runs()[0].quads, scene.quads().len());
}

/// No deck, floor or bank ends what is over everything.
#[test]
fn an_effect_over_everything_goes_through_decks_and_floors() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        for (view, height) in [(bridge(projection), 80.0), (house(projection), 120.0)] {
            let smoke = EmitterSpec {
                rise: [height; 2],
                ..spot(4.0)
            };
            let smoke = placed(smoke, [4.5, 4.5], 0.0);
            let count = |effect| scene(&with(&view, [effect])).particles().len();
            assert_eq!([count(smoke.clone()), count(in_front(smoke))], [0, 1]);
        }
    }
}

#[test]
fn effects_over_everything_go_by_rank_and_then_from_the_back() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let mut view = field(projection);
        view.objects.push(person(900, [4, 4]));
        let one = |size, (layer_rank, sub_layer), y| {
            in_front(PlacedEffect {
                layer_rank,
                sub_layer,
                ..placed(spot(size), [4.5, y], 6.0)
            })
        };
        // The rank goes before the place, unlike between things.
        let effects = [
            one(1.0, (5, 0), 1.5),
            one(2.0, (2, 4), 2.5),
            one(3.0, (2, -4), 6.5),
            one(4.0, (2, 4), 1.5),
            one(5.0, (2, 4), 2.4),
            one(6.0, (2, 4), 2.4),
        ];
        assert_eq!(sizes(&with(&view, effects.clone())), [3, 4, 5, 6, 2, 1]);
        // What lies on the ground is under all that stands, whatever the ranks.
        let pool = EmitterSpec {
            flat: true,
            ..spot(9.0)
        };
        let pool = |rank| {
            in_front(PlacedEffect {
                layer_rank: rank,
                ..placed(pool.clone(), [4.5, 6.5], 0.0)
            })
        };
        let all = effects.clone().into_iter().chain([pool(9)]);
        assert_eq!(sizes(&with(&view, all)), [9, 3, 4, 5, 6, 2, 1]);
        // Those between things are under both, on any tile and of any rank.
        let mut plain = one(7.0, (9, 0), 8.5);
        plain.over = false;
        let all = effects.into_iter().chain([pool(0), plain]);
        assert_eq!(sizes(&with(&view, all)), [7, 9, 3, 4, 5, 6, 2, 1]);
    }
}

#[test]
fn effects_over_everything_are_one_run_and_look_for_no_places() {
    let mut view = field(ISOMETRIC);
    for (id, x) in (900..).zip(0..9) {
        view.objects.push(person(id, [x, 4]));
        view.objects.push(person(id + 20, [x, 6]));
    }
    let snow = |tile| {
        let flakes = EmitterSpec {
            from: EffectSource::Disc(3.0),
            ..fountain(80)
        };
        placed(flakes, tile, 90.0)
    };
    let places = [[2.5, 4.5], [4.5, 4.5], [6.5, 5.5]];
    let between = with(&view, places.map(snow));
    let over = with(&view, places.map(|tile| in_front(snow(tile))));
    let count = |view: &WorldView| {
        let before = SEARCHES.get();
        let scene = compile(view, SceneLimits::default()).unwrap();
        (scene.particle_runs().len(), SEARCHES.get() - before)
    };
    let (many, searches) = count(&between);
    assert!(many > 20, "{many}");
    assert_eq!((searches, count(&over)), (1, (1, 0)));

    // Pictures cost a run for each change of texture, and shapes join them.
    let art = |id, rank| {
        let leaf = EmitterSpec {
            shape: EmitterShape::Art {
                name: "leaf".into(),
                frames: 1,
                millis: None,
            },
            ..fountain(5)
        };
        let frames = vec![TextureRect {
            x: 0,
            y: 0,
            width: 8,
            height: 8,
        }];
        let texture = texture(id, 8, 8);
        in_front(PlacedEffect {
            layer_rank: rank,
            art: Arc::new(BTreeMap::from([(
                "leaf".into(),
                EffectArt { texture, frames },
            )])),
            ..placed(leaf, [4.5, 4.5], 9.0)
        })
    };
    let some = [art(8, 1), art(9, 2), in_front(snow([4.5; 2])), art(8, 1)];
    assert_eq!(count(&with(&view, some)), (2, 0));
}

/// Fog, light, a cutaway, the limits and the style do not ask where a particle
/// is drawn, and those between things do not notice the others.
#[test]
fn an_effect_over_everything_only_draws_elsewhere() {
    let key = |one: &Particle| (one.center, one.half, one.turn, one.color, one.shine);
    let sorted = |scene: &SceneBundle| {
        let mut all: Vec<_> = scene.particles().iter().map(key).collect();
        all.sort_unstable();
        all
    };
    let mut particles = 0;
    for seed in 0..60 {
        let mut random = Random(seed * 7_777);
        let projection = [ISOMETRIC, TOP_DOWN][random.roll(2) as usize];
        let mut view = random_view(&mut random, projection);
        // Decks and floors end those between things.
        view.objects
            .retain(|object| object.level == 0 && object.surface == 0);
        view.surfaces.clear();
        view.clock_millis = u64::from(random.roll(4_000));
        view.effect_style = EffectStyle {
            amount: 0.3 + random.part() * 0.7,
            still: random.roll(4) == 0,
        };
        view.lighting = Some(Lighting {
            ambient: [0.5, 0.4, 0.6],
            ..Lighting::default()
        });
        view.lights
            .insert(1, Light::new([3.5, 4.5], 4.0, [1.0, 0.8, 0.4]));
        if random.roll(2) == 0 {
            view.cutaway = Some(Cutaway {
                tile: [4, 4],
                level: 0,
                opacity: 0.5,
            });
        }
        let sight = |random: &mut Random| match random.roll(4) {
            0 => Visibility::Remembered,
            _ => Visibility::Visible,
        };
        let tiles = (0..81).map(|_| sight(&mut random)).collect();
        let fog = FogField {
            origin: [0, 0],
            width: 9,
            height: 9,
            tiles,
        };
        view.fog.insert(0, Arc::new(fog));
        for effect in view.effects.values_mut() {
            Arc::make_mut(effect).surface = 0;
        }
        let every = |over| {
            let mut view = view.clone();
            for effect in view.effects.values_mut() {
                Arc::make_mut(effect).over = over;
            }
            scene(&view)
        };
        let (between, front) = (every(false), every(true));
        assert_eq!(sorted(&between), sorted(&front), "seed {seed}");
        assert_eq!(between.quads(), front.quads());
        particles += front.particles().len();

        // With some of each, those between things are where they are alone.
        let mut alone = view.clone();
        alone.effects.retain(|_, effect| !effect.over);
        let (alone, both) = (scene(&alone), scene(&view));
        let front = both.quads().len();
        let ahead = |scene: &SceneBundle| {
            let mut at = 0;
            let mut list = Vec::new();
            for run in scene.particle_runs().iter().filter(|run| run.quads < front) {
                let own = &scene.particles()[at..at + run.count];
                list.push((run.quads, own.iter().map(key).collect::<Vec<_>>()));
                at += run.count;
            }
            list
        };
        assert_eq!(ahead(&alone), ahead(&both), "seed {seed}");
    }
    assert!(particles > 2_000, "{particles}");
}

#[test]
fn an_effect_over_everything_takes_its_part_of_what_there_is_room_for() {
    let view = field(ISOMETRIC);
    let one = |importance, size| PlacedEffect {
        importance,
        ..placed(spot(size), [4.5, 4.5], 0.0)
    };
    let limits = SceneLimits {
        maximum_raster_samples: 150_000,
        ..SceneLimits::default()
    };
    let shown = |effects: [PlacedEffect; 2]| {
        let scene = compile(&with(&view, effects), limits).unwrap();
        scene
            .particles()
            .iter()
            .map(|one| one.half[0] / 4)
            .collect()
    };
    let [front, back]: [Vec<u16>; 2] = [
        shown([in_front(one(0, 200.0)), one(1, 230.0)]),
        shown([in_front(one(1, 200.0)), one(0, 230.0)]),
    ];
    assert_eq!((front, back), (vec![230], vec![200]));

    // Chance thins the last one that shows, and may leave more than fit.
    let mut full = 0;
    for seed in 0..4 {
        let rain = PlacedEffect {
            seed,
            ..in_front(placed(fountain(4_000), [4.5, 4.5], 0.0))
        };
        let all = with(&view, (0..10).map(|_| rain.clone()));
        let all = compile(&all, SceneLimits::default()).unwrap();
        let count = all.particles().len();
        assert!(count <= MAXIMUM_SCENE_PARTICLES && count > MAXIMUM_SCENE_PARTICLES * 9 / 10);
        assert_eq!(all.particle_runs().len(), 1);
        full += usize::from(count == MAXIMUM_SCENE_PARTICLES);
    }
    assert!(full > 0);
}
