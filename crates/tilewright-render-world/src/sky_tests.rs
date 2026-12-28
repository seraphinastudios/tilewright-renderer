// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use crate::{
    Anchor, Error, HeightField, Level, MAXIMUM_SHADOW_TILES, MAXIMUM_SKY_LIGHTS, Projection,
    RetainedWorld, Shadow, Sky, SkyLight, Wall, WallField, WorldObject, WorldView, compile,
    light::Shown,
    light_tests::{
        OPAQUE, SIDE, add_storey, changes, dark, flat, near, sample, scene, slanted, upstairs,
        walls,
    },
    sky::{FOLLOWED, KEEPS_RAYS, SkyCache, SkyInputs},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{SceneLimits, SemanticId};

fn sun(toward: [f32; 3]) -> SkyLight {
    SkyLight {
        softness: 0.0,
        ..SkyLight::new(toward, [1.0; 3])
    }
}

fn sky(lights: &[SkyLight]) -> Sky {
    let mut sky = Sky {
        wall_height: 32.0,
        ..Sky::default()
    };
    for (slot, light) in sky.lights.iter_mut().zip(lights) {
        *slot = Some(*light);
    }
    sky
}

/// Nothing but a sky over level ground.
fn under(sky: Sky) -> WorldView {
    let mut view = dark();
    view.lighting.as_mut().unwrap().tile_height = 16.0;
    view.sky = Some(sky);
    view
}

fn solid() -> Wall {
    Wall {
        body: OPAQUE,
        ..Wall::default()
    }
}

fn field(tiles: &[([i64; 2], Wall)]) -> Arc<WallField> {
    walls(tiles).remove(&0).unwrap()
}

#[test]
fn an_open_sky_lights_everything_alike() {
    let mut both = sky(&[sun([-1.0, 0.0, 1.0])]);
    both.open = [0.5; 3];
    let view = under(both);
    let lit = scene(&view);
    // Light adds up as light does.
    let sum = (1.0_f32 + 0.25).sqrt();
    for sample in lit.light().unwrap().samples() {
        near(f32::from(sample[0]) / tilewright_scene::LIGHT_STEPS, sum);
    }
    // Below the horizon there is only the open sky.
    let mut view = view;
    view.sky.as_mut().unwrap().lights[0] = Some(sun([-1.0, 0.0, -0.1]));
    near(sample(&scene(&view), [6, 6], [1, 1], 0)[0], 0.5);
    // Without a sky it is as dark as ever.
    view.sky = None;
    assert_eq!(sample(&scene(&view), [6, 6], [1, 1], 0)[0], 0.0);
}

#[test]
fn walls_shade_the_side_away_from_the_sun() {
    // Walls 2 tiles high and the sun at 45 degrees: a shadow of 2 tiles.
    let mut view = under(sky(&[sun([-1.0, 0.0, 1.0])]));
    view.walls = BTreeMap::from([(0, field(&[([4, 6], solid())]))]);
    let lit = scene(&view);
    let at = |scene, tile| sample(scene, tile, [1, 1], 0)[0];
    near(at(&lit, [3, 6]), 1.0);
    near(at(&lit, [5, 6]), 0.0);
    near(at(&lit, [6, 6]), 0.0);
    near(at(&lit, [7, 6]), 1.0);
    near(at(&lit, [5, 5]), 1.0);
    // High up the shadow is shorter.
    view.lighting.as_mut().unwrap().fade_height = 24.0;
    near(sample(&scene(&view), [6, 6], [1, 1], 1)[0], 1.0);
    // A lower sun casts a longer one, and the other way round.
    view.sky = Some(sky(&[sun([1.0, 0.0, 0.5])]));
    let turned = scene(&view);
    near(at(&turned, [0, 6]), 0.0);
    near(at(&turned, [5, 6]), 1.0);
    // A thin wall and a half clear one.
    let thin = Wall {
        sides: [0, OPAQUE, 0, 0],
        ..Wall::default()
    };
    let half = Wall {
        body: 128,
        ..Wall::default()
    };
    view.sky = Some(sky(&[sun([-1.0, 0.0, 1.0])]));
    view.walls = BTreeMap::from([(0, field(&[([4, 6], thin), ([4, 8], half)]))]);
    let lit = scene(&view);
    near(at(&lit, [4, 6]), 1.0);
    near(at(&lit, [5, 6]), 0.0);
    near(at(&lit, [5, 8]), (127.0_f32 / 255.0).sqrt());
}

#[test]
fn the_sun_casts_a_slim_shadow_of_a_round_body() {
    let trunk = Wall {
        round: 6,
        ..solid()
    };
    let mut view = under(sky(&[sun([-1.0, 0.0, 1.0])]));
    view.walls = BTreeMap::from([(0, field(&[([4, 6], trunk)]))]);
    let lit = scene(&view);
    let at = |tile, at| sample(&lit, tile, at, 0)[0];
    near(at([4, 6], [0, 1]), 1.0);
    near(at([5, 6], [1, 1]), 0.0);
    // Beside it, past its end and at the edges of its tile and the one behind.
    near(at([5, 5], [1, 1]), 1.0);
    near(at([7, 6], [1, 1]), 1.0);
    near(at([5, 6], [1, 0]), 1.0);
    near(at([4, 6], [3, 0]), 1.0);
    // It shades what is behind its middle in its own tile as well.
    near(at([4, 6], [3, 1]), 0.0);
}

