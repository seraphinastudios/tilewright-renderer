// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Effects that move: [`WorldUpdate::effect_moves`](super::WorldUpdate).
use super::{
    AmbientField, Births, Camera, CornerRule, EffectMove, EffectPlace, EffectPoint, EffectSource,
    EffectSpec, EmitterSpec, FogField, HeightField, Level, Lighting, PlacedEffect, Projection,
    RetainedWorld, Stretch, Visibility, WorldUpdate, compile,
    effects::{Effect, EffectMoment},
    effects_placed_tests::{Random, bridge, field, house, over, person, placed, scene, spot, with},
};
use std::sync::Arc;
use tilewright_scene::{SceneBundle, SceneLimits, SemanticId};

const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 48,
    tile_height: 24,
};

/// Flames that stay where they are born, and never land.
fn flames(rate: f64, life: u32) -> EmitterSpec {
    let births = Births::PerSecond {
        rate,
        after: 0,
        lasts: None,
    };
    EmitterSpec::new(births, [life, life], 4.0)
}

fn to(tile: [f64; 2]) -> EffectMove {
    EffectMove {
        tile,
        ..EffectMove::default()
    }
}

fn world_of(view: super::WorldView) -> RetainedWorld {
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let update = WorldUpdate {
        heights: Some(view.heights),
        stretch: Some(view.stretch),
        levels: (view.levels.into_iter())
            .map(|(id, level)| (id, Some(level)))
            .collect(),
        objects: (view.objects.into_iter())
            .map(|object| (object.semantic_id, Some(object)))
            .collect(),
        ..WorldUpdate::default()
    };
    world.frame(update, view.camera, 0).unwrap();
    world
}

/// The middles of all particles, sorted, in 1/8 pixels.
fn centers(scene: &SceneBundle) -> Vec<[i32; 2]> {
    let mut centers: Vec<_> = scene.particles().iter().map(|one| one.center).collect();
    centers.sort_unstable();
    centers
}

fn placing(id: u32, effect: PlacedEffect) -> WorldUpdate {
    WorldUpdate {
        effects: [(id, Some(Arc::new(effect)))].into(),
        ..WorldUpdate::default()
    }
}

fn moving(id: u32, step: EffectMove) -> WorldUpdate {
    WorldUpdate {
        effect_moves: [(id, step)].into(),
        ..WorldUpdate::default()
    }
}

/// Where the test itself saw the effect, frame by frame.
struct Seen {
    clock: u64,
    at: EffectPlace,
    level: i16,
    /// It did not come here from the last frame's place.
    jumped: bool,
}

/// The ground of the test: a slope along both axes, and a level 96 above.
fn slope([x, y]: [f64; 2], level: i16) -> f64 {
    if level == 1 {
        96.0
    } else {
        8.0 * (x - 0.5) + 4.0 * (y - 0.5)
    }
}

/// Where a flame born at a clock must be, with heights from 0 of the world.
fn birthplace(seen: &[Seen], clock: u64) -> EffectPlace {
    let above = |at: EffectPlace, level| {
        let lift = |point: EffectPoint| EffectPoint {
            height: point.height + slope(at.at.tile, level),
            ..point
        };
        EffectPlace {
            at: lift(at.at),
            to: at.to.map(lift),
        }
    };
    let last = seen.iter().rposition(|one| one.clock <= clock);
    let last = last.unwrap_or(0);
    let (one, next) = (&seen[last], seen.get(last + 1));
    let Some(next) = next.filter(|next| !next.jumped && clock > one.clock) else {
        return above(one.at, one.level);
    };
    #[allow(clippy::cast_precision_loss)]
    let part = (clock - one.clock) as f64 / (next.clock - one.clock) as f64;
    let mix = |a: f64, b: f64| a * (1.0 - part) + b * part;
    let point = |a: EffectPoint, b: EffectPoint| EffectPoint {
        tile: [mix(a.tile[0], b.tile[0]), mix(a.tile[1], b.tile[1])],
        height: mix(a.height, b.height),
    };
    let ends = one.at.to.zip(next.at.to);
    let at = EffectPlace {
        at: point(one.at.at, next.at.at),
        to: ends.map(|(a, b)| point(a, b)),
    };
    above(at, one.level)
}

