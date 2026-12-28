// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A walk through a town: what is kept of its light, and how much of it is
//! worked out again.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::{
    AmbientField, Anchor, Cover, Cutaway, EmitterSpec, Flicker, FogField, FogStyle, HeightField,
    Level, Light, PlacedEffect, Projection, RetainedWorld, Shadow, Sky, SkyLight, UpdateError,
    Visibility, Wall, WallField, WorldObject, WorldUpdate, WorldView, compile,
    effects_placed_tests::{placed, spot},
    land_tests::KIND,
    light::{WHOLE_SQUARES, WRITTEN},
    light_tests::{OPAQUE, changes, dark, flat, scene, side, texture},
    sky::{Area, Marks, TRACED},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{CoverAmount, CoverLook, LightField, SceneBundle, SceneLimits, SemanticId};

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
        Wall {
            body,
            sides,
            floor,
            round: 0,
        }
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
    first.cover = Some(view.cover.clone());
    let land = view.land.iter();
    first.land = land
        .map(|(level, land)| (*level, Some(Arc::clone(land))))
        .collect();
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

/// Dice that always fall the same way.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % sides
    }

    fn share(&mut self) -> f32 {
        self.roll(1_000) as f32 / 1_000.0
    }

    fn opacity(&mut self) -> u8 {
        [0, OPAQUE, OPAQUE, self.roll(256) as u8][self.roll(4) as usize]
    }

    fn wall(&mut self) -> Wall {
        if self.roll(3) > 0 {
            return Wall::default();
        }
        Wall {
            body: self.opacity(),
            sides: [0; 4].map(|_: i32| self.opacity()),
            floor: self.opacity(),
            round: [0, 0, 5, 8][self.roll(4) as usize],
        }
    }

    fn tile(&mut self) -> [i64; 2] {
        [0; 2].map(|_: i32| 24 + self.roll(48) as i64)
    }
}

/// Something that stands on a tile and casts a shadow.
fn caster(id: SemanticId, tile: [i64; 2]) -> WorldObject {
    WorldObject {
        shadow: Some(Shadow {
            height: 30.0,
            radius: 0.8,
            strength: 0.9,
        }),
        ..WorldObject::new(id, tile, 2, Anchor::Standing, texture(16, 16))
    }
}

/// Spoils an update in one of the ways that only show in the world as a whole.
fn spoil(dice: &mut Dice, view: &mut WorldView, update: &mut WorldUpdate) {
    match dice.roll(3) {
        // No ground under the tiles that are there.
        0 => {
            update.heights = Some(HeightField {
                origin: [40, 40],
                width: 1,
                height: 1,
                heights: vec![None],
            });
        }
        1 => view.camera.zoom = 0.0,
        _ => {
            let broken = Light::new([45.0, 45.0], f32::NAN, [1.0; 3]);
            update.lights.insert(500, Some(broken));
        }
    }
}

/// A level above the others comes or goes.
fn top_level(dice: &mut Dice, view: &WorldView, update: &mut WorldUpdate) {
    let there = view.levels.contains_key(&3);
    let storey = Level {
        elevation: 96,
        heights: HeightField::empty(),
    };
    let floor = dice.opacity();
    let field = WallField {
        origin: dice.tile(),
        width: 5,
        height: 4,
        tiles: vec![
            Wall {
                floor,
                ..Wall::default()
            };
            20
        ],
    };
    update.levels.insert(3, (!there).then(|| Arc::new(storey)));
    update.walls.insert(3, (!there).then(|| Arc::new(field)));
}

/// Puts something at random into an update: walls, lamps, levels, what is known
/// and how it looks, the sky, the ground or what stands on it.
fn chance(dice: &mut Dice, view: &mut WorldView, update: &mut WorldUpdate) {
    let level = dice.roll(3) as i16;
    match dice.roll(11) {
        0 | 1 => {
            let Some(field) = view.walls.get(&level) else {
                return;
            };
            let mut field = WallField::clone(field);
            for _ in 0..=dice.roll(4) {
                let at = dice.roll(field.tiles.len() as u64) as usize;
                field.tiles[at] = Wall {
                    body: dice.opacity(),
                    sides: [0; 4].map(|_: i32| dice.opacity()),
                    floor: dice.opacity(),
                    round: [0, 0, 5, 8][dice.roll(4) as usize],
                };
            }
            update.walls.insert(level, Some(Arc::new(field)));
        }
        2 | 3 => {
            let id = 10 + dice.roll(16) as u32;
            let lamp = Light {
                level,
                height: dice.share() * 40.0,
                softness: dice.share(),
                ..Light::new(
                    dice.tile().map(|at| at as f64 + 0.25),
                    1.0 + dice.share() * 6.0,
                    [dice.share(), dice.share(), dice.share()],
                )
            };
            update.lights.insert(id, (dice.roll(4) > 0).then_some(lamp));
        }
        8 => {
            // The last of the lamps goes.
            if let Some(id) = view.lights.keys().last() {
                update.lights.insert(*id, None);
            }
        }
        9 => {
            update.fog_style = Some(FogStyle {
                tint: [dice.share(), 0.5, dice.share()],
                grayscale: dice.share(),
            });
        }
        10 => {
            // Something that casts a shadow comes, moves or goes.
            let id = SemanticId(90_000 + dice.roll(2) as u32);
            let tile = [40 + dice.roll(16) as i64, 40 + dice.roll(12) as i64];
            update
                .objects
                .insert(id, (dice.roll(5) > 0).then(|| caster(id, tile)));
        }
        4 => {
            top_level(dice, view, update);
        }
        5 => {
            let mut field = FogField::clone(&view.fog[&0]);
            let at = dice.roll(field.tiles.len() as u64) as usize;
            field.tiles[at] = [Visibility::Unseen, Visibility::Visible][dice.roll(2) as usize];
            update.fog.insert(0, Some(Arc::new(field)));
            let mut field = AmbientField::clone(&view.ambient[&0]);
            let at = dice.roll(field.tiles.len() as u64) as usize;
            field.tiles[at] = [dice.roll(256) as u8; 3];
            update.ambient.insert(0, Some(Arc::new(field)));
        }
        6 => {
            let mut sky = view.sky.unwrap();
            sky.open[0] = dice.share();
            if let Some(sun) = &mut sky.lights[0] {
                sun.toward[0] = dice.share() - 0.5;
            }
            update.sky = Some(Some(sky));
        }
        _ => {
            let heights = (0..48 * 32).map(|_| match dice.roll(12) {
                0 => Some(dice.roll(20) as i32),
                _ => Some(4),
            });
            update.heights = Some(HeightField {
                origin: [28, 32],
                width: 48,
                height: 32,
                heights: heights.collect(),
            });
        }
    }
}

