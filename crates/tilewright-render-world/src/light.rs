// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Smooth light over a world: ambient light, coloured lights and the walls
//! that stop them, worked out here as a field of samples a scene carries.

// Every count here is bounded far below what an i64 or an f32 holds exactly.
#![allow(clippy::cast_possible_wrap)]

use crate::{
    Error, FogField, FogStyle, MAXIMUM_HEIGHT_FIELD_CELLS, Projection, Visibility, WorldView,
    coordinate, levels::cells_ok,
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{LIGHT_STEPS, LightField, MAXIMUM_LIGHT_SAMPLES, MAXIMUM_LIGHT_SIDE, Quad};

/// Most lights a view may have.
pub const MAXIMUM_LIGHTS: usize = 1_024;

/// Largest radius of a light, in tiles.
pub const MAXIMUM_LIGHT_RADIUS: f32 = 32.0;

/// Most samples all of a view's lights may reach together, each light
/// counting [`Lighting::steps`]² for every tile of the square around it.
///
/// Working out the shadows of that many takes from tens of milliseconds to
/// about a second, the most with wide, soft lights among many walls, so
/// lights that move should stay far below it. A view without lighting does no
/// such work, so there they are not counted.
pub const MAXIMUM_LIT_SAMPLES: u64 = 1 << 21;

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
    /// The brightest a channel gets, above 0 and at most 2. Brighter light
    /// keeps its hue.
    pub maximum: f32,
}

impl Default for Lighting {
    fn default() -> Self {
        Self {
            ambient: [1.0; 3],
            steps: 4,
            fade: 0.5,
            fade_height: 96.0,
            maximum: 1.25,
        }
    }
}

