// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Light from the sky: suns and moons whose light comes down past walls and
//! floors, and the glow of the open sky itself.

// Every count here is bounded far below what an i64 or an f32 holds exactly.
#![allow(clippy::cast_possible_wrap, clippy::cast_precision_loss)]

use crate::{
    Projection, Shadow, Wall, WallField, WorldObject,
    light::{NUDGE, SOURCE, beside, lookups},
};
use std::{collections::BTreeMap, sync::Arc};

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
    /// a few tiles each frame, so moving on costs no long frame.
    pub next: Option<[f32; 3]>,
    /// How much of its light already comes from `next`, from 0 to 1.
    pub blend: f32,
    /// Its light where nothing stops it, each channel from 0 to 4.
    pub color: [f32; 3],
    /// How soft the edges of its shadows are, from 0 to 1: how far they
    /// spread to each side, in tiles, for each tile the light has passed.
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
        let samples = inputs
            .size
            .map(|side| side as usize)
            .iter()
            .product::<usize>()
            * inputs.levels.len()
            * 2
            * inputs.steps
            * inputs.steps;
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
}

/// Samples up to which shadows are worked out at every one of them. Past
/// that, they are at the corners of tiles and blend in between.
const MOST_FINE_SAMPLES: usize = 1 << 20;

/// How much light comes down a way to one point.
type Passes<'a> = dyn Fn([f32; 3]) -> f32 + 'a;

/// The walls of a space, by its floors.
struct Walls<'a> {
    space: &'a Space,
    fields: Vec<Option<&'a WallField>>,
    /// How many floors there are up to the last one with any walls.
    used: usize,
}