/// Changes a kept world at random, step by step, and compares each with a fresh
/// view. It starts in the first or the second projection, by the seed.
fn at_random(seed: u64) {
    let projections = [
        Projection::TopDown { tile_size: 16 },
        Projection::Isometric {
            tile_width: 32,
            tile_height: 16,
        },
    ];
    let projection = projections[usize::from(seed > 1)];
    let mut dice = Dice(seed * 0x9e37_79b9);
    let mut start = town(2 + seed as u32);
    start.camera.projection = projection;
    start.slope_light.strength = 0.5;
    start.lighting.as_mut().unwrap().ambient = [0.4, 0.5, 0.6];
    let first = look(&mut start, Town::default(), [48.0, 46.0], true);
    let mut world = world(&mut start, first);
    for step in 0..40 {
        let mut view = world.view();
        let mut update = WorldUpdate::default();
        for _ in 0..=dice.roll(3) {
            chance(&mut dice, &mut view, &mut update);
        }
        update.slope_light = Some(start.slope_light);
        if dice.roll(3) == 0 {
            view.camera.center[0] += f64::from(dice.share()) * 8.0 - 4.0;
        }
        if dice.roll(8) == 0 {
            view.camera.projection = projections[dice.roll(2) as usize];
        }
        if dice.roll(3) == 0 {
            // A refused frame leaves nothing behind.
            let (mut view, mut update) = (view.clone(), update.clone());
            spoil(&mut dice, &mut view, &mut update);
            let before = world.view();
            assert!(world.frame(update, view.camera, 0).is_err());
            assert!(world.view() == before, "seed {seed}, step {step}");
        }
        let kept = world.frame(update, view.camera, 0).unwrap();
        let fresh = scene(&world.view());
        assert!(kept.light() == fresh.light(), "seed {seed}, step {step}");
        assert!(kept.quads() == fresh.quads(), "seed {seed}, step {step}");
    }
}

// Two tests, so they can run side by side.
#[test]
fn whatever_changes_a_kept_world_is_a_fresh_view() {
    at_random(1);
}

#[test]
fn whatever_changes_a_kept_isometric_world_is_a_fresh_view() {
    at_random(2);
}

/// Tiles along a side of the land in [`known_at_random`].
const LAND: i64 = 10;

/// What there is of a storey of that land, whether it is known or not: walls, and the
/// share of ambient light.
type Storey = (Vec<Wall>, Vec<[u8; 3]>);

/// Puts what is known of a storey into an update: all within sight of a place, and
/// what was seen before.
fn know(update: &mut WorldUpdate, level: i16, storey: &Storey, sight: &[Visibility]) {
    let side = LAND as u32;
    let known = |place: usize| sight[place] != Visibility::Unseen;
    let walls = storey.0.iter().enumerate();
    let walls = walls.map(|(place, wall)| if known(place) { *wall } else { Wall::default() });
    let shares = storey.1.iter().enumerate();
    let shares = shares.map(|(place, share)| if known(place) { *share } else { [OPAQUE; 3] });
    let walls = WallField {
        origin: [0, 0],
        width: side,
        height: side,
        tiles: walls.collect(),
    };
    let ambient = AmbientField {
        origin: [0, 0],
        width: side,
        height: side,
        tiles: shares.collect(),
    };
    let fog = FogField {
        origin: [0, 0],
        width: side,
        height: side,
        tiles: sight.to_vec(),
    };
    update.walls.insert(level, Some(Arc::new(walls)));
    update.ambient.insert(level, Some(Arc::new(ambient)));
    update.fog.insert(level, Some(Arc::new(fog)));
}

