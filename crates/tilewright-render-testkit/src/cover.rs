// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A small village on which something lies: five kinds of roof, paving, sand and
//! grass, garden walls, a room, steps and slopes. Every texel is generated from
//! constants; no game or third-party art is involved.

use crate::{FakeResourceProvider, digest_of, relief::envelope, world::compiled};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_resources::{
    Error as ResourceError, HeightRelief, Rgba8Image, cover_cell, cover_here, cover_pattern,
    cover_quad_rgba8, cover_rows, covered, relief_from_heights,
};
use tilewright_render_world::{
    AmbientField, Anchor, BlockShape, Camera, HeightField, Light, Lighting, Material, ObjectFace,
    Opening, Projection, Shape, ShapeArt, ShapePlace, TextureRef, WallShape, WallSide, WorldObject,
    shape_faces,
};
use tilewright_scene::{
    COVER_AREAS, COVER_CELL_STEPS, CoverAmount, CoverJoints, CoverKind, CoverLand, CoverLook,
    CoverTile, CoverWay, Digest256, Error, Layer, LightField, Quad, QuadCover, QuadLight,
    QuadRelief, ResourceId, Sampling, SceneBundle, SceneCover, SceneLimits, SceneTables,
    SemanticId, TextureRect,
};

const FIRST_ART: u64 = 501;
const ROOFS: usize = 5;
/// The roofs, then paving as wall stone, then diamonds of ground.
const ARTS: usize = 9;
const WALL: usize = 5;
const PAVING: usize = 6;
const SAND: usize = 7;
const GRASS: usize = 8;

/// Kinds of surface, by their place in the scene's list.
const KIND_STONE: u8 = 0;
const KIND_SAND: u8 = 1;
const KIND_GRASS: u8 = 2;
const KIND_ROOF: u8 = 3;
const KIND_STREET: u8 = 4;

/// Layers of the land: what lies on the ground, and on what stands on it.
const GROUND: u8 = 0;
const ABOVE: u8 = 1;

/// Tiles along x and y.
const SIZE: [i64; 2] = [17, 14];

/// How the village is looked at, and how much lies there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverView {
    pub width: u32,
    pub height: u32,
    /// The tile in the middle.
    pub center: [f64; 2],
    pub zoom: f32,
    pub night: bool,
    /// What lies in the west and in the east, or `None` for a scene without
    /// cover.
    pub amounts: Option<[CoverAmount; 2]>,
}

impl CoverView {
    /// The thin layer, thicker where it gathers.
    pub const THIN: CoverAmount = CoverAmount {
        least: 31,
        most: 204,
    };
    /// All is closed.
    pub const CLOSED: CoverAmount = CoverAmount {
        least: 230,
        most: 255,
    };

    /// The whole village by day.
    #[must_use]
    pub const fn new(width: u32, height: u32, amounts: Option<[CoverAmount; 2]>) -> Self {
        Self {
            width,
            height,
            center: [8.5, 7.0],
            zoom: 1.0,
            night: false,
            amounts,
        }
    }

    /// The picture of the corpus: the middle of the village by night, with a thin
    /// layer in the west and a closed one in the east.
    #[must_use]
    pub const fn corpus() -> Self {
        Self {
            zoom: 1.5,
            night: true,
            ..Self::new(400, 288, Some([Self::THIN, Self::CLOSED]))
        }
    }
}

/// A number below 256 for a texel, scattered evenly. Each `set` scatters in its own way.
const fn chance(x: i32, y: i32, set: i32) -> i32 {
    let value = x
        .wrapping_mul(0x2545_f491)
        .wrapping_add(y.wrapping_mul(0x1b87_3593))
        .wrapping_add(set.wrapping_mul(0x3c6e_f372));
    let value = (value ^ value >> 13).wrapping_mul(0x5bd1_e995);
    (value ^ value >> 15) & 255
}

fn tinted([red, green, blue]: [i32; 3], light: i32) -> [u8; 4] {
    let [red, green, blue] = [red, green, blue]
        .map(|channel| u8::try_from((channel * light / 100).clamp(0, 255)).unwrap_or(u8::MAX));
    [red, green, blue, 255]
}

/// Rows of tiles 8 texels high and 6 wide, each row half a tile on.
fn tiled(color: [i32; 3], x: i32, y: i32) -> [u8; 4] {
    let (row, down) = (y / 8, y % 8);
    let across = (x + row % 2 * 3) % 6;
    let tile = chance((x + row % 2 * 3) / 6 % 8, row, 1) % 14;
    let light = match (down, across) {
        (7, _) => 48,
        (0, _) => 118,
        (_, 0) => 66,
        (_, 1) => 108,
        _ => 104 - down * 3,
    };
    tinted(color, light + tile - 7)
}

/// Rows of wooden shingles of uneven width and length.
fn shingled(x: i32, y: i32) -> [u8; 4] {
    let row = y / 8;
    // Joints at uneven places, the same ones after 48 texels.
    let joints: [i32; 9] = std::array::from_fn(|index| {
        let index = i32::try_from(index).unwrap_or(0);
        index * 6 + chance(index % 8, row, 2) % 4
    });
    let shingle = joints.iter().rposition(|joint| *joint <= x).unwrap_or(7);
    let number = i32::try_from(shingle).unwrap_or(0) % 8;
    let end = 7 - chance(number, row, 3) % 2;
    let down = y % 8;
    let light = if down >= end {
        52
    } else if joints.contains(&x) {
        62
    } else {
        104 - down * 2 + chance(number, row, 4) % 24 - 12 + chance(x, y, 5) % 8
    };
    tinted([126, 104, 80], light)
}

/// Straw in soft rows of 16 texels.
fn thatched(x: i32, y: i32) -> [u8; 4] {
    let (row, down) = (y / 16, y % 16);
    let ragged = chance(x, row, 6) % 3;
    let straw = chance(x, y / 5, 7) % 34 - 17;
    let light = if down >= 15 - ragged {
        62
    } else {
        108 - down * 2 + straw
    };
    tinted([176, 148, 92], light)
}

/// Blocks 12 texels wide and 8 high in a running bond.
fn blocks(x: i32, y: i32) -> [u8; 4] {
    let row = y / 8;
    let across = (x + row % 2 * 6) % 48;
    let light = if y % 8 == 7 || across % 12 == 11 {
        56
    } else {
        94 + chance(across / 12, row, 8) % 16 + chance(x, y, 9) % 8
    };
    tinted([140, 138, 134], light)
}

/// A tile of ground, 48 × 23 texels, by where each texel lies on it.
fn ground(texel: impl Fn(i32, i32, [i32; 2]) -> [u8; 4]) -> Vec<u8> {
    let texels = (0..23_i32).flat_map(|y| (0..48_i32).map(move |x| [x, y]));
    let texels = texels.map(|[x, y]| {
        let half = 2 + 2 * y.min(22 - y);
        if (24 - half..24 + half).contains(&x) {
            // In 48ths of a tile along its x and y.
            texel(x, y, [x + 2 * y - 23, 2 * y + 24 - x])
        } else {
            [0; 4]
        }
    });
    envelope(48, 23, texels)
}