/// Compares with a list of all places that the test keeps itself, over slopes
/// and levels, with frames that share a clock and frames that come late.
#[test]
#[allow(clippy::too_many_lines)] // The world, the places and one frame after another.
fn flames_are_where_the_effect_was_when_they_were_born() {
    let mut view = field(ISOMETRIC);
    view.heights = HeightField {
        origin: [0, 0],
        width: 12,
        height: 12,
        heights: (0..144).map(|at| Some(at % 12 * 8 + at / 12 * 4)).collect(),
    };
    view.stretch = Stretch {
        rule: CornerRule::Mean,
        ..Stretch::default()
    };
    view.levels.insert(
        1,
        Arc::new(Level {
            heights: HeightField::empty(),
            elevation: 96,
        }),
    );
    view.camera = Camera {
        width: 1_600,
        height: 1_600,
        ..view.camera
    };
    let emitters = [
        flames(400.0, 300),
        EmitterSpec {
            from: EffectSource::Between,
            rise: [30.0, 50.0],
            height: 5.0,
            ..flames(200.0, 300)
        },
        EmitterSpec {
            carried: true,
            from: EffectSource::Ring(0.4),
            ..flames(50.0, 300)
        },
    ];
    let spec = EffectSpec {
        emitters: emitters.to_vec(),
        still_millis: 0,
    };
    let effect = Arc::new(Effect::new(&spec).unwrap());
    let mut random = Random(5);
    let mut world = world_of(view.clone());
    let point = |tile, height| EffectPoint { tile, height };
    let mut at = EffectPlace {
        at: point([4.0, 4.0], 10.0),
        to: Some(point([4.5, 4.2], 40.0)),
    };
    let (mut clock, mut level) = (1_000_u64, 0);
    let mut started = PlacedEffect {
        start_millis: clock,
        seed: 3,
        ..PlacedEffect::new(effect.clone(), at.at)
    };
    started.place = at;
    world
        .frame(placing(7, started), view.camera, clock)
        .unwrap();
    let mut seen = vec![Seen {
        clock,
        at,
        level,
        jumped: false,
    }];
    let (mut particles, mut same_clock, mut changes) = (0, 0, 0);
    let mut end = None;
    for frame in 0..3_100 {
        clock += match random.roll(40) {
            0 => 2_000,
            1..4 => 0,
            // Closer ones become one step.
            _ => 6 + u64::from(random.roll(40)),
        };
        same_clock += usize::from(seen.last().unwrap().clock == clock);
        let far = random.roll(12) == 0;
        let mut jumped = far && random.roll(2) == 0;
        let goes = random.roll(5) > 0;
        if goes {
            let range = if far { 6.0 } else { 0.4 };
            let mut shift = |value: f64| {
                let step = (random.part() - 0.5) * range;
                (value + step).clamp(2.0, 8.0)
            };
            let tile = at.at.tile.map(&mut shift);
            let tip = [tile[0] + 0.3, tile[1] - 0.4];
            at.at = point(tile, random.part() * 60.0);
            at.to = Some(point(tip, random.part() * 90.0));
        }
        let climbs = goes && random.roll(20) == 0;
        if climbs {
            level = 1 - level;
            changes += 1;
        }
        let update = moving(
            7,
            EffectMove {
                height: Some(at.at.height),
                to: at.to,
                level: climbs.then_some(level),
                jump: jumped,
                ..to(at.at.tile)
            },
        );
        jumped |= climbs;
        let mut update = if goes { update } else { WorldUpdate::default() };
        // In the end, its past is full, and goes on being right.
        if frame == 3_000 {
            assert!(world.view().effects[&7].way.stands().count() > 10);
            update.effect_ends.insert(7, clock);
            end = Some(clock);
        }
        if end.is_some_and(|end| clock >= end + 300) {
            world.frame(update, view.camera, clock).unwrap();
            assert!(world.view().effects.is_empty());
            break;
        }
        let scene = world.frame(update, view.camera, clock).unwrap();
        seen.push(Seen {
            clock,
            at,
            level,
            jumped,
        });

        let moment = EffectMoment {
            clock_millis: clock,
            start_millis: 1_000,
            end_millis: end,
            seed: 3,
            amount: 1.0,
        };
        let mut expected = Vec::new();
        effect.particles(
            &moment,
            |clock| birthplace(&seen, clock),
            |one| {
                let [x, y] = one.place.tile.map(|axis| axis - 4.5);
                let screen = [
                    800.0 + (x - y) * 24.0,
                    800.0 + (x + y) * 12.0 - one.place.height,
                ];
                expected.push(screen.map(|value| value * 8.0));
            },
        );
        let found = scene.particles();
        assert_eq!(found.len(), expected.len(), "frame {frame}");
        particles += found.len();
        // Every expected one is there, to the next 1/8 pixel.
        let mut found: Vec<_> = found.iter().map(|one| one.center).collect();
        for [x, y] in expected {
            let far = |[a, b]: [i32; 2]| (f64::from(a) - x).abs().max((f64::from(b) - y).abs());
            let near = |one: &usize, other: &usize| far(found[*one]).total_cmp(&far(found[*other]));
            let at = (0..found.len()).min_by(near).unwrap();
            let least = far(found[at]);
            assert!(
                least < 0.501,
                "frame {frame}, clock {clock}: {x} {y}, {least} from {:?}",
                found[at]
            );
            found.swap_remove(at);
        }
    }
    assert!(end.is_some() && world.view().effects.is_empty());
    assert!(particles > 400_000, "{particles}");
    assert!(same_clock > 100 && changes > 50, "{same_clock} {changes}");
}

