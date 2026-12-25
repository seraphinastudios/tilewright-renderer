// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Smooth light over a world: ambient light, coloured lights and the walls
//! that stop them, worked out here as a field of samples a scene carries.

// Every count here is bounded far below what an i64 or an f32 holds exactly.
#![allow(clippy::cast_possible_wrap)]

use crate::{
    Camera, Error, FogField, FogStyle, Level, MAXIMUM_HEIGHT_FIELD_CELLS, Projection, Visibility,
    WorldObject, WorldView, coordinate,
    levels::cells_ok,
    sky::{CHUNK, SkyCache, SkyChanges, SkyInputs, SkyLevel, casters, sky_ok, too_many_shadows},
};
use std::{
    cell::{Cell as Slot, OnceCell},
    collections::BTreeMap,
    sync::Arc,
};
use tilewright_scene::{
    LIGHT_STEPS, LightField, MAXIMUM_LIGHT_LEVELS, MAXIMUM_LIGHT_SAMPLES, MAXIMUM_LIGHT_SIDE, Quad,
    QuadLight,
};

/// Most lights a view may have.
pub const MAXIMUM_LIGHTS: usize = 1_024;

/// Largest radius of a light, in tiles.
pub const MAXIMUM_LIGHT_RADIUS: f32 = 32.0;

/// Largest height of a light above its level, in art pixels.
pub const MAXIMUM_LIGHT_HEIGHT: f32 = 4_096.0;

/// Most samples all of a view's lights may reach together, each light
/// counting [`Lighting::steps`]² for every tile of the square around it. With
/// [`Lighting::tile_height`], every other level it reaches counts twice more.
///
/// Working out the shadows of that many takes from tens of milliseconds to
/// about a second, the most with wide, soft lights among many walls, so
/// lights that move should stay far below it. A view without lighting does no
/// such work, so there they are not counted.
pub const MAXIMUM_LIT_SAMPLES: u64 = 1 << 21;

/// Most samples of a field but for the light on tops of walls. That has never
/// more layers than the rest, so there is always room for it.
const MAXIMUM_PLAIN_SAMPLES: usize = MAXIMUM_LIGHT_SAMPLES / 2;

/// Lights a view. Without it, art shows as it was drawn.
///
/// Colours say what they do to art: 1 leaves it as it is and 0.5 shows it at
/// half its brightness. Lights add up the way light does, so two of 0.5 give
/// about 0.71.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lighting {
    /// The light everywhere, each channel from 0 to 2.
    pub ambient: [f32; 3],
    /// Samples along each side of a tile, 2 to 4. A view too large for its
    /// samples uses fewer.
    pub steps: u32,
    /// How much weaker lights are high above the ground, from 0 to 1.
    /// Ambient light does not weaken.
    pub fade: f32,
    /// The height at which `fade` is complete, in art pixels.
    pub fade_height: f32,
    /// How many art pixels are as high as a tile is wide, which lets lights
    /// reach other levels, by their distance in all three directions. 0 keeps
    /// every light on its own level and off its height.
    pub tile_height: f32,
    /// The brightest a channel gets, above 0 and at most 2. Brighter light
    /// keeps its hue.
    pub maximum: f32,
    /// Upright faces take no light from behind them: a lamp in a room does not
    /// brighten the outside of its walls through a window, and the sun does not
    /// light the shaded side of a house. It counts for faces that show the light
    /// of the tile right in front of them, towards higher x or y, and shows
    /// them the light along that tile's edge.
    pub facing: bool,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            ambient: [1.0; 3],
            steps: 4,
            fade: 0.5,
            fade_height: 96.0,
            tile_height: 0.0,
            maximum: 1.25,
            facing: false,
        }
    }
}

/// A light. It falls off smoothly to nothing at its radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// In tiles; the middle of tile (3, 4) is (3.5, 4.5).
    pub position: [f64; 2],
    pub level: i16,
    /// Art pixels above its level's elevation, from 0 to
    /// [`MAXIMUM_LIGHT_HEIGHT`]. It counts with [`Lighting::tile_height`].
    pub height: f32,
    /// In tiles, above 0 and at most [`MAXIMUM_LIGHT_RADIUS`].
    pub radius: f32,
    /// The light at its centre, each channel from 0 to 4.
    pub color: [f32; 3],
    /// The radius of the light's source in tiles, 0 to 2: how soft the edges
    /// of the shadows it casts are.
    pub softness: f32,
    pub flicker: Option<Flicker>,
}

impl Light {
    /// A steady light on the base level.
    #[must_use]
    pub const fn new(position: [f64; 2], radius: f32, color: [f32; 3]) -> Self {
        Self {
            position,
            level: 0,
            height: 16.0,
            radius,
            color,
            softness: 0.25,
            flicker: None,
        }
    }

    /// Its light at a brightness, as light adds up.
    fn shown(&self, brightness: f32) -> [f32; 3] {
        self.color.map(|value| value * value * brightness)
    }
}

/// Makes a light waver with the view's clock, each light in its own way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flicker {
    /// The most light it loses, from 0 to 1.
    pub depth: f32,
    /// How long it takes from one brightness to the next, at least 1.
    pub millis: u32,
}

/// What of a tile stops light, each from 0, nothing, to 255, all of it.
/// Ambient light passes anything short of 255.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Wall {
    /// The whole tile. A tile of 255 is solid: it shows the light that falls
    /// on its sides towards the viewer. If all tiles beside it are solid but
    /// those behind it, it shows the lamplight of the next tile towards the
    /// viewer, at most two away, that is open or not blocked like this itself.
    pub body: u8,
    /// Thin walls along its sides: towards lower y, higher x, higher y and
    /// lower x. The neighbour's wall on the same line counts too.
    pub sides: [u8; 4],
    /// The floor under the tile, in both directions: a floor, or the roof of
    /// the level below. It counts with [`Lighting::tile_height`].
    pub floor: u8,
}

/// The walls of a rectangle of one level's tiles; there are none outside it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WallField {
    pub origin: [i64; 2],
    pub width: u32,
    pub height: u32,
    /// Row-major.
    pub tiles: Vec<Wall>,
}

/// How much ambient light reaches a rectangle of one level's tiles; all of
/// it reaches the others. It blends smoothly from tile to tile, but not
/// through walls.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AmbientField {
    pub origin: [i64; 2],
    pub width: u32,
    pub height: u32,
    /// Row-major. Each channel multiplies [`Lighting::ambient`]; 255 is all
    /// of it.
    pub tiles: Vec<[u8; 3]>,
}

fn cell<T: Copy>(
    origin: [i64; 2],
    [width, height]: [u32; 2],
    tiles: &[T],
    tile: [i64; 2],
) -> Option<T> {
    let column = u32::try_from(tile[0].checked_sub(origin[0])?).ok()?;
    let row = u32::try_from(tile[1].checked_sub(origin[1])?).ok()?;
    (column < width && row < height)
        .then(|| tiles.get(row as usize * width as usize + column as usize))
        .flatten()
        .copied()
}

impl WallField {
    #[must_use]
    pub fn get(&self, tile: [i64; 2]) -> Wall {
        cell(self.origin, [self.width, self.height], &self.tiles, tile).unwrap_or_default()
    }
}

impl AmbientField {
    #[must_use]
    pub fn get(&self, tile: [i64; 2]) -> [u8; 3] {
        cell(self.origin, [self.width, self.height], &self.tiles, tile).unwrap_or([255; 3])
    }
}

/// Checks a view's light, which changes neither its order nor its budgets.
pub(crate) fn light_ok(view: &WorldView) -> Result<(), Error> {
    let limit = Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    let mut cells = 0;
    for walls in view.walls.values() {
        cells_ok(walls.origin, walls.width, walls.height, walls.tiles.len())?;
        cells += walls.tiles.len();
    }
    for ambient in view.ambient.values() {
        let count = ambient.tiles.len();
        cells_ok(ambient.origin, ambient.width, ambient.height, count)?;
        cells += count;
    }
    if cells > MAXIMUM_HEIGHT_FIELD_CELLS || view.lights.len() > MAXIMUM_LIGHTS {
        return limit;
    }
    let lights_ok = view.lights.values().all(|light| {
        // The bound on tiles keeps the sums exact.
        #[allow(clippy::cast_possible_truncation)]
        let placed = light
            .position
            .iter()
            .all(|value| value.is_finite() && coordinate(value.floor() as i64));
        placed
            && light.radius > 0.0
            && light.radius <= MAXIMUM_LIGHT_RADIUS
            && (0.0..=MAXIMUM_LIGHT_HEIGHT).contains(&light.height)
            && light.color.iter().all(|value| (0.0..=4.0).contains(value))
            && (0.0..=2.0).contains(&light.softness)
            && light
                .flicker
                .is_none_or(|flicker| (0.0..=1.0).contains(&flicker.depth) && flicker.millis > 0)
    });
    // Lights take no work, and so no samples, without lighting.
    let steps = view.lighting.map_or(0, |lighting| lighting.steps);
    let lighting_ok = view.lighting.is_none_or(|lighting| {
        lighting
            .ambient
            .iter()
            .all(|value| (0.0..=2.0).contains(value))
            && (2..=4).contains(&steps)
            && (0.0..=1.0).contains(&lighting.fade)
            && lighting.fade_height.is_finite()
            && lighting.fade_height >= 0.0
            && (lighting.tile_height == 0.0
                || (1.0..=MAXIMUM_LIGHT_HEIGHT).contains(&lighting.tile_height))
            && lighting.maximum > 0.0
            && lighting.maximum <= 2.0
    });
    let sky_ok = view.sky.is_none_or(|sky| {
        // Without heights there is no down.
        let deep = view
            .lighting
            .is_none_or(|lighting| lighting.tile_height > 0.0);
        sky_ok(&sky) && deep
    });
    if !lights_ok || !lighting_ok || !sky_ok {
        return Err(Error::InvalidValue);
    }
    let storeys = storeys(view);
    let lit: u64 = view
        .lights
        .values()
        .map(|light| {
            let [across, down] = Reach::of(light).size;
            let planes = view.lighting.map_or(0, |lighting| {
                2 * Stack::of(light, &lighting, &storeys).storeys.len() - 1
            });
            (across * down * planes) as u64 * u64::from(steps * steps)
        })
        .sum();
    if lit > MAXIMUM_LIT_SAMPLES {
        return limit;
    }
    Ok(())
}

/// The rectangle of tiles a light can reach.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Reach {
    origin: [i64; 2],
    size: [usize; 2],
}

impl Reach {
    #[allow(clippy::cast_possible_truncation)]
    fn of(light: &Light) -> Self {
        let radius = f64::from(light.radius);
        let first = light.position.map(|value| (value - radius).floor() as i64);
        let last = light.position.map(|value| (value + radius).floor() as i64);
        Self {
            origin: first,
            size: [0, 1].map(|axis| usize::try_from(last[axis] - first[axis] + 1).unwrap_or(0)),
        }
    }

    /// With the tiles behind it, if blocked ones there may show its light.
    fn behind(light: &Light, front: &[usize], walls: &[Option<&WallField>]) -> Self {
        let Self { origin, size } = Self::of(light);
        let more = MOST_BLOCKED;
        let behind = more as i64;
        let [across, down] = size.map(|side| (side + more) as i64);
        let first = origin.map(|side| side - behind);
        let mut tiles = (0..down)
            .flat_map(|y| (0..across).map(move |x| [x, y]))
            .filter(|[x, y]| *x.min(y) < behind)
            .map(|[x, y]| [first[0] + x, first[1] + y]);
        let blocked = |tile| {
            let mut walls = walls.iter().flatten();
            walls.any(|walls| ahead(|tile| walls.get(tile), front, tile).is_some())
        };
        if tiles.any(blocked) {
            let size = size.map(|side| side + more);
            return Self {
                origin: first,
                size,
            };
        }
        Self { origin, size }
    }
}

/// Every level with its elevation in art pixels, from the lowest up.
fn storeys(view: &WorldView) -> Vec<(i16, f64)> {
    let unit = f64::from(view.stretch.pixels_per_unit);
    let level = |(number, level): (&i16, &Arc<Level>)| (*number, f64::from(level.elevation) * unit);
    let below = view.levels.range(..0).map(level);
    let above = view.levels.range(1..).map(level);
    below.chain([(0, 0.0)]).chain(above).collect()
}

/// One level a light reaches, its heights in tiles above the light's level.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Storey {
    level: i16,
    floor: f32,
    /// Where the light on its ground and high above it is looked up.
    planes: [f32; 2],
}

/// The levels a light reaches, from the lowest up.
#[derive(Clone, Debug, PartialEq)]
struct Stack {
    storeys: Vec<Storey>,
    /// The height of the light, and the storey that is in.
    height: f32,
    home: usize,
    /// Whether heights count at all.
    deep: bool,
}

impl Stack {
    #[allow(clippy::cast_possible_truncation)]
    fn of(light: &Light, lighting: &Lighting, levels: &[(i16, f64)]) -> Self {
        let own = levels.binary_search_by_key(&light.level, |(level, _)| *level);
        let (Ok(own), true) = (own, lighting.tile_height > 0.0) else {
            // A light on a level the view does not have lights nothing.
            return Self {
                storeys: vec![Storey {
                    level: light.level,
                    floor: 0.0,
                    planes: [0.0; 2],
                }],
                height: 0.0,
                home: 0,
                deep: false,
            };
        };
        let tile = f64::from(lighting.tile_height);
        let above = |elevation: f64| ((elevation - levels[own].1) / tile) as f32;
        let height = light.height / lighting.tile_height;
        let raise = lighting.fade_height / lighting.tile_height;
        let all: Vec<Storey> = (0..levels.len())
            .map(|index| {
                let floor = above(levels[index].1);
                let room = levels
                    .get(index + 1)
                    .map_or(f32::INFINITY, |(_, next)| above(*next) - floor);
                // What stands on a floor takes the light a little above it,
                // and none from above the next one.
                let low = LIFT.min(room / 2.0);
                Storey {
                    level: levels[index].0,
                    floor,
                    planes: [floor + low, floor + raise.max(low).min(room - low)],
                }
            })
            .collect();
        let home = (own..all.len())
            .take_while(|index| all[*index].floor <= height)
            .last()
            .unwrap_or(own);
        // Whether the light reaches either plane of a storey.
        let near = |storey: &Storey| {
            let [low, high] = storey.planes;
            low - light.radius < height && height < high + light.radius
        };
        let first = (0..home).find(|index| near(&all[*index])).unwrap_or(home);
        let last = (home..all.len())
            .rev()
            .find(|index| near(&all[*index]))
            .unwrap_or(home);
        Self {
            storeys: all[first..=last].to_vec(),
            height,
            home: home - first,
            deep: true,
        }
    }
}

/// How far above a floor its light is looked up, in tiles.
const LIFT: f32 = 0.5;

/// How far from a tile's edge its light is looked up, so a point on the edge
/// belongs to its own side of a wall there.
pub(crate) const NUDGE: f32 = 1.0 / 256.0;

/// Points around a light's source, a radius out.
pub(crate) const SOURCE: [[f32; 2]; 8] = [
    [0.980_785_25, 0.195_090_32],
    [0.195_090_32, 0.980_785_25],
    [-0.195_090_32, 0.980_785_25],
    [-0.980_785_25, 0.195_090_32],
    [-0.980_785_25, -0.195_090_32],
    [-0.195_090_32, -0.980_785_25],
    [0.195_090_32, -0.980_785_25],
    [0.980_785_25, -0.195_090_32],
];

/// How much of a part of a light's source is in front of a line it is `ahead`
/// of, if the light's middle is `lamp` ahead. It fades on the other side of the
/// line than the light, over the parts' smallest distance from the middle: a
/// light passes the line smoothly, and parts that walls hold at the middle are
/// all on its side, also right beside the line.
fn in_front(ahead: f32, lamp: f32, softness: f32) -> f32 {
    let own = if lamp >= 0.0 { 1.0 } else { 0.0 };
    let fade = SOURCE[0][1] * softness;
    if fade > 0.0 {
        (own + ahead / fade).clamp(0.0, 1.0)
    } else {
        own
    }
}

