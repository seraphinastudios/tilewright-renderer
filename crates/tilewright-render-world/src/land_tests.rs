// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies on ground, in kept worlds and new ones.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use crate::{
    Anchor, Camera, CliffArt, Cover, Error, FACE_PARTS, FogField, FogStyle, HeightField, LandField,
    LandPart, LandTile, Level, Lighting, Projection, RetainedWorld, TileRect, UpdateError,
    Visibility, Wall, WallField, Water, WorldObject, WorldUpdate, WorldView, compile,
    land::SQUARES, light_tests::texture,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use tilewright_scene::{
    CoverAmount, CoverJoints, CoverKind, CoverLook, CoverSquare, CoverTile, CoverWay, Quad,
    QuadCover, Sampling, SceneBundle, SceneCover, SceneLimits, SemanticId,
};

/// How far the ground goes along each side, from the first tile.
const GROUND: i64 = 44;
/// Tiles along a side of the land.
const WINDOW: i64 = 20;
const LEVELS: [i16; 3] = [-1, 0, 1];
const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 32,
    tile_height: 16,
};
const KIND: CoverKind = CoverKind {
    holds: 255,
    joints: CoverJoints::None,
    patch_share: 100,
    joint_share: 0,
    grain_share: 78,
    soft: 0,
    trodden: 0,
};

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

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.roll(all.len() as u64) as usize]
    }

    fn bytes(&mut self) -> [u8; 4] {
        [0; 4].map(|_| self.roll(256) as u8)
    }

    fn tile(&mut self) -> Option<LandTile> {
        (!self.one_in(9)).then(|| LandTile {
            open: self.pick(&[0, 255, 255, 90]),
            open_above: self.pick(&[255, 255, 30]),
            areas: [self.roll(8) as u8, self.roll(8) as u8],
            second: self.bytes(),
            place: self.bytes(),
            place_above: self.bytes(),
        })
    }

    fn cover(&mut self) -> Cover {
        Cover {
            amounts: [0; 8].map(|_| CoverAmount {
                least: self.roll(100) as u8,
                most: 255,
            }),
            kinds: vec![KIND; 2 + self.roll(2) as usize],
            look: CoverLook::default(),
        }
    }

    fn wall(&mut self) -> Wall {
        if self.one_in(8) {
            return Wall {
                body: 255,
                ..Wall::default()
            };
        }
        Wall {
            sides: [0; 4].map(|_| self.pick(&[0, 0, 0, 200, 255])),
            ..Wall::default()
        }
    }
}

fn rect(origin: [i64; 2], width: i64, height: i64) -> TileRect {
    TileRect {
        origin,
        width: width as u32,
        height: height as u32,
    }
}

fn tiles_of(area: TileRect) -> impl Iterator<Item = [i64; 2]> {
    let [x, y] = area.origin;
    let (width, height) = (i64::from(area.width), i64::from(area.height));
    (y..y + height).flat_map(move |y| (x..x + width).map(move |x| [x, y]))
}

/// A field of what `tile` says of each of these tiles.
fn field(area: TileRect, tile: impl FnMut([i64; 2]) -> Option<LandTile>) -> LandField {
    let tiles: Vec<_> = tiles_of(area).map(tile).collect();
    LandField::new(area, &tiles).unwrap()
}

fn fog(area: TileRect, mut tile: impl FnMut([i64; 2]) -> Visibility) -> Arc<FogField> {
    Arc::new(FogField {
        origin: area.origin,
        width: area.width,
        height: area.height,
        tiles: tiles_of(area).map(&mut tile).collect(),
    })
}

fn walls(area: TileRect, mut tile: impl FnMut([i64; 2]) -> Wall) -> Arc<WallField> {
    Arc::new(WallField {
        origin: area.origin,
        width: area.width,
        height: area.height,
        tiles: tiles_of(area).map(&mut tile).collect(),
    })
}

fn camera(projection: Projection, center: [i64; 2]) -> Camera {
    Camera {
        projection,
        center: center.map(|at| at as f64),
        zoom: 1.0,
        width: 260,
        height: 170,
        sampling: Sampling::Nearest,
    }
    .on_whole_pixels()
}

fn ground(tile: [i64; 2], level: i16, surface: u16, kind: Option<u8>) -> WorldObject {
    let place = (tile[1] + 50) * 200 + tile[0] + 50;
    let layer = i64::from(level + 1) * 2 + i64::from(surface);
    let id = SemanticId((layer * 40_000 + place + 1) as u32);
    WorldObject {
        level,
        surface,
        cover: kind,
        ..WorldObject::new(id, tile, 0, Anchor::Ground, texture(32, 15))
    }
}