#[test]
fn a_falling_rock_leaves_its_trail_in_the_air() {
    let view = field(ISOMETRIC);
    let mut world = world_of(view.clone());
    let rock = PlacedEffect {
        start_millis: 100,
        ..placed(flames(100.0, 500), [4.5, 4.5], 200.0)
    };
    world.frame(placing(1, rock), view.camera, 100).unwrap();
    let step = |height| EffectMove {
        height: Some(height),
        ..to([4.5, 4.5])
    };
    world
        .frame(moving(1, step(100.0)), view.camera, 200)
        .unwrap();
    let scene = world.frame(moving(1, step(0.0)), view.camera, 300).unwrap();
    // One every 10 ms, 10 pixels lower each time.
    let ys: Vec<_> = centers(&scene).iter().map(|one| one[1]).collect();
    let lowest = 240 * 8;
    let expected: Vec<_> = (0..=20).map(|at| lowest - (20 - at) * 80).collect();
    assert_eq!(ys, expected);
}

#[test]
fn a_pause_and_a_jump_leave_nothing_on_the_line_between() {
    let view = field(ISOMETRIC);
    let count = |jump, surface| {
        let mut world = world_of(view.clone());
        let torch = placed(flames(100.0, 400), [2.5, 2.5], 0.0);
        world.frame(placing(1, torch), view.camera, 1_000).unwrap();
        // It stands, and pictures go by.
        for clock in [1_100, 1_200, 1_300] {
            let nothing = WorldUpdate::default();
            world.frame(nothing, view.camera, clock).unwrap();
        }
        let step = EffectMove {
            surface,
            jump,
            ..to([6.5, 6.5])
        };
        let mut update = moving(1, step);
        // Another surface at the same height.
        let flat = HeightField {
            origin: [0, 0],
            width: 9,
            height: 9,
            heights: vec![Some(0); 81],
        };
        update.surfaces.insert((0, 1), Some(Arc::new(flat)));
        let scene = world.frame(update, view.camera, 1_400).unwrap();
        let [first, last] = [2.5, 6.5].map(|at| (240.0 + (at - 4.5) * 24.0) * 8.0);
        let ys = || scene.particles().iter().map(|one| f64::from(one.center[1]));
        let at = |y: f64| ys().filter(|one| (one - y).abs() < 1.0).count();
        [at(first), at(last), scene.particles().len()]
    };
    // 40 flames live; only those of the last 100 ms may lie between.
    assert_eq!(count(false, None), [30, 1, 40]);
    assert_eq!(count(true, None), [39, 1, 40]);
    assert_eq!(count(false, Some(1)), [39, 1, 40]);
}

#[test]
fn flames_stay_on_their_level_and_go_with_it() {
    let view = house(ISOMETRIC);
    let mut world = world_of(view.clone());
    let torch = PlacedEffect {
        level: 1,
        ..placed(flames(100.0, 400), [4.5, 4.5], 0.0)
    };
    world.frame(placing(1, torch), view.camera, 1_000).unwrap();
    let down = EffectMove {
        level: Some(0),
        ..to([4.5, 4.5])
    };
    world.frame(moving(1, down), view.camera, 1_050).unwrap();
    let nothing = WorldUpdate::default();
    let scene = world.frame(nothing, view.camera, 1_200).unwrap();
    let on = |scene: &SceneBundle, y: i32| {
        let on = |one: &&tilewright_scene::Particle| one.center[1] == y * 8;
        scene.particles().iter().filter(on).count()
    };
    assert_eq!([on(&scene, 240), on(&scene, 144)], [16, 24]);
    let gone = WorldUpdate {
        objects: (700..709).map(|id| (SemanticId(id), None)).collect(),
        levels: [(1, None)].into(),
        ..WorldUpdate::default()
    };
    let scene = world.frame(gone, view.camera, 1_200).unwrap();
    assert_eq!([on(&scene, 240), scene.particles().len()], [16, 16]);
    assert_eq!(
        scene,
        compile(&world.view(), SceneLimits::default()).unwrap()
    );
}