#[test]
fn a_round_body_shades_nothing_above_the_top_of_the_walls() {
    let trunk = Wall {
        round: 6,
        ..solid()
    };
    for toward in [[-1.0, 0.0, 1.0], [0.5, -0.5, 0.7], [0.2, 0.45, 1.3]] {
        let mut view = under(sky(&[sun(toward)]));
        view.lighting.as_mut().unwrap().fade_height = 48.0;
        view.walls = BTreeMap::from([(0, field(&[([4, 6], trunk)]))]);
        let lit = scene(&view);
        for at in (0..16).map(|index| [index % 4, index / 4]) {
            near(sample(&lit, [4, 6], at, 1)[0], 1.0);
        }
    }
}

#[test]
fn the_sun_passes_a_round_body_on_its_own_level_only() {
    let trunk = Wall {
        round: 6,
        ..solid()
    };
    let mut view = under(sky(&[sun([-1.0, 0.0, 1.0])]));
    add_storey(&mut view, |_| false);
    view.walls.insert(1, field(&[([4, 6], trunk)]));
    let lit = scene(&view);
    // The light comes up to the trunk's level past its middle for the first tile,
    // and before it for the second.
    near(sample(&lit, [6, 6], [1, 1], 0)[0], 1.0);
    near(sample(&lit, [7, 6], [1, 1], 0)[0], 0.0);
}

#[test]
fn a_kept_sky_minds_how_far_a_round_body_reaches() {
    for (from, to) in [(0, 6), (6, 0), (6, 2), (2, 8)] {
        let trunk = |round| field(&[([4, 6], Wall { round, ..solid() })]);
        let mut view = under(sky(&[sun([-1.0, 0.3, 0.8])]));
        view.walls = BTreeMap::from([(0, trunk(from))]);
        let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
        let mut first = changes(&view);
        first.sky = Some(view.sky);
        first.walls.insert(0, Some(trunk(from)));
        world.frame(first, view.camera, 0).unwrap();
        view.walls.insert(0, trunk(to));
        let mut update = crate::WorldUpdate::default();
        update.walls.insert(0, Some(trunk(to)));
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert_eq!(kept.light(), scene(&view).light(), "{from} to {to}");
    }
}

#[test]
fn the_sun_reaches_a_cavern_floor_only_when_it_is_high() {
    let shaft = |[x, y]: [i64; 2]| (5..7).contains(&x) && y == 6;
    let at = |toward| {
        let mut view = under(sky(&[sun(toward)]));
        add_storey(&mut view, |tile| !shaft(tile));
        scene(&view)
    };
    // The roof is 2 tiles up, so at 45 degrees light lands 2 tiles over.
    let high = at([0.0, 0.0, 1.0]);
    near(sample(&high, [6, 6], [1, 1], 0)[0], 1.0);
    near(sample(&high, [8, 6], [1, 1], 0)[0], 0.0);
    let slanted = at([-1.0, 0.0, 1.0]);
    near(sample(&slanted, [8, 6], [1, 1], 0)[0], 1.0);
    near(sample(&slanted, [5, 6], [1, 1], 0)[0], 0.0);
    near(upstairs(&slanted, [8, 6], [1, 1], 0), 1.0);
}

#[test]
fn places_get_as_much_of_the_sky_as_they_see() {
    let mut open = sky(&[]);
    open.open = [1.0; 3];
    let mut view = under(open);
    add_storey(&mut view, |[x, y]| {
        !((4..7).contains(&x) && (4..7).contains(&y))
    });
    let lit = scene(&view);
    let hole = sample(&lit, [5, 5], [1, 1], 0)[0];
    let beside = sample(&lit, [7, 5], [1, 1], 0)[0];
    assert!(0.5 < hole && hole < 1.0, "{hole}");
    assert!(0.0 < beside && beside < hole, "{beside}");
    near(upstairs(&lit, [9, 9], [1, 1], 0), 1.0);
    // A level with floors and nothing to draw covers just as well.
    view.objects.retain(|object| object.level == 0);
    assert_eq!(sample(&scene(&view), [7, 5], [1, 1], 0)[0], beside);
    // Under a wide roof it is dark.
    let roof = WallField {
        origin: [-40, -40],
        width: 96,
        height: 96,
        tiles: vec![
            Wall {
                floor: OPAQUE,
                ..Wall::default()
            };
            96 * 96
        ],
    };
    view.walls.insert(1, Arc::new(roof));
    near(sample(&scene(&view), [6, 6], [1, 1], 0)[0], 0.0);
}

#[test]
fn rock_shows_its_top_and_its_lit_sides() {
    let mut view = under(sky(&[sun([1.0, 0.0, 1.0])]));
    let block: Vec<_> = (3..8)
        .flat_map(|x| (3..8).map(move |y| ([x, y], solid())))
        .collect();
    view.walls = BTreeMap::from([(0, field(&block))]);
    let lit = scene(&view);
    // Its middle lies under the open sky.
    near(sample(&lit, [5, 5], [1, 1], 0)[0], 1.0);
    // Of the sides that show, one faces the sun.
    near(sample(&lit, [7, 5], [1, 1], 0)[0], 1.0);
    // Under a roof, rock is dark inside.
    add_storey(&mut view, |_| true);
    near(sample(&scene(&view), [5, 5], [1, 1], 0)[0], 0.0);
}

