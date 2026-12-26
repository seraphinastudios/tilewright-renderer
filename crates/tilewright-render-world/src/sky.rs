// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Light from the sky: suns and moons whose light comes down past walls and
//! floors, and the glow of the open sky itself.

// Every count here is bounded far below what an i64 or an f32 holds exactly.
#![allow(clippy::cast_possible_wrap, clippy::cast_precision_loss)]

use crate::{
    Projection, Shadow, Wall, WallField, WorldObject,
    light::{NUDGE, SOURCE, Shown, beside, edge_samples, lookups},
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

/// Most suns and moons a sky may have.
pub const MAXIMUM_SKY_LIGHTS: usize = 4;

/// The sky over a view, which lights everything it can reach. It counts with
/// [`Lighting`](crate::Lighting), whose `tile_height` must be set.
///
/// The levels decide what is under the open sky: light comes down only where
/// no floor of a level above stops it. To cover tiles for which there is no
/// level above to draw, add a level that has nothing but floors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky {
    /// The light of the whole sky on open ground, each channel from 0 to 2:
    /// daylight in the shade, or starlight. A place gets as much of it as it
    /// sees of the sky.
    pub open: [f32; 3],
    pub lights: [Option<SkyLight>; MAXIMUM_SKY_LIGHTS],
    /// How high walls stand on the highest level, in art pixels. On every
    /// other level they reach the next one.
    pub wall_height: f32,
}

impl Default for Sky {
    /// A dark sky.
    fn default() -> Self {
        Self {
            open: [0.0; 3],
            lights: [None; MAXIMUM_SKY_LIGHTS],
            wall_height: 64.0,
        }
    }
}

/// A sun or a moon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyLight {
    /// Where it stands: along tile x, tile y and up, all in tiles, of any
    /// length but 0. At or below the horizon it lights nothing.
    pub toward: [f32; 3],
    /// Where it stands next. While `blend` is 0, a
    /// [`RetainedWorld`](crate::RetainedWorld) works its shadows out ahead,
    /// some of them in each of 120 frames, so moving on after that costs no
    /// long frame.
    pub next: Option<[f32; 3]>,
    /// How much of its light already comes from `next`, from 0 to 1.
    pub blend: f32,
    /// Its light where nothing stops it, each channel from 0 to 4.
    pub color: [f32; 3],
    /// How soft the edges of its shadows are, from 0 to 1: how far they
    /// spread to each side, in tiles, for each tile the light has passed. The
    /// shadows of objects spread by 2 tiles at most.
    pub softness: f32,
}

impl SkyLight {
    /// A light that stays where it is.
    #[must_use]
    pub const fn new(toward: [f32; 3], color: [f32; 3]) -> Self {
        Self {
            toward,
            next: None,
            blend: 0.0,
            color,
            softness: 0.05,
        }
    }

    /// Where its light comes from now, and how much from each place.
    fn places(&self) -> [Option<(Way, f32)>; 2] {
        let next = self.next.map(|next| (next, self.blend));
        let blend = next.map_or(0.0, |(_, blend)| blend);
        [Some((self.toward, 1.0 - blend)), next].map(|place| {
            let (toward, share) = place.filter(|(_, share)| *share > 0.0)?;
            Some((Way::new(toward, self.softness)?, share))
        })
    }

    /// Where its light will come from, if none does yet.
    fn ahead(&self) -> Option<Way> {
        self.next
            .filter(|_| self.blend <= 0.0)
            .and_then(|next| Way::new(next, self.softness))
    }
}

impl Sky {
    /// The ways its lights come from, and the light down each as light adds
    /// up.
    fn shares(&self) -> impl Iterator<Item = (Way, [f32; 3])> {
        self.lights.iter().flatten().flat_map(|light| {
            let places = light.places().into_iter().flatten();
            places.map(|(way, share)| (way, light.color.map(|value| value * value * share)))
        })
    }
}

pub(crate) fn sky_ok(sky: &Sky) -> bool {
    let place = |toward: [f32; 3]| {
        toward.iter().all(|value| value.abs() <= 1e6) && toward.iter().any(|value| *value != 0.0)
    };
    sky.open.iter().all(|value| (0.0..=2.0).contains(value))
        && (0.0..=crate::MAXIMUM_LIGHT_HEIGHT).contains(&sky.wall_height)
        && sky.lights.iter().flatten().all(|light| {
            place(light.toward)
                && light.next.is_none_or(place)
                && (0.0..=1.0).contains(&light.blend)
                && (0.0..=1.0).contains(&light.softness)
                && light.color.iter().all(|value| (0.0..=4.0).contains(value))
        })
}

/// A way to a light in the sky, a tile long.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Way {
    toward: [f32; 3],
    softness: f32,
}

/// The least a way climbs, so none runs level for ever.
const LEAST_CLIMB: f32 = 1.0 / 64.0;

/// Tiles a way is followed to each side. What stands farther off stops
/// nothing.
const REACH: f32 = 32.0;

/// Tiles an object's shadow falls to each side.
const SHADOW_REACH: f32 = 16.0;

/// Most tiles by which the edge of an object's shadow is spread.
const SHADOW_BLUR: f32 = 2.0;

/// Most tiles that the shadows of all of a view's objects may cover, each
/// counted as long as any can get: about 10,000 slim objects. It bounds the
/// work of a frame in which they move. A view without a sky, or without
/// lighting, does no such work, so there they are not counted.
pub const MAXIMUM_SHADOW_TILES: u64 = 1 << 20;

fn unit([x, y, up]: [f32; 3]) -> [f32; 3] {
    let length = (x * x + y * y + up * up).sqrt();
    [x / length, y / length, up / length]
}

impl Way {
    fn new(toward: [f32; 3], softness: f32) -> Option<Self> {
        // The largest part first, so no square is lost.
        let largest = toward
            .iter()
            .fold(0.0_f32, |most, value| most.max(value.abs()));
        let toward = unit(toward.map(|value| value / largest));
        (toward[2] > 0.0).then_some(Self { toward, softness })
    }

    /// How much of the light is in front of a face towards higher tile x (0)
    /// or y (1).
    fn in_front(&self, axis: usize) -> f32 {
        let ahead = self.toward[axis];
        if self.softness > 0.0 {
            (ahead / (2.0 * self.softness) + 0.5).clamp(0.0, 1.0)
        } else {
            f32::from(u8::from(ahead > 0.0))
        }
    }

    /// Ways to points around the light's rim.
    fn rim(&self) -> [[f32; 3]; 8] {
        let [x, y, up] = self.toward;
        let level = (x * x + y * y).sqrt();
        let across = if level > 0.0 {
            [-y / level, x / level, 0.0]
        } else {
            [1.0, 0.0, 0.0]
        };
        let over = [
            -up * across[1],
            up * across[0],
            x * across[1] - y * across[0],
        ];
        SOURCE.map(|[right, above]| {
            let point: [f32; 3] = std::array::from_fn(|axis| {
                self.toward[axis] + self.softness * (right * across[axis] + above * over[axis])
            });
            climbing(point)
        })
    }
}

fn climbing([x, y, up]: [f32; 3]) -> [f32; 3] {
    [x, y, up.max(LEAST_CLIMB)]
}

/// Ways that stand for the whole sky, and how much of its light each brings
/// to level ground: straight up, six halfway and six low.
fn dome() -> [([f32; 3], f32); 13] {
    const HALF_ROOT_3: f32 = 0.866_025_4;
    let around = [
        [1.0, 0.0],
        [0.5, HALF_ROOT_3],
        [-0.5, HALF_ROOT_3],
        [-1.0, 0.0],
        [-0.5, -HALF_ROOT_3],
        [0.5, -HALF_ROOT_3],
    ];
    std::array::from_fn(|index| match index {
        0 => ([0.0, 0.0, 1.0], 0.18),
        1..=6 => {
            let [x, y] = around[index - 1];
            ([x * 0.67, y * 0.67, 0.74], 0.49 / 6.0)
        }
        // Turned a little, so no way runs along a row of tiles.
        _ => {
            let [x, y] = around[index - 7];
            let (x, y) = (0.96 * x - 0.28 * y, 0.28 * x + 0.96 * y);
            ([x * 0.92, y * 0.92, 0.39], 0.33 / 6.0)
        }
    })
}