/// Walks over land of three storeys that comes to be known tile by tile and is
/// forgotten, whose walls have tops and faces, and where walls and floors get thinner
/// and thicker and storeys rise and sink. Compares each step with a fresh view.
#[allow(clippy::too_many_lines)] // One thing that may happen after another.
fn known_at_random(seed: u64, steps: u32) {
    let mut dice = Dice(seed * 0x9e37_79b9);
    let count = (LAND * LAND) as usize;
    let mut view = dark();
    view.camera.projection = Projection::Isometric {
        tile_width: 16,
        tile_height: 8,
    };
    view.camera.center = [LAND as f64 / 2.0; 2];
    (view.camera.width, view.camera.height) = (180, 160);
    let lighting = view.lighting.as_mut().unwrap();
    lighting.ambient = [0.3, 0.2, 0.4];
    lighting.tile_height = 16.0;
    lighting.fade_height = 24.0;
    lighting.fade = 0.5;
    // Faces with light of their own, or with all of it.
    lighting.facing = seed % 2 == 1;
    let low = [1.0, 0.3, 0.15 + dice.share()];
    let mut sky = Sky {
        open: [0.4; 3],
        ..Sky::default()
    };
    sky.lights[0] = Some(SkyLight {
        softness: dice.roll(2) as f32 * 0.1,
        ..SkyLight::new(low, [1.0, 0.8, 0.6])
    });
    view.sky = Some(sky);
    view.objects.clear();
    for (level, tile) in (0..3).flat_map(|level| (0..count).map(move |tile| (level, tile))) {
        let place = [tile as i64 % LAND, tile as i64 / LAND];
        let id = |kind: usize| SemanticId(((level * 2 + kind) * count + tile + 1) as u32);
        let ground = WorldObject::new(id(0), place, 1, Anchor::Ground, texture(16, 16));
        view.objects.push(WorldObject {
            level: level as i16,
            ..ground
        });
        if dice.roll(4) == 0 {
            let wall = WorldObject::new(id(1), place, 2, Anchor::Standing, texture(16, 16));
            view.objects.push(WorldObject {
                level: level as i16,
                faces: vec![flat(32.0, true), side(dice.roll(2) as usize)],
                ..wall
            });
        }
    }
    let mut storeys: Vec<Storey> = (0..3)
        .map(|_| {
            let walls = (0..count).map(|_| dice.wall()).collect();
            let shares = (0..count).map(|_| [dice.roll(256) as u8; 3]).collect();
            (walls, shares)
        })
        .collect();
    let mut sight = vec![vec![Visibility::Unseen; count]; storeys.len()];
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.sky = Some(view.sky);
    let mut place = [LAND / 2; 2];
    let (mut elevations, mut raised) = ([0, 32, 64], [0; 3]);
    // The storeys something changed on.
    let mut work = Vec::new();
    for step in 0..steps {
        for level in 0..storeys.len() {
            // The ground is no storey.
            if level > 0 && raised != elevations {
                let storey = Level {
                    elevation: elevations[level],
                    heights: HeightField::empty(),
                };
                update.levels.insert(level as i16, Some(Arc::new(storey)));
            }
            // Upstairs is often known later, or only in part.
            if step > 0 && dice.roll(3) > 0 && !work.contains(&level) {
                continue;
            }
            let far = 1 + dice.roll(5) as i64;
            for (index, seen) in sight[level].iter_mut().enumerate() {
                let tile = [index as i64 % LAND, index as i64 / LAND];
                if (0..2).all(|axis| (tile[axis] - place[axis]).abs() <= far) {
                    *seen = Visibility::Visible;
                } else if *seen == Visibility::Visible {
                    *seen = Visibility::Remembered;
                }
            }
            know(&mut update, level as i16, &storeys[level], &sight[level]);
        }
        raised = elevations;
        work.clear();
        let kept = world
            .frame(std::mem::take(&mut update), view.camera, 0)
            .unwrap();
        let fresh = scene(&world.view());
        assert!(kept.light() == fresh.light(), "seed {seed}, step {step}");
        assert!(kept.quads() == fresh.quads(), "seed {seed}, step {step}");
        for _ in 0..=dice.roll(2) {
            let level = dice.roll(3) as usize;
            let at = dice.roll(count as u64) as usize;
            work.push(level);
            match dice.roll(9) {
                0..=2 => {
                    let axis = dice.roll(2) as usize;
                    place[axis] = (place[axis] + dice.roll(3) as i64 - 1).clamp(0, LAND - 1);
                }
                3 => storeys[level].0[at] = dice.wall(),
                4 => storeys[level].0[at].floor = dice.opacity(),
                5 => sight[level].fill(Visibility::Unseen),
                6 => {
                    let high = 24 + 8 * dice.roll(3) as i32;
                    elevations = [0, high, high + 16 * dice.roll(4) as i32];
                }
                7 => {
                    let lamp = Light {
                        level: level as i16,
                        height: dice.share() * 40.0,
                        softness: dice.share() * 0.5,
                        ..Light::new(
                            [at as i64 % LAND, at as i64 / LAND].map(|at| at as f64 + 0.5),
                            2.0 + dice.share() * 3.0,
                            [dice.share(), 1.0, dice.share()],
                        )
                    };
                    let there = dice.roll(4) > 0;
                    let id = dice.roll(4) as u32;
                    update.lights.insert(id, there.then_some(lamp));
                }
                _ => {
                    let id = SemanticId(90_000 + dice.roll(2) as u32);
                    let tile = [at as i64 % LAND, at as i64 / LAND];
                    update.put(caster(id, tile));
                }
            }
        }
        if dice.roll(6) == 0 {
            view.camera.center[0] += f64::from(dice.share()) * 4.0 - 2.0;
        }
    }
}

#[test]
fn land_that_comes_to_be_known_is_that_of_a_fresh_view() {
    for seed in 1..=3 {
        known_at_random(seed, 16);
    }
}

/// The light of the tiles of a scene's field that any quad shows, by layer and place
/// in the world: the samples of both planes.
type Seen = BTreeMap<(u16, [i64; 2]), Vec<[u16; 4]>>;