#[test]
fn an_ended_effect_burns_out_and_is_forgotten() {
    let view = field(ISOMETRIC);
    let mut world = world_of(view.clone());
    let torch = placed(flames(100.0, 400), [4.5, 4.5], 0.0);
    world.frame(placing(1, torch), view.camera, 1_000).unwrap();
    let end = |clock| WorldUpdate {
        effect_ends: [(1, clock), (2, clock)].into(),
        ..WorldUpdate::default()
    };
    let scene = world.frame(end(1_100), view.camera, 1_100).unwrap();
    assert_eq!(scene.particles().len(), 39);
    // A later end does not bring it back.
    let scene = world.frame(end(1_300), view.camera, 1_300).unwrap();
    assert_eq!(scene.particles().len(), 19);
    let nothing = WorldUpdate::default;
    world.frame(nothing(), view.camera, 1_499).unwrap();
    assert_eq!(world.view().effects.len(), 1);
    // A move that comes too late does nothing.
    let late = moving(1, to([1.0, 1.0]));
    let scene = world.frame(late, view.camera, 1_500).unwrap();
    assert!(scene.particles().is_empty() && world.view().effects.is_empty());

    // The same number begins without the old way, and is not forgotten.
    let torch = placed(flames(100.0, 400), [4.5, 4.5], 0.0);
    world
        .frame(placing(1, torch.clone()), view.camera, 1_600)
        .unwrap();
    world.frame(end(1_600), view.camera, 1_600).unwrap();
    world
        .frame(placing(1, torch.clone()), view.camera, 1_700)
        .unwrap();
    let scene = world.frame(nothing(), view.camera, 9_000).unwrap();
    assert_eq!(scene.particles().len(), 40);
    // Moved before it was in a picture, it was never anywhere else.
    let mut update = placing(1, torch);
    update.effect_moves.insert(1, to([5.5, 5.5]));
    let scene = world.frame(update, view.camera, 9_100).unwrap();
    assert!(scene.particles().iter().all(|one| one.center[1] == 264 * 8));
    assert!(world.view().effects[&1].way.is_empty());
}

/// Minutes of steps, for short and long lives, few and many frames a second,
/// jumps now and then, always and never.
#[test]
fn a_way_stays_short_however_long_it_is() {
    for (life, frame, jumps) in [(500, 16, 50), (2_000, 7, 3), (20_000, 4, 1), (60, 1, 1_000)] {
        let mut random = Random(9);
        let mut one = placed(flames(10.0, life), [0.0; 2], 0.0);
        let (mut clock, mut most) = (0, 0);
        for _ in 0..3_600_000 / frame / 10 {
            let last = clock;
            clock += frame;
            let step = EffectMove {
                jump: random.roll(jumps) == 0,
                ..to([random.part(), random.part()])
            };
            one.go(&step, clock, Some(last));
            most = most.max(one.way.stands().count());
        }
        assert!((10..=62).contains(&most), "{life} {frame}: {most}");
        // At its fullest, an end changes nothing of the past.
        let before = one.way.clone();
        one.end_millis = Some(clock);
        assert_eq!(one.way, before);
    }
}