/// A level as the sky's light meets it, in tiles above level 0.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Floor {
    level: i16,
    /// Where it lies, and where its walls end.
    bottom: f32,
    top: f32,
    /// Where the light on its ground and high above it is looked up.
    planes: [f32; 2],
}

/// How far above its ground the sky's light on a level is looked up.
const LIFT: f32 = 1.0 / 16.0;

/// What shadows depend on, but for the walls.
#[derive(Clone, Debug, PartialEq)]
struct Space {
    floors: Vec<Floor>,
    front: &'static [usize],
    /// Points along a tile's side at which direct light is looked up.
    points: usize,
}

impl Space {
    #[allow(clippy::cast_possible_truncation)]
    fn new(inputs: &SkyInputs) -> Self {
        let tile = f64::from(inputs.tile_height);
        let height = |elevation: f64| (elevation / tile) as f32;
        let raise = inputs.fade_height / inputs.tile_height;
        let floors = (0..inputs.storeys.len()).map(|index| {
            let (level, elevation) = inputs.storeys[index];
            let bottom = height(elevation);
            let next = inputs.storeys.get(index + 1);
            let top = next.map_or(
                bottom + inputs.sky.wall_height / inputs.tile_height,
                |next| height(next.1),
            );
            let room = next.map_or(f32::INFINITY, |_| top - bottom);
            let low = LIFT.min(room / 2.0);
            Floor {
                level,
                bottom,
                top,
                planes: [bottom + low, bottom + raise.max(low).min(room - low)],
            }
        });
        // Over all levels of the view, not just those that show, so that this
        // does not change while the camera moves.
        let samples = [inputs.storeys.len(), 2, inputs.steps, inputs.steps]
            .into_iter()
            .fold(inputs.view_tiles, usize::saturating_mul);
        Self {
            floors: floors.collect(),
            front: inputs.front,
            points: if samples > MOST_FINE_SAMPLES {
                2
            } else {
                inputs.steps
            },
        }
    }

    /// Whether light is worked out at the same points of the same tiles.
    fn alike(&self, other: &Self) -> bool {
        self.points == other.points && self.front == other.front
    }

    fn floor(&self, level: i16) -> Option<Floor> {
        let floor = self
            .floors
            .binary_search_by_key(&level, |floor| floor.level);
        floor.ok().map(|floor| self.floors[floor])
    }

    /// The heights at which light on a floor is looked up: on its ground, high
    /// above it, and on top of rock and walls.
    fn heights(&self, floor: usize) -> [f32; 3] {
        let Floor { top, planes, .. } = self.floors[floor];
        [planes[0], planes[1], top]
    }

    /// Where light on a floor may pass that floor and those above it on its
    /// ways.
    #[allow(clippy::cast_possible_truncation)]
    fn corridors(&self, floor: usize, ways: &[(usize, [f32; 3])]) -> Vec<Corridor> {
        let heights = self.heights(floor);
        // The tiles passed between two heights, from that of a point at another.
        let passed = |height: f32, ends: [f32; 2], toward: [f32; 3]| {
            let along = ends.map(|end| (end - height).max(0.0) / toward[2]);
            // Points keep a nudge away from the edges of their tile, which is
            // far more than rays are off by.
            let far = [0, 1].map(|axis| {
                let ends =
                    along.map(|along| (along * toward[axis]).clamp(-REACH - 1.0, REACH + 1.0));
                let first = ends[0].min(ends[1]) + NUDGE / 2.0;
                let last = ends[0].max(ends[1]) + 1.0 - NUDGE / 2.0;
                [first, last].map(|end| end.floor() as i64)
            });
            [0, 1].map(|end| [far[0][end], far[1][end]])
        };
        let corridor = |above: usize, (way, toward): (usize, [f32; 3])| {
            let Floor { bottom, top, .. } = self.floors[above];
            Corridor {
                way,
                floor: above,
                tiles: heights.map(|height| {
                    let start = if above == floor { height } else { bottom };
                    passed(height, [start, top], toward)
                }),
            }
        };
        let floors = floor..self.floors.len();
        floors
            .flat_map(|above| ways.iter().map(move |way| (above, *way)))
            .map(|(above, way)| corridor(above, way))
            .collect()
    }
}

/// Samples in view up to which shadows are worked out at every one of them. Past
/// that, they are at the corners of tiles and blend in between.
const MOST_FINE_SAMPLES: usize = 1 << 21;

/// How much light comes down a way, by its place in a list, to one point.
type Passes<'a> = dyn Fn(usize) -> f32 + 'a;

/// The first and the last tile of a rectangle.
pub(crate) type Area = [[i64; 2]; 2];

fn moved(area: Area, by: [i64; 2]) -> Area {
    area.map(|corner| [corner[0] + by[0], corner[1] + by[1]])
}

/// Marked tiles of a rectangle, counted so that finding out whether an area has
/// any takes the same time whatever its size.
pub(crate) struct Marks {
    first: [i64; 2],
    size: [usize; 2],
    /// How many are above and to the left of each corner of a tile.
    sums: Vec<u32>,
}

impl Marks {
    pub fn new([first, last]: Area, marked: impl Fn([i64; 2]) -> bool) -> Self {
        let size =
            [0, 1].map(|axis| usize::try_from(last[axis] - first[axis] + 1).unwrap_or_default());
        let size = if size.contains(&0) { [0; 2] } else { size };
        let stride = size[0] + 1;
        let mut sums = vec![0; stride * (size[1] + 1)];
        for y in 0..size[1] {
            let mut row = 0;
            for x in 0..size[0] {
                row += u32::from(marked([first[0] + x as i64, first[1] + y as i64]));
                sums[(y + 1) * stride + x + 1] = sums[y * stride + x + 1] + row;
            }
        }
        Self { first, size, sums }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn count(&self, [from, to]: Area) -> u32 {
        let start = [0, 1].map(|axis| (from[axis] - self.first[axis]).max(0));
        let end = [0, 1].map(|axis| (to[axis] - self.first[axis] + 1).min(self.size[axis] as i64));
        if start[0] >= end[0] || start[1] >= end[1] {
            return 0;
        }
        let sum = |x: i64, y: i64| self.sums[y as usize * (self.size[0] + 1) + x as usize];
        sum(end[0], end[1]) + sum(start[0], start[1])
            - sum(start[0], end[1])
            - sum(end[0], start[1])
    }

    pub fn any(&self, area: Area) -> bool {
        self.count(area) > 0
    }
}

/// The tiles of a field within an area.
fn part(field: &WallField, [from, to]: Area) -> Area {
    let end = [field.width, field.height];
    [
        [0, 1].map(|axis| from[axis].max(field.origin[axis])),
        [0, 1].map(|axis| to[axis].min(field.origin[axis] + i64::from(end[axis]) - 1)),
    ]
}

/// Where light on a level may pass one floor on a way to a light: the tiles
/// from that of the point it starts from, for each of [`Space::heights`].
struct Corridor {
    way: usize,
    floor: usize,
    tiles: [Area; 3],
}

/// The floors that may stop some light, as bits from the one it starts on.
type Need = u128;

/// The walls of a space, by its floors.
struct Walls<'a> {
    space: &'a Space,
    fields: Vec<Option<&'a WallField>>,
    /// How many floors there are up to the last one with any walls.
    used: usize,
    /// The tiles that light on the chunks in view may pass.
    area: Area,
    /// Per floor, once asked for, the tiles within that with a body or sides,
    /// and those with anything that stops light.
    marks: Vec<OnceCell<[Marks; 2]>>,
}