/// Ground on three levels, and a bridge over the middle one.
fn world(projection: Projection, first: [i64; 2]) -> (RetainedWorld, Camera) {
    let camera = camera(projection, first.map(|side| side + 8));
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    let mut update = WorldUpdate {
        lighting: Some(Some(Lighting::default())),
        ground_layer_ranks: Some(1),
        ..WorldUpdate::default()
    };
    for level in [-1, 1] {
        update.levels.insert(
            level,
            Some(Arc::new(Level {
                elevation: i32::from(level) * 24,
                heights: HeightField::empty(),
            })),
        );
    }
    let bridge = rect(first.map(|side| side + 5), 9, 3);
    let heights = HeightField {
        origin: bridge.origin,
        width: bridge.width,
        height: bridge.height,
        heights: vec![Some(10); 27],
    };
    update.surfaces.insert((0, 1), Some(Arc::new(heights)));
    for tile in tiles_of(rect(first, GROUND, GROUND)) {
        let kind = [None, Some(0), Some(1)][(tile[0] + tile[1]).rem_euclid(3) as usize];
        update.put(ground(tile, 0, 0, kind));
        let [x, y] = tile.map(|side| side.rem_euclid(9));
        if x < 4 && y < 4 {
            update.put(ground(tile, 1, 0, Some(0)));
        }
        if x > 6 {
            update.put(ground(tile, -1, 0, Some(1)));
        }
    }
    for tile in tiles_of(bridge) {
        update.put(ground(tile, 0, 1, Some(1)));
    }
    world.frame(update, camera, 0).unwrap();
    (world, camera)
}

/// What a level's land should be: its area and tiles one by one.
#[derive(Clone, Default)]
struct Model {
    area: TileRect,
    tiles: BTreeMap<[i64; 2], LandTile>,
}

impl Model {
    fn lay(&mut self, area: TileRect, part: TileRect, tiles: &[Option<LandTile>]) {
        self.area = area;
        let within: Vec<_> = tiles_of(area).collect();
        self.tiles.retain(|tile, _| within.contains(tile));
        for (tile, new) in tiles_of(part).zip(tiles) {
            self.tiles.remove(&tile);
            self.tiles.extend(new.map(|new| (tile, new)));
        }
    }
}

fn unseen(view: &WorldView, level: i16, tile: [i64; 2]) -> bool {
    let fog = view.fog.get(&level);
    fog.is_some_and(|fog| fog.get(tile) == Visibility::Unseen)
}

/// The rule for one tile, worked out in the plainest way.
fn plain(view: &WorldView, level: i16, above: bool, tile: [i64; 2]) -> CoverTile {
    let known = |tile: [i64; 2]| {
        let land = view.land.get(&level)?.get(tile)?;
        (!unseen(view, level, tile)).then_some(land)
    };
    let Some(own) = known(tile) else {
        return CoverTile::default();
    };
    let wall = |tile| {
        let walls = view.walls.get(&level);
        walls.map_or_else(Wall::default, |walls| walls.get(tile))
    };
    // Whether two tiles side by side open onto each other.
    let opens = |one: [i64; 2], other: [i64; 2]| {
        let side = match [other[0] - one[0], other[1] - one[1]] {
            [0, -1] => 0,
            [1, 0] => 1,
            [0, 1] => 2,
            [-1, 0] => 3,
            _ => return false,
        };
        let (from, to) = (wall(one), wall(other));
        from.body < 255 && to.body < 255 && from.sides[side] < 255 && to.sides[(side + 2) % 4] < 255
    };
    let corner = |[right, down]: [i64; 2]| {
        let [x, y] = [tile[0] + right, tile[1] + down];
        let around = [[x - 1, y - 1], [x, y - 1], [x - 1, y], [x, y]];
        let around: Vec<_> = around
            .into_iter()
            .filter(|at| known(*at).is_some())
            .collect();
        let mut reached = if above { around.clone() } else { vec![tile] };
        for _ in 0..3 {
            for at in &around {
                if !reached.contains(at) && reached.iter().any(|from| opens(*from, *at)) {
                    reached.push(*at);
                }
            }
        }
        let open = |tile: &[i64; 2]| {
            let tile = known(*tile).unwrap();
            f64::from(if above { tile.open_above } else { tile.open })
        };
        (reached.iter().map(open).sum::<f64>() / reached.len() as f64).round() as u8
    };
    CoverTile {
        areas: own.areas,
        second: own.second,
        place: if above { own.place_above } else { own.place },
        open: [[0, 0], [1, 0], [1, 1], [0, 1]].map(corner),
    }
}

/// Checks each covered quad: that it names its kind and its own tile of the land.
/// Returns how many there are, and how many should be but have no land.
fn check(view: &WorldView, scene: &SceneBundle) -> [usize; 2] {
    let objects: BTreeMap<_, _> = view
        .objects
        .iter()
        .map(|object| (object.semantic_id, object))
        .collect();
    let mut count = [0; 2];
    let mut seen = BTreeSet::new();
    for quad in scene.quads() {
        let object = objects[&quad.semantic_id];
        let light = quad.light.as_ref();
        let kind = light.and_then(|light| light.cover.kind());
        let wanted = object.cover.filter(|_| view.cover.is_some());
        let wanted = wanted.filter(|_| view.land.contains_key(&object.level));
        assert_eq!(kind, wanted, "{:?} {}", object.tile, object.level);
        let (Some(_), Some(light)) = (kind, light) else {
            count[1] += usize::from(object.cover.is_some());
            continue;
        };
        count[0] += 1;
        let (field, cover) = (scene.light().unwrap(), scene.cover().unwrap());
        let at = [0, 1].map(|axis| i64::from(light.tiles[axis]) + field.place()[axis]);
        assert_eq!(at, object.tile);
        let above = object.surface > 0;
        if seen.insert((object.level, above, object.tile)) {
            let layer = u32::from(light.cover.layer());
            let at = [light.tiles[0], light.tiles[1]].map(u32::from);
            let mut wanted = plain(view, object.level, above, object.tile);
            let found = cover.land.tile(layer, at);
            // Nothing says anything of a square on which nothing can lie.
            if found == CoverTile::default() && wanted.open == [0; 4] {
                wanted = found;
            }
            assert_eq!(found, wanted, "{:?} {} {above}", object.tile, object.level);
        }
    }
    count
}