/// A light on one level. It falls off smoothly to nothing at its radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// In tiles; the middle of tile (3, 4) is (3.5, 4.5).
    pub position: [f64; 2],
    pub level: i16,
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
            radius,
            color,
            softness: 0.25,
            flicker: None,
        }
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
    /// on its sides towards the viewer.
    pub body: u8,
    /// Thin walls along its sides: towards lower y, higher x, higher y and
    /// lower x. The neighbour's wall on the same line counts too.
    pub sides: [u8; 4],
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
            && lighting.maximum > 0.0
            && lighting.maximum <= 2.0
    });
    if !lights_ok || !lighting_ok {
        return Err(Error::InvalidValue);
    }
    let lit: u64 = view
        .lights
        .values()
        .map(|light| {
            let [across, down] = Reach::of(light).size;
            (across * down) as u64 * u64::from(steps * steps)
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

/// How far from a tile's edge its light is looked up, so a point on the edge
/// belongs to its own side of a wall there.
const NUDGE: f32 = 1.0 / 256.0;

/// Points around a light's source, a radius out.
const SOURCE: [[f32; 2]; 8] = [
    [0.980_785_25, 0.195_090_32],
    [0.195_090_32, 0.980_785_25],
    [-0.195_090_32, 0.980_785_25],
    [-0.980_785_25, 0.195_090_32],
    [-0.980_785_25, -0.195_090_32],
    [-0.195_090_32, -0.980_785_25],
    [0.195_090_32, -0.980_785_25],
    [0.980_785_25, -0.195_090_32],
];

/// The four sides of a tile, as [`Wall::sides`] orders them.
const SIDES: [[i64; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];

fn solid(wall: Wall) -> bool {
    wall.body == u8::MAX
}

fn beside(tile: [i64; 2], side: usize) -> [i64; 2] {
    [tile[0] + SIDES[side][0], tile[1] + SIDES[side][1]]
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
fn lookups(
    wall: impl Fn([i64; 2]) -> Wall,
    front: &[usize],
    tile: [i64; 2],
    at: [f32; 2],
) -> impl Iterator<Item = ([i64; 2], [f32; 2])> {
    let mut found = [None; 4];
    if solid(wall(tile)) {
        let open = |side: usize| {
            let next = beside(tile, side);
            (!solid(wall(next))).then(|| {
                let at = match side {
                    0 => [at[0], 1.0],
                    1 => [0.0, at[1]],
                    2 => [at[0], 0.0],
                    _ => [1.0, at[1]],
                };
                (next, at)
            })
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
    /// The walls around it when it was worked out, a tile more on each side;
    /// empty if there are none.
    walls: Vec<Wall>,
    /// Row by row, `steps` samples a tile each way.
    values: Vec<f32>,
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

    fn new(light: &Light, steps: u32, front: &'static [usize], walls: Vec<Wall>) -> Self {
        let mut mask = Self {
            position: light.position,
            radius: light.radius,
            softness: light.softness,
            steps,
            front,
            reach: Reach::of(light),
            walls,
            values: Vec::new(),
        };
        mask.values = mask.trace();
        mask
    }

    /// Whether this is still the mask of `light`, but for the walls.
    #[allow(clippy::float_cmp)]
    fn holds(&self, light: &Light, steps: u32, front: &[usize]) -> bool {
        self.position == light.position
            && self.radius == light.radius
            && self.softness == light.softness
            && self.steps == steps
            && self.front == front
    }

    /// The wall of a tile counted from the reach's first.
    fn wall(&self, tile: [i64; 2]) -> Wall {
        let [across, down] = self.reach.size.map(|side| side as i64 + 2);
        let [x, y] = tile.map(|value| value + 1);
        if self.walls.is_empty() || x < 0 || y < 0 || x >= across || y >= down {
            return Wall::default();
        }
        usize::try_from(y * across + x).map_or_else(|_| Wall::default(), |index| self.walls[index])
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::float_cmp
    )]
    fn trace(&self) -> Vec<f32> {
        // Everything from here on is counted from the reach's first tile, so
        // it is as precise far from the origin as near it.
        let center: [f32; 2] = std::array::from_fn(|axis| {
            (self.position[axis] - self.reach.origin[axis] as f64) as f32
        });
        let home = |point: [f32; 2]| point.map(|value| value.floor() as i64);
        // A light on the edge of a solid tile hangs outside it.
        let on_edge = center.map(|value| value == value.floor());
        let lamp = [[false, false], [true, false], [false, true], [true, true]]
            .into_iter()
            .filter(|moved| [0, 1].iter().all(|axis| on_edge[*axis] || !moved[*axis]))
            .map(|moved| [0, 1].map(|axis| center[axis] - if moved[axis] { NUDGE } else { 0.0 }))
            .find(|point| !solid(self.wall(home(*point))))
            .unwrap_or(center);
        // The source keeps to its own side of anything beside it that stops
        // light, whose own body would not count for a point inside it.
        let source = SOURCE.map(|[x, y]| {
            let point = [lamp[0] + x * self.softness, lamp[1] + y * self.softness];
            let beside = home(point) != home(lamp) && self.wall(home(point)).body > 0;
            if beside || self.passes(lamp, point) < 1.0 {
                lamp
            } else {
                point
            }
        });
        let falloff = |point: [f32; 2]| {
            let [x, y] = [point[0] - center[0], point[1] - center[1]];
            let near = (1.0 - (x * x + y * y) / (self.radius * self.radius)).max(0.0);
            near * near
        };
        let [across, down] = self.reach.size;
        let steps = self.steps as usize;
        let mut values = Vec::with_capacity(across * down * steps * steps);
        let along = |index: usize| (index / steps, (index % steps) as f32 / (steps - 1) as f32);
        for row in 0..down * steps {
            let (y, down) = along(row);
            for column in 0..across * steps {
                let (x, right) = along(column);
                let tile = [x as i64, y as i64];
                let seen = |(tile, at): ([i64; 2], [f32; 2])| {
                    let corner = tile.map(|value| value as f32);
                    let light = falloff([corner[0] + at[0], corner[1] + at[1]]);
                    if light <= 0.0 || self.walls.is_empty() {
                        return light;
                    }
                    let inside = at.map(|value| value.clamp(NUDGE, 1.0 - NUDGE));
                    light * self.seen([corner[0] + inside[0], corner[1] + inside[1]], &source)
                };
                let wall = |tile| self.wall(tile);
                values.push(
                    lookups(wall, self.front, tile, [right, down])
                        .map(seen)
                        .fold(0.0, f32::max),
                );
            }
        }
        values
    }

    /// How much of the source a point sees. Points that see all or nothing
    /// of every second part of it are not looked at closer.
    #[allow(clippy::float_cmp)]
    fn seen(&self, point: [f32; 2], source: &[[f32; 2]; 8]) -> f32 {
        let half =
            |first: usize| [0, 2, 4, 6].map(|index| self.passes(point, source[first + index]));
        let even = half(0);
        if even.iter().all(|part| *part == even[0]) {
            return even[0];
        }
        (even.iter().sum::<f32>() + half(1).iter().sum::<f32>()) / 8.0
    }

    /// How much light passes from `to` to `from`. The tile `from` lies in
    /// does not count, nor does the one the light stands in.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn passes(&self, from: [f32; 2], to: [f32; 2]) -> f32 {
        let mut tile = from.map(|value| value.floor() as i64);
        let end = to.map(|value| value.floor() as i64);
        let mut left = [0, 1].map(|axis| (end[axis] - tile[axis]).abs());
        let way = [to[0] - from[0], to[1] - from[1]];
        // How far along the ray the next edge on each axis lies.
        let edge = |axis: usize, tile: i64| {
            let edge = if way[axis] > 0.0 { tile + 1 } else { tile };
            (edge as f32 - from[axis]) / way[axis]
        };
        let clear = |opacity: u8| f32::from(u8::MAX - opacity) / f32::from(u8::MAX);
        let mut light = 1.0;
        while left != [0, 0] {
            let axis =
                usize::from(left[0] == 0 || (left[1] != 0 && edge(1, tile[1]) < edge(0, tile[0])));
            let side = match (axis, way[axis] > 0.0) {
                (0, true) => 1,
                (0, false) => 3,
                (_, true) => 2,
                (_, false) => 0,
            };
            light *= clear(self.wall(tile).sides[side]);
            tile = beside(tile, side);
            left[axis] -= 1;
            let wall = self.wall(tile);
            light *= clear(wall.sides[(side + 2) % 4]);
            if left != [0, 0] {
                light *= clear(wall.body);
            }
            if light <= 0.0 {
                return 0.0;
            }
        }
        light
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

/// Everything a field was worked out from.
#[derive(Clone, Debug, PartialEq)]
struct Inputs {
    lighting: Lighting,
    front: &'static [usize],
    origin: [i64; 2],
    size: [u32; 2],
    levels: Vec<i16>,
    lights: BTreeMap<u32, Light>,
    brightness: Vec<f32>,
    walls: BTreeMap<i16, Arc<WallField>>,
    ambient: BTreeMap<i16, Arc<AmbientField>>,
    fog: BTreeMap<i16, Arc<FogField>>,
    fog_style: FogStyle,
}

/// What a world keeps of its light between frames. It only saves work: a
/// frame's light does not depend on it.
#[derive(Clone, Debug, Default)]
pub(crate) struct LightCache {
    /// By the lights' identities, ascending.
    masks: Vec<(u32, Mask)>,
    last: Option<(Inputs, Arc<LightField>)>,
}

/// Tiles by which a field grows in steps, so a moving camera changes it only
/// now and then.
const FIELD_STEP: i64 = 4;

/// While a view is emitted, its quads count tiles from the camera's, with
/// their first and last tile off by this much to stay positive, and name
/// levels by the bits of their number.
pub(crate) const TILE_OFFSET: i64 = 1 << 15;

/// Works out the light the quads show, and points them at it.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(crate) fn light_quads(
    view: &WorldView,
    camera_tile: [i64; 2],
    quads: &mut [Quad],
    cache: &mut LightCache,
) -> Result<Option<Arc<LightField>>, Error> {
    let Some(mut lighting) = view.lighting else {
        *cache = LightCache::default();
        return Ok(None);
    };
    let mut levels: Vec<i16> = Vec::new();
    let (mut first, mut end) = ([i64::MAX; 2], [i64::MIN; 2]);
    for light in quads.iter().filter_map(|quad| quad.light) {
        let level = light.level.cast_signed();
        if let Err(place) = levels.binary_search(&level) {
            levels.insert(place, level);
        }
        for axis in 0..2 {
            first[axis] = first[axis].min(i64::from(light.tiles[axis]) - TILE_OFFSET);
            end[axis] = end[axis].max(i64::from(light.tiles[axis + 2]) - TILE_OFFSET);
        }
    }
    if levels.is_empty() {
        return Ok(None);
    }
    let budget = MAXIMUM_LIGHT_SAMPLES as i64 / (2 * levels.len() as i64);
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
    for quad in &mut *quads {
        let Some(light) = &mut quad.light else {
            continue;
        };
        let level = levels
            .binary_search(&light.level.cast_signed())
            .unwrap_or(0);
        light.level = level as u16;
        for axis in 0..2 {
            let shift = camera_tile[axis] - first[axis];
            let place = |tile: u16| i64::from(tile) - TILE_OFFSET + shift;
            let start = place(light.tiles[axis]).clamp(0, span[axis] - 1);
            light.tiles[axis] = start as u16;
            light.tiles[axis + 2] =
                place(light.tiles[axis + 2]).clamp(start + 1, span[axis]) as u16;
            for at in &mut light.at {
                at[axis] = (f64::from(at[axis]) + shift as f64).clamp(-65_536.0, 65_536.0) as f32;
            }
        }
    }
    let inputs = Inputs {
        lighting,
        front: front(view.camera.projection),
        origin: first,
        size: span.map(|side| side as u32),
        levels,
        lights: view.lights.clone(),
        brightness: view
            .lights
            .iter()
            .map(|(id, light)| brightness(light, *id, view.clock_millis))
            .collect(),
        walls: view.walls.clone(),
        ambient: view.ambient.clone(),
        fog: view.fog.clone(),
        fog_style: view.fog_style,
    };
    if let Some((last, field)) = &cache.last
        && *last == inputs
    {
        return Ok(Some(Arc::clone(field)));
    }
    let field = Arc::new(field(&inputs, &mut cache.masks).map_err(Error::Scene)?);
    cache.last = Some((inputs, Arc::clone(&field)));
    Ok(Some(field))
}

/// Refreshes the masks of the lights in reach and lays out every level.
fn field(
    inputs: &Inputs,
    masks: &mut Vec<(u32, Mask)>,
) -> Result<LightField, tilewright_scene::Error> {
    let steps = inputs.lighting.steps;
    let mut kept = std::mem::take(masks).into_iter().peekable();
    for (id, light) in &inputs.lights {
        while kept.next_if(|(old, _)| old < id).is_some() {}
        let old = kept.next_if(|(old, _)| old == id).map(|(_, mask)| mask);
        let Reach { origin, size } = Reach::of(light);
        let in_view = [0, 1].into_iter().all(|axis| {
            origin[axis] < inputs.origin[axis] + i64::from(inputs.size[axis])
                && origin[axis] + size[axis] as i64 > inputs.origin[axis]
        });
        if !in_view || inputs.levels.binary_search(&light.level).is_err() {
            // It may come back into view as it was.
            masks.extend(
                old.filter(|mask| mask.holds(light, steps, inputs.front))
                    .map(|mask| (*id, mask)),
            );
            continue;
        }
        let walls = Mask::walls(light, inputs.walls.get(&light.level).map(Arc::as_ref));
        let mask = match old {
            Some(mask) if mask.holds(light, steps, inputs.front) && mask.walls == walls => mask,
            _ => Mask::new(light, steps, inputs.front, walls),
        };
        masks.push((*id, mask));
    }
    let [width, height] = inputs.size.map(|side| side as usize * steps as usize);
    let mut samples = Vec::with_capacity(width * height * 2 * inputs.levels.len());
    for level in &inputs.levels {
        Plane::new(inputs, *level, masks).append(&mut samples);
    }
    LightField::new(
        inputs.size[0],
        inputs.size[1],
        u32::try_from(inputs.levels.len()).unwrap_or(u32::MAX),
        steps,
        samples,
    )
}

/// One level's light while it is put together.
struct Plane<'a> {
    inputs: &'a Inputs,
    walls: Option<&'a WallField>,
    ambient: Option<&'a AmbientField>,
    fog: Option<&'a FogField>,
    /// The sum of the lights at each sample, as light adds up.
    local: Vec<[f32; 3]>,
    /// The tiles any light reaches.
    touched: Vec<bool>,
}

impl<'a> Plane<'a> {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn new(inputs: &'a Inputs, level: i16, masks: &[(u32, Mask)]) -> Self {
        let steps = inputs.lighting.steps as usize;
        let [across, down] = inputs.size.map(|side| side as usize);
        let width = across * steps;
        let mut local = vec![[0.0_f32; 3]; width * down * steps];
        let mut touched = vec![false; across * down];
        for ((id, light), brightness) in inputs.lights.iter().zip(&inputs.brightness) {
            if light.level != level {
                continue;
            }
            let Ok(index) = masks.binary_search_by_key(id, |(id, _)| *id) else {
                continue;
            };
            let mask = &masks[index].1;
            let color = light.color.map(|value| value * value * brightness);
            // The tiles both have, counted from the plane's first and from
            // the mask's.
            let shift = [0, 1].map(|axis| mask.reach.origin[axis] - inputs.origin[axis]);
            let span = |axis: usize, side: usize| {
                let start = shift[axis].clamp(0, side as i64);
                let end = (shift[axis] + mask.reach.size[axis] as i64).clamp(start, side as i64);
                (
                    start as usize,
                    end as usize,
                    (start - shift[axis]).max(0) as usize,
                )
            };
            let (left, right, mask_left) = span(0, across);
            let (top, bottom, mask_top) = span(1, down);
            if left == right || top == bottom {
                continue;
            }
            for row in top..bottom {
                touched[row * across + left..row * across + right].fill(true);
            }
            let stride = mask.reach.size[0] * steps;
            for row in 0..(bottom - top) * steps {
                let from = (mask_top * steps + row) * stride + mask_left * steps;
                let into = (top * steps + row) * width + left * steps;
                let count = (right - left) * steps;
                for (sum, value) in local[into..into + count]
                    .iter_mut()
                    .zip(&mask.values[from..from + count])
                {
                    for (sum, color) in sum.iter_mut().zip(color) {
                        *sum += value * color;
                    }
                }
            }
        }
        Self {
            inputs,
            walls: inputs.walls.get(&level).map(Arc::as_ref),
            ambient: inputs.ambient.get(&level).map(Arc::as_ref),
            fog: inputs.fog.get(&level).map(Arc::as_ref),
            local,
            touched,
        }
    }

    /// Adds the ground plane and then the raised one to `samples`.
    #[allow(clippy::cast_precision_loss)]
    fn append(&self, samples: &mut Vec<[u16; 4]>) {
        let steps = self.inputs.lighting.steps as usize;
        let [across, down] = self.inputs.size.map(|side| side as usize);
        let width = across * steps;
        let first = samples.len();
        let plane = width * down * steps;
        samples.resize(first + 2 * plane, [0; 4]);
        let ambient = self.inputs.lighting.ambient;
        let open = self.encode(ambient.map(|value| value * value), Seen::CLEAR);
        let keep = 1.0 - self.inputs.lighting.fade;
        for row in 0..down {
            for column in 0..across {
                let tile = [
                    self.inputs.origin[0] + column as i64,
                    self.inputs.origin[1] + row as i64,
                ];
                let shares = self.shares(tile);
                let sight = self.sight(tile);
                let plain =
                    !self.touched[row * across + column] && shares.is_none() && sight.is_none();
                for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                    let index = (row * steps + y) * width + column * steps + x;
                    if plain {
                        samples[first + index] = open;
                        samples[first + plane + index] = open;
                        continue;
                    }
                    let at = [x, y].map(|step| step as f32 / (steps - 1) as f32);
                    let share = shares
                        .as_ref()
                        .map_or([1.0; 3], |shares| self.share(tile, shares, at));
                    let seen = sight.map_or(Seen::CLEAR, |sight| self.seen(sight, at));
                    let local = self.local[index];
                    let light = |keep: f32| {
                        std::array::from_fn(|channel| {
                            let ambient = ambient[channel] * share[channel];
                            ambient * ambient + local[channel] * keep
                        })
                    };
                    samples[first + index] = self.encode(light(1.0), seen);
                    samples[first + plane + index] = self.encode(light(keep), seen);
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
        let store = |value: f32| (value * LIGHT_STEPS).round() as u16;
        let [red, green, blue] =
            std::array::from_fn(|channel| store(shown[channel] * scale * seen.tint[channel]));
        [red, green, blue, store(seen.grayscale)]
    }

    fn wall(&self, tile: [i64; 2]) -> Wall {
        self.walls
            .map_or_else(Wall::default, |walls| walls.get(tile))
    }

    /// The shares of ambient light at a tile's corners, clockwise from its x
    /// and y, or `None` if all of it reaches the tile and those around it.
    fn shares(&self, tile: [i64; 2]) -> Option<[[f32; 3]; 4]> {
        let field = self.ambient?;
        let full = (-1..=1)
            .all(|y| (-1..=1).all(|x| field.get([tile[0] + x, tile[1] + y]) == [u8::MAX; 3]));
        (!full).then(|| self.corner_shares(field, tile))
    }

    /// Each corner's mean over the tiles around it that open onto the tile,
    /// so tiles that open onto each other agree there.
    fn corner_shares(&self, field: &AmbientField, tile: [i64; 2]) -> [[f32; 3]; 4] {
        let opens = |from: [i64; 2], side: usize| {
            let next = beside(from, side);
            let (wall, across) = (self.wall(from), self.wall(next));
            wall.sides[side] < u8::MAX && across.sides[(side + 2) % 4] < u8::MAX && !solid(across)
        };
        // Around each corner, the sides to cross to go round it one way.
        [[0, 3, 2, 1], [1, 0, 3, 2], [2, 1, 0, 3], [3, 2, 1, 0]].map(|round| {
            let mut ring = [tile; 4];
            for step in 0..3 {
                ring[step + 1] = beside(ring[step], round[step]);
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
                for (sum, share) in sum.iter_mut().zip(field.get(*tile)) {
                    *sum += f32::from(share) / f32::from(u8::MAX);
                }
                count += 1.0;
            }
            sum.map(|sum| sum / count)
        })
    }

    /// The share of ambient light at a point of a tile.
    fn share(&self, tile: [i64; 2], corners: &[[f32; 3]; 4], at: [f32; 2]) -> [f32; 3] {
        let blend = |corners: &[[f32; 3]; 4], at: [f32; 2]| {
            std::array::from_fn(|channel| {
                let [a, b, c, d] = corners.map(|corner| corner[channel]);
                let (top, bottom) = (a + (b - a) * at[0], d + (c - d) * at[0]);
                top + (bottom - top) * at[1]
            })
        };
        if !solid(self.wall(tile)) {
            return blend(corners, at);
        }
        let Some(field) = self.ambient else {
            return [1.0; 3];
        };
        let mut brightest = None;
        for (tile, at) in lookups(|tile| self.wall(tile), self.inputs.front, tile, at) {
            let share = blend(&self.corner_shares(field, tile), at);
            let last = brightest.unwrap_or(share);
            brightest = Some(std::array::from_fn(|channel| {
                f32::max(last[channel], share[channel])
            }));
        }
        // Rock with rock all around it shows its own.
        brightest.unwrap_or_else(|| {
            field
                .get(tile)
                .map(|share| f32::from(share) / f32::from(u8::MAX))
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