fn seen(scene: &SceneBundle) -> Seen {
    let field = scene.light().unwrap();
    let (steps, first) = (field.steps(), field.place());
    let mut seen = Seen::new();
    for light in scene.quads().iter().filter_map(|quad| quad.light) {
        let [left, top, right, bottom] = light.tiles.map(u32::from);
        for [x, y] in (top..bottom).flat_map(|y| (left..right).map(move |x| [x, y])) {
            let place = [i64::from(x) + first[0], i64::from(y) + first[1]];
            seen.entry((light.level, place)).or_insert_with(|| {
                let at = (0..2 * steps * steps).map(|index| {
                    let (raised, index) = (index / (steps * steps), index % (steps * steps));
                    let at = [x * steps + index % steps, y * steps + index / steps];
                    field.sample(u32::from(light.level) * 2 + raised, at)
                });
                at.collect()
            });
        }
    }
    seen
}

/// A town with holes in its ground at all heights, so that tiles come to show and go
/// within squares that stay: people, things over several tiles, walls with tops and
/// smoke that move over them, near and far from their own ground. Something can lie on
/// much of it.
fn holes(dice: &mut Dice, seed: u32) -> WorldView {
    let mut view = town(2 + seed % 3);
    view.camera.projection = if seed % 4 == 1 {
        Projection::TopDown { tile_size: 16 }
    } else {
        Projection::Isometric {
            tile_width: 32,
            tile_height: 16,
        }
    };
    (view.camera.width, view.camera.height) = (300, 220);
    let lighting = view.lighting.as_mut().unwrap();
    // Faces with light of their own, or with all of it.
    (lighting.facing, lighting.fade_height) = (seed.is_multiple_of(2), 32.0);
    for (id, lamp) in &mut view.lights {
        lamp.flicker = (id % 3 > 0).then_some(Flicker {
            depth: 0.5,
            millis: 90,
        });
    }
    view.objects.retain(|_| dice.roll(3) == 0);
    for object in view.objects.iter_mut().step_by(2) {
        object.cover = Some(0);
    }
    view.cover = Some(Cover {
        amounts: [CoverAmount::default(); 8],
        kinds: vec![KIND],
        look: CoverLook::default(),
    });
    view.land = (0..3).map(|level| (level, Arc::default())).collect();
    view
}

/// Something that moves about: it shows light on tiles that nothing else may show.
/// From above, its ground may have several tiles.
fn guest(dice: &mut Dice, number: u32, center: [f64; 2], above: bool) -> WorldObject {
    // Often where one was before.
    let tile = center.map(|side| (side as i64).div_euclid(6) * 6 + dice.roll(8) as i64 - 1);
    let pixels = if number % 4 == 1 { 64 } else { 16 };
    let object = WorldObject::new(
        SemanticId(80_000 + number),
        tile,
        3,
        Anchor::Standing,
        texture(pixels, pixels),
    );
    let level = dice.roll(3) as i16;
    let cover = (!number.is_multiple_of(3)).then_some(0);
    match number % 4 {
        // Between two tiles.
        0 => WorldObject {
            offset_px: [dice.share() * 16.0, dice.share() * -8.0],
            ..object
        },
        1 => WorldObject {
            footprint: [0; 2].map(|_: i32| 1 + dice.roll(5) as u16),
            level,
            ..object
        },
        2 => WorldObject {
            faces: vec![flat(32.0, true), side(0), side(1)],
            level,
            cover,
            ..object
        },
        _ => WorldObject {
            anchor: Anchor::Ground,
            footprint: [number / 8, number % 3].map(|more| 1 + more as u16 * u16::from(above)),
            level,
            cover,
            ..object
        },
    }
}

/// Only tiles that something shows are worked out. Compares their samples with those of
/// a field that has all tiles of its squares, and each kept frame with a fresh view,
/// while anything changes, with the camera at rest, on its way and far off at once.
#[allow(clippy::too_many_lines)] // One thing that may happen after another.
fn only_what_shows(seed: u32) -> [usize; 4] {
    let mut dice = Dice(u64::from(seed) * 0x2545_f491);
    let mut view = holes(&mut dice, seed);
    let above = matches!(view.camera.projection, Projection::TopDown { .. });
    let mut center = [48.5, 46.5];
    let first = look(&mut view, Town::default(), center, true);
    let mut world = world(&mut view, first);
    let mut camera = view.camera;
    let mut last = Seen::new();
    // Tiles that came to show while the camera was at rest, all that did and had
    // shown before with other light, lit ones that were left out, and quads of a kind
    // with several tiles.
    let mut counts = [0; 4];
    let mut past = Seen::new();
    for step in 0..40_u64 {
        let mut update = WorldUpdate::default();
        for _ in 0..dice.roll(3) {
            chance(&mut dice, &mut world.view(), &mut update);
        }
        for _ in 0..=dice.roll(6) {
            let number = dice.roll(24) as u32;
            let guest = guest(&mut dice, number, center, above);
            if dice.roll(4) == 0 {
                update.remove(guest.semantic_id);
            } else {
                update.put(guest);
            }
        }
        if dice.roll(3) == 0 {
            let smoke = EmitterSpec {
                lit: true,
                ..spot(6.0)
            };
            let tile = center.map(|side| side + f64::from(dice.share()) * 12.0 - 6.0);
            let smoke = PlacedEffect {
                level: dice.roll(3) as i16,
                ..placed(smoke, tile, f64::from(dice.share()) * 40.0)
            };
            let there = dice.roll(4) > 0;
            let id = dice.roll(4) as u32;
            update.effects.insert(id, there.then(|| Arc::new(smoke)));
        }
        let rests = dice.roll(3) > 0;
        if !rests {
            let far = [0.3, 1.0, 1.0, 12.0][dice.roll(4) as usize];
            for side in &mut center {
                *side = (*side + (dice.roll(3) as f64 - 1.0) * far).clamp(36.5, 60.5);
            }
            camera.center = center;
        }
        if dice.roll(2) == 0 {
            let own = Light {
                height: 12.0,
                softness: 0.3,
                ..Light::new(
                    center.map(|side| side + f64::from(dice.share())),
                    4.0,
                    [0.9, 0.8, 0.6],
                )
            };
            update.lights.insert(1, Some(own));
        }
        let at = format!("seed {seed}, step {step}");
        let kept = world.frame(update, camera, step * 40).unwrap();
        let fresh = scene(&world.view());
        assert!(kept.light() == fresh.light(), "{at}");
        assert!(kept.quads() == fresh.quads(), "{at}");
        WHOLE_SQUARES.set(true);
        let whole = scene(&world.view());
        WHOLE_SQUARES.set(false);
        assert!(kept.quads() == whole.quads(), "{at}");
        assert!(kept.particles() == whole.particles(), "{at}");
        let now = seen(&kept);
        assert!(now == seen(&whole), "{at}");
        // All others are dark, but for those of particles, which are no quads.
        let [some, all] = [&kept, &whole].map(|scene| {
            let samples = scene.light().unwrap().samples();
            samples.iter().filter(|sample| **sample != [0; 4]).count()
        });
        let shown = now.values().flatten();
        let expected = shown.filter(|sample| **sample != [0; 4]).count();
        let steps = kept.light().unwrap().steps() as usize;
        let most = expected + kept.particles().len() * 2 * steps * steps;
        assert!((expected..=most).contains(&some), "{at}");
        counts[2] += all - some;
        let lights = kept.quads().iter().filter_map(|quad| quad.light);
        let covered = lights.filter(|light| light.cover.kind().is_some());
        let wide = covered.filter(|light| light.tiles[2] - light.tiles[0] > 1);
        counts[3] += wide.count();
        for (tile, light) in &now {
            if !last.contains_key(tile) {
                counts[0] += usize::from(rests);
                counts[1] += usize::from(past.get(tile).is_some_and(|past| past != light));
            }
            past.insert(*tile, light.clone());
        }
        last = now;
    }
    counts
}