impl<'a> Walls<'a> {
    fn new(space: &'a Space, walls: &'a BTreeMap<i16, Arc<WallField>>, area: Area) -> Self {
        let fields: Vec<_> = space
            .floors
            .iter()
            .map(|floor| walls.get(&floor.level).map(Arc::as_ref))
            .collect();
        let used = fields
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |last| last + 1);
        Self {
            space,
            marks: fields.iter().map(|_| OnceCell::new()).collect(),
            fields,
            used,
            area,
        }
    }

    /// The marked tiles of a floor, if it has walls; see [`Self::marks`].
    fn marks(&self, floor: usize) -> Option<&[Marks; 2]> {
        let field = self.fields[floor]?;
        Some(self.marks[floor].get_or_init(|| {
            let stands = |tile| {
                let wall = field.get(tile);
                wall.body > 0 || wall.sides != [0; 4]
            };
            let tiles = part(field, self.area);
            [
                Marks::new(tiles, stands),
                Marks::new(tiles, |tile| field.get(tile) != Wall::default()),
            ]
        }))
    }

    /// Whether anything in an area of a floor stops light; if it starts there,
    /// what it stands on does not count.
    fn any(&self, floor: usize, starts: bool, area: Area) -> bool {
        self.marks(floor)
            .is_some_and(|marks| marks[usize::from(!starts)].any(area))
    }

    /// The floors that may stop light on its ways to a point of a tile.
    fn needs(&self, floor: usize, corridors: &[Corridor], tile: [i64; 2], height: usize) -> Needs {
        let mut needs = [0; MOST_WAYS];
        for corridor in corridors {
            let area = moved(corridor.tiles[height], tile);
            if self.any(corridor.floor, corridor.floor == floor, area) {
                needs[corridor.way] |= 1 << (corridor.floor - floor);
            }
        }
        needs
    }

    fn get(&self, floor: usize, tile: [i64; 2]) -> Wall {
        self.fields[floor].map_or_else(Wall::default, |field| field.get(tile))
    }

    /// How much light comes down a way to a point of a tile, at a height
    /// over a floor. The body of the point's own tile does not count there.
    /// Only the floors in `need` may stop any.
    #[inline(never)]
    fn passes(
        &self,
        mut floor: usize,
        mut tile: [i64; 2],
        at: [f32; 2],
        height: f32,
        toward: [f32; 3],
        mut need: Need,
    ) -> f32 {
        if need == 0 {
            return 1.0;
        }
        // Most tiles stop nothing or everything.
        let past = |light: f32, opacity: u8| match opacity {
            0 => light,
            u8::MAX => 0.0,
            _ => light * (f32::from(u8::MAX - opacity) / f32::from(u8::MAX)),
        };
        let ahead = [0, 1].map(|axis| toward[axis] > 0.0);
        let mut next: [f32; 2] = std::array::from_fn(|axis| {
            if toward[axis] > 0.0 {
                (1.0 - at[axis]) / toward[axis]
            } else if toward[axis] < 0.0 {
                -at[axis] / toward[axis]
            } else {
                f32::INFINITY
            }
        });
        let level = toward[0].abs().max(toward[1].abs());
        let end = if level > 0.0 {
            REACH / level
        } else {
            f32::INFINITY
        };
        let mut light = 1.0;
        let mut wall = self.get(floor, tile);
        while floor < self.used {
            let axis = usize::from(next[1] < next[0]);
            let up = (self.space.floors[floor].top - height) / toward[2];
            if next[axis] < up {
                if next[axis] > end {
                    break;
                }
                let side = match (axis, ahead[axis]) {
                    (0, true) => 1,
                    (0, false) => 3,
                    (_, true) => 2,
                    (_, false) => 0,
                };
                tile = beside(tile, side);
                next[axis] += 1.0 / toward[axis].abs();
                if need & 1 == 0 {
                    continue;
                }
                light = past(light, wall.sides[side]);
                wall = self.get(floor, tile);
                light = past(light, wall.sides[(side + 2) % 4]);
            } else {
                floor += 1;
                need >>= 1;
                if need == 0 {
                    break;
                }
                if need & 1 == 0 {
                    continue;
                }
                wall = self.get(floor, tile);
                light = past(light, wall.floor);
            }
            light = past(light, wall.body);
            if light <= 0.0 {
                return 0.0;
            }
        }
        light
    }

    /// The tiles, from a chunk's first, past which walls stop none of the
    /// light that comes down these ways to a floor.
    #[allow(clippy::cast_possible_truncation)]
    fn around(&self, floor: usize, ways: &[[f32; 3]]) -> [[i64; 2]; 2] {
        let mut around = [[-2, -2], [CHUNK + 1, CHUNK + 1]];
        let Some(last) = self.used.checked_sub(1).filter(|last| *last >= floor) else {
            return around;
        };
        let climb = (self.space.floors[last].top - self.space.floors[floor].bottom).max(0.0);
        for way in ways {
            for axis in 0..2 {
                let far = (climb * way[axis] / way[2]).clamp(-REACH, REACH);
                around[0][axis] = around[0][axis].min(far.floor() as i64 - 2);
                around[1][axis] = around[1][axis].max(far.ceil() as i64 + CHUNK + 1);
            }
        }
        around
    }

    /// The share of light that a floor right over the top of a storey stops,
    /// whichever level it belongs to. More than one may begin at that height.
    fn covered(&self, floor: usize, tile: [i64; 2]) -> f32 {
        let top = self.space.floors[floor].top;
        let opacity = (floor + 1..self.fields.len())
            .take_while(|above| self.space.floors[*above].bottom <= top)
            .map(|above| self.get(above, tile).floor)
            .max();
        f32::from(opacity.unwrap_or(0)) / f32::from(u8::MAX)
    }

    /// Whether any walls are near enough to a chunk to matter to these ways.
    fn walled(&self, floor: usize, around: Area, first: [i64; 2]) -> bool {
        (floor..self.used).any(|above| self.any(above, false, moved(around, first)))
    }

    /// Works out the light on the tiles of a chunk that are stale: on its
    /// ground, high above it and, if asked for, on top of its walls, row by row,
    /// `points` a tile each way.
    #[allow(clippy::cast_sign_loss)]
    fn trace(
        &self,
        key: ChunkKey,
        points: usize,
        (floor, ways, corridors): (usize, &[[f32; 3]], &[Corridor]),
        light: &dyn Fn(&Passes<'_>) -> f32,
        kept: &mut Kept,
    ) {
        let first = [key.1 * CHUNK, key.2 * CHUNK];
        let heights = self.space.heights(floor);
        let side = CHUNK_SIDE * points;
        if let [all] = kept.values[..] {
            kept.values = vec![all; kept.planes * side * side];
        }
        let step = |index: usize| index as f32 / (points - 1) as f32;
        let mut changed = false;
        for index in 0..kept.stale.len() {
            if !std::mem::take(&mut kept.stale[index]) {
                continue;
            }
            #[cfg(test)]
            TRACED.set(TRACED.get() + 1);
            let [column, row] = [index % CHUNK_SIDE, index / CHUNK_SIDE];
            let tile = [first[0] + column as i64, first[1] + row as i64];
            let covered = if kept.planes > 2 {
                self.covered(floor, tile)
            } else {
                0.0
            };
            // A solid tile looks at those beside it and at its own top.
            let mut known: Vec<([i64; 2], usize, Needs)> = Vec::new();
            let mut seen = |tile: [i64; 2], at: [f32; 2], height: usize| {
                let is = |known: &&([i64; 2], usize, Needs)| (known.0, known.1) == (tile, height);
                let needs = if let Some(known) = known.iter().find(is) {
                    known.2
                } else {
                    let needs = self.needs(floor, corridors, tile, height);
                    known.push((tile, height, needs));
                    needs
                };
                let at = at.map(|value| value.clamp(NUDGE, 1.0 - NUDGE));
                light(&|way| self.passes(floor, tile, at, heights[height], ways[way], needs[way]))
            };
            for (plane, y, x) in (0..kept.planes).flat_map(|plane| {
                (0..points).flat_map(move |y| (0..points).map(move |x| (plane, y, x)))
            }) {
                let at = [step(x), step(y)];
                let wall = |tile| self.get(floor, tile);
                let brightest = lookups(wall, self.space.front, tile, at)
                    .filter(|_| plane < 2)
                    .map(|(tile, at)| seen(tile, at, plane))
                    .reduce(f32::max);
                // Walls and rock with rock all around it show their top.
                let mut value = brightest.unwrap_or_else(|| seen(tile, at, 2));
                let place = (plane * side + row * points + y) * side + column * points + x;
                // Right below a floor it is dark, however much light comes in from
                // the side. A top there gets the light on the ground, or as much
                // of the way to it as the floor stops.
                if plane == 2 && covered > 0.0 {
                    let ground = kept.values[place - 2 * side * side];
                    value += (ground - value).max(0.0) * covered;
                }
                let before = std::mem::replace(&mut kept.values[place], value);
                changed |= before.to_bits() != value.to_bits();
            }
        }
        kept.changed |= changed;
        let same = kept.values[0].to_bits();
        if kept.values.iter().all(|value| value.to_bits() == same) {
            kept.values.truncate(1);
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Tiles whose light was worked out of one light, for tests.
    pub(crate) static TRACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Tiles along a side of the squares in which shadows are kept.
pub(crate) const CHUNK: i64 = 4;
const CHUNK_SIDE: usize = 4;

/// A chunk's level, and its place in chunks.
pub(crate) type ChunkKey = (i16, i64, i64);

/// Most ways light takes to a point: those of [`dome`].
const MOST_WAYS: usize = 13;

type Needs = [Need; MOST_WAYS];

/// The light on a chunk. One value stands for all of its values.
#[derive(Clone, Debug)]
struct Kept {
    values: Vec<f32>,
    /// How many of [`Space::heights`] they are for: the last only once the top
    /// of a wall showed there.
    planes: usize,
    /// Whether any walls are around it; without them it is not worked out.
    walled: bool,
    /// Its tiles whose light has to be worked out, row by row.
    stale: [bool; CHUNK_SIDE * CHUNK_SIDE],
    /// Whether its values are others than when they were last looked at.
    changed: bool,
}

impl Kept {
    fn new(walled: bool) -> Self {
        Self {
            values: vec![1.0],
            planes: 2,
            walled,
            stale: [walled; CHUNK_SIDE * CHUNK_SIDE],
            changed: true,
        }
    }

    /// Has it hold the light on top of walls too.
    fn top(&mut self) {
        if self.planes < 3 {
            *self = Self {
                planes: 3,
                ..Self::new(self.walled)
            };
        }
    }

    fn done(&self) -> bool {
        self.stale == [false; CHUNK_SIDE * CHUNK_SIDE]
    }
}

/// What is worked out of one light, by chunk.
#[derive(Clone, Debug, Default)]
struct Chunks {
    /// None for the open sky.
    way: Option<Way>,
    kept: BTreeMap<ChunkKey, Kept>,
}

/// What a light needs to work out chunks of one floor.
struct Tracing<'a> {
    walls: &'a Walls<'a>,
    floor: usize,
    way: Option<Way>,
    ways: Vec<[f32; 3]>,
    around: Area,
    corridors: OnceCell<Vec<Corridor>>,
}

impl<'a> Tracing<'a> {
    /// Nothing for a level the view does not have.
    fn new(walls: &'a Walls<'a>, chunks: &Chunks, level: i16) -> Option<Self> {
        let floors = &walls.space.floors;
        let floor = floors.binary_search_by_key(&level, |floor| floor.level);
        let floor = floor.ok()?;
        let ways = chunks.ways();
        Some(Self {
            walls,
            floor,
            way: chunks.way,
            around: walls.around(floor, &ways),
            ways,
            corridors: OnceCell::new(),
        })
    }

    fn walled(&self, (_, x, y): ChunkKey) -> bool {
        let first = [x * CHUNK, y * CHUNK];
        self.walls.walled(self.floor, self.around, first)
    }

    fn corridors(&self) -> &[Corridor] {
        self.corridors.get_or_init(|| {
            self.walls
                .space
                .corridors(self.floor, &looked(self.way, &self.ways))
        })
    }

    /// Works out what of a chunk is stale.
    fn trace(&self, key: ChunkKey, kept: &mut Kept) {
        if kept.done() {
            return;
        }
        let tracing = (self.floor, self.ways.as_slice(), self.corridors());
        let mut trace = |points, light: &dyn Fn(&Passes<'_>) -> f32| {
            self.walls.trace(key, points, tracing, light, kept);
        };
        let Some(way) = self.way else {
            let shares = dome().map(|(_, share)| share);
            return trace(2, &|passes| {
                let ways = shares.iter().enumerate();
                ways.map(|(way, share)| passes(way) * share).sum()
            });
        };
        let points = self.walls.space.points;
        if way.softness <= 0.0 {
            return trace(points, &|passes| passes(8));
        }
        trace(points, &|passes| {
            let half = |first: usize| [0, 2, 4, 6].map(|index| passes(first + index));
            let even = half(0);
            if even.iter().all(|part| part.to_bits() == even[0].to_bits()) {
                return even[0];
            }
            (even.iter().sum::<f32>() + half(1).iter().sum::<f32>()) / 8.0
        });
    }
}

/// What to know of a level to find its tiles that changed walls may shade.
struct Passed<'a> {
    tracing: Tracing<'a>,
    /// The tiles its light passes on levels with changes, as in [`Corridor`],
    /// and which changed there.
    corridors: Vec<(&'a Marks, [Area; 3])>,
}

/// Those of a light's ways it takes to a point, by their places: the middle
/// one only if it is all there is.
fn looked(way: Option<Way>, ways: &[[f32; 3]]) -> Vec<(usize, [f32; 3])> {
    let middle = way.map(|way| way.softness <= 0.0);
    let ways = ways.iter().copied().enumerate();
    ways.filter(|(index, _)| middle.is_none_or(|middle| middle == (*index == 8)))
        .collect()
}

/// Most samples a tile has on a plane.
const MOST_SAMPLES: usize = 16;

/// The light kept for one tile of a chunk.
#[derive(Clone, Copy)]
struct TileLight<'a> {
    values: &'a [f32],
    /// The tile's place in the chunk, along x and y.
    place: [usize; 2],
}

impl TileLight<'_> {
    /// The light at `steps` × `steps` samples of a plane, row by row, of which
    /// `points` a side were worked out.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn samples(&self, points: usize, steps: usize, plane: usize) -> [f32; MOST_SAMPLES] {
        let values = self.values;
        if let [all] = values {
            return [*all; MOST_SAMPLES];
        }
        let side = CHUNK as usize * points;
        let [column, row] = self.place;
        let start = (plane * side + row * points) * side + column * points;
        if start >= values.len() {
            // Nobody asked for it.
            return [0.0; MOST_SAMPLES];
        }
        let value = |x: usize, y: usize| values[start + y * side + x];
        let last = points - 1;
        let corners = [
            [value(0, 0), value(last, 0)],
            [value(0, last), value(last, last)],
        ];
        let mut samples = [0.0; MOST_SAMPLES];
        for (index, sample) in samples.iter_mut().enumerate().take(steps * steps) {
            let (x, y) = (index % steps, index / steps);
            *sample = if points == steps {
                value(x, y)
            } else {
                let [right, below] = [x, y].map(|step| step as f32 / (steps - 1) as f32);
                let across = |row: [f32; 2]| row[0] + (row[1] - row[0]) * right;
                let [top, bottom] = corners.map(across);
                top + (bottom - top) * below
            };
        }
        samples
    }
}