fn arts() -> [(u32, u32, Vec<u8>); ARTS] {
    let roof = |texel: &dyn Fn(i32, i32) -> [u8; 4]| {
        let texels = (0..32).flat_map(|y| (0..48).map(move |x| [x, y]));
        let texels = texels.map(|[x, y]| texel(x, y));
        (48, 32, envelope(48, 32, texels))
    };
    let paving = ground(|x, y, [across, down]| {
        // Four rows of slabs, each half a slab on.
        let row = down.rem_euclid(48) / 12;
        let slab = across + row % 2 * 8;
        let joint = down.rem_euclid(12) < 2 || slab.rem_euclid(16) < 2;
        let light = if joint {
            58
        } else {
            96 + chance(slab.div_euclid(16), row, 10) % 14 + chance(x, y, 11) % 8
        };
        tinted([142, 138, 130], light)
    });
    let sand = ground(|x, y, _| tinted([206, 180, 124], 94 + chance(x, y, 12) % 13));
    let grass = ground(|x, y, _| {
        let blade = chance(x, y / 2, 13);
        tinted([84, 122, 62], if blade < 50 { 72 } else { 94 + blade % 16 })
    });
    [
        roof(&|x, y| tiled([172, 82, 58], x, y)),
        roof(&|x, y| tiled([116, 122, 134], x, y)),
        roof(&|x, y| tiled([124, 88, 62], x, y)),
        roof(&shingled),
        roof(&thatched),
        roof(&blocks),
        (48, 23, paving),
        (48, 23, sand),
        (48, 23, grass),
    ]
}

/// A provider holding the village's art.
///
/// # Errors
/// Returns a provider availability error if its internal lock is poisoned.
pub fn cover_provider() -> Result<Arc<FakeResourceProvider>, ResourceError> {
    let provider = Arc::new(FakeResourceProvider::default());
    for (id, (_, _, bytes)) in (FIRST_ART..).zip(arts()) {
        provider.insert(ResourceId(id), 1, bytes)?;
    }
    provider.insert(MAP, 1, bumps()?)?;
    Ok(provider)
}

/// The village's art: the name, identity, size and digest of each.
#[must_use]
pub fn cover_textures() -> Vec<(&'static str, ResourceId, [u32; 2], Digest256)> {
    let names = [
        "cover-roof-red-tiles",
        "cover-roof-grey-tiles",
        "cover-roof-brown-tiles",
        "cover-roof-shingles",
        "cover-roof-straw",
        "cover-blocks",
        "cover-paving",
        "cover-sand",
        "cover-grass",
    ];
    let arts = names.into_iter().zip((FIRST_ART..).zip(arts()));
    arts.map(|(name, (id, (width, height, bytes)))| {
        (name, ResourceId(id), [width, height], digest_of(&bytes))
    })
    .collect()
}

/// The relief map for [`cover_relief_scene`].
const MAP: ResourceId = ResourceId(FIRST_ART + ARTS as u64);

/// A map of 64 × 48 texels with a round bump in every square of 8.
fn bumps() -> Result<Vec<u8>, ResourceError> {
    let texels = (0..48_u8).flat_map(|y| (0..64_u8).map(move |x| [x, y]));
    let heights: Vec<f32> = texels
        .map(|at| {
            let [x, y] = at.map(|at| f32::from(at % 8) - 3.5);
            (4.0 - x.mul_add(x, y * y) / 6.0).max(0.0)
        })
        .collect();
    let map = relief_from_heights(&heights, 64, 48, HeightRelief::default())?;
    Ok(Rgba8Image::envelope(&map))
}

/// An object and, for each of its faces, what can lie there.
type Built = (WorldObject, Vec<QuadCover>);

struct Builder {
    arts: Vec<TextureRef>,
    projection: Projection,
    built: Vec<Built>,
}

fn quad_cover(kind: u8, layer: u8, way: CoverWay) -> QuadCover {
    QuadCover::new(kind, layer, way).unwrap_or_default()
}

impl Builder {
    fn material(&self, art: usize, tiles: [f32; 2]) -> Material {
        let art = ShapeArt {
            texture: self.arts[art],
            rect: None,
        };
        Material {
            south: art,
            east: art,
            top: art,
            tiles,
            rise: 32.0,
        }
    }

    fn put(&mut self, tile: [i64; 2], rank: u16, anchor: Anchor, art: usize) -> &mut Built {
        let id = SemanticId(u32::try_from(self.built.len() + 1).unwrap_or(u32::MAX));
        let object = WorldObject::new(id, tile, rank, anchor, self.arts[art]);
        self.built.push((object, vec![QuadCover::NONE]));
        let last = self.built.len() - 1;
        &mut self.built[last]
    }

    /// A shape whose level and sloping faces are of a kind.
    fn shape(&mut self, tile: [i64; 2], shape: Shape, kind: u8) -> Result<(), Error> {
        let place = ShapePlace {
            tile,
            projection: self.projection,
        };
        let faces = shape_faces(&place, &[shape]).map_err(|_| Error::InvalidValue)?;
        let covers = faces.iter().map(|face| face_cover(face, kind)).collect();
        let (object, own) = self.put(tile, 3, Anchor::Standing, WALL);
        object.faces = faces;
        *own = covers;
        Ok(())
    }

    fn block(
        &mut self,
        tile: [i64; 2],
        heights: [f32; 4],
        foot: ([f32; 2], [f32; 2]),
        (material, kind): (Material, u8),
    ) -> Result<(), Error> {
        let block = Shape::Block(BlockShape {
            heights,
            south: foot.0,
            east: foot.1,
            base: 0.0,
            material,
            sides: Some(self.material(WALL, [2.0, 1.0])),
            shades: [1.0; 4],
        });
        self.shape(tile, block, kind)
    }

    /// A roof of four tiles that rise to the corner they share.
    fn house(&mut self, [x, y]: [i64; 2], art: usize) -> Result<(), Error> {
        let (low, high) = (34.0, 64.0);
        let roof = (self.material(art, [2.0, 1.0]), KIND_ROOF);
        let (level, up, down) = ([0.0; 2], [low, high], [high, low]);
        for (tile, heights, foot) in [
            ([x, y], [low, low, high, low], (down, up)),
            ([x + 1, y], [low, low, low, high], (down, level)),
            ([x, y + 1], [low, high, low, low], (level, down)),
            ([x + 1, y + 1], [high, low, low, low], (level, level)),
        ] {
            self.block(tile, heights, foot, roof)?;
        }
        Ok(())
    }
}

/// What can lie on a face, from the way it looks.
fn face_cover(face: &ObjectFace, kind: u8) -> QuadCover {
    let [east, south, up] = face.normals[0];
    if up <= 0.3 * east.hypot(south) {
        return QuadCover::NONE;
    }
    let way = if east.abs().max(south.abs()) < 0.05 {
        CoverWay::Flat
    } else if east.abs() > south.abs() {
        CoverWay::Rising
    } else {
        CoverWay::Falling
    };
    // A sill takes the light in front of its wall, but lies on its own tile.
    let front = face.light_tile.map(|away| away > 0);
    let of_wall = face.wall_top.is_some() || front != [false; 2];
    quad_cover(kind, if of_wall { GROUND } else { ABOVE }, way).behind(front)
}

const HOUSES: [[i64; 2]; ROOFS] = [[1, 1], [6, 1], [11, 1], [1, 6], [6, 6]];
/// The first tile of a room of 3 × 3 tiles under a roof that is not drawn.
const ROOM: [i64; 2] = [11, 6];

fn in_room([x, y]: [i64; 2]) -> bool {
    (0..3).contains(&(x - ROOM[0])) && (0..3).contains(&(y - ROOM[1]))
}

/// The art of the ground, and the kind it is.
fn ground_of([x, y]: [i64; 2]) -> (usize, u8) {
    if in_room([x, y]) {
        (PAVING, KIND_STONE)
    } else if (4..6).contains(&y) || (4..6).contains(&x) {
        (PAVING, KIND_STREET)
    } else if y >= 10 {
        (SAND, KIND_SAND)
    } else if x >= 9 {
        (PAVING, KIND_STONE)
    } else {
        (GRASS, KIND_GRASS)
    }
}