#[test]
fn objects_cast_shadows_away_from_the_sun_but_not_on_themselves() {
    let mut view = under(sky(&[sun([-1.0, 0.0, 1.0])]));
    let place = view
        .objects
        .iter()
        .position(|object| object.tile == [4, 6])
        .unwrap();
    let plain = scene(&view);
    view.objects[place].shadow = Some(Shadow {
        height: 40.0,
        radius: 0.4,
        strength: 1.0,
    });
    let lit = scene(&view);
    let at = |tile, plane| sample(&lit, tile, [1, 1], plane)[0];
    assert!(at([5, 6], 0) < 0.2);
    assert!(at([6, 6], 0) < 0.2);
    near(at([8, 6], 0), 1.0);
    near(at([3, 6], 0), 1.0);
    near(at([5, 8], 0), 1.0);
    assert!(at([4, 6], 0) > 0.9);
    // Above it nothing is shaded.
    near(at([5, 6], 1), 1.0);
    // Half as strong, and none at all.
    let shaded = |strength: f32, view: &mut WorldView| {
        view.objects[place].shadow.as_mut().unwrap().strength = strength;
        sample(&scene(view), [6, 6], [1, 1], 0)[0]
    };
    near(shaded(0.5, &mut view), 0.5_f32.sqrt());
    near(shaded(0.0, &mut view), 1.0);
    assert_eq!(plain.light(), scene(&view).light());
}

#[test]
fn a_sun_moves_on_without_a_jump() {
    let (from, to) = ([-1.0, 0.0, 1.0], [-1.0, 0.0, 0.4]);
    let mut view = under(sky(&[sun(from)]));
    view.walls = BTreeMap::from([(0, field(&[([4, 6], solid())]))]);
    let mut at = |light: SkyLight| {
        view.sky = Some(sky(&[light]));
        scene(&view)
    };
    let next = |blend| SkyLight {
        next: Some(to),
        blend,
        ..sun(from)
    };
    assert_eq!(at(next(0.0)).light(), at(sun(from)).light());
    assert_eq!(at(next(1.0)).light(), at(sun(to)).light());
    // Tile 7 is lit now and shaded next.
    near(
        sample(&at(next(0.25)), [7, 6], [1, 1], 0)[0],
        0.75_f32.sqrt(),
    );
}

#[test]
fn a_kept_sky_is_the_sky_of_a_fresh_view() {
    let mut view = under(sky(&[sun([-1.0, 0.3, 0.8])]));
    add_storey(&mut view, |[x, _]| x > 5);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
    first.walls.insert(1, Some(Arc::clone(&view.walls[&1])));
    world.frame(first, view.camera, 0).unwrap();
    let mut state = 11_u32;
    let mut next = |bound: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % bound
    };
    #[allow(clippy::cast_precision_loss)]
    for step in 0..400_u64 {
        let mut update = crate::WorldUpdate::default();
        match next(8) {
            0 | 1 => {
                let mut place = || {
                    let level = [next(9), next(9)].map(|value| value as f32 - 4.0);
                    [level[0], level[1], 0.5 + next(6) as f32]
                };
                let (toward, then) = (place(), place());
                let light = SkyLight {
                    toward,
                    next: (next(2) == 0).then_some(then),
                    blend: next(3) as f32 / 2.0,
                    color: [0.9, 0.8, 0.7],
                    softness: next(3) as f32 / 10.0,
                };
                let mut sky = sky(&[light]);
                sky.open = [0.1 * next(5) as f32; 3];
                sky.wall_height = 16.0 * (1 + next(3)) as f32;
                view.sky = Some(sky);
                update.sky = Some(Some(sky));
            }
            2 => {
                let tiles: Vec<_> = (0..=next(8))
                    .map(|_| {
                        let wall = Wall {
                            body: if next(2) == 0 { OPAQUE } else { 0 },
                            sides: [0; 4].map(|_: u8| if next(3) == 0 { OPAQUE } else { 0 }),
                            floor: if next(2) == 0 { OPAQUE } else { 90 },
                            round: [0, 6][next(2) as usize],
                        };
                        ([i64::from(next(12)), i64::from(next(12))], wall)
                    })
                    .collect();
                let level = i16::from(next(2) == 0);
                let mut walls = field(&tiles);
                // Mostly just one tile changes.
                if next(4) > 0
                    && let Some(old) = view.walls.get(&level)
                {
                    let ([x, y], wall) = tiles[0];
                    let mut one = WallField::clone(old);
                    one.tiles[usize::try_from(y * SIDE + x).unwrap()] = wall;
                    walls = Arc::new(one);
                }
                view.walls.insert(level, Arc::clone(&walls));
                update.walls.insert(level, Some(walls));
            }
            3 => {
                let level = i16::from(next(2) == 0);
                view.walls.remove(&level);
                update.walls.insert(level, None);
            }
            4 => view.camera.center = [next(12), next(12)].map(f64::from),
            5 => {
                let place = next(u32::try_from(view.objects.len()).unwrap()) as usize;
                let object = &mut view.objects[place];
                object.shadow = (next(4) > 0).then(|| Shadow {
                    height: 8.0 * next(9) as f32,
                    radius: 0.3 * (1 + next(4)) as f32,
                    strength: 0.8,
                });
                update.put(object.clone());
            }
            6 => {
                let level = Arc::new(Level {
                    elevation: 16 * (1 + i32::try_from(next(3)).unwrap()),
                    heights: HeightField::empty(),
                });
                view.levels.insert(1, Arc::clone(&level));
                update.levels.insert(1, Some(level));
            }
            _ => {}
        }
        view.revision = step + 2;
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert!(kept == scene(&view), "step {step}");
    }
}