/// The samples along a tile's two edges that upright faces stand on, for the
/// light in front of them: the axis across the edge, the sample whose place it
/// has, and where it is kept. A face towards higher y is on the tile's first
/// row and one towards higher x on its first column, kept as the last row.
pub(crate) fn edge_samples(steps: usize) -> impl Iterator<Item = (usize, [usize; 2], [usize; 2])> {
    (0..steps).flat_map(move |along| {
        [
            (1, [along, 0], [along, 0]),
            (0, [0, along], [along, steps - 1]),
        ]
    })
}

/// The four sides of a tile, as [`Wall::sides`] orders them.
const SIDES: [[i64; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

fn solid(wall: Wall) -> bool {
    wall.body == u8::MAX
}

pub(crate) fn beside(tile: [i64; 2], side: usize) -> [i64; 2] {
    [tile[0] + SIDES[side][0], tile[1] + SIDES[side][1]]
}

/// The point of the tile on a side of another that is next to a point of that
/// one.
fn across(side: usize, at: [f32; 2]) -> [f32; 2] {
    match side {
        0 => [at[0], 1.0],
        1 => [0.0, at[1]],
        2 => [at[0], 0.0],
        _ => [1.0, at[1]],
    }
}

/// Which sides of a tile its viewer sees, as indices of [`SIDES`].
const fn front(projection: Projection) -> &'static [usize] {
    match projection {
        Projection::Isometric { .. } => &[1, 2],
        Projection::TopDown { .. } => &[2],
    }
}

/// Where the light at a point of a tile is looked up: at the point itself,
/// or for a solid tile at the points of its open sides beside it, of which
/// the brightest counts. Sides towards the viewer count first.
pub(crate) fn lookups(
    wall: impl Fn([i64; 2]) -> Wall,
    front: &[usize],
    tile: [i64; 2],
    at: [f32; 2],
) -> impl Iterator<Item = ([i64; 2], [f32; 2])> {
    let mut found = [None; 4];
    if solid(wall(tile)) {
        let open = |side: usize| {
            let next = beside(tile, side);
            (!solid(wall(next))).then(|| (next, across(side, at)))
        };
        for (slot, side) in found.iter_mut().zip(front) {
            *slot = open(*side);
        }
        if found.iter().all(Option::is_none) {
            found = [0, 1, 2, 3].map(open);
        }
    } else {
        found[0] = Some((tile, at));
    }
    found.into_iter().flatten()
}

/// Steps towards the viewer to look for the lamplight of a blocked tile: enough
/// for all of 3 × 3 solid ones.
const MOST_BLOCKED: usize = 2;

/// Tiles around a light's reach whose walls count: those ahead of its last ones,
/// and those beside them.
const BEYOND: i64 = MOST_BLOCKED as i64 + 1;

/// For a solid tile that is blocked, the tile in front of it whose lamplight it
/// shows, and whether that is open: of an open one it shows the nearest corner,
/// as its neighbours do there. A tile is blocked if all beside it are solid but
/// those behind it, so from above the sides of a room keep the room's light.
fn ahead(
    wall: impl Fn([i64; 2]) -> Wall,
    front: &[usize],
    tile: [i64; 2],
) -> Option<([i64; 2], bool)> {
    let blocked = |tile| {
        let mut sides = (0..4).filter(|side| !front.contains(&((side + 2) % 4)));
        solid(wall(tile)) && sides.all(|side| solid(wall(beside(tile, side))))
    };
    let next = |tile: &[i64; 2]| Some(front.iter().fold(*tile, |tile, side| beside(tile, *side)));
    let mut tiles = std::iter::successors(Some(tile), next).take(MOST_BLOCKED + 1);
    tiles.next().filter(|tile| blocked(*tile))?;
    let found = tiles.find(|tile| !blocked(*tile))?;
    Some((found, !solid(wall(found))))
}

/// One light's reach over its samples, before its colour: falloff times how
/// much of its source each sample sees.
#[derive(Clone, Debug)]
struct Mask {
    position: [f64; 2],
    radius: f32,
    softness: f32,
    steps: u32,
    front: &'static [usize],
    reach: Reach,
    stack: Stack,
    /// Per storey, the walls around it when it was worked out, [`BEYOND`] tiles
    /// more on each side; empty if there are none.
    walls: Vec<Vec<Wall>>,
    /// The parts of its source, once it was worked out.
    source: Source,
    /// Per storey, once it was in view, its light.
    lit: Vec<Option<Lit>>,
    /// Whether it was in view, and so brought up to date, for the last field.
    current: bool,
}

/// A light's reach over one storey, row by row, `steps` samples a tile each
/// way.
#[derive(Clone, Debug)]
struct Lit {
    ground: Vec<f32>,
    /// High above the ground; empty if heights do not count.
    raised: Vec<f32>,
    /// The tiles whose light was worked out. It is 0 on all others.
    done: Vec<bool>,
}

/// The light of one tile, on the ground and high above it.
type TileLit = [[f32; MOST_SAMPLES]; 2];

/// Most samples a tile has on a plane.
const MOST_SAMPLES: usize = 16;

/// No light at all.
const DARK: TileLit = [[0.0; MOST_SAMPLES]; 2];

impl Lit {
    /// Takes the light off a tile whose samples start at a place, and gives
    /// what it was.
    fn take(&mut self, first: usize, stride: usize, steps: usize) -> TileLit {
        let mut taken = DARK;
        for (taken, plane) in taken.iter_mut().zip([&mut self.ground, &mut self.raised]) {
            if plane.is_empty() {
                continue;
            }
            for (row, taken) in taken.chunks_exact_mut(steps).take(steps).enumerate() {
                let start = first + row * stride;
                taken.copy_from_slice(&plane[start..start + steps]);
                plane[start..start + steps].fill(0.0);
            }
        }
        taken
    }

    /// Whether a tile's light, whose samples start at a place, is this.
    #[allow(clippy::float_cmp)]
    fn is(&self, first: usize, stride: usize, steps: usize, light: &TileLit) -> bool {
        light
            .iter()
            .zip([&self.ground, &self.raised])
            .all(|(light, plane)| {
                plane.is_empty()
                    || light
                        .chunks_exact(steps)
                        .take(steps)
                        .enumerate()
                        .all(|(row, light)| {
                            let start = first + row * stride;
                            plane[start..start + steps] == *light
                        })
            })
    }
}

impl Mask {
    fn walls(reach: Reach, field: Option<&WallField>) -> Vec<Wall> {
        let Some(field) = field else {
            return Vec::new();
        };
        let Reach { origin, size } = reach;
        let [across, down] = size.map(|side| i64::try_from(side).unwrap_or(0));
        let mut any = false;
        let walls = (-BEYOND..down + BEYOND)
            .flat_map(|y| (-BEYOND..across + BEYOND).map(move |x| [x, y]))
            .map(|[x, y]| [origin[0] + x, origin[1] + y])
            .map(|tile| {
                let wall = field.get(tile);
                any |= wall != Wall::default();
                wall
            })
            .collect();
        if any { walls } else { Vec::new() }
    }

    fn new(
        light: &Light,
        steps: u32,
        front: &'static [usize],
        reach: Reach,
        stack: Stack,
        walls: Vec<Vec<Wall>>,
    ) -> Self {
        Self {
            position: light.position,
            radius: light.radius,
            softness: light.softness,
            steps,
            front,
            reach,
            lit: vec![None; stack.storeys.len()],
            stack,
            walls,
            source: Source::default(),
            current: false,
        }
    }

    /// Whether this is still the mask of `light`, but for the walls and the
    /// levels it reaches.
    #[allow(clippy::float_cmp)]
    fn holds(&self, light: &Light, steps: u32, front: &[usize], reach: Reach) -> bool {
        self.position == light.position
            && self.radius == light.radius
            && self.softness == light.softness
            && self.steps == steps
            && self.front == front
            && self.reach == reach
    }

    /// Makes this the mask of the same light that reaches other levels, if its
    /// own storey stays. A storey keeps its light if it and all between it and
    /// the light's stay. Notes the tiles that lose theirs.
    #[allow(clippy::float_cmp)]
    fn restacked(mut self, stack: Stack, changes: &mut Changes) -> Option<Self> {
        if self.stack == stack {
            return Some(self);
        }
        let same = |old: &Storey, new: &Storey| old.level == new.level && old.floor == new.floor;
        let (old, home) = (self.stack.home, stack.home);
        if self.stack.height != stack.height
            || self.stack.deep != stack.deep
            || !same(&self.stack.storeys[old], &stack.storeys[home])
        {
            changes.lamp(&self);
            return None;
        }
        let mut walls = vec![Vec::new(); stack.storeys.len()];
        let mut lit = vec![None; stack.storeys.len()];
        let down = (0..=old).rev().zip((0..=home).rev());
        let up = (old..self.stack.storeys.len()).zip(home..stack.storeys.len());
        for pairs in [
            &mut down.skip(1) as &mut dyn Iterator<Item = (usize, usize)>,
            &mut { up },
        ] {
            for (from, to) in pairs {
                let (from_storey, to_storey) = (&self.stack.storeys[from], &stack.storeys[to]);
                if !same(from_storey, to_storey) {
                    break;
                }
                walls[to] = std::mem::take(&mut self.walls[from]);
                if from_storey.planes == to_storey.planes {
                    lit[to] = self.lit[from].take();
                }
            }
        }
        // What is left lit nothing more.
        changes.lamp(&self);
        self.stack = stack;
        self.walls = walls;
        self.lit = lit;
        self.current = false;
        Some(self)
    }

    /// The first sample of a tile counted from the reach's first, by row and
    /// column.
    fn first(&self, index: usize) -> usize {
        let steps = self.steps as usize;
        let across = self.reach.size[0];
        ((index / across) * across * steps + index % across) * steps
    }

    /// Works out the light on the tiles that are shown and lack it. Given the
    /// walls there are now, if those are others, first takes it from all tiles
    /// that changed walls may touch. Notes the tiles whose light changes.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn light(&mut self, shown: &Shown, walls: Option<Vec<Vec<Wall>>>, changes: &mut Changes) {
        let old = walls.map(|walls| std::mem::replace(&mut self.walls, walls));
        let mut maze = None;
        let steps = self.steps as usize;
        let stride = self.reach.size[0] * steps;
        // What was on the tiles it is taken from.
        let mut before = BTreeMap::new();
        if let Some(old) = old
            && self.lit.iter().any(Option::is_some)
        {
            let new = maze.insert(Maze::new(self, Some(&old)));
            let source = self.source(new);
            if source != self.source {
                changes.lamp(self);
                self.lit.fill(None);
                self.source = source;
            }
            let lit = |lit: &(usize, &Option<Lit>)| lit.1.is_some();
            let mut lit = self.lit.iter().enumerate().filter(lit);
            if let Some((low, _)) = lit.next() {
                let high = lit.next_back().map_or(low, |(high, _)| high);
                let home = self.stack.home;
                for up in [false, true] {
                    let storeys = storeys_from(home, [low, high], up);
                    let stale = new.stale(storeys.clone(), &self.source);
                    for (storey, stale) in storeys.zip(&stale).skip(usize::from(up)) {
                        self.forget(new, (storey, stale), &mut before);
                    }
                }
            }
        }
        let missing: Vec<(usize, Vec<bool>)> = (0..self.lit.len())
            .filter_map(|storey| {
                let level = self.stack.storeys[storey].level;
                let blocks = shown.level(level)?;
                let done = self.lit[storey].as_ref().map(|lit| lit.done.as_slice());
                let tiles = (0..self.reach.size[1]).flat_map(|y| {
                    (0..self.reach.size[0]).map(move |x| [x, y].map(|side| side as i64))
                });
                let missing = tiles.enumerate().map(|(index, tile)| {
                    let tile = [0, 1].map(|axis| self.reach.origin[axis] + tile[axis]);
                    !done.is_some_and(|done| done[index]) && shown.has(blocks, tile)
                });
                let missing: Vec<bool> = missing.collect();
                missing.contains(&true).then_some((storey, missing))
            })
            .collect();
        if let [Some((first, _)), Some((last, _))] = [missing.first(), missing.last()] {
            let most = [*first, *last];
            let maze = maze.unwrap_or_else(|| Maze::new(self, None));
            // A solid tile looks at those beside it, or beside one ahead.
            let mut area = [[usize::MAX; 2], [0; 2]];
            for (_, missing) in &missing {
                for index in (0..missing.len()).filter(|index| missing[*index]) {
                    let place = [index % self.reach.size[0], index / self.reach.size[0]];
                    for axis in 0..2 {
                        let at = place[axis] + Maze::MARGIN;
                        area[0][axis] = area[0][axis].min(at - 1);
                        area[1][axis] = area[1][axis].max(at + 1 + MOST_BLOCKED);
                    }
                }
            }
            if self.lit.iter().all(Option::is_none) {
                self.source = self.source(&maze);
            }
            let ways = KnownWays {
                maze: &maze,
                source: &self.source,
                home: self.stack.home,
                most,
                area,
                parts: Default::default(),
            };
            for (storey, missing) in missing {
                let mut lit = self.lit[storey].take().unwrap_or_else(|| {
                    let tiles = self.reach.size[0] * self.reach.size[1];
                    let count = tiles * steps * steps;
                    Lit {
                        ground: vec![0.0; count],
                        raised: vec![0.0; if self.stack.deep { count } else { 0 }],
                        done: vec![false; tiles],
                    }
                });
                self.trace(&maze, &ways, (storey, &missing), &mut lit);
                for index in (0..missing.len()).filter(|index| missing[*index]) {
                    let before = before.get(&(storey, index)).unwrap_or(&DARK);
                    if !lit.is(self.first(index), stride, steps, before) {
                        changes.tile(self.stack.storeys[storey].level, self.tile(index));
                    }
                }
                self.lit[storey] = Some(lit);
            }
        }
    }

    /// Takes the light from the tiles of a storey that changed walls may touch.
    fn forget(
        &mut self,
        maze: &Maze,
        (storey, stale): (usize, &[bool]),
        before: &mut BTreeMap<(usize, usize), TileLit>,
    ) {
        let Some(mut lit) = self.lit[storey].take() else {
            return;
        };
        let steps = self.steps as usize;
        let across = self.reach.size[0];
        for index in 0..lit.done.len() {
            let tile = [index % across, index / across].map(|side| side as i64);
            // A solid tile shows the light beside it, so its neighbours count.
            let near = SIDES.map(|[x, y]| [tile[0] + x, tile[1] + y]);
            let mut ahead =
                (0..=BEYOND).flat_map(|y| (-1..=BEYOND).map(move |x| [tile[0] + x, tile[1] + y]));
            if lit.done[index]
                && (solid(self.wall(storey, tile)) && ahead.any(|tile| stale[maze.place(tile)])
                    || stale[maze.place(tile)]
                    || near.iter().any(|tile| stale[maze.place(*tile)]))
            {
                lit.done[index] = false;
                let light = lit.take(self.first(index), across * steps, steps);
                before.insert((storey, index), light);
            }
        }
        self.lit[storey] = Some(lit);
    }

    /// The tile of the world at a place in the reach.
    fn tile(&self, index: usize) -> [i64; 2] {
        let across = self.reach.size[0];
        let place = [index % across, index / across];
        [0, 1].map(|axis| self.reach.origin[axis] + place[axis] as i64)
    }

    /// The light on a level, if it reaches it.
    fn on(&self, level: i16) -> Option<&Lit> {
        let storeys = &self.stack.storeys;
        let storey = storeys.binary_search_by_key(&level, |storey| storey.level);
        self.lit[storey.ok()?].as_ref()
    }

    /// The wall of a storey's tile counted from the reach's first.
    fn wall(&self, storey: usize, tile: [i64; 2]) -> Wall {
        let [across, down] = self.reach.size.map(|side| side as i64 + 2 * BEYOND);
        let [x, y] = tile.map(|value| value + BEYOND);
        let walls = &self.walls[storey];
        if walls.is_empty() || x < 0 || y < 0 || x >= across || y >= down {
            return Wall::default();
        }
        usize::try_from(y * across + x).map_or_else(|_| Wall::default(), |index| walls[index])
    }

    /// Its position, counted from the reach's first tile, so it is as precise
    /// far from the origin as near it. So is everything worked out from it.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn center(&self) -> [f32; 2] {
        std::array::from_fn(|axis| (self.position[axis] - self.reach.origin[axis] as f64) as f32)
    }

    /// The wall of the tile a point on its own storey is in.
    #[allow(clippy::cast_possible_truncation)]
    fn beside(&self, point: [f32; 2]) -> Wall {
        self.wall(self.stack.home, point.map(|value| value.floor() as i64))
    }

    /// The middle of its source.
    #[allow(clippy::float_cmp)]
    fn lamp(&self) -> [f32; 2] {
        let center = self.center();
        // A light on the edge of a solid tile hangs outside it.
        let on_edge = center.map(|value| value == value.floor());
        [[false, false], [true, false], [false, true], [true, true]]
            .into_iter()
            .filter(|moved| [0, 1].iter().all(|axis| on_edge[*axis] || !moved[*axis]))
            .map(|moved| [0, 1].map(|axis| center[axis] - if moved[axis] { NUDGE } else { 0.0 }))
            .find(|point| !solid(self.beside(*point)))
            .unwrap_or(center)
    }

    /// Where its parts are.
    #[allow(clippy::float_cmp)]
    fn source(&self, maze: &Maze) -> Source {
        let (home, height) = (self.stack.home, self.stack.height);
        let raise = |[x, y]: [f32; 2]| [x, y, height];
        let lamp = self.lamp();
        // The source keeps to its own side of anything beside it that stops
        // light, whose own body would not count for a point inside it.
        SOURCE.map(|[x, y]| {
            let point = [lamp[0] + x * self.softness, lamp[1] + y * self.softness];
            let beside =
                point.map(f32::floor) != lamp.map(f32::floor) && self.beside(point).body > 0;
            if beside || self.passes(maze, (raise(lamp), home), raise(point)) < 1.0 {
                raise(lamp)
            } else {
                raise(point)
            }
        })
    }

    /// How bright the light is at a point this far above it, wherever its walls
    /// are.
    fn falloff(&self, center: [f32; 2], point: [f32; 2], above: f32) -> f32 {
        let [x, y] = [point[0] - center[0], point[1] - center[1]];
        let away = x * x + y * y + above * above;
        let near = (1.0 - away / (self.radius * self.radius)).max(0.0);
        near * near
    }

    /// Works out the light on the missing tiles of a storey, which have none.
    #[allow(clippy::cast_precision_loss)]
    fn trace(
        &self,
        maze: &Maze,
        ways: &KnownWays<'_>,
        (storey, missing): (usize, &[bool]),
        lit: &mut Lit,
    ) {
        let sight = Sight::new(self, maze, ways, storey);
        let steps = self.steps as usize;
        let across = self.reach.size[0];
        for index in (0..missing.len()).filter(|index| missing[*index]) {
            lit.done[index] = true;
            let tile = [index % across, index / across].map(|side| side as i64);
            let first = self.first(index);
            let row = |row: usize| first + row * across * steps;
            sight.light(tile, |[column, step], light| {
                lit.ground[row(step) + column] = light[0];
                if self.stack.deep {
                    lit.raised[row(step) + column] = light[1];
                }
            });
        }
    }

    /// How much of the source a point sees, given how much of each part it does.
    /// Points that see all or nothing of every second part of it are not looked
    /// at closer.
    #[allow(clippy::float_cmp)]
    fn seen(part: impl Fn(usize) -> f32) -> f32 {
        let half = |first: usize| [0, 2, 4, 6].map(|index| part(first + index));
        let even = half(0);
        if even.iter().all(|part| *part == even[0]) {
            return even[0];
        }
        (even.iter().sum::<f32>() + half(1).iter().sum::<f32>()) / 8.0
    }

    /// Whether every point of a tile at a height sees all of a part of the
    /// source or none of it, if that is certain. The ways are only asked for if
    /// floors do not tell.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn sees<'a>(
        &self,
        maze: &Maze,
        (tile, storey, height): ([i64; 2], usize, f32),
        part: usize,
        ways: impl Fn() -> &'a Ways,
    ) -> Option<bool> {
        let home = self.stack.home;
        let to = self.source[part];
        // Whether all light or none passes a floor on every way there.
        let floor = |upper: usize| {
            let along = (self.stack.storeys[upper].floor - height) / (to[2] - height);
            if !(0.0..=1.0).contains(&along) {
                return None;
            }
            let ends = [0, 1].map(|axis| {
                let end = |side: i64| {
                    let from = (tile[axis] + side) as f32;
                    from + (to[axis] - from) * along
                };
                [
                    (end(0) - SLACK).floor() as i64,
                    (end(1) + SLACK).floor() as i64,
                ]
            });
            let mut any = 0;
            let mut all = FLOOR;
            for y in ends[1][0]..=ends[1][1] {
                for x in ends[0][0]..=ends[0][1] {
                    let cell = maze.cells[upper][maze.place([x, y])];
                    any |= cell.dim;
                    all &= cell.shut;
                }
            }
            match (any & FLOOR, all) {
                (0, _) => Some(true),
                (_, FLOOR) => Some(false),
                _ => None,
            }
        };
        let mut clear = Some(true);
        for upper in storey.min(home) + 1..=storey.max(home) {
            match floor(upper) {
                Some(true) => {}
                Some(false) => return Some(false),
                None => clear = None,
            }
        }
        let ways = ways();
        if ways.open.empty() {
            return Some(false);
        }
        clear.filter(|_| ways.dim.empty())
    }

    /// What [`Self::passes`] gives from a point to a part of the source, if the
    /// ways from its tile tell without following it.
    fn known(
        &self,
        ways: &Ways,
        maze: &Maze,
        point: ([f32; 3], usize),
        part: [f32; 3],
    ) -> Option<f32> {
        let [x, y, _] = point.0;
        let turn = turn([x - part[0], y - part[1]], ways.wraps);
        if !ways.open.has(turn) {
            return Some(0.0);
        }
        match self.floors(maze, point, part) {
            Some(false) => Some(0.0),
            Some(true) if !ways.dim.has(turn) => Some(1.0),
            _ => None,
        }
    }

    /// Whether all light or none passes the floors between a point in a storey
    /// and one in the light's, if that is certain.
    #[allow(clippy::cast_possible_truncation)]
    fn floors(&self, maze: &Maze, (from, storey): ([f32; 3], usize), to: [f32; 3]) -> Option<bool> {
        let home = self.stack.home;
        let mut clear = Some(true);
        for upper in storey.min(home) + 1..=storey.max(home) {
            let part = (self.stack.storeys[upper].floor - from[2]) / (to[2] - from[2]);
            let point = [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * part);
            let tile = point.map(f32::floor);
            // Rounding may put a point by an edge on either side of it, and
            // floors at huge heights outside the ray.
            let sure = (0.0..=1.0).contains(&part)
                && [0, 1].iter().all(|axis| {
                    let within = point[*axis] - tile[*axis];
                    (SLACK..=1.0 - SLACK).contains(&within)
                });
            if !sure {
                clear = None;
                continue;
            }
            let cell = maze.cells[upper][maze.place(tile.map(|side| side as i64))];
            if cell.shut & FLOOR != 0 {
                return Some(false);
            }
            if cell.dim & FLOOR != 0 {
                clear = None;
            }
        }
        clear
    }

    /// How much light passes from a point in a storey to one in the light's.
    /// The tile the first lies in does not count, nor does the second's.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn passes(&self, maze: &Maze, (from, mut storey): ([f32; 3], usize), to: [f32; 3]) -> f32 {
        let last = self.stack.home;
        let mut tile = [from[0], from[1]].map(|value| value.floor() as i64);
        let end = [to[0], to[1]].map(|value| value.floor() as i64);
        let mut left = [0, 1].map(|axis| (end[axis] - tile[axis]).abs());
        let way: [f32; 3] = std::array::from_fn(|axis| to[axis] - from[axis]);
        // The side it leaves tiles by on each axis, and how far along the ray
        // the next such edge lies.
        let sides = [
            if way[0] > 0.0 { 1 } else { 3 },
            if way[1] > 0.0 { 2 } else { 0 },
        ];
        let edge = |axis: usize, tile: i64| {
            let edge = if way[axis] > 0.0 { tile + 1 } else { tile };
            (edge as f32 - from[axis]) / way[axis]
        };
        let mut next = [edge(0, tile[0]), edge(1, tile[1])];
        // And the next floor.
        let floor = |storey: usize| {
            if storey == last {
                f32::INFINITY
            } else if way[2] == 0.0 {
                0.0
            } else {
                let upper = storey.max(last.min(storey + 1));
                (self.stack.storeys[upper].floor - from[2]) / way[2]
            }
        };
        let mut next_floor = floor(storey);
        let clear = |opacity: u8| f32::from(u8::MAX - opacity) / f32::from(u8::MAX);
        // Most tiles stop nothing or everything, so the exact share is only
        // looked up where one lets part of the light through.
        let mut light = 1.0;
        let mut at = maze.place(tile);
        while left != [0, 0] || storey != last {
            let axis = usize::from(left[0] == 0 || (left[1] != 0 && next[1] < next[0]));
            if left == [0, 0] || next_floor < next[axis] {
                let upper = storey.max(last.min(storey + 1));
                let cell = maze.cells[upper][at];
                if cell.shut & FLOOR != 0 {
                    return 0.0;
                }
                if cell.dim & FLOOR != 0 {
                    light *= clear(self.wall(upper, tile).floor);
                }
                storey = if last > storey {
                    storey + 1
                } else {
                    storey - 1
                };
                next_floor = floor(storey);
            } else {
                let side = sides[axis];
                let cell = maze.cells[storey][at];
                if cell.shut & (1 << side) != 0 {
                    return 0.0;
                }
                let from = tile;
                tile = beside(tile, side);
                at = maze.beside(at, side);
                if cell.dim & (1 << side) != 0 {
                    // One at a time: multiplied together first, they round
                    // differently.
                    light *= clear(self.wall(storey, from).sides[side]);
                    light *= clear(self.wall(storey, tile).sides[(side + 2) % 4]);
                }
                left[axis] -= 1;
                next[axis] = edge(axis, tile[axis]);
            }
            if left != [0, 0] || storey != last {
                let cell = maze.cells[storey][at];
                if cell.shut & BODY != 0 {
                    return 0.0;
                }
                if cell.dim & BODY != 0 {
                    light *= clear(self.wall(storey, tile).body);
                }
            }
        }
        light
    }
}