fn village(projection: Projection) -> Result<Vec<Built>, Error> {
    let arts = (FIRST_ART..).zip(arts());
    let arts = arts.map(|(id, (width, height, bytes))| TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: digest_of(&bytes),
        width,
        height,
    });
    let mut builder = Builder {
        arts: arts.collect(),
        projection,
        built: Vec::new(),
    };
    for tile in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| [x, y])) {
        let (art, kind) = ground_of(tile);
        let (_, covers) = builder.put(tile, 1, Anchor::Ground, art);
        covers[0] = quad_cover(kind, GROUND, CoverWay::Flat);
    }
    for (art, tile) in HOUSES.into_iter().enumerate() {
        builder.house(tile, art)?;
    }
    let wall = |south, east, material| {
        Shape::Wall(WallShape {
            south,
            east,
            height: 28.0,
            base: 0.0,
            thickness: 0.25,
            material,
            coping: None,
            soften: 0.2,
        })
    };
    let stone = builder.material(WALL, [2.0, 1.0]);
    let [x, y] = ROOM;
    for along in 0..3 {
        // The room's walls behind it stand on the tiles outside.
        let solid = || WallSide::Solid;
        let open = || WallSide::Open;
        for (tile, wall) in [
            ([x + along, y - 1], wall(solid(), open(), stone)),
            ([x - 1, y + along], wall(open(), solid(), stone)),
        ] {
            builder.shape(tile, wall, KIND_STONE)?;
        }
    }
    // A garden wall with a window, and steps and a slope of stone.
    let window = Opening {
        span: [0.15, 0.85],
        heights: [9.0, 21.0],
        arch: 0.0,
        depth: 0.2,
        panes: Vec::new(),
        frame: None,
    };
    for x in 1..4 {
        let south = if x == 2 {
            WallSide::Opening(Box::new(window.clone()))
        } else {
            WallSide::Solid
        };
        let wall = wall(south, WallSide::Open, stone);
        builder.shape([x, 9], wall, KIND_STONE)?;
    }
    let slabs = (stone, KIND_STONE);
    for (tile, heights, foot) in [
        ([14, 9], [15.0; 4], ([15.0; 2], [10.0; 2])),
        ([15, 9], [10.0; 4], ([10.0; 2], [5.0; 2])),
        ([16, 9], [5.0; 4], ([5.0; 2], [0.0; 2])),
        ([14, 10], [15.0, 15.0, 0.0, 0.0], ([0.0; 2], [10.0, 0.0])),
        ([15, 10], [10.0, 10.0, 0.0, 0.0], ([0.0; 2], [5.0, 0.0])),
        ([16, 10], [5.0, 5.0, 0.0, 0.0], ([0.0; 2], [0.0; 2])),
    ] {
        builder.block(tile, heights, foot, slabs)?;
    }
    Ok(builder.built)
}

/// How much gathers at a corner of the ground's tiles, in 255ths: beside houses
/// and walls, and less in the streets.
fn ground_place(corner: [i64; 2]) -> u8 {
    let near = |first: [i64; 2], size: i64| {
        let away = |axis: usize| {
            let past = corner[axis] - first[axis];
            (-past).max(past - size).max(0)
        };
        away(0).max(away(1))
    };
    let nearest = HOUSES
        .iter()
        .map(|house| near(*house, 2))
        .chain([near(ROOM, 3), near([1, 10], 3)])
        .min()
        .unwrap_or(9);
    match nearest {
        0 => 170,
        1 => 50,
        _ => 0,
    }
}

/// Roofs hold more at their outer edges.
fn roof_place([x, y]: [i64; 2]) -> u8 {
    let ridge = HOUSES
        .iter()
        .any(|house| [house[0] + 1, house[1] + 1] == [x, y]);
    if ridge { 0 } else { 157 }
}

/// The land under a light field, whose first tile lies at `field.place()`.
fn land(field: &LightField) -> Result<CoverLand, Error> {
    let [width, height] = field.size();
    let [left, top] = field.place();
    let mut tiles = Vec::new();
    for layer in [GROUND, ABOVE] {
        for (row, column) in (0..height).flat_map(|row| (0..width).map(move |x| (row, x))) {
            let tile = [left + i64::from(column), top + i64::from(row)];
            let [x, y] = tile;
            let corners = [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]];
            let place = |corner| {
                if layer == GROUND {
                    ground_place(corner)
                } else {
                    roof_place(corner)
                }
            };
            // The east begins over the four tiles from 7 on.
            let second = |[x, _]: [i64; 2]| u8::try_from((x - 7).clamp(0, 4) * 255 / 4);
            let dry = layer == GROUND && in_room(tile);
            tiles.push(CoverTile {
                areas: [0, 1],
                second: corners.map(|corner| second(corner).unwrap_or(u8::MAX)),
                place: corners.map(place),
                open: [if dry { 0 } else { u8::MAX }; 4],
            });
        }
    }
    CoverLand::new(width, height, 2, &tiles)
}

fn kinds() -> Vec<CoverKind> {
    let kind = |joints, [patch_share, joint_share, grain_share]: [u8; 3]| CoverKind {
        holds: 255,
        joints,
        patch_share,
        joint_share,
        grain_share,
        soft: 24,
        trodden: 0,
    };
    let stone = kind(CoverJoints::Dark, [40, 122, 16]);
    vec![
        stone,
        kind(CoverJoints::None, [100, 0, 78]),
        kind(CoverJoints::Dark, [70, 60, 48]),
        kind(CoverJoints::Rows, [24, 126, 28]),
        CoverKind {
            trodden: 200,
            ..stone
        },
    ]
}

/// The village as `view` says.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
#[allow(clippy::cast_possible_truncation)] // Small whole numbers.
pub fn cover_world_scene(view: &CoverView) -> Result<SceneBundle, Error> {
    let projection = Projection::Isometric {
        tile_width: 48,
        tile_height: 24,
    };
    let built = village(projection)?;
    let mut world = crate::world::lit_world_view(view.width, view.height);
    world.camera = Camera {
        projection,
        center: view.center,
        zoom: view.zoom,
        width: view.width,
        height: view.height,
        sampling: Sampling::Nearest,
    };
    world.heights = HeightField::empty();
    world.levels = BTreeMap::new();
    world.fog = BTreeMap::new();
    world.walls = BTreeMap::new();
    world.slope_light.strength = 0.6;
    let light = |id, position, color| (id, Light::new(position, 5.0, color));
    let (warm, blue) = ([1.3, 0.9, 0.5], [0.2, 0.5, 1.2]);
    world.lights = BTreeMap::from([light(1, [4.5, 5.0], warm), light(2, [10.0, 9.5], warm)]);
    if view.night {
        world.lights.extend([light(3, [9.0, 3.5], blue)]);
    } else {
        world.lights.clear();
    }
    world.lighting = Some(Lighting {
        ambient: if view.night {
            [0.22, 0.25, 0.38]
        } else {
            [1.0; 3]
        },
        ..Lighting::default()
    });
    world.ambient = BTreeMap::<i16, Arc<AmbientField>>::new();
    world.objects = built.iter().map(|(object, _)| object.clone()).collect();
    let scene = compiled(&world)?;
    let (Some(amounts), Some(light)) = (view.amounts, scene.light()) else {
        return Ok(scene);
    };
    let mut all = [CoverAmount::default(); COVER_AREAS];
    all[..2].copy_from_slice(&amounts);
    // The world's first tile lies at pixel 0.
    let zoom = f64::from(view.zoom);
    let [x, y] = view.center;
    let middle = [(x - y) * 24.0 * zoom, (x + y) * 12.0 * zoom];
    let corner = [
        middle[0] - f64::from(view.width) / 2.0,
        middle[1] - f64::from(view.height) / 2.0,
    ];
    let cover = SceneCover {
        land: Arc::new(land(light)?),
        amounts: all,
        kinds: kinds(),
        look: CoverLook::default(),
        corner: corner.map(|at| at.round() as i32),
        cell: ((zoom.max(1.0) * f64::from(COVER_CELL_STEPS)).round() as i32).unsigned_abs(),
    };
    let covers = |quad: &Quad| {
        let (_, covers) = built.get(quad.semantic_id.0 as usize - 1)?;
        covers.get(usize::from(quad.part)).copied()
    };
    with_cover(&scene, cover, covers)
}

