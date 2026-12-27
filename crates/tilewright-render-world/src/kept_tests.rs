// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Quads that a kept world does not make again.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::{
    Anchor, Animation, AnimationFrame, Camera, CliffArt, ContactShadow, CornerRule, Error,
    FogField, FogStyle, GlowEffect, GroundPicture, HeightField, Level, Light, Lighting,
    PlacedEffect, Projection, Projector, RetainedWorld, Sky, SlopeLight, Stretch, UpdateError,
    Visibility, Water, WorldObject, WorldUpdate, compile,
    effects_placed_tests::{Random, scene},
    faces::{ObjectFace, WallTop},
    kept::{MADE, NONE_WHOLE, PLACED},
    light_tests::texture,
};
use std::sync::Arc;
use tilewright_scene::{Sampling, SceneLimits, SemanticId};

const SIDE: i64 = 36;
/// How many ground pictures a land has.
const PICTURES: u64 = 4;
/// Where the bridge begins.
const BRIDGE: i64 = 14;
const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 48,
    tile_height: 24,
};
const TOP_DOWN: Projection = Projection::TopDown { tile_size: 32 };

/// Dice that always fall the same way.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % sides
    }

    fn one_in(&mut self, sides: u64) -> bool {
        self.roll(sides) == 0
    }

    fn share(&mut self) -> f64 {
        self.roll(100_003) as f64 / 100_003.0
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.roll(all.len() as u64) as usize]
    }
}

/// Where the land lies, and in which projection.
#[derive(Clone, Copy)]
struct Land {
    projection: Projection,
    origin: [i64; 2],
}

impl Land {
    fn tile(self, dice: &mut Dice) -> [i64; 2] {
        self.origin
            .map(|first| first + dice.roll(SIDE as u64) as i64)
    }

    fn ground(self, dice: &mut Dice, tile: [i64; 2]) -> WorldObject {
        let [x, y] = [0, 1].map(|axis| tile[axis] - self.origin[axis]);
        let id = SemanticId((y * SIDE + x + 1) as u32);
        let size = match self.projection {
            Projection::Isometric { .. } => texture(48, 23),
            Projection::TopDown { .. } => texture(32, 32),
        };
        WorldObject {
            water: dice.one_in(6).then(|| Water {
                flow: [dice.share() as f32, 0.3],
                size: 0.25 + dice.share() as f32 * 3.0,
                ..Water::default()
            }),
            cliff: dice.one_in(3).then_some(CliffArt {
                texture: texture(48, 16),
                rect: None,
            }),
            ..WorldObject::new(id, tile, 0, Anchor::Ground, size)
        }
    }

    /// Ground with art of its own, or with its part of a picture.
    fn any_ground(self, dice: &mut Dice, tile: [i64; 2]) -> WorldObject {
        let mut ground = self.ground(dice, tile);
        if dice.one_in(3) {
            ground.animation.frames.clear();
            ground.picture = Some(dice.roll(PICTURES) as u16);
        }
        ground
    }

    /// A picture that lies over a few tiles, in single or double detail.
    fn picture(self, dice: &mut Dice) -> GroundPicture {
        let tile = match self.projection {
            Projection::Isometric { .. } => [48, 24],
            Projection::TopDown { .. } => [32, 32],
        };
        let tile = tile.map(|side| side * dice.pick(&[1, 2]));
        let [across, down] = [0; 2].map(|_| dice.pick(&[1, 2, 3, 8]));
        GroundPicture {
            tint: [0; 3].map(|_| dice.pick(&[1.0, 0.5, 1.4])),
            mirrored: dice.one_in(2),
            ..GroundPicture::new(texture(tile[0] * across, tile[1] * down), tile)
        }
    }