/// Walls of all kinds, half of them see-through in part, of which only those near
/// a place are known, as when somebody walks and land comes into sight.
#[test]
fn a_sky_over_walls_that_come_into_sight_is_that_of_a_fresh_view() {
    for (seed, softness) in [(5_u32, 0.0), (6, 0.2), (7, 0.1)] {
        let mut state = seed;
        let mut next = |bound: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % bound
        };
        let light = SkyLight {
            toward: [0.7, -0.4, 0.8],
            softness,
            ..sun([1.0; 3])
        };
        let mut open = sky(&[light]);
        open.open = [0.4; 3];
        let mut view = under(open);
        add_storey(&mut view, |[x, _]| x > 5);
        let side = usize::try_from(SIDE).unwrap();
        let mut town = [0, 1].map(|_| {
            let opacity = |next: u32| [0, 0, 0, 90, 200, OPAQUE, OPAQUE][next as usize];
            let tiles = (0..side * side).map(|_| Wall {
                body: opacity(next(7)),
                sides: [0; 4].map(|_: u8| opacity(next(7))),
                floor: opacity(next(7)),
                round: [0, 0, 5, 0, 8, 0, 0][next(7) as usize],
            });
            tiles.collect::<Vec<_>>()
        });
        let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
        let mut place = [0_i64, 6];
        for step in 0..60_u64 {
            // The view gets too large for all that can be kept, and small again.
            if next(6) == 0 {
                KEEPS_RAYS.set(!KEEPS_RAYS.get());
            }
            // Now and then something else changes, thinner or thicker.
            if next(3) == 0 {
                let wall = &mut town[next(2) as usize][next(144) as usize];
                wall.body = [0, 120, OPAQUE][next(3) as usize];
                wall.floor = [0, 120, OPAQUE][next(3) as usize];
                wall.round = [0, 6][next(2) as usize];
            }
            let axis = next(2) as usize;
            place[axis] = (place[axis] + i64::from(next(3)) - 1).clamp(0, SIDE - 1);
            let sight = 3 + i64::from(next(2));
            let mut update = if step == 0 {
                let mut first = changes(&view);
                first.sky = Some(view.sky);
                first.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
                first
            } else {
                crate::WorldUpdate::default()
            };
            for (level, town) in (0_i16..).zip(&town) {
                let known = (0_i64..).zip(town).map(|(index, wall)| {
                    let tile = [index % SIDE, index / SIDE];
                    let seen = (0..2).all(|axis| (tile[axis] - place[axis]).abs() <= sight);
                    if seen { *wall } else { Wall::default() }
                });
                let walls = Arc::new(WallField {
                    origin: [0, 0],
                    width: u32::try_from(SIDE).unwrap(),
                    height: u32::try_from(SIDE).unwrap(),
                    tiles: known.collect(),
                });
                view.walls.insert(level, Arc::clone(&walls));
                update.walls.insert(level, Some(walls));
            }
            view.revision = step + 1;
            let kept = world.frame(update, view.camera, 0).unwrap();
            assert!(kept == scene(&view), "seed {seed}, step {step}");
        }
    }
}

/// No light gets down to it either way, but a low sun lights the ground from the side,
/// and the floor over the wall decides how much of that its top gets.
#[test]
fn the_top_of_a_wall_below_a_closed_room_minds_the_floor_that_comes_last() {
    let tile = [5, 5];
    let mut view = slanted(tile, vec![flat(48.0, true)], [0.2, -1.0, 0.3]);
    view.sky.as_mut().unwrap().open = [0.4; 3];
    for level in 1..=2 {
        let storey = Level {
            elevation: 48 * i32::from(level),
            heights: HeightField::empty(),
        };
        view.levels.insert(level, Arc::new(storey));
    }
    let roof = Wall {
        floor: OPAQUE,
        ..Wall::default()
    };
    view.walls.insert(2, field(&[(tile, roof)]));
    let closed = |floor| Wall {
        body: 0,
        sides: [OPAQUE; 4],
        floor,
        round: 0,
    };
    view.walls.insert(1, field(&[(tile, closed(0))]));
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.sky = Some(view.sky);
    for (level, storey) in &view.levels {
        update.levels.insert(*level, Some(Arc::clone(storey)));
    }
    for (level, walls) in &view.walls {
        update.walls.insert(*level, Some(Arc::clone(walls)));
    }
    world.frame(update, view.camera, 0).unwrap();
    for floor in [100, 200, OPAQUE, 0, OPAQUE] {
        let walls = field(&[(tile, closed(floor))]);
        view.walls.insert(1, Arc::clone(&walls));
        view.revision += 1;
        let mut update = crate::WorldUpdate::default();
        update.walls.insert(1, Some(walls));
        // Walls of the top's own level change with it, far away.
        let mut own = WallField::clone(&view.walls[&0]);
        own.tiles[0].sides[0] = floor;
        view.walls.insert(0, Arc::new(own));
        update.walls.insert(0, view.walls.get(&0).cloned());
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert!(kept == scene(&view), "floor {floor}");
    }
}

