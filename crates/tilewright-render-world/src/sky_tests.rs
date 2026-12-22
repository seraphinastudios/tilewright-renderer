// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use crate::{
    Error, MAXIMUM_SKY_LIGHTS, RetainedWorld, Shadow, Sky, SkyLight, Wall, WallField, WorldView,
    compile,
    light_tests::{OPAQUE, add_storey, changes, dark, near, sample, scene, upstairs, walls},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::SceneLimits;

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
    for step in 0..160_u64 {
        let mut update = crate::WorldUpdate::default();
        match next(7) {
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
                        };
                        ([i64::from(next(12)), i64::from(next(12))], wall)
                    })
                    .collect();
                let level = i16::from(next(2) == 0);
                view.walls.insert(level, field(&tiles));
                update.walls.insert(level, Some(field(&tiles)));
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
            _ => {}
        }
        view.revision = step + 2;
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert!(kept == scene(&view), "step {step}");
    }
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