/// The same for some seeds, and enough of all that matters.
fn only_what_shows_at_random(seeds: std::ops::Range<u32>) {
    let mut counts = [0; 4];
    for seed in seeds {
        for (sum, count) in counts.iter_mut().zip(only_what_shows(seed)) {
            *sum += count;
        }
    }
    assert!(
        counts[0] > 500 && counts[1] > 200 && counts[2] > 100_000 && counts[3] > 20,
        "{counts:?}"
    );
}

// Two tests, so they can run side by side.
#[test]
fn only_tiles_that_show_have_light_and_it_is_as_if_all_had() {
    only_what_shows_at_random(1..4);
}

#[test]
fn only_tiles_that_show_have_light_in_other_towns_too() {
    only_what_shows_at_random(4..7);
}

/// How many squares with light a field has, and how many of them it shares with
/// another field, at the same place of the world.
fn shared(field: &LightField, last: &LightField) -> [usize; 2] {
    let first = |field: &LightField| field.place().map(|side| side.div_euclid(4));
    let ([across, down], from, to) = (field.squares_across(), first(field), first(last));
    let size = last.squares_across().map(i64::from);
    let mut counts = [0; 2];
    for (index, square) in (0..).zip(field.squares()) {
        let Some(square) = square else { continue };
        counts[0] += 1;
        let (level, place) = (index / (across * down), index % (across * down));
        let x = i64::from(place % across) + from[0] - to[0];
        let y = i64::from(place / across) + from[1] - to[1];
        if (0..size[0]).contains(&x) && (0..size[1]).contains(&y) {
            let place = (i64::from(level) * size[1] + y) * size[0] + x;
            let last = last.squares().get(place as usize).and_then(Option::as_ref);
            counts[1] += usize::from(last.is_some_and(|last| Arc::ptr_eq(last, square)));
        }
    }
    counts
}

