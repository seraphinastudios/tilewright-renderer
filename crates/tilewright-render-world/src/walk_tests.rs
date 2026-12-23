// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A walk through a town: what is kept of its light, and how much of it is
//! worked out again.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::{
    AmbientField, Anchor, FogField, HeightField, Level, Light, RetainedWorld, Sky, SkyLight,
    Visibility, Wall, WallField, WorldObject, WorldUpdate, WorldView,
    light::WRITTEN,
    light_tests::{OPAQUE, changes, dark, scene, texture},
    sky::{Area, Marks, TRACED},
};
use std::sync::Arc;
use tilewright_scene::{SceneLimits, SemanticId};

/// Tiles along a side of what the fields show, and by how many they move on.
const SHOWN: i64 = 48;
const STRIDE: i64 = 8;
/// The storeys above the ground.
const ROOFS: [i16; 2] = [1, 2];

/// A town of houses of 7 by 7 tiles, every 12 tiles.
#[derive(Clone, Copy, Default)]
struct Town {
    /// The house without its roofs, as there is somebody in it.
    entered: Option<[i64; 2]>,
    /// The house whose door is open.
    open: Option<[i64; 2]>,
}

impl Town {
    fn wall(self, level: i16, [x, y]: [i64; 2]) -> Wall {
        let house = [x.div_euclid(12), y.div_euclid(12)];
        let [column, row] = [x.rem_euclid(12), y.rem_euclid(12)];
        // Those in every other row have a second storey.
        let high = house[1].rem_euclid(2) == 0;
        if column > 6 || row > 6 || level > 1 + i16::from(high) {
            return Wall::default();
        }
        if level > 0 && self.entered == Some(house) {
            return Wall::default();
        }
        let floor = if level > 0 { OPAQUE } else { 0 };
        if level > i16::from(high) {
            return Wall {
                floor,
                ..Wall::default()
            };
        }
        let sides = [row == 0, column == 6, row == 6, column == 0];
        let mut sides = sides.map(|wall| if wall { OPAQUE } else { 0 });
        if row == 6 && column == 3 && level == 0 {
            sides[2] = if self.open == Some(house) { 0 } else { OPAQUE };
        }
        if row == 0 && column == 2 {
            sides[0] = 90;
        }
        // A chimney.
        let body = if [column, row] == [5, 1] { OPAQUE } else { 0 };
        Wall { body, sides, floor }
    }
}

/// Ground on the tiles of a level around the walk.
fn ground(level: i16, there: impl Fn([i64; 2]) -> bool) -> Vec<WorldObject> {
    let all = (32..64).flat_map(|y| (28..76).map(move |x| [x, y]));
    let object = |[x, y]: [i64; 2]| {
        let id = SemanticId((i64::from(level) * 10_000 + y * 100 + x) as u32);
        WorldObject {
            level,
            ..WorldObject::new(id, [x, y], 1, Anchor::Ground, texture(16, 16))
        }
    };
    all.filter(|tile| there(*tile)).map(object).collect()
}

fn origin(walker: [f64; 2]) -> [i64; 2] {
    walker.map(|at| (at as i64 - SHOWN / 2).div_euclid(STRIDE) * STRIDE)
}

fn tiles<T>(origin: [i64; 2], tile: impl Fn([i64; 2]) -> T) -> Vec<T> {
    let all = (0..SHOWN).flat_map(|y| (0..SHOWN).map(move |x| [x, y]));
    all.map(|[x, y]| tile([origin[0] + x, origin[1] + y]))
        .collect()
}