/// Flames do not move after their birth, or hardly where the way has more steps
/// than are kept, also with many frames at one clock.
#[test]
fn a_flame_stays_where_it_was_born() {
    let cases = [
        (500, 16, 1, 1e-9),
        (500, 17, 2, 1e-9),
        (2_000, 16, 1, 0.06),
        (2_000, 17, 2, 0.06),
        (4_000, 100, 6, 0.3),
    ];
    for (life, tick, moves, most) in cases {
        let mut one = placed(flames(10.0, life), [0.0; 2], 0.0);
        let (mut direction, mut tile) = ([1.0, 0.0], [0.0_f64; 2]);
        let mut random = Random(2);
        let mut born: Vec<(u64, [f64; 2])> = Vec::new();
        let mut farthest = 0.0_f64;
        let mut last = 0;
        for frame in 1..3_000_u64 {
            let clock = frame * tick;
            for _ in 0..moves {
                // Three tiles a second, with sharp turns.
                if random.roll(20) == 0 {
                    direction = [direction[1], -direction[0]];
                }
                #[allow(clippy::cast_precision_loss)]
                let step = 0.003 * tick as f64 / f64::from(moves);
                tile = [0, 1].map(|axis| tile[axis] + direction[axis] * step);
                one.go(&to(tile), clock, Some(last));
                last = clock;
            }
            born.retain(|(birth, _)| birth + u64::from(life) > clock);
            for (birth, at) in &born {
                let now = one.way.at(*birth, one.stand()).place.at.tile;
                let far = (now[0] - at[0]).abs().max((now[1] - at[1]).abs());
                farthest = farthest.max(far);
            }
            for birth in clock - tick + 1..=clock {
                let at = one.way.at(birth, one.stand()).place.at.tile;
                born.push((birth, at));
            }
        }
        assert!(farthest <= most, "{life} {tick} {moves}: {farthest}");
        assert!(life == 500 || farthest > 0.0);
    }
}

/// Between jumps this one goes straight and at an even pace, so steps that go
/// must not show at all.
#[test]
fn a_full_way_keeps_its_jumps() {
    let mut one = placed(flames(10.0, 2_000), [0.0; 2], 0.0);
    let mut born: Vec<(u64, f64)> = Vec::new();
    let mut x = 0.0;
    for frame in 1..1_000_u64 {
        let clock = frame * 10;
        let jump = frame % 37 == 0;
        x += if jump { 5.0 } else { 0.125 };
        let step = EffectMove {
            jump,
            ..to([x, 0.0])
        };
        one.go(&step, clock, Some(clock - 10));
        born.retain(|(birth, _)| birth + 2_000 > clock);
        for (birth, at) in &born {
            let now = one.way.at(*birth, one.stand()).place.at.tile[0];
            assert!((now - at).abs() < 1e-9, "{clock} {birth}: {now} {at}");
        }
        for birth in clock - 9..=clock {
            born.push((birth, one.way.at(birth, one.stand()).place.at.tile[0]));
        }
    }
    assert_eq!(one.way.stands().count(), 62);
}

/// A clock that goes back finds the effect where it was then.
#[test]
fn a_clock_that_goes_back_forgets_what_came_later() {
    let view = field(ISOMETRIC);
    let mut world = world_of(view.clone());
    // A carried one shows where the effect itself is.
    let carried = EmitterSpec {
        carried: true,
        ..flames(1.0, 500)
    };
    let spec = EffectSpec {
        emitters: vec![flames(100.0, 500), carried],
        still_millis: 0,
    };
    let start = EffectPoint {
        tile: [2.5, 4.5],
        height: 0.0,
    };
    let torch = PlacedEffect::new(Arc::new(Effect::new(&spec).unwrap()), start);
    world.frame(placing(1, torch), view.camera, 1_000).unwrap();
    for step in 1..=20_u32 {
        let update = moving(1, to([2.5 + f64::from(step) * 0.2, 4.5]));
        let clock = 1_000 + u64::from(step) * 100;
        world.frame(update, view.camera, clock).unwrap();
    }
    // It knows the last 500 ms, from 5.5 to 6.5. At 2,850,
    // between two steps, it was at 6.2.
    let columns = |scene: &SceneBundle| {
        let across = |one: &tilewright_scene::Particle| f64::from(one.center[0]) / 8.0;
        let tiles = |across: f64| (across - 320.0) / 24.0 + 4.5;
        let all = scene.particles().iter().map(|one| tiles(across(one)));
        all.collect::<Vec<_>>()
    };
    for waits in [false, true] {
        let mut world = world.clone();
        if waits {
            let nothing = WorldUpdate::default();
            let scene = world.frame(nothing, view.camera, 2_850).unwrap();
            let all = columns(&scene);
            assert!(all.iter().all(|x| (5.49..6.21).contains(x)), "{all:?}");
            assert!((all.last().unwrap() - 6.2).abs() < 0.01);
        }
        let clock = if waits { 2_860 } else { 2_850 };
        let step = moving(1, to([6.2, 4.5]));
        let all = columns(&world.frame(step, view.camera, clock).unwrap());
        assert!(all.len() > 40);
        assert!(all.iter().all(|x| (5.49..6.21).contains(x)), "{all:?}");
        let last = all.iter().filter(|x| **x > 6.19).count();
        assert!(last < 5, "{all:?}");
    }
}

