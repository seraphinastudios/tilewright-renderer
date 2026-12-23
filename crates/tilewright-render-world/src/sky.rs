// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Light from the sky: suns and moons whose light comes down past walls and
//! floors, and the glow of the open sky itself.

// Every count here is bounded far below what an i64 or an f32 holds exactly.
#![allow(clippy::cast_possible_wrap, clippy::cast_precision_loss)]

use crate::{
    Projection, Shadow, Wall, WallField, WorldObject,
    light::{NUDGE, SOURCE, beside, edge_samples, in_front, lookups},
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
        // Along the face the light only grazes it.
        if ahead <= -self.softness {
            0.0
        } else {
            in_front(ahead - self.softness, ahead + self.softness)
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
}

/// Samples in view up to which shadows are worked out at every one of them. Past
/// that, they are at the corners of tiles and blend in between.
const MOST_FINE_SAMPLES: usize = 1 << 21;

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
            values: self.kept.get(&(level, x, y)).map_or(&[1.0], Vec::as_slice),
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
    /// Those of them that need [`SkyLevel::edges`].
    pub faced: Vec<i16>,
    /// Every level, with its elevation in art pixels.
    pub storeys: Vec<(i16, f64)>,
    pub walls: BTreeMap<i16, Arc<WallField>>,
}

/// The sky's light on one level, summed as light adds up.
#[derive(Clone, Debug)]
pub(crate) struct SkyLevel {
    /// On the ground and high above it, sample by sample.
    pub planes: [Vec<[f32; 3]>; 2],
    /// The same in front of faces along the edges of each tile, kept as
    /// [`edge_samples`] says; empty if none stand there.
    pub edges: [Vec<[f32; 3]>; 2],
    /// The tiles with the same light all over, on each plane.
    pub even: Vec<bool>,
}

/// What a world keeps of its sky between frames. It only saves work.
#[derive(Clone, Debug, Default)]
pub(crate) struct SkyCache {
    space: Option<Space>,
    walls: BTreeMap<i16, Arc<WallField>>,
    chunks: Vec<Chunks>,
    /// The light past walls alone.
    walled: Option<(SkyInputs, Arc<Vec<SkyLevel>>)>,
    /// The same past these objects too.
    shaded: Option<(Vec<Caster>, Arc<Vec<SkyLevel>>)>,
}

/// Frames in which all the chunks that lights need where they stand next are
/// worked out ahead.
const FRAMES_AHEAD: usize = 120;

/// Fewest chunks worked out ahead in one frame.
const LEAST_AHEAD: usize = 12;