    /// Something that stands: art of any kind, or faces.
    fn thing(self, dice: &mut Dice, id: u32) -> WorldObject {
        let tile = self.tile(dice);
        let id = SemanticId(10_000 + id);
        if dice.one_in(4) {
            return WorldObject {
                faces: (0..=dice.roll(4)).map(|_| face(dice)).collect(),
                offset_px: [dice.roll(9) as f32 * 0.5, dice.roll(9) as f32],
                z: dice.roll(20) as i32,
                ..WorldObject::new(id, tile, 3, Anchor::Standing, texture(48, 48))
            };
        }
        let size = [20, 31, 64, 150].map(|side| side + dice.roll(20) as u32);
        let art = texture(dice.pick(&size), dice.pick(&size));
        let mut thing = WorldObject::new(id, tile, 3, Anchor::Standing, art);
        thing.footprint = [0; 2].map(|_| dice.pick(&[1, 1, 1, 2, 3]));
        thing.offset_px = [0; 2].map(|_| dice.share() as f32 * 30.0 - 15.0);
        thing.scale = [0; 2].map(|_| dice.pick(&[1.0, 1.0, 0.75, 1.3]));
        thing.z = dice.roll(24) as i32;
        thing.alpha = dice.pick(&[1.0, 1.0, 0.6]);
        thing.emissive = dice.one_in(6);
        thing.double_draw = dice.one_in(6);
        thing.underfoot = dice.one_in(8);
        thing.show_through = dice.pick(&[0.0, 0.0, 0.4]);
        thing.hides = !dice.one_in(8);
        if thing.show_through == 0.0 && dice.one_in(3) {
            thing.hidden_line = Some(super::HiddenLine {
                inner: [0.0, 0.0, 0.0, 0.5],
                ..super::HiddenLine::default()
            });
        }
        if dice.one_in(4) {
            thing.rotation_degrees = dice.roll(360) as f32;
        }
        if dice.one_in(3) {
            thing.contact = Some(ContactShadow {
                radius: 0.4,
                strength: 0.5,
            });
        }
        if dice.one_in(3) {
            thing.glow = Some(GlowEffect {
                color: [1.0, 0.7, 0.3, 0.8],
                radius_px: 6.0,
                pulse_millis: dice.pick(&[0, 700, 1_300]),
            });
        }
        if dice.one_in(3) {
            let second = texture(40, 90);
            thing.animation = Animation {
                phase_millis: dice.roll(900) as u32,
                ..Animation::uniform([art, second], 120, 0)
            };
            if dice.one_in(2) {
                for frame in &mut thing.animation.frames {
                    *frame = AnimationFrame {
                        pivot: Some([dice.roll(20) as f32 + 0.25, dice.roll(20) as f32]),
                        ..*frame
                    };
                }
            }
        }
        if thing.footprint == [1, 1] && self.on_bridge(tile) {
            thing.surface = u16::from(dice.one_in(2));
        }
        if thing.double_draw {
            thing.alpha = 1.0;
            thing.glow = None;
        }
        thing
    }

    fn heights(self, dice: &mut Dice) -> HeightField {
        // The field does not always reach as far as the ground.
        let first = [0; 2].map(|_| dice.roll(3) as i64 - 2);
        let side = SIDE as u32 + 3;
        let heights = (0..side * side).map(|_| Some(dice.pick(&[0, 0, 0, 0, 4, 9, 30])));
        HeightField {
            origin: [0, 1].map(|axis| self.origin[axis] + first[axis]),
            width: side,
            height: side,
            heights: heights.collect(),
        }
    }

    /// A bridge over the middle of the land, with ground only on itself.
    fn bridge(self, dice: &mut Dice) -> HeightField {
        HeightField {
            origin: self.origin.map(|first| first + BRIDGE),
            width: 8,
            height: 8,
            heights: (0..64)
                .map(|_| Some(dice.pick(&[40, 40, 44, 52])))
                .collect(),
        }
    }

    fn on_bridge(self, tile: [i64; 2]) -> bool {
        (0..2).all(|axis| (0..8).contains(&(tile[axis] - self.origin[axis] - BRIDGE)))
    }

    fn fog(self, dice: &mut Dice) -> FogField {
        let known = [
            Visibility::Visible,
            Visibility::Visible,
            Visibility::Remembered,
            Visibility::Unseen,
        ];
        FogField {
            origin: self.origin,
            width: SIDE as u32,
            height: SIDE as u32,
            tiles: (0..SIDE * SIDE).map(|_| dice.pick(&known)).collect(),
        }
    }

    fn camera(self, dice: &mut Dice) -> Camera {
        Camera {
            projection: self.projection,
            center: self
                .origin
                .map(|first| first as f64 + dice.share() * SIDE as f64),
            zoom: 1.0,
            width: 200,
            height: 141,
            sampling: Sampling::Nearest,
        }
    }

    /// A world all over this land, and the update that made it.
    fn world(self, dice: &mut Dice, things: u32) -> (RetainedWorld, WorldUpdate, Camera) {
        let camera = self.camera(dice).on_whole_pixels();
        let mut update = WorldUpdate {
            stretch: Some(Stretch {
                pixels_per_unit: 1.0,
                rule: CornerRule::Mean,
                cliff_threshold: Some(12),
                linked_corners: dice.one_in(2),
                ..Stretch::default()
            }),
            slope_light: Some(SlopeLight {
                strength: 0.6,
                ..SlopeLight::default()
            }),
            ground_layer_ranks: Some(2),
            lighting: Some(Some(Lighting {
                ambient: [0.4; 3],
                tile_height: 48.0,
                ..Lighting::default()
            })),
            heights: Some(self.heights(dice)),
            cut_at_floors: Some(true),
            ..WorldUpdate::default()
        };
        update.levels.insert(1, Some(Arc::new(storey(48))));
        update.ground_pictures = (0..PICTURES as u16)
            .map(|number| (number, Some(self.picture(dice))))
            .collect();
        for y in 0..SIDE {
            for x in 0..SIDE {
                let tile = [self.origin[0] + x, self.origin[1] + y];
                update.put(self.any_ground(dice, tile));
                if x % 9 < 3 && y % 9 < 3 {
                    let floor = self.any_ground(dice, tile);
                    update.put(WorldObject {
                        semantic_id: SemanticId(floor.semantic_id.0 + 5_000),
                        level: 1,
                        cliff: None,
                        ..floor
                    });
                }
            }
        }
        update
            .surfaces
            .insert((0, 1), Some(Arc::new(self.bridge(dice))));
        for index in 0..64 {
            let tile = [index % 8, index / 8];
            let tile = [0, 1].map(|axis| self.origin[axis] + BRIDGE + tile[axis]);
            let ground = self.any_ground(dice, tile);
            update.put(WorldObject {
                semantic_id: SemanticId(20_000 + index as u32),
                surface: 1,
                ..ground
            });
        }
        for id in 0..things {
            update.put(self.thing(dice, id));
        }
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        world.frame(update.clone(), camera, 0).unwrap();
        (world, update, camera)
    }
}