/// What an effect carries is on its level at that clock.
#[test]
fn a_clock_that_goes_back_finds_the_level_of_then() {
    let view = house(ISOMETRIC);
    let mut world = world_of(view.clone());
    let mark = EmitterSpec {
        carried: true,
        ..flames(100.0, 400)
    };
    let mark = placed(mark, [4.5, 4.5], 0.0);
    world.frame(placing(1, mark), view.camera, 1_000).unwrap();
    let up = EffectMove {
        level: Some(1),
        ..to([4.5, 4.5])
    };
    let scene = world.frame(moving(1, up), view.camera, 1_100).unwrap();
    assert!(centers(&scene).iter().all(|one| one[1] == 144 * 8));
    let nothing = WorldUpdate::default();
    let scene = world.frame(nothing, view.camera, 1_050).unwrap();
    assert!(centers(&scene).iter().all(|one| one[1] == 240 * 8));
}

/// Nobody has to remember an effect that has ended: its level or surface can
/// go before it, at once or later.
#[test]
fn an_ended_effect_goes_with_its_level() {
    let deck = Arc::new(HeightField {
        origin: [0, 0],
        width: 9,
        height: 9,
        heights: vec![Some(48); 81],
    });
    let mut view = field(ISOMETRIC);
    view.surfaces.insert((0, 1), deck.clone());
    let level = Arc::new(Level {
        heights: HeightField::empty(),
        elevation: 96,
    });
    for (level_of, surface) in [(1, 0), (0, 1)] {
        for at_once in [false, true] {
            let mut world = world_of(view.clone());
            let torch = PlacedEffect {
                level: level_of,
                surface,
                ..placed(flames(100.0, 4_000), [4.5, 4.5], 0.0)
            };
            let mut update = placing(1, torch);
            update.levels.insert(1, Some(level.clone()));
            update.surfaces.insert((0, 1), Some(deck.clone()));
            world.frame(update, view.camera, 1_000).unwrap();
            let gone = WorldUpdate {
                levels: [(1, None)].into(),
                surfaces: [((0, 1), None)].into(),
                ..WorldUpdate::default()
            };
            // One that goes on needs its place.
            assert!(
                world
                    .clone()
                    .frame(gone.clone(), view.camera, 1_100)
                    .is_err()
            );
            let end = WorldUpdate {
                effect_ends: [(1, 1_100)].into(),
                ..WorldUpdate::default()
            };
            let last = if at_once {
                WorldUpdate {
                    effect_ends: end.effect_ends,
                    ..gone
                }
            } else {
                let scene = world.frame(end, view.camera, 1_100).unwrap();
                assert!(!scene.particles().is_empty());
                gone
            };
            let scene = world.frame(last, view.camera, 1_100).unwrap();
            assert!(scene.particles().is_empty() && world.view().effects.is_empty());
        }
    }
}

#[test]
fn a_blast_that_is_told_to_end_is_forgotten_after_its_own_length() {
    let view = field(ISOMETRIC);
    let mut world = world_of(view.clone());
    let births = Births::Burst { count: 5, after: 0 };
    let blast = PlacedEffect {
        start_millis: 1_000,
        ..placed(EmitterSpec::new(births, [400; 2], 4.0), [4.5, 4.5], 0.0)
    };
    world.frame(placing(1, blast), view.camera, 1_000).unwrap();
    let end = WorldUpdate {
        effect_ends: [(1, 1_300)].into(),
        ..WorldUpdate::default()
    };
    world.frame(end, view.camera, 1_300).unwrap();
    for (clock, count) in [(1_399, 1), (1_400, 0)] {
        let nothing = WorldUpdate::default();
        world.frame(nothing, view.camera, clock).unwrap();
        assert_eq!(world.view().effects.len(), count);
    }
}

#[test]
fn a_refused_end_does_not_count() {
    let view = field(ISOMETRIC);
    let mut world = world_of(view.clone());
    let torch = placed(flames(100.0, 400), [4.5, 4.5], 0.0);
    world.frame(placing(1, torch), view.camera, 1_000).unwrap();
    let mut bad = moving(1, to([f64::NAN, 0.0]));
    bad.effect_ends.insert(1, 1_100);
    assert!(world.frame(bad, view.camera, 1_100).is_err());
    let nothing = WorldUpdate::default();
    let scene = world.frame(nothing, view.camera, 9_000).unwrap();
    assert_eq!(scene.particles().len(), 40);
}