impl<'a> Walls<'a> {
    fn new(space: &'a Space, walls: &'a BTreeMap<i16, Arc<WallField>>) -> Self {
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
            fields,
            used,
        }
    }

    fn get(&self, floor: usize, tile: [i64; 2]) -> Wall {
        self.fields[floor].map_or_else(Wall::default, |field| field.get(tile))
    }

    /// How much light comes down a way to a point of a tile, at a height
    /// over a floor. The body of the point's own tile does not count there.
    #[inline(never)]
    fn passes(
        &self,
        mut floor: usize,
        mut tile: [i64; 2],
        at: [f32; 2],
        height: f32,
        toward: [f32; 3],
    ) -> f32 {
        let clear = |opacity: u8| f32::from(u8::MAX - opacity) / f32::from(u8::MAX);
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
        while floor < self.used {
            let axis = usize::from(next[1] < next[0]);
            let up = (self.space.floors[floor].top - height) / toward[2];
            let wall = if next[axis] < up {
                if next[axis] > end {
                    break;
                }
                let side = match (axis, ahead[axis]) {
                    (0, true) => 1,
                    (0, false) => 3,
                    (_, true) => 2,
                    (_, false) => 0,
                };
                light *= clear(self.get(floor, tile).sides[side]);
                tile = beside(tile, side);
                next[axis] += 1.0 / toward[axis].abs();
                let wall = self.get(floor, tile);
                light *= clear(wall.sides[(side + 2) % 4]);
                wall
            } else {
                floor += 1;
                if floor >= self.used {
                    break;
                }
                let wall = self.get(floor, tile);
                light *= clear(wall.floor);
                wall
            };
            light *= clear(wall.body);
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

    /// The light on a chunk of a level along some ways: on its ground and
    /// then high above it, row by row, `points` a tile each way.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn chunk(
        &self,
        key: ChunkKey,
        points: usize,
        ways: &[[f32; 3]],
        light: &dyn Fn(&Passes<'_>) -> f32,
    ) -> Vec<f32> {
        let (level, x, y) = key;
        let first = [x * CHUNK, y * CHUNK];
        let floors = &self.space.floors;
        let Ok(floor) = floors.binary_search_by_key(&level, |floor| floor.level) else {
            return vec![1.0];
        };
        let [from, to] = self.around(floor, ways);
        let walled = (floor..self.used).any(|above| {
            self.fields[above].is_some_and(|field| {
                (from[1]..=to[1]).any(|y| {
                    (from[0]..=to[0])
                        .any(|x| field.get([first[0] + x, first[1] + y]) != Wall::default())
                })
            })
        });
        if !walled {
            return vec![1.0];
        }
        let side = CHUNK as usize * points;
        let mut values = Vec::with_capacity(2 * side * side);
        let place = |index: usize| {
            let at = (index % points) as f32 / (points - 1) as f32;
            ((index / points) as i64, at)
        };
        for height in floors[floor].planes {
            for row in 0..side {
                let (down, below) = place(row);
                for column in 0..side {
                    let (across, right) = place(column);
                    let tile = [first[0] + across, first[1] + down];
                    let seen = |tile: [i64; 2], at: [f32; 2], height: f32| {
                        let at = at.map(|value| value.clamp(NUDGE, 1.0 - NUDGE));
                        light(&|toward| self.passes(floor, tile, at, height, toward))
                    };
                    let wall = |tile| self.get(floor, tile);
                    let brightest = lookups(wall, self.space.front, tile, [right, below])
                        .map(|(tile, at)| seen(tile, at, height))
                        .reduce(f32::max);
                    // Rock with rock all around it shows its top.
                    values.push(
                        brightest.unwrap_or_else(|| seen(tile, [right, below], floors[floor].top)),
                    );
                }
            }
        }
        if values
            .iter()
            .all(|value| value.to_bits() == values[0].to_bits())
        {
            values.truncate(1);
        }
        values
    }
}

/// Tiles along a side of the squares in which shadows are kept.
const CHUNK: i64 = 4;

/// A chunk's level, and its place in chunks.
type ChunkKey = (i16, i64, i64);

/// What is worked out of one light, by chunk. One value stands for all of a
/// chunk's.
#[derive(Clone, Debug, Default)]
struct Chunks {
    /// None for the open sky.
    way: Option<Way>,
    kept: BTreeMap<ChunkKey, Vec<f32>>,
}

impl Chunks {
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

    fn trace(&self, walls: &Walls<'_>, key: ChunkKey) -> Vec<f32> {
        let ways = self.ways();
        let Some(way) = self.way else {
            let dome = dome();
            return walls.chunk(key, 2, &ways, &|passes| {
                dome.iter().map(|(way, share)| passes(*way) * share).sum()
            });
        };
        let points = walls.space.points;
        if way.softness <= 0.0 {
            return walls.chunk(key, points, &ways, &|passes| passes(ways[8]));
        }
        walls.chunk(key, points, &ways, &|passes| {
            let half = |first: usize| [0, 2, 4, 6].map(|index| passes(ways[first + index]));
            let even = half(0);
            if even.iter().all(|part| part.to_bits() == even[0].to_bits()) {
                return even[0];
            }
            (even.iter().sum::<f32>() + half(1).iter().sum::<f32>()) / 8.0
        })
    }

    /// Forgets the chunks these tiles may shade.
    fn forget(&mut self, walls: &Walls<'_>, changed: &[(usize, [i64; 2])]) {
        let ways = self.ways();
        let floors = &walls.space.floors;
        let around: Vec<_> = (0..floors.len())
            .map(|floor| walls.around(floor, &ways))
            .collect();
        self.kept.retain(|(level, x, y), _| {
            let Ok(floor) = floors.binary_search_by_key(level, |floor| floor.level) else {
                return false;
            };
            let [from, to] = around[floor];
            let first = [x * CHUNK, y * CHUNK];
            !changed.iter().any(|(above, tile)| {
                *above >= floor
                    && [0, 1].iter().all(|axis| {
                        (from[*axis]..=to[*axis]).contains(&(tile[*axis] - first[*axis]))
                    })
            })
        });
    }
}

/// An object that casts a shadow, in tiles above level 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caster {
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
            center: [middle(0), middle(1)],
            bottom,
            top: bottom + height / tile_height,
            radius,
            strength,
        })
    };
    objects.iter().filter_map(caster).collect()
}

/// Eases from 0 at 0 to 1 at 1.
fn eased(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    value * value * (3.0 - 2.0 * value)
}