/// Whether all points of a tile see all or nothing of each part of a source,
/// per plane, if that is certain, once asked for.
type TileSight = [[Slot<Option<Option<bool>>>; 8]; 2];

/// What the tiles of one storey see of a light.
struct Sight<'a> {
    mask: &'a Mask,
    maze: &'a Maze,
    ways: &'a KnownWays<'a>,
    storey: usize,
    planes: [f32; 2],
    /// The light's middle.
    center: [f32; 2],
    /// Whether nothing stops any of it.
    open: bool,
    /// By place in the maze. Empty if rays are so short that they are followed
    /// sooner than all ways are found.
    known: Vec<TileSight>,
}

impl<'a> Sight<'a> {
    fn new(mask: &'a Mask, maze: &'a Maze, ways: &'a KnownWays<'a>, storey: usize) -> Self {
        let open = mask.walls.iter().all(Vec::is_empty);
        let short = mask.reach.size.iter().all(|side| *side <= SHORT);
        let known = if open || short {
            Vec::new()
        } else {
            vec![TileSight::default(); maze.cells[storey].len()]
        };
        Self {
            mask,
            maze,
            ways,
            storey,
            planes: mask.stack.storeys[storey].planes,
            center: mask.center(),
            open,
            known,
        }
    }

    /// Whether all of a tile sees all or nothing of a part, if that is certain.
    fn tells(&self, tile: [i64; 2], plane: usize, part: usize) -> Option<bool> {
        let at = self.maze.place(tile);
        let known = &self.known.get(at)?[plane][part];
        known.get().unwrap_or_else(|| {
            let from = (tile, self.storey, self.planes[plane]);
            let ways = || &self.ways.get(part, self.storey)[at];
            let found = self.mask.sees(self.maze, from, part, ways);
            known.set(Some(found));
            found
        })
    }

    /// How much of the source all of a tile sees, as [`Mask::seen`] counts it.
    fn whole(&self, tile: [i64; 2], plane: usize) -> Option<f32> {
        if self.open {
            return Some(1.0);
        }
        let first = self.tells(tile, plane, 0)?;
        let mut others = [2, 4, 6].into_iter();
        let same = others.all(|part| self.tells(tile, plane, part) == Some(first));
        same.then_some(if first { 1.0 } else { 0.0 })
    }

    /// How much of the source a point of a tile sees.
    fn seen(&self, tile: [i64; 2], [x, y]: [f32; 2], plane: usize) -> f32 {
        let point = ([x, y, self.planes[plane]], self.storey);
        Mask::seen(|part| {
            let to = self.mask.source[part];
            let known = match self.tells(tile, plane, part) {
                Some(all) => Some(if all { 1.0 } else { 0.0 }),
                None if self.known.is_empty() => None,
                None => {
                    let ways = &self.ways.get(part, self.storey)[self.maze.place(tile)];
                    self.mask.known(ways, self.maze, point, to)
                }
            };
            known.unwrap_or_else(|| self.mask.passes(self.maze, point, to))
        })
    }

    /// Gives the light at each sample of a tile, on both planes, unless it is
    /// too far away.
    #[allow(clippy::cast_precision_loss)]
    fn light(&self, tile: [i64; 2], mut give: impl FnMut([usize; 2], [f32; 2])) {
        let (steps, stack) = (self.mask.steps as usize, &self.mask.stack);
        let step = |index: usize| index as f32 / (steps - 1) as f32;
        let samples = (0..steps).flat_map(|row| (0..steps).map(move |column| [column, row]));
        let falloff = |point: [f32; 2]| {
            let above = self.planes.map(|plane| plane - stack.height);
            above.map(|above| self.mask.falloff(self.center, point, above))
        };
        let wall = |tile| self.mask.wall(self.storey, tile);
        // What all of a tile sees need not be asked at each sample, but a solid
        // one shows what those beside it see.
        if !solid(wall(tile)) {
            let near = [0, 1].map(|axis| {
                let first = tile[axis] as f32;
                self.center[axis].clamp(first, first + 1.0)
            });
            if falloff(near).iter().all(|light| *light <= 0.0) {
                return;
            }
            if let [Some(low), Some(high)] = [0, 1].map(|plane| self.whole(tile, plane)) {
                for at in samples {
                    let light = falloff([0, 1].map(|axis| tile[axis] as f32 + step(at[axis])));
                    give(at, [light[0] * low, light[1] * high]);
                }
                return;
            }
        }
        let ahead = ahead(wall, self.mask.front, tile);
        for sample in samples {
            let mut brightest = [0.0_f32; 2];
            let (tile, at) = match ahead {
                Some((tile, true)) => (tile, [0.0; 2]),
                ahead => (ahead.map_or(tile, |(tile, _)| tile), sample.map(step)),
            };
            for (tile, at) in lookups(wall, self.mask.front, tile, at) {
                let corner = tile.map(|value| value as f32);
                let light = falloff([corner[0] + at[0], corner[1] + at[1]]);
                let inside = at.map(|value| value.clamp(NUDGE, 1.0 - NUDGE));
                let inside = [corner[0] + inside[0], corner[1] + inside[1]];
                let seen = |plane: usize| {
                    if light[plane] <= 0.0 || self.open {
                        return 1.0;
                    }
                    let whole = self.whole(tile, plane);
                    whole.unwrap_or_else(|| self.seen(tile, inside, plane))
                };
                // Up a storey's own height the light's way does not change, and
                // the nearer plane is lit wherever the other one is.
                let shown = if self.storey == stack.home {
                    [seen(usize::from(light[1] > light[0])); 2]
                } else {
                    [seen(0), if stack.deep { seen(1) } else { 1.0 }]
                };
                for plane in 0..2 {
                    brightest[plane] = brightest[plane].max(light[plane] * shown[plane]);
                }
            }
            give(sample, brightest);
        }
    }
}

/// More than rays are off by, in tiles, from counting in rounded numbers: that
/// is less than 1/20,000.
const SLACK: f32 = 1.0 / 4_096.0;

/// The most tiles a light may reach across for its rays to be followed without
/// finding the ways to it first.
const SHORT: usize = 8;

/// The parts of a light's source.
type Source = [[f32; 3]; 8];

/// What of a tile stops light, as bits: the edge on each of its sides, by the
/// index of [`SIDES`] and with the neighbour's wall there, and these.
const BODY: u8 = 1 << 4;
const FLOOR: u8 = 1 << 5;