fn storey(elevation: i32) -> Level {
    Level {
        elevation,
        heights: HeightField::empty(),
    }
}

fn face(dice: &mut Dice) -> ObjectFace {
    let [low, high] = [dice.roll(10) as f32, 20.0 + dice.roll(30) as f32];
    let across = dice.pick(&[0.0, 0.5, 1.0]);
    ObjectFace {
        texture: texture(48, 48),
        rect: None,
        corners: [
            [0.0, across, high],
            [1.0, across, high],
            [1.0, across, low],
            [0.0, across, low],
        ],
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        normals: [[0.0, 1.0, 0.0]; 4],
        shade: [1.0, 0.9, 0.8, 0.7],
        alpha: 1.0,
        light_tile: [0, 1],
        wall_top: dice.one_in(4).then_some(WallTop::South),
    }
}

/// Fire, snow or the like near a camera.
fn effect(dice: &mut Dice, camera: Camera, clock: u64) -> PlacedEffect {
    let mut effect = Random(dice.roll(1 << 20)).effect();
    let points = [Some(&mut effect.place.at), effect.place.to.as_mut()];
    for point in points.into_iter().flatten() {
        for axis in 0..2 {
            point.tile[axis] += camera.center[axis] - 4.5;
        }
    }
    effect.start_millis = clock.saturating_sub(dice.roll(600));
    effect.end_millis = effect.end_millis.map(|end| clock + end);
    effect
}

/// Changes one thing of a world at random.
#[allow(clippy::too_many_lines)]
fn change(dice: &mut Dice, land: Land, world: &RetainedWorld, update: &mut WorldUpdate) {
    match dice.roll(21) {
        17.. => {
            let view = world.view();
            for _ in 0..=dice.roll(8) {
                let effect = effect(dice, view.camera, view.clock_millis);
                let effect = (!dice.one_in(6)).then(|| Arc::new(effect));
                update.effects.insert(dice.roll(16) as u32, effect);
            }
        }
        0..=2 => {
            for _ in 0..dice.roll(5) {
                let id = dice.roll(60) as u32;
                let thing = land.thing(dice, id);
                match world.object(SemanticId(10_000 + id)) {
                    Some(known) if !dice.one_in(3) => update.put(WorldObject {
                        tile: thing.tile,
                        surface: thing.surface,
                        ..known.clone()
                    }),
                    Some(known) if dice.one_in(4) => update.remove(known.semantic_id),
                    _ => update.put(thing),
                }
            }
        }
        3 => {
            // Ground comes and goes, as where a walk leads.
            for _ in 0..dice.roll(80) {
                let tile = land.tile(dice);
                let ground = land.any_ground(dice, tile);
                if dice.one_in(3) {
                    update.remove(ground.semantic_id);
                } else {
                    update.put(ground);
                }
            }
        }
        4 | 5 => {
            // One tile rises, or the whole field moves on.
            let mut heights = world.view().heights;
            if dice.one_in(4) {
                heights = land.heights(dice);
            } else {
                let at = dice.roll(heights.heights.len() as u64) as usize;
                heights.heights[at] = Some(dice.pick(&[0, 7, 25]));
            }
            update.heights = Some(heights);
        }
        6 => {
            let mut level = storey(dice.pick(&[48, 48, 40]));
            if dice.one_in(2) {
                level.heights = land.heights(dice);
            }
            update.levels.insert(1, Some(Arc::new(level)));
        }
        7 => {
            let fog = (!dice.one_in(3)).then(|| Arc::new(land.fog(dice)));
            update.fog.insert(dice.roll(2) as i16, fog);
            update.fog_style = Some(FogStyle {
                tint: [dice.share() as f32; 3],
                grayscale: 0.5,
            });
        }
        8 => {
            let light = Light::new(land.tile(dice).map(|at| at as f64), 5.0, [1.0, 0.8, 0.5]);
            update.lights.insert(dice.roll(3) as u32, Some(light));
        }
        9 => {
            update.lighting = Some((!dice.one_in(3)).then(|| Lighting {
                ambient: [dice.share() as f32; 3],
                fade_height: dice.pick(&[48.0, 60.0]),
                facing: dice.one_in(2),
                tile_height: 48.0,
                ..Lighting::default()
            }));
        }
        10 => {
            update.smooth_edges = Some(dice.one_in(2));
        }
        12 => {
            update
                .surfaces
                .insert((0, 1), Some(Arc::new(land.bridge(dice))));
            // Another one, on which nothing lies.
            let more = dice.one_in(2).then(|| Arc::new(land.bridge(dice)));
            update.surfaces.insert((0, 2), more);
        }
        11 => {
            let cutaway = crate::Cutaway {
                tile: land.tile(dice),
                level: 0,
                opacity: dice.pick(&[0.0, 0.5]),
            };
            update.cutaway = Some(dice.one_in(2).then_some(cutaway));
        }
        14 => {
            // Levels come and go, as where a camera leads.
            let (number, elevation) = dice.pick(&[(-1, -40), (2, 100), (2, 90)]);
            let level = (!dice.one_in(3)).then(|| Arc::new(storey(elevation)));
            update.levels.insert(number, level);
        }
        15 => {
            update.sky = Some((!dice.one_in(3)).then(|| Sky {
                wall_height: dice.pick(&[48.0, 30.0]),
                ..Sky::default()
            }));
        }
        16 => {
            // All ground of a kind changes, without being sent again.
            let number = dice.roll(PICTURES) as u16;
            let picture = land.picture(dice);
            update.ground_pictures.insert(number, Some(picture));
        }
        _ => {
            let stretch = world.view().stretch;
            update.stretch = Some(Stretch {
                pixels_per_unit: dice.pick(&[1.0, 0.7]),
                ..stretch
            });
            update.slope_light = Some(SlopeLight {
                strength: dice.pick(&[0.0, 0.6]),
                ..SlopeLight::default()
            });
        }
    }
}