impl Chunks {
    /// What is kept for a tile of a level.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn at(&self, level: i16, tile: [i64; 2]) -> TileLight<'_> {
        let [x, y] = tile.map(|value| value.div_euclid(CHUNK));
        TileLight {
            values: self
                .kept
                .get(&(level, x, y))
                .map_or(&[1.0], |kept| kept.values.as_slice()),
            place: tile.map(|value| value.rem_euclid(CHUNK) as usize),
        }
    }

    fn ways(&self) -> Vec<[f32; 3]> {
        self.way.map_or_else(
            || dome().map(|(way, _)| way).to_vec(),
            |way| {
                let mut ways = way.rim().to_vec();
                ways.push(climbing(way.toward));
                ways
            },
        )
    }

    /// Notes which tiles changed walls may shade, or did in the space before.
    fn mark(&mut self, before: &Space, walls: &Walls<'_>, changed: &BTreeMap<i16, Marks>) {
        let looked = looked(self.way, &self.ways());
        // Without the same twice, which most are if both spaces have the level.
        let corridors = |level: i16| {
            let mut corridors = Vec::new();
            for space in [before, walls.space] {
                let floors = &space.floors;
                let Ok(floor) = floors.binary_search_by_key(&level, |floor| floor.level) else {
                    continue;
                };
                for corridor in space.corridors(floor, &looked) {
                    let passed = floors[corridor.floor].level;
                    if changed.contains_key(&passed) {
                        corridors.push((passed, corridor.tiles));
                    }
                }
            }
            corridors.sort_unstable();
            corridors.dedup();
            let marks = |(level, tiles)| (&changed[&level], tiles);
            corridors.into_iter().map(marks).collect()
        };
        let mut kept = std::mem::take(&mut self.kept);
        let levels: BTreeSet<i16> = kept.keys().map(|(level, ..)| *level).collect();
        let levels: BTreeMap<i16, Passed<'_>> = levels
            .into_iter()
            .filter_map(|level| {
                let tracing = Tracing::new(walls, self, level)?;
                Some((
                    level,
                    Passed {
                        tracing,
                        corridors: corridors(level),
                    },
                ))
            })
            .collect();
        kept.retain(|key, kept| {
            let level = key.0;
            let Some(Passed { tracing, corridors }) = levels.get(&level) else {
                return false;
            };
            let walled = tracing.walled(*key);
            if walled != kept.walled {
                *kept = Kept {
                    planes: kept.planes,
                    ..Kept::new(walled)
                };
            }
            if !walled {
                return true;
            }
            let first = [key.1 * CHUNK, key.2 * CHUNK];
            // With the tiles beside the chunk, for solid ones look there.
            let near: Vec<_> = corridors
                .iter()
                .flat_map(|(marks, tiles)| tiles.iter().map(move |area| (marks, *area)))
                .filter(|(marks, [from, to])| {
                    let area = [from.map(|value| value - 1), to.map(|value| value + CHUNK)];
                    marks.any(moved(area, first))
                })
                .collect();
            let own = changed.get(&level);
            if near.is_empty() && own.is_none() {
                return true;
            }
            for (index, stale) in kept.stale.iter_mut().enumerate() {
                let place = [index as i64 % CHUNK, index as i64 / CHUNK];
                let tile = [first[0] + place[0], first[1] + place[1]];
                let solid = walls.get(tracing.floor, tile).body == u8::MAX;
                let wide = i64::from(solid);
                *stale |= own.is_some_and(|marks| marks.any(moved([[-1; 2], [1; 2]], tile)))
                    || near.iter().any(|(marks, [from, to])| {
                        let area = [from.map(|value| value - wide), to.map(|value| value + wide)];
                        marks.any(moved(area, tile))
                    });
            }
            true
        });
        self.kept = kept;
    }
}