/// The camera goes to all sides by whole tiles, nearer and farther, over a town
/// with walls whose tops show, where lamps flicker, somebody casts a shadow and
/// anything else may change.
#[test]
#[allow(clippy::too_many_lines)] // One walk.
fn light_that_moves_with_a_camera_is_that_of_a_fresh_view() {
    for seed in 1..=4_u32 {
        let mut dice = Dice(u64::from(seed) * 0x5851_f42d);
        let mut view = town(2 + seed % 3);
        view.camera.projection = if seed == 1 {
            Projection::TopDown { tile_size: 16 }
        } else {
            Projection::Isometric {
                tile_width: 32,
                tile_height: 16,
            }
        };
        let lighting = view.lighting.as_mut().unwrap();
        (lighting.facing, lighting.fade_height) = (true, 32.0);
        for (id, lamp) in &mut view.lights {
            lamp.flicker = (id % 3 == 0).then_some(Flicker {
                depth: 0.5,
                millis: 90,
            });
        }
        for index in 0..60 {
            let tile = [30 + index * 7 % 44, 34 + index * 5 % 28];
            view.objects.push(WorldObject {
                level: i16::from(index % 4 == 0),
                faces: vec![flat(32.0, true), side(0), side(1)],
                ..WorldObject::new(
                    SemanticId(80_000 + index as u32),
                    tile,
                    3,
                    Anchor::Standing,
                    texture(16, 16),
                )
            });
        }
        let mut center = [48.5, 46.5];
        let first = look(&mut view, Town::default(), center, true);
        let mut world = world(&mut view, first);
        let mut camera = view.camera;
        let mut last: Option<Arc<LightField>> = None;
        let mut counts = [0; 2];
        // The storey between two others, while nothing of it shows.
        let mut storey: Vec<WorldObject> = Vec::new();
        for step in 0..48_u64 {
            let mut update = WorldUpdate::default();
            if dice.roll(3) == 0 {
                chance(&mut dice, &mut world.view(), &mut update);
            }
            if dice.roll(6) == 0 {
                camera.zoom = [0.5, 1.0, 1.5, 2.0][dice.roll(4) as usize];
                camera.width = 200 + dice.roll(300) as u32;
                camera.height = 150 + dice.roll(200) as u32;
            }
            if dice.roll(5) == 0 {
                let cutaway = Cutaway {
                    tile: center.map(|side| side as i64),
                    level: 0,
                    opacity: [0.0, 0.4][dice.roll(2) as usize],
                };
                update.cutaway = Some((dice.roll(3) > 0).then_some(cutaway));
            }
            if dice.roll(6) == 0 {
                if storey.is_empty() {
                    let objects = world.view().objects;
                    storey = objects.into_iter().filter(|one| one.level == 1).collect();
                    for object in &storey {
                        update.remove(object.semantic_id);
                    }
                } else {
                    for object in storey.drain(..) {
                        update.put(object);
                    }
                }
            }
            let far = [1.0, 1.0, 1.0, 6.0][dice.roll(4) as usize];
            for side in &mut center {
                *side = (*side + (dice.roll(3) as f64 - 1.0) * far).clamp(36.5, 60.5);
            }
            camera.center = center;
            update.put(caster(
                SemanticId(95_000),
                center.map(|side| side.floor() as i64),
            ));
            let kept = world.frame(update, camera, step * 40).unwrap();
            let fresh = scene(&world.view());
            let [light, expected] = [&kept, &fresh].map(|scene| scene.light().unwrap());
            assert!(light == expected, "seed {seed}, step {step}");
            assert!(
                light.place() == expected.place(),
                "seed {seed}, step {step}"
            );
            assert!(kept.quads() == fresh.quads(), "seed {seed}, step {step}");
            // What is dark is told apart from what is not there.
            let there = |field: &LightField| -> Vec<bool> {
                field.squares().iter().map(Option::is_some).collect()
            };
            assert!(there(light) == there(expected), "seed {seed}, step {step}");
            if let Some(last) = &last {
                let [all, same] = shared(light, last);
                counts = [counts[0] + all, counts[1] + same];
            }
            last = Some(Arc::clone(light));
        }
        // Even so, many squares stay.
        assert!(counts[1] * 4 > counts[0], "{counts:?}, seed {seed}");
    }
}

/// With so many levels in view only the tiles around the camera have light of
/// their own, and those do not begin with a square.
#[test]
fn a_field_that_begins_within_a_square_is_that_of_a_fresh_view() {
    let mut view = town(2);
    view.camera.projection = Projection::TopDown { tile_size: 16 };
    (view.camera.width, view.camera.height) = (96 * 16, 96 * 16);
    let mut center = [48.5, 46.5];
    let first = look(&mut view, Town::default(), center, true);
    for level in 3..40 {
        let storey = Level {
            elevation: 64 + 4 * i32::from(level),
            heights: HeightField::empty(),
        };
        view.levels.insert(level, Arc::new(storey));
        let object = ground(level, |tile| tile == [50, 48]);
        view.objects.extend(object);
    }
    for [x, y] in [[3, 1], [92, 1], [14, 48], [3, 92], [92, 92]] {
        let id = SemanticId(70_000 + x * 2 + y);
        let tile = [x, y].map(i64::from);
        view.objects.push(WorldObject::new(
            id,
            tile,
            1,
            Anchor::Ground,
            texture(16, 16),
        ));
    }
    let mut first = first;
    first.levels = view
        .levels
        .iter()
        .map(|(level, storey)| (*level, Some(Arc::clone(storey))))
        .collect();
    let mut world = world(&mut view, first);
    let mut camera = view.camera;
    let mut within = 0;
    let mut last: Option<Arc<LightField>> = None;
    for step in 0..24_i64 {
        let mut update = WorldUpdate::default();
        // At the edge, where a step hides a part of its shadow or shows it.
        update.put(caster(SemanticId(95_000), [10, 20 + step / 6]));
        center[usize::from(step % 4 == 3)] += [1.0, 1.0, -1.0, 1.0][step as usize % 4];
        camera.center = center;
        let kept = world.frame(update, camera, 0).unwrap();
        let fresh = scene(&world.view());
        assert!(kept.light() == fresh.light(), "step {step}");
        let light = kept.light().unwrap();
        within += u32::from(light.place().iter().any(|side| side.rem_euclid(4) != 0));
        // Such a field shares its squares with the last one as any other does.
        if let Some(last) = &last {
            let [all, same] = shared(light, last);
            assert!(same * 4 > all * 3, "step {step}: {same} of {all}");
        }
        last = Some(Arc::clone(light));
    }
    assert!(within > 12, "{within}");
    // The first tile of a square goes out of sight while the field begins with
    // its last one, and shows so once the camera goes back.
    let [all, others] = [Visibility::Visible, Visibility::Unseen].map(|first| {
        let mut tiles = vec![Visibility::Visible; 64];
        tiles[36] = first;
        let field = FogField {
            origin: [8, 44],
            width: 8,
            height: 8,
            tiles,
        };
        Some(Arc::new(field))
    });
    for (x, first, fog) in [
        (55.5, 15, all),
        (55.5, 15, others.clone()),
        (52.5, 12, others),
    ] {
        let mut update = WorldUpdate::default();
        update.fog.insert(0, fog);
        camera.center = [x, 46.5];
        let kept = world.frame(update, camera, 0).unwrap();
        assert_eq!(kept.light().unwrap().place()[0], first);
        assert!(kept.light() == scene(&world.view()).light(), "at {x}");
    }
}