/// Walks through a land that changes and compares every frame with a new view.
fn at_random(seed: u64, land: Land) {
    let mut dice = Dice(seed * 0x9e37_79b9);
    let (mut world, _, mut camera) = land.world(&mut dice, 60);
    let (mut clock, mut particles) = (0, 0);
    for step in 0..140 {
        let mut update = WorldUpdate::default();
        for _ in 0..dice.roll(3) {
            change(&mut dice, land, &world, &mut update);
        }
        match dice.roll(12) {
            0 => camera.zoom = dice.pick(&[1.0, 2.0, 1.5, 0.7, 1.1, 3.0]),
            1 => camera.center = land.camera(&mut dice).center,
            2 => camera.width = dice.pick(&[200, 201, 333]),
            3 => camera.sampling = dice.pick(&[Sampling::Nearest, Sampling::Linear]),
            _ => {
                camera.center[0] += dice.share() * 0.6 - 0.3;
                camera.center[1] += dice.share() * 0.6 - 0.3;
            }
        }
        // Cameras on whole pixels and others in turn.
        if step % 5 != 4 {
            camera = camera.on_whole_pixels();
        }
        if dice.one_in(12) {
            // One that is refused leaves nothing behind.
            let mut refused = update.clone();
            change(&mut dice, land, &world, &mut refused);
            refused.clear_color = Some([f32::NAN; 4]);
            assert!(world.frame(refused, camera, clock).is_err());
        }
        clock += dice.roll(200);
        let kept = world.frame(update, camera, clock).unwrap();
        let fresh = scene(&world.view());
        for (index, (kept, fresh)) in kept.quads().iter().zip(fresh.quads()).enumerate() {
            assert_eq!(kept, fresh, "seed {seed}, step {step}, quad {index}");
        }
        assert!(kept == fresh, "seed {seed}, step {step}");
        world.assert_order(&format!("seed {seed}, step {step}"));
        particles += kept.particles().len();
    }
    assert!(particles > 500, "seed {seed}: {particles}");
}

#[test]
fn kept_quads_are_those_of_a_fresh_view_from_the_side() {
    for seed in 1..4 {
        let origin = [0, 3_000_000].map(|far| if seed % 2 == 0 { far } else { -7 });
        at_random(
            seed,
            Land {
                projection: ISOMETRIC,
                origin,
            },
        );
    }
}

#[test]
fn kept_quads_are_those_of_a_fresh_view_from_above() {
    for seed in 11..14 {
        at_random(
            seed,
            Land {
                projection: TOP_DOWN,
                origin: [-9, 5],
            },
        );
    }
}