#[test]
fn a_row_far_from_a_field_is_none_of_its_own() {
    let field = field(&[([5, 5], solid())]);
    let wide = WallField {
        origin: [0, 0],
        width: 16,
        height: 9,
        tiles: field.tiles.clone(),
    };
    assert_eq!(
        crate::sky::row(&wide, 8, [3, 4]).map(<[Wall]>::len),
        Some(2)
    );
    // So far that the place of its first tile is no number any more.
    for far in [9, 1 << (usize::BITS - 4), (1 << (usize::BITS - 4)) + 8] {
        assert_eq!(crate::sky::row(&wide, far, [3, 4]), None, "{far}");
    }
}

#[test]
fn only_ways_that_pass_a_changed_wall_are_followed_again() {
    let mut view = under(sky(&[sun([1.0, 0.0, 1.0])]));
    view.sky.as_mut().unwrap().open = [0.5; 3];
    let town = |last: Option<i64>| {
        let tiles: Vec<_> = (0..6)
            .flat_map(|y| (0..6).map(move |x| [x * 2, y * 2]))
            .chain(last.map(|x| [x, 5]))
            .map(|tile| (tile, solid()))
            .collect();
        walls(&tiles)
    };
    view.walls = town(None);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    FOLLOWED.set(0);
    world.frame(first, view.camera, 0).unwrap();
    let all = FOLLOWED.replace(0);
    view.walls = town(Some(11));
    let mut update = crate::WorldUpdate::default();
    update.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    let kept = world.frame(update, view.camera, 0).unwrap();
    let again = FOLLOWED.get();
    view.revision = 2;
    assert_eq!(kept.light(), scene(&view).light());
    assert!(again > 0 && again * 8 < all, "{again} of {all}");
}

#[test]
fn a_solid_tile_sees_what_changes_for_the_one_before_it() {
    // It shows the light just before its front, from where the way to the sun
    // ends in a tile that no way from its own ground gets to.
    let slope = 1.9985 / 1.9375;
    let mut view = under(sky(&[sun([0.0, slope, 1.0])]));
    view.walls = walls(&[([5, 5], solid())]);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    let before = world.frame(first, view.camera, 0).unwrap();
    view.walls = walls(&[([5, 5], solid()), ([5, 8], solid())]);
    let mut update = crate::WorldUpdate::default();
    update.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    let after = world.frame(update, view.camera, 0).unwrap();
    let light = |scene| sample(scene, [5, 5], [1, 1], 0)[0];
    assert!(light(&before) > light(&after));
    assert_eq!(after.light(), scene(&view).light());
}

#[test]
fn walls_at_the_end_of_a_low_way_change_what_is_kept() {
    let mut view = under(sky(&[sun([1.0, 0.0, 0.05])]));
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    let open = world.frame(first, view.camera, 0).unwrap();
    let mut walled = |x: i64| {
        let row = (0..50).map(|column| {
            if column == x {
                solid()
            } else {
                Wall::default()
            }
        });
        let row: Vec<_> = row.collect();
        let walls = Arc::new(WallField {
            origin: [0, 0],
            width: 50,
            height: u32::try_from(SIDE).unwrap(),
            tiles: row.repeat(usize::try_from(SIDE).unwrap()),
        });
        view.walls.insert(0, Arc::clone(&walls));
        let mut update = crate::WorldUpdate::default();
        update.walls.insert(0, Some(walls));
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert_eq!(kept.light(), scene(&view).light(), "wall at {x}");
        kept.light() != open.light()
    };
    // Ways end after 32 tiles, and nothing is left of a wall that is gone.
    for (x, shades) in [(40, true), (43, true), (44, false)] {
        assert_eq!(walled(x), shades, "wall at {x}");
        assert!(!walled(-1));
    }
}

#[test]
fn kept_light_high_up_follows_its_height() {
    let mut view = under(sky(&[sun([-1.0, 0.0, 1.0])]));
    view.walls = walls(&[([4, 6], solid())]);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    world.frame(first, view.camera, 0).unwrap();
    for height in [24.0, 4.0, 30.0] {
        view.lighting.as_mut().unwrap().fade_height = height;
        let update = crate::WorldUpdate {
            lighting: Some(view.lighting),
            ..Default::default()
        };
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert_eq!(kept.light(), scene(&view).light(), "{height}");
    }
}

#[test]
fn rock_with_rock_around_it_shows_its_top() {
    let mut view = under(sky(&[sun([-1.0, 0.0, 1.0])]));
    view.lighting.as_mut().unwrap().fade_height = 0.0;
    let block = (4..7).flat_map(|y| (4..7).map(move |x| ([x, y], solid())));
    view.walls = walls(&block.collect::<Vec<_>>());
    near(sample(&scene(&view), [5, 5], [1, 1], 0)[0], 1.0);
}