fn change(
    dice: &mut Dice,
    first: [i64; 2],
    models: &mut BTreeMap<i16, Model>,
    update: &mut WorldUpdate,
    kinds: usize,
) {
    let level = dice.pick(&LEVELS);
    let near = |dice: &mut Dice| first.map(|side| side + dice.roll(26) as i64 - 6);
    match dice.roll(14) {
        0 => {
            // A new land, or none.
            if dice.one_in(3) {
                models.remove(&level);
                update.land.insert(level, None);
            } else {
                let area = rect(near(dice), WINDOW - dice.roll(6) as i64, WINDOW);
                let tiles: Vec<_> = tiles_of(area).map(|_| dice.tile()).collect();
                let mut model = Model::default();
                model.lay(area, area, &tiles);
                models.insert(level, model);
                let land = LandField::new(area, &tiles).unwrap();
                update.land.insert(level, Some(Arc::new(land)));
            }
            // Parts come after whole lands.
            update.land_parts.retain(|part| part.level != level);
        }
        1..=6 => {
            // A step of a walk, or only some tiles.
            let Some(model) = models.get_mut(&level) else {
                return;
            };
            let mut area = model.area;
            for side in &mut area.origin {
                *side += dice.roll(3) as i64 - 1;
            }
            if dice.one_in(12) {
                // A jump.
                area.origin = near(dice);
            }
            let sizes = [area.width, area.height].map(u64::from);
            let from = sizes.map(|size| dice.roll(size + 1));
            let size = [0, 1].map(|axis| dice.roll(sizes[axis] - from[axis] + 1) as i64);
            let origin = [0, 1].map(|axis| area.origin[axis] + from[axis] as i64);
            let part = rect(origin, size[0], size[1]);
            let tiles: Vec<_> = tiles_of(part).map(|_| dice.tile()).collect();
            model.lay(area, part, &tiles);
            update.land_parts.push(LandPart {
                level,
                area,
                tiles: LandField::new(part, &tiles).unwrap(),
            });
        }
        7 | 8 => {
            let area = rect(near(dice), 15, 18);
            let few = dice.pick(&[2, 5, 30]);
            let new = fog(area, |_| match dice.roll(few) {
                0 => Visibility::Unseen,
                1 => Visibility::Remembered,
                _ => Visibility::Visible,
            });
            update.fog.insert(level, (!dice.one_in(4)).then_some(new));
        }
        9 => {
            let new = walls(rect(near(dice), 16, 14), |_| dice.wall());
            update.walls.insert(level, (!dice.one_in(4)).then_some(new));
        }
        10 => {
            let kind = dice.roll(kinds as u64 + 1) as usize;
            let kind = (kind < kinds).then_some(kind as u8);
            let tile = first.map(|side| side + dice.roll(20) as i64);
            update.put(ground(tile, 0, 0, kind));
        }
        11 => {
            update.fog_style = Some(FogStyle {
                tint: [dice.roll(100) as f32 / 100.0; 3],
                grayscale: 0.5,
            });
        }
        12 => {
            let light = Lighting {
                steps: 2 + dice.roll(3) as u32,
                ..Lighting::default()
            };
            update.lighting = Some((!dice.one_in(3)).then_some(light));
        }
        _ => {
            update.cover = Some((!dice.one_in(3)).then(|| {
                let mut cover = dice.cover();
                cover.kinds.resize(cover.kinds.len().max(kinds), KIND);
                cover
            }));
        }
    }
}

/// An update made wrong in one way.
fn spoilt(dice: &mut Dice, mut update: WorldUpdate, view: &WorldView) -> WorldUpdate {
    let whole = rect([0, 0], 4, 4);
    let part = |level, area, origin: [i64; 2]| LandPart {
        level,
        area,
        tiles: field(rect(origin, 1, 4), |_| Some(LandTile::default())),
    };
    match dice.roll(5) {
        0 => update.land_parts.push(part(7, whole, [0, 0])),
        1 => {
            update.land.insert(0, Some(Arc::default()));
            update.land_parts.push(part(0, whole, [3, 1]));
        }
        2 => {
            update.land.insert(0, Some(Arc::default()));
            let area = rect([i64::MAX, 0], 4, 4);
            update.land_parts.push(part(0, area, [0, 0]));
        }
        3 => {
            let cover = view.cover.clone().unwrap_or_else(|| dice.cover());
            update.put(ground([1, 1], 0, 0, Some(cover.kinds.len() as u8)));
            update.cover = Some(Some(cover));
        }
        _ => update.clear_color = Some([f32::NAN; 4]),
    }
    update
}