/// An object that casts a shadow, in tiles above level 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caster {
    level: i16,
    center: [f64; 2],
    bottom: f32,
    top: f32,
    radius: f32,
    strength: f32,
}

/// The objects that cast shadows, with their heights in tiles.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn casters(
    objects: &[&WorldObject],
    storeys: &[(i16, f64)],
    pixels_per_unit: f32,
    tile_height: f32,
    projection: Projection,
) -> Vec<Caster> {
    let caster = |object: &&WorldObject| {
        let Shadow {
            height,
            radius,
            strength,
        } = object.shadow?;
        let floor = storeys
            .binary_search_by_key(&object.level, |(level, _)| *level)
            .ok()?;
        let [right, down] = object.offset_px.map(f64::from);
        let moved = match projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => {
                let (right, down) = (right / f64::from(tile_width), down / f64::from(tile_height));
                [down + right, down - right]
            }
            Projection::TopDown { tile_size } => {
                [right, down].map(|value| value / f64::from(tile_size))
            }
        };
        let raised = f64::from(object.z) * f64::from(pixels_per_unit);
        let bottom = ((storeys[floor].1 + raised) / f64::from(tile_height)) as f32;
        let middle = |axis: usize| {
            object.tile[axis] as f64 + f64::from(object.footprint[axis]) / 2.0 + moved[axis]
        };
        Some(Caster {
            level: object.level,
            center: [middle(0), middle(1)],
            bottom,
            top: bottom + height / tile_height,
            radius,
            strength,
        })
    };
    objects.iter().filter_map(caster).collect()
}

impl Caster {
    /// Whether its shadow may fall into a rectangle of tiles.
    #[allow(clippy::cast_precision_loss)]
    fn reaches(&self, origin: [i64; 2], size: [u32; 2]) -> bool {
        let far = f64::from(SHADOW_REACH + self.radius + SHADOW_BLUR);
        self.strength > 0.0
            && [0, 1].iter().all(|axis| {
                let first = origin[*axis] as f64;
                (first - far..=first + f64::from(size[*axis]) + far).contains(&self.center[*axis])
            })
    }
}

/// Whether the shadows of a view's objects are more than one may have.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(crate) fn too_many_shadows(objects: &[&WorldObject]) -> bool {
    let tiles = |shadow: Shadow| {
        let wide = 2.0 * (shadow.radius + SHADOW_BLUR);
        (wide * (SHADOW_REACH + wide)).ceil() as u64
    };
    let total: u64 = objects
        .iter()
        .filter_map(|object| object.shadow)
        .map(tiles)
        .sum();
    total > MAXIMUM_SHADOW_TILES
}

/// Eases from 0 at 0 to 1 at 1.
fn eased(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

/// Everything the sky's light in a field was worked out from, but for the
/// objects that cast shadows.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyInputs {
    pub sky: Sky,
    pub tile_height: f32,
    pub fade_height: f32,
    pub steps: usize,
    pub front: &'static [usize],
    pub origin: [i64; 2],
    pub size: [u32; 2],
    /// About how many tiles the view shows, wherever its camera is.
    pub view_tiles: usize,
    /// The levels in view, ascending.
    pub levels: Vec<i16>,
    /// Their tiles whose light is wanted, by chunk.
    pub shown: Arc<Shown>,
    /// Those of them that need [`SkyLevel::edges`].
    pub faced: Vec<i16>,
    /// The tiles that show the light on top of walls, on the levels that do.
    pub tops: Arc<Shown>,
    /// Every level, with its elevation in art pixels.
    pub storeys: Vec<(i16, f64)>,
    pub walls: BTreeMap<i16, Arc<WallField>>,
}

/// The sky's light on a square of [`CHUNK`] tiles, summed as light adds up.
#[derive(Clone, Debug)]
pub(crate) struct SkySquare {
    /// On the ground, high above it and, where they show, on the tops of
    /// walls, each row by row; empty if no top shows.
    pub planes: [Vec<[f32; 3]>; 3],
    /// The same in front of faces along the edges of each tile, kept as
    /// [`edge_samples`] says; empty if none stand on the level.
    pub edges: [Vec<[f32; 3]>; 2],
    /// The tiles with the same light all over, on each plane.
    pub even: [bool; CHUNK_SIDE * CHUNK_SIDE],
}

/// The sky's light on one level.
#[derive(Clone, Debug)]
pub(crate) struct SkyLevel {
    /// By their places among the squares of [`SkyInputs::shown`]; `None` for
    /// those that do not show. Those that did not change are shared.
    squares: Vec<Option<Arc<SkySquare>>>,
}

impl SkyLevel {
    pub fn square(&self, place: usize) -> Option<&SkySquare> {
        self.squares[place].as_deref()
    }
}

/// What a world keeps of its sky between frames. It only saves work.
#[derive(Clone, Debug, Default)]
pub(crate) struct SkyCache {
    space: Option<Space>,
    walls: BTreeMap<i16, Arc<WallField>>,
    chunks: Vec<Chunks>,
    /// The light past walls alone.
    walled: Option<(SkyInputs, Vec<SkyLevel>)>,
    /// The same past these objects too, if there are any.
    shaded: Option<Shaded>,
    /// Counts how often the light was put together.
    revision: u64,
}