/// Puts what a walker sees of a town into a view, and into an update for a
/// world that shows it.
fn look(view: &mut WorldView, town: Town, walker: [f64; 2], roofs: bool) -> WorldUpdate {
    let mut update = WorldUpdate::default();
    let origin = origin(walker);
    let side = SHOWN as u32;
    let levels = if roofs { &ROOFS[..] } else { &[] };
    for level in [&[0], levels].concat() {
        let field = Arc::new(WallField {
            origin,
            width: side,
            height: side,
            tiles: tiles(origin, |tile| town.wall(level, tile)),
        });
        update.walls.insert(level, Some(Arc::clone(&field)));
        view.walls.insert(level, field);
        if level > 0 && !view.levels.contains_key(&level) {
            let storey = Arc::new(Level {
                elevation: 32 * i32::from(level),
                heights: HeightField::empty(),
            });
            update.levels.insert(level, Some(Arc::clone(&storey)));
            view.levels.insert(level, storey);
        }
    }
    if !roofs {
        for level in ROOFS {
            if view.levels.remove(&level).is_some() {
                view.walls.remove(&level);
                update.levels.insert(level, None);
                update.walls.insert(level, None);
            }
        }
    }
    // Roofs show where there are any.
    for object in view.objects.extract_if(.., |object| object.level > 0) {
        update.remove(object.semantic_id);
    }
    for level in levels {
        for object in ground(*level, |tile| town.wall(*level, tile).floor > 0) {
            update.put(object.clone());
            view.objects.push(object);
        }
    }
    let ambient = Arc::new(AmbientField {
        origin,
        width: side,
        height: side,
        tiles: tiles(origin, |[x, y]| {
            let inside = x.rem_euclid(12) < 7 && y.rem_euclid(12) < 7;
            [if inside { 90 } else { 255 }; 3]
        }),
    });
    let fog = Arc::new(FogField {
        origin,
        width: side,
        height: side,
        tiles: tiles(origin, |[x, y]| match (x / 12 + y / 12) % 5 {
            0 => Visibility::Remembered,
            _ => Visibility::Visible,
        }),
    });
    update.ambient.insert(0, Some(Arc::clone(&ambient)));
    update.fog.insert(0, Some(Arc::clone(&fog)));
    view.ambient.insert(0, ambient);
    view.fog.insert(0, fog);
    let own = Light {
        height: 12.0,
        softness: 0.3,
        ..Light::new(walker, 4.0, [0.9, 0.8, 0.6])
    };
    update.lights.insert(1, Some(own));
    view.lights.insert(1, own);
    view.camera.center = walker;
    update
}

/// A view of a town under a sun and an open sky, with a lamp here and there.
fn town(steps: u32) -> WorldView {
    let mut view = dark();
    view.camera.width = 24 * 16;
    view.camera.height = 20 * 16;
    let lighting = view.lighting.as_mut().unwrap();
    lighting.tile_height = 16.0;
    lighting.steps = steps;
    let sun = SkyLight {
        softness: 0.1,
        ..SkyLight::new([-0.7, 0.4, 0.8], [0.8, 0.7, 0.5])
    };
    let mut sky = Sky {
        open: [0.3, 0.3, 0.4],
        wall_height: 32.0,
        ..Sky::default()
    };
    sky.lights[0] = Some(sun);
    view.sky = Some(sky);
    for index in 0..12 {
        let place = [f64::from(index % 4), f64::from(index / 4)].map(|at| at * 24.0 + 9.5);
        let lamp = Light {
            level: i16::from(index % 3 == 0),
            height: 20.0,
            ..Light::new(place, 5.0, [1.0, 0.7, 0.4])
        };
        view.lights.insert(10 + index, lamp);
    }
    view.objects = ground(0, |_| true);
    view
}

/// A world that shows a view of a town.
fn world(view: &mut WorldView, look: WorldUpdate) -> RetainedWorld {
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(view);
    first.sky = Some(view.sky);
    let lights = view.lights.iter().map(|(id, light)| (*id, Some(*light)));
    first.lights = lights.collect();
    first.levels = look.levels;
    first.walls = look.walls;
    first.ambient = look.ambient;
    first.fog = look.fog;
    world.frame(first, view.camera, 0).unwrap();
    world
}

/// How many tiles' light from the sky and the open sky was worked out, and how
/// many were written, since the last time.
fn work() -> [usize; 2] {
    [TRACED.take(), WRITTEN.take()]
}