/// The village with every second quad in relief.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn cover_relief_scene(view: &CoverView) -> Result<SceneBundle, Error> {
    let scene = cover_world_scene(view)?;
    let relief = QuadRelief {
        resource_id: MAP,
        resource_revision: 1,
        resource_digest: digest_of(&bumps().map_err(|_| Error::InvalidValue)?),
        origin: [3, 5],
        ways: [[
            [-0.5, 0.25, 1.0, 1.0],
            [0.0, 0.5, 0.5, 1.0],
            [0.0, 0.0, 1.0, 1.0],
        ]; 4],
    };
    let tables = SceneTables {
        light: scene.light().cloned(),
        reliefs: vec![relief],
        lines: scene.lines().to_vec(),
        cover: scene.cover().cloned(),
    };
    let quads = scene.quads().iter().enumerate();
    let quads = quads.map(|(index, quad)| Quad {
        relief: (index % 2 == 0 && !quad.spot).then_some(0),
        ..*quad
    });
    rebuilt(&scene, tables, quads)
}

/// One surface that fills the target and lies on the last tile of a layer of
/// land, which holds something else on every other tile and layer.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds, or a
/// layer that the land has not.
pub fn cover_land_scene(
    [width, height]: [u16; 2],
    [across, down]: [u16; 2],
    layers: u32,
    layer: u8,
) -> Result<SceneBundle, Error> {
    let half = CoverAmount {
        least: 60,
        most: 150,
    };
    let view = CoverView::new(u32::from(width), u32::from(height), Some([half; 2]));
    let village = cover_world_scene(&view)?;
    let (Some(first), Some(cover)) = (village.quads().first(), village.cover()) else {
        return Err(Error::InvalidValue);
    };
    let tiles = u32::from(across) * u32::from(down);
    let byte = |tile: u32, set: i32| {
        let tile = i32::try_from(tile).unwrap_or(i32::MAX);
        u8::try_from(chance(tile, set, 30)).unwrap_or(u8::MAX)
    };
    let all = (0..tiles * layers).map(|tile| CoverTile {
        areas: [byte(tile, 0) % 8, byte(tile, 1) % 8],
        second: [2, 3, 4, 5].map(|set| byte(tile, set)),
        place: [6, 7, 8, 9].map(|set| byte(tile, set)),
        open: [10, 11, 12, 13].map(|set| byte(tile, set) | 128),
    });
    let land = CoverLand::new(across.into(), down.into(), layers, &all.collect::<Vec<_>>())?;
    let light = vec![[32_767, 32_767, 32_767, 0]; tiles as usize * 8];
    let light = LightField::new(across.into(), down.into(), 1, 2, light)?;
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let [right, bottom] = [across, down].map(f32::from);
    let quad = Quad {
        frame: None,
        positions: corners.map(|[x, y]| [x * f32::from(width), y * f32::from(height)]),
        uvs: corners,
        light: Some(QuadLight {
            level: 0,
            tiles: [across - 1, down - 1, across, down],
            at: corners.map(|[x, y]| [right - 1.0 + x, bottom - 1.0 + y, 0.0]),
            cover: quad_cover(KIND_STONE, layer, CoverWay::Round),
        }),
        ..*first
    };
    let tables = SceneTables {
        light: Some(Arc::new(light)),
        cover: Some(Arc::new(SceneCover {
            land: Arc::new(land),
            amounts: [half; COVER_AREAS],
            ..cover.as_ref().clone()
        })),
        ..SceneTables::default()
    };
    rebuilt(&village, tables, [quad])
}

/// Squares of 20 pixels side by side, up to 24 in a row, that show frames of one
/// roof. The frames are of many sizes and overlap, and each has rows of its own.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn cover_frames_scene([width, height]: [u16; 2], count: u16) -> Result<SceneBundle, Error> {
    let amounts = Some([CoverView::THIN; 2]);
    let view = CoverView::new(u32::from(width), u32::from(height), amounts);
    let village = cover_world_scene(&view)?;
    let on_roof = |quad: &&Quad| {
        let light = quad.light.filter(|light| light.cover.kind().is_some());
        light.is_some() && (FIRST_ART..FIRST_ART + ROOFS as u64).contains(&quad.resource_id.0)
    };
    let first = village.quads().iter().find(on_roof);
    let first = first.ok_or(Error::InvalidValue)?;
    let quads = (0..count).map(|index| {
        let [x, y] = [index % 24, index / 24].map(|at| f32::from(at) * 20.0);
        let below = |end: u32, set| {
            let chance = chance(index.into(), set, 40);
            u32::try_from(chance).unwrap_or(0) * end / 256
        };
        let [left, top] = [below(20, 0), below(14, 1)];
        let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        Quad {
            frame: Some(TextureRect {
                x: left,
                y: top,
                width: 48 - left - below(20, 2),
                height: 32 - top - below(14, 3),
            }),
            positions: corners.map(|[right, down]| [x + right * 20.0, y + down * 20.0]),
            uvs: corners,
            painter_order: index.into(),
            semantic_id: SemanticId(u32::from(index) + 1),
            ..*first
        }
    });
    let tables = SceneTables {
        light: village.light().cloned(),
        cover: village.cover().cloned(),
        ..SceneTables::default()
    };
    rebuilt(&village, tables, quads)
}

/// The scene with a cover, and with what `kind` says on each quad that takes
/// light. It keeps no bloom, vignette or grade.
///
/// # Errors
/// Returns a scene validation error for a cover or a quad that is not valid.
pub fn with_cover(
    scene: &SceneBundle,
    cover: SceneCover,
    kind: impl Fn(&Quad) -> Option<QuadCover>,
) -> Result<SceneBundle, Error> {
    let tables = SceneTables {
        light: scene.light().cloned(),
        reliefs: scene.reliefs().to_vec(),
        lines: scene.lines().to_vec(),
        cover: Some(Arc::new(cover)),
    };
    let quads = scene.quads().iter().map(|quad| Quad {
        light: quad.light.map(|light| QuadLight {
            cover: kind(quad).unwrap_or(light.cover),
            ..light
        }),
        ..*quad
    });
    rebuilt(scene, tables, quads)
}

/// Other quads and tables for a scene.
fn rebuilt(
    scene: &SceneBundle,
    tables: SceneTables,
    quads: impl IntoIterator<Item = Quad>,
) -> Result<SceneBundle, Error> {
    SceneBundle::from_tables(
        scene.revision(),
        scene.clock_millis(),
        scene.viewport(),
        scene.clear_color(),
        tables,
        quads,
        SceneLimits::default(),
    )
}