/// Walks through a land that changes. Each frame is that of a new view, what was
/// sent in parts is what was meant, and what is refused leaves nothing behind.
fn at_random(seed: u64, projection: Projection, first: [i64; 2]) {
    let mut dice = Dice(seed * 0x9e37_79b9);
    let (mut world, mut camera) = world(projection, first);
    let mut models = BTreeMap::new();
    let [mut covered, mut bare, mut refused] = [0; 3];
    for step in 0..160 {
        let mut update = WorldUpdate::default();
        let mut next = models.clone();
        // Kinds that stay in use must stay.
        let kinds = 2;
        if step == 0 {
            update.cover = Some(Some(dice.cover()));
        }
        for _ in 0..=dice.roll(3) {
            change(&mut dice, first, &mut next, &mut update, kinds);
        }
        camera.center = camera
            .center
            .map(|side| side + dice.roll(5) as f64 * 0.25 - 0.5);
        camera.zoom = dice.pick(&[1.0, 1.0, 1.0, 2.0]);
        camera = camera.on_whole_pixels();
        if dice.one_in(3) {
            let before = world.view();
            let wrong = spoilt(&mut dice, update.clone(), &before);
            let error = world.frame(wrong, camera, step).unwrap_err();
            let known = [
                Error::InvalidValue,
                Error::Scene(tilewright_scene::Error::InvalidValue),
            ];
            assert!(
                known.map(UpdateError::World).contains(&error),
                "{seed}, {step}: {error:?}"
            );
            assert!(world.view() == before, "{seed}, {step}");
            refused += 1;
        }
        let kept = world.frame(update, camera, step).unwrap();
        models = next;
        let view = world.view();
        let fresh = compile(&view, SceneLimits::default()).unwrap();
        assert!(kept.cover() == fresh.cover(), "{seed}, {step}");
        assert!(kept == fresh, "{seed}, {step}");
        assert_eq!(view.land.len(), models.len());
        for (level, model) in &models {
            let land = &view.land[level];
            assert_eq!(land.area(), model.area);
            let wide = rect(first.map(|side| side - 12), 60, 60);
            for tile in tiles_of(wide) {
                assert_eq!(land.get(tile), model.tiles.get(&tile).copied());
            }
            // The same tiles sent at once make the same land.
            let whole = field(model.area, |tile| model.tiles.get(&tile).copied());
            assert_eq!(**land, whole);
        }
        let [with, without] = check(&view, &kept);
        covered += with;
        bare += without;
    }
    assert!(covered > 3_000 && bare > 500, "{seed}: {covered} {bare}");
    assert!(refused > 30, "{seed}: {refused}");
}

#[test]
fn kept_land_is_that_of_a_fresh_view_from_the_side() {
    for (seed, first) in [(1, [0, 0]), (2, [-31, 7]), (3, [2, -900_001])] {
        at_random(seed, ISOMETRIC, first.map(|side: i64| side.max(-45)));
    }
}

#[test]
fn kept_land_is_that_of_a_fresh_view_from_above() {
    for (seed, first) in [(4, [-3, -5]), (5, [9, 1])] {
        at_random(seed, Projection::TopDown { tile_size: 24 }, first);
    }
}

/// A world with land that is open all over, and something on it.
fn snowed(level_walls: bool) -> (RetainedWorld, Camera) {
    let (mut world, camera) = world(ISOMETRIC, [0, 0]);
    let mut update = WorldUpdate {
        cover: Some(Some(Dice(9).cover())),
        ..WorldUpdate::default()
    };
    let area = rect([-4, -4], 40, 40);
    for level in LEVELS {
        let land = field(area, |_| {
            Some(LandTile {
                open: 255,
                open_above: 255,
                ..LandTile::default()
            })
        });
        update.land.insert(level, Some(Arc::new(land)));
        update
            .fog
            .insert(level, Some(fog(area, |_| Visibility::Visible)));
        if level_walls {
            update
                .walls
                .insert(level, Some(walls(area, |_| Wall::default())));
        }
    }
    world.frame(update, camera, 0).unwrap();
    (world, camera)
}

/// The land of a frame, and how many of its squares were worked out for it.
fn worked(
    world: &mut RetainedWorld,
    update: WorldUpdate,
    camera: Camera,
) -> (Arc<SceneCover>, usize) {
    SQUARES.set(0);
    let scene = world.frame(update, camera, 0).unwrap();
    (Arc::clone(scene.cover().unwrap()), SQUARES.get())
}