/// Changed tiles past which all shadows are worked out again.
const MOST_CHANGES: usize = 1_024;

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
    /// How many chunks are kept, for all lights.
    #[cfg(test)]
    pub fn kept(&self) -> usize {
        self.chunks.iter().map(|chunks| chunks.kept.len()).sum()
    }

    /// The sky's light on each level in view.
    pub fn levels(&mut self, inputs: &SkyInputs, mut casters: Vec<Caster>) -> Arc<Vec<SkyLevel>> {
        let kept = self.walled.as_ref().filter(|(last, _)| last == inputs);
        let walled = if let Some((_, levels)) = kept {
            Arc::clone(levels)
        } else {
            self.shaded = None;
            self.walled(inputs)
        };
        casters.retain(|caster| caster.reaches(inputs.origin, inputs.size));
        let levels = if casters.is_empty() {
            walled
        } else if let Some((last, levels)) = &self.shaded
            && *last == casters
        {
            Arc::clone(levels)
        } else {
            let levels = Arc::new(self.shaded(inputs, &casters, &walled));
            self.shaded = Some((casters, Arc::clone(&levels)));
            levels
        };
        self.work_ahead(inputs);
        levels
    }

    /// The light that walls and floors leave on each level in view.
    fn walled(&mut self, inputs: &SkyInputs) -> Arc<Vec<SkyLevel>> {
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
        self.walled = Some((inputs.clone(), Arc::clone(&levels)));
        levels
    }

    /// Takes the light that objects stop from each level. Only the tiles under
    /// their shadows take any work.
    fn shaded(&self, inputs: &SkyInputs, casters: &[Caster], walled: &[SkyLevel]) -> Vec<SkyLevel> {
        let mut levels = walled.to_vec();
        let Some(space) = &self.space else {
            return levels;
        };
        let steps = inputs.steps;
        let across = inputs.size[0] as usize;
        let count = across * inputs.size[1] as usize * steps * steps;
        // How much of a light gets past the objects, sample by sample.
        let mut keep = vec![1.0_f32; count];
        let mut under = Under::default();
        for (level, number) in levels.iter_mut().zip(&inputs.levels) {
            let floor = space
                .floors
                .binary_search_by_key(number, |floor| floor.level);
            let Ok(floor) = floor.map(|floor| space.floors[floor]) else {
                continue;
            };
            for (way, color) in inputs.sky.shares() {
                let Some(chunks) = self.chunks.iter().find(|chunks| chunks.way == Some(way)) else {
                    continue;
                };
                for (plane, height) in floor.planes.into_iter().enumerate() {
                    for caster in casters {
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
                        level.even[tile] = false;
                        let (row, column) = (tile / across, tile % across);
                        let place = [(0, column), (1, row)]
                            .map(|(axis, at): (usize, usize)| inputs.origin[axis] + at as i64);
                        let light = chunks
                            .at(*number, place)
                            .samples(space.points, steps, plane);
                        let mut lost_here = [0.0_f32; MOST_SAMPLES];
                        for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                            let index = (row * steps + y) * across * steps + column * steps + x;
                            let lost = light[y * steps + x]
                                * (1.0 - std::mem::replace(&mut keep[index], 1.0));
                            for (sum, color) in level.planes[plane][index].iter_mut().zip(color) {
                                *sum = (*sum - lost * color).max(0.0);
                            }
                            lost_here[y * steps + x] = lost;
                        }
                        if level.edges[plane].is_empty() {
                            continue;
                        }
                        for (axis, from, into) in edge_samples(steps) {
                            let index =
                                (row * steps + into[1]) * across * steps + column * steps + into[0];
                            let lost = lost_here[from[1] * steps + from[0]] * way.in_front(axis);
                            for (sum, color) in level.edges[plane][index].iter_mut().zip(color) {
                                *sum = (*sum - lost * color).max(0.0);
                            }
                        }
                    }
                }
            }
        }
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
        let ahead = inputs.sky.lights.iter().flatten();
        let ahead = ahead.filter_map(SkyLight::ahead).count();
        let chunks = (0..2).fold(inputs.levels.len(), |count, axis| {
            count * usize::try_from(last[axis] - first[axis] + 1).unwrap_or(0)
        });
        let mut left = (ahead * chunks).div_ceil(FRAMES_AHEAD).max(LEAST_AHEAD);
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
        let mut edges = if inputs.faced.binary_search(&level).is_ok() {
            planes.clone()
        } else {
            [Vec::new(), Vec::new()]
        };
        let mut even = vec![true; across * down];
        let open = inputs.sky.open;
        let shares = inputs.sky.shares().map(|(way, color)| (Some(way), color));
        let open = [(None, open.map(|value| value * value))];
        for (way, color) in open.into_iter().chain(shares) {
            if color.iter().all(|value| *value <= 0.0) {
                continue;
            }
            let Some(chunks) = self.chunks.iter_mut().find(|chunks| chunks.way == way) else {
                continue;
            };
            let points = if way.is_some() { walls.space.points } else { 2 };
            let mut seen = [vec![1.0_f32; count], vec![1.0_f32; count]];
            gather(inputs, walls, level, chunks, points, &mut seen, &mut even);
            for (sums, seen) in planes.iter_mut().zip(&seen) {
                for (sum, seen) in sums.iter_mut().zip(seen) {
                    for (sum, color) in sum.iter_mut().zip(color) {
                        *sum += seen * color;
                    }
                }
            }
            // The open sky is on all sides.
            let part = [0, 1].map(|axis| way.map_or(1.0, |way| way.in_front(axis)));
            for (sums, seen) in edges.iter_mut().zip(&seen) {
                if sums.is_empty() {
                    continue;
                }
                for (row, column) in (0..down).flat_map(|row| (0..across).map(move |x| (row, x))) {
                    let place = |[x, y]: [usize; 2]| {
                        (row * steps + y) * across * steps + column * steps + x
                    };
                    for (axis, from, into) in edge_samples(steps) {
                        for (sum, color) in sums[place(into)].iter_mut().zip(color) {
                            *sum += seen[place(from)] * color * part[axis];
                        }
                    }
                }
            }
        }
        SkyLevel {
            planes,
            edges,
            even,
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
    let (first, last) = chunk_span(inputs);
    for (y, x) in (first[1]..=last[1]).flat_map(|y| (first[0]..=last[0]).map(move |x| (y, x))) {
        let key = (level, x, y);
        if !chunks.kept.contains_key(&key) {
            let values = chunks.trace(walls, key);
            chunks.kept.insert(key, values);
        }
        let values = chunks.kept[&key].as_slice();
        for (row, column) in (0..CHUNK).flat_map(|row| (0..CHUNK).map(move |column| (row, column)))
        {
            let tile = [x * CHUNK + column, y * CHUNK + row];
            let [left, top] = [0, 1].map(|axis| tile[axis] - inputs.origin[axis]);
            if left < 0 || top < 0 || left >= across as i64 || top >= down as i64 {
                continue;
            }
            let (left, top) = (left as usize, top as usize);
            let light = TileLight {
                values,
                place: [column as usize, row as usize],
            };
            for (plane, seen) in seen.iter_mut().enumerate() {
                let samples = light.samples(points, steps, plane);
                for (y, x) in (0..steps).flat_map(|y| (0..steps).map(move |x| (y, x))) {
                    let value = samples[y * steps + x];
                    seen[(top * steps + y) * width + left * steps + x] = value;
                    if value.to_bits() != samples[0].to_bits() {
                        even[top * across + left] = false;
                    }
                }
            }
        }
    }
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