/// Everything the sky's light in a field was worked out from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyInputs {
    pub sky: Sky,
    pub casters: Vec<Caster>,
    pub tile_height: f32,
    pub fade_height: f32,
    pub steps: usize,
    pub front: &'static [usize],
    pub origin: [i64; 2],
    pub size: [u32; 2],
    /// The levels in view, ascending.
    pub levels: Vec<i16>,
    /// Every level, with its elevation in art pixels.
    pub storeys: Vec<(i16, f64)>,
    pub walls: BTreeMap<i16, Arc<WallField>>,
}

/// The sky's light on one level, summed as light adds up.
#[derive(Clone, Debug)]
pub(crate) struct SkyLevel {
    /// On the ground and high above it, sample by sample.
    pub planes: [Vec<[f32; 3]>; 2],
    /// The tiles with the same light all over, on each plane.
    pub even: Vec<bool>,
}

/// What a world keeps of its sky between frames. It only saves work.
#[derive(Clone, Debug, Default)]
pub(crate) struct SkyCache {
    space: Option<Space>,
    walls: BTreeMap<i16, Arc<WallField>>,
    chunks: Vec<Chunks>,
    last: Option<(SkyInputs, Arc<Vec<SkyLevel>>)>,
}

/// Chunks worked out ahead in one frame.
const AHEAD: usize = 12;

/// Changed tiles past which all shadows are worked out again.
const MOST_CHANGES: usize = 4_096;

/// The tiles at which two sets of walls differ, by floor, or `None` if there
/// are too many to follow.
fn changes(
    space: &Space,
    before: &BTreeMap<i16, Arc<WallField>>,
    after: &BTreeMap<i16, Arc<WallField>>,
) -> Option<Vec<(usize, [i64; 2])>> {
    let mut changed = Vec::new();
    for (index, floor) in space.floors.iter().enumerate() {
        let (old, new) = (before.get(&floor.level), after.get(&floor.level));
        if old == new {
            continue;
        }
        let wall = |field: Option<&Arc<WallField>>, tile| {
            field.map_or_else(Wall::default, |field| field.get(tile))
        };
        for field in [old, new].into_iter().flatten() {
            for (place, _) in field.tiles.iter().enumerate() {
                let width = field.width as usize;
                let tile = [
                    field.origin[0] + (place % width) as i64,
                    field.origin[1] + (place / width) as i64,
                ];
                if wall(old, tile) != wall(new, tile) {
                    if changed.len() >= MOST_CHANGES {
                        return None;
                    }
                    changed.push((index, tile));
                }
            }
        }
    }
    Some(changed)
}

impl SkyCache {
    /// The sky's light on each level in view.
    pub fn levels(&mut self, inputs: &SkyInputs) -> Arc<Vec<SkyLevel>> {
        if let Some((last, levels)) = &self.last
            && last == inputs
        {
            let levels = Arc::clone(levels);
            self.work_ahead(inputs);
            return levels;
        }
        let space = Space::new(inputs);
        if self.space.as_ref() != Some(&space) {
            self.chunks.clear();
        } else if self.walls != inputs.walls {
            match changes(&space, &self.walls, &inputs.walls) {
                Some(changed) => {
                    // Either set of walls may reach farther up.
                    for walls in [&self.walls, &inputs.walls] {
                        let walls = Walls::new(&space, walls);
                        for chunks in &mut self.chunks {
                            chunks.forget(&walls, &changed);
                        }
                    }
                }
                None => self.chunks.clear(),
            }
        }
        self.walls.clone_from(&inputs.walls);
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
        self.chunks.retain_mut(|chunks| {
            chunks.kept.retain(|(level, x, y), _| {
                inputs.levels.binary_search(level).is_ok()
                    && (first[0]..=last[0]).contains(x)
                    && (first[1]..=last[1]).contains(y)
            });
            ways.contains(&chunks.way)
        });
        for way in ways {
            if !self.chunks.iter().any(|chunks| chunks.way == way) {
                self.chunks.push(Chunks {
                    way,
                    kept: BTreeMap::new(),
                });
            }
        }
        let levels = {
            let walls = Walls::new(&space, &inputs.walls);
            let levels = inputs.levels.iter();
            Arc::new(
                levels
                    .map(|level| self.level(inputs, &walls, *level))
                    .collect(),
            )
        };
        self.space = Some(space);
        self.last = Some((inputs.clone(), Arc::clone(&levels)));
        self.work_ahead(inputs);
        levels
    }