/// The sun leaves nothing behind, nor does other light everywhere.
#[test]
fn light_without_a_sky_or_with_other_lighting_is_that_of_a_fresh_view() {
    changed(town(2), |_| {}, |update| update.sky = Some(None));
    let view = town(2);
    let mut lighting = view.lighting.unwrap();
    lighting.ambient = [0.5, 0.2, 0.3];
    changed(
        view,
        |_| {},
        |update| update.lighting = Some(Some(lighting)),
    );
}

/// A chimney takes the light of its sides towards the viewer, which are others in
/// another projection: here more ambient light reaches its east than its south.
#[test]
fn solid_tiles_in_another_projection_are_those_of_a_fresh_view() {
    let mut view = town(2);
    // All of the sky's light is made anew then.
    view.sky = None;
    view.lighting.as_mut().unwrap().ambient = [1.0; 3];
    let mut first = look(&mut view, Town::default(), [48.5, 46.5], true);
    let mut ambient = AmbientField::clone(&view.ambient[&0]);
    ambient.tiles = tiles(ambient.origin, |[x, _]| {
        [[250, 170, 90][x.rem_euclid(3) as usize]; 3]
    });
    first.ambient.insert(0, Some(Arc::new(ambient)));
    let mut world = world(&mut view, first);
    let mut camera = view.camera;
    let isometric = Projection::Isometric {
        tile_width: 32,
        tile_height: 16,
    };
    for projection in [isometric, camera.projection] {
        camera.projection = projection;
        let kept = world.frame(WorldUpdate::default(), camera, 0).unwrap();
        assert_eq!(kept.light(), scene(&world.view()).light());
    }
}

/// A camera that goes on by a tile makes only the squares anew that come into
/// view, and one that stays makes none.
#[test]
fn a_step_shares_nearly_all_light_with_the_last_field() {
    let mut view = town(4);
    let first = look(&mut view, Town::default(), [48.5, 46.5], true);
    let mut world = world(&mut view, first);
    let mut camera = view.camera;
    let frame = |world: &mut RetainedWorld, camera| {
        let scene = world.frame(WorldUpdate::default(), camera, 0).unwrap();
        Arc::clone(scene.light().unwrap())
    };
    let mut last = frame(&mut world, camera);
    let mut places = std::collections::BTreeSet::new();
    for (x, y) in [(1.0, 0.0), (0.0, 1.0), (-1.0, 0.0), (0.0, -1.0)] {
        for _ in 0..6 {
            camera.center = [camera.center[0] + x, camera.center[1] + y];
            let light = frame(&mut world, camera);
            let [all, same] = shared(&light, &last);
            // At most a row and a column of every level.
            let [across, down] = light.squares_across();
            let new = ((across + down) * light.levels()) as usize;
            assert!(all - same <= new, "{same} of {all}");
            assert_eq!(shared(&frame(&mut world, camera), &light), [all, all]);
            places.insert(light.place());
            last = light;
        }
    }
    assert!(places.len() > 3, "{places:?}");

    // Squares that are written again and turn out the same are still the last
    // field's: here a lamp is lit that gives no light.
    let mut update = WorldUpdate::default();
    let black = Light::new(camera.center, 4.0, [0.0; 3]);
    update.lights.insert(500, Some(black));
    WRITTEN.set(0);
    let scene = world.frame(update, camera, 0).unwrap();
    assert!(WRITTEN.get() > 0);
    let last = {
        let light = scene.light().unwrap();
        let [all, same] = shared(light, &last);
        assert_eq!(all, same);
        Arc::clone(light)
    };

    // So are they if all light is made in another way that shows nowhere: here fog gets
    // another style, but all tiles are visible.
    let mut fog = FogField::clone(&world.view().fog[&0]);
    fog.tiles.fill(Visibility::Visible);
    let mut update = WorldUpdate::default();
    update.fog.insert(0, Some(Arc::new(fog)));
    let scene = world.frame(update, camera, 0).unwrap();
    assert_ne!(scene.light().unwrap(), &last);
    let last = Arc::clone(scene.light().unwrap());
    let update = WorldUpdate {
        fog_style: Some(FogStyle {
            tint: [0.2; 3],
            grayscale: 0.9,
        }),
        ..WorldUpdate::default()
    };
    WRITTEN.set(0);
    let scene = world.frame(update, camera, 0).unwrap();
    assert!(WRITTEN.get() > 0);
    let [all, same] = shared(scene.light().unwrap(), &last);
    assert_eq!(all, same);
}

/// Shows a view in a world, then changes both and expects other light, which
/// must be that of a fresh view.
fn changed(
    mut view: WorldView,
    before: impl Fn(&mut WorldUpdate),
    after: impl Fn(&mut WorldUpdate),
) {
    let first = look(&mut view, Town::default(), [45.0, 45.0], true);
    let mut world = world(&mut view, first);
    let mut update = WorldUpdate::default();
    before(&mut update);
    let old = world.frame(update, view.camera, 0).unwrap();
    let mut update = WorldUpdate::default();
    after(&mut update);
    let kept = world.frame(update, view.camera, 0).unwrap();
    assert!(kept.light() != old.light(), "the light stays");
    let fresh = scene(&world.view());
    assert!(
        kept.light() == fresh.light(),
        "the light is not that of a fresh view"
    );
    assert!(
        kept.quads() == fresh.quads(),
        "the quads are not those of a fresh view"
    );
}