#[derive(Clone, Copy, Debug, Default)]
struct Cell {
    /// What stops all of it.
    shut: u8,
    /// What stops any of it.
    dim: u8,
    /// Whether the tile's walls changed.
    changed: bool,
}

/// A direction as a number that grows as it turns from x to y: from 0 to 4 all
/// the way round, or with `wraps` from -2 to 2.
fn turn([x, y]: [f32; 2], wraps: bool) -> f32 {
    let part = |side: f32| side.abs() / (x.abs() + y.abs());
    match (x >= 0.0, y >= 0.0) {
        (true, true) => part(y),
        (false, true) => 1.0 + part(x),
        (false, false) => 2.0 + part(y),
        (true, false) => part(x) - if wraps { 1.0 } else { -3.0 },
    }
}

/// The directions from one to another, or none if they are the wrong way round.
#[derive(Clone, Copy, Debug)]
struct Span([f32; 2]);

impl Span {
    const NONE: Self = Self([f32::INFINITY, f32::NEG_INFINITY]);
    const ALL: Self = Self([f32::NEG_INFINITY, f32::INFINITY]);

    fn empty(self) -> bool {
        self.0[0] > self.0[1]
    }

    fn has(self, turn: f32) -> bool {
        // What is no number is in every span, to be on the safe side.
        !(turn < self.0[0] || turn > self.0[1])
    }

    /// The directions in both.
    fn within(self, other: Self) -> Self {
        let both = Self([self.0[0].max(other.0[0]), self.0[1].min(other.0[1])]);
        if both.empty() { Self::NONE } else { both }
    }

    /// The directions in either, and those between them.
    fn and(self, other: Self) -> Self {
        Self([self.0[0].min(other.0[0]), self.0[1].max(other.0[1])])
    }

    fn turned(self, by: f32) -> Self {
        Self(self.0.map(|turn| turn + by))
    }
}

/// What is known of all straight ways from a tile to one part of a light's
/// source, by the direction in which the part sees where they start.
#[derive(Clone, Copy, Debug)]
struct Ways {
    /// Where some light may pass. None does in other directions.
    open: Span,
    /// Where some light may be lost to walls. None is in other directions,
    /// but floors that let part of it through do not count here:
    /// [`Mask::floors`] finds those.
    dim: Span,
    /// How [`turn`] counts for this tile, so its directions lie together.
    wraps: bool,
}

impl Ways {
    const NONE: Self = Self {
        open: Span::NONE,
        dim: Span::NONE,
        wraps: false,
    };
}

/// The ways to each part of a source, worked out when first asked for: most
/// lights need only every second one in most places.
struct KnownWays<'a> {
    maze: &'a Maze,
    source: &'a Source,
    home: usize,
    /// The lowest and the highest storey asked for.
    most: [usize; 2],
    /// The cells asked for. Nothing is found out about others, unless they are
    /// on the way.
    area: Cells,
    parts: [PartWays; 8],
}

/// The storeys from a light's down, or from there up, as far as `most`, the
/// lowest and the highest asked for.
fn storeys_from(
    home: usize,
    [low, high]: [usize; 2],
    up: bool,
) -> impl Iterator<Item = usize> + Clone {
    let count = if up {
        high.max(home) - home
    } else {
        home - low.min(home)
    };
    (0..=count).map(move |away| if up { home + away } else { home - away })
}

/// The ways to one part of a source, by storey, once asked for.
#[derive(Default)]
struct PartWays {
    /// In the light's storey, and the edges of its tiles towards the part.
    home: OnceCell<(Vec<Ways>, Vec<[Span; 2]>)>,
    /// From the storey below that down, and from the one above it up.
    away: [OnceCell<Vec<Vec<Ways>>>; 2],
}

impl KnownWays<'_> {
    /// The ways to a part from each tile of a storey.
    fn get(&self, part: usize, storey: usize) -> &[Ways] {
        let known = &self.parts[part];
        let to = self.source[part];
        let (home, edges) = known
            .home
            .get_or_init(|| self.maze.ways_home(self.home, to, self.area));
        if storey == self.home {
            return home;
        }
        let up = usize::from(storey > self.home);
        let away = known.away[up].get_or_init(|| {
            let mut all: Vec<Vec<Ways>> = Vec::new();
            let mut add = |at: usize| {
                let before = all.last().unwrap_or(home);
                let ways = self
                    .maze
                    .ways_on((self.home, at), before, edges, (to, self.area));
                all.push(ways);
            };
            let storeys = storeys_from(self.home, self.most, up == 1);
            storeys.skip(1).for_each(&mut add);
            all
        });
        &away[storey.abs_diff(self.home) - 1]
    }
}

/// The first and the last cell of a rectangle, each by column and row.
type Cells = [[usize; 2]; 2];

/// The walls around a light, for finding ways through them.
struct Maze {
    /// Per storey, [`Self::MARGIN`] tiles more on each side than the reach: a
    /// wall also stands on the edge of the tile beside its own. The source lies
    /// less than 2 tiles from the light.
    cells: Vec<Vec<Cell>>,
    size: [usize; 2],
}

impl Maze {
    const MARGIN: usize = MOST_BLOCKED + 2;

    /// The walls around a light, and which differ from these `old` ones.
    fn new(mask: &Mask, old: Option<&[Vec<Wall>]>) -> Self {
        let size = mask.reach.size.map(|side| side + 2 * Self::MARGIN);
        let mut maze = Self {
            cells: vec![vec![Cell::default(); size[0] * size[1]]; mask.walls.len()],
            size,
        };
        let [across, down] = mask.reach.size.map(|side| side as i64);
        let tiles = || {
            (-BEYOND..down + BEYOND).flat_map(|y| (-BEYOND..across + BEYOND).map(move |x| [x, y]))
        };
        for storey in 0..mask.walls.len() {
            let walls = &mask.walls[storey];
            for (tile, wall) in tiles().zip(walls) {
                let at = maze.place(tile);
                let mut stop = |at: usize, bit: u8, opacity: u8| {
                    let cell = &mut maze.cells[storey][at];
                    cell.shut |= if opacity == u8::MAX { bit } else { 0 };
                    cell.dim |= if opacity > 0 { bit } else { 0 };
                };
                stop(at, BODY, wall.body);
                stop(at, FLOOR, wall.floor);
                for (side, opacity) in wall.sides.into_iter().enumerate() {
                    stop(at, 1 << side, opacity);
                    let next = Self::step(size[0], at, side);
                    stop(next, 1 << ((side + 2) % 4), opacity);
                }
            }
            if let Some(old) = old.map(|old| &old[storey])
                && old != walls
            {
                for (index, tile) in tiles().enumerate() {
                    let at = maze.place(tile);
                    let wall = |walls: &[Wall]| walls.get(index).copied().unwrap_or_default();
                    maze.cells[storey][at].changed = wall(old) != wall(walls);
                }
            }
        }
        maze
    }

    /// Where a tile counted from the reach's first is among the cells.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn place(&self, [x, y]: [i64; 2]) -> usize {
        let margin = Self::MARGIN as i64;
        (y + margin) as usize * self.size[0] + (x + margin) as usize
    }

    /// All of its cells.
    fn all(&self) -> Cells {
        [[0; 2], self.size.map(|side| side - 1)]
    }

    /// The tile at a place.
    fn tile(&self, at: usize) -> [i64; 2] {
        [at % self.size[0], at / self.size[0]].map(|side| side as i64 - Self::MARGIN as i64)
    }

    /// The place beside another, on a side of it.
    const fn step(width: usize, at: usize, side: usize) -> usize {
        match side {
            0 => at - width,
            1 => at + 1,
            2 => at + width,
            _ => at - 1,
        }
    }

    const fn beside(&self, at: usize, side: usize) -> usize {
        Self::step(self.size[0], at, side)
    }

    /// Whether walls that changed may lie on a way from a tile to the source,
    /// for each of these storeys, which go up or down from the light's.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn stale(&self, storeys: impl Iterator<Item = usize>, source: &Source) -> Vec<Vec<bool>> {
        let ends = source.map(|[x, y, _]| self.place([x, y].map(|value| value.floor() as i64)));
        let mut all: Vec<Vec<bool>> = Vec::new();
        for at in storeys {
            let mut stale: Vec<bool> = self.cells[at].iter().map(|cell| cell.changed).collect();
            if let Some(before) = all.last() {
                for (stale, before) in stale.iter_mut().zip(before) {
                    *stale |= before;
                }
            }
            for (index, end) in ends.iter().enumerate() {
                if !ends[..index].contains(end) {
                    self.outwards(*end, self.all(), |here, sides| {
                        for side in sides.into_iter().flatten() {
                            stale[here] |= stale[self.beside(here, side)];
                        }
                    });
                }
            }
            all.push(stale);
        }
        all
    }

    /// Goes over the tiles of an area, and those between it and a goal, from the
    /// goal outwards. Each comes with its sides towards the goal along x and
    /// along y, so every such step leads to a tile it has been to.
    fn outwards(&self, goal: usize, area: Cells, mut visit: impl FnMut(usize, [Option<usize>; 2])) {
        let across = self.size[0];
        let [end_x, end_y] = [goal % across, goal / across];
        let order = |axis: usize, end: usize| {
            let [first, last] = area.map(|corner| corner[axis]);
            (end..=last.max(end)).chain((first.min(end)..end).rev())
        };
        for y in order(1, end_y) {
            for x in order(0, end_x) {
                let sides = [
                    (x != end_x).then_some(if x < end_x { 1 } else { 3 }),
                    (y != end_y).then_some(if y < end_y { 2 } else { 0 }),
                ];
                visit(y * across + x, sides);
            }
        }
    }

    /// What is known of the ways from every tile of the light's storey to a part
    /// of the source, and the edges of the tiles towards it along x and y, which
    /// are the same on every storey.
    fn ways_home(&self, home: usize, part: [f32; 3], area: Cells) -> (Vec<Ways>, Vec<[Span; 2]>) {
        let goal = self.goal(part);
        let end = self.tile(goal);
        let mut edges = vec![[Span::ALL; 2]; self.cells[home].len()];
        self.outwards(goal, area, |here, sides| {
            let tile = self.tile(here);
            for (side, edge) in sides.into_iter().zip(&mut edges[here]) {
                if let Some(side) = side {
                    *edge = Self::edge(tile, side, part, tile[0] > end[0]);
                }
            }
        });
        (self.ways(home, None, &edges, goal, area), edges)
    }

    /// The same for a storey away from the light's `home`, from what is known of
    /// the one next to it on the way there.
    fn ways_on(
        &self,
        (home, at): (usize, usize),
        before: &[Ways],
        edges: &[[Span; 2]],
        (part, area): ([f32; 3], Cells),
    ) -> Vec<Ways> {
        let next = if at > home { at - 1 } else { at + 1 };
        let before = Some((next, before, next == home));
        self.ways(at, before, edges, self.goal(part), area)
    }

    /// The place of the tile a part of the source is in.
    #[allow(clippy::cast_possible_truncation)]
    fn goal(&self, part: [f32; 3]) -> usize {
        self.place([part[0], part[1]].map(|value| value.floor() as i64))
    }

    /// What is known of the ways from every tile of a storey to a place in the
    /// light's, given what is `before` it: a storey, what is known there, and
    /// whether it is the light's.
    ///
    /// A straight way only ever steps towards its end, along x, along y or
    /// through a floor, and keeps its direction. So the ways from a tile are
    /// those that go on from where each step leads and that cross the edge it
    /// takes.
    fn ways(
        &self,
        at: usize,
        before: Option<(usize, &[Ways], bool)>,
        edges: &[[Span; 2]],
        goal: usize,
        area: Cells,
    ) -> Vec<Ways> {
        let end = self.tile(goal);
        let mut ways = vec![Ways::NONE; self.cells[at].len()];
        let cells = &self.cells[at];
        self.outwards(goal, area, |here, sides| {
            let tile = self.tile(here);
            let wraps = tile[0] > end[0];
            let mut found = Ways {
                wraps,
                ..Ways::NONE
            };
            let mut step = |shut: bool, dim: bool, edge: Span, next: &Ways| {
                // Straight above or below the end is where directions of tiles
                // that wrap meet those of tiles that do not.
                let by = if wraps && !next.wraps && tile[1] < end[1] {
                    -4.0
                } else {
                    0.0
                };
                let on = |span: Span| span.turned(by).within(edge);
                if !shut {
                    found.open = found.open.and(on(next.open));
                }
                found.dim = found.dim.and(if dim { edge } else { on(next.dim) });
            };
            for (side, edge) in sides.into_iter().zip(edges[here]) {
                let Some(side) = side else {
                    continue;
                };
                let next = self.beside(here, side);
                let ends = before.is_none() && next == goal;
                let body = if ends { 0 } else { BODY };
                let stops = |own: u8, into: u8| own & (1 << side) | into & body != 0;
                let (own, into) = (cells[here], cells[next]);
                step(
                    stops(own.shut, into.shut),
                    stops(own.dim, into.dim),
                    edge,
                    &ways[next],
                );
            }
            if let Some((next, below, home)) = before {
                // Through a floor, to the same tile of the storey before.
                let floor = self.cells[at.max(next)][here];
                let into = self.cells[next][here];
                let body = if home && here == goal { 0 } else { BODY };
                step(
                    floor.shut & FLOOR | into.shut & body != 0,
                    into.dim & body != 0,
                    Span::ALL,
                    &below[here],
                );
            } else if here == goal {
                found.open = Span::ALL;
            }
            ways[here] = found;
        });
        ways
    }

    /// The directions in which a part of the source sees the edge on a side of
    /// a tile, and a little more, as near a corner a ray may take either way
    /// around it.
    #[allow(clippy::cast_precision_loss)]
    fn edge(tile: [i64; 2], side: usize, part: [f32; 3], wraps: bool) -> Span {
        let [x, y] = [tile[0] as f32 - part[0], tile[1] as f32 - part[1]];
        let (ends, away) = match side {
            0 => ([[x, y], [x + 1.0, y]], y),
            1 => ([[x + 1.0, y], [x + 1.0, y + 1.0]], x + 1.0),
            2 => ([[x, y + 1.0], [x + 1.0, y + 1.0]], y + 1.0),
            _ => ([[x, y], [x, y + 1.0]], x),
        };
        if away.abs() < 8.0 * SLACK {
            return Span::ALL;
        }
        let [a, b] = ends.map(|end| turn(end, wraps));
        let slack = SLACK / away.abs() + SLACK / 64.0;
        Span([a.min(b) - slack, a.max(b) + slack])
    }
}

/// How bright a flickering light is at a clock, from 1 down.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn brightness(light: &Light, id: u32, clock_millis: u64) -> f32 {
    let Some(flicker) = light.flicker else {
        return 1.0;
    };
    let millis = u64::from(flicker.millis);
    let (step, passed) = (clock_millis / millis, clock_millis % millis);
    // A well-mixed value from 0 to 1 per light and step.
    let value = |step: u64| {
        let mut bits = step
            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
            .wrapping_add(u64::from(id).wrapping_mul(0xc2b2_ae3d_27d4_eb4f));
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((bits ^ (bits >> 31)) >> 40) as f32 / 16_777_216.0
    };
    let along = passed as f32 / millis as f32;
    let smooth = along * along * (3.0 - 2.0 * along);
    let (from, to) = (value(step), value(step.wrapping_add(1)));
    1.0 - flicker.depth * (from + (to - from) * smooth)
}

/// How bright a view's lights are, in their order.
fn flicker(view: &WorldView) -> Vec<f32> {
    let lights = view.lights.iter();
    lights
        .map(|(id, light)| brightness(light, *id, view.clock_millis))
        .collect()
}