    /// Works out a few of the chunks that lights will need where they stand
    /// next.
    fn work_ahead(&mut self, inputs: &SkyInputs) {
        let Some(space) = &self.space else {
            return;
        };
        let walls = Walls::new(space, &inputs.walls);
        let (first, last) = chunk_span(inputs);
        let mut left = AHEAD;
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
            let keys = inputs.levels.iter().flat_map(|level| {
                (first[1]..=last[1])
                    .flat_map(move |y| (first[0]..=last[0]).map(move |x| (*level, x, y)))
            });
            for key in keys {
                if left == 0 {
                    return;
                }
                if !chunks.kept.contains_key(&key) {
                    let values = chunks.trace(&walls, key);
                    chunks.kept.insert(key, values);
                    left -= 1;
                }
            }
        }
    }

    fn level(&mut self, inputs: &SkyInputs, walls: &Walls<'_>, level: i16) -> SkyLevel {
        let steps = inputs.steps;
        let [across, down] = inputs.size.map(|side| side as usize);
        let count = across * down * steps * steps;
        let mut planes = [vec![[0.0_f32; 3]; count], vec![[0.0_f32; 3]; count]];
        let mut even = vec![true; across * down];
        let open = inputs.sky.open;
        let mut parts = vec![(None, open.map(|value| value * value))];
        for light in inputs.sky.lights.iter().flatten() {
            for (way, share) in light.places().into_iter().flatten() {
                parts.push((Some(way), light.color.map(|value| value * value * share)));
            }
        }
        let heights = walls
            .space
            .floors
            .binary_search_by_key(&level, |floor| floor.level)
            .map_or([0.0; 2], |floor| walls.space.floors[floor].planes);
        for (way, color) in parts {
            if color.iter().all(|value| *value <= 0.0) {
                continue;
            }
            let Some(chunks) = self.chunks.iter_mut().find(|chunks| chunks.way == way) else {
                continue;
            };
            let points = if way.is_some() { walls.space.points } else { 2 };
            let mut seen = [vec![1.0_f32; count], vec![1.0_f32; count]];
            gather(inputs, walls, level, chunks, points, &mut seen, &mut even);
            if let Some(way) = way {
                for (seen, height) in seen.iter_mut().zip(heights) {
                    for caster in &inputs.casters {
                        shade(inputs, caster, way, height, seen, &mut even);
                    }
                }
            }
            for (sums, seen) in planes.iter_mut().zip(&seen) {
                for (sum, seen) in sums.iter_mut().zip(seen) {
                    for (sum, color) in sum.iter_mut().zip(color) {
                        *sum += seen * color;
                    }
                }
            }
        }
        SkyLevel { planes, even }
    }
}

/// The first and last chunk along each axis that a field has tiles in.
fn chunk_span(inputs: &SkyInputs) -> ([i64; 2], [i64; 2]) {
    let first = inputs.origin.map(|value| value.div_euclid(CHUNK));
    let last = [0, 1]
        .map(|axis| (inputs.origin[axis] + i64::from(inputs.size[axis]) - 1).div_euclid(CHUNK));
    (first, last)
}