/// An effect that has gone somewhere else by `clock`, with a past.
fn gone_to(mut effect: PlacedEffect, step: EffectMove, clock: u64) -> PlacedEffect {
    effect.go(&step, clock, Some(clock));
    effect
}

#[test]
fn a_trail_shows_without_its_effect_in_view() {
    let view = field(ISOMETRIC);
    let far = EffectMove {
        jump: true,
        ..to([60.5, 60.5])
    };
    let torch = placed(flames(100.0, 400), [4.5, 4.5], 0.0);
    let view = with(&view, [gone_to(torch, far, 900)]);
    assert_eq!(scene(&view).particles().len(), 29);

    // A carried mark on its way from one end to the other keeps that way,
    // whatever the ends do.
    let between = EmitterSpec {
        carried: true,
        from: EffectSource::Between,
        ..flames(100.0, 400)
    };
    let mut blade = placed(between, [-60.5, -60.5], 0.0);
    blade.place.to = Some(EffectPoint {
        tile: [-40.5, -40.5],
        height: 0.0,
    });
    let near = EffectPoint {
        tile: [-14.5, -14.5],
        height: 0.0,
    };
    let step = EffectMove {
        to: Some(near),
        jump: true,
        ..to([-15.5, -15.5])
    };
    let view = with(&view, [gone_to(blade, step, 999)]);
    assert!(scene(&view).particles().len() > 10);
}

#[test]
fn a_past_place_outside_the_limits_is_refused() {
    for (tile, height) in [([f64::NAN, 0.0], 0.0), ([0.0; 2], -1.0)] {
        let mut torch = placed(flames(100.0, 400), [4.5, 4.5], 0.0);
        torch.place.to = Some(EffectPoint { tile, height });
        let step = EffectMove {
            to: Some(EffectPoint {
                tile: [4.5; 2],
                height: 0.0,
            }),
            ..to([4.5, 4.5])
        };
        let view = with(&field(ISOMETRIC), [gone_to(torch, step, 900)]);
        assert!(compile(&view, SceneLimits::default()).is_err());
    }
}

/// What burns on takes the fog and the light of its own level.
#[test]
fn an_old_flame_is_seen_and_lit_where_it_was_born() {
    let lit = EmitterSpec {
        lit: true,
        ..flames(100.0, 400)
    };
    let up = EffectMove {
        level: Some(1),
        ..to([4.5, 4.5])
    };
    let torch = gone_to(placed(lit, [4.5, 4.5], 0.0), up, 900);
    let mut view = with(&house(ISOMETRIC), [torch]);
    // 30 flames below, 11 above.
    let below = |scene: &SceneBundle| {
        let ys = scene.particles().iter().map(|one| one.center[1]);
        ys.filter(|y| *y == 240 * 8).count()
    };
    let all = scene(&view);
    let (old, new) = (below(&all), all.particles().len() - below(&all));
    assert!(old > 20 && new > 5);
    let dark = AmbientField {
        origin: [3, 3],
        width: 3,
        height: 3,
        tiles: vec![[0; 3]; 9],
    };
    let unseen = FogField {
        origin: [4, 4],
        width: 1,
        height: 1,
        tiles: vec![Visibility::Unseen],
    };
    view.lighting = Some(Lighting::default());
    for level in [0, 1] {
        view.ambient = [(level, Arc::new(dark.clone()))].into();
        let lights = scene(&view);
        assert_eq!(lights.particles().len(), old + new);
        for one in lights.particles() {
            let its = i16::from(one.center[1] != 240 * 8);
            assert_eq!(one.color[0] == 0, its == level, "{level} {one:?}");
        }
    }
    for (level, count) in [(0, [0, new]), (1, [old, 0])] {
        view.fog = [(level, Arc::new(unseen.clone()))].into();
        let sees = scene(&view);
        let low = below(&sees);
        assert_eq!([low, sees.particles().len() - low], count);
    }
}