/// Both ways to make quads show the same: around their objects, and for the
/// camera as for one between pixels.
#[test]
fn placed_quads_lie_where_the_camera_sees_them() {
    let near = |a: f64, b: f64| (a - b).abs() < 1.0 / 256.0;
    let mut compared = 0;
    for (seed, projection) in [(21, ISOMETRIC), (22, TOP_DOWN)] {
        let mut dice = Dice(seed * 0x9e37_79b9);
        let origin = [-3, 40];
        let land = Land { projection, origin };
        let (world, _, _) = land.world(&mut dice, 60);
        for step in 0..60 {
            let mut view = world.view();
            // On whole pixels to the last bit.
            view.camera.center = land.tile(&mut dice).map(|at| at as f64 + 0.25);
            view.camera.zoom = dice.pick(&[1.0, 2.0, 3.0]);
            view.camera.width = dice.pick(&[300, 301]);
            view.camera.height = dice.pick(&[200, 201]);
            view.clock_millis = step * 77;
            let placed = compile(&view, SceneLimits::default()).unwrap();
            NONE_WHOLE.set(true);
            let made = compile(&view, SceneLimits::default());
            NONE_WHOLE.set(false);
            let made = made.unwrap();
            assert_eq!(placed.quads().len(), made.quads().len(), "{seed}, {step}");
            for (one, other) in placed.quads().iter().zip(made.quads()) {
                let corners = [one, other].map(|quad| quad.positions.map(|at| at.map(f64::from)));
                let ats = [one, other].map(|quad| quad.light.map(|light| light.at));
                for corner in 0..4 {
                    for axis in 0..2 {
                        let [a, b] = corners.map(|corners| corners[corner][axis]);
                        assert!(near(a, b), "{seed}, {step}: {one:?} {other:?}");
                    }
                    if let [Some(a), Some(b)] = ats {
                        let same = (0..a[corner].len())
                            .all(|axis| near(a[corner][axis].into(), b[corner][axis].into()));
                        assert!(same, "{seed}, {step}: {one:?} {other:?}");
                    }
                }
                let tiles = [one, other].map(|quad| quad.light.map(|light| light.tiles));
                assert_eq!(tiles[0], tiles[1], "{seed}, {step}");
                assert_eq!(one.semantic_id, other.semantic_id);
                assert_eq!(one.painter_order, other.painter_order);
                compared += 1;
            }
        }
    }
    assert!(compared > 20_000, "{compared}");
}

/// A frame of a walk, and how many draws were placed and made for it.
fn counted(world: &mut RetainedWorld, camera: Camera, clock: u64) -> [usize; 2] {
    PLACED.set(0);
    MADE.set(0);
    world.frame(WorldUpdate::default(), camera, clock).unwrap();
    [PLACED.get(), MADE.get()]
}

#[test]
fn a_walk_makes_only_what_comes_near() {
    let mut dice = Dice(77);
    let land = Land {
        projection: ISOMETRIC,
        origin: [0, 0],
    };
    let (mut world, _, mut camera) = land.world(&mut dice, 0);
    camera.center = [12.0, 12.0];
    camera = camera.on_whole_pixels();
    // What there was no room for is made in the next frames.
    for _ in 0..40 {
        counted(&mut world, camera, 0);
    }
    assert_eq!(counted(&mut world, camera, 0)[1], 0);
    let mut made = 0;
    for step in 0..40 {
        camera.center[0] += 0.07;
        camera = camera.on_whole_pixels();
        // Neither water nor glows take a draw to be made again.
        let [placed, new] = counted(&mut world, camera, step * 16);
        assert!(placed > 1_000, "{placed}");
        assert!(new < 60, "{new}");
        made += new;
    }
    assert!(made > 20, "{made}");
}

#[test]
fn the_ground_under_a_tile_makes_only_its_neighbours_again() {
    let mut dice = Dice(78);
    let land = Land {
        projection: ISOMETRIC,
        origin: [0, 0],
    };
    let (mut world, _, mut camera) = land.world(&mut dice, 0);
    for _ in 0..40 {
        counted(&mut world, camera, 0);
    }
    camera.sampling = Sampling::Linear;
    assert_eq!(counted(&mut world, camera, 0)[1], 0);
    let mut heights = world.view().heights;
    let place = heights.index(10, 10).unwrap();
    heights.heights[place] = Some(77);
    MADE.set(0);
    let update = WorldUpdate {
        heights: Some(heights),
        ..WorldUpdate::default()
    };
    world.frame(update, camera, 0).unwrap();
    assert!((1..40).contains(&MADE.get()), "{}", MADE.get());
    for _ in 0..4 {
        counted(&mut world, camera, 0);
    }
    // Another object in front of all others changes the place of them all.
    MADE.set(0);
    let mut update = WorldUpdate::default();
    update.remove(SemanticId(1));
    world.frame(update, camera, 0).unwrap();
    assert_eq!(MADE.get(), 0);
}