#[test]
fn a_sky_is_checked() {
    let check = |change: &dyn Fn(&mut WorldView)| {
        let mut view = under(sky(&[sun([1.0, 1.0, 1.0])]));
        change(&mut view);
        compile(&view, SceneLimits::default()).err()
    };
    let light = |change: &dyn Fn(&mut SkyLight)| {
        check(&|view| change(view.sky.as_mut().unwrap().lights[0].as_mut().unwrap()))
    };
    let shadow = |height, radius, strength| {
        check(&|view| {
            view.objects[3].shadow = Some(Shadow {
                height,
                radius,
                strength,
            });
        })
    };
    let invalid = Some(Error::InvalidValue);
    assert_eq!(check(&|_| {}), None);
    assert_eq!(light(&|light| light.toward = [0.0; 3]), invalid);
    assert_eq!(light(&|light| light.toward[1] = f32::NAN), invalid);
    assert_eq!(light(&|light| light.next = Some([0.0; 3])), invalid);
    assert_eq!(light(&|light| light.blend = 1.5), invalid);
    assert_eq!(light(&|light| light.softness = 1.5), invalid);
    assert_eq!(light(&|light| light.color[0] = -1.0), invalid);
    assert_eq!(light(&|light| light.toward = [1e-30, 0.0, 1e-38]), None);
    assert_eq!(
        check(&|view| view.sky.as_mut().unwrap().open[0] = 3.0),
        invalid
    );
    assert_eq!(
        check(&|view| view.sky.as_mut().unwrap().wall_height = f32::NAN),
        invalid
    );
    // Without heights there is no down.
    assert_eq!(
        check(&|view| view.lighting.as_mut().unwrap().tile_height = 0.0),
        invalid
    );
    assert_eq!(check(&|view| view.lighting = None), None);
    assert_eq!(shadow(40.0, 0.5, 1.0), None);
    assert_eq!(shadow(-1.0, 0.5, 1.0), invalid);
    assert_eq!(shadow(40.0, 0.0, 1.0), invalid);
    assert_eq!(shadow(40.0, 0.5, f32::NAN), invalid);
    // Every light at the lowest angle at once.
    let mut low = under(sky(&[sun([1.0, 0.7, 1e-6]); MAXIMUM_SKY_LIGHTS]));
    add_storey(&mut low, |[x, y]| (x + y) % 2 == 0);
    assert_eq!(scene(&low).light().unwrap().size()[0] % 4, 0);
}

/// The view of [`under`], with a post on tile (4, 6) that casts a slim shadow.
fn casting(light: SkyLight) -> (WorldView, usize) {
    let mut view = under(sky(&[light]));
    let place = view.objects.len();
    let mut post = WorldObject::new(
        SemanticId(900),
        [4, 6],
        3,
        Anchor::Standing,
        view.objects[0].animation.frames[0].texture,
    );
    post.shadow = Some(Shadow {
        height: 16.0,
        radius: 0.4,
        strength: 1.0,
    });
    view.objects.push(post);
    (view, place)
}

/// How bright the middles of tiles x of row y are.
fn row(view: &WorldView, y: i64) -> [f32; 10] {
    let lit = scene(view);
    std::array::from_fn(|x| sample(&lit, [i64::try_from(x).unwrap(), y], [1, 1], 0)[0])
}

#[test]
fn shadows_start_where_the_object_is() {
    let (view, place) = casting(sun([-1.0, 0.0, 1.0]));
    let change = |change: &dyn Fn(&mut WorldObject)| {
        let mut view = view.clone();
        change(&mut view.objects[place]);
        view
    };
    let dark = |view: &WorldView, y: i64| -> Vec<usize> {
        let row = row(view, y);
        (0..10).filter(|x| row[*x] < 0.6).collect()
    };
    assert_eq!(dark(&view, 6), [5]);
    // Two tiles up, it falls two tiles farther off.
    assert_eq!(dark(&change(&|object| object.z = 32), 6), [6, 7]);
    // From the middle of three tiles.
    assert_eq!(dark(&change(&|object| object.footprint = [3, 1]), 6), [6]);
    // Moved by its offset, it casts as from the tile it seems to stand on.
    for (offset, tile) in [([8.0, 0.0], [5, 5]), ([0.0, 4.0], [5, 7])] {
        let mut moved = change(&|object| object.offset_px = offset);
        let mut there = change(&|object| object.tile = tile);
        for view in [&mut moved, &mut there] {
            view.camera.projection = Projection::Isometric {
                tile_width: 8,
                tile_height: 4,
            };
        }
        for y in 4..9 {
            assert_eq!(row(&moved, y), row(&there, y), "{offset:?} {y}");
        }
    }
    let mut above = view.clone();
    let mut there = above.clone();
    above.objects[place].offset_px = [16.0, 32.0];
    there.objects[place].tile = [5, 8];
    assert_eq!(row(&above, 8), row(&there, 8));
    assert_eq!(dark(&above, 8), [6]);
}

#[test]
fn shadows_end_and_blur_within_their_reach() {
    // An object too far up for its shadow casts none, rather than one where
    // the reach ends.
    let (mut view, place) = casting(sun([-1.0, 0.0, 0.1]));
    view.objects[place].z = 32;
    view.objects[place].tile = [-10, 6];
    assert_eq!(row(&view, 6), [1.0; 10]);
    // From the edge of its reach, it still gets here.
    let post = &mut view.objects[place];
    (post.tile, post.z) = ([-16, 6], 0);
    post.shadow.as_mut().unwrap().height = 4_096.0;
    let near_end = row(&view, 6);
    assert!(near_end[0] < 0.1 && near_end[1] > 0.99);
    // Soft light spreads a shadow, by two tiles at most.
    let tall = |softness| {
        let (mut view, place) = casting(SkyLight {
            softness,
            ..sun([-1.0, 0.0, 1.0])
        });
        let object = &mut view.objects[place];
        object.shadow.as_mut().unwrap().height = 4_096.0;
        (row(&view, 5), row(&view, 1))
    };
    let (sharp, soft) = (tall(0.0), tall(1.0));
    assert!(soft.0[8] < 0.95 && sharp.0[8] > 0.99);
    assert!(sharp.0[6] > 0.99);
    assert_eq!(soft.1, [1.0; 10]);
}