#[test]
fn only_what_changes_the_land_is_worked_out() {
    let (mut world, mut camera) = snowed(true);
    let (first, count) = worked(&mut world, WorldUpdate::default(), camera);
    assert_eq!(count, 0);
    let area = rect([-4, -4], 40, 40);
    // Fog that grows stronger, and tiles that are remembered or in sight.
    for step in 0..12 {
        let known = |[x, y]: [i64; 2]| match (x + y + step) % 5 {
            0 => Visibility::Remembered,
            _ => Visibility::Visible,
        };
        let mut update = WorldUpdate {
            fog_style: Some(FogStyle {
                tint: [step as f32 / 12.0; 3],
                grayscale: 0.1,
            }),
            lighting: Some(Some(Lighting {
                ambient: [step as f32 / 12.0; 3],
                ..Lighting::default()
            })),
            ..WorldUpdate::default()
        };
        // It grows, too, and doors that let some light through say nothing.
        let mut cover = world.view().cover.unwrap();
        cover.amounts[0].least = step as u8;
        update.cover = Some(Some(cover));
        for level in LEVELS {
            update.fog.insert(level, Some(fog(area, known)));
            let door = |_| Wall {
                sides: [step as u8; 4],
                floor: 255,
                body: 3,
            };
            update.walls.insert(level, Some(walls(area, door)));
        }
        let (next, count) = worked(&mut world, update, camera);
        assert_eq!(count, 0);
        assert!(Arc::ptr_eq(&next.land, &first.land));
        assert_eq!(next.amounts[0].least, step as u8);
    }
    // The same land sent again, as a page does that keeps no account.
    let mut update = WorldUpdate::default();
    let same = field(area, |tile| world.view().land[&0].get(tile));
    update.land.insert(0, Some(Arc::new(same)));
    let (next, count) = worked(&mut world, update, camera);
    assert_eq!(count, 0);
    assert!(Arc::ptr_eq(&next.land, &first.land));
    // One tile: its square, and those that its corners touch.
    for (tile, squares) in [([5, 6], 1), ([4, 6], 2), ([8, 8], 4)] {
        let update = WorldUpdate {
            land_parts: vec![LandPart {
                level: 0,
                area,
                tiles: field(rect(tile, 1, 1), |_| Some(LandTile::default())),
            }],
            ..WorldUpdate::default()
        };
        let (_, count) = worked(&mut world, update, camera);
        assert_eq!(count, squares, "{tile:?}");
    }
    // A camera that moves on keeps what it has.
    let (_, all) = {
        let (mut world, camera) = snowed(true);
        world.land_forgotten();
        worked(&mut world, WorldUpdate::default(), camera)
    };
    camera.center[0] += 4.0;
    let (_, count) = worked(&mut world, WorldUpdate::default(), camera.on_whole_pixels());
    assert!(count > 0 && count < all / 3, "{count} of {all}");
}

#[test]
fn rooms_that_nobody_has_seen_leave_no_trace() {
    // A room behind walls, one without any, and one below a floor in sight.
    let area = rect([-4, -4], 40, 40);
    let room = |[x, y]: [i64; 2]| (6..11).contains(&x) && (6..10).contains(&y) || (x, y) == (13, 9);
    let below = |[x, y]: [i64; 2]| (3..12).contains(&x) && (2..14).contains(&y);
    let hidden = |level: i16, tile| match level {
        0 => room(tile),
        -1 => below(tile),
        _ => false,
    };
    let view = |inside: Option<LandTile>, wall: Wall, shown: bool| {
        let (world, _) = snowed(true);
        let mut view = world.view();
        for level in LEVELS {
            let seen = |tile| {
                if hidden(level, tile) && !shown {
                    Visibility::Unseen
                } else {
                    Visibility::Visible
                }
            };
            view.fog.insert(level, fog(area, seen));
            let known = view.land[&level].clone();
            let land = |tile| {
                if hidden(level, tile) {
                    inside
                } else {
                    known.get(tile)
                }
            };
            view.land.insert(level, Arc::new(field(area, land)));
            let own = |tile| {
                if hidden(level, tile) {
                    wall
                } else {
                    Wall::default()
                }
            };
            view.walls.insert(level, walls(area, own));
        }
        view
    };
    let open = LandTile {
        open: 255,
        open_above: 255,
        ..LandTile::default()
    };
    let closed = LandTile::default();
    let other = LandTile {
        areas: [3, 5],
        second: [9; 4],
        place: [200; 4],
        place_above: [100; 4],
        ..open
    };
    let solid = Wall {
        body: 255,
        ..Wall::default()
    };
    let shut = Wall {
        sides: [255; 4],
        ..Wall::default()
    };
    let covers = |shown: bool| {
        let rooms = [None, Some(open), Some(closed), Some(other)];
        let walls = [Wall::default(), solid, shut];
        let mut scenes = Vec::new();
        for (inside, wall) in rooms
            .into_iter()
            .flat_map(|room| walls.map(|wall| (room, wall)))
        {
            let view = view(inside, wall, shown);
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let [covered, _] = check(&view, &scene);
            assert!(covered > 100);
            scenes.push(scene.cover().unwrap().land.clone());
        }
        scenes
    };
    let unseen = covers(false);
    for land in &unseen {
        assert_eq!(**land, *unseen[0]);
        // Not a byte of it, nor a rim around it.
        let squares = land.squares().iter().flatten();
        for tile in squares.flat_map(CoverSquare::tiles) {
            assert!(tile.open == [255; 4] || *tile == CoverTile::default());
            assert_eq!(
                (tile.areas, tile.second, tile.place),
                ([0; 2], [0; 4], [0; 4])
            );
        }
    }
    // Seen, they do show.
    let seen = covers(true);
    assert!(seen.iter().filter(|land| **land == seen[0]).count() < 4);
}