/// The sky's light past objects.
#[derive(Clone, Debug)]
struct Shaded {
    casters: Vec<Caster>,
    levels: Vec<SkyLevel>,
    /// The squares of [`CHUNK`] tiles their shadows fall on, by level.
    under: BTreeSet<ChunkKey>,
}

/// Where the sky's light is not what it was.
#[derive(Debug, Default)]
pub(crate) struct SkyChanges {
    /// Everywhere, whatever the squares say.
    pub all: bool,
    /// The squares of [`CHUNK`] tiles, by level, x and y. Those that did not
    /// show before may be missing.
    pub squares: BTreeSet<ChunkKey>,
}

/// Frames in which all the chunks that lights need where they stand next are
/// worked out ahead.
const FRAMES_AHEAD: usize = 120;

/// Fewest chunks worked out ahead in one frame.
const LEAST_AHEAD: usize = 12;

/// The tiles of an area, by level, at which walls differ or stand at another
/// height, for the levels that have any.
fn changes(
    [before, after]: [&Space; 2],
    [old, new]: [&BTreeMap<i16, Arc<WallField>>; 2],
    area: Area,
) -> BTreeMap<i16, Marks> {
    let mut changed = BTreeMap::new();
    let find = |space: &Space, level: i16| {
        let floors = &space.floors;
        let place = floors.binary_search_by_key(&level, |floor| floor.level);
        place
            .ok()
            .map(|place| [floors[place].bottom, floors[place].top])
    };
    let floors = before.floors.iter().chain(&after.floors);
    for level in floors.map(|floor| floor.level) {
        let stays = find(before, level) == find(after, level);
        let fields = [old, new].map(|walls| walls.get(&level).map(Arc::as_ref));
        if changed.contains_key(&level) || stays && fields[0] == fields[1] {
            continue;
        }
        let parts = fields.into_iter().flatten().map(|field| part(field, area));
        let Some(tiles) = parts.reduce(|[from, to], other| {
            [
                [0, 1].map(|axis| from[axis].min(other[0][axis])),
                [0, 1].map(|axis| to[axis].max(other[1][axis])),
            ]
        }) else {
            continue;
        };
        let marks = Marks::new(tiles, |tile| {
            let walls =
                fields.map(|field| field.map_or_else(Wall::default, |field| field.get(tile)));
            walls[0] != walls[1] || !stays && walls[0] != Wall::default()
        });
        if marks.sums.last().is_some_and(|count| *count > 0) {
            changed.insert(level, marks);
        }
    }
    changed
}