/// Smoke from under a deck ends there, also once the effect has flown over it.
#[test]
fn a_deck_stops_old_smoke_wherever_the_effect_is_now() {
    let smoke = EmitterSpec {
        rise: [100.0; 2],
        ..flames(100.0, 900)
    };
    let mut view = bridge(ISOMETRIC);
    let start = placed(smoke, [4.5, 4.5], 0.0);
    let stands = scene(&with(&view, [start.clone()])).particles().len();
    view.clock_millis = 1_001;
    let over = EffectMove {
        height: Some(300.0),
        jump: true,
        ..to([4.5, 4.5])
    };
    let flown = scene(&with(&view, [gone_to(start, over, 1_000)]));
    let low = flown
        .particles()
        .iter()
        .filter(|one| one.center[1] > 100 * 8);
    // At most one of them has just been born.
    let low = low.count();
    assert!((stands - 2..=stands).contains(&low), "{low} {stands}");
}

/// Farther than a tile from the feet, or on another level, a flame goes by
/// the middle of its own tile.
#[test]
fn only_flames_near_the_feet_go_by_them() {
    let mut view = house(ISOMETRIC);
    view.objects.push(person(900, [4, 4]));
    let flame = || placed(spot(4.0), [4.7, 4.7], 0.0);
    assert!(over(&with(&view, [flame()]), 900));
    let near = to([4.9, 4.9]);
    let far = to([5.95, 3.9]);
    let up = EffectMove {
        level: Some(1),
        ..near
    };
    for (step, is_over) in [(near, false), (far, true), (up, true)] {
        let view = with(&view, [gone_to(flame(), step, 500)]);
        assert_eq!(over(&view, 900), is_over, "{step:?}");
    }
}

#[test]
fn effects_draw_by_where_they_are_now() {
    let mark = |size| EmitterSpec {
        carried: true,
        ..spot(size)
    };
    let walker = placed(mark(4.0), [4.2, 4.2], 0.0);
    let other = placed(mark(8.0), [4.5, 4.5], 0.0);
    let sizes = |walker| {
        let scene = scene(&with(&field(ISOMETRIC), [walker, other.clone()]));
        let sizes = scene.particles().iter().map(|one| one.half[0]);
        sizes.collect::<Vec<_>>()
    };
    assert_eq!(sizes(walker.clone()), [16, 32]);
    assert_eq!(sizes(gone_to(walker, to([4.8, 4.8]), 500)), [32, 16]);
}

#[test]
fn still_effects_leave_no_trail() {
    let torch = placed(flames(100.0, 400), [2.5, 2.5], 0.0);
    let mut view = with(&field(ISOMETRIC), [gone_to(torch, to([6.5, 6.5]), 900)]);
    view.effect_style.still = true;
    let scene = scene(&view);
    assert!(!scene.particles().is_empty());
    let there = |one: &tilewright_scene::Particle| one.center[1] == 288 * 8;
    assert!(scene.particles().iter().all(there));
}

/// Whoever walks is drawn by the tile. What burns behind the feet stays behind
/// them all over the tile, and so do the wide ones; what stands elsewhere sees
/// no difference.
#[test]
fn flames_go_behind_or_before_the_feet_and_not_the_middle_of_the_tile() {
    for projection in [ISOMETRIC, Projection::TopDown { tile_size: 32 }] {
        let depth = |[x, y]: [f64; 2]| match projection {
            Projection::Isometric { .. } => x + y,
            Projection::TopDown { .. } => y,
        };
        let mut random = Random(31);
        let mut beside = 0;
        for _ in 0..1_500 {
            let feet = [0, 1].map(|_| 4.0 + random.part());
            let flame = feet.map(|axis| axis + (random.part() - 0.5) * 0.9);
            let ahead = depth(flame) - depth(feet);
            if ahead.abs() < 1e-6 {
                continue;
            }
            let size = [4.0, 40.0][random.roll(2) as usize];
            let height = random.part() * 30.0;
            let mut effect = placed(spot(size), flame, height);
            effect.go(&to(feet), 500, Some(0));
            let mut view = field(projection);
            view.objects.push(person(900, [4, 4]));
            let case = format!("{projection:?} {feet:?} {flame:?} {size} {height}");
            assert_eq!(
                over(&with(&view, [effect.clone()]), 900),
                ahead > 0.0,
                "{case}"
            );

            // Away from the feet, all is as if it had never moved.
            let tile = flame.map(super::effects_placed::tile_of);
            beside += i32::from(tile != [4, 4]);
            effect.go(&to([1.0, 1.0]), 600, Some(500));
            let stayed = placed(spot(size), flame, height);
            let [moved, stayed] = [effect, stayed].map(|one| over(&with(&view, [one]), 900));
            assert_eq!(moved, stayed, "{case}");
        }
        assert!(beside > 300);
    }
}