#[test]
fn objects_upstairs_shade_the_ground_below_them() {
    let (mut view, place) = casting(sun([0.0, 0.0, 1.0]));
    let there = |view: &WorldView| row(view, 6)[4];
    assert!(there(&view) > 0.9);
    // A level of its own, open but for the object.
    add_storey(&mut view, |_| false);
    view.objects[place].level = 1;
    assert!(there(&view) < 0.1);
    // Where it stands, the ground it covers stays lit.
    add_storey(&mut view, |tile| tile == [4, 6]);
    assert!(upstairs(&scene(&view), [4, 6], [1, 1], 0) > 0.9);
}

#[test]
fn a_view_has_so_many_shadows_wherever_it_looks() {
    let (mut view, place) = casting(sun([0.0, 0.0, 1.0]));
    let object = view.objects[place].clone();
    // One of radius 8 may cover 20 by 36 tiles.
    let most = u32::try_from(MAXIMUM_SHADOW_TILES / 720).unwrap();
    view.objects[place].shadow = None;
    let first = view.objects.len();
    for id in 0..=most {
        let mut object = object.clone();
        object.semantic_id = SemanticId(10_000 + id);
        object.tile = [500, 500];
        object.shadow.as_mut().unwrap().radius = 8.0;
        view.objects.push(object);
    }
    let limit = Some(Error::Scene(tilewright_scene::Error::LimitExceeded));
    let check = |view: &WorldView| compile(view, SceneLimits::default()).err();
    assert_eq!(check(&view), limit);
    // Neither with nothing in view nor on the way of a kept world.
    let mut away = view.clone();
    away.camera.center = [-500.0; 2];
    assert_eq!(check(&away), limit);
    let sky = view.sky.take();
    assert_eq!(check(&view), None);
    view.sky = sky;
    view.objects.truncate(first + most as usize);
    assert_eq!(check(&view), None);
}

/// The light on the ground of the first level, square by square of 4 × 4 tiles.
fn ground(cache: &SkyCache) -> Vec<[f32; 3]> {
    let level = &cache.levels()[0];
    (0..4)
        .flat_map(|place| level.square(place).unwrap().planes[0].clone())
        .collect()
}

#[test]
fn a_cache_keeps_what_is_in_view_and_works_ahead_in_time() {
    let wall = Wall {
        sides: [OPAQUE, 0, 0, 0],
        ..Wall::default()
    };
    let open = |light| Sky {
        open: [0.5; 3],
        ..sky(&[light])
    };
    let light = SkyLight {
        next: Some([-1.0, 0.0, 0.5]),
        ..sun([-1.0, 0.0, 1.0])
    };
    let mut inputs = SkyInputs {
        sky: open(light),
        tile_height: 16.0,
        fade_height: 16.0,
        steps: 4,
        front: &[],
        origin: [0, 0],
        size: [200, 120],
        view_tiles: 200 * 120,
        levels: vec![0],
        shown: Arc::new(Shown::all([0; 2], [200, 120], &[0])),
        faced: Vec::new(),
        tops: Arc::new(Shown::new([0; 2], [1; 2], &[])),
        storeys: vec![(0, 0.0)],
        walls: BTreeMap::from([(0, field(&[([5, 5], wall)]))]),
    };
    let mut cache = SkyCache::default();
    let chunks = 50 * 30;
    // The sun and the open sky at once, the next place over 120 frames.
    for frame in 1..=120 {
        cache.update(&inputs, Vec::new());
        assert_eq!(cache.kept(), chunks * 2 + (frame * 13).min(chunks));
    }
    // Moving on, and moving away, leave nothing behind.
    inputs.sky = open(sun([-1.0, 0.0, 0.5]));
    cache.update(&inputs, Vec::new());
    assert_eq!(cache.kept(), chunks * 2);
    inputs.origin = [400, 0];
    inputs.size = [40, 40];
    inputs.shown = Arc::new(Shown::all(inputs.origin, inputs.size, &[0]));
    cache.update(&inputs, Vec::new());
    assert_eq!(cache.kept(), 200);

    // In a wide view, shadows blend from corner to corner of a tile.
    inputs.origin = [0, 0];
    inputs.size = [8, 8];
    inputs.shown = Arc::new(Shown::all(inputs.origin, inputs.size, &[0]));
    inputs.sky = sky(&[sun([-0.4, 0.9, 0.3])]);
    let mut lit = |tiles| {
        inputs.view_tiles = tiles;
        cache.update(&inputs, Vec::new());
        ground(&cache)
    };
    let (fine, coarse) = (lit(65_536), lit(65_537));
    assert_ne!(fine, coarse);
    for tile in coarse.chunks_exact(4 * 4 * 4) {
        for corner in 0..4 {
            let [a, b, _, d] = [0, 1, 2, 3].map(|step| tile[corner * 4 + step][0]);
            assert!((a + (d - a) / 3.0 - b).abs() < 1e-5);
        }
    }
}