/// Everything a field was worked out from.
#[derive(Clone, Debug, PartialEq)]
struct Inputs {
    lighting: Lighting,
    front: &'static [usize],
    origin: [i64; 2],
    size: [u32; 2],
    levels: Vec<i16>,
    shown: Arc<Shown>,
    /// Those of them with faces that take only the light in front of them,
    /// whose edges the field holds as more levels after all others.
    faced: Vec<i16>,
    /// Those with tops of walls, whose light comes after that, and how much of
    /// the lamps' light high up shows at the top of their storey.
    topped: Vec<(i16, f32)>,
    /// The tiles whose light those show.
    tops: Arc<Shown>,
    /// The tiles with rough ones, but for those at the edge of a field that is cut.
    rough: Vec<(i16, [i64; 2])>,
    storeys: Vec<(i16, f64)>,
    lights: BTreeMap<u32, Light>,
    brightness: Vec<f32>,
    walls: BTreeMap<i16, Arc<WallField>>,
    ambient: BTreeMap<i16, Arc<AmbientField>>,
    fog: BTreeMap<i16, Arc<FogField>>,
    fog_style: FogStyle,
    /// Which of the sky's lights it has, by [`SkyCache::revision`].
    sky: Option<u64>,
}

impl Inputs {
    /// What [`Self::topped`] says of a level.
    fn share(&self, level: i16) -> Option<f32> {
        let place = self
            .topped
            .binary_search_by_key(&level, |(level, _)| *level);
        Some(self.topped[place.ok()?].1)
    }
}

/// What a world keeps of its light between frames. It only saves work: a
/// frame's light does not depend on it.
#[derive(Clone, Debug, Default)]
pub(crate) struct LightCache {
    /// By the lights' identities, ascending.
    masks: Vec<(u32, Mask)>,
    last: Option<(Inputs, Arc<LightField>)>,
    sky: SkyCache,
}

/// Tiles by which a field grows in steps, so a moving camera changes it only
/// now and then.
const FIELD_STEP: i64 = CHUNK;

/// While a view is emitted, its quads count tiles from the camera's, with
/// their first and last tile off by this much to stay positive, and name
/// levels as [`level_name`] does.
pub(crate) const TILE_OFFSET: i64 = 1 << 15;

/// Which of a level's light a quad shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Part {
    All,
    /// Only that in front of a face.
    Faced,
    /// That on the tops of walls.
    Tops,
    /// The same for tops with light from their corners, see [`Plane::round`]. They name
    /// the tiles around their own as well.
    Rough,
}

/// Names the level at an index of a view's; a [`Part`] adds its number.
#[allow(clippy::cast_possible_truncation)]
pub(crate) const fn level_name(index: usize) -> u16 {
    index as u16 * 4
}

/// The level that [`level_name`] named, and which of its light counts, given how
/// high its storeys are. A top of a wall above that of its storey is as any face.
fn level_of(light: &QuadLight, storeys: &[(i16, f64)], tall: &[f32]) -> (i16, Part) {
    let index = usize::from(light.level / 4);
    let within = |at: &[f32; 3]| at[2] <= tall[index] * (1.0 + 1.0e-5);
    let part = match light.level % 4 {
        1 => Part::Faced,
        2 if tall[index] > 0.0 && light.at.iter().all(within) => Part::Tops,
        // Bumps may rise above it.
        3 if tall[index] >= 0.0 => Part::Rough,
        _ => Part::All,
    };
    (storeys[index].0, part)
}

/// The height of storeys as their tops count it: any will do if none is known.
fn share_of(tall: f32) -> f32 {
    if tall > 0.0 { tall } else { 1.0 }
}

/// How high the walls of each level reach, in units of the height at which
/// lights are faded, or 0 if nothing says so. Without a sky it does not matter,
/// but to rough tops. It is -1 with more levels than a field has layers for if
/// all of them showed tops of walls: what is in view must not decide how those
/// look.
#[allow(clippy::cast_possible_truncation)]
fn tall(view: &WorldView, storeys: &[(i16, f64)], fade_height: f32) -> Vec<f32> {
    let full = f64::from(fade_height).max(1.0);
    let parts = 2 + usize::from(view.lighting.is_some_and(|lighting| lighting.facing));
    let room = storeys.len() * parts <= MAXIMUM_LIGHT_LEVELS as usize;
    let height = |index: usize| {
        if !room {
            return -full;
        }
        let Some(sky) = view.sky else {
            return 0.0;
        };
        storeys
            .get(index + 1)
            .map_or(f64::from(sky.wall_height), |next| next.1 - storeys[index].1)
    };
    (0..storeys.len())
        .map(|index| (height(index) / full) as f32)
        .collect()
}

/// The tiles whose light any quad shows, in squares of [`FIELD_STEP`] tiles of
/// the world so that it does not change with every step of a camera. A view is
/// no rectangle of tiles and most levels have few of them, so these are far from
/// all tiles of a field; the others stay dark.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shown {
    first: [i64; 2],
    size: [usize; 2],
    /// Per level, by its number, its squares row by row.
    levels: Vec<(i16, Vec<bool>)>,
}

impl Shown {
    /// None of the tiles of a field on these levels.
    pub fn new(origin: [i64; 2], size: [u32; 2], levels: &[i16]) -> Self {
        let first = origin.map(|side| side.div_euclid(FIELD_STEP));
        let size = [0, 1].map(|axis| {
            let last = (origin[axis] + i64::from(size[axis]) - 1).div_euclid(FIELD_STEP);
            usize::try_from(last - first[axis] + 1).unwrap_or(0)
        });
        let levels = levels.iter();
        Self {
            first,
            size,
            levels: levels
                .map(|level| (*level, vec![false; size[0] * size[1]]))
                .collect(),
        }
    }

    /// All of them.
    #[cfg(test)]
    pub fn all(origin: [i64; 2], size: [u32; 2], levels: &[i16]) -> Self {
        let mut shown = Self::new(origin, size, levels);
        for (_, squares) in &mut shown.levels {
            squares.fill(true);
        }
        shown
    }

    /// Adds the tiles from a first one up to the one before `end` on the level
    /// at an index.
    fn add(&mut self, index: usize, start: [i64; 2], end: [i64; 2]) {
        let place = |tile: [i64; 2]| {
            [0, 1].map(|axis| {
                usize::try_from(tile[axis].div_euclid(FIELD_STEP) - self.first[axis]).unwrap_or(0)
            })
        };
        let (from, to) = (place(start), place(end.map(|side| side - 1)));
        let squares = &mut self.levels[index].1;
        for row in from[1]..=to[1] {
            squares[row * self.size[0] + from[0]..=row * self.size[0] + to[0]].fill(true);
        }
    }

    /// The squares of a level, if it is in view.
    pub fn level(&self, level: i16) -> Option<&[bool]> {
        let place = self
            .levels
            .binary_search_by_key(&level, |(level, _)| *level);
        Some(&self.levels[place.ok()?].1)
    }

    /// Whether a square, counted in squares of the world, is one of these.
    pub fn square(&self, squares: &[bool], square: [i64; 2]) -> bool {
        let place = self.place(square);
        place.is_some_and(|place| squares.get(place) == Some(&true))
    }

    /// Where a square of the world is among those of a level.
    fn place(&self, [x, y]: [i64; 2]) -> Option<usize> {
        match [x - self.first[0], y - self.first[1]].map(usize::try_from) {
            [Ok(x), Ok(y)] if x < self.size[0] && y < self.size[1] => Some(y * self.size[0] + x),
            _ => None,
        }
    }

    /// The square of the world at a place among those of a level.
    fn square_at(&self, place: usize) -> [i64; 2] {
        let place = [place % self.size[0], place / self.size[0]];
        [0, 1].map(|axis| self.first[axis] + place[axis] as i64)
    }

    fn has(&self, squares: &[bool], tile: [i64; 2]) -> bool {
        self.square(squares, tile.map(|side| side.div_euclid(FIELD_STEP)))
    }

    /// How many squares there are, on all levels.
    pub fn count(&self) -> usize {
        let levels = self.levels.iter();
        levels
            .map(|(_, squares)| squares.iter().filter(|shown| **shown).count())
            .sum()
    }
}

/// The levels and tiles quads show the light of.
struct Extent {
    /// Their levels, ascending.
    levels: Vec<i16>,
    /// Those with faces that take only the light in front of them.
    faced: Vec<i16>,
    /// Those with tops of walls.
    topped: Vec<i16>,
    /// Their first tile and the one after their last, from the camera's.
    first: [i64; 2],
    end: [i64; 2],
}

impl Extent {
    fn new(quads: &[Quad], storeys: &[(i16, f64)], tall: &[f32]) -> Self {
        let mut extent = Self {
            levels: Vec::new(),
            faced: Vec::new(),
            topped: Vec::new(),
            first: [i64::MAX; 2],
            end: [i64::MIN; 2],
        };
        let add = |levels: &mut Vec<i16>, number| {
            if let Err(place) = levels.binary_search(&number) {
                levels.insert(place, number);
            }
        };
        for light in quads.iter().filter_map(|quad| quad.light) {
            let (number, part) = level_of(&light, storeys, tall);
            add(&mut extent.levels, number);
            match part {
                Part::All => {}
                Part::Faced => add(&mut extent.faced, number),
                Part::Tops | Part::Rough => add(&mut extent.topped, number),
            }
            for axis in 0..2 {
                let [start, end] = [axis, axis + 2].map(|at| i64::from(light.tiles[at]));
                extent.first[axis] = extent.first[axis].min(start - TILE_OFFSET);
                extent.end[axis] = extent.end[axis].max(end - TILE_OFFSET);
            }
        }
        extent
    }
}

/// Works out the light the quads show, and points them at it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::too_many_lines // One step after another.
)]
pub(crate) fn light_quads(
    view: &WorldView,
    objects: &[&WorldObject],
    camera_tile: [i64; 2],
    quads: &mut [Quad],
    cache: &mut LightCache,
) -> Result<Option<Arc<LightField>>, Error> {
    let Some(mut lighting) = view.lighting else {
        *cache = LightCache::default();
        return Ok(None);
    };
    if view.sky.is_some() && too_many_shadows(objects) {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    let storeys = storeys(view);
    let tall = tall(view, &storeys, lighting.fade_height);
    let Extent {
        levels,
        faced,
        topped,
        mut first,
        mut end,
    } = Extent::new(quads, &storeys, &tall);
    if levels.is_empty() {
        return Ok(None);
    }
    let budget = MAXIMUM_PLAIN_SAMPLES as i64 / (2 * (levels.len() + faced.len()) as i64);
    let mut span = [0; 2];
    for axis in 0..2 {
        // On whole steps of the world, whatever the camera.
        let origin = camera_tile[axis];
        first[axis] = (origin + first[axis]).div_euclid(FIELD_STEP) * FIELD_STEP;
        end[axis] = (origin + end[axis] + FIELD_STEP - 1).div_euclid(FIELD_STEP) * FIELD_STEP;
        span[axis] = end[axis] - first[axis];
    }
    let fits = |span: [i64; 2], steps: u32| {
        let steps = i64::from(steps);
        span.iter()
            .all(|side| side * steps <= i64::from(MAXIMUM_LIGHT_SIDE))
            && span[0] * span[1] * steps * steps <= budget
    };
    while lighting.steps > 2 && !fits(span, lighting.steps) {
        lighting.steps -= 1;
    }
    if !fits(span, lighting.steps) {
        // Too wide even so: the tiles around the camera get their light, and
        // the others that of the nearest edge.
        let side = i64::from(MAXIMUM_LIGHT_SIDE / 2).min((budget / 4).isqrt());
        for axis in 0..2 {
            first[axis] = first[axis].max(camera_tile[axis] - side / 2);
            end[axis] = end[axis].min(first[axis] + side).max(first[axis] + 1);
            span[axis] = end[axis] - first[axis];
        }
    }
    let size = span.map(|side| side as u32);
    let mut shown = Shown::new(first, size, &levels);
    let mut tops = Shown::new(first, size, &topped);
    let mut rough = Vec::new();
    for quad in &mut *quads {
        let Some(light) = &mut quad.light else {
            continue;
        };
        let (number, part) = level_of(light, &storeys, &tall);
        let place = |levels: &[i16]| levels.binary_search(&number).unwrap_or(0);
        let topped_by = matches!(part, Part::Tops | Part::Rough);
        if part == Part::Rough {
            let tile = [0, 1]
                .map(|axis| camera_tile[axis] + i64::from(light.tiles[axis]) + 1 - TILE_OFFSET);
            // At the edge of a field that is cut they stay as other tops: what
            // light the tiles past it have, nobody worked out.
            let inside = (0..2).all(|axis| {
                let at = tile[axis] - first[axis];
                at > 0 && at < span[axis] - 1
            });
            if inside && rough.last() != Some(&(number, tile)) {
                rough.push((number, tile));
            }
        }
        if topped_by {
            // From the ground's light to that above the walls, evenly.
            let tall = share_of(tall[usize::from(light.level / 4)]);
            for at in &mut light.at {
                at[2] = (at[2] / tall).clamp(-65_536.0, 1.0);
            }
        }
        light.level = match part {
            Part::Faced => levels.len() + place(&faced),
            Part::Tops | Part::Rough => levels.len() + faced.len() + place(&topped),
            Part::All => place(&levels),
        } as u16;
        for axis in 0..2 {
            let shift = camera_tile[axis] - first[axis];
            let place = |tile: u16| i64::from(tile) - TILE_OFFSET + shift;
            let first_tile = place(light.tiles[axis]);
            let start = first_tile.clamp(0, span[axis] - 1);
            light.tiles[axis] = start as u16;
            light.tiles[axis + 2] =
                place(light.tiles[axis + 2]).clamp(start + 1, span[axis]) as u16;
            // Points off the edge of a faced tile say which edge they are on.
            let shift = shift + i64::from(part == Part::Faced) * (start - first_tile);
            for at in &mut light.at {
                at[axis] = (f64::from(at[axis]) + shift as f64).clamp(-65_536.0, 65_536.0) as f32;
            }
        }
        let corner = |from| [0, 1].map(|axis| first[axis] + i64::from(light.tiles[from + axis]));
        shown.add(place(&levels), corner(0), corner(2));
        if topped_by {
            tops.add(place(&topped), corner(0), corner(2));
        }
    }
    rough.sort_unstable();
    rough.dedup();
    let front = front(view.camera.projection);
    let share = |level: i16| {
        let place = storeys.binary_search_by_key(&level, |(level, _)| *level);
        (
            level,
            place.map_or(0.0, |place| share_of(tall[place]).min(1.0)),
        )
    };
    let inputs = Inputs {
        lighting,
        front,
        origin: first,
        size,
        levels,
        shown: Arc::new(shown),
        faced,
        topped: topped.into_iter().map(share).collect(),
        tops: Arc::new(tops),
        rough,
        storeys,
        lights: view.lights.clone(),
        brightness: flicker(view),
        walls: view.walls.clone(),
        ambient: view.ambient.clone(),
        fog: view.fog.clone(),
        fog_style: view.fog_style,
        sky: None,
    };
    lit(view, objects, inputs, cache).map(Some)
}

/// The field that `inputs` describe, but for the sky.
fn lit(
    view: &WorldView,
    objects: &[&WorldObject],
    mut inputs: Inputs,
    cache: &mut LightCache,
) -> Result<Arc<LightField>, Error> {
    // An equal one shared is known to be equal at a glance.
    if let Some((last, _)) = &cache.last
        && last.shown == inputs.shown
    {
        inputs.shown = Arc::clone(&last.shown);
    }
    let sky_changes = sky(view, objects, &inputs, &mut cache.sky);
    inputs.sky = view.sky.map(|_| cache.sky.revision());
    // Only a field that is all done says what the next one can take from it.
    let last = match cache.last.take() {
        Some((last, field)) if last == inputs => {
            cache.last = Some((last, Arc::clone(&field)));
            return Ok(field);
        }
        last => last,
    };
    let field = field(
        &inputs,
        last.as_ref(),
        &mut cache.masks,
        (cache.sky.levels(), &sky_changes),
    );
    let field = Arc::new(field.map_err(Error::Scene)?);
    cache.last = Some((inputs, Arc::clone(&field)));
    Ok(field)
}

/// Works out the light of a view's sky in the field `inputs` describe, and says
/// where it changed.
fn sky(
    view: &WorldView,
    objects: &[&WorldObject],
    inputs: &Inputs,
    cache: &mut SkyCache,
) -> SkyChanges {
    let Some(sky) = view.sky else {
        *cache = SkyCache::default();
        return SkyChanges::default();
    };
    let tile_height = inputs.lighting.tile_height;
    let casters = casters(
        objects,
        &inputs.storeys,
        view.stretch.pixels_per_unit,
        tile_height,
        view.camera.projection,
    );
    let inputs = SkyInputs {
        sky,
        tile_height,
        fade_height: inputs.lighting.fade_height,
        steps: inputs.lighting.steps as usize,
        front: inputs.front,
        origin: inputs.origin,
        size: inputs.size,
        view_tiles: view_tiles(&view.camera),
        levels: inputs.levels.clone(),
        shown: Arc::clone(&inputs.shown),
        faced: inputs.faced.clone(),
        tops: Arc::clone(&inputs.tops),
        storeys: inputs.storeys.clone(),
        walls: view.walls.clone(),
    };
    cache.update(&inputs, casters)
}

/// About how many tiles a camera has in view, wherever it is.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn view_tiles(camera: &Camera) -> usize {
    let [width, height] =
        [camera.width, camera.height].map(|side| f64::from(side) / f64::from(camera.zoom));
    let tiles = match camera.projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => (width / f64::from(tile_width) + height / f64::from(tile_height)).powi(2),
        Projection::TopDown { tile_size } => {
            width * height / (f64::from(tile_size) * f64::from(tile_size))
        }
    };
    // No view has more tiles than its light has samples.
    tiles.min(f64::from(MAXIMUM_PLAIN_SAMPLES as u32)) as usize
}