#[test]
fn fields_and_parts_are_checked() {
    let tile = Some(LandTile::default());
    let area = rect([0, 0], 3, 2);
    let invalid = Err(Error::InvalidValue);
    let limit = Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    assert!(LandField::new(area, &[tile; 6]).is_ok());
    assert_eq!(LandField::new(area, &[tile; 5]), invalid);
    let huge = TileRect {
        origin: [0, 0],
        width: u32::MAX,
        height: u32::MAX,
    };
    assert_eq!(LandField::new(huge, &[]), invalid);
    assert_eq!(LandField::new(rect([1 << 60, 0], 1, 1), &[tile]), invalid);
    let wrong = Some(LandTile {
        areas: [0, 8],
        ..LandTile::default()
    });
    assert_eq!(LandField::new(rect([0, 0], 1, 1), &[wrong]), invalid);
    let land = LandField::new(area, &[tile; 6]).unwrap();
    assert_eq!(land.with(huge, &LandField::default()), limit);
    assert_eq!(land.with(rect([1, 0], 3, 2), &land), invalid);
    // Not one of nothing, wherever that lies.
    let none = LandField::new(rect([900, 900], 0, 4), &[]).unwrap();
    assert!(land.with(area, &none).is_ok());
    let few = land.with(rect([2, 1], 1, 1), &none).unwrap();
    assert_eq!(
        [few.get([2, 1]), few.get([1, 1]), few.get([2, 0])],
        [tile, None, None]
    );
    // What was forgotten does not come back.
    assert_eq!(few.with(area, &none).unwrap().get([1, 1]), None);
}

/// A world of 12 x 12 tiles, three squares a side, that is all in view and lies on
/// a wider land.
fn small(dice: &mut Dice, around: TileRect) -> (RetainedWorld, Camera) {
    let mut camera = camera(ISOMETRIC, [6, 6]);
    (camera.width, camera.height) = (480, 260);
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    let mut update = WorldUpdate {
        cover: Some(Some(dice.cover())),
        ..WorldUpdate::default()
    };
    let land = field(around, |_| dice.tile());
    update.land.insert(0, Some(Arc::new(land)));
    for tile in tiles_of(rect([0, 0], 12, 12)) {
        update.put(ground(tile, 0, 0, Some(0)));
    }
    world.frame(update, camera, 0).unwrap();
    (world, camera)
}

/// One side of a wall, one tile or one edge of a field changes at a time, and
/// nothing else hides that a square beside it was not worked out anew.
#[test]
fn one_small_change_shows_wherever_it_is() {
    let around = rect([-3, -3], 18, 18);
    for seed in 1..=3 {
        let mut dice = Dice(seed * 0x9e37_79b9);
        let (mut world, camera) = small(&mut dice, around);
        let mut unseen = BTreeSet::new();
        let mut built = BTreeMap::<_, Wall>::new();
        let mut areas = [around; 2];
        let [mut changed, mut squares] = [0; 2];
        let mut last = None;
        for step in 0..300 {
            // The tiles beside the ground count too.
            let tile = [0; 2].map(|_| dice.roll(14) as i64 - 1);
            let wall = built.entry(tile).or_default();
            match dice.roll(8) {
                0 | 1 => wall.sides[dice.roll(4) as usize] ^= 255,
                2 => wall.body ^= 255,
                3 | 4 => {
                    if !unseen.remove(&tile) {
                        unseen.insert(tile);
                    }
                }
                _ => {
                    let first = [0; 2].map(|_| dice.roll(5) as i64 - 3);
                    let size = [0; 2].map(|_| dice.roll(5) as i64 + 10);
                    areas[dice.roll(2) as usize] = rect(first, size[0], size[1]);
                }
            }
            let mut update = WorldUpdate::default();
            let seen = |tile| {
                if unseen.contains(&tile) {
                    Visibility::Unseen
                } else {
                    Visibility::Visible
                }
            };
            let wall = |tile| built.get(&tile).copied().unwrap_or_default();
            update.fog.insert(0, Some(fog(areas[0], seen)));
            update.walls.insert(0, Some(walls(areas[1], wall)));
            SQUARES.set(0);
            let kept = world.frame(update, camera, step).unwrap();
            squares += SQUARES.get();
            let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
            assert!(kept == fresh, "{seed}, {step}");
            let land = kept.cover().map(|cover| Arc::clone(&cover.land));
            changed += usize::from(last.replace(land.clone()) != Some(land));
        }
        // Of 9 squares.
        assert!(changed > 100 && squares < 300 * 4, "{changed} {squares}");
    }
}

/// Whether an update is taken never depends on what is in view.
#[test]
fn covers_and_lands_are_checked_out_of_view_too() {
    let (mut world, camera) = snowed(false);
    let far = Camera {
        center: [900.0, 900.0],
        ..camera
    };
    let cover = world.view().cover.unwrap();
    let limit = Error::Scene(tilewright_scene::Error::LimitExceeded);
    let half = TileRect {
        origin: [0, 0],
        width: 1 << 10,
        height: 1 << 11,
    };
    let half = Arc::new(
        LandField::default()
            .with(half, &LandField::default())
            .unwrap(),
    );
    for camera in [far, camera] {
        world.frame(WorldUpdate::default(), camera, 0).unwrap();
        let before = world.view();
        let refused = |world: &mut RetainedWorld, update, error: Error| {
            assert_eq!(
                world.frame(update, camera, 0),
                Err(UpdateError::World(error))
            );
            assert_eq!(world.view(), before);
        };
        for wrong in [
            CoverKind {
                patch_share: 1,
                ..KIND
            },
            CoverKind {
                patch_share: 90,
                joint_share: 10,
                ..KIND
            },
        ] {
            let cover = Cover {
                kinds: vec![KIND, KIND, KIND, wrong],
                ..cover.clone()
            };
            let mut update = WorldUpdate {
                cover: Some(Some(cover.clone())),
                ..WorldUpdate::default()
            };
            refused(&mut world, update.clone(), Error::InvalidValue);
            // A new order is checked elsewhere.
            update.put(ground([1, 1], 0, 0, None));
            refused(&mut world, update, Error::InvalidValue);
            let view = WorldView {
                cover: Some(cover),
                ..before.clone()
            };
            assert_eq!(
                compile(&view, SceneLimits::default()).err(),
                Some(Error::InvalidValue)
            );
        }
        // One of them is not too large.
        let mut update = WorldUpdate::default();
        for level in LEVELS {
            update.land.insert(level, Some(Arc::clone(&half)));
        }
        refused(&mut world, update.clone(), limit);
        update.put(ground([1, 1], 0, 0, None));
        refused(&mut world, update.clone(), limit);
        update.land = BTreeMap::from([(0, Some(Arc::clone(&half)))]);
        world.frame(update, camera, 0).unwrap();
        let back = before.land.iter();
        let back = WorldUpdate {
            land: back
                .map(|(level, land)| (*level, Some(Arc::clone(land))))
                .collect(),
            ..WorldUpdate::default()
        };
        world.frame(back, camera, 0).unwrap();
    }
}