/// The pattern, the rows of each art, and what the rule and the drawing say of
/// many points, as bytes.
fn probe() -> Option<Vec<u8>> {
    let mut bytes: Vec<u8> = cover_pattern().iter().flatten().copied().collect();
    let provider = cover_provider().ok()?;
    let mut images = crate::Images::new(provider.as_ref());
    for (id, (_, _, art)) in (FIRST_ART..).zip(arts()) {
        let image: Arc<Rgba8Image> = images.get((ResourceId(id), 1, digest_of(&art))).ok()?;
        let whole = TextureRect::whole(image.width(), image.height());
        bytes.extend(cover_rows(image.as_ref(), whole));
    }
    let look = CoverLook::default();
    let ways = [
        CoverWay::Round,
        CoverWay::Flat,
        CoverWay::Rising,
        CoverWay::Falling,
    ];
    for kind in &kinds() {
        for (step, way) in (0..4_096_i32).zip(ways.into_iter().cycle()) {
            let [joint, here] =
                [0, 1].map(|set| u8::try_from(chance(step, 0, set)).unwrap_or(u8::MAX));
            let cell = [step * 37 - 70_000, 40_000 - step * 11];
            let up = if step % 8 == 0 { 96 } else { 255 };
            let color = covered(joint, cell, way, up, here, kind, &look);
            bytes.extend(color.unwrap_or_default());
        }
    }
    let scene = cover_world_scene(&CoverView::new(96, 64, Some([CoverView::THIN; 2]))).ok()?;
    let (cover, quad) = (scene.cover()?, scene.quads().first()?);
    for step in 0..4_096_i32 {
        let part = |set| f32::from(u8::try_from(chance(step, 1, set)).unwrap_or(u8::MAX)) / 255.0;
        let [width, height] = cover.land.size();
        let light = QuadLight {
            level: 0,
            tiles: [
                0,
                0,
                u16::try_from(width).ok()?,
                u16::try_from(height).ok()?,
            ],
            at: [[0.0; 3]; 4],
            cover: quad_cover(KIND_STONE, u8::from(step % 2 == 0), CoverWay::Flat),
        };
        #[allow(clippy::cast_precision_loss)] // Few tiles.
        let at = [part(0) * width as f32, part(1) * height as f32, 0.0];
        bytes.push(cover_here(cover, &light, at));
        let cell = cover_cell(cover, [step.unsigned_abs() * 7, step.unsigned_abs() * 3]);
        bytes.extend(cell.map(i32::to_le_bytes).concat());
        let quad = Quad {
            color: [1.0; 4],
            grayscale: part(2),
            layer: [Layer::World, Layer::Effect][usize::from(step % 2 == 0)],
            ..*quad
        };
        let lit = [part(3) * 2.0, part(4) * 2.0, part(5) * 2.0, part(6)];
        let texel = [0.0, 0.0, 0.0, part(7) * 255.0];
        let color = cover_quad_rgba8(cover.look.body, texel, &quad, part(8) * 2.0, lit, 700);
        bytes.extend(color);
    }
    Some(bytes)
}

/// The SHA-256 of what the rule for cover and its drawing work out, all 0 if it
/// could not be. It is the same on every machine.
#[must_use]
pub fn cover_probe_digest() -> Digest256 {
    probe().map_or(Digest256([0; 32]), |bytes| digest_of(&bytes))
}

#[cfg(test)]
#[allow(clippy::manual_assert_eq)] // Frames are too large to print.
mod tests {
    use super::*;
    use crate::{RELIEF_MAP_ID, ReferenceRenderer, offscreen_target, relief_map};
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::{
        DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES, cover_joint, for_each_relief_pixel, relief_bend,
        relief_lean, sample_frame_rgba8,
    };
    use tilewright_scene::{QuadRelief, Sprite, Viewport};

    fn draw(scene: &SceneBundle, smooth: bool) -> FrameOutput {
        draw_with(scene, smooth, cover_provider().unwrap())
    }

    fn draw_with(
        scene: &SceneBundle,
        smooth: bool,
        resources: Arc<FakeResourceProvider>,
    ) -> FrameOutput {
        let viewport = scene.viewport();
        let target = offscreen_target(viewport.width, viewport.height);
        let mut renderer = ReferenceRenderer::new(target).unwrap();
        renderer.set_smooth_edges(smooth);
        renderer.render(RenderRequest { scene, resources }).unwrap()
    }

    fn view(amounts: Option<[CoverAmount; 2]>) -> CoverView {
        CoverView::new(480, 320, amounts)
    }

    fn scene(amounts: Option<[CoverAmount; 2]>) -> SceneBundle {
        cover_world_scene(&view(amounts)).unwrap()
    }

    const BARE: CoverAmount = CoverAmount { least: 0, most: 0 };

    /// Whether a colour is one of the tones that lie on level ground by day.
    fn lies(pixel: &[u8]) -> bool {
        let look = CoverLook::default();
        let trodden = |tone: [u8; 3]| -> [u8; 3] {
            std::array::from_fn(|channel| {
                let change = i32::from(look.pressed[channel]) - i32::from(look.body[channel]);
                let change = (change * 200 + 127).div_euclid(255);
                u8::try_from(i32::from(tone[channel]) + change).unwrap()
            })
        };
        [look.rim, look.body, look.deep]
            .into_iter()
            .flat_map(|tone| [tone, trodden(tone)])
            .any(|tone| pixel[..3] == tone)
    }

    /// The digest of [`cover_probe_digest`]. The browser test
    /// (`packages/tilewright-render/test/smoke.test.mjs`) expects the same.
    const PROBE: &str = "1af4169a08f536c56021af27033404e2939b5987f907d0bc3f50ba7c610a3f6b";

    #[test]
    fn the_rule_is_the_same_everywhere() {
        let digest = cover_probe_digest().0;
        let digest = digest.iter().fold(String::new(), |mut text, byte| {
            use std::fmt::Write as _;
            let _ = write!(text, "{byte:02x}");
            text
        });
        assert_eq!(digest, PROBE);
    }

    #[test]
    fn nothing_changes_where_nothing_lies() {
        for smooth in [false, true] {
            let plain = draw(&scene(None), smooth);
            let mut bare = draw(&scene(Some([BARE; 2])), smooth);
            // The rows of the five roofs count as a texture does.
            bare.metrics.uploaded_bytes -= 5 * 48 * 32;
            assert!(plain == bare);
            let closed = draw(&scene(Some([CoverView::CLOSED; 2])), smooth);
            assert!(plain.rgba8 != closed.rgba8);
            // What lies has the place, the depth and the edges of what is below.
            assert!(plain.semantic_ids == closed.semantic_ids);
            assert!(plain.depth == closed.depth && plain.coverage == closed.coverage);
            let alpha = |frame: &FrameOutput| -> Vec<u8> {
                frame.rgba8.chunks_exact(4).map(|pixel| pixel[3]).collect()
            };
            assert!(alpha(&plain) == alpha(&closed));
        }
    }