#[cfg(test)]
thread_local! {
    /// Tiles written into light fields, for tests.
    pub(crate) static WRITTEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The shown squares of a field whose light may be other than in the last one.
/// All others are taken from there.
struct Changes {
    shown: Arc<Shown>,
    /// Per level of the field, by its squares row by row.
    squares: Vec<Vec<bool>>,
    /// How far tiles show the light of others: rough tops do.
    near: i64,
}

impl Changes {
    /// What of a field cannot be in the last one: everything if there is none
    /// or it was made in other ways, or else what did not show there.
    #[allow(clippy::float_cmp)]
    fn new(inputs: &Inputs, last: Option<&Inputs>) -> Self {
        // Squares on the edge of a field that does not begin with one are
        // not whole.
        let whole = |inputs: &Inputs| {
            let sides = [0, 1].map(|axis| {
                inputs.origin[axis].rem_euclid(FIELD_STEP) == 0
                    && i64::from(inputs.size[axis]) % FIELD_STEP == 0
            });
            sides == [true; 2]
        };
        let last = last.filter(|last| {
            whole(inputs)
                && whole(last)
                && last.lighting == inputs.lighting
                && last.front == inputs.front
                && last.fog_style == inputs.fog_style
        });
        let shown = Arc::clone(&inputs.shown);
        let squares = shown.levels.iter().map(|(level, squares)| {
            let faced = |inputs: &Inputs| inputs.faced.binary_search(level).is_ok();
            let before = last
                .filter(|last| faced(last) || !faced(inputs))
                .and_then(|last| Some((last, last.shown.level(*level)?)));
            let Some((last, before)) = before else {
                return squares.clone();
            };
            let tops = inputs.tops.level(*level).unwrap_or_default();
            // The lamps and the sky note a storey's new height as well. This does
            // not count on it.
            let tops_before = last
                .tops
                .level(*level)
                .filter(|_| last.share(*level) == inputs.share(*level))
                .unwrap_or_default();
            if Arc::ptr_eq(&last.shown, &inputs.shown) && tops == tops_before {
                return vec![false; squares.len()];
            }
            let places = (0..squares.len()).map(|place| shown.square_at(place));
            places
                .zip(squares)
                .map(|(square, shows)| {
                    *shows && !last.shown.square(before, square)
                        || inputs.tops.square(tops, square)
                            && !last.tops.square(tops_before, square)
                })
                .collect()
        });
        Self {
            squares: squares.collect(),
            shown,
            near: i64::from(!inputs.rough.is_empty()),
        }
    }

    /// Notes a square of a level, counted in squares of the world.
    fn square(&mut self, level: i16, square: [i64; 2]) {
        let levels = &self.shown.levels;
        let Ok(index) = levels.binary_search_by_key(&level, |(level, _)| *level) else {
            return;
        };
        if let Some(place) = self.shown.place(square)
            && levels[index].1[place]
        {
            self.squares[index][place] = true;
        }
    }

    /// Notes a tile of a level, and those that show its light.
    fn tile(&mut self, level: i16, [x, y]: [i64; 2]) {
        let near = self.near;
        for tile in [[-near, -near], [near, -near], [-near, near], [near; 2]] {
            let tile = [x + tile[0], y + tile[1]];
            self.square(level, tile.map(|side| side.div_euclid(FIELD_STEP)));
        }
    }

    /// Notes all tiles that a mask lights.
    fn lamp(&mut self, mask: &Mask) {
        let steps = mask.steps as usize;
        let stride = mask.reach.size[0] * steps;
        for (storey, lit) in mask.stack.storeys.iter().zip(&mask.lit) {
            let Some(lit) = lit else {
                continue;
            };
            for index in (0..lit.done.len()).filter(|index| lit.done[*index]) {
                if !lit.is(mask.first(index), stride, steps, &DARK) {
                    self.tile(storey.level, mask.tile(index));
                }
            }
        }
    }

    /// Notes the tiles near those that differ between what two fields say of a
    /// level: `get` gives that for a tile of the world.
    fn around<T: PartialEq>(
        &mut self,
        inputs: &Inputs,
        level: i16,
        near: i64,
        get: impl Fn([i64; 2]) -> [T; 2],
    ) {
        let [across, down] = inputs.size.map(i64::from);
        for y in -near..down + near {
            for x in -near..across + near {
                let tile = [inputs.origin[0] + x, inputs.origin[1] + y];
                let [before, now] = get(tile);
                if before == now {
                    continue;
                }
                let [from, to] =
                    [-near, near].map(|by| tile.map(|side| (side + by).div_euclid(FIELD_STEP)));
                for y in from[1]..=to[1] {
                    for x in from[0]..=to[0] {
                        self.square(level, [x, y]);
                    }
                }
            }
        }
    }

    /// Notes the tiles near those where walls, fog or the share of ambient light
    /// differ from the last field's.
    fn fields(&mut self, inputs: &Inputs, last: &Inputs) {
        for [some, others] in [[inputs, last], [last, inputs]] {
            for tile in &some.rough {
                if others.rough.binary_search(tile).is_err() {
                    self.tile(tile.0, tile.1);
                }
            }
        }
        for level in &inputs.levels {
            // Fog counts from the tiles beside a tile.
            let fog = [last, inputs].map(|inputs| inputs.fog.get(level));
            if fog[0] != fog[1] {
                self.around(inputs, *level, 1, |tile| {
                    fog.map(|fog| fog.map_or(Visibility::Visible, |fog| fog.get(tile)))
                });
            }
            // A solid tile takes its share from those beside it, whose corners
            // look at the tiles around them. Without shares, walls say nothing.
            let ambient = [last, inputs].map(|inputs| inputs.ambient.get(level));
            let walls = [last, inputs].map(|inputs| inputs.walls.get(level));
            let count = ambient[1].is_some() || self.near > 0;
            if ambient[0] != ambient[1] || count && walls[0] != walls[1] {
                self.around(inputs, *level, 2, |tile| {
                    [0, 1].map(|index| {
                        (
                            ambient[index].map_or([u8::MAX; 3], |field| field.get(tile)),
                            walls[index].map_or_else(Wall::default, |field| field.get(tile)),
                        )
                    })
                });
            }
        }
    }
}

/// Refreshes the masks of the lights in reach, and lays out every level. What
/// did not change is taken from the last field.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Within a field.
fn field(
    inputs: &Inputs,
    last: Option<&(Inputs, Arc<LightField>)>,
    masks: &mut Vec<(u32, Mask)>,
    (sky, sky_changes): (&[SkyLevel], &SkyChanges),
) -> Result<LightField, tilewright_scene::Error> {
    let earlier = last.map(|(last, _)| last);
    let last =
        last.filter(|(last, _)| last.sky.is_some() == inputs.sky.is_some() && !sky_changes.all);
    let mut changes = Changes::new(inputs, last.map(|(last, _)| last));
    if let Some((last, _)) = last {
        changes.fields(inputs, last);
        for (level, x, y) in &sky_changes.squares {
            changes.square(*level, [*x, *y]);
        }
    }
    refresh(inputs, earlier, masks, &mut changes);
    let steps = inputs.lighting.steps;
    let count = inputs.levels.len() + inputs.faced.len() + inputs.topped.len();
    let layers = Layers {
        across: inputs.size[0] as usize * steps as usize,
        down: inputs.size[1] as usize * steps as usize,
        levels: inputs.levels.len(),
    };
    let mut samples = layers.kept(inputs, last, &changes);
    let mut sums = Sums::new(steps as usize);
    for (index, level) in inputs.levels.iter().enumerate() {
        let faces = inputs.faced.binary_search(level).ok();
        let place = |(level, _): &(i16, f32)| *level;
        let tops = inputs.topped.binary_search_by_key(level, place).ok();
        let squares = &changes.squares[index];
        if !squares.contains(&true) {
            continue;
        }
        let sky = inputs.sky.and_then(|_| sky.get(index));
        let light = Plane::new(inputs, *level, sky, masks);
        for place in (0..squares.len()).filter(|place| squares[*place]) {
            let square = changes.shown.square_at(place);
            light.sum(square, &mut sums);
            light.write(square, None, &sums, layers.of(&mut samples, index));
            if let Some(tops) = tops
                && inputs.tops.levels[tops].1[place]
            {
                let layer = inputs.levels.len() + inputs.faced.len() + tops;
                let share = Some(inputs.topped[tops].1);
                light.round(*level, square, &mut sums);
                if light.sky.is_none() {
                    let span = light.span(square);
                    let span = span.map(|at| at.map(|side| side as usize * steps as usize));
                    layers.copy(&mut samples, [index, layer], span);
                }
                light.write(square, share, &sums, layers.of(&mut samples, layer));
            }
            if let Some(faces) = faces {
                let layer = inputs.levels.len() + faces;
                light.write_edges(square, &mut sums, layers.of(&mut samples, layer));
            }
        }
    }
    LightField::new(
        inputs.size[0],
        inputs.size[1],
        u32::try_from(count).unwrap_or(u32::MAX),
        steps,
        samples,
    )
}

/// Brings the masks of the lights in reach up to date.
#[allow(clippy::float_cmp)]
fn refresh(
    inputs: &Inputs,
    last: Option<&Inputs>,
    masks: &mut Vec<(u32, Mask)>,
    changes: &mut Changes,
) {
    let steps = inputs.lighting.steps;
    let same_shown = last.is_some_and(|last| Arc::ptr_eq(&last.shown, &inputs.shown));
    // The levels whose walls are still those of the last field.
    let same_walls: Vec<i16> = last.map_or_else(Vec::new, |last| {
        let levels = inputs.storeys.iter().map(|(level, _)| *level);
        levels
            .filter(|level| last.walls.get(level) == inputs.walls.get(level))
            .collect()
    });
    let colors = |inputs: &Inputs| -> Vec<(u32, [f32; 3])> {
        let lights = inputs.lights.iter().zip(&inputs.brightness);
        lights
            .map(|((id, light), brightness)| (*id, light.shown(*brightness)))
            .collect()
    };
    let before = last.map_or_else(Vec::new, colors);
    let colors = colors(inputs);
    let mut kept = std::mem::take(masks).into_iter().peekable();
    for ((id, light), (_, color)) in inputs.lights.iter().zip(&colors) {
        while let Some((_, gone)) = kept.next_if(|(old, _)| old < id) {
            changes.lamp(&gone);
        }
        let old = kept.next_if(|(old, _)| old == id).map(|(_, mask)| mask);
        let stack = Stack::of(light, &inputs.lighting, &inputs.storeys);
        let field = |storey: &Storey| inputs.walls.get(&storey.level).map(Arc::as_ref);
        let fields: Vec<_> = stack.storeys.iter().map(field).collect();
        let reach = Reach::behind(light, inputs.front, &fields);
        let Reach { origin, size } = reach;
        let shown = |storey: &Storey| inputs.levels.binary_search(&storey.level).is_ok();
        let in_view = [0, 1].into_iter().all(|axis| {
            origin[axis] < inputs.origin[axis] + i64::from(inputs.size[axis])
                && origin[axis] + size[axis] as i64 > inputs.origin[axis]
        }) && stack.storeys.iter().any(shown);
        let old = old.and_then(|mask| {
            if mask.holds(light, steps, inputs.front, reach) {
                return mask.restacked(stack.clone(), changes);
            }
            changes.lamp(&mask);
            None
        });
        if !in_view {
            // It may come back into view as it was.
            masks.extend(old.map(|mask| {
                let mask = Mask {
                    current: false,
                    ..mask
                };
                (*id, mask)
            }));
            continue;
        }
        let walls = |field| Mask::walls(reach, field);
        let walls = || fields.iter().copied().map(walls).collect::<Vec<_>>();
        let mask = if let Some(mut mask) = old {
            // The same in another colour.
            let place = before.binary_search_by_key(id, |(id, _)| *id);
            if place.is_ok_and(|place| before[place].1 != *color) {
                changes.lamp(&mask);
            }
            let same = mask.current
                && stack
                    .storeys
                    .iter()
                    .all(|storey| same_walls.binary_search(&storey.level).is_ok());
            let walls = (!same).then(walls).filter(|walls| *walls != mask.walls);
            if !same || !same_shown {
                mask.light(&inputs.shown, walls, changes);
            }
            mask
        } else {
            let walls = walls();
            let mut mask = Mask::new(light, steps, inputs.front, reach, stack, walls);
            mask.light(&inputs.shown, None, changes);
            mask
        };
        let mask = Mask {
            current: true,
            ..mask
        };
        masks.push((*id, mask));
    }
    for (_, gone) in kept {
        changes.lamp(&gone);
    }
}

/// How a field lists its samples: per level two planes, and then as many for
/// those with faces and for those with tops of walls.
struct Layers {
    /// Samples along each side.
    across: usize,
    down: usize,
    /// Levels before those of faces.
    levels: usize,
}

impl Layers {
    /// The two planes of a level.
    fn of<'a>(&self, samples: &'a mut [[u16; 4]], index: usize) -> &'a mut [[u16; 4]] {
        let count = 2 * self.across * self.down;
        &mut samples[index * count..][..count]
    }

    /// Copies a span of samples from one level to another.
    fn copy(&self, samples: &mut [[u16; 4]], levels: [usize; 2], span: [[usize; 2]; 2]) {
        let [[left, top], [right, bottom]] = span;
        for row in (top..bottom).flat_map(|row| [row, self.down + row]) {
            let [from, to] = levels.map(|level| (2 * level * self.down + row) * self.across);
            samples.copy_within(from + left..from + right, to + left);
        }
    }

    /// The samples of a field before anything is worked out: those of the last
    /// one where nothing changed, and 0 elsewhere.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn kept(
        &self,
        inputs: &Inputs,
        last: Option<&(Inputs, Arc<LightField>)>,
        changes: &Changes,
    ) -> Vec<[u16; 4]> {
        let count =
            2 * self.across * self.down * (self.levels + inputs.faced.len() + inputs.topped.len());
        let none = changes
            .squares
            .iter()
            .zip(&changes.shown.levels)
            .all(|(changed, (_, shown))| changed == shown);
        let Some((last, field)) = last.filter(|_| !none) else {
            return vec![[0; 4]; count];
        };
        let steps = inputs.lighting.steps as usize;
        let from = Self {
            across: last.size[0] as usize * steps,
            down: last.size[1] as usize * steps,
            levels: last.levels.len(),
        };
        let alike = last.origin == inputs.origin
            && last.size == inputs.size
            && last.levels == inputs.levels
            && last.faced == inputs.faced
            && last.topped == inputs.topped;
        let mut samples = if alike {
            field.samples().to_vec()
        } else {
            vec![[0; 4]; count]
        };
        for (index, level) in inputs.levels.iter().enumerate() {
            let Ok(before) = last.levels.binary_search(level) else {
                continue;
            };
            // What two fields show of each layer.
            let shown = [&last.shown, &inputs.shown];
            let mut layers = vec![(before, index, shown)];
            if let [Ok(before), Ok(now)] =
                [last, inputs].map(|inputs| inputs.faced.binary_search(level))
            {
                layers.push((from.levels + before, self.levels + now, shown));
            }
            if let [Ok(before), Ok(now)] = [last, inputs].map(|inputs| {
                let place = inputs
                    .topped
                    .binary_search_by_key(level, |(level, _)| *level);
                place.map(|place| inputs.levels.len() + inputs.faced.len() + place)
            }) {
                layers.push((before, now, [&last.tops, &inputs.tops]));
            }
            for (before, now, [shown_before, shown]) in layers {
                let squares = shown.level(*level).unwrap_or_default();
                let squares_before = shown_before.level(*level).unwrap_or_default();
                for (place, shows) in squares.iter().enumerate() {
                    let square = shown.square_at(place);
                    let keep = *shows && !changes.squares[index][place];
                    // What stays is there, and what changes is written over.
                    if alike && (*shows || !shown_before.square(squares_before, square))
                        || !alike && !keep
                    {
                        continue;
                    }
                    let start = |origin: [i64; 2]| {
                        [0, 1]
                            .map(|axis| (square[axis] * FIELD_STEP - origin[axis]) as usize * steps)
                    };
                    let into = start(inputs.origin);
                    let side = SIDE * steps;
                    for row in 0..2 * side {
                        // The rows on the ground and then those high above it.
                        let (plane, row) = (row / side, row % side);
                        let first = |layers: &Self, layer: usize, [x, y]: [usize; 2]| {
                            ((2 * layer + plane) * layers.down + y + row) * layers.across + x
                        };
                        let to = first(self, now, into);
                        let to = &mut samples[to..to + side];
                        if keep {
                            let at = first(&from, before, start(last.origin));
                            to.copy_from_slice(&field.samples()[at..at + side]);
                        } else {
                            to.fill([0; 4]);
                        }
                    }
                }
            }
        }
        samples
    }
}