/// Lays a level's chunks out over the field, working out those not kept.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn gather(
    inputs: &SkyInputs,
    walls: &Walls<'_>,
    level: i16,
    chunks: &mut Chunks,
    points: usize,
    seen: &mut [Vec<f32>; 2],
    even: &mut [bool],
) {
    let steps = inputs.steps;
    let [across, down] = inputs.size.map(|side| side as usize);
    let width = across * steps;
    let side = CHUNK as usize * points;
    let (first, last) = chunk_span(inputs);
    for (y, x) in (first[1]..=last[1]).flat_map(|y| (first[0]..=last[0]).map(move |x| (y, x))) {
        let key = (level, x, y);
        if !chunks.kept.contains_key(&key) {
            let values = chunks.trace(walls, key);
            chunks.kept.insert(key, values);
        }
        let values = &chunks.kept[&key];
        for (row, column) in (0..CHUNK).flat_map(|row| (0..CHUNK).map(move |column| (row, column)))
        {
            let tile = [x * CHUNK + column, y * CHUNK + row];
            let [left, top] = [0, 1].map(|axis| tile[axis] - inputs.origin[axis]);
            if left < 0 || top < 0 || left >= across as i64 || top >= down as i64 {
                continue;
            }
            let (left, top) = (left as usize, top as usize);
            for (plane, seen) in seen.iter_mut().enumerate() {
                let start =
                    plane * side * side + row as usize * points * side + column as usize * points;
                let value = |x: usize, y: usize| match values.as_slice() {
                    [all] => *all,
                    values => values[start + y * side + x],
                };
                let corners = [
                    value(0, 0),
                    value(points - 1, 0),
                    value(0, points - 1),
                    value(points - 1, points - 1),
                ];
                for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                    let value = if points == steps {
                        value(x, y)
                    } else {
                        let [right, below] = [x, y].map(|step| step as f32 / (steps - 1) as f32);
                        let [a, b, c, d] = corners;
                        let (top, bottom) = (a + (b - a) * right, c + (d - c) * right);
                        top + (bottom - top) * below
                    };
                    seen[(top * steps + y) * width + left * steps + x] = value;
                    if value.to_bits() != corners[0].to_bits() {
                        even[top * across + left] = false;
                    }
                }
            }
        }
    }
}

/// Takes the light an object stops from a plane at a height. The object is
/// round, and its shadow does not fall on itself.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn shade(
    inputs: &SkyInputs,
    caster: &Caster,
    way: Way,
    height: f32,
    seen: &mut [f32],
    even: &mut [bool],
) {
    if caster.top <= height || caster.strength <= 0.0 {
        return;
    }
    let steps = inputs.steps;
    let [x, y, up] = climbing(way.toward);
    let level = (x * x + y * y).sqrt();
    // How far along the way the object begins and ends.
    let farthest = if level > 0.0 {
        SHADOW_REACH / level
    } else {
        f32::INFINITY
    };
    let begin = ((caster.bottom - height) / up).clamp(0.0, farthest);
    let end = ((caster.top - height) / up).min(farthest);
    let blur = |along: f32| 0.1 + way.softness * along;
    let wide = caster.radius + blur(end);
    // Tiles from the field's first.
    let center: [f32; 2] =
        std::array::from_fn(|axis| (caster.center[axis] - inputs.origin[axis] as f64) as f32);
    let sides: [(usize, usize); 2] = std::array::from_fn(|axis| {
        let way = [x, y][axis];
        let ends = [center[axis] - begin * way, center[axis] - end * way];
        let bound = |value: f32| value.floor().clamp(0.0, inputs.size[axis] as f32) as usize;
        let first = bound(ends[0].min(ends[1]) - wide);
        let last = bound(ends[0].max(ends[1]) + wide + 1.0);
        (first, last)
    });
    let width = inputs.size[0] as usize * steps;
    for (row, column) in (sides[1].0..sides[1].1)
        .flat_map(|row| (sides[0].0..sides[0].1).map(move |column| (row, column)))
    {
        for (below, right) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
            let at = |tile: usize, step: usize| tile as f32 + step as f32 / (steps - 1) as f32;
            let [east, south] = [center[0] - at(column, right), center[1] - at(row, below)];
            // The object is nearest to the way from here at this point.
            let along = if level > 0.0 {
                ((east * x + south * y) / (level * level)).clamp(begin, end)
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
            let own = (east * east + south * south).sqrt();
            let falls = eased((own - caster.radius * 0.5) / (caster.radius * 0.5 + 0.2));
            let index = (row * steps + below) * width + column * steps + right;
            seen[index] *= 1.0 - stopped * falls * caster.strength;
            even[row * inputs.size[0] as usize + column] = false;
        }
    }
}