#[test]
fn shadows_of_slanted_and_several_suns_are_whole() {
    // Along the diagonal, a shadow is its own mirror image.
    let (mut view, place) = casting(SkyLight {
        softness: 0.1,
        ..sun([-1.0, -1.0, 1.0])
    });
    let post = &mut view.objects[place];
    post.tile = [-2, -2];
    post.shadow.as_mut().unwrap().height = 160.0;
    let lit = scene(&view);
    assert!(sample(&lit, [3, 3], [1, 1], 0)[0] < 0.75);
    let mut partly = 0;
    for tile in [[2, 3], [3, 4], [4, 5], [5, 6], [3, 5], [6, 6]] {
        for (x, y) in (0..16).map(|index| (index % 4, index / 4)) {
            let here = sample(&lit, tile, [x, y], 0)[0];
            let there = sample(&lit, [tile[1], tile[0]], [y, x], 0)[0];
            assert!((here - there).abs() < 1e-3, "{tile:?} {x} {y}");
            partly += i32::from(here > 0.35 && here < 0.95);
        }
    }
    assert!(partly > 10);

    // Two suns throw two shadows, each lit by the other sun.
    let (mut view, _) = casting(sun([-1.0, 0.0, 1.0]));
    let half = |toward| SkyLight {
        color: [0.5; 3],
        ..sun(toward)
    };
    let mut at = |lights: &[SkyLight]| {
        view.sky = Some(sky(lights));
        let lit = scene(&view);
        [[5, 6], [4, 7], [7, 7]].map(|tile| sample(&lit, tile, [1, 1], 0)[0])
    };
    let (west, north) = (half([-1.0, 0.0, 1.0]), half([0.0, -1.0, 1.0]));
    let (one, other, both) = (at(&[west]), at(&[north]), at(&[west, north]));
    assert!(one[0] < 0.1 && one[1] > 0.4 && other[0] > 0.4 && other[1] < 0.1);
    near(both[0], other[0]);
    near(both[1], one[1]);
    near(both[2], 0.5_f32.sqrt());
    // On the same ground, both shadows count.
    near(at(&[west, west])[0], 0.0);
}

#[test]
fn how_fine_the_light_is_does_not_depend_on_the_levels_in_view() {
    // A view of 64 levels must not overflow, not even in 32 bits.
    let mut inputs = SkyInputs {
        sky: sky(&[sun([-0.4, 0.9, 0.3])]),
        tile_height: 16.0,
        fade_height: 16.0,
        steps: 4,
        front: &[],
        origin: [0, 0],
        size: [8, 8],
        view_tiles: 1 << 21,
        levels: vec![0],
        shown: Arc::new(Shown::all([0; 2], [8, 8], &[0])),
        faced: Vec::new(),
        tops: Arc::new(Shown::new([0; 2], [1; 2], &[])),
        storeys: (0..64)
            .map(|level| (level, f64::from(level) * 32.0))
            .collect(),
        walls: BTreeMap::new(),
    };
    let wall = Wall {
        sides: [OPAQUE, 0, 0, 0],
        ..Wall::default()
    };
    inputs.walls = BTreeMap::from([(0, field(&[([5, 5], wall)]))]);
    let mut lit = |tiles| {
        inputs.view_tiles = tiles;
        let mut cache = SkyCache::default();
        cache.update(&inputs, Vec::new());
        ground(&cache)
    };
    let coarse = lit(1 << 21);
    // The limit with 64 levels, though one shows.
    assert_ne!(lit(1_024), coarse);
    assert_eq!(lit(1_025), coarse);
}

#[test]
fn the_ways_kept_take_only_so_much_room() {
    let wall = Wall {
        sides: [OPAQUE, 0, 0, 0],
        ..Wall::default()
    };
    let mut open = sky(&[sun([-1.0, 0.0, 1.0])]);
    open.open = [0.5; 3];
    let mut inputs = SkyInputs {
        sky: open,
        tile_height: 16.0,
        fade_height: 16.0,
        steps: 2,
        front: &[],
        origin: [0, 0],
        size: [0, 0],
        view_tiles: 1,
        levels: vec![0],
        shown: Arc::new(Shown::new([0; 2], [1; 2], &[])),
        faced: Vec::new(),
        tops: Arc::new(Shown::new([0; 2], [1; 2], &[])),
        storeys: vec![(0, 0.0)],
        walls: BTreeMap::from([(0, field(&[([5, 5], wall)]))]),
    };
    let mut cache = SkyCache::default();
    let mut rays = |size, levels: &[i16]| {
        inputs.size = size;
        inputs.levels = levels.to_vec();
        inputs.storeys = levels.iter().map(|level| (*level, 0.0)).collect();
        inputs.shown = Arc::new(Shown::all([0; 2], size, levels));
        cache.update(&inputs, Vec::new());
        cache.rays()
    };
    let (small, large) = ([256, 256], [260, 256]);
    // Four bytes for each of 13 ways and 9, from two heights of 16 tiles.
    let chunk = 4 * (13 + 9) * 2 * 16;
    let near = rays(small, &[0]);
    assert!(near > 0 && near < 100 * chunk && near.is_multiple_of(32 * 4));
    assert_eq!(rays(large, &[0]), 0);
    assert_eq!(
        rays(small, &[0]),
        0,
        "nothing is worked out again for them alone"
    );
    // They come back with a level, and go with it.
    assert_eq!(rays(small, &[1]), 0);
    assert_eq!(rays(small, &[0]), near);
    assert_eq!(rays(small, &[1]), 0);
    // All levels in view count.
    let half = [128, 256];
    assert!(rays(half, &[0, 1]) > 0);
    assert_eq!(rays(half, &[0, 1, 2]), 0);
}
