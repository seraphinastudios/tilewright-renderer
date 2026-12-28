// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies on ground and faces, in kept worlds and new ones.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use crate::{
    Anchor, BlockShape, Camera, CliffArt, Cover, Cutaway, EaveShape, Error, FACE_PARTS, FogField,
    FogStyle, GroundPicture, GroundPictureError, HeightField, LandField, LandPart, LandTile, Level,
    Lighting, Material, Opening, Projection, RetainedWorld, Shape, ShapeArt, ShapePlace, Side, Sky,
    TileRect, UpdateError, Visibility, Wall, WallField, WallShape, WallSide, Water, WorldObject,
    WorldUpdate, WorldView, compile,
    kept::MADE,
    land::{LandLayer, SQUARES},
    light_tests::texture,
    shape_faces, shown_through,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use tilewright_scene::{
    CoverAmount, CoverJoints, CoverKind, CoverLook, CoverSquare, CoverTile, CoverWay, LinePlace,
    Quad, QuadCover, Sampling, SceneBundle, SceneCover, SceneLimits, SemanticId,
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
pub(crate) const KIND: CoverKind = CoverKind {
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

/// The same ground with its part of a picture, or as it is without one.
fn showing(mut ground: WorldObject, picture: Option<u16>) -> WorldObject {
    if picture.is_some() {
        ground.animation.frames.clear();
        ground.picture = picture;
    }
    ground
}

/// How many pictures of ground the world has.
const PICTURES: u16 = 3;

/// A picture over a few tiles, in single or double detail, as this number says.
fn picture(projection: Projection, number: u64) -> GroundPicture {
    let detail = 1 + (number % 2) as u32;
    let tile = match projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => [tile_width, tile_height],
        Projection::TopDown { tile_size } => [tile_size; 2],
    };
    let tile = tile.map(|side| side * detail);
    let [across, down] = [number / 2 % 4 + 1, number / 8 % 4 + 1].map(|tiles| tiles as u32);
    GroundPicture {
        tint: [[1.0; 3], [0.5, 1.0, 0.75], [1.75, 1.0, 0.5]][(number / 64 % 3) as usize],
        mirrored: number / 32 % 2 == 1,
        ..GroundPicture::new(texture(tile[0] * across, tile[1] * down), tile)
    }
}

fn material() -> Material {
    let art = ShapeArt {
        texture: texture(16, 16),
        rect: None,
    };
    Material {
        south: art,
        east: art,
        top: art,
        tiles: [1.0; 2],
        rise: 16.0,
    }
}

fn wall_of(south: WallSide, east: WallSide) -> Shape {
    Shape::Wall(WallShape {
        south,
        east,
        height: 24.0,
        base: 0.0,
        thickness: 0.25,
        material: material(),
        coping: None,
        soften: 0.0,
    })
}

fn window() -> WallSide {
    WallSide::Opening(Box::new(Opening {
        span: [0.2, 0.8],
        heights: [8.0, 20.0],
        arch: 4.0,
        depth: 0.1,
        panes: Vec::new(),
        frame: None,
    }))
}

fn block(heights: [f32; 4]) -> Shape {
    Shape::Block(BlockShape {
        heights,
        south: [0.0; 2],
        east: [0.0; 2],
        base: 0.0,
        material: material(),
        sides: None,
        shades: [1.0; 4],
    })
}

/// Something that stands on a tile, all of one kind.
fn built(projection: Projection, tile: [i64; 2], shape: Shape, kind: Option<u8>) -> WorldObject {
    let faces = shape_faces(&ShapePlace { tile, projection }, &[shape]).unwrap();
    let place = (tile[1] + 50) * 200 + tile[0] + 50;
    WorldObject {
        cover: kind,
        faces,
        ..WorldObject::new(
            SemanticId((400_000 + place) as u32),
            tile,
            3,
            Anchor::Standing,
            texture(16, 16),
        )
    }
}

/// Walls of each kind on some tiles, roofs over others, and rock beside them.
fn building(projection: Projection, tile: [i64; 2]) -> Option<WorldObject> {
    let [open, solid] = [WallSide::Open, WallSide::Solid];
    let shape = match tile.map(|side| side.rem_euclid(6)) {
        [1, 1] => wall_of(solid, open),
        [2, 1] => wall_of(solid.clone(), solid),
        [3, 1] => wall_of(open, solid),
        [4, 1] => wall_of(open.clone(), open),
        [1, 3] => wall_of(window(), open),
        [2, 3] => wall_of(open, window()),
        [3, 3] => block([12.0, 12.0, 30.0, 12.0]),
        [4, 3] => block([12.0, 12.0, 24.0, 24.0]),
        [3, 4] => block([12.0, 24.0, 24.0, 12.0]),
        [4, 4] => block([8.0; 4]),
        _ => return None,
    };
    let block = matches!(shape, Shape::Block(_));
    Some(WorldObject {
        overhead: block && tile[0].rem_euclid(12) < 6,
        ..built(projection, tile, shape, Some(tile[0].rem_euclid(2) as u8))
    })
}

/// Ground on three levels, a bridge over the middle one, and what stands there. Much
/// of the ground shows parts of pictures.
fn world(projection: Projection, first: [i64; 2]) -> (RetainedWorld, Camera) {
    let camera = camera(projection, first.map(|side| side + 8));
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    let mut update = WorldUpdate {
        lighting: Some(Some(Lighting {
            tile_height: 16.0,
            ..Lighting::default()
        })),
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
    for number in 0..PICTURES {
        let picture = picture(projection, u64::from(number) * 91 + 5);
        update.ground_pictures.insert(number, Some(picture));
    }
    let shown = |[x, y]: [i64; 2]| {
        let number = (x * 5 + y * 3).rem_euclid(7) as u16;
        (number < PICTURES).then_some(number)
    };
    for tile in tiles_of(rect(first, GROUND, GROUND)) {
        let kind = [None, Some(0), Some(1)][(tile[0] + tile[1]).rem_euclid(3) as usize];
        update.put(showing(ground(tile, 0, 0, kind), shown(tile)));
        let [x, y] = tile.map(|side| side.rem_euclid(9));
        if x < 4 && y < 4 {
            update.put(showing(ground(tile, 1, 0, Some(0)), shown(tile)));
        }
        if x > 6 {
            update.put(ground(tile, -1, 0, Some(1)));
        }
    }
    for tile in tiles_of(bridge) {
        update.put(showing(ground(tile, 0, 1, Some(1)), shown(tile)));
    }
    for tile in tiles_of(rect(first, GROUND, GROUND)) {
        if let Some(mut object) = building(projection, tile) {
            object.surface = u16::from(tiles_of(bridge).any(|own| own == tile));
            update.put(object);
        }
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
fn plain(view: &WorldView, level: i16, layer: LandLayer, tile: [i64; 2]) -> CoverTile {
    let above = match layer {
        LandLayer::Ground => false,
        LandLayer::Above => true,
        LandLayer::SouthTop | LandLayer::EastTop => return plain_top(view, level, layer, tile),
    };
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

/// The rule for the top of a wall: at each end it lies as openly as the less open
/// side of it. A side blends along the wall only.
fn plain_top(view: &WorldView, level: i16, layer: LandLayer, tile: [i64; 2]) -> CoverTile {
    let known = |tile: [i64; 2]| {
        let land = view.land.get(&level)?.get(tile)?;
        (!unseen(view, level, tile)).then_some(land)
    };
    let own = plain(view, level, LandLayer::Ground, tile);
    if known(tile).is_none() {
        return own;
    }
    let wall = |[x, y]: [i64; 2]| {
        let walls = view.walls.get(&level);
        walls.map_or_else(Wall::default, |walls| walls.get([x, y]))
    };
    let south = layer == LandLayer::SouthTop;
    // From here on x runs along the wall, and y across it.
    let turned = |[x, y]: [i64; 2]| if south { [x, y] } else { [y, x] };
    let [x, y] = turned(tile);
    // The sides of a tile towards the next one along the wall, and back.
    let [on, back, out, home] = if south { [1, 3, 2, 0] } else { [2, 0, 1, 3] };
    let shut = |tile, side: usize| wall(tile).body == 255 || wall(tile).sides[side] == 255;
    // The tile at a place, blended with the next one along the wall.
    let side = |here: [i64; 2], by: i64| {
        let [this, next] = [here, [here[0] + by, here[1]]].map(turned);
        let first = f64::from(known(this)?.open);
        let [towards, from] = if by > 0 { [on, back] } else { [back, on] };
        let second = known(next).filter(|_| !shut(this, towards) && !shut(next, from));
        let open = second.map_or(first, |second| f64::midpoint(first, f64::from(second.open)));
        Some(open.round() as u8)
    };
    let least = |tiles: &[([i64; 2], i64)]| {
        let known = tiles.iter().filter_map(|(tile, by)| side(*tile, *by));
        known.min().unwrap()
    };
    let far = least(&[([x, y], -1), ([x, y + 1], -1)]);
    let (next, front) = (turned([x + 1, y]), turned([x, y + 1]));
    let free = !shut(tile, on) && !shut(next, back) && !shut(tile, out) && !shut(front, home);
    let near = if south && free {
        // Without a wall of its own there is only a post, which ends others'.
        least(&[
            ([x, y], 1),
            ([x, y + 1], 1),
            ([x + 1, y], -1),
            ([x + 1, y + 1], -1),
        ])
    } else {
        least(&[([x, y], 1), ([x, y + 1], 1)])
    };
    let open = if south {
        [far, near, near, far]
    } else {
        [far, far, near, near]
    };
    CoverTile { open, ..own }
}

/// The layer that a face of an object should name, if something can lie on it.
fn layer_of(object: &WorldObject, part: u16) -> Option<LandLayer> {
    let above = object.overhead || object.surface > 0;
    let own = if above {
        LandLayer::Above
    } else {
        LandLayer::Ground
    };
    let Some(face) = object.faces.get(usize::from(part)) else {
        return Some(own);
    };
    if face.normals[0][2] <= 0.0 {
        return None;
    }
    let start = [0, 1].map(|axis| {
        let along = face.corners.iter().map(|corner| corner[axis]);
        along.fold(f32::INFINITY, f32::min)
    });
    match (above, face.wall_top) {
        (true, _) | (_, None) => Some(own),
        _ if start == [0.75, 0.0] => Some(LandLayer::EastTop),
        _ => Some(LandLayer::SouthTop),
    }
}

/// Checks each covered quad: that it names its kind and its own tile of the land.
/// Returns how many there are, how many should be but have no land, and how many
/// show parts of pictures.
fn check(view: &WorldView, scene: &SceneBundle) -> [usize; 3] {
    let objects: BTreeMap<_, _> = view
        .objects
        .iter()
        .map(|object| (object.semantic_id, object))
        .collect();
    let mut count = [0; 3];
    let mut seen = BTreeSet::new();
    for quad in scene.quads() {
        let object = objects[&quad.semantic_id];
        let light = quad.light.as_ref();
        let kind = light.and_then(|light| light.cover.kind());
        let wanted = object.cover.filter(|_| view.cover.is_some());
        let wanted = wanted.filter(|_| view.land.contains_key(&object.level));
        let part = if object.faces.is_empty() {
            0
        } else {
            quad.part
        };
        let layer = layer_of(object, part);
        let wanted = wanted.filter(|_| layer.is_some());
        assert_eq!(kind, wanted, "{:?} {}", object.tile, object.level);
        if let (None, Some(light)) = (kind, light) {
            assert_eq!(light.cover, QuadCover::NONE);
        }
        let (Some(_), Some(light), Some(own)) = (kind, light, layer) else {
            count[1] += usize::from(object.cover.is_some());
            continue;
        };
        count[0] += 1;
        let (field, cover) = (scene.light().unwrap(), scene.cover().unwrap());
        let tiles = [0, 1].map(|axis| u32::from(light.tiles[axis] - light.cover.back()[axis]));
        let at = [0, 1].map(|axis| i64::from(tiles[axis]) + field.place()[axis]);
        assert_eq!(at, object.tile);
        if object.picture.is_some() {
            count[2] += 1;
            // Each part of it lies on its tile, and none of it beside that. From above,
            // corners reach 1/16 of a pixel further, but no pixel's middle does.
            let on_tile = -1.0 / 256.0..=1.0 + 1.0 / 256.0;
            for at in light.at {
                let within = [0, 1].map(|axis| at[axis] - tiles[axis] as f32);
                assert!(within.iter().all(|at| on_tile.contains(at)), "{within:?}");
            }
        }
        let layer = u32::from(light.cover.layer());
        if seen.insert((object.level, own as u8, layer, object.tile)) {
            let mut wanted = plain(view, object.level, own, object.tile);
            let found = cover.land.tile(layer, tiles);
            // Nothing says anything of a square on which nothing can lie.
            if found == CoverTile::default() && wanted.open == [0; 4] {
                wanted = found;
            }
            assert_eq!(found, wanted, "{:?} {} {own:?}", object.tile, object.level);
        }
    }
    count
}

#[allow(clippy::too_many_lines)] // A list.
fn change(
    dice: &mut Dice,
    first: [i64; 2],
    models: &mut BTreeMap<i16, Model>,
    update: &mut WorldUpdate,
    kinds: usize,
    projection: Projection,
) {
    let level = dice.pick(&LEVELS);
    let near = |dice: &mut Dice| first.map(|side| side + dice.roll(26) as i64 - 6);
    match dice.roll(17) {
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
            let shown = dice.pick(&[None, Some(0), Some(1), Some(2)]);
            update.put(showing(ground(tile, 0, 0, kind), shown));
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
                tile_height: 16.0,
                ..Lighting::default()
            };
            update.lighting = Some((!dice.one_in(3)).then_some(light));
        }
        13 => {
            update.sky = Some(dice.one_in(2).then(Sky::default));
        }
        14 => {
            // What stands somewhere now, or stops to be covered.
            let tile = first.map(|side| side + dice.roll(20) as i64);
            let like = [dice.roll(4) as i64 + 1, 1 + 2 * dice.roll(2) as i64];
            if let Some(mut object) = building(projection, like) {
                object = WorldObject {
                    cover: dice.pick(&[None, Some(0), Some(1)]),
                    semantic_id: built(projection, tile, block([1.0; 4]), None).semantic_id,
                    tile,
                    ..object
                };
                update.put(object);
            }
        }
        15 => {
            let number = dice.roll(PICTURES.into()) as u16;
            let picture = picture(projection, dice.roll(192));
            update.ground_pictures.insert(number, Some(picture));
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
    match dice.roll(7) {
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
        4 => update.put(showing(ground([1, 1], 0, 0, Some(0)), Some(PICTURES))),
        5 => {
            // It goes while ground still shows it.
            update.ground_pictures.insert(1, None);
            update.put(showing(ground([1, 1], 0, 0, Some(0)), Some(1)));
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
    let [mut covered, mut bare, mut pictured, mut refused] = [0; 4];
    for step in 0..160 {
        let mut update = WorldUpdate::default();
        let mut next = models.clone();
        // Kinds that stay in use must stay.
        let kinds = 2;
        if step == 0 {
            update.cover = Some(Some(dice.cover()));
        }
        for _ in 0..=dice.roll(3) {
            change(&mut dice, first, &mut next, &mut update, kinds, projection);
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
                Error::GroundPicture(PICTURES, GroundPictureError::Missing),
                Error::GroundPicture(1, GroundPictureError::Missing),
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
        let [with, without, parts] = check(&view, &kept);
        pictured += parts;
        covered += with;
        bare += without;
    }
    assert!(covered > 3_000 && bare > 500, "{seed}: {covered} {bare}");
    assert!(pictured > 1_000, "{seed}: {pictured}");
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
                round: 0,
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
#[allow(clippy::too_many_lines)]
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
        // Walls whose tops lie right beside the first room.
        for place in 6..11 {
            for (tile, south) in [([place, 5], true), ([5, place], false)] {
                let sides = [WallSide::Open, WallSide::Solid];
                let [own, other] = [usize::from(south), usize::from(!south)];
                let wall = wall_of(sides[own].clone(), sides[other].clone());
                view.objects
                    .retain(|object| object.faces.is_empty() || object.tile != tile);
                view.objects.push(built(ISOMETRIC, tile, wall, Some(0)));
            }
        }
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
            let [covered, ..] = check(&view, &scene);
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

/// So that a view without cover gives the scene it always gave.
#[test]
fn nothing_says_where_it_lies_without_a_kind() {
    let mut view = snowed(true).0.view();
    for cover in [view.cover.take(), None] {
        view.cover = cover;
        for object in &mut view.objects {
            object.cover = object.cover.filter(|_| view.cover.is_none());
        }
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let lights = scene.quads().iter().filter_map(|quad| quad.light);
        let faces = lights.inspect(|light| assert_eq!(light.cover, QuadCover::NONE));
        assert!(faces.count() > 100);
    }
}

/// Without lighting, only ground and faces that something can lie on take any
/// light, so that no other quad looks otherwise than without cover.
#[test]
fn cover_brings_light_to_what_it_lies_on_only() {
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
    let pictures = view.objects;
    for projection in [ISOMETRIC, Projection::TopDown { tile_size: 24 }] {
        view.objects = pictures.clone();
        view.objects.retain(|object| object.faces.is_empty());
        // Walls, roofs and rock, half of them of no kind.
        for tile in tiles_of(rect([0, 0], 18, 18)) {
            view.objects
                .extend(building(projection, tile).map(|object| WorldObject {
                    cover: object.cover.filter(|_| tile[1] % 4 < 2),
                    ..object
                }));
        }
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
        let mut count = [0; 6];
        assert_eq!(with.quads().len(), without.quads().len());
        for (with, without) in with.quads().iter().zip(without.quads()) {
            let object = objects[&with.semantic_id];
            // Cliffs below ground are none.
            let cliff = object.cliff.is_some() && with.part < FACE_PARTS;
            // Nor are upright faces.
            let face = object.faces.get(usize::from(with.part));
            assert_eq!(face.is_some(), !object.faces.is_empty());
            let upright = face.is_some_and(|face| face.normals[0][2] < 0.3);
            let covered = object.cover.is_some() && !cliff && !upright;
            let what = if face.is_some() { 3 } else { 0 };
            count[what + usize::from(covered) + 2 * usize::from(cliff || upright)] += 1;
            assert_eq!(with.light.is_some(), covered);
            assert_eq!(
                with.light.is_some_and(|light| light.cover.kind().is_some()),
                covered
            );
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

/// There a sill is bare too if its own tile is past the edge, though the one in
/// front of it is not.
#[test]
fn sills_past_the_light_are_bare() {
    let mut view = snowed(false).0.view();
    view.camera = camera(ISOMETRIC, [0, 0]);
    view.camera.zoom = 0.125;
    (view.camera.width, view.camera.height) = (3_000, 1_500);
    let sill = |x| {
        let wall = wall_of(WallSide::Joined, window());
        let mut object = built(ISOMETRIC, [x, 0], wall, Some(0));
        object
            .faces
            .retain(|face| face.normals[0][2] > 0.0 && face.wall_top.is_none());
        object
    };
    view.objects = (-600..600)
        .map(sill)
        .zip(1..)
        .map(|(object, id)| WorldObject {
            semantic_id: SemanticId(id),
            ..object
        })
        .collect();
    let area = rect([-600, -1], 1_200, 3);
    let land = field(area, |_| Some(LandTile::default()));
    view.fog.clear();
    view.land = BTreeMap::from([(0, Arc::new(land))]);
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let field = scene.light().unwrap();
    let first = field.place()[0];
    let end = first + i64::from(field.size()[0]);
    let mut count = [0; 2];
    for quad in scene.quads() {
        let x = view.objects[quad.semantic_id.0 as usize - 1].tile[0];
        let within = (first..end - 1).contains(&x);
        let kind = quad.light.unwrap().cover.kind();
        assert_eq!(kind.is_some(), within, "{x} of {first} to {end}");
        count[usize::from(within)] += 1;
    }
    assert!(count.iter().all(|count| *count > 20), "{count:?}");
}

/// From above, one piece of ground may be larger than a field of light. What of it
/// is in view and in light is covered all the same.
#[test]
fn wide_ground_is_covered_where_it_is_lit() {
    let above = Projection::TopDown { tile_size: 16 };
    let view_of = |footprint: [u16; 2], repeat: u32, levels: i16| {
        let mut view = snowed(false).0.view();
        view.camera = Camera {
            width: 640,
            height: 480,
            ..camera(above, [180, 20])
        };
        view.fog.clear();
        let picture = GroundPicture::new(texture(repeat * 4, repeat * 4), [4, 4]);
        view.ground_pictures = BTreeMap::from([(0, picture)]);
        let part = |level| WorldObject {
            footprint: if level == 0 { footprint } else { [1, 1] },
            ..showing(
                ground([180 + i64::from(level), 20], level, 0, Some(0)),
                Some(0),
            )
        };
        view.objects = (0..levels).map(part).collect();
        view.objects[0].tile = [0, 0];
        let area = rect([0, 0], footprint[0].into(), footprint[1].into());
        let land = Arc::new(field(area, |_| Some(LandTile::default())));
        view.land = (0..levels)
            .map(|level| (level, Arc::clone(&land)))
            .collect();
        view
    };
    // The last two have parts in view that reach past the light.
    for (footprint, repeat, levels) in [
        ([600, 600], 64, 1),
        ([1_030, 64], 64, 1),
        ([400, 400], 64, 2),
        ([400, 400], 200, 2),
        ([400, 400], 400, 2),
    ] {
        let case = (footprint, repeat, levels);
        let view = view_of(footprint, repeat, levels);
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let light = scene.light().unwrap();
        assert!(light.size()[0] < footprint[0].into(), "{case:?}");
        let id = view.objects[0].semantic_id;
        let mut quads = scene.quads().iter().filter(|quad| quad.semantic_id == id);
        let kind = |quad: &Quad| quad.light.unwrap().cover.kind();
        assert!(quads.clone().count() > 0, "{case:?}");
        assert!(quads.all(|quad| kind(quad) == Some(0)), "{case:?}");
    }
    // In a view too wide for its light, the parts that are all past it are bare.
    let mut view = view_of([2_000, 40], 40, 1);
    (view.camera.zoom, view.camera.center) = (0.125, [1_000.0, 20.0]);
    (view.camera.width, view.camera.height) = (3_000, 200);
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let light = scene.light().unwrap();
    let [first, end] = [0, light.size()[0]].map(|at| light.place()[0] + i64::from(at));
    let mut count = [0; 2];
    for quad in scene.quads() {
        let from = i64::from(quad.part) * 40;
        let lit = from < end && from + 40 > first;
        let kind = quad.light.unwrap().cover.kind();
        assert_eq!(kind.is_some(), lit, "{from} of {first} to {end}");
        count[usize::from(lit)] += 1;
    }
    assert!(count.iter().all(|count| *count > 10), "{count:?}");
}

/// Layers for tops come and go with the walls, though the land stays.
#[test]
fn land_follows_the_tops_that_show() {
    let (mut world, camera) = snowed(true);
    let layers = |world: &mut RetainedWorld, kind: Option<u8>| {
        let mut update = WorldUpdate::default();
        for object in world.view().objects {
            if object.faces.iter().any(|face| face.wall_top.is_some()) {
                update.put(WorldObject {
                    cover: kind,
                    ..object
                });
            }
        }
        let scene = world.frame(update, camera, 0).unwrap();
        let fresh = compile(&world.view(), SceneLimits::default()).unwrap();
        assert!(scene == fresh, "{kind:?}");
        scene.cover().unwrap().land.layers()
    };
    for _ in 0..2 {
        assert_eq!(layers(&mut world, Some(1)), 8);
        assert_eq!(layers(&mut world, None), 6);
    }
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

/// Tiles 5 to 7 along x and y.
fn in_house(tile: [i64; 2]) -> bool {
    tile.iter().all(|side| (5..8).contains(side))
}

/// A house without its roof, a garden wall that goes on from its back wall, and
/// what the viewer knows of each tile.
fn house(known: impl Fn([i64; 2]) -> Visibility) -> WorldView {
    let mut view = snowed(false).0.view();
    let area = rect([-4, -4], 40, 40);
    let land = field(area, |tile| {
        Some(LandTile {
            open: if in_house(tile) { 0 } else { 255 },
            open_above: 255,
            ..LandTile::default()
        })
    });
    let stands = |[x, y]: [i64; 2], [across, down]: [i64; 2]| {
        let garden = down == 1 && y == 4 && x > 7;
        garden || in_house([x, y]) != in_house([x + across, y + down])
    };
    let own = |tile| {
        let mut wall = Wall::default();
        wall.sides[1] = u8::from(stands(tile, [1, 0])) * 255;
        wall.sides[2] = u8::from(stands(tile, [0, 1])) * 255;
        wall
    };
    view.walls = BTreeMap::from([(0, walls(area, own))]);
    view.land = BTreeMap::from([(0, Arc::new(land))]);
    view.fog = BTreeMap::from([(0, fog(area, known))]);
    view.camera = camera(ISOMETRIC, [6, 6]);
    view.objects = tiles_of(rect([2, 2], 11, 9))
        .filter_map(|tile| {
            let side = |way| {
                if stands(tile, way) {
                    WallSide::Solid
                } else {
                    WallSide::Open
                }
            };
            let sides = [side([0, 1]), side([1, 0])];
            let post = tile == [4, 4];
            (post || sides.contains(&WallSide::Solid)).then(|| {
                let [south, east] = sides;
                built(ISOMETRIC, tile, wall_of(south, east), Some(0))
            })
        })
        .collect();
    view
}

/// The numbers of the tile that each top of a wall shows, by the wall's tile.
fn tops(view: &WorldView) -> Vec<([i64; 2], [u8; 4])> {
    let scene = compile(view, SceneLimits::default()).unwrap();
    check(view, &scene);
    let land = &scene.cover().unwrap().land;
    let quads = scene.quads().iter().filter_map(|quad| {
        let object = view
            .objects
            .iter()
            .find(|object| object.semantic_id == quad.semantic_id)?;
        let light = quad.light?;
        light.cover.kind()?;
        let tile = [light.tiles[0], light.tiles[1]].map(u32::from);
        let tile = land.tile(u32::from(light.cover.layer()), tile);
        Some((object.tile, tile.open))
    });
    quads.collect()
}

#[test]
fn outer_walls_of_a_house_are_bare_and_garden_walls_are_not() {
    let shown = tops(&house(|_| Visibility::Visible));
    let garden = |tile: [i64; 2]| tile[1] == 4 && tile[0] > 7;
    assert_eq!(shown.iter().filter(|(tile, _)| garden(*tile)).count(), 5);
    assert_eq!(shown.len(), 5 + 13);
    for (tile, open) in shown {
        if garden(tile) {
            assert_eq!(open, [255; 4], "{tile:?}");
        } else if tile == [4, 4] {
            // All of a post is right at this corner.
            assert_eq!(open[1..3], [0; 2]);
        } else {
            assert_eq!(open, [0; 4], "{tile:?}");
        }
    }
}

/// A wall beside a room that nobody has seen looks as if there were none.
#[test]
fn tops_say_nothing_of_a_room_behind_them() {
    let inside = |tile| {
        if in_house(tile) {
            Visibility::Unseen
        } else {
            Visibility::Visible
        }
    };
    let shown = tops(&house(inside));
    // The walls at the front stand on tiles of the room and do not show.
    assert_eq!(shown.len(), 5 + 7);
    assert!(shown.iter().all(|(_, open)| *open == [255; 4]), "{shown:?}");
    // The other way round, those of a room show what is in it.
    let outside = |tile| {
        if in_house(tile) {
            Visibility::Visible
        } else {
            Visibility::Unseen
        }
    };
    let shown = tops(&house(outside));
    assert_eq!(shown.len(), 6);
    assert!(shown.iter().all(|(_, open)| *open == [0; 4]), "{shown:?}");
}

/// What lies on each face of a shape, if anything does.
fn covers_of(projection: Projection, change: impl FnOnce(&mut WorldObject)) -> Vec<QuadCover> {
    let mut object = built(projection, [4, 4], block([0.0; 4]), Some(1));
    change(&mut object);
    let scene = alone(object, projection).unwrap();
    let covers = scene.quads().iter().map(|quad| quad.light.unwrap().cover);
    covers.collect()
}

#[test]
fn faces_hold_what_their_corners_let_lie() {
    use CoverWay::{Falling, Flat, Rising, Round};
    let above = Projection::TopDown { tile_size: 24 };
    let shape = |projection, heights: [f32; 4]| {
        let all = covers_of(projection, |object| {
            // Its normals may say anything, or nothing at all.
            object.faces = built(projection, [4, 4], block(heights), None).faces;
            for face in &mut object.faces {
                face.normals = [[0.0; 3]; 4];
            }
        });
        let ways = all.into_iter().filter(|cover| cover.kind().is_some());
        ways.map(QuadCover::way).collect::<Vec<_>>()
    };
    for (heights, way) in [
        ([10.0; 4], Flat),
        ([10.0, 11.0, 11.0, 10.0], Flat),
        ([10.0, 12.0, 12.0, 10.0], Rising),
        ([30.0, 10.0, 10.0, 30.0], Rising),
        ([10.0, 30.0, 30.0, 10.0], Rising),
        ([30.0, 30.0, 10.0, 10.0], Falling),
        ([10.0, 10.0, 30.0, 30.0], Falling),
        // A little less than 73°.
        ([74.0, 0.0, 0.0, 74.0], Rising),
    ] {
        assert_eq!(shape(ISOMETRIC, heights), [way], "{heights:?}");
        assert_eq!(shape(above, heights), [Round], "{heights:?}");
    }
    // Of a tip each half goes its own way.
    let tip = shape(ISOMETRIC, [10.0, 10.0, 30.0, 10.0]);
    assert_eq!(tip.len(), 2);
    assert!(tip.contains(&Rising) && tip.contains(&Falling));
    // So steep that nothing stays.
    assert_eq!(shape(ISOMETRIC, [77.0, 0.0, 0.0, 77.0]), []);
    // Right side down, as the inside of an arch.
    let under = covers_of(ISOMETRIC, |object| {
        for face in &mut object.faces {
            face.normals = [[0.0, 0.0, -1.0]; 4];
        }
    });
    assert!(under.iter().all(|cover| cover.kind().is_none()));
}

#[test]
fn roofs_lie_above_and_sills_on_their_own_tile() {
    let layers = |overhead: bool, wall: Shape| {
        let all = covers_of(ISOMETRIC, |object| {
            object.faces = built(ISOMETRIC, [4, 4], wall, None).faces;
            object.overhead = overhead;
        });
        let all = all.into_iter().filter(|cover| cover.kind().is_some());
        let mut all: Vec<_> = all.map(|cover| (cover.layer(), cover.back())).collect();
        all.sort_unstable();
        all
    };
    let wall = || wall_of(window(), WallSide::Open);
    assert_eq!(layers(false, wall()), [(0, [0, 1]), (2, [0, 0])]);
    assert_eq!(layers(true, wall()), [(1, [0, 0]), (1, [0, 1])]);
    let east = || wall_of(WallSide::Open, window());
    assert_eq!(layers(false, east()), [(0, [1, 0]), (3, [0, 0])]);
    assert_eq!(layers(false, block([9.0; 4])), [(0, [0, 0])]);
    assert_eq!(layers(true, block([9.0; 4])), [(1, [0, 0])]);
}

/// Also ground can be a roof.
#[test]
fn overhead_ground_lies_above() {
    for (overhead, layer) in [(false, 0), (true, 1)] {
        let object = WorldObject {
            overhead,
            ..ground([4, 4], 0, 0, Some(1))
        };
        let scene = alone(object, ISOMETRIC).unwrap();
        assert_eq!(scene.quads()[0].light.unwrap().cover.layer(), layer);
    }
}

/// Whatever the art that it is cut at, how thick the wall is and how many tiles
/// one object has.
#[test]
fn each_piece_of_a_wall_top_knows_its_side() {
    let [south, east] = [LandLayer::SouthTop, LandLayer::EastTop];
    for thickness in [0.25, 0.3, 0.6, 1.0] {
        for repeat in [1.0, 0.5, 0.25] {
            let layers = |sides: [bool; 2], long: bool| {
                let [south, east] = sides.map(|wall| {
                    if wall {
                        WallSide::Solid
                    } else {
                        WallSide::Joined
                    }
                });
                let Shape::Wall(wall) = wall_of(south, east) else {
                    unreachable!()
                };
                let coping = Material {
                    tiles: [repeat; 2],
                    ..material()
                };
                let wall = Shape::Wall(WallShape {
                    thickness,
                    coping: Some(coping),
                    ..wall
                });
                let covers = covers_of(ISOMETRIC, |object| {
                    object.faces = built(ISOMETRIC, [4, 4], wall, None).faces;
                    if long {
                        // The same again on the next tile.
                        let more = object.faces.clone().into_iter().map(|mut face| {
                            for corner in &mut face.corners {
                                corner[0] += 1.0;
                            }
                            face.light_tile[0] += 1;
                            face
                        });
                        object.faces.extend(more.collect::<Vec<_>>());
                        object.footprint = [2, 1];
                    }
                });
                let covers = covers.iter().filter(|cover| cover.kind().is_some());
                covers.map(|cover| cover.layer()).collect::<BTreeSet<_>>()
            };
            let one = |layer| BTreeSet::from([layer as u8]);
            for long in [false, true] {
                assert_eq!(layers([true, false], long), one(south), "{thickness}");
                assert_eq!(layers([false, true], long), one(east), "{thickness}");
                // A post.
                assert_eq!(layers([false; 2], long), one(south), "{thickness}");
            }
        }
    }
}

/// Eaves reach over tiles that nobody may have seen, or that have no land.
#[test]
fn eaves_on_all_sides_lie_as_their_roof_does() {
    let sides = [Side::North, Side::East, Side::South, Side::West];
    let roof = |over: bool| {
        (1..).zip(sides).map(move |(id, side)| {
            let eave = Shape::Eave(EaveShape {
                side,
                height: 24.0,
                over: 0.3,
                fall: 8.0,
                ends: [0.0; 2],
                material: material(),
                trim: None,
                shade: 1.0,
            });
            WorldObject {
                semantic_id: SemanticId(id),
                overhead: over,
                ..built(ISOMETRIC, [6, 6], eave, Some(0))
            }
        })
    };
    let area = rect([-4, -4], 40, 40);
    let open = LandTile {
        open: 255,
        open_above: 255,
        ..LandTile::default()
    };
    for (lit, over, hidden) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
        (false, false, true),
    ] {
        let mut view = snowed(false).0.view();
        view.lighting = view.lighting.filter(|_| lit);
        view.camera = camera(ISOMETRIC, [6, 6]);
        view.objects = roof(over).collect();
        view.walls.clear();
        // Either nothing behind the house is seen, or only its own tile has land.
        view.fog = BTreeMap::from([(
            0,
            fog(area, |[x, y]| {
                if hidden && (x < 6 || y < 6) {
                    Visibility::Unseen
                } else {
                    Visibility::Visible
                }
            }),
        )]);
        let land = field(area, |tile| (hidden || tile == [6, 6]).then_some(open));
        view.land = BTreeMap::from([(0, Arc::new(land))]);
        let shown = tops(&view);
        assert_eq!(shown, [([6, 6], [255; 4]); 4]);
    }
}

/// With light that knows which way faces look, too, what lies keeps its place.
#[test]
fn a_slope_that_something_lies_on_takes_ordinary_light() {
    let foot = |facing: bool, kind: Option<u8>| {
        let mut object = built(ISOMETRIC, [4, 4], block([9.0; 4]), kind);
        object.faces.truncate(1);
        object.faces[0].corners = [
            [0.6, 1.0, 20.0],
            [0.6, 0.0, 20.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
        ];
        object.faces[0].normals = [[1.0, 0.0, 0.8]; 4];
        object.faces[0].light_tile = [1, 0];
        let mut view = snowed(false).0.view();
        view.lighting.as_mut().unwrap().facing = facing;
        view.camera = camera(ISOMETRIC, [4, 4]);
        view.objects = vec![object];
        let scene = compile(&view, SceneLimits::default()).unwrap();
        scene.quads()[0].light.unwrap()
    };
    assert_eq!(foot(true, Some(0)).at, foot(false, Some(0)).at);
    assert_ne!(foot(true, None).at, foot(false, None).at);
}

/// A roof fades with its cutaway, whatever lies on it.
#[test]
fn a_covered_roof_opens_as_a_bare_one_does() {
    for kind in [None, Some(1)] {
        let mut view = snowed(false).0.view();
        view.camera = camera(ISOMETRIC, [4, 4]);
        view.objects = vec![WorldObject {
            overhead: true,
            ..built(ISOMETRIC, [4, 4], block([9.0; 4]), kind)
        }];
        view.cutaway = Some(Cutaway {
            tile: [4, 4],
            level: 0,
            opacity: 0.4,
        });
        let scene = compile(&view, SceneLimits::default()).unwrap();
        assert!(!scene.quads().is_empty());
        for quad in scene.quads() {
            assert_eq!(quad.color[3], 0.4, "{kind:?}");
        }
    }
}

/// The light field reaches the tile a sill lies on even if nothing else shows it.
#[test]
fn a_sill_takes_its_tile_along() {
    for tile in [[4, 4], [0, 8], [8, 0], [-4, -4], [3, 3]] {
        for wall in [
            wall_of(window(), WallSide::Joined),
            wall_of(WallSide::Joined, window()),
        ] {
            let mut object = built(ISOMETRIC, tile, wall, Some(0));
            object.faces.retain(|face| {
                let [_, _, up] = face.normals[0];
                up > 0.0 && face.wall_top.is_none()
            });
            assert_eq!(object.faces.len(), 1);
            // Whichever corner comes first.
            let face = &mut object.faces[0];
            face.corners.rotate_left(2);
            face.uvs.rotate_left(2);
            let scene = alone(object, ISOMETRIC).unwrap();
            let light = scene.quads()[0].light.unwrap();
            assert_eq!(light.cover.kind(), Some(0), "{tile:?}");
            let place = scene.light().unwrap().place();
            let own = [0, 1].map(|axis| {
                place[axis] + i64::from(light.tiles[axis]) - i64::from(light.cover.back()[axis])
            });
            assert_eq!(own, tile);
        }
    }
}

/// A field has light only on tiles that a quad shows. What lies there needs no more:
/// a sill in the light of the tile before its wall lies on its own, dark one. And in a
/// view without lighting, cover lights no other tile.
#[test]
fn what_lies_needs_light_on_no_other_tile() {
    let mut view = snowed(false).0.view();
    view.ambient.clear();
    view.lights.clear();
    view.sky = None;
    view.camera = camera(ISOMETRIC, [8, 8]);
    let sill = |tile| {
        let wall = wall_of(WallSide::Joined, window());
        let mut object = built(ISOMETRIC, tile, wall, Some(0));
        object
            .faces
            .retain(|face| face.normals[0][2] > 0.0 && face.wall_top.is_none());
        object
    };
    let kind = |[x, y]: [i64; 2]| (x + y) % 5 == 0;
    let tiles = || tiles_of(rect([4, 4], 9, 9));
    let grounds = tiles().filter(|tile| kind(*tile));
    let bare = tiles().filter(|[x, y]| (x + y) % 5 == 2);
    view.objects = (grounds.map(|tile| ground(tile, 0, 0, Some(0))))
        .chain(bare.map(|tile| ground(tile, 0, 0, None)))
        .chain((0..4).map(|x| sill([x, 6])))
        .zip(1..)
        .map(|(object, id)| WorldObject {
            semantic_id: SemanticId(id),
            ..object
        })
        .collect();
    let lit = Lighting {
        ambient: [1.0; 3],
        ..Lighting::default()
    };
    for lighting in [Some(lit), None] {
        view.lighting = lighting;
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let (field, land) = (scene.light().unwrap(), &scene.cover().unwrap().land);
        let mut shown = BTreeSet::new();
        let mut count = [0; 2];
        for quad in scene.quads() {
            let object = &view.objects[quad.semantic_id.0 as usize - 1];
            let Some(light) = quad.light else {
                assert!(lighting.is_none() && object.cover.is_none());
                continue;
            };
            assert_eq!(light.cover.kind(), object.cover, "{:?}", object.tile);
            let [x, y, end_x, end_y] = light.tiles.map(u32::from);
            assert_eq!([end_x, end_y], [x + 1, y + 1]);
            shown.insert((u32::from(light.level), [x, y]));
            if light.cover.kind().is_some() {
                let [left, up] = light.cover.back().map(u32::from);
                let own = land.tile(light.cover.layer().into(), [x - left, y - up]);
                assert_eq!(own.open, [255; 4], "{:?}", object.tile);
                count[usize::from(left + up > 0)] += 1;
            }
        }
        assert!(count.iter().all(|count| *count > 2), "{count:?}");
        let ([width, height], steps) = (field.size(), field.steps());
        for level in 0..field.levels() {
            for [x, y] in (0..height).flat_map(|y| (0..width).map(move |x| [x, y])) {
                let middle = [x, y].map(|tile| tile * steps + steps / 2);
                let light = field.sample(level * 2, middle);
                let case = format!("{level} {x} {y} {lighting:?}");
                assert_eq!(light != [0; 4], shown.contains(&(level, [x, y])), "{case}");
            }
        }
    }
}

#[test]
fn growing_snow_makes_no_quad_anew() {
    let (mut world, camera) = snowed(true);
    // A few frames keep all that is near.
    for _ in 0..40 {
        world.frame(WorldUpdate::default(), camera, 0).unwrap();
    }
    let mut cover = world.view().cover.unwrap();
    for step in 0..6_u8 {
        MADE.set(0);
        SQUARES.set(0);
        let mut update = WorldUpdate::default();
        if step > 2 {
            // The first frames rest.
            cover.amounts = [CoverAmount {
                least: step,
                most: step * 40,
            }; 8];
            update.cover = Some(Some(cover.clone()));
        }
        let scene = world.frame(update, camera, u64::from(step)).unwrap();
        assert_eq!((MADE.get(), SQUARES.get()), (0, 0));
        let roofs = scene.quads().iter().filter(|quad| {
            let light = quad.light.unwrap();
            quad.semantic_id.0 > 400_000 && light.cover.kind().is_some()
        });
        assert!(roofs.count() > 20);
    }
}

#[test]
fn pictures_and_things_that_glow_have_no_kind_yet() {
    let stands = built(ISOMETRIC, [4, 4], block([9.0; 4]), Some(1));
    assert!(alone(stands.clone(), ISOMETRIC).is_ok());
    for change in [
        (|object| object.faces.clear()) as fn(&mut WorldObject),
        |object| object.emissive = true,
        |object| object.cover = Some(15),
    ] {
        let mut wrong = stands.clone();
        change(&mut wrong);
        assert_eq!(alone(wrong, ISOMETRIC).err(), Some(Error::InvalidValue));
    }
}

#[test]
fn copies_of_a_roof_keep_what_lies_but_lines_do_not() {
    let scene = alone(
        built(ISOMETRIC, [4, 4], block([9.0; 4]), Some(1)),
        ISOMETRIC,
    )
    .unwrap();
    let covered = |quad: &&Quad| quad.light.unwrap().cover.kind().is_some();
    let quad = scene.quads().iter().find(covered).unwrap();
    let copy = shown_through(quad, 0.5, None, 10);
    assert_eq!(copy.light, quad.light);
    let line = LinePlace::new(0).unwrap();
    let copy = shown_through(quad, 0.5, Some((line, 1.0)), 10);
    let light = copy.light.unwrap();
    assert_eq!(light.cover, QuadCover::NONE);
    assert_eq!((light.at, light.tiles), {
        let light = quad.light.unwrap();
        (light.at, light.tiles)
    });
}

#[test]
fn all_levels_have_room_for_tops() {
    let mut view = snowed(false).0.view();
    let levels = 0..64_i16;
    view.camera.height = 1_000;
    let land = field(rect([0, 0], 12, 12), |_| {
        Some(LandTile {
            open: 255,
            ..LandTile::default()
        })
    });
    let land = Arc::new(land);
    view.levels = levels
        .clone()
        .filter(|level| *level > 0)
        .map(|level| {
            let level_height = Level {
                elevation: i32::from(level),
                heights: HeightField::empty(),
            };
            (level, Arc::new(level_height))
        })
        .collect();
    view.fog.clear();
    view.land = levels
        .clone()
        .map(|level| (level, Arc::clone(&land)))
        .collect();
    view.objects = levels
        .map(|level| WorldObject {
            level,
            semantic_id: SemanticId(level as u32 + 1),
            ..built(
                ISOMETRIC,
                [6, 6],
                wall_of(WallSide::Solid, WallSide::Open),
                Some(0),
            )
        })
        .collect();
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let mut layers = BTreeSet::new();
    let covers = scene.quads().iter().map(|quad| quad.light.unwrap().cover);
    for cover in covers.filter(|cover| cover.kind().is_some()) {
        assert!(layers.insert(cover.layer()));
    }
    assert_eq!(scene.cover().unwrap().land.layers(), 256);
    assert_eq!(layers, (0..64).map(|level| level * 4 + 2).collect());
}
