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
    sky::{
        CHUNK, SkyCache, SkyChanges, SkyInputs, SkyLevel, SkySquare, TileBits, casters, sky_ok,
        too_many_shadows,
    },
};
use std::{
    cell::{Cell as Slot, OnceCell},
    collections::BTreeMap,
    sync::Arc,
};
use tilewright_scene::{
    LIGHT_SQUARE, LIGHT_STEPS, LightField, LightSquare, MAXIMUM_LIGHT_LEVELS,
    MAXIMUM_LIGHT_SAMPLES, MAXIMUM_LIGHT_SIDE, Quad, QuadCover, QuadLight,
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
/// Ambient light passes anything short of 255, and round bodies.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Wall {
    /// The whole tile. A tile of 255 is solid, unless its body is round: it
    /// shows the light that falls on its sides towards the viewer.
    pub body: u8,
    /// Thin walls along its sides: towards lower y, higher x, higher y and
    /// lower x. The neighbour's wall on the same line counts too.
    pub sides: [u8; 4],
    /// The floor under the tile, in both directions: a floor, or the roof of
    /// the level below. It counts with [`Lighting::tile_height`].
    pub floor: u8,
    /// Makes the body a round post in the middle of the tile, such as a tree's
    /// trunk or a pillar: how far it reaches from there, in 32nds of a tile up
    /// to 8. Its shadow is soft and leaves the rest of the tile lit. 0 for a
    /// body that fills the tile.
    pub round: u8,
}

/// Over how much of a tile the shadow of a round body fades at its edge, and
/// begins behind its middle. Less would show the samples it falls between.
const ROUND_EDGE: f32 = 0.25;

impl Wall {
    /// How much light its body stops all over the tile.
    pub(crate) fn fills(self) -> u8 {
        if self.round == 0 { self.body } else { 0 }
    }

    /// How far from the tile's middle a round body stops all light it can, and
    /// from where on it stops none.
    fn rounds(round: u8) -> [f32; 2] {
        let radius = f32::from(round.min(8)) / 32.0;
        [radius, radius + ROUND_EDGE]
    }