impl SkyCache {
    /// How many chunks are kept, for all lights.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.chunks.iter().map(|chunks| chunks.kept.len()).sum()
    }

    /// The sky's light on each level in view, as it was last worked out.
    pub fn levels(&self) -> &[SkyLevel] {
        let walled = self.walled.as_ref().map(|(_, levels)| levels);
        let shaded = self.shaded.as_ref().map(|shaded| &shaded.levels);
        shaded.or(walled).map_or(&[], Vec::as_slice)
    }

    /// Which light [`Self::levels`] gives: another number for any other light.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Works out the sky's light on each level in view, and says where it is
    /// not what it was the last time.
    pub fn update(&mut self, inputs: &SkyInputs, mut casters: Vec<Caster>) -> SkyChanges {
        let mut changes = SkyChanges::default();
        let kept = self.walled.as_ref().is_some_and(|(last, _)| last == inputs);
        if !kept {
            changes = self.walled(inputs);
        }
        casters.retain(|caster| caster.reaches(inputs.origin, inputs.size));
        let last = self.shaded.as_ref();
        let same = last.map_or(casters.is_empty(), |last| kept && last.casters == casters);
        if !same {
            // Where shadows were and where they are.
            if let Some(last) = self.shaded.take() {
                changes.squares.extend(last.under);
            }
            if !casters.is_empty() {
                let shaded = self.shaded(inputs, casters);
                changes.squares.extend(&shaded.under);
                self.shaded = Some(shaded);
            }
        }
        self.revision += u64::from(!kept || !same);
        self.work_ahead(inputs);
        changes
    }

    /// Works out the light that walls and floors leave on each level in view.
    fn walled(&mut self, inputs: &SkyInputs) -> SkyChanges {
        let space = Space::new(inputs);
        let lights = inputs.sky.lights.iter().flatten();
        let ways: Vec<Option<Way>> = lights
            .flat_map(|light| {
                let [now, next] = light.places().map(|place| place.map(|(way, _)| way));
                [now, next, light.ahead()]
            })
            .flatten()
            .map(Some)
            .chain([None])
            .collect();
        // What is out of view is worked out again when it comes back.
        let (first, last) = chunk_span(inputs);
        let before = self.space.take().filter(|before| before.alike(&space));
        self.chunks
            .retain(|chunks| before.is_some() && ways.contains(&chunks.way));
        for chunks in &mut self.chunks {
            chunks.kept.retain(|(level, x, y), _| {
                inputs.levels.binary_search(level).is_ok()
                    && (first[0]..=last[0]).contains(x)
                    && (first[1]..=last[1]).contains(y)
                    && before.as_ref().and_then(|before| before.floor(*level))
                        == space.floor(*level)
            });
        }
        let area = passed(inputs);
        let walls = Walls::new(&space, &inputs.walls, area);
        if let Some(before) = &before
            && (*before != space || self.walls != inputs.walls)
        {
            let changed = changes([before, &space], [&self.walls, &inputs.walls], area);
            for chunks in &mut self.chunks {
                chunks.mark(before, &walls, &changed);
            }
        }
        for way in ways {
            if !self.chunks.iter().any(|chunks| chunks.way == way) {
                self.chunks.push(Chunks {
                    way,
                    kept: BTreeMap::new(),
                });
            }
        }
        // Sums of the same lights only change where one of them did.
        let old = self.walled.take().filter(|(last, _)| {
            before.is_some() && last.sky == inputs.sky && last.steps == inputs.steps
        });
        let mut found = SkyChanges {
            all: old.is_none(),
            ..SkyChanges::default()
        };
        let levels = inputs.levels.iter().map(|level| {
            let kept = old.as_ref().and_then(|(last, levels)| {
                let place = last.levels.binary_search(level).ok()?;
                Some((last.shown.as_ref(), &levels[place]))
            });
            self.level(inputs, &walls, *level, kept, &mut found.squares)
        });
        let levels = levels.collect();
        self.walls.clone_from(&inputs.walls);
        self.space = Some(space);
        self.walled = Some((inputs.clone(), levels));
        found
    }

    /// Takes the light that objects stop from each level. Only the tiles under
    /// their shadows take any work.
    #[allow(clippy::too_many_lines)] // One step after another.
    fn shaded(&self, inputs: &SkyInputs, casters: Vec<Caster>) -> Shaded {
        let walled = self.walled.as_ref().map(|(_, levels)| levels.clone());
        let mut shaded = Shaded {
            casters,
            levels: walled.unwrap_or_default(),
            under: BTreeSet::new(),
        };
        let Some(space) = &self.space else {
            return shaded;
        };
        let steps = inputs.steps;
        let across = inputs.size[0] as usize;
        let count = across * inputs.size[1] as usize * steps * steps;
        // How much of a light gets past the objects, sample by sample.
        let mut keep = vec![1.0_f32; count];
        let mut under = Under::default();
        let walls = Walls::new(space, &inputs.walls, passed(inputs));
        for (level, number) in shaded.levels.iter_mut().zip(&inputs.levels) {
            let floor = space
                .floors
                .binary_search_by_key(number, |floor| floor.level);
            let Ok(at) = floor else {
                continue;
            };
            let floor = space.floors[at];
            let mut tops = BTreeSet::new();
            for (way, color) in inputs.sky.shares() {
                let Some(chunks) = self.chunks.iter().find(|chunks| chunks.way == Some(way)) else {
                    continue;
                };
                let heights = [floor.planes[0], floor.planes[1], floor.top];
                for (plane, height) in heights.into_iter().enumerate() {
                    for caster in &shaded.casters {
                        shade(
                            inputs,
                            caster,
                            way,
                            (floor.level, height),
                            &mut keep,
                            &mut under,
                        );
                    }
                    for tile in under.take() {
                        let (row, column) = (tile / across, tile % across);
                        let place = [(0, column), (1, row)]
                            .map(|(axis, at): (usize, usize)| inputs.origin[axis] + at as i64);
                        let (square, own, first) = within(place, steps);
                        let square = inputs.shown.place(square);
                        let square = square.and_then(|square| level.squares[square].as_mut());
                        // Nobody looks at the light there.
                        let Some(square) = square.filter(|square| !square.planes[plane].is_empty())
                        else {
                            for y in 0..steps {
                                let first = (row * steps + y) * across * steps + column * steps;
                                keep[first..first + steps].fill(1.0);
                            }
                            continue;
                        };
                        let square = Arc::make_mut(square);
                        square.even[own] = false;
                        if plane == 2 {
                            tops.insert(tile);
                        }
                        let [x, y] = place.map(|side| side.div_euclid(CHUNK));
                        shaded.under.insert((*number, x, y));
                        let light = chunks
                            .at(*number, place)
                            .samples(space.points, steps, plane);
                        let mut lost_here = [0.0_f32; MOST_SAMPLES];
                        for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                            let index = (row * steps + y) * across * steps + column * steps + x;
                            let lost = light[y * steps + x]
                                * (1.0 - std::mem::replace(&mut keep[index], 1.0));
                            let sum = &mut square.planes[plane][first + y * CHUNK_SIDE * steps + x];
                            for (sum, color) in sum.iter_mut().zip(color) {
                                *sum = (*sum - lost * color).max(0.0);
                            }
                            lost_here[y * steps + x] = lost;
                        }
                        let edges = square.edges.get_mut(plane);
                        let Some(edges) = edges.filter(|edges| !edges.is_empty()) else {
                            continue;
                        };
                        for (axis, from, into) in edge_samples(steps) {
                            let sum = &mut edges[first + into[1] * CHUNK_SIDE * steps + into[0]];
                            let lost = lost_here[from[1] * steps + from[0]] * way.in_front(axis);
                            for (sum, color) in sum.iter_mut().zip(color) {
                                *sum = (*sum - lost * color).max(0.0);
                            }
                        }
                    }
                }
            }
            // What stands on a floor right over a top takes none of the light
            // that the top has from the ground.
            for tile in tops {
                let (row, column) = (tile / across, tile % across);
                let place = [(0, column), (1, row)]
                    .map(|(axis, at): (usize, usize)| inputs.origin[axis] + at as i64);
                let covered = walls.covered(at, place);
                let (square, _, first) = within(place, steps);
                let square = inputs.shown.place(square);
                let Some(square) = square.and_then(|square| level.squares[square].as_mut()) else {
                    continue;
                };
                let [planes @ .., tops] = &mut Arc::make_mut(square).planes;
                for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                    let index = first + y * CHUNK_SIDE * steps + x;
                    let ground = planes[0][index];
                    for (top, ground) in tops[index].iter_mut().zip(ground) {
                        *top = top.max(ground * covered);
                    }
                }
            }
        }
        shaded
    }

    /// Works out a few of the chunks that lights will need where they stand
    /// next.
    fn work_ahead(&mut self, inputs: &SkyInputs) {
        let Some(space) = &self.space else {
            return;
        };
        let walls = Walls::new(space, &inputs.walls, passed(inputs));
        let (first, last) = chunk_span(inputs);
        let ahead = inputs.sky.lights.iter().flatten();
        let ahead = ahead.filter_map(SkyLight::ahead).count();
        let mut left = (ahead * inputs.shown.count())
            .div_ceil(FRAMES_AHEAD)
            .max(LEAST_AHEAD);
        for way in inputs
            .sky
            .lights
            .iter()
            .flatten()
            .filter_map(SkyLight::ahead)
        {
            let Some(chunks) = self.chunks.iter_mut().find(|kept| kept.way == Some(way)) else {
                continue;
            };
            for level in &inputs.levels {
                let Some(tracing) = Tracing::new(&walls, chunks, *level) else {
                    continue;
                };
                let shown = inputs.shown.level(*level).unwrap_or_default();
                let tops = inputs.tops.level(*level);
                for (y, x) in
                    (first[1]..=last[1]).flat_map(|y| (first[0]..=last[0]).map(move |x| (y, x)))
                {
                    let key = (*level, x, y);
                    let topped = tops.is_some_and(|tops| inputs.tops.square(tops, [x, y]));
                    let done = |kept: &Kept| kept.done() && (!topped || kept.planes == 3);
                    if !inputs.shown.square(shown, [x, y])
                        || chunks.kept.get(&key).is_some_and(done)
                    {
                        continue;
                    }
                    if left == 0 {
                        return;
                    }
                    let new = || Kept::new(tracing.walled(key));
                    let kept = chunks.kept.entry(key).or_insert_with(new);
                    if topped {
                        kept.top();
                    }
                    tracing.trace(key, kept);
                    left -= 1;
                }
            }
        }
    }

    /// The sky's light on a level, given which squares it showed before and what
    /// it was there, if it is still made of the same lights. Adds the squares
    /// where any of those changed.
    fn level(
        &mut self,
        inputs: &SkyInputs,
        walls: &Walls<'_>,
        level: i16,
        kept: Option<(&Shown, &SkyLevel)>,
        changed: &mut BTreeSet<ChunkKey>,
    ) -> SkyLevel {
        let shown = inputs.shown.level(level).unwrap_or_default();
        let tops = inputs.tops.level(level);
        let topped = |square| tops.is_some_and(|tops| inputs.tops.square(tops, square));
        let faced = inputs.faced.binary_search(&level).is_ok();
        let squares: Vec<(usize, [i64; 2])> = (0..shown.len())
            .filter(|place| shown[*place])
            .map(|place| (place, inputs.shown.square_at(place)))
            .collect();
        let open = inputs.sky.open;
        let shares = inputs.sky.shares().map(|(way, color)| (Some(way), color));
        let open = [(None, open.map(|value| value * value))];
        let lights: Vec<(usize, [f32; 3])> = open
            .into_iter()
            .chain(shares)
            .filter(|(_, color)| color.iter().any(|value| *value > 0.0))
            .filter_map(|(way, color)| {
                let place = self.chunks.iter().position(|chunks| chunks.way == way);
                Some((place?, color))
            })
            .collect();
        // What it was on each of them, with all that is wanted now.
        let mut kept: Vec<Option<&Arc<SkySquare>>> = squares
            .iter()
            .map(|(_, square)| {
                let (shown, level) = kept?;
                let kept = level.squares[shown.place(*square)?].as_ref()?;
                let whole = (kept.edges[0].is_empty() != faced)
                    && (!kept.planes[2].is_empty() || !topped(*square));
                whole.then_some(kept)
            })
            .collect();
        for (index, (place, _)) in lights.iter().enumerate() {
            // Two lights may come the same way.
            if lights[..index].iter().any(|(other, _)| other == place) {
                continue;
            }
            let chunks = &mut self.chunks[*place];
            let Some(tracing) = Tracing::new(walls, chunks, level) else {
                continue;
            };
            for ((_, [x, y]), square) in squares.iter().zip(&mut kept) {
                let key = (level, *x, *y);
                let new = || Kept::new(tracing.walled(key));
                let kept = chunks.kept.entry(key).or_insert_with(new);
                if topped([*x, *y]) {
                    kept.top();
                }
                tracing.trace(key, kept);
                if std::mem::take(&mut kept.changed) {
                    *square = None;
                    changed.insert(key);
                }
            }
        }
        let mut level_squares = vec![None; shown.len()];
        for ((place, square), kept) in squares.into_iter().zip(kept) {
            level_squares[place] = Some(kept.map_or_else(
                || {
                    let mut sums = SkySquare::new(inputs.steps, faced, topped(square));
                    for (light, color) in &lights {
                        let chunks = &self.chunks[*light];
                        if let Some(kept) = chunks.kept.get(&(level, square[0], square[1])) {
                            let points = walls.space.points;
                            sums.add(inputs.steps, points, (chunks.way, kept), *color);
                        }
                    }
                    Arc::new(sums)
                },
                Arc::clone,
            ));
        }
        SkyLevel {
            squares: level_squares,
        }
    }
}