/// Without lighting, only ground that something can lie on takes any light, so
/// that no other quad looks otherwise than without cover.
#[test]
fn cover_brings_light_to_its_own_ground_only() {
    let (world, _) = snowed(false);
    let mut view = world.view();
    view.lighting = None;
    // A step in the ground, for its cliffs.
    let step = tiles_of(rect([0, 0], 20, 20)).map(|[x, y]| Some(if x + y < 14 { 12 } else { 0 }));
    view.heights = HeightField {
        origin: [0, 0],
        width: 20,
        height: 20,
        heights: step.collect(),
    };
    view.stretch.cliff_threshold = Some(5);
    let ground = view.objects.iter_mut();
    for object in ground.filter(|object| object.level == 0 && object.surface == 0) {
        object.cliff = Some(CliffArt {
            texture: texture(48, 16),
            rect: None,
        });
    }
    let area = rect([-4, -4], 40, 40);
    let known = |[x, y]: [i64; 2]| match (x + y).rem_euclid(5) {
        0 => Visibility::Unseen,
        1 => Visibility::Remembered,
        _ => Visibility::Visible,
    };
    view.fog.insert(0, fog(area, known));
    for (id, tile) in (900_000..).zip([[4, 4], [7, 6], [9, 9]]) {
        let id = SemanticId(id);
        let art = texture(96, 80);
        view.objects.push(WorldObject {
            footprint: [3, 3],
            ..WorldObject::new(id, tile, 0, Anchor::Standing, art)
        });
    }
    for projection in [ISOMETRIC, Projection::TopDown { tile_size: 24 }] {
        view.camera = camera(projection, [8, 8]);
        let with = compile(&view, SceneLimits::default()).unwrap();
        let bare = WorldView {
            cover: None,
            ..view.clone()
        };
        let without = compile(&bare, SceneLimits::default()).unwrap();
        let objects: BTreeMap<_, _> = view
            .objects
            .iter()
            .map(|object| (object.semantic_id, object))
            .collect();
        let mut count = [0; 3];
        assert_eq!(with.quads().len(), without.quads().len());
        for (with, without) in with.quads().iter().zip(without.quads()) {
            let object = objects[&with.semantic_id];
            // Cliffs below ground are none.
            let cliff = object.cliff.is_some() && with.part < FACE_PARTS;
            let covered = object.cover.is_some() && !cliff;
            count[usize::from(covered) + 2 * usize::from(cliff)] += 1;
            assert_eq!(with.light.is_some(), covered);
            assert!(covered || with == without);
        }
        assert!(count.iter().all(|count| *count > 2), "{count:?}");
    }
}

fn alone(object: WorldObject, projection: Projection) -> Result<SceneBundle, Error> {
    let mut view = snowed(false).0.view();
    view.camera = camera(projection, object.tile);
    view.objects = vec![object];
    compile(&view, SceneLimits::default())
}

#[test]
fn only_ground_in_light_has_a_kind() {
    let own = ground([4, 4], 0, 0, Some(1));
    assert!(alone(own.clone(), ISOMETRIC).is_ok());
    for change in [
        (|object| object.anchor = Anchor::Standing) as fn(&mut WorldObject),
        |object| object.emissive = true,
        |object| object.water = Some(Water::default()),
        |object| object.cover = Some(15),
        |object| object.cover = Some(4),
    ] {
        let mut wrong = own.clone();
        change(&mut wrong);
        assert_eq!(alone(wrong, ISOMETRIC).err(), Some(Error::InvalidValue));
    }
}