    /// How much light a round body lets through on a straight way between two
    /// points, counted from the tile's middle. It stops what goes past the
    /// middle, not what begins or ends in front of it.
    pub(crate) fn around(self, from: [f32; 2], to: [f32; 2]) -> f32 {
        let way = [to[0] - from[0], to[1] - from[1]];
        let [inner, outer] = Self::rounds(self.round);
        let square = way[0] * way[0] + way[1] * way[1];
        let before = -(from[0] * way[0] + from[1] * way[1]);
        let away = (from[0] * way[1] - from[1] * way[0]).abs();
        // Most pass it by. So does a way without a length.
        if before <= 0.0 || before >= square || away * away >= outer * outer * square {
            return 1.0;
        }
        let length = square.sqrt();
        let (before, away) = (before / length, away / length);
        let past = (before.min(length - before) / ROUND_EDGE).clamp(0.0, 1.0);
        let deep = ((outer - away) / (outer - inner)).clamp(0.0, 1.0);
        let stops = deep * deep * (3.0 - 2.0 * deep) * past;
        1.0 - stops * f32::from(self.body) / f32::from(u8::MAX)
    }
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

/// The light of a view. What lies on ground needs some, so one with cover and
/// without light takes light that changes nothing but for its fog.
fn lighting(view: &WorldView) -> Option<Lighting> {
    view.lighting.or_else(|| {
        view.cover.is_some().then(|| Lighting {
            // Fog then ends at a tile's edge, as it does without light.
            steps: 2,
            ..Lighting::default()
        })
    })
}

/// Something of a view that only counts with light that was asked for.
fn asked<T: Clone + Default>(view: &WorldView, what: &T) -> T {
    if view.lighting.is_some() {
        what.clone()
    } else {
        T::default()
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
}

/// Every level with its elevation in art pixels, from the lowest up.
pub(crate) fn storeys(view: &WorldView) -> Vec<(i16, f64)> {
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

pub(crate) fn solid(wall: Wall) -> bool {
    wall.fills() == u8::MAX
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

/// The tiles whose light somebody sees: those that show, but for the unseen ones,
/// which fog leaves dark whatever light they get.
struct Seeable<'a> {
    shown: &'a Shown,
    tiles: &'a Tiles,
    fog: &'a BTreeMap<i16, Arc<FogField>>,
}

/// Whether fog leaves a tile dark.
fn unseen(fog: Option<&FogField>, tile: [i64; 2]) -> bool {
    fog.is_some_and(|fog| fog.get(tile) == Visibility::Unseen)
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
    /// Per storey, the walls around it when it was worked out, a tile more on
    /// each side; empty if there are none.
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
    fn walls(light: &Light, field: Option<&WallField>) -> Vec<Wall> {
        let Some(field) = field else {
            return Vec::new();
        };
        let Reach { origin, size } = Reach::of(light);
        let [across, down] = size.map(|side| i64::try_from(side).unwrap_or(0));
        let mut any = false;
        let walls = (-1..=down)
            .flat_map(|y| (-1..=across).map(move |x| [origin[0] + x, origin[1] + y]))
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
        stack: Stack,
        walls: Vec<Vec<Wall>>,
    ) -> Self {
        Self {
            position: light.position,
            radius: light.radius,
            softness: light.softness,
            steps,
            front,
            reach: Reach::of(light),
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
    fn holds(&self, light: &Light, steps: u32, front: &[usize]) -> bool {
        self.position == light.position
            && self.radius == light.radius
            && self.softness == light.softness
            && self.steps == steps
            && self.front == front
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

    /// Works out the light on the tiles that somebody sees and that lack it. Given the
    /// walls there are now, if those are others, first takes it from all tiles
    /// that changed walls may touch. Notes the tiles whose light changes.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn light(
        &mut self,
        seeable: &Seeable<'_>,
        walls: Option<Vec<Vec<Wall>>>,
        changes: &mut Changes,
    ) {
        let Seeable { shown, tiles, fog } = seeable;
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
                let seen = tiles.level(level)?;
                let fog = fog.get(&level).map(Arc::as_ref);
                let done = self.lit[storey].as_ref().map(|lit| lit.done.as_slice());
                let reach = (0..self.reach.size[1]).flat_map(|y| {
                    (0..self.reach.size[0]).map(move |x| [x, y].map(|side| side as i64))
                });
                let missing = reach.enumerate().map(|(index, tile)| {
                    let tile = [0, 1].map(|axis| self.reach.origin[axis] + tile[axis]);
                    !done.is_some_and(|done| done[index])
                        && shown.has(seen, tile)
                        && !unseen(fog, tile)
                });
                let missing: Vec<bool> = missing.collect();
                missing.contains(&true).then_some((storey, missing))
            })
            .collect();
        if let [Some((first, _)), Some((last, _))] = [missing.first(), missing.last()] {
            let most = [*first, *last];
            let maze = maze.unwrap_or_else(|| Maze::new(self, None));
            // A solid tile looks at those beside it.
            let mut area = [[usize::MAX; 2], [0; 2]];
            for (_, missing) in &missing {
                for index in (0..missing.len()).filter(|index| missing[*index]) {
                    let place = [index % self.reach.size[0], index / self.reach.size[0]];
                    for axis in 0..2 {
                        let at = place[axis] + Maze::MARGIN;
                        area[0][axis] = area[0][axis].min(at - 1);
                        area[1][axis] = area[1][axis].max(at + 1);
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
            if lit.done[index]
                && (stale[maze.place(tile)] || near.iter().any(|tile| stale[maze.place(*tile)]))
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
        let [across, down] = self.reach.size.map(|side| side as i64 + 2);
        let [x, y] = tile.map(|value| value + 1);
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
                point.map(f32::floor) != lamp.map(f32::floor) && self.beside(point).fills() > 0;
            let ends = ((raise(lamp), home), raise(point));
            if beside || self.passes_by::<false>(maze, ends.0, ends.1) < 1.0 {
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
    /// A round body counts wherever it is, but less in the light's own tile:
    /// see [`Maze::own`].
    fn passes(&self, maze: &Maze, from: ([f32; 3], usize), to: [f32; 3]) -> f32 {
        self.passes_by::<true>(maze, from, to)
    }

    /// How much light passes a round body of a tile on a way from a point,
    /// between where it comes to the tile's storey and where it leaves that.
    #[allow(clippy::cast_precision_loss)]
    fn past(
        &self,
        maze: &Maze,
        (storey, tile, at): (usize, [i64; 2], usize),
        (from, way): ([f32; 3], [f32; 3]),
        along: [f32; 2],
    ) -> f32 {
        // Most rays pass it by.
        let [x, y] = [0, 1].map(|axis| from[axis] - tile[axis] as f32 - 0.5);
        let away = x * way[1] - y * way[0];
        let [_, outer] = Wall::rounds(maze.cells[storey][at].round);
        if away * away >= outer * outer * (way[0] * way[0] + way[1] * way[1]) {
            return 1.0;
        }
        let [from, to] = along.map(|along| {
            let along = along.clamp(0.0, 1.0);
            [x + way[0] * along, y + way[1] * along]
        });
        let light = self.wall(storey, tile).around(from, to);
        let (own, share) = maze.own;
        if storey == self.stack.home && at == own {
            1.0 - (1.0 - light) * share
        } else {
            light
        }
    }

    /// [`Self::passes`], with round bodies or without.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn passes_by<const ROUND: bool>(
        &self,
        maze: &Maze,
        (from, mut storey): ([f32; 3], usize),
        to: [f32; 3],
    ) -> f32 {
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
        let mut entered = 0.0;
        if ROUND && maze.cells[storey][at].round > 0 {
            light *= self.past(maze, (storey, tile, at), (from, way), [entered, next_floor]);
        }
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
                entered = next_floor;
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
            if ROUND && maze.cells[storey][at].round > 0 {
                light *= self.past(maze, (storey, tile, at), (from, way), [entered, next_floor]);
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
        for sample in samples {
            let mut brightest = [0.0_f32; 2];
            for (tile, at) in lookups(wall, self.mask.front, tile, sample.map(step)) {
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
    /// [`Wall::round`], if its body counts.
    round: u8,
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
    /// Per storey, [`Self::MARGIN`] tiles more on each side than the reach:
    /// the source lies less than 2 tiles from the light.
    cells: Vec<Vec<Cell>>,
    size: [usize; 2],
    /// The place of the light's own tile, and how much a round body there counts:
    /// fully at the edge of the tile, and not at all from a quarter of a tile
    /// further in, so that a lamp on a post shines all around it.
    own: (usize, f32),
}

impl Maze {
    const MARGIN: usize = 2;

    /// The walls around a light, and which differ from these `old` ones.
    fn new(mask: &Mask, old: Option<&[Vec<Wall>]>) -> Self {
        let size = mask.reach.size.map(|side| side + 2 * Self::MARGIN);
        let mut maze = Self {
            cells: vec![vec![Cell::default(); size[0] * size[1]]; mask.walls.len()],
            size,
            own: (0, 1.0),
        };
        let [across, down] = mask.reach.size.map(|side| side as i64);
        let tiles = || (-1..=down).flat_map(|y| (-1..=across).map(move |x| [x, y]));
        for storey in 0..mask.walls.len() {
            let walls = &mask.walls[storey];
            for (tile, wall) in tiles().zip(walls) {
                let at = maze.place(tile);
                let mut stop = |at: usize, bit: u8, opacity: u8| {
                    let cell = &mut maze.cells[storey][at];
                    cell.shut |= if opacity == u8::MAX { bit } else { 0 };
                    cell.dim |= if opacity > 0 { bit } else { 0 };
                };
                stop(at, BODY, wall.fills());
                stop(at, FLOOR, wall.floor);
                for (side, opacity) in wall.sides.into_iter().enumerate() {
                    stop(at, 1 << side, opacity);
                    let next = Self::step(size[0], at, side);
                    stop(next, 1 << ((side + 2) % 4), opacity);
                }
                if wall.body > 0 {
                    maze.cells[storey][at].round = wall.round;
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
        let lamp = mask.lamp();
        let own = maze.goal(lamp);
        let inside = lamp.map(|value| (value - value.floor()).min(value.ceil() - value));
        let inside = (inside[0].min(inside[1]) / ROUND_EDGE).min(1.0);
        maze.own = (own, 1.0 - inside * inside * (3.0 - 2.0 * inside));
        if inside >= 1.0 {
            maze.cells[mask.stack.home][own].round = 0;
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
        let goal = self.goal([part[0], part[1]]);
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
        (self.ways(home, None, &edges, (part, goal), area), edges)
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
        let goal = self.goal([part[0], part[1]]);
        self.ways(at, before, edges, (part, goal), area)
    }

    /// The place of the tile a part of the source is in.
    #[allow(clippy::cast_possible_truncation)]
    fn goal(&self, part: [f32; 2]) -> usize {
        self.place(part.map(|value| value.floor() as i64))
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
        (part, goal): ([f32; 3], usize),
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
            if cells[here].round > 0 {
                let round = Self::round(tile, cells[here].round, part, wraps);
                found.dim = found.dim.and(round);
            }
            ways[here] = found;
        });
        ways
    }

    /// The directions in which a part of the source sees a round body in a tile,
    /// with its soft edge and a little more.
    #[allow(clippy::cast_precision_loss)]
    fn round(tile: [i64; 2], round: u8, part: [f32; 3], wraps: bool) -> Span {
        let [_, radius] = Wall::rounds(round);
        let [x, y] = [0, 1].map(|axis| tile[axis] as f32 + 0.5 - part[axis]);
        let away = (x * x + y * y).sqrt();
        if away < 1.0 {
            return Span::ALL;
        }
        // To the two points where lines from the part touch it.
        let along = (away * away - radius * radius).sqrt() / away;
        let across = radius / away;
        let [a, b] = [across, -across]
            .map(|across| turn([x * along - y * across, y * along + x * across], wraps));
        let slack = 4.0 * SLACK / away + SLACK;
        Span([a.min(b) - slack, a.max(b) + slack])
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
    /// The squares anything shows the light of.
    shown: Arc<Shown>,
    /// The tiles of those that anything does.
    tiles: Arc<Tiles>,
    /// Those of the levels with faces that take only the light in front of them,
    /// whose edges the field holds as more levels after all others.
    faced: Vec<i16>,
    /// Those with tops of walls, whose light comes after that, and how much of
    /// the lamps' light high up shows at the top of their storey.
    topped: Vec<(i16, f32)>,
    /// The tiles whose light those show.
    tops: Arc<Shown>,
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

    /// Which of the field's levels holds a part of a level's light: all of it on
    /// the first ones, then that in front of faces and that on tops of walls.
    fn layer(&self, level: i16, part: Part) -> Option<usize> {
        let place = |levels: &[i16]| levels.binary_search(&level).ok();
        match part {
            Part::All => place(&self.levels),
            Part::Faced => Some(self.levels.len() + place(&self.faced)?),
            Part::Tops => {
                let place = self
                    .topped
                    .binary_search_by_key(&level, |(level, _)| *level);
                Some(self.levels.len() + self.faced.len() + place.ok()?)
            }
        }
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
/// now and then: the squares it is made of.
const FIELD_STEP: i64 = CHUNK;
const _: () = assert!(FIELD_STEP == LIGHT_SQUARE as i64);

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
}

/// Names the level at an index of a view's; a [`Part`] adds its number.
#[allow(clippy::cast_possible_truncation)]
pub(crate) const fn level_name(index: usize) -> u16 {
    index as u16 * 3
}

/// The level that [`level_name`] named, and which of its light counts.
fn level_of(light: &QuadLight, storeys: &[(i16, f64)]) -> (i16, Part) {
    let part = match light.level % 3 {
        1 => Part::Faced,
        2 => Part::Tops,
        _ => Part::All,
    };
    (storeys[usize::from(light.level / 3)].0, part)
}

/// Whether the light at a face's corners lies within its storey, given how high
/// storeys are ([`tall`]). A top of a wall above that is as any face. This is for
/// whole faces: the pieces of one that is cut show what all of it does.
pub(crate) fn within_storey(light: &QuadLight, tall: &[f32]) -> bool {
    let tall = tall[usize::from(light.level / 3)];
    tall > 0.0 && light.at.iter().all(|at| at[2] <= tall * (1.0 + 1.0e-5))
}

/// How high the walls of each level reach, in units of the height at which
/// lights are faded, or 0 if nothing says so. Without a sky it does not matter,
/// nor with more levels than a field has layers for if all of them showed tops
/// of walls: what is in view must not decide how those look.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn tall(view: &WorldView) -> Vec<f32> {
    let Some(lighting) = view.lighting else {
        return Vec::new();
    };
    let storeys = storeys(view);
    let full = f64::from(lighting.fade_height).max(1.0);
    let parts = 2 + usize::from(lighting.facing);
    let room = storeys.len() * parts <= MAXIMUM_LIGHT_LEVELS as usize;
    let height = |index: usize| {
        let Some(sky) = view.sky.filter(|_| room) else {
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

/// The squares of [`FIELD_STEP`] tiles of the world in which any quad shows light.
/// They do not change with every step of a camera. A view is no rectangle of tiles
/// and most levels have few of them, so these are far from all of a field; the
/// others stay dark.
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

    /// Adds the squares of a level at an index in which any of these tiles are.
    fn add(&mut self, index: usize, tiles: &[TileBits]) {
        for (shows, tiles) in self.levels[index].1.iter_mut().zip(tiles) {
            *shows |= *tiles != 0;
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
    pub fn place(&self, [x, y]: [i64; 2]) -> Option<usize> {
        match [x - self.first[0], y - self.first[1]].map(usize::try_from) {
            [Ok(x), Ok(y)] if x < self.size[0] && y < self.size[1] => Some(y * self.size[0] + x),
            _ => None,
        }
    }

    /// The square of the world at a place among those of a level.
    pub fn square_at(&self, place: usize) -> [i64; 2] {
        let place = [place % self.size[0], place / self.size[0]];
        [0, 1].map(|axis| self.first[axis] + place[axis] as i64)
    }

    /// Whether a tile of the world is one of some of a level's.
    fn has(&self, tiles: &[TileBits], tile: [i64; 2]) -> bool {
        let place = self.place(tile.map(|side| side.div_euclid(FIELD_STEP)));
        place.is_some_and(|place| tiles[place] & tile_bit(tile) != 0)
    }

    /// How many squares there are, on all levels.
    pub fn count(&self) -> usize {
        let levels = self.levels.iter();
        levels
            .map(|(_, squares)| squares.iter().filter(|shown| **shown).count())
            .sum()
    }
}

/// The bit of a tile of the world in its square.
fn tile_bit(tile: [i64; 2]) -> TileBits {
    let [x, y] = tile.map(|side| side.rem_euclid(FIELD_STEP));
    1 << (y * FIELD_STEP + x)
}

/// The tiles whose light any quad shows, for each layer of a field by itself: a wall
/// may show the light in front of it where nobody sees the ground. Only these are
/// worked out, and all others are dark, in every frame. So one that comes to show was
/// dark in the last field and is written in that same frame, whatever changed while
/// nothing showed it.
#[derive(Clone, Debug, PartialEq)]
struct Tiles {
    /// Per layer as [`Inputs::layer`] counts them, by the places of [`Shown`].
    layers: Vec<Vec<TileBits>>,
    /// Per level, by its number, those that show on any of its layers.
    levels: Vec<(i16, Vec<TileBits>)>,
}

impl Tiles {
    /// None of the tiles of a field with that many layers, in squares as `shown` has.
    fn new(shown: &Shown, layers: usize) -> Self {
        let none = vec![0; shown.size[0] * shown.size[1]];
        let levels = shown.levels.iter();
        Self {
            layers: vec![none.clone(); layers],
            levels: levels.map(|(level, _)| (*level, none.clone())).collect(),
        }
    }

    /// All of the tiles of these squares.
    #[cfg(test)]
    fn all(shown: &Shown) -> Self {
        let mut tiles = Self::new(shown, 0);
        for (_, tiles) in &mut tiles.levels {
            tiles.fill(TileBits::MAX);
        }
        tiles
    }

    /// Adds tiles to a layer, from a first one of the world up to the one before `end`.
    fn add(&mut self, shown: &Shown, layer: usize, start: [i64; 2], end: [i64; 2]) {
        // The squares along an axis, and which of their columns or rows are meant.
        let along = |axis: usize| {
            let (start, end) = (start[axis], end[axis]);
            (start.div_euclid(FIELD_STEP)..=(end - 1).div_euclid(FIELD_STEP)).map(move |square| {
                let first = square * FIELD_STEP;
                (
                    square,
                    (start - first).max(0)..(end - first).min(FIELD_STEP),
                )
            })
        };
        for (y, rows) in along(1) {
            for (x, columns) in along(0) {
                let row = columns.fold(0, |bits: TileBits, x| bits | 1 << x);
                let bits = rows
                    .clone()
                    .fold(0, |bits: TileBits, y| bits | row << (y * FIELD_STEP));
                if let Some(place) = shown.place([x, y]) {
                    self.layers[layer][place] |= bits;
                }
            }
        }
    }

    /// Those that show on any layer of a level, if it is in view.
    fn level(&self, level: i16) -> Option<&[TileBits]> {
        let place = self
            .levels
            .binary_search_by_key(&level, |(level, _)| *level);
        Some(&self.levels[place.ok()?].1)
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
    fn new(quads: &[Quad], storeys: &[(i16, f64)]) -> Self {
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
            let (number, part) = level_of(&light, storeys);
            add(&mut extent.levels, number);
            match part {
                Part::All => {}
                Part::Faced => add(&mut extent.faced, number),
                Part::Tops => add(&mut extent.topped, number),
            }
            for axis in 0..2 {
                let [start, end] = [axis, axis + 2].map(|at| i64::from(light.tiles[at]));
                // With the tile it lies on, whose land counts.
                let start = start - i64::from(light.cover.back()[axis]);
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
    let Some(mut lighting) = lighting(view) else {
        *cache = LightCache::default();
        return Ok(None);
    };
    if asked(view, &view.sky).is_some() && too_many_shadows(objects) {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    let storeys = storeys(view);
    let tall = tall(view);
    let Extent {
        levels,
        faced,
        topped,
        mut first,
        mut end,
    } = Extent::new(quads, &storeys);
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
    let mut tiles = Tiles::new(&shown, levels.len() + faced.len() + topped.len());
    for quad in &mut *quads {
        let Some(light) = &mut quad.light else {
            continue;
        };
        let (number, part) = level_of(light, &storeys);
        let place = |levels: &[i16]| levels.binary_search(&number).unwrap_or(0);
        if part == Part::Tops {
            // From the ground's light to that above the walls, evenly.
            let tall = tall[usize::from(light.level / 3)];
            for at in &mut light.at {
                at[2] = (at[2] / tall).clamp(-65_536.0, 1.0);
            }
        }
        light.level = match part {
            Part::Faced => levels.len() + place(&faced),
            Part::Tops => levels.len() + faced.len() + place(&topped),
            Part::All => place(&levels),
        } as u16;
        for axis in 0..2 {
            let shift = camera_tile[axis] - first[axis];
            let place = |tile: u16| i64::from(tile) - TILE_OFFSET + shift;
            let first_tile = place(light.tiles[axis]);
            let start = first_tile.clamp(0, span[axis] - 1);
            let mut shown = [first_tile, place(light.tiles[axis + 2])];
            if shown[1] - shown[0] > 1 {
                // Ground from above, which may be a piece of what has these tiles.
                // Past the light, what lies on it is as at the edge, as its light is.
                shown = [0, 2].map(|at| f64::from(light.at[at][axis]).round() as i64 + shift);
            }
            if shown[0] >= span[axis]
                || shown[1] <= 0
                || start < i64::from(light.cover.back()[axis])
            {
                // Its own tile has no light here, and so no land.
                light.cover = QuadCover::NONE;
            }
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
        tiles.add(&shown, usize::from(light.level), corner(0), corner(2));
    }
    #[cfg(test)]
    if WHOLE_SQUARES.get() {
        for tiles in tiles.layers.iter_mut().flatten() {
            *tiles = if *tiles == 0 { 0 } else { TileBits::MAX };
        }
    }
    // The levels of the layers, as they were numbered above.
    let numbers = levels.iter().chain(&faced).chain(&topped);
    for (layer, number) in tiles.layers.iter().zip(numbers) {
        let index = levels.binary_search(number).unwrap_or(0);
        shown.add(index, layer);
        for (any, tiles) in tiles.levels[index].1.iter_mut().zip(layer) {
            *any |= tiles;
        }
    }
    for (index, layer) in tiles.layers[levels.len() + faced.len()..]
        .iter()
        .enumerate()
    {
        tops.add(index, layer);
    }
    let front = front(view.camera.projection);
    let share = |level: i16| {
        let place = storeys.binary_search_by_key(&level, |(level, _)| *level);
        (level, place.map_or(0.0, |place| tall[place].min(1.0)))
    };
    let inputs = Inputs {
        lighting,
        front,
        origin: first,
        size,
        levels,
        shown: Arc::new(shown),
        tiles: Arc::new(tiles),
        faced,
        topped: topped.into_iter().map(share).collect(),
        tops: Arc::new(tops),
        storeys,
        lights: asked(view, &view.lights),
        brightness: asked(view, &flicker(view)),
        walls: asked(view, &view.walls),
        ambient: asked(view, &view.ambient),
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
        if last.tiles == inputs.tiles {
            inputs.tiles = Arc::clone(&last.tiles);
        }
    }
    let sky_changes = sky(view, objects, &inputs, &mut cache.sky);
    inputs.sky = asked(view, &view.sky).map(|_| cache.sky.revision());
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
    let Some(sky) = asked(view, &view.sky) else {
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
    /// Whether all tiles of a square count as shown if any does, for tests that compare
    /// the light of those that show with it.
    pub(crate) static WHOLE_SQUARES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The tiles of a field whose light may be other than in the last one. What shows and
/// did there is taken from it for all others.
struct Changes {
    shown: Arc<Shown>,
    /// Per level of the field, by its squares row by row, the tiles of each.
    squares: Vec<Vec<TileBits>>,
}

/// Whether a field is made from these in the same ways as one from others, so that a
/// tile has the same light in both if nothing changed there.
#[allow(clippy::float_cmp)]
fn alike(inputs: &Inputs, last: &Inputs) -> bool {
    last.lighting == inputs.lighting
        && last.front == inputs.front
        && last.fog_style == inputs.fog_style
        && last.sky.is_some() == inputs.sky.is_some()
}

impl Changes {
    fn new(shown: &Arc<Shown>) -> Self {
        let levels = shown.levels.iter();
        Self {
            squares: levels.map(|(_, squares)| vec![0; squares.len()]).collect(),
            shown: Arc::clone(shown),
        }
    }

    /// Notes tiles of a square of a level, counted in squares of the world.
    fn square(&mut self, level: i16, square: [i64; 2], tiles: TileBits) {
        let levels = &self.shown.levels;
        let Ok(index) = levels.binary_search_by_key(&level, |(level, _)| *level) else {
            return;
        };
        if let Some(place) = self.shown.place(square)
            && levels[index].1[place]
        {
            self.squares[index][place] |= tiles;
        }
    }

    /// Notes a tile of a level.
    fn tile(&mut self, level: i16, tile: [i64; 2]) {
        let square = tile.map(|side| side.div_euclid(FIELD_STEP));
        self.square(level, square, tile_bit(tile));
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
                for y in -near..=near {
                    for x in -near..=near {
                        self.tile(level, [tile[0] + x, tile[1] + y]);
                    }
                }
            }
        }
    }

    /// Notes the tiles near those where walls, fog or the share of ambient light
    /// differ from the last field's.
    fn fields(&mut self, inputs: &Inputs, last: &Inputs) {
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
            if ambient[0] != ambient[1] || ambient[1].is_some() && walls[0] != walls[1] {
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
fn field(
    inputs: &Inputs,
    last: Option<&(Inputs, Arc<LightField>)>,
    masks: &mut Vec<(u32, Mask)>,
    (sky, sky_changes): (&[SkyLevel], &SkyChanges),
) -> Result<LightField, tilewright_scene::Error> {
    let earlier = last.map(|(last, _)| last);
    let like = earlier.filter(|last| !sky_changes.all && alike(inputs, last));
    let mut changes = Changes::new(&inputs.shown);
    if let Some(last) = like {
        changes.fields(inputs, last);
        for ((level, x, y), tiles) in &sky_changes.tiles {
            changes.square(*level, [*x, *y], *tiles);
        }
    }
    refresh(inputs, earlier, masks, &mut changes);
    let steps = inputs.lighting.steps;
    let count = inputs.tiles.layers.len();
    let [across, down] = inputs.shown.size;
    let mut squares = vec![None; count * across * down];
    let mut sums = Sums::new(steps as usize);
    let mut samples = vec![[0; 4]; 2 * SQUARE * (steps * steps) as usize];
    for (index, level) in inputs.levels.iter().enumerate() {
        // Faces come last: they sum the lamps in another way.
        let layers = [Part::All, Part::Tops, Part::Faced]
            .map(|part| inputs.layer(*level, part).map(|layer| (part, layer)));
        let sky = inputs.sky.and_then(|_| sky.get(index));
        // Most frames change most levels nowhere.
        let light = std::cell::LazyCell::new(|| Plane::new(inputs, *level, masks));
        for (place, changed) in changes.squares[index].iter().enumerate() {
            if !inputs.shown.levels[index].1[place] {
                continue;
            }
            let square = inputs.shown.square_at(place);
            let sky = sky.and_then(|sky| sky.square(place));
            let mut summed = false;
            for (part, layer) in layers.into_iter().flatten() {
                let shows = inputs.tiles.layers[layer][place];
                if shows == 0 {
                    continue;
                }
                let before = last.and_then(|last| shown_before(inputs, last, *level, part, square));
                let (showed, before) = before.map_or((0, None), |(tiles, light)| (tiles, light));
                let showed = if like.is_some() { showed } else { 0 };
                let stale = shows & (changed | !showed);
                let into = &mut squares[layer * across * down + place];
                if stale == 0 && showed == shows {
                    *into = before.cloned();
                    continue;
                }
                match before {
                    Some(before) if stale != shows => samples.copy_from_slice(before),
                    _ => samples.fill([0; 4]),
                }
                light.clear((square, showed & !shows), &mut samples);
                if part == Part::Faced {
                    light.write_edges((square, stale), &mut sums, sky, &mut samples);
                } else {
                    if stale != 0 && !summed {
                        light.sum(square, &mut sums);
                        summed = true;
                    }
                    let share = inputs.share(*level).filter(|_| part == Part::Tops);
                    light.write((square, stale), share, &sums, sky, &mut samples);
                }
                // Light that turns out as it was stays the last field's, so that
                // renderers know it.
                let same = before.filter(|before| before[..] == samples);
                *into = Some(same.map_or_else(|| samples.as_slice().into(), Arc::clone));
            }
        }
    }
    LightField::from_squares(
        inputs.size,
        u32::try_from(count).unwrap_or(u32::MAX),
        steps,
        inputs.origin,
        squares,
    )
}

/// Which tiles of a square a field showed on a part of a level, and their light. Those
/// on tops of walls count only if what they show of the light high up is the same.
fn shown_before<'a>(
    inputs: &Inputs,
    (last, field): &'a (Inputs, Arc<LightField>),
    level: i16,
    part: Part,
    square: [i64; 2],
) -> Option<(TileBits, Option<&'a LightSquare>)> {
    if part == Part::Tops && last.share(level) != inputs.share(level) {
        return None;
    }
    let layer = last.layer(level, part)?;
    let place = last.shown.place(square)?;
    let [across, down] = last.shown.size;
    let light = field.squares()[layer * across * down + place].as_ref();
    Some((last.tiles.layers[layer][place], light))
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
    let same_shown =
        last.is_some_and(|last| Arc::ptr_eq(&last.tiles, &inputs.tiles) && last.fog == inputs.fog);
    let seeable = Seeable {
        shown: &inputs.shown,
        tiles: &inputs.tiles,
        fog: &inputs.fog,
    };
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
        let Reach { origin, size } = Reach::of(light);
        let stack = Stack::of(light, &inputs.lighting, &inputs.storeys);
        let shown = |storey: &Storey| inputs.levels.binary_search(&storey.level).is_ok();
        let in_view = [0, 1].into_iter().all(|axis| {
            origin[axis] < inputs.origin[axis] + i64::from(inputs.size[axis])
                && origin[axis] + size[axis] as i64 > inputs.origin[axis]
        }) && stack.storeys.iter().any(shown);
        let old = old.and_then(|mask| {
            if mask.holds(light, steps, inputs.front) {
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
        let walls = |storey: &Storey| {
            let field = inputs.walls.get(&storey.level).map(Arc::as_ref);
            Mask::walls(light, field)
        };
        let walls = || stack.storeys.iter().map(walls).collect::<Vec<_>>();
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
                mask.light(&seeable, walls, changes);
            }
            mask
        } else {
            let walls = walls();
            let mut mask = Mask::new(light, steps, inputs.front, stack, walls);
            mask.light(&seeable, None, changes);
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
    /// The lights that reach it, in their order.
    lamps: Vec<Lamp<'a>>,
}

impl<'a> Plane<'a> {
    fn new(inputs: &'a Inputs, level: i16, masks: &'a [(u32, Mask)]) -> Self {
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
            lamps: lamps.collect(),
        }
    }

    /// A square's first tile and the one after its last, from the field's
    /// first. Those at the field's edges may reach past it.
    fn span(&self, square: [i64; 2]) -> [[i64; 2]; 2] {
        let side =
            |axis: usize, step| (square[axis] + step) * FIELD_STEP - self.inputs.origin[axis];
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

    /// The tiles of a square that some bits stand for, from the field's first.
    fn tiles(&self, square: [i64; 2], tiles: TileBits) -> impl Iterator<Item = [i64; 2]> + use<> {
        let [from, _] = self.span(square);
        let all = (0..FIELD_STEP).flat_map(|y| (0..FIELD_STEP).map(move |x| [x, y]));
        all.enumerate()
            .filter(move |(index, _)| tiles >> index & 1 == 1)
            .map(move |(_, [x, y])| [from[0] + x, from[1] + y])
    }

    /// Leaves tiles of a square dark.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn clear(&self, (square, tiles): ([i64; 2], TileBits), samples: &mut [[u16; 4]]) {
        let steps = self.inputs.lighting.steps as usize;
        let side = SIDE * steps;
        let [from, _] = self.span(square);
        for tile in self.tiles(square, tiles) {
            let [column, row] = [0, 1].map(|axis| (tile[axis] - from[axis]) as usize * steps);
            for row in (row..row + steps).chain(side + row..side + row + steps) {
                samples[row * side + column..][..steps].fill([0; 4]);
            }
        }
    }

    /// Writes the ground plane and then the raised one on tiles of a square, with what
    /// [`Self::sum`] gave for it and the sky's light there, if any. Given a
    /// share, writes the light at the top of the walls instead of the raised
    /// one: the sky's there, and that share of what lamps give high up.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    fn write(
        &self,
        (square, stale): ([i64; 2], TileBits),
        tops: Option<f32>,
        sums: &Sums,
        sky: Option<&SkySquare>,
        samples: &mut [[u16; 4]],
    ) {
        let steps = self.inputs.lighting.steps as usize;
        let deep = self.inputs.lighting.tile_height > 0.0;
        let from_sky = [0, if tops.is_some() { 2 } else { 1 }];
        let span = self.span(square);
        let from = span[0];
        // Samples along a square, and tiles.
        let (side, tiles) = (SIDE * steps, SIDE);
        let plane = side * side;
        let ambient = self.inputs.lighting.ambient;
        let open = self.encode(ambient.map(|value| value * value), Seen::CLEAR);
        let dark = self.unseen();
        let keep = 1.0 - self.inputs.lighting.fade;
        for [column, row] in self.tiles(square, stale) {
            #[cfg(test)]
            WRITTEN.set(WRITTEN.get() + 1);
            let tile = [self.inputs.origin[0] + column, self.inputs.origin[1] + row];
            if unseen(self.fog, tile) {
                let [column, row] = [column - from[0], row - from[1]].map(|side| side as usize);
                for (plane, y) in [0, plane]
                    .into_iter()
                    .flat_map(|plane| (0..steps).map(move |y| (plane, y)))
                {
                    let first = plane + (row * steps + y) * side + column * steps;
                    samples[first..first + steps].fill(dark);
                }
                continue;
            }
            let within = [column - from[0], row - from[1]].map(|side| side as usize);
            let shares = self.shares(tile);
            let sight = self.sight(tile);
            let own = within[1] * tiles + within[0];
            let lamps = sums.touched[own];
            let plain = !lamps && shares.is_none() && sight.is_none();
            // A tile with the same light all over is worked out once.
            let even = match sky {
                _ if !plain => None,
                None => Some([open; 2]),
                Some(sky) if !sky.even[own] => None,
                Some(sky) => {
                    let index = (within[1] * side + within[0]) * steps;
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
                let index = (within[1] * steps + y) * side + within[0] * steps + x;
                if let Some(open) = even {
                    samples[index] = open[0];
                    samples[plane + index] = open[1];
                    continue;
                }
                let at = [x, y].map(|step| step as f32 / (steps - 1) as f32);
                let share = shares.as_ref().map_or([1.0; 3], |shares| shares.at(at));
                let seen = sight.map_or(Seen::CLEAR, |sight| self.seen(sight, at));
                let local = sums.planes[0][index];
                let raised = if deep { sums.planes[1][index] } else { local };
                let light = |local: [f32; 3], keep: f32, plane: usize| {
                    let sky = sky.map_or([0.0; 3], |sky| sky.planes[from_sky[plane]][index]);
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
    fn write_edges(
        &self,
        (square, tiles): ([i64; 2], TileBits),
        sums: &mut Sums,
        sky: Option<&SkySquare>,
        samples: &mut [[u16; 4]],
    ) {
        let steps = self.inputs.lighting.steps as usize;
        let span = self.span(square);
        let side = SIDE * steps;
        let plane = side * side;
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
                let index = (row - span[0][1]) * FIELD_STEP + column - span[0][0];
                if tiles >> index & 1 == 0 {
                    continue;
                }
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
        let dark = self.unseen();
        for [column, row] in self.tiles(square, tiles) {
            let tile = [self.inputs.origin[0] + column, self.inputs.origin[1] + row];
            if unseen(self.fog, tile) {
                for (_, _, into) in edge_samples(steps) {
                    let index = own([column, row], into);
                    samples[index] = dark;
                    samples[plane + index] = dark;
                }
                continue;
            }
            let (shares, sight) = (self.shares(tile), self.sight(tile));
            for (_, from, into) in edge_samples(steps) {
                let at = from.map(|step| step as f32 / (steps - 1) as f32);
                let share = shares.as_ref().map_or([1.0; 3], |shares| shares.at(at));
                let seen = sight.map_or(Seen::CLEAR, |sight| self.seen(sight, at));
                let index = own([column, row], into);
                for (number, (sums, keep)) in sums.planes.iter().zip(keep).enumerate() {
                    let sky = sky.map_or([0.0; 3], |sky| sky.edges[number][index]);
                    let light = std::array::from_fn(|channel| {
                        let ambient = ambient[channel] * share[channel];
                        ambient * ambient + sky[channel] + sums[index][channel] * keep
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

    /// A stored sample of a tile that was never seen, which is as unseen up to its
    /// edges.
    fn unseen(&self) -> [u16; 4] {
        self.encode([0.0; 3], self.seen([[0.0; 3]; 3], [0.5; 2]))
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
                round: [0, 0, 3, 8][usize::from(self.roll(4))],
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
            let count = Reach::of(light).size.map(|side| side + 2);
            let mut storey = |_: &Storey| (0..count[0] * count[1]).map(|_| self.wall()).collect();
            let walls = stack.storeys.iter().map(&mut storey).collect();
            Mask::new(light, 4, FRONT, stack, walls)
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
    #[allow(clippy::cast_possible_truncation)]
    fn a_lamp_does_not_light_tiles_that_were_never_seen() {
        let mut dice = Dice(4);
        let light = dice.light();
        let levels = LEVELS.map(|(level, _)| level);
        let shown = Arc::new(Shown::all([-500; 2], [1_500; 2], &levels));
        let tiles = Tiles::all(&shown);
        let mut mask = dice.mask(&light, &LEVELS);
        let home = mask.stack.home;
        let middle = light.position.map(|at| at.floor() as i64);
        let index = (0..mask.reach.size[0] * mask.reach.size[1])
            .find(|index| mask.tile(*index) == middle)
            .unwrap();
        for known in [Visibility::Unseen, Visibility::Remembered] {
            let fog = FogField {
                origin: middle,
                width: 1,
                height: 1,
                tiles: vec![known],
            };
            let seeable = Seeable {
                shown: &shown,
                tiles: &tiles,
                fog: &BTreeMap::from([(mask.stack.storeys[home].level, Arc::new(fog))]),
            };
            let mut changes = Changes::new(&shown);
            mask.light(&seeable, None, &mut changes);
            let done = &mask.lit[home].as_ref().unwrap().done;
            assert_eq!(done[index], known != Visibility::Unseen);
            let others = done.iter().filter(|done| **done).count();
            assert_eq!(others - usize::from(done[index]), done.len() - 1);
        }
    }

    #[test]
    fn walls_that_change_only_touch_the_ways_past_them() {
        let mut dice = Dice(9);
        let mut kept = 0;
        for _ in 0..200 {
            let light = dice.light();
            let mut old = dice.mask(&light, &LEVELS);
            let levels = LEVELS.map(|(level, _)| level);
            let shown = Arc::new(Shown::all([-500; 2], [1_500; 2], &levels));
            let tiles = Tiles::all(&shown);
            let mut changes = Changes::new(&shown);
            let seeable = Seeable {
                shown: &shown,
                tiles: &tiles,
                fog: &BTreeMap::new(),
            };
            old.light(&seeable, None, &mut changes);
            let mut walls = old.walls.clone();
            for _ in 0..=dice.roll(3) {
                let storey = usize::from(dice.roll(4)) % walls.len();
                let tile = usize::from(dice.roll(u16::MAX)) % walls[storey].len();
                walls[storey][tile] = dice.wall();
            }
            let mut fresh = Mask::new(&light, 4, FRONT, old.stack.clone(), walls.clone());
            fresh.light(&seeable, None, &mut changes);
            for squares in &mut changes.squares {
                squares.fill(0);
            }
            let mut mask = old.clone();
            mask.light(&seeable, Some(walls), &mut changes);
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
                    let tile = mask.tile(index);
                    let square = tile.map(|side| side.div_euclid(FIELD_STEP));
                    let [x, y] = tile.map(|side| side.rem_euclid(FIELD_STEP));
                    assert!(
                        lit.is(first, stride, 4, &before.take(first, stride, 4))
                            || changes.squares[place][shown.place(square).unwrap()]
                                >> (y * FIELD_STEP + x)
                                & 1
                                == 1,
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