    #[test]
    fn a_closed_village_shows_only_walls_and_the_floor_of_its_room() {
        let shown = |amounts| {
            let scene = scene(amounts);
            let frame = draw(&scene, false);
            (scene, frame)
        };
        let (scene, closed) = shown(Some([CoverView::CLOSED; 2]));
        let (_, plain) = shown(None);
        let cover = scene.cover().unwrap();
        let ground = |id: u32| {
            let index = i64::from(id) - 1;
            (index < SIZE[0] * SIZE[1]).then(|| [index % SIZE[0], index / SIZE[0]])
        };
        // What the quad on top at each pixel may show.
        let mut top = vec![None; closed.semantic_ids.len()];
        for quad in scene.quads() {
            let kind = cover.kind_of(&quad.light.unwrap());
            for_each_relief_pixel(quad, None, 480, 320, |_, _, index, u, v, _| {
                let size = if ground(quad.semantic_id.0).is_some() {
                    [48.0, 23.0]
                } else {
                    [1.0; 2]
                };
                // Ground is a diamond.
                let [x, y] = [u * size[0], v * size[1]].map(f32::floor);
                let clear = size[0] > 1.0 && (x - 23.5).abs() > 2.0 + 2.0 * y.min(22.0 - y);
                if !clear {
                    top[index] = Some((quad.semantic_id, kind.is_some()));
                }
            });
        }
        let mut counts = [0; 3];
        for (index, top) in top.into_iter().enumerate() {
            let Some((id, can)) = top else { continue };
            let bytes = index * 4..index * 4 + 4;
            let same = closed.rgba8[bytes.clone()] == plain.rgba8[bytes.clone()];
            let dry = ground(id.0).is_some_and(in_room);
            assert_eq!(same, !can || dry, "{index} {id:?}");
            if ground(id.0).is_some() && !dry {
                assert!(lies(&closed.rgba8[bytes]), "{index}");
            }
            counts[usize::from(can) + usize::from(dry)] += 1;
        }
        assert!(counts.iter().all(|count| *count > 500), "{counts:?}");
    }