/// The square of [`CHUNK`] tiles that a tile lies on, and where the tile is among
/// those of the square and its first sample on one of the square's planes.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn within(tile: [i64; 2], steps: usize) -> ([i64; 2], usize, usize) {
    let [x, y] = tile.map(|side| side.rem_euclid(CHUNK) as usize);
    let square = tile.map(|side| side.div_euclid(CHUNK));
    (
        square,
        y * CHUNK_SIDE + x,
        (y * CHUNK_SIDE * steps + x) * steps,
    )
}

impl SkySquare {
    /// No light yet.
    fn new(steps: usize, faced: bool, topped: bool) -> Self {
        let plane = |there: bool| {
            let side = CHUNK_SIDE * steps;
            vec![[0.0; 3]; if there { side * side } else { 0 }]
        };
        Self {
            planes: [true, true, topped].map(plane),
            edges: [faced; 2].map(plane),
            even: [true; CHUNK_SIDE * CHUNK_SIDE],
        }
    }

    /// Adds what is kept of a light that comes down a way, or from all of the
    /// open sky.
    fn add(
        &mut self,
        steps: usize,
        points: usize,
        (way, kept): (Option<Way>, &Kept),
        color: [f32; 3],
    ) {
        let points = if way.is_some() { points } else { 2 };
        // The open sky is on all sides.
        let part = [0, 1].map(|axis| way.map_or(1.0, |way| way.in_front(axis)));
        for index in 0..CHUNK_SIDE * CHUNK_SIDE {
            let [column, row] = [index % CHUNK_SIDE, index / CHUNK_SIDE];
            let light = TileLight {
                values: kept.values.as_slice(),
                place: [column, row],
            };
            let place =
                |[x, y]: [usize; 2]| (row * steps + y) * CHUNK_SIDE * steps + column * steps + x;
            // Only the tops that show are there.
            for (plane, sums) in self.planes.iter_mut().enumerate().take(kept.planes) {
                if sums.is_empty() {
                    continue;
                }
                let samples = light.samples(points, steps, plane);
                let samples = &samples[..steps * steps];
                if samples
                    .iter()
                    .any(|value| value.to_bits() != samples[0].to_bits())
                {
                    self.even[index] = false;
                }
                for (samples, y) in samples.chunks_exact(steps).zip(0..) {
                    let first = place([0, y]);
                    let sums = &mut sums[first..first + steps];
                    for (sum, seen) in sums.iter_mut().zip(samples) {
                        for (sum, color) in sum.iter_mut().zip(color) {
                            *sum += seen * color;
                        }
                    }
                }
                let Some(sums) = self.edges.get_mut(plane).filter(|sums| !sums.is_empty()) else {
                    continue;
                };
                for (axis, [x, y], into) in edge_samples(steps) {
                    for (sum, color) in sums[place(into)].iter_mut().zip(color) {
                        *sum += samples[y * steps + x] * color * part[axis];
                    }
                }
            }
        }
    }
}

/// The first and last chunk along each axis that a field has tiles in.
fn chunk_span(inputs: &SkyInputs) -> ([i64; 2], [i64; 2]) {
    let first = inputs.origin.map(|value| value.div_euclid(CHUNK));
    let last = [0, 1]
        .map(|axis| (inputs.origin[axis] + i64::from(inputs.size[axis]) - 1).div_euclid(CHUNK));
    (first, last)
}

/// The tiles that light on the chunks a field has tiles in may pass.
#[allow(clippy::cast_possible_truncation)]
fn passed(inputs: &SkyInputs) -> Area {
    let (first, last) = chunk_span(inputs);
    let far = REACH as i64 + CHUNK;
    [
        first.map(|value| value * CHUNK - far),
        last.map(|value| (value + 1) * CHUNK + far),
    ]
}

/// The tiles of a plane that shadows fall on.
#[derive(Default)]
struct Under {
    marked: Vec<bool>,
    tiles: Vec<usize>,
}

impl Under {
    fn mark(&mut self, tile: usize) {
        if self.marked.len() <= tile {
            self.marked.resize(tile + 1, false);
        }
        if !std::mem::replace(&mut self.marked[tile], true) {
            self.tiles.push(tile);
        }
    }

    fn take(&mut self) -> Vec<usize> {
        for tile in &self.tiles {
            self.marked[*tile] = false;
        }
        std::mem::take(&mut self.tiles)
    }
}

/// Takes the light an object stops from a plane at a height over a level. The
/// object is round. On its own level the ground it covers stays lit, since that
/// is where its own art takes light.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn shade(
    inputs: &SkyInputs,
    caster: &Caster,
    way: Way,
    (level, height): (i16, f32),
    keep: &mut [f32],
    under: &mut Under,
) {
    let steps = inputs.steps;
    let [x, y, up] = climbing(way.toward);
    let slant = (x * x + y * y).sqrt();
    // How far along the way the object begins and ends.
    let farthest = if slant > 0.0 {
        SHADOW_REACH / slant
    } else {
        f32::INFINITY
    };
    let begin = ((caster.bottom - height) / up).max(0.0);
    let end = ((caster.top - height) / up).min(farthest);
    if caster.top <= height || begin >= farthest {
        return;
    }
    let blur = |along: f32| (0.1 + way.softness * along).min(SHADOW_BLUR);
    let wide = caster.radius + blur(end);
    // Tiles from the field's first.
    let center: [f32; 2] =
        std::array::from_fn(|axis| (caster.center[axis] - inputs.origin[axis] as f64) as f32);
    // The tiles from one value to another along an axis, with the edge.
    let span = |axis: usize, ends: [f32; 2]| {
        let bound = |value: f32| value.floor().clamp(0.0, inputs.size[axis] as f32) as usize;
        let first = bound(ends[0].min(ends[1]) - wide);
        (first, bound(ends[0].max(ends[1]) + wide + 1.0))
    };
    let (top, bottom) = span(1, [begin, end].map(|along| center[1] - along * y));
    let width = inputs.size[0] as usize * steps;
    for row in top..bottom {
        // Only the part of the shadow that comes near this row.
        let near = if y.abs() * (end - begin) > 1.0 {
            [row as f32 - wide, row as f32 + 1.0 + wide]
                .map(|line| ((center[1] - line) / y).clamp(begin, end))
        } else {
            [begin, end]
        };
        let (left, right) = span(0, near.map(|along| center[0] - along * x));
        for column in left..right {
            let mut touched = false;
            for (below, right) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                let at = |tile: usize, step: usize| tile as f32 + step as f32 / (steps - 1) as f32;
                let [east, south] = [center[0] - at(column, right), center[1] - at(row, below)];
                // The object is nearest to the way from here at this point.
                let along = if slant > 0.0 {
                    ((east * x + south * y) / (slant * slant)).clamp(begin, end)
                } else {
                    begin
                };
                let (beside, past) = (east - along * x, south - along * y);
                let away = (beside * beside + past * past).sqrt();
                let blur = blur(along);
                let stopped = eased((caster.radius + blur - away) / (2.0 * blur));
                if stopped <= 0.0 {
                    continue;
                }
                let falls = if caster.level == level {
                    let own = (east * east + south * south).sqrt();
                    eased((own - caster.radius * 0.5) / (caster.radius * 0.5 + 0.2))
                } else {
                    1.0
                };
                let index = (row * steps + below) * width + column * steps + right;
                keep[index] *= 1.0 - stopped * falls * caster.strength;
                touched = true;
            }
            if touched {
                under.mark(row * inputs.size[0] as usize + column);
            }
        }
    }
}