/// Every ground and thing of a land, one by one: raises each tile near it, and
/// opens or closes a hole there, and compares with a new view.
#[test]
fn ground_changes_as_far_as_objects_depend_on_it() {
    let mut dice = Dice(81);
    let land = Land {
        projection: ISOMETRIC,
        origin: [0, 0],
    };
    for linked_corners in [false, true] {
        let camera = Camera {
            center: [4.0, 4.0],
            width: 640,
            height: 480,
            ..land.camera(&mut dice)
        }
        .on_whole_pixels();
        let mut update = WorldUpdate {
            stretch: Some(Stretch {
                pixels_per_unit: 1.0,
                cliff_threshold: Some(12),
                linked_corners,
                ..Stretch::default()
            }),
            slope_light: Some(SlopeLight {
                strength: 0.6,
                ..SlopeLight::default()
            }),
            ground_layer_ranks: Some(2),
            ..WorldUpdate::default()
        };
        let flat = |heights: Vec<Option<i32>>| HeightField {
            origin: [0, 0],
            width: 9,
            height: 9,
            heights,
        };
        update.heights = Some(flat(vec![Some(0); 81]));
        // One tile of ground and a wall in the middle, and nothing else.
        let mut middle = land.ground(&mut dice, [4, 4]);
        middle.cliff = Some(CliffArt {
            texture: texture(48, 16),
            rect: None,
        });
        update.put(middle);
        update.put(WorldObject {
            footprint: [2, 1],
            ..WorldObject::new(
                SemanticId(10_000),
                [4, 4],
                3,
                Anchor::Standing,
                texture(64, 90),
            )
        });
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        world.frame(update, camera, 0).unwrap();
        // The field ends beside them, where the ground goes on at height 0,
        // or has a hole there. Two rows a cliff apart join over that ground.
        for width in [5, 9, 5] {
            let heights = (0..81).filter(|at| at % 9 < width);
            let heights = heights.map(|at| (at % 9 < 5).then_some(if at < 36 { -8 } else { 8 }));
            let field = HeightField {
                width: width as u32,
                ..flat(heights.collect())
            };
            let update = WorldUpdate {
                heights: Some(field),
                ..WorldUpdate::default()
            };
            let kept = world.frame(update, camera, 0).unwrap();
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(kept == fresh, "{linked_corners}, width {width}");
        }
        for at in (0..81).filter(|at| *at != 4 * 9 + 4) {
            for height in [Some(9), None, Some(40), Some(0)] {
                let mut heights = vec![Some(0); 81];
                heights[at] = height;
                let update = WorldUpdate {
                    heights: Some(flat(heights)),
                    ..WorldUpdate::default()
                };
                let kept = world.frame(update, camera, 0).unwrap();
                let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
                assert!(
                    kept == fresh,
                    "{linked_corners}, tile {at}, height {height:?}"
                );
            }
        }
    }
}

#[test]
fn limits_do_not_depend_on_what_is_kept() {
    let mut dice = Dice(79);
    let land = Land {
        projection: ISOMETRIC,
        origin: [0, 0],
    };
    let (world, update, camera) = land.world(&mut dice, 30);
    // The smallest limits that a new view fits in.
    let fits = |limits: SceneLimits| compile(&world.view(), limits).is_ok();
    let least = |set: fn(&mut SceneLimits, u64)| {
        let (mut low, mut high) = (0_u64, 1 << 28);
        while low + 1 < high {
            let middle = u64::midpoint(low, high);
            let mut limits = SceneLimits::default();
            set(&mut limits, middle);
            *(if fits(limits) { &mut high } else { &mut low }) = middle;
        }
        high
    };
    let sets: [fn(&mut SceneLimits, u64); 2] = [
        |limits, most| limits.maximum_raster_samples = most,
        |limits, most| limits.maximum_quads = most as usize,
    ];
    for set in sets {
        let most = least(set);
        for (limit, taken) in [(most, true), (most - 1, false)] {
            let mut limits = SceneLimits::default();
            set(&mut limits, limit);
            let mut kept = RetainedWorld::new(camera, limits);
            assert_eq!(kept.frame(update.clone(), camera, 0).is_ok(), taken);
            if !taken {
                continue;
            }
            // Wherever it looks, and with one more person it is refused again.
            for step in 0..40 {
                let mut camera = land.camera(&mut dice);
                if step % 3 != 0 {
                    camera = camera.on_whole_pixels();
                }
                // In the second one, art shows pictures whose costs nobody has
                // asked for.
                for clock in [step * 90, step * 90 + 130] {
                    kept.frame(WorldUpdate::default(), camera, clock).unwrap();
                }
                let mut more = WorldUpdate::default();
                let art = texture(60, 60);
                let tile = land.tile(&mut dice);
                more.put(WorldObject::new(
                    SemanticId(99_999),
                    tile,
                    3,
                    Anchor::Standing,
                    art,
                ));
                assert_eq!(
                    kept.frame(more, camera, step * 90 + 130),
                    Err(UpdateError::World(Error::Scene(
                        tilewright_scene::Error::LimitExceeded
                    )))
                );
            }
        }
    }
}