    /// A quad on one tile, whose first pixel is (3, 2).
    #[allow(clippy::cast_precision_loss)]
    fn alone(
        (resource_id, resource_digest): (ResourceId, Digest256),
        frame: TextureRect,
        [width, height]: [u32; 2],
        cover: QuadCover,
    ) -> Quad {
        let light = QuadLight {
            level: 0,
            tiles: [0, 0, 1, 1],
            at: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|[x, y]| [x, y, 0.0]),
            cover,
        };
        Quad {
            light: Some(light),
            ..Quad::from(Sprite {
                semantic_id: SemanticId(1),
                resource_id,
                resource_revision: 1,
                resource_digest,
                frame: Some(frame),
                x: 3.0,
                y: 2.0,
                width: width as f32,
                height: height as f32,
                depth: 0,
                painter_order: 0,
                color: [1.0; 4],
                sampling: Sampling::Nearest,
                layer: Layer::World,
            })
        }
    }

    /// A scene of 104 × 72 pixels with one quad and the same light everywhere.
    fn lone_scene(
        quad: &Quad,
        cover: &SceneCover,
        light: [u16; 4],
        relief: Option<QuadRelief>,
        clock: u64,
    ) -> SceneBundle {
        let tables = SceneTables {
            light: Some(Arc::new(
                LightField::new(1, 1, 1, 2, vec![light; 8]).unwrap(),
            )),
            reliefs: relief.into_iter().collect(),
            cover: Some(Arc::new(cover.clone())),
            ..SceneTables::default()
        };
        let viewport = Viewport {
            width: 104,
            height: 72,
            scale_milli: 1_000,
        };
        let limits = SceneLimits::default();
        SceneBundle::from_tables(1, clock, viewport, [0.0; 4], tables, [*quad], limits).unwrap()
    }

    /// One tile of one kind, on which more lies from left to right.
    fn lone_cover(kind: CoverKind) -> SceneCover {
        let tile = CoverTile {
            place: [0, 255, 255, 0],
            open: [255; 4],
            ..CoverTile::default()
        };
        SceneCover {
            land: Arc::new(CoverLand::new(1, 1, 1, &[tile]).unwrap()),
            amounts: [CoverAmount {
                least: 20,
                most: 190,
            }; COVER_AREAS],
            kinds: vec![kind],
            look: CoverLook::default(),
            corner: [-300, 77],
            cell: COVER_CELL_STEPS,
        }
    }

    #[test]
    fn a_frame_of_an_atlas_is_covered_as_a_texture_of_its_own() {
        // The five roofs, dark and pale, side by side in one texture.
        let arts = arts();
        let roofs = &arts[..ROOFS];
        let texels = (0..32)
            .flat_map(|y| {
                roofs
                    .iter()
                    .map(move |(.., bytes)| &bytes[12 + y * 192..][..192])
            })
            .flat_map(|row| row.chunks_exact(4))
            .map(|texel| [texel[0], texel[1], texel[2], texel[3]]);
        let atlas = envelope(48 * 5, 32, texels);
        let resources = cover_provider().unwrap();
        let id = ResourceId(900);
        resources.insert(id, 1, atlas.clone()).unwrap();
        let whole = TextureRect::whole(48, 32);
        for kind in kinds() {
            for (index, (.., bytes)) in (0..).zip(roofs) {
                let own = (ResourceId(FIRST_ART + u64::from(index)), digest_of(bytes));
                let frame = TextureRect {
                    x: index * 48,
                    ..whole
                };
                let textures = [(own, whole), ((id, digest_of(&atlas)), frame)];
                let [apart, together] = textures.map(|(texture, frame)| {
                    let quad = alone(texture, frame, [48, 32], quad_cover(0, 0, CoverWay::Rising));
                    let light = [32_767, 32_767, 32_767, 0];
                    let scene = lone_scene(&quad, &lone_cover(kind), light, None, 0);
                    draw_with(&scene, false, resources.clone())
                });
                assert!(apart.rgba8 == together.rgba8, "{index} {kind:?}");
            }
        }
    }

    /// Light, relief, greyscale and the effect of a layer on what lies, and joints
    /// read as the art is, worked out by hand but for a step of rounding.
    #[test]
    fn what_lies_is_lit_as_the_art_is() {
        let map = relief_map().unwrap();
        let resources = cover_provider().unwrap();
        resources.insert(RELIEF_MAP_ID, 1, map.clone()).unwrap();
        let mut maps = crate::Images::new(resources.as_ref());
        let (id, digest) = (
            ResourceId(FIRST_ART + WALL as u64),
            digest_of(&arts()[WALL].2),
        );
        let image = maps.get((id, 1, digest)).unwrap();
        let map_image = maps.get((RELIEF_MAP_ID, 1, digest_of(&map))).unwrap();
        // The art's first 16 × 16 texels, on 50 × 30 pixels.
        let frame = TextureRect::whole(16, 16);
        let size = [50, 30];
        let way = CoverWay::Flat;
        let cover = lone_cover(kinds()[usize::from(KIND_STONE)]);
        let ways = [[3.0, 2.0, 1.5, 0.8], [-2.0, 1.0, 1.0, 1.0], [0.0; 4]];
        let quad = Quad {
            sampling: Sampling::Linear,
            relief: Some(0),
            ..alone((id, digest), frame, size, quad_cover(0, 0, way))
        };
        let relief = QuadRelief {
            resource_id: RELIEF_MAP_ID,
            resource_revision: 1,
            resource_digest: digest_of(&map),
            origin: [8, 4],
            ways: [ways; 4],
        };
        // A warm lamp, brighter than day, or a faint and greyish light.
        for (lamp, layer) in [
            ([60_000, 40_000, 14_000, 0], Layer::World),
            ([26_000, 20_000, 30_000, 12_000], Layer::Effect),
        ] {
            let lit = Quad { layer, ..quad };
            let scene = lone_scene(&lit, &cover, lamp, Some(relief), 900);
            let drawn = draw_with(&scene, false, resources.clone());
            // All pixels lie wholly inside the quad, so smooth edges change nothing.
            assert!(drawn.rgba8 == draw_with(&scene, true, resources.clone()).rgba8);
            let light = lamp.map(|part| f64::from(part) / 32_767.0);
            let mut seen = [0; 3];
            for (y, x) in (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (y, x))) {
                #[allow(clippy::cast_precision_loss)]
                let [u, v] = [
                    (x as f32 + 0.5) / size[0] as f32,
                    (y as f32 + 0.5) / size[1] as f32,
                ];
                let texel = sample_frame_rgba8(image.as_ref(), frame, u, v, Sampling::Linear);
                let here = cover_here(&cover, &quad.light.unwrap(), [u, v, 0.0]);
                let pixel = [x + 3, y + 2];
                let cell = cover_cell(&cover, pixel);
                let joint = cover_joint(texel);
                let color = covered(joint, cell, way, 255, here, &cover.kinds[0], &cover.look);
                seen[0] += 1;
                let Some(color) = color else { continue };
                let part = TextureRect {
                    x: 8,
                    y: 4,
                    ..frame
                };
                let lean = relief_lean(&map_image, part, u, v, Sampling::Linear);
                let bend = relief_bend(lean, ways).map(f64::from);
                let bright = [0, 1, 2].map(|channel| light[channel] * bend[channel]);
                let most = bright.into_iter().fold(1.0, f64::max);
                seen[1] += u32::from(most > 1.0);
                seen[2] += 1;
                let lit = [0, 1, 2].map(|part| f64::from(color[part]) * bright[part] / most);
                let gray = lit[0] * 0.299 + lit[1] * 0.587 + lit[2] * 0.114;
                let lit = lit.map(|value| (value + (gray - value) * light[3]).round());
                let swap = if layer == Layer::Effect {
                    0.9 * 0.15
                } else {
                    0.0
                };
                let expected = [0, 1, 2].map(|part| lit[part] + (lit[2 - part] - lit[part]) * swap);
                let index = (pixel[1] * 104 + pixel[0]) as usize * 4;
                let pixel = &drawn.rgba8[index..index + 4];
                let close = |(own, value): (&u8, f64)| (f64::from(*own) - value).abs() < 1.01;
                assert!(
                    pixel.iter().zip(expected).all(close) && pixel[3] == 255,
                    "{x} {y}: {pixel:?}, not {expected:?}"
                );
            }
            // Some are covered and some are not.
            assert!(seen[2] > 300 && seen[0] - seen[2] > 300, "{seen:?}");
            assert_eq!(seen[1] > 100, layer == Layer::World, "{seen:?}");
        }
    }

    /// One quad that shows a part of the art, each texel as one pixel or as four, at
    /// a place where the rule can be followed by hand.
    #[test]
    #[allow(clippy::too_many_lines)] // One scene, made and followed.
    fn random_quads_show_what_the_rule_says() {
        let mut step = 0;
        let mut below = |end: i32| {
            step += 1;
            (chance(step, end, 20) * 256 + chance(step, end, 21)) % end
        };
        let byte = |value: i32| u8::try_from(value).unwrap();
        let arts = arts();
        let mut seen = [0_u32; 2];
        for _ in 0..150 {
            let art = usize::try_from(below(6)).unwrap();
            let (width, height, bytes) = &arts[art];
            let image = {
                let resources = cover_provider().unwrap();
                let mut images = crate::Images::new(resources.as_ref());
                let id = ResourceId(FIRST_ART + art as u64);
                images.get((id, 1, digest_of(bytes))).unwrap()
            };
            let patch_share = byte(below(100));
            let joint_share = byte(below(79));
            let joints = [CoverJoints::Dark, CoverJoints::Rows][usize::try_from(below(2)).unwrap()];
            let kind = CoverKind {
                holds: byte(200 + below(56)),
                joints,
                patch_share,
                joint_share,
                grain_share: 178 - patch_share - joint_share,
                soft: byte(below(60)),
                trodden: byte(below(256)),
            };
            let mut four = || [0; 4].map(|_| byte(below(256)));
            let tile = CoverTile {
                areas: [5, 6],
                second: four(),
                place: four(),
                open: four().map(|open| open | 128),
            };
            let mut amounts = [CoverAmount::default(); COVER_AREAS];
            for amount in &mut amounts[5..7] {
                let [least, most, ..] = four();
                *amount = CoverAmount { least, most };
            }
            let way = [
                CoverWay::Round,
                CoverWay::Flat,
                CoverWay::Rising,
                CoverWay::Falling,
            ][usize::try_from(below(4)).unwrap()];
            let cover = SceneCover {
                land: Arc::new(CoverLand::new(1, 1, 1, &[tile]).unwrap()),
                amounts,
                kinds: vec![CoverKind { soft: 0, ..kind }, kind],
                look: CoverLook::default(),
                corner: [below(40_000) - 20_000, below(40_000) - 20_000],
                cell: u32::try_from(256 + below(700)).unwrap(),
            };
            let [left, top] = [
                u32::try_from(below(20)).unwrap(),
                u32::try_from(below(10)).unwrap(),
            ];
            let frame = TextureRect {
                x: left,
                y: top,
                width: width - left,
                height: height - top,
            };
            let sampling = [Sampling::Nearest, Sampling::Linear][usize::from(below(2) == 0)];
            let times = u32::try_from(1 + below(2)).unwrap();
            let size = [frame.width, frame.height].map(|side| side * times);
            #[allow(clippy::cast_precision_loss)]
            let sides = size.map(|side| side as f32);
            let texture = (ResourceId(FIRST_ART + art as u64), digest_of(bytes));
            let quad = Quad {
                sampling,
                ..alone(texture, frame, size, quad_cover(1, 0, way))
            };
            let light = quad.light.unwrap();
            let scene = lone_scene(&quad, &cover, [32_767, 32_767, 32_767, 0], None, 0);
            let shown = draw(&scene, false);
            // The quad ends between pixels nowhere, so smooth edges change nothing.
            assert!(draw(&scene, true).rgba8 == shown.rgba8);
            let rows = cover_rows(image.as_ref(), frame);
            for (y, x) in (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (y, x))) {
                let pixel = [x + 3, y + 2];
                #[allow(clippy::cast_precision_loss)]
                let at = [
                    (x as f32 + 0.5) / sides[0],
                    (y as f32 + 0.5) / sides[1],
                    0.0,
                ];
                let texel = sample_frame_rgba8(image.as_ref(), frame, at[0], at[1], sampling);
                let here = cover_here(&cover, &light, at);
                let joint = if joints == CoverJoints::Rows {
                    rows[(y / times * frame.width + x / times) as usize]
                } else {
                    cover_joint(texel)
                };
                let cell = cover_cell(&cover, pixel);
                let color = covered(joint, cell, way, 255, here, &kind, &cover.look);
                let expected = color.map_or(texel, |[red, green, blue]| [red, green, blue, 255]);
                let index = (pixel[1] * 104 + pixel[0]) as usize * 4;
                assert_eq!(shown.rgba8[index..index + 4], expected, "{x} {y} {kind:?}");
                seen[usize::from(color.is_some())] += 1;
            }
        }
        assert!(seen.iter().all(|count| *count > 50_000), "{seen:?}");
    }

    #[test]
    fn rows_count_as_a_texture_does() {
        let resources = cover_provider().unwrap();
        let mut images = crate::Images::new(resources.as_ref());
        let key = (ResourceId(FIRST_ART), 1, digest_of(&arts()[0].2));
        let image = images.get(key).unwrap();
        let frame = |width| TextureRect::whole(width, 32);
        let before = images.bytes;
        for _ in 0..2 {
            let rows = images.rows(key, &image, frame(24)).unwrap();
            assert_eq!((rows.len(), images.bytes), (24 * 32, before + 24 * 32));
        }
        // Just over the limit, and just inside.
        images.bytes = DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES - 48 * 32 + 1;
        let refused = images.rows(key, &image, frame(48));
        assert_eq!(refused, Err(tilewright_render_api::Error::LimitExceeded));
        images.bytes = DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES - 48 * 32;
        assert!(images.rows(key, &image, frame(48)).is_ok());
    }

    #[test]
    fn two_areas_lie_side_by_side() {
        let frame = draw(&scene(Some([BARE, CoverView::CLOSED])), false);
        let plain = draw(&scene(None), false);
        // How much of the ground in each column of tiles is covered.
        let mut counts = [[0_u32; 2]; 17];
        for (index, id) in frame.semantic_ids.iter().enumerate() {
            let place = i64::from(*id) - 1;
            if !(0..SIZE[0] * SIZE[1]).contains(&place) || in_room([place % 17, place / 17]) {
                continue;
            }
            let bytes = index * 4..index * 4 + 4;
            let count = &mut counts[usize::try_from(place % 17).unwrap()];
            count[0] += 1;
            count[1] += u32::from(frame.rgba8[bytes.clone()] != plain.rgba8[bytes]);
        }
        let shares = counts.map(|[all, lies]| lies * 100 / all.max(1));
        assert_eq!(shares[..7], [0; 7]);
        assert!((8..11).all(|x| shares[x - 1] < shares[x]), "{shares:?}");
        assert!((11..14).all(|x| shares[x] == 100), "{shares:?}");
    }

    #[test]
    fn what_lies_moves_with_the_world() {
        // One tile along x is 24 pixels right and 12 down.
        let thin = Some([CoverView::THIN; 2]);
        for (zoom, step) in [(1.0, [24, 12]), (2.0, [48, 24]), (1.5, [36, 18])] {
            let near = CoverView { zoom, ..view(thin) };
            let far = CoverView {
                center: [near.center[0] + 1.0, near.center[1]],
                ..near
            };
            let [near, far] =
                [near, far].map(|view| draw(&cover_world_scene(&view).unwrap(), false));
            let (mut differ, mut all) = (0, 0);
            for y in 0..320 - step[1] {
                for x in 0..480 - step[0] {
                    let from = ((y + step[1]) * 480 + x + step[0]) * 4;
                    let to = (y * 480 + x) * 4;
                    all += 1;
                    differ += usize::from(near.rgba8[from..from + 4] != far.rgba8[to..to + 4]);
                }
            }
            assert_eq!(differ, 0, "{zoom} {all}");
        }
    }

    #[test]
    fn more_only_needs_other_amounts() {
        let thin = scene(Some([CoverView::THIN; 2]));
        let cover = thin.cover().unwrap();
        let more = SceneCover {
            amounts: [CoverView::CLOSED; 8],
            ..SceneCover::clone(cover)
        };
        assert!(Arc::ptr_eq(&more.land, &cover.land));
        let grown = with_cover(&thin, more, |_| None).unwrap();
        assert!(grown.quads() == thin.quads());
        let closed = scene(Some([CoverView::CLOSED; 2]));
        assert!(draw(&grown, false) == draw(&closed, false));
    }

    #[test]
    fn light_never_makes_it_brighter_than_it_is() {
        // Beside a lamp of twice the strength of day.
        let night = CoverView {
            night: true,
            ..view(Some([CoverView::CLOSED; 2]))
        };
        let scene = cover_world_scene(&night).unwrap();
        let bright = scene.light().unwrap();
        let samples = bright.samples().iter().map(|sample| {
            let [red, green, blue, gray] = *sample;
            [red, green, blue]
                .map(|part| part.saturating_mul(4))
                .iter()
                .copied()
                .chain([gray])
                .collect::<Vec<_>>()
                .try_into()
                .unwrap()
        });
        let [width, height] = bright.size();
        let light = LightField::new(
            width,
            height,
            bright.levels(),
            bright.steps(),
            samples.collect(),
        );
        let tables = SceneTables {
            light: Some(Arc::new(light.unwrap())),
            cover: scene.cover().cloned(),
            ..SceneTables::default()
        };
        let lit = SceneBundle::from_tables(
            1,
            0,
            scene.viewport(),
            scene.clear_color(),
            tables,
            scene.quads().iter().copied(),
            SceneLimits::default(),
        );
        let frame = draw(&lit.unwrap(), false);
        let plain = draw(
            &cover_world_scene(&CoverView {
                amounts: None,
                ..night
            })
            .unwrap(),
            false,
        );
        let deep = CoverLook::default().deep;
        let mut full = 0;
        for (index, id) in frame.semantic_ids.iter().enumerate() {
            let place = i64::from(*id) - 1;
            if !(0..SIZE[0] * SIZE[1]).contains(&place) || in_room([place % 17, place / 17]) {
                continue;
            }
            let pixel = &frame.rgba8[index * 4..index * 4 + 3];
            assert!(pixel.iter().zip(deep).all(|(lit, most)| *lit <= most));
            full += u32::from(lies(pixel));
        }
        assert!(full > 5_000, "{full}");
        assert!(plain.rgba8 != frame.rgba8);
    }

    #[test]
    fn tint_and_greyscale_and_clear_art_keep_their_meaning() {
        let closed = scene(Some([CoverView::CLOSED; 2]));
        let changed = |change: fn(&mut Quad)| {
            let quads = closed.quads().iter().map(|quad| {
                let mut quad = *quad;
                change(&mut quad);
                quad
            });
            let tables = SceneTables {
                light: closed.light().cloned(),
                cover: closed.cover().cloned(),
                ..SceneTables::default()
            };
            let limits = SceneLimits::default();
            let (viewport, black) = (closed.viewport(), [0.0; 4]);
            let scene = SceneBundle::from_tables(1, 0, viewport, black, tables, quads, limits);
            draw(&scene.unwrap(), false)
        };
        let plain = changed(|_| {});
        let index = |tile: [i64; 2]| {
            let id = u32::try_from(tile[1] * SIZE[0] + tile[0] + 1).unwrap();
            let own = |other: &u32| *other == id;
            plain.semantic_ids.iter().position(own).unwrap() * 4
        };
        let at = index([5, 8]);
        let pixel =
            |frame: &FrameOutput| -> [u8; 4] { frame.rgba8[at..at + 4].try_into().unwrap() };
        assert!(lies(&pixel(&plain)));
        // The tint colours the ground, not what lies on it.
        assert_eq!(
            pixel(&changed(|quad| quad.color = [0.3, 0.9, 0.1, 1.0])),
            pixel(&plain)
        );
        let half = pixel(&changed(|quad| quad.color[3] = 0.5));
        assert!(
            half[3] == 128 && half[0].abs_diff(pixel(&plain)[0] / 2) < 2,
            "{half:?}"
        );
        let [red, green, blue, _] = pixel(&changed(|quad| quad.grayscale = 1.0));
        assert!(red == green && green == blue && red > 150);
        let shaded = pixel(&changed(|quad| quad.shade = [0.5; 4]));
        assert!(shaded[0].abs_diff(pixel(&plain)[0] / 2) < 2, "{shaded:?}");
        assert_eq!(pixel(&changed(|quad| quad.shade = [2.0; 4])), pixel(&plain));
    }
}