#[test]
fn the_last_lamp_takes_its_light_with_it() {
    changed(
        town(2),
        |update| {
            let lamp = Light::new([45.25, 45.25], 4.0, [1.0, 0.5, 0.2]);
            update.lights.insert(u32::MAX, Some(lamp));
        },
        |update| {
            update.lights.insert(u32::MAX, None);
        },
    );
}

#[test]
fn a_level_that_moves_out_of_reach_goes_dark() {
    // Under a sky, all of the level would be worked out again anyway, and so
    // it would if it left the view.
    let mut view = town(2);
    view.sky = None;
    changed(
        view,
        |update| {
            let lamp = Light {
                level: 1,
                height: 20.0,
                ..Light::new([45.25, 50.25], 6.0, [1.0, 0.5, 0.2])
            };
            update.lights.insert(99, Some(lamp));
            // Nothing keeps it from the level above.
            update.walls.insert(1, None);
            update.walls.insert(2, None);
        },
        |update| {
            let level = Level {
                elevation: 160,
                heights: HeightField::empty(),
            };
            update.levels.insert(2, Some(Arc::new(level)));
        },
    );
}

#[test]
fn fog_fades_into_the_next_square() {
    changed(
        town(4),
        |update| {
            update.fog.insert(0, None);
        },
        |update| {
            // The first of a square of 4 by 4 tiles.
            let field = FogField {
                origin: [48, 44],
                width: 1,
                height: 1,
                tiles: vec![Visibility::Unseen],
            };
            update.fog.insert(0, Some(Arc::new(field)));
        },
    );
}

#[test]
fn ambient_light_fades_into_the_next_square() {
    let mut view = town(4);
    view.lighting.as_mut().unwrap().ambient = [0.6; 3];
    changed(
        view,
        |update| {
            update.ambient.insert(0, None);
        },
        |update| {
            // The first of a square of 4 by 4 tiles.
            let field = AmbientField {
                origin: [48, 44],
                width: 1,
                height: 1,
                tiles: vec![[20; 3]],
            };
            update.ambient.insert(0, Some(Arc::new(field)));
        },
    );
}

#[test]
fn fog_in_another_style_shows_everywhere() {
    changed(
        town(2),
        |_| {},
        |update| {
            update.fog_style = Some(FogStyle {
                tint: [0.2, 0.3, 0.9],
                grayscale: 0.1,
            });
        },
    );
}

#[test]
fn what_moves_or_goes_takes_its_shadow_with_it() {
    let id = SemanticId(90_000);
    let stand = |update: &mut WorldUpdate, tile| update.put(caster(id, tile));
    changed(
        town(2),
        |update| stand(update, [45, 45]),
        |update| stand(update, [54, 45]),
    );
    changed(
        town(2),
        |update| stand(update, [45, 45]),
        |update| update.remove(id),
    );
}

#[test]
fn another_projection_checks_every_object_again() {
    let mut view = dark();
    let wide = WorldObject {
        footprint: [2, 1],
        ..WorldObject::new(
            SemanticId(90_000),
            [3, 3],
            1,
            Anchor::Ground,
            texture(16, 16),
        )
    };
    view.objects.push(wide);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    world.frame(changes(&view), view.camera, 0).unwrap();
    // Isometric ground covers one tile each.
    let top_down = view.camera;
    view.camera.projection = Projection::Isometric {
        tile_width: 32,
        tile_height: 16,
    };
    let refused = compile(&view, SceneLimits::default()).unwrap_err();
    let update = WorldUpdate::default();
    let kept = world.frame(update.clone(), view.camera, 0);
    assert_eq!(kept.unwrap_err(), UpdateError::World(refused));
    // And the world goes on as it was.
    let kept = world.frame(update, top_down, 0).unwrap();
    assert!(
        kept.quads() == scene(&world.view()).quads(),
        "the quads are not those of a fresh view"
    );
}

#[test]
fn little_light_is_written_again() {
    let mut view = town(4);
    let mut walker = [45.0, 45.0];
    let state = Town::default();
    let first = look(&mut view, state, walker, true);
    work();
    let mut world = world(&mut view, first);
    let whole = work()[1];
    let camera = view.camera;
    let mut frame = |update: WorldUpdate| {
        world.frame(update, camera, 0).unwrap();
        work()[1]
    };
    // Nothing changed, and then only what is out of view.
    assert_eq!(frame(look(&mut view, state, walker, true)), 0);
    let mut away = WorldUpdate::default();
    away.lights
        .insert(99, Some(Light::new([500.0, 500.0], 5.0, [1.0; 3])));
    assert_eq!(frame(away), 0);
    // The walker's light only reaches the tiles around it, on each level.
    walker[0] += 0.25;
    let step = frame(look(&mut view, state, walker, true));
    assert!((1..whole / 2).contains(&step), "{step} of {whole}");
    // A lamp's colour changes what it reaches.
    let mut update = WorldUpdate::default();
    let lamp = Light {
        color: [0.2, 0.9, 0.1],
        ..view.lights[&15]
    };
    update.lights.insert(15, Some(lamp));
    let colour = frame(update);
    assert!((1..whole / 2).contains(&colour), "{colour} of {whole}");
    // One tile gets less ambient light, which its neighbours' corners share.
    let mut ambient = AmbientField::clone(&view.ambient[&0]);
    let index = (46 - ambient.origin[1]) * i64::from(ambient.width) + 46 - ambient.origin[0];
    ambient.tiles[usize::try_from(index).unwrap()] = [7; 3];
    let mut update = WorldUpdate::default();
    update.ambient.insert(0, Some(Arc::new(ambient)));
    let share = frame(update);
    assert!((1..=25).contains(&share), "{share}");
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