#[test]
fn a_camera_moved_onto_whole_pixels_is_on_them() {
    let mut dice = Dice(80);
    let sizes = [2, 3, 31, 48, 64, 255, 1_024];
    for _ in 0..40_000 {
        let reach = dice.pick(&[1.0, 100.0, 1e4, 1e6, 1e8]);
        let any = 0.01 + dice.share() as f32 * 7.9;
        let mut camera = Camera {
            projection: if dice.one_in(2) {
                Projection::Isometric {
                    tile_width: dice.pick(&sizes).max(3),
                    tile_height: dice.pick(&sizes),
                }
            } else {
                Projection::TopDown {
                    tile_size: dice.pick(&sizes),
                }
            },
            center: [0; 2].map(|_| (dice.share() - 0.5) * reach),
            zoom: dice.pick(&[1.0, 2.0, 8.0, 0.1, 0.7, 1.1, any]),
            width: 1 + dice.roll(3_000) as u32,
            height: 1 + dice.roll(3_000) as u32,
            sampling: Sampling::Nearest,
        };
        let on = |camera: Camera| {
            let view = RetainedWorld::new(camera, SceneLimits::default()).view();
            let projector = Projector::new(&view, SceneLimits::default());
            (projector.whole_pixels(&camera), projector)
        };
        let (_, raw) = on(camera);
        let center = camera.center;
        camera = camera.on_whole_pixels();
        let (corner, projector) = on(camera);
        assert!(corner.is_some(), "{camera:?} from {center:?}");
        for axis in 0..2 {
            let moved = (projector.camera_world[axis] - raw.camera_world[axis]) * raw.zoom;
            assert!(moved.abs() < 0.501, "{moved}");
        }
        // Moved again, it stays where it is, but for rounding.
        let again = camera.on_whole_pixels();
        assert_eq!(on(again).0, corner);
    }
    // One that no view takes is left alone.
    let mut camera = Land {
        projection: TOP_DOWN,
        origin: [0, 0],
    }
    .camera(&mut dice);
    camera.zoom = 0.0;
    assert_eq!(camera.on_whole_pixels(), camera);
}

/// How far from a whole pixel a camera may lie grows with its way from the
/// origin, up to where numbers are too coarse.
#[test]
fn far_cameras_count_as_whole_as_far_as_numbers_reach() {
    let on = |tile_size, zoom, center| {
        let camera = Camera {
            projection: Projection::TopDown { tile_size },
            center,
            zoom,
            width: 200,
            height: 141,
            sampling: Sampling::Nearest,
        };
        let view = RetainedWorld::new(camera, SceneLimits::default()).view();
        let projector = Projector::new(&view, SceneLimits::default());
        projector.whole_pixels(&camera).is_some()
    };
    let part = |power: i32| 2_f64.powi(-power);
    assert!(on(1, 1.0, [part(21), 0.0]));
    assert!(!on(1, 1.0, [part(19), 0.0]));
    // The largest tiles at the highest zoom, where one step of a number is
    // 1/4,096 of a pixel.
    let far = 2_f64.powi(27);
    assert!(on(1_024, 8.0, [far + part(25), far - 524_288.0]));
    assert!(!on(1_024, 8.0, [far, far]));
}

/// A centre between two pixels goes the same way all along a walk.
#[test]
fn a_walk_along_a_row_of_the_screen_stays_on_it() {
    for (zoom, height, start) in [(1.5, 5.0, 10.0), (0.5, 5.0, 10.0), (2.5, 7.0, 84.0)] {
        let up = height / 24.0;
        let mut rows = (0..=240).map(|frame| {
            let along = f64::from(frame) / 60.0;
            let camera = Camera {
                projection: ISOMETRIC,
                center: [along + 0.5 - up, start - along + 0.5 - up],
                zoom,
                width: 200,
                height: 141,
                sampling: Sampling::Nearest,
            };
            let [u, v] = camera.on_whole_pixels().center;
            ((u + v) * 12.0 * f64::from(zoom)).round() as i64
        });
        let first = rows.next().unwrap();
        assert!(rows.all(|row| row == first), "zoom {zoom}");
    }
    // Upwards on both sides of the origin, as in the browser package.
    let camera = Camera {
        projection: Projection::TopDown { tile_size: 1 },
        center: [-2.5, 2.5],
        zoom: 1.0,
        width: 200,
        height: 141,
        sampling: Sampling::Nearest,
    };
    let center = camera.on_whole_pixels().center;
    assert_eq!(center.map(|at| (at * 4.0) as i64), [-8, 12]);
}

/// A view from above of 320 by 320 pixels, or 10 by 10 tiles.
fn from_above(center: [f64; 2]) -> Camera {
    Camera {
        projection: TOP_DOWN,
        center,
        zoom: 1.0,
        width: 320,
        height: 320,
        sampling: Sampling::Nearest,
    }
}

#[test]
fn a_frame_begins_to_keep_only_so_many_quads() {
    // 1,600 tiles of one quad each, all in view, and people of five faces.
    let camera = Camera {
        width: 1_400,
        height: 1_400,
        ..from_above([20.0, 20.0])
    };
    for faces in [0, 5] {
        let mut dice = Dice(82);
        let mut update = WorldUpdate::default();
        for index in 0..1_600 {
            let tile = [index % 40, index / 40];
            let id = SemanticId(index as u32 + 1);
            let mut object = WorldObject::new(id, tile, 0, Anchor::Ground, texture(32, 32));
            if faces > 0 {
                object.anchor = Anchor::Standing;
                object.faces = (0..faces).map(|_| face(&mut dice)).collect();
            }
            update.put(object);
        }
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        world.frame(update, camera, 0).unwrap();
        for frame in 1..4 {
            let [_, quads] = world.kept();
            // The last draw that gets a place may have more quads than one.
            let most = frame * (256 + 5);
            assert!((frame * 256..=most).contains(&quads), "{faces}: {quads}");
            world.frame(WorldUpdate::default(), camera, 0).unwrap();
        }
    }
}