/// A light on a level while its field is put together.
struct Lamp<'a> {
    mask: &'a Mask,
    lit: &'a Lit,
    color: [f32; 3],
    /// The first tile it reaches, from the field's first.
    first: [i64; 2],
    /// The middle of its source.
    middle: [f32; 2],
    softness: f32,
}

/// Tiles along a square of [`FIELD_STEP`] tiles, and on all of it.
#[allow(clippy::cast_possible_truncation)]
const SIDE: usize = FIELD_STEP as usize;
const SQUARE: usize = SIDE * SIDE;

/// The sums of the lights on a square of [`FIELD_STEP`] tiles, as light adds
/// up, sample by sample. They are used for one square after another.
struct Sums {
    /// On the ground and high above it.
    planes: [Vec<[f32; 3]>; 2],
    /// The tiles any light reaches.
    touched: [bool; SQUARE],
}

impl Sums {
    fn new(steps: usize) -> Self {
        let plane = vec![[0.0; 3]; SQUARE * steps * steps];
        Self {
            planes: [plane.clone(), plane],
            touched: [false; SQUARE],
        }
    }

    fn clear(&mut self) {
        for plane in &mut self.planes {
            plane.fill([0.0; 3]);
        }
        self.touched.fill(false);
    }
}

/// One level's light while it is put together.
struct Plane<'a> {
    inputs: &'a Inputs,
    walls: Option<&'a WallField>,
    ambient: Option<&'a AmbientField>,
    fog: Option<&'a FogField>,
    sky: Option<&'a SkyLevel>,
    /// The lights that reach it, in their order.
    lamps: Vec<Lamp<'a>>,
}

impl<'a> Plane<'a> {
    fn new(
        inputs: &'a Inputs,
        level: i16,
        sky: Option<&'a SkyLevel>,
        masks: &'a [(u32, Mask)],
    ) -> Self {
        let lamps = inputs.lights.iter().zip(&inputs.brightness);
        let lamps = lamps.filter_map(|((id, light), brightness)| {
            let index = masks.binary_search_by_key(id, |(id, _)| *id).ok()?;
            let mask = &masks[index].1;
            Some(Lamp {
                mask,
                lit: mask.on(level)?,
                color: light.shown(*brightness),
                first: [0, 1].map(|axis| mask.reach.origin[axis] - inputs.origin[axis]),
                middle: mask.lamp(),
                softness: light.softness,
            })
        });
        Self {
            inputs,
            walls: inputs.walls.get(&level).map(Arc::as_ref),
            ambient: inputs.ambient.get(&level).map(Arc::as_ref),
            fog: inputs.fog.get(&level).map(Arc::as_ref),
            sky,
            lamps: lamps.collect(),
        }
    }

    /// A square's first tile and the one after its last, from the field's
    /// first.
    fn span(&self, square: [i64; 2]) -> [[i64; 2]; 2] {
        let side = |axis: usize, step: i64| {
            let at = (square[axis] + step) * FIELD_STEP - self.inputs.origin[axis];
            at.clamp(0, i64::from(self.inputs.size[axis]))
        };
        [0, 1].map(|step| [side(0, step), side(1, step)])
    }

    /// The lights that reach a part of the field, each with the first tile it
    /// reaches there and the one after the last.
    fn reaching(
        &self,
        [from, to]: [[i64; 2]; 2],
    ) -> impl Iterator<Item = (&Lamp<'a>, [[i64; 2]; 2])> {
        self.lamps.iter().filter_map(move |lamp| {
            let start = [0, 1].map(|axis| from[axis].max(lamp.first[axis]));
            let end = [0, 1]
                .map(|axis| to[axis].min(lamp.first[axis] + lamp.mask.reach.size[axis] as i64));
            (start[0] < end[0] && start[1] < end[1]).then_some((lamp, [start, end]))
        })
    }

    /// Sums the lamps that reach a square.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn sum(&self, square: [i64; 2], sums: &mut Sums) {
        let steps = self.inputs.lighting.steps as usize;
        let span = self.span(square);
        let from = span[0];
        // Samples along a square, and tiles.
        let (side, tiles) = (SIDE * steps, SIDE);
        sums.clear();
        for (lamp, [start, end]) in self.reaching(span) {
            let stride = lamp.mask.reach.size[0] * steps;
            let count = (end[0] - start[0]) as usize;
            let [left, top] = [0, 1].map(|axis| (start[axis] - from[axis]) as usize);
            let [column, row] = [0, 1].map(|axis| (start[axis] - lamp.first[axis]) as usize);
            for tile in top..top + (end[1] - start[1]) as usize {
                sums.touched[tile * tiles + left..][..count].fill(true);
            }
            for line in 0..(end[1] - start[1]) as usize * steps {
                let from = (row * steps + line) * stride + column * steps;
                let into = (top * steps + line) * side + left * steps;
                for (sums, values) in sums
                    .planes
                    .iter_mut()
                    .zip([&lamp.lit.ground, &lamp.lit.raised])
                {
                    // Without heights there is nothing raised.
                    if values.is_empty() {
                        continue;
                    }
                    let values = &values[from..from + count * steps];
                    for (sum, value) in sums[into..into + count * steps].iter_mut().zip(values) {
                        for (sum, color) in sum.iter_mut().zip(lamp.color) {
                            *sum += value * color;
                        }
                    }
                }
            }
        }
    }

    /// Gives tiles with rough tops the lamplight of their corners instead, evenly
    /// from one to the next, so that all that meet at a corner agree there. It is
    /// that of the brightest open tile at the corner, and none within solid ones.
    /// Without a sky, notes only these as touched: the light on tops is that of
    /// the level itself everywhere else, and is copied from there.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn round(&self, level: i16, square: [i64; 2], sums: &mut Sums) {
        let steps = self.inputs.lighting.steps as usize;
        let samples = || (0..steps).flat_map(|y| (0..steps).map(move |x| [x, y]));
        // The square's first tile in the field, where `sum` starts as well.
        let from = self.span(square)[0];
        // Tiles go by their x first.
        let of = |x: i64| (level, [square[0] * FIELD_STEP + x, i64::MIN]);
        let rough = &self.inputs.rough;
        let [start, end] = [0, FIELD_STEP].map(|x| rough.partition_point(|tile| *tile < of(x)));
        if self.sky.is_none() {
            sums.touched.fill(false);
        }
        let mut lamps = Vec::new();
        for (_, tile) in &rough[start..end] {
            if tile[1].div_euclid(FIELD_STEP) != square[1] {
                continue;
            }
            let [column, row] =
                [0, 1].map(|axis| (tile[axis] - self.inputs.origin[axis] - from[axis]) as usize);
            // The tiles around it, row by row.
            let around = AROUND.map(|[x, y]| [tile[0] + x, tile[1] + y]);
            let open = around.map(|tile| !solid(self.wall(tile)));
            // By lamp, the light at each corner on the ground and high up.
            lamps.clear();
            for lamp in &self.lamps {
                let Reach { origin, size } = lamp.mask.reach;
                let [left, top] = [0, 1].map(|axis| tile[axis] - origin[axis]);
                if left < -1 || top < -1 || left > size[0] as i64 || top > size[1] as i64 {
                    continue;
                }
                let light = [&lamp.lit.ground, &lamp.lit.raised].map(|values| {
                    CORNERS.map(|[x, y]| {
                        let shown = CORNERS.map(|[right, below]| {
                            // The tile beside the corner that has it at its own
                            // right or left, and below or above.
                            let place = (y + 1 - below) * 3 + x + 1 - right;
                            let at = [around[place][0] - origin[0], around[place][1] - origin[1]];
                            let [column, row] =
                                at.map(|side| usize::try_from(side).unwrap_or(usize::MAX));
                            if !open[place] || column >= size[0] || row >= size[1] {
                                return 0.0;
                            }
                            let last = steps - 1;
                            let line = (row * steps + below * last) * size[0] * steps;
                            let at = line + column * steps + right * last;
                            values.get(at).copied().unwrap_or(0.0)
                        });
                        shown.into_iter().fold(0.0, f32::max)
                    })
                });
                if light != [[0.0; 4]; 2] {
                    lamps.push((light, lamp.color));
                }
            }
            for (number, plane) in sums.planes.iter_mut().enumerate() {
                // What each corner has of all lamps.
                let corners: [[f32; 3]; 4] = std::array::from_fn(|corner| {
                    lamps.iter().fold([0.0; 3], |sum, (light, color)| {
                        let light = light[number][corner];
                        std::array::from_fn(|channel| sum[channel] + light * color[channel])
                    })
                });
                for [x, y] in samples() {
                    let [right, below] = [x, y].map(|at| at as f32 / (steps - 1) as f32);
                    // Exact at both ends, so that neighbours agree.
                    let mix = |a: f32, b: f32, at: f32| a * (1.0 - at) + b * at;
                    let at = (row * steps + y) * SIDE * steps + column * steps + x;
                    plane[at] = std::array::from_fn(|channel| {
                        let [a, b, c, d] = corners.map(|corner| corner[channel]);
                        mix(mix(a, b, right), mix(c, d, right), below)
                    });
                }
            }
            sums.touched[row * SIDE + column] = true;
        }
    }

    /// Writes the ground plane and then the raised one on a square, with what
    /// [`Self::sum`] gave for it. Given a
    /// share, writes the light at the top of the walls instead of the raised
    /// one: the sky's there, and that share of what lamps give high up.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn write(&self, square: [i64; 2], tops: Option<f32>, sums: &Sums, samples: &mut [[u16; 4]]) {
        let steps = self.inputs.lighting.steps as usize;
        let [across, down] = self.inputs.size.map(|side| side as usize);
        let width = across * steps;
        let plane = width * down * steps;
        let deep = self.inputs.lighting.tile_height > 0.0;
        let from_sky = [0, if tops.is_some() { 2 } else { 1 }];
        let span = self.span(square);
        let from = span[0];
        // Samples along a square, and tiles.
        let (side, tiles) = (SIDE * steps, SIDE);
        let ambient = self.inputs.lighting.ambient;
        let open = self.encode(ambient.map(|value| value * value), Seen::CLEAR);
        let keep = 1.0 - self.inputs.lighting.fade;
        for (row, column) in (span[0][1]..span[1][1])
            .flat_map(|row| (span[0][0]..span[1][0]).map(move |column| (row, column)))
        {
            let within = [column - from[0], row - from[1]].map(|side| side as usize);
            let lamps = sums.touched[within[1] * tiles + within[0]];
            // See `round`: the light of these is there.
            if tops.is_some() && self.sky.is_none() && !lamps {
                continue;
            }
            #[cfg(test)]
            WRITTEN.set(WRITTEN.get() + 1);
            let tile = [self.inputs.origin[0] + column, self.inputs.origin[1] + row];
            let (row, column) = (row as usize, column as usize);
            let shares = self.shares(tile);
            let sight = self.sight(tile);
            let plain = !lamps && shares.is_none() && sight.is_none();
            // A tile with the same light all over is worked out once.
            let even = match self.sky {
                _ if !plain => None,
                None => Some([open; 2]),
                Some(sky) if !sky.even[row * across + column] => None,
                Some(sky) => {
                    let index = row * steps * width + column * steps;
                    Some(from_sky.map(|plane| {
                        let sky = sky.planes[plane][index];
                        let light = std::array::from_fn(|channel| {
                            ambient[channel] * ambient[channel] + sky[channel]
                        });
                        self.encode(light, Seen::CLEAR)
                    }))
                }
            };
            for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                let index = (row * steps + y) * width + column * steps + x;
                if let Some(open) = even {
                    samples[index] = open[0];
                    samples[plane + index] = open[1];
                    continue;
                }
                let at = [x, y].map(|step| step as f32 / (steps - 1) as f32);
                let share = shares.as_ref().map_or([1.0; 3], |shares| shares.at(at));
                let seen = sight.map_or(Seen::CLEAR, |sight| self.seen(sight, at));
                let own = (within[1] * steps + y) * side + within[0] * steps + x;
                let local = sums.planes[0][own];
                let raised = if deep { sums.planes[1][own] } else { local };
                let light = |local: [f32; 3], keep: f32, plane: usize| {
                    let sky = self
                        .sky
                        .map_or([0.0; 3], |sky| sky.planes[from_sky[plane]][index]);
                    std::array::from_fn(|channel| {
                        let ambient = ambient[channel] * share[channel];
                        ambient * ambient + sky[channel] + local[channel] * keep
                    })
                };
                samples[index] = self.encode(light(local, 1.0, 0), seen);
                let high = self.encode(light(raised, keep, 1), seen);
                samples[plane + index] = match tops {
                    Some(share) if share < 1.0 && lamps => {
                        // What a quad shows that far between the two.
                        let low = self.encode(light(local, 1.0, 1), seen);
                        std::array::from_fn(|channel| {
                            let [low, high] = [low, high].map(|light| f32::from(light[channel]));
                            (low + (high - low) * share).round() as u16
                        })
                    }
                    _ => high,
                };
            }
        }
    }

    /// Writes two planes as [`Self::write`] does, with only the light in front of
    /// faces along the edges of each tile; see [`edge_samples`].
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn write_edges(&self, square: [i64; 2], sums: &mut Sums, samples: &mut [[u16; 4]]) {
        let steps = self.inputs.lighting.steps as usize;
        let [across, down] = self.inputs.size.map(|side| side as usize);
        let width = across * steps;
        let plane = width * down * steps;
        let span = self.span(square);
        let side = SIDE * steps;
        // Where a sample is among the square's.
        let own = |[column, row]: [i64; 2], [x, y]: [usize; 2]| {
            let [column, row] = [column - span[0][0], row - span[0][1]].map(|side| side as usize);
            (row * steps + y) * side + column * steps + x
        };
        sums.clear();
        for (lamp, [start, end]) in self.reaching(span) {
            let across = lamp.mask.reach.size[0];
            for (row, column) in (start[1]..end[1])
                .flat_map(|row| (start[0]..end[0]).map(move |column| (row, column)))
            {
                let [x, y] =
                    [column - lamp.first[0], row - lamp.first[1]].map(|side| side as usize);
                // Its source as the walls beside it leave it, so a lamp on a wall
                // is all on its own side.
                let part = [0, 1].map(|axis| {
                    let edge = [x, y][axis] as f32;
                    let ahead = lamp.middle[axis] - edge;
                    let parts = lamp
                        .mask
                        .source
                        .map(|part| in_front(part[axis] - edge, ahead, lamp.softness));
                    parts.iter().sum::<f32>() / parts.len() as f32
                });
                for (axis, from, into) in edge_samples(steps) {
                    let from = (y * steps + from[1]) * across * steps + x * steps + from[0];
                    let into = own([column, row], into);
                    // Without heights the light is the same high up.
                    let ground = &lamp.lit.ground[from];
                    let raised = lamp.lit.raised.get(from).unwrap_or(ground);
                    for (sums, value) in sums.planes.iter_mut().zip([ground, raised]) {
                        for (sum, color) in sums[into].iter_mut().zip(lamp.color) {
                            *sum += value * color * part[axis];
                        }
                    }
                }
            }
        }
        let ambient = self.inputs.lighting.ambient;
        let keep = [1.0, 1.0 - self.inputs.lighting.fade];
        for (row, column) in (span[0][1]..span[1][1])
            .flat_map(|row| (span[0][0]..span[1][0]).map(move |column| (row, column)))
        {
            let tile = [self.inputs.origin[0] + column, self.inputs.origin[1] + row];
            let (shares, sight) = (self.shares(tile), self.sight(tile));
            for (_, from, into) in edge_samples(steps) {
                let at = from.map(|step| step as f32 / (steps - 1) as f32);
                let share = shares.as_ref().map_or([1.0; 3], |shares| shares.at(at));
                let seen = sight.map_or(Seen::CLEAR, |sight| self.seen(sight, at));
                let index =
                    (row as usize * steps + into[1]) * width + column as usize * steps + into[0];
                let local = own([column, row], into);
                for (number, (sums, keep)) in sums.planes.iter().zip(keep).enumerate() {
                    let sky = self.sky.map_or([0.0; 3], |sky| sky.edges[number][index]);
                    let light = std::array::from_fn(|channel| {
                        let ambient = ambient[channel] * share[channel];
                        ambient * ambient + sky[channel] + sums[local][channel] * keep
                    });
                    samples[number * plane + index] = self.encode(light, seen);
                }
            }
        }
    }

    /// A stored sample. The square root turns summed light into what it does
    /// to art, and unlike other powers is the same on every machine.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn encode(&self, light: [f32; 3], seen: Seen) -> [u16; 4] {
        let shown = light.map(f32::sqrt);
        let brightest = shown.iter().copied().fold(0.0, f32::max);
        let maximum = self.inputs.lighting.maximum;
        let scale = if brightest > maximum {
            maximum / brightest
        } else {
            1.0
        };
        // What `round` gives for these, which are never negative, without the
        // call it takes on most machines.
        let store = |value: f32| {
            let value = value * LIGHT_STEPS;
            let whole = value as u16;
            whole.saturating_add(u16::from(value - f32::from(whole) >= 0.5))
        };
        let [red, green, blue] =
            std::array::from_fn(|channel| store(shown[channel] * scale * seen.tint[channel]));
        [red, green, blue, store(seen.grayscale)]
    }

    fn wall(&self, tile: [i64; 2]) -> Wall {
        self.walls
            .map_or_else(Wall::default, |walls| walls.get(tile))
    }

    /// The shares of ambient light that reach a tile, or `None` if all of it
    /// reaches the tile and those around it.
    fn shares(&self, tile: [i64; 2]) -> Option<Shares> {
        let field = self.ambient?;
        let around = AROUND.map(|[x, y]| field.get([tile[0] + x, tile[1] + y]));
        if around == [[u8::MAX; 3]; 9] {
            return None;
        }
        let wall = |tile| self.wall(tile);
        if !solid(self.wall(tile)) {
            return Some(Shares::Open(self.corner_shares(tile, &around)));
        }
        let mut sides = [None; 4];
        // The sides it looks at are the same at every point of it.
        for (next, _) in lookups(wall, self.inputs.front, tile, [0.5; 2]) {
            let side = (0..4).find(|side| beside(tile, *side) == next);
            if let Some(side) = side {
                let around = AROUND.map(|[x, y]| field.get([next[0] + x, next[1] + y]));
                sides[side] = Some(self.corner_shares(next, &around));
            }
        }
        let own = around[4].map(|share| f32::from(share) / f32::from(u8::MAX));
        Some(Shares::Solid { sides, own })
    }

    /// Each corner's mean over the tiles around it that open onto the tile,
    /// so tiles that open onto each other agree there. The corners go clockwise
    /// from the tile's x and y. Given what [`AROUND`] it gets.
    fn corner_shares(&self, tile: [i64; 2], around: &[[u8; 3]; 9]) -> Corners {
        // The sides of the tiles around each other.
        let walls = AROUND.map(|[x, y]| self.wall([tile[0] + x, tile[1] + y]));
        let next = |from: usize, side: usize| match side {
            0 => from - 3,
            1 => from + 1,
            2 => from + 3,
            _ => from - 1,
        };
        let opens = |from: usize, side: usize| {
            let (wall, across) = (&walls[from], &walls[next(from, side)]);
            wall.sides[side] < u8::MAX && across.sides[(side + 2) % 4] < u8::MAX && !solid(*across)
        };
        // Around each corner, the sides to cross to go round it one way.
        [[0, 3, 2, 1], [1, 0, 3, 2], [2, 1, 0, 3], [3, 2, 1, 0]].map(|round| {
            let mut ring = [4; 4];
            for step in 0..3 {
                ring[step + 1] = next(ring[step], round[step]);
            }
            let mut within = [true, false, false, false];
            for step in 0..3 {
                within[step + 1] = within[step] && opens(ring[step], round[step]);
            }
            // And the other way.
            for step in (1..4).rev() {
                let from = (step + 1) % 4;
                within[step] |= within[from] && opens(ring[from], (round[step] + 2) % 4);
            }
            let mut sum = [0.0; 3];
            let mut count = 0.0;
            for (tile, _) in ring.iter().zip(within).filter(|(_, within)| *within) {
                for (sum, share) in sum.iter_mut().zip(around[*tile]) {
                    *sum += f32::from(share) / f32::from(u8::MAX);
                }
                count += 1.0;
            }
            sum.map(|sum| sum / count)
        })
    }

    /// What is known of the 3 × 3 tiles around one, or `None` if all of them
    /// are visible: 0 unseen, 1 remembered, 2 visible.
    fn sight(&self, tile: [i64; 2]) -> Option<[[f32; 3]; 3]> {
        let fog = self.fog?;
        let around = [-1, 0, 1].map(|y| {
            [-1, 0, 1].map(|x| match fog.get([tile[0] + x, tile[1] + y]) {
                Visibility::Unseen => 0.0,
                Visibility::Remembered => 1.0,
                Visibility::Visible => 2.0,
            })
        });
        around
            .iter()
            .flatten()
            .any(|known| *known < 2.0)
            .then_some(around)
    }

    /// Fades a tile towards less known neighbours over the samples beside the
    /// edge they share, where both agree. Two samples a side leave no room
    /// for that, so there each tile shows its own.
    #[allow(clippy::float_cmp)]
    fn seen(&self, around: [[f32; 3]; 3], at: [f32; 2]) -> Seen {
        let side = |at: f32| if at < 0.5 { 0 } else { 2 };
        let [x, y] = at.map(side);
        let fades = self.inputs.lighting.steps > 2;
        let [across, down] = at.map(|at| f32::from(u8::from(fades && (at == 0.0 || at == 1.0))));
        let own = around[1][1];
        let (beside, below) = (own.min(around[1][x]), own.min(around[y][1]));
        let corner = beside.min(below).min(around[y][x]);
        let near = own + (beside - own) * across;
        let far = below + (corner - below) * across;
        let known = near + (far - near) * down;
        let style = self.inputs.fog_style;
        let forgotten = (2.0 - known).min(1.0);
        Seen {
            tint: style
                .tint
                .map(|tint| (1.0 + (tint - 1.0) * forgotten) * known.min(1.0)),
            grayscale: style.grayscale * forgotten,
        }
    }
}