#[test]
fn what_lies_ends_with_its_tile() {
    let quad = |projection, kind| -> Quad {
        let scene = alone(ground([4, 4], 0, 0, kind), projection).unwrap();
        *scene.quads().first().unwrap()
    };
    let at = |quad: Quad| {
        let (light, uvs) = (quad.light.unwrap(), quad.uvs);
        let first = [light.tiles[0], light.tiles[1]].map(f32::from);
        // The middle of the art's top edge, and where the art says it is.
        let [left, right] = [light.at[0], light.at[1]];
        assert_eq!([uvs[0], uvs[1]], [[0.0, 0.0], [1.0, 0.0]]);
        [0, 1].map(|axis| f32::midpoint(left[axis], right[axis]) - first[axis])
    };
    // Art of 32 x 15 pixels lies half a pixel below the diamond's upper corner.
    let exact = at(quad(ISOMETRIC, Some(0)));
    assert_eq!(exact, [1.0 / 32.0; 2]);
    assert_ne!(at(quad(ISOMETRIC, None)), exact);
    let way = |quad: Quad| quad.light.unwrap().cover;
    let flat = QuadCover::new(0, 0, CoverWay::Flat).unwrap();
    assert_eq!(way(quad(ISOMETRIC, Some(0))), flat);
    let above = Projection::TopDown { tile_size: 24 };
    let round = QuadCover::new(0, 0, CoverWay::Round).unwrap();
    assert_eq!(way(quad(above, Some(0))), round);
    assert_eq!(way(quad(ISOMETRIC, None)), QuadCover::NONE);
}

#[test]
fn every_kind_that_ground_names_must_be_there() {
    let (mut world, camera) = snowed(false);
    let cover = world.view().cover.unwrap();
    let with = |count: usize| WorldUpdate {
        cover: Some(Some(Cover {
            kinds: vec![KIND; count],
            ..cover.clone()
        })),
        ..WorldUpdate::default()
    };
    let invalid = Err(UpdateError::World(Error::InvalidValue));
    world.frame(with(2), camera, 0).unwrap();
    // The ground names the second.
    let before = world.view();
    assert_eq!(world.frame(with(1), camera, 0), invalid);
    assert_eq!(world.frame(with(16), camera, 0), invalid);
    let mut third = WorldUpdate::default();
    third.put(ground([9, 9], 0, 0, Some(2)));
    assert_eq!(world.frame(third.clone(), camera, 0), invalid);
    assert_eq!(world.view(), before);
    // With one more kind it is right, and without any cover nobody asks.
    third.cover = with(3).cover;
    world.frame(third.clone(), camera, 0).unwrap();
    let mut none = WorldUpdate {
        cover: Some(None),
        ..WorldUpdate::default()
    };
    none.put(ground([9, 9], 0, 0, Some(14)));
    assert!(world.frame(none, camera, 0).unwrap().cover().is_none());
    assert_eq!(world.frame(with(3), camera, 0), invalid);
}

/// In a view too wide for one field of light, tiles past its edge have no land,
/// and do not take that of the tile at the edge.
#[test]
fn ground_past_the_light_is_bare() {
    let mut view = snowed(false).0.view();
    view.camera = camera(ISOMETRIC, [0, 0]);
    view.camera.zoom = 0.125;
    (view.camera.width, view.camera.height) = (3_000, 1_500);
    view.objects = (-600..600)
        .step_by(7)
        .map(|x| ground([x, 0], 0, 0, Some(0)))
        .zip(1..)
        .map(|(object, id)| WorldObject {
            semantic_id: SemanticId(id),
            ..object
        })
        .collect();
    let area = rect([-600, -1], 1_200, 3);
    let land = field(area, |_| {
        Some(LandTile {
            open: 255,
            ..LandTile::default()
        })
    });
    view.fog.clear();
    view.land = BTreeMap::from([(0, Arc::new(land))]);
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let field = scene.light().unwrap();
    let [first, end] = [
        field.place()[0],
        field.place()[0] + i64::from(field.size()[0]),
    ];
    let mut count = [0; 2];
    for quad in scene.quads() {
        let x = view.objects[quad.semantic_id.0 as usize - 1].tile[0];
        let within = (first..end).contains(&x);
        let kind = quad.light.unwrap().cover.kind();
        assert_eq!(kind.is_some(), within, "{x}");
        count[usize::from(within)] += 1;
    }
    assert!(count.iter().all(|count| *count > 3), "{count:?}");
}

/// The pattern moves with the ground, pixel by pixel.
#[test]
fn the_corner_follows_the_camera() {
    let (mut world, mut camera) = snowed(false);
    let (mut last, mut seen) = (None::<([i32; 2], [f32; 2])>, 0);
    for step in 0..40 {
        camera.center[step % 2] += 0.31;
        camera = camera.on_whole_pixels();
        let scene = world.frame(WorldUpdate::default(), camera, 0).unwrap();
        let cover = scene.cover().unwrap();
        assert_eq!(cover.cell, 256);
        assert!(cover.corner.iter().all(|side| (0..512).contains(side)));
        let id = ground([9, 9], 0, 0, None).semantic_id;
        let quad = scene.quads().iter().find(|quad| quad.semantic_id == id);
        let Some(quad) = quad else { break };
        let position = quad.positions[0];
        if let Some((corner, was)) = last {
            for axis in 0..2 {
                let moved = (was[axis] - position[axis]) as i32;
                assert_eq!(
                    (cover.corner[axis] - corner[axis] - moved).rem_euclid(512),
                    0
                );
            }
            seen += 1;
        }
        last = Some((cover.corner, position));
    }
    assert!(seen > 5, "{seen}");
    for (zoom, cell) in [(0.5, 256), (1.5, 384), (4.0, 1_024)] {
        camera.zoom = zoom;
        let camera = camera.on_whole_pixels();
        let scene = world.frame(WorldUpdate::default(), camera, 0).unwrap();
        assert_eq!(scene.cover().unwrap().cell, cell);
    }
}