#[test]
fn draws_are_made_before_they_come_in_and_given_up_far_away() {
    let mut update = WorldUpdate::default();
    // One in view, one 96 pixels beside it and one 320.
    for (id, x) in [(1, 5), (2, 13), (3, 20)] {
        let ground = texture(32, 32);
        update.put(WorldObject::new(
            SemanticId(id),
            [x, 5],
            0,
            Anchor::Ground,
            ground,
        ));
    }
    let start = from_above([5.0, 5.0]);
    let mut world = RetainedWorld::new(start, SceneLimits::default());
    world.frame(update, start, 0).unwrap();
    assert_eq!(world.kept(), [3, 2]);
    // The second one comes in, and the third one comes near.
    assert_eq!(counted(&mut world, from_above([9.0, 5.0]), 0), [2, 1]);
    assert_eq!(world.kept(), [3, 3]);
    assert_eq!(counted(&mut world, from_above([16.0, 5.0]), 0), [3, 0]);
    counted(&mut world, from_above([400.0, 5.0]), 0);
    assert_eq!(world.kept(), [3, 0]);
}

/// A wall stays while the floor over it goes and comes back as another one.
#[test]
fn draws_under_floors_that_went_are_dropped() {
    let mut dice = Dice(83);
    let land = Land {
        projection: ISOMETRIC,
        origin: [0, 0],
    };
    let camera = Camera {
        center: [4.0, 4.0],
        ..land.camera(&mut dice)
    }
    .on_whole_pixels();
    let mut update = WorldUpdate {
        cut_at_floors: Some(true),
        ..WorldUpdate::default()
    };
    update.levels.insert(1, Some(Arc::new(storey(48))));
    let wall = texture(48, 90);
    update.put(WorldObject::new(
        SemanticId(1),
        [4, 4],
        3,
        Anchor::Standing,
        wall,
    ));
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    let mut most = 0;
    for id in 100..200 {
        update.remove(SemanticId(id - 1));
        let floor = WorldObject::new(SemanticId(id), [4, 4], 0, Anchor::Ground, texture(48, 23));
        update.put(WorldObject { level: 1, ..floor });
        world.frame(update, camera, 0).unwrap();
        update = WorldUpdate::default();
        most = most.max(world.kept()[0]);
    }
    // The wall, the floor, and the last pixels under it and the one before.
    assert!((3..=6).contains(&most), "{most}");
}

/// Ground that goes so far away that nobody compares it.
#[test]
fn heights_that_move_far_away_leave_the_ground_behind() {
    let mut dice = Dice(84);
    let land = Land {
        projection: ISOMETRIC,
        origin: [0, 0],
    };
    let camera = Camera {
        center: [3.0, 3.0],
        ..land.camera(&mut dice)
    }
    .on_whole_pixels();
    let field = |x| HeightField {
        origin: [x, 0],
        width: 6,
        height: 6,
        heights: vec![Some(30); 36],
    };
    let mut update = WorldUpdate {
        stretch: Some(Stretch {
            pixels_per_unit: 1.0,
            ..Stretch::default()
        }),
        heights: Some(field(0)),
        ..WorldUpdate::default()
    };
    update.put(land.ground(&mut dice, [3, 3]));
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    world.frame(update, camera, 0).unwrap();
    let update = WorldUpdate {
        heights: Some(field(500)),
        ..WorldUpdate::default()
    };
    let kept = world.frame(update, camera, 0).unwrap();
    let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
    assert!(kept == fresh, "the ground stayed as it was");
}

/// The limits look at frames of other sizes too, whose water is not shown.
#[test]
fn water_whose_pictures_have_many_sizes_runs_on() {
    for projection in [ISOMETRIC, TOP_DOWN] {
        let land = Land {
            projection,
            origin: [0, 0],
        };
        let mut dice = Dice(85);
        let camera = Camera {
            center: [3.0, 3.0],
            ..land.camera(&mut dice)
        }
        .on_whole_pixels();
        let mut update = WorldUpdate::default();
        update.put(WorldObject {
            animation: Animation::uniform(
                [[48, 24], [48, 40], [64, 32]].map(|[w, h]| texture(w, h)),
                1_000,
                0,
            ),
            water: Some(Water {
                flow: [0.4, 0.3],
                ..Water::default()
            }),
            ..land.ground(&mut dice, [3, 3])
        });
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        world.frame(update, camera, 0).unwrap();
        for clock in [100, 200, 1_100, 1_300, 2_500, 2_600] {
            let kept = world.frame(WorldUpdate::default(), camera, clock).unwrap();
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(kept == fresh, "{projection:?} at {clock}");
        }
    }
}