/// The corners of a tile, row by row.
const CORNERS: [[usize; 2]; 4] = [[0, 0], [1, 0], [0, 1], [1, 1]];

/// The 3 × 3 tiles around one, row by row.
const AROUND: [[i64; 2]; 9] = [
    [-1, -1],
    [0, -1],
    [1, -1],
    [-1, 0],
    [0, 0],
    [1, 0],
    [-1, 1],
    [0, 1],
    [1, 1],
];

/// The shares of ambient light at a tile's corners, clockwise from its x and y.
type Corners = [[f32; 3]; 4];

/// The shares of ambient light that reach a tile.
enum Shares {
    Open(Corners),
    /// Those of the tiles beside a solid one that it looks at, by the side they
    /// are on, and its own for rock with rock all around it.
    Solid {
        sides: [Option<Corners>; 4],
        own: [f32; 3],
    },
}

impl Shares {
    /// The share at a point of the tile.
    fn at(&self, at: [f32; 2]) -> [f32; 3] {
        let blend = |corners: &Corners, at: [f32; 2]| {
            std::array::from_fn(|channel| {
                let [a, b, c, d] = corners.map(|corner| corner[channel]);
                let (top, bottom) = (a + (b - a) * at[0], d + (c - d) * at[0]);
                top + (bottom - top) * at[1]
            })
        };
        let (sides, own) = match self {
            Self::Open(corners) => return blend(corners, at),
            Self::Solid { sides, own } => (sides, own),
        };
        let mut brightest = None;
        for (side, corners) in sides.iter().enumerate() {
            let Some(corners) = corners else {
                continue;
            };
            let share = blend(corners, across(side, at));
            let last = brightest.unwrap_or(share);
            brightest = Some(std::array::from_fn(|channel| {
                f32::max(last[channel], share[channel])
            }));
        }
        brightest.unwrap_or(*own)
    }
}

/// What fog does to light.
#[derive(Clone, Copy)]
struct Seen {
    tint: [f32; 3],
    grayscale: f32,
}

impl Seen {
    const CLEAR: Self = Self {
        tint: [1.0; 3],
        grayscale: 0.0,
    };
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::float_cmp)]
mod tests {
    use super::*;

    const LEVELS: [(i16, f64); 4] = [(-1, -20.0), (0, 0.0), (1, 29.0), (2, 60.0)];
    /// So far apart that heights round to whole tiles and more.
    const FAR: [(i16, f64); 4] = [(-1, -20.0), (0, 0.0), (1, 5.8e8), (2, 5.8e8 + 29.0)];
    const FRONT: &[usize] = &[1, 2];

    struct Dice(u64);

    impl Dice {
        fn roll(&mut self, sides: u16) -> u16 {
            self.0 = self.0.wrapping_mul(0x5851_f42d_4c95_7f2d).wrapping_add(11);
            u16::try_from((self.0 >> 40) % u64::from(sides)).unwrap()
        }

        fn wall(&mut self) -> Wall {
            let mut some = |one_in: u16| match self.roll(one_in * 4) {
                0..=2 => u8::MAX,
                3 => 90,
                _ => 0,
            };
            Wall {
                body: some(8),
                sides: [(); 4].map(|()| some(5)),
                floor: some(2),
            }
        }

        fn light(&mut self) -> Light {
            // In the middle of tiles, on their edges and anywhere else.
            let grid = [1.0, 2.0, 97.0][usize::from(self.roll(3))];
            let place = [(); 2].map(|()| f64::from(self.roll(200)) / grid);
            Light {
                level: i16::try_from(self.roll(4)).unwrap() - 1,
                height: f32::from(self.roll(80)),
                softness: [0.0, 0.4, 2.0][usize::from(self.roll(3))],
                ..Light::new(place, [0.3, 2.5, 5.0][usize::from(self.roll(3))], [1.0; 3])
            }
        }

        /// The light's mask, with random walls and nothing worked out.
        fn mask(&mut self, light: &Light, levels: &[(i16, f64)]) -> Mask {
            let lighting = Lighting {
                tile_height: 29.0,
                fade_height: if levels == FAR { 1e10 } else { 29.0 },
                ..Lighting::default()
            };
            let stack = Stack::of(light, &lighting, levels);
            let count = Reach::of(light)
                .size
                .map(|side| side + 2 * (MOST_BLOCKED + 1));
            let mut storey = |_: &Storey| (0..count[0] * count[1]).map(|_| self.wall()).collect();
            let walls = stack.storeys.iter().map(&mut storey).collect();
            Mask::new(light, 4, FRONT, Reach::of(light), stack, walls)
        }
    }

    #[test]
    fn what_is_known_of_ways_is_what_following_them_gives() {
        let mut dice = Dice(5);
        let mut counts = [0; 3];
        for round in 0..200 {
            let light = dice.light();
            let levels = if round % 4 == 0 { FAR } else { LEVELS };
            let mut mask = dice.mask(&light, &levels);
            let maze = Maze::new(&mask, None);
            mask.source = mask.source(&maze);
            let ways = KnownWays {
                maze: &maze,
                source: &mask.source,
                home: mask.stack.home,
                most: [0, mask.walls.len() - 1],
                area: maze.all(),
                parts: Default::default(),
            };
            for (storey, known) in mask.stack.storeys.iter().enumerate() {
                for part in 0..8 {
                    let ways = ways.get(part, storey);
                    for _ in 0..200 {
                        let tile = mask
                            .reach
                            .size
                            .map(|side| i64::from(dice.roll(u16::try_from(side).unwrap() + 2)) - 1);
                        let at = tile.map(|side| {
                            let step = f32::from(dice.roll(4)) / 3.0;
                            side as f32 + step.clamp(NUDGE, 1.0 - NUDGE)
                        });
                        let height = known.planes[usize::from(dice.roll(2))];
                        let point = ([at[0], at[1], height], storey);
                        let part = mask.source[part];
                        let found = mask.known(&ways[maze.place(tile)], &maze, point, part);
                        counts[found.map_or(2, |share| usize::from(share > 0.0))] += 1;
                        if let Some(found) = found {
                            let share = mask.passes(&maze, point, part);
                            assert!(
                                found == share,
                                "{found} {share} {light:?} {point:?} {part:?}"
                            );
                        }
                    }
                }
            }
        }
        // Each is common enough to say something.
        assert!(counts.iter().all(|count| *count > 1_000), "{counts:?}");
    }

    #[test]
    fn walls_that_change_only_touch_the_ways_past_them() {
        let mut dice = Dice(9);
        let mut kept = 0;
        for _ in 0..200 {
            let light = dice.light();
            let mut old = dice.mask(&light, &LEVELS);
            let levels = LEVELS.map(|(level, _)| level);
            let shown = Shown::all([-500; 2], [1_500; 2], &levels);
            let mut changes = Changes {
                near: 0,
                squares: shown
                    .levels
                    .iter()
                    .map(|(_, all)| vec![false; all.len()])
                    .collect(),
                shown: Arc::new(shown.clone()),
            };
            old.light(&shown, None, &mut changes);
            let mut walls = old.walls.clone();
            for _ in 0..=dice.roll(3) {
                let storey = usize::from(dice.roll(4)) % walls.len();
                let tile = usize::from(dice.roll(u16::MAX)) % walls[storey].len();
                walls[storey][tile] = dice.wall();
            }
            let mut fresh = Mask::new(
                &light,
                4,
                FRONT,
                old.reach,
                old.stack.clone(),
                walls.clone(),
            );
            fresh.light(&shown, None, &mut changes);
            for squares in &mut changes.squares {
                squares.fill(false);
            }
            let mut mask = old.clone();
            mask.light(&shown, Some(walls), &mut changes);
            for (storey, (lit, fresh)) in mask.lit.iter().zip(&fresh.lit).enumerate() {
                let (lit, fresh) = (lit.as_ref().unwrap(), fresh.as_ref().unwrap());
                assert!(
                    lit.ground == fresh.ground && lit.raised == fresh.raised,
                    "{light:?}"
                );
                // Each tile that is lit in another way is noted.
                let level = mask.stack.storeys[storey].level;
                let place = levels.iter().position(|other| *other == level).unwrap();
                let mut before = old.lit[storey].clone().unwrap();
                let stride = mask.reach.size[0] * 4;
                for index in 0..lit.done.len() {
                    let first = mask.first(index);
                    let square = mask.tile(index).map(|side| side.div_euclid(FIELD_STEP));
                    assert!(
                        lit.is(first, stride, 4, &before.take(first, stride, 4))
                            || changes.squares[place][shown.place(square).unwrap()],
                        "{light:?}"
                    );
                }
            }
            // Some are, or this says nothing.
            let maze = Maze::new(&mask, Some(&old.walls));
            let stale = maze.stale(std::iter::once(mask.stack.home), &mask.source);
            kept += stale[0].iter().filter(|stale| !**stale).count();
        }
        assert!(kept > 1_000, "{kept}");
    }
}