#[test]
fn light_on_a_walk_is_that_of_a_fresh_view() {
    for steps in [2, 4] {
        let mut view = town(steps);
        let mut state = Town::default();
        let first = look(&mut view, state, [40.0, 44.0], true);
        let mut world = world(&mut view, first);
        for step in 0..20_u32 {
            let walker = [40.0 + f64::from(step) * 1.2, 44.0 + f64::from(step) * 0.4];
            // In and out of houses, and past where there are no roofs at all.
            state.entered = (step % 11 > 6).then_some([3, 3 + i64::from(step % 2)]);
            state.open = (step % 7 > 2).then_some([4, 4]);
            let update = look(&mut view, state, walker, step % 17 < 12);
            view.revision += 1;
            let kept = world.frame(update, view.camera, 0).unwrap();
            let fresh = scene(&view);
            assert!(kept.light() == fresh.light(), "step {step}");
            assert!(kept.quads() == fresh.quads(), "step {step}");
        }
    }
}

#[test]
fn a_walk_works_out_little_light_again() {
    let mut view = town(4);
    let mut state = Town::default();
    let mut walker = [45.0, 45.0];
    let first = look(&mut view, state, walker, true);
    work();
    let mut world = world(&mut view, first);
    let whole = work();
    // Upper levels only get light where they have roofs.
    let field = scene(&view);
    let [width, height] = field.light().unwrap().size();
    let ground = (width * height) as usize;
    assert!(whole[1] < 2 * ground, "{whole:?} of {ground}");
    work();
    let mut frame = |state: Town, walker: [f64; 2], roofs: bool| {
        let update = look(&mut view, state, walker, roofs);
        world.frame(update, view.camera, 0).unwrap();
        work()[0]
    };
    // The walker's own light moves on its own.
    walker[0] += 0.25;
    assert_eq!(frame(state, walker, true), 0);
    // A door opens.
    state.open = Some([4, 3]);
    let door = frame(state, walker, true);
    assert!((1..whole[0] / 20).contains(&door), "{door} of {whole:?}");
    // Roofs go from one house.
    state.entered = Some([4, 3]);
    let house = frame(state, walker, true);
    assert!((1..whole[0] / 3).contains(&house), "{house} of {whole:?}");
    // The fields move on, but what they show stays.
    let before = origin(walker);
    walker[0] += 4.0;
    assert_ne!(origin(walker), before);
    let step = frame(state, walker, true);
    assert!((1..whole[0] / 3).contains(&step), "{step} of {whole:?}");
    // One more level comes, with a single tile.
    let mut update = WorldUpdate::default();
    let level = Level {
        elevation: 96,
        heights: HeightField::empty(),
    };
    update.levels.insert(3, Some(Arc::new(level)));
    let field = WallField {
        origin: [46, 46],
        width: 1,
        height: 1,
        tiles: vec![Wall {
            floor: OPAQUE,
            ..Wall::default()
        }],
    };
    update.walls.insert(3, Some(Arc::new(field)));
    let camera = view.camera;
    world.frame(update, camera, 0).unwrap();
    let level = work()[0];
    assert!((1..whole[0] / 2).contains(&level), "{level} of {whole:?}");
}

#[test]
fn marks_count_the_tiles_of_any_area() {
    let marked = |[x, y]: [i64; 2]| (x * 7 + y * 5) % 11 == 0;
    let whole: Area = [[-3, 2], [9, 12]];
    let marks = Marks::new(whole, marked);
    let within = |tile: [i64; 2]| {
        [0, 1]
            .iter()
            .all(|axis| (whole[0][*axis]..=whole[1][*axis]).contains(&tile[*axis]))
    };
    let span = |from: i64| (from..from + 4).map(move |to| (from, to));
    for (left, right) in (-6..12).flat_map(span) {
        for (top, bottom) in (-1..15).flat_map(span) {
            let mut tiles = (top..=bottom).flat_map(|y| (left..=right).map(move |x| [x, y]));
            let expected = tiles.any(|tile| within(tile) && marked(tile));
            assert_eq!(marks.any([[left, top], [right, bottom]]), expected);
        }
    }
    assert!(!Marks::new([[4, 4], [3, 9]], |_| true).any([[0, 0], [20, 20]]));
}
