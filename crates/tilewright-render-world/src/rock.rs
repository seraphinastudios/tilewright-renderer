// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Natural rock: the surface of one tile of it, from the 3 × 3 tiles around.
//!
//! Every point follows from its place in the world and from what stands on the
//! tiles that touch it or lie within three quarters of a tile, which all tiles
//! that share the point know. So neighbours meet exactly, without seeing each
//! other's result.
//!
//! Points are whole numbers: [`UNIT`] a tile on the ground and [`FINE`] an art
//! pixel up, so every machine gives the same. Normals use `+`, `-`, `*`, `/`
//! and square roots, which every machine rounds alike.

use super::{
    Builder, Error, Look, MAXIMUM_FACE_HEIGHT, MAXIMUM_OBJECT_FACES, Point, SLACK, ShapeArt, Side,
    heights_ok, positive, shades_ok,
};

/// Most squares a rock has along each side of its tile.
pub const MAXIMUM_ROCK_GRAIN: u8 = 4;

/// Most [`RockShape::roughness`].
pub const MAXIMUM_ROCK_ROUGHNESS: f32 = 2.0;

/// Most pictures of ground a rock may have.
pub const MAXIMUM_ROCK_GROUNDS: usize = 4;

/// How far a rock's base may lie from where its pattern starts, in art pixels.
const MAXIMUM_BASE: f32 = 1_048_576.0;

/// Steps a tile on the ground.
const UNIT: i64 = 4_096;
/// Steps an art pixel up.
const FINE: i64 = 64;
/// How far rock stands back from the edge of its tiles on average, so that its
/// bumps have room.
const BACK: i64 = 500;
const SLOWS: i64 = 600;
/// How far out the line of a cut corner lies, between its inward corners, which
/// fill up by 635, and a straight wall.
const CUT_ROUND: i64 = 300;
/// How far a corner is cut towards that line, to 256: 0.85. On the line itself
/// it would leave half a tile of ground that nobody can walk on.
const CUT: i64 = 218;
/// How far a foot reaches below its ground, as [`super::SEAM_BLEED_PX`].
const BLEED: i64 = FINE;
/// What surrounds a point is looked at in quarters of a tile, this many away.
const QUARTERS: i64 = 4;
const REACH: i64 = 3;
/// How much a quarter counts, by how far away it is.
const WEIGHTS: [i64; 3] = [59, 51, 35];
/// All weights around a point together.
const WHOLE: i64 = 4 * (59 + 51 + 35) * (59 + 51 + 35);

/// What stands on a tile, for the rock on it or beside it.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RockKind {
    /// Ground.
    #[default]
    Open,
    Rock,
    /// Something flat that fills its tile, such as masonry. Rock beside it
    /// keeps to the tile's edge, and shows above its top.
    Block,
    /// Ground with a thin wall or a door on its edge at tile y + 1, as
    /// [`super::WallShape::south`]. Rock at its ends is flat there.
    South,
    /// The same on the edge at tile x + 1.
    East,
    /// The same on both.
    Corner,
}

/// One tile of the nine a [`RockShape`] knows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RockTile {
    pub kind: RockKind,
    /// Its ground, in art pixels above the base of the rock's own object.
    pub floor: f32,
    /// The top of rock or a block, in the same way. Where rocks of two heights
    /// meet, the lower one climbs to the higher one within its own tile.
    pub top: f32,
    /// Rock that goes on in the storey above: its top is level and its rim
    /// sharp, so that the rock above stands on it without a groove.
    pub above: bool,
    /// Rock that goes on in the storey below: it has no wider foot.
    pub below: bool,
}

/// Natural rock that fills its tile: a wall of a cave, a cliff or a pillar. It
/// shows its top and its sides towards the viewer, each beside something lower.
///
/// It draws back from the ground beside it, by up to a third of a tile, and never
/// reaches over that ground. Where rock runs diagonally over the tiles, it cuts
/// their outward corners, so that they show a slanting wall and not a staircase.
/// How far follows from its place in the world, so it repeats nowhere, and
/// neighbours of the same grain and roughness make one surface.
///
/// Only the tiles around a changed one change with it.
#[derive(Clone, Debug, PartialEq)]
pub struct RockShape {
    /// The tiles around, row by row from (x − 1, y − 1); the middle one is the
    /// rock's own, and must be rock. All neighbours must be told the same about
    /// a tile, to 1/64 of an art pixel.
    pub around: [RockTile; 9],
    /// Squares along each side: 1, 2 or [`MAXIMUM_ROCK_GRAIN`]. 2 gives about
    /// 10 faces a tile.
    pub grain: u8,
    /// 1 is natural rock and 0 only rounds corners; at most
    /// [`MAXIMUM_ROCK_ROUGHNESS`].
    pub roughness: f32,
    /// Art pixels its object's base lies above where the rock's pattern starts:
    /// the ground's height and that of the storeys below, so that rocks on
    /// other ground meet.
    pub base: f32,
    /// How much darker its sides are at the foot than at the top, 0–1.
    pub soften: f32,
    /// Brightness of the top; sides have 1.
    pub top_shade: f32,
    /// Lies on it as the viewer sees it, so it never stretches.
    pub art: ShapeArt,
    /// Art pixels on screen before the art repeats.
    pub repeat: [f32; 2],
    /// Art pixels on screen that the art goes on after that, as it starts. Faces
    /// that fit are not cut where the art repeats.
    pub margin: [f32; 2],
    /// As [`super::Material::dye`]. Per side there is nothing: rock is round where
    /// its sides meet, and would show a line there.
    pub dye: [f32; 3],
    /// As [`super::Material::limit`].
    pub limit: f32,
    /// The pictures of the ground on the rock's own tile, the lowest first, at
    /// most [`MAXIMUM_ROCK_GROUNDS`]: level ground, as [`crate::Anchor::Ground`]
    /// draws it there without a pivot. Of ground over several tiles seen from
    /// above, the part on this tile. In isometric views, at least a sixteenth as
    /// wide and as high as the tile. Where the rock draws back, they show in the
    /// light of the ground in front; without them that strip has the rock's own light.
    pub ground: Vec<ShapeArt>,
}

impl RockTile {
    /// Whether a quarter of the tile is filled, and by something flat.
    fn fills(&self, [x, y]: [i64; 2]) -> (bool, bool) {
        let [east, south] = [x, y].map(|at| at == QUARTERS - 1);
        match self.kind {
            RockKind::Open => (false, false),
            RockKind::Rock => (true, false),
            RockKind::Block => (true, true),
            RockKind::South => (south, south),
            RockKind::East => (east, east),
            RockKind::Corner => (south || east, south || east),
        }
    }
}

impl RockShape {
    pub(super) fn valid(&self) -> bool {
        self.around[4].kind == RockKind::Rock
            && self
                .around
                .iter()
                .all(|tile| heights_ok(&[tile.floor, tile.top]))
            && matches!(self.grain, 1 | 2 | MAXIMUM_ROCK_GRAIN)
            && (0.0..=MAXIMUM_ROCK_ROUGHNESS).contains(&self.roughness)
            && self.base.abs() <= MAXIMUM_BASE
            && (0.0..=1.0).contains(&self.soften)
            && shades_ok(&[self.top_shade])
            && positive(&self.repeat)
            && shades_ok(&self.dye)
            && shades_ok(&[self.limit])
            && self.ground.len() <= MAXIMUM_ROCK_GROUNDS
            && self
                .margin
                .iter()
                .all(|margin| margin.is_finite() && *margin >= 0.0)
    }
}

/// Mixes whole numbers into one from −4,096 to 4,095.
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)] // Any bits will do.
fn scatter(at: [i64; 3], salt: u64) -> i64 {
    let mut mixed = salt;
    for value in at {
        mixed = (mixed ^ value as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        mixed ^= mixed >> 29;
    }
    mixed = mixed.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed >> 51) as i64 - 4_096
}

/// Smooth noise from −4,096 to 4,095, with a value of its own each [`UNIT`].
fn noise(at: [i64; 3], salt: u64) -> i64 {
    let first = at.map(|value| value.div_euclid(UNIT));
    let part = at.map(|value| ease(value.rem_euclid(UNIT)));
    let mix = |a: i64, b: i64, part: i64| a + (((b - a) * part) >> 12);
    let [x, y, z] = first;
    let edge = |y: i64, z: i64| {
        mix(
            scatter([x, y, z], salt),
            scatter([x + 1, y, z], salt),
            part[0],
        )
    };
    let face = |z: i64| mix(edge(y, z), edge(y + 1, z), part[1]);
    mix(face(z), face(z + 1), part[2])
}

/// From 0 to 4,096, slow at both ends.
const fn ease(part: i64) -> i64 {
    (part * part * (3 * 4_096 - 2 * part)) >> 24
}

/// What surrounds a point of the grid, and what follows from it for all of the
/// rock above and below the point.
#[derive(Clone, Copy, Debug)]
struct Spot {
    /// Quarters of a tile, in the world.
    at: [i64; 2],
    /// The way out of the rock and its length; no way if that is 0.
    way: [i64; 2],
    length: i64,
    /// How far corners fill up (above 0) or draw in, in [`UNIT`]s.
    round: i64,
    /// How much it may move, to 4,096: nothing beside something flat.
    free: i64,
    /// How far a cut corner moves it, in [`UNIT`]s.
    cut: [i64; 2],
    /// Quarters to the nearest place that is not filled, up to [`REACH`].
    deep: i64,
    /// Height of the rock, before its lumps.
    top: i64,
    /// The lowest and highest ground that touches it, or a block's top; the
    /// rock's own ground counts for the highest, and for the lowest where
    /// nothing else touches it.
    foot: i64,
    ground: i64,
    /// The lowest ground there, the rock's own too.
    under: i64,
    above: bool,
    below: bool,
}

impl Spot {
    #[allow(clippy::cast_precision_loss)] // Far below 2^52.
    fn outward(&self) -> [f64; 2] {
        self.way.map(|way| {
            if self.length == 0 {
                0.0
            } else {
                way as f64 / self.length as f64
            }
        })
    }
}

/// A point of the surface: [`UNIT`]s from the tile's first corner, then
/// [`FINE`] steps above where patterns start.
#[derive(Clone, Copy, Debug)]
struct Vertex {
    at: [i64; 3],
    normal: [f64; 3],
    /// 0 at the rock's foot to 1 at its top.
    up: f64,
}

/// A point of the line that sides share where they meet. It is known by its
/// height before it moves, and is the last if it is on the rock's top.
#[derive(Clone, Copy, Debug)]
struct Knot {
    height: i64,
    last: bool,
    vertex: Vertex,
}

/// A piece of the surface. A triangle repeats its last corner.
#[derive(Clone, Copy, Debug)]
struct Patch {
    /// `None` for the top.
    side: Option<Side>,
    corners: [Vertex; 4],
}

struct Rock {
    tile: [i64; 2],
    kinds: [RockTile; 9],
    floors: [i64; 9],
    tops: [i64; 9],
    /// Heights as long as a tile's side is seen.
    tall: i64,
    /// Heights between two rows of points.
    row: i64,
    /// Quarters between two points.
    step: i64,
    /// To 256.
    rough: i64,
    cut: Option<Cut>,
}

/// An outward corner of a staircase of rock, which stands for a slanting wall.
/// It is drawn back towards the line between the inward corners beside it. All
/// points that move are the tile's own, so no neighbour has to know.
#[derive(Clone, Copy, Debug)]
struct Cut {
    /// The way from the tile's middle to the corner: 1 or -1 along each axis.
    way: [i64; 2],
    /// How far towards the line, to 256.
    strength: i64,
}

impl Cut {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to 8.
    fn new(kinds: &[RockTile; 9], floors: &[i64; 9]) -> Option<Self> {
        let index = |[x, y]: [i64; 2]| (4 + x + 3 * y) as usize;
        let rock = |at| kinds[index(at)].kind == RockKind::Rock;
        // The ground of the tile shows then, so it has to go on beside it.
        let open = |at| {
            let kind = kinds[index(at)].kind;
            kind != RockKind::Rock && kind != RockKind::Block && floors[index(at)] == floors[4]
        };
        [[-1, -1], [1, -1], [-1, 1], [1, 1]]
            .into_iter()
            .find(|[x, y]| {
                [[*x, 0], [0, *y], [*x, *y]].into_iter().all(open) && rock([-x, 0]) && rock([0, -y])
            })
            .and_then(|[x, y]| {
                // Sides that end in an inward corner after this one tile.
                let ends = i64::from(rock([x, -y])) + i64::from(rock([-x, y]));
                (ends > 0).then(|| Self {
                    way: [x, y],
                    strength: CUT * ends / 2,
                })
            })
    }

    /// Where a point lies from the two open sides, in quarters, unless it is
    /// shared with another tile.
    fn inside(&self, at: [i64; 2]) -> Option<[i64; 2]> {
        let [a, b] = [0, 1].map(|axis| {
            if self.way[axis] > 0 {
                QUARTERS - at[axis]
            } else {
                at[axis]
            }
        });
        (a < QUARTERS && b < QUARTERS).then_some([a, b])
    }

    /// How far a point moves along each axis, in [`UNIT`]s. The outline moves in
    /// proportion to its way to the line, and the top behind it makes room.
    fn moves(&self, [a, b]: [i64; 2]) -> i64 {
        let quarters = if a == 0 || b == 0 {
            4 * (QUARTERS - a - b).max(0)
        } else {
            (2 * QUARTERS - a - b) * (QUARTERS - a.max(b)).min(2)
        };
        quarters * self.strength * (UNIT / QUARTERS) / (8 * 256)
    }
}

impl Rock {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // Checked before.
    fn new(shape: &RockShape, tile: [i64; 2], tall: i64) -> Self {
        let height =
            |value: f32| ((f64::from(shape.base) + f64::from(value)) * FINE as f64).round() as i64;
        let row = if shape.grain == MAXIMUM_ROCK_GRAIN {
            22
        } else {
            37
        };
        let floors = shape.around.map(|tile| height(tile.floor));
        Self {
            tile,
            cut: Cut::new(&shape.around, &floors),
            kinds: shape.around,
            floors,
            tops: shape.around.map(|tile| height(tile.top)),
            tall,
            row: (tall * row / 64).max(1),
            step: QUARTERS / i64::from(shape.grain),
            rough: (f64::from(shape.roughness) * 256.0).round() as i64,
        }
    }

    /// The tile that a quarter lies on, both from the rock's own tile.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to 8.
    const fn index([x, y]: [i64; 2]) -> usize {
        ((y + QUARTERS) / QUARTERS * 3 + (x + QUARTERS) / QUARTERS) as usize
    }

    /// The tiles that touch a point.
    fn touching([x, y]: [i64; 2]) -> [usize; 4] {
        [[x - 1, y - 1], [x, y - 1], [x - 1, y], [x, y]].map(Self::index)
    }

    /// The height of what is not rock on a tile.
    const fn surface(&self, index: usize) -> Option<i64> {
        match self.kinds[index].kind {
            RockKind::Rock => None,
            RockKind::Block => Some(self.tops[index]),
            _ => Some(self.floors[index]),
        }
    }

    /// The highest rock around a corner of the tile.
    fn corner(&self, at: [i64; 2]) -> i64 {
        let rocks = Self::touching(at).into_iter();
        rocks
            .filter(|index| self.kinds[*index].kind == RockKind::Rock)
            .map(|index| self.tops[index])
            .max()
            .unwrap_or(self.tops[4])
    }

    /// How high rock stands at a point: its tiles' corners, and between those a
    /// broken slope. A point on an edge depends on that edge's corners alone.
    fn height(&self, [x, y]: [i64; 2]) -> i64 {
        let world = self.world([x, y]);
        let (mut sum, mut low, mut high) = (0, i64::MAX, i64::MIN);
        for (at, part) in [
            ([0, 0], (QUARTERS - x) * (QUARTERS - y)),
            ([QUARTERS, 0], x * (QUARTERS - y)),
            ([0, QUARTERS], (QUARTERS - x) * y),
            ([QUARTERS, QUARTERS], x * y),
        ] {
            if part > 0 {
                let height = self.corner(at);
                sum += part * height;
                (low, high) = (low.min(height), high.max(height));
            }
        }
        let broken = scatter([world[0], world[1], 4], 21) * (high - low) / 16_384;
        sum / (QUARTERS * QUARTERS) + broken * self.rough / 256
    }

    const fn world(&self, [x, y]: [i64; 2]) -> [i64; 2] {
        [self.tile[0] * QUARTERS + x, self.tile[1] * QUARTERS + y]
    }

    fn spot(&self, at: [i64; 2]) -> Spot {
        let [x, y] = at;
        let (mut filled, mut way) = (0, [0; 2]);
        let (mut flat, mut deep) = (REACH, REACH);
        let away = |by: i64| by.max(-by - 1);
        let weight = |by: i64| match away(by) {
            0 => WEIGHTS[0],
            1 => WEIGHTS[1],
            _ => WEIGHTS[2],
        };
        for down in -REACH..REACH {
            for across in -REACH..REACH {
                let quarter = [x + across, y + down];
                let place = quarter.map(|value| value.rem_euclid(QUARTERS));
                let (fills, even) = self.kinds[Self::index(quarter)].fills(place);
                let apart = away(across).max(away(down));
                if even {
                    flat = flat.min(apart);
                }
                if fills {
                    let weight = weight(across) * weight(down);
                    filled += weight;
                    way[0] -= weight * (2 * across + 1);
                    way[1] -= weight * (2 * down + 1);
                } else {
                    deep = deep.min(apart);
                }
            }
        }
        let mut length = (way[0] * way[0] + way[1] * way[1]).isqrt();
        let mut round = (2 * filled - WHOLE) * 1_270 / WHOLE;
        let free = ease(flat * UNIT / REACH);
        let mut moves = [0; 2];
        if let Some((cut, inside)) = self.cut.and_then(|cut| Some((cut, cut.inside(at)?))) {
            // On the line it would be a point of a straight wall.
            round += (CUT_ROUND - round) * cut.strength / 256;
            moves = cut.way.map(|way| -way * cut.moves(inside) * free / 4_096);
            for (way, out) in way.iter_mut().zip(cut.way) {
                *way += (out * length * 181 / 256 - *way) * cut.strength / 256;
            }
            length = (way[0] * way[0] + way[1] * way[1]).isqrt();
        }
        let touching = Self::touching(at);
        let around = touching.iter().filter_map(|index| self.surface(*index));
        let foot = around.clone().min();
        let floors = touching.iter().map(|index| self.floors[*index]);
        let under = floors.clone().min().unwrap_or(self.floors[4]);
        let rocks = |goes_on: fn(&RockTile) -> bool| {
            touching
                .iter()
                .map(|index| &self.kinds[*index])
                .all(|tile| tile.kind != RockKind::Rock || goes_on(tile))
        };
        Spot {
            at: self.world(at),
            way,
            // As good as none where rocks touch only at a corner.
            length: if length < 5_184 { 0 } else { length },
            round,
            free,
            cut: moves,
            deep,
            top: self.height(at),
            foot: foot.unwrap_or(under),
            under,
            ground: floors.chain(around).max().unwrap_or(self.floors[4]),
            above: rocks(|tile| tile.above),
            below: rocks(|tile| tile.below),
        }
    }

    /// The bumps at a place in the world, in [`UNIT`]s.
    fn bumps(&self, [x, y]: [i64; 2], height: i64) -> i64 {
        let up = height * UNIT / self.tall;
        let big = noise([x * 70 / 64, y * 70 / 64, up * 51 / 64], 1);
        let middle = noise([x * 173 / 64 + 9 * UNIT, y * 173 / 64, up * 141 / 64], 2);
        (big * 532 + middle * 348) >> 12
    }

    /// How far out the surface lies at a height above a spot, in [`UNIT`]s,
    /// without its smallest bumps.
    fn out(&self, spot: &Spot, aside: [i64; 2], height: i64) -> i64 {
        // Where the foot ends and the rim starts. Neither reaches the other end,
        // where another storey may go on.
        let far = (self.tall * 17 / 10).min(spot.top - spot.foot).max(1);
        let near = |away: i64| UNIT - away.clamp(0, far) * UNIT / far;
        let place = [0, 1].map(|axis| spot.at[axis] * UNIT / QUARTERS + aside[axis]);
        let part = |product: i64| product >> 12;
        let mut out = self.bumps(place, height);
        if !spot.below {
            let near = near(height - spot.foot);
            out += part(part(near * near) * near) / 10;
        }
        if !spot.above {
            let near = near(spot.top - height);
            out -= part(near * near) / 20;
        }
        out * self.rough / 256
    }

    /// Where the outline lies at a height above a spot, from the tile.
    fn outline(&self, spot: &Spot, height: i64) -> [i64; 2] {
        let small = scatter([spot.at[0], spot.at[1], height], 3) * 115 / 4_096;
        let out = self.out(spot, [0; 2], height) + (small - BACK) * self.rough / 256 + spot.round;
        // Never over the ground beside it, which somebody may stand on: up to
        // there it slows down, so that it does not end in a plane.
        let left = (SLOWS - out).max(0);
        let out = if left > 2 * SLOWS {
            out
        } else {
            -(left * left) / (4 * SLOWS)
        };
        let mut out = out.max(-1_400) * spot.free / 4_096;
        // Rock that drew back from ground higher than what is under it, or from
        // the end of a step, would open a gap there.
        if spot.ground > spot.under && height <= spot.ground + FINE {
            out = 0;
        }
        self.moved(spot, out)
    }

    fn moved(&self, spot: &Spot, out: i64) -> [i64; 2] {
        [0, 1].map(|axis| {
            let at = (spot.at[axis] - self.tile[axis] * QUARTERS) * UNIT / QUARTERS;
            if spot.length == 0 {
                at
            } else {
                at + spot.cut[axis] + spot.way[axis] * out / spot.length
            }
        })
    }

    /// The point of the rock's top above a spot.
    #[allow(clippy::cast_precision_loss)] // Far below 2^52.
    fn crown(&self, spot: &Spot) -> Vertex {
        let place = spot.at.map(|at| at * UNIT / QUARTERS);
        let lump = |[x, y]: [i64; 2]| noise([x * 83 / 64, y * 83 / 64, UNIT / 2], 5) * 488;
        let [x, y] = spot.at;
        let scaled =
            |value: i64| ((value * self.tall) >> 24) * self.rough / 256 * spot.free / 4_096;
        let ([across, down], up) = if spot.deep == 0 {
            let drop = 418 * 4_096 + noise([place[0] * 2, place[1] * 2, 2 * UNIT], 7) * 348;
            (self.outline(spot, spot.top), -scaled(drop))
        } else {
            let own = lump(place) + scatter([x, y, 1], 6) * 174;
            let out = self.out(spot, [0; 2], spot.top) * (3 - spot.deep) / 4;
            let mut at = self.moved(spot, out * spot.free / 4_096);
            for (salt, at) in [8, 9].into_iter().zip(&mut at) {
                let jitter = scatter([x, y, 2], salt) * 123 / 4_096;
                *at += jitter * self.rough / 256 * spot.free / 4_096;
            }
            (at, scaled(own))
        };
        // Ground as high as the rock runs on into its top, without a broken rim.
        let height = if spot.above || spot.ground >= spot.top {
            spot.top
        } else {
            spot.top + up
        };
        // It leans away from the lumps, and outwards at the rim.
        let slope: [f64; 2] = std::array::from_fn(|axis| {
            let ends = [-512, 512].map(|by| {
                let mut at = place;
                at[axis] += by;
                scaled(lump(at))
            });
            (ends[0] - ends[1]) as f64 / self.tall as f64 * 4.0
        });
        let lean = if spot.deep == 0 { 0.7 } else { 0.0 };
        let way = spot.outward().map(|way| way * lean);
        Vertex {
            at: [across, down, height],
            normal: unit([way[0] + slope[0], way[1] + slope[1], 1.0]),
            up: 1.0,
        }
    }

    /// The point of the rock's side at a height above a spot.
    #[allow(clippy::cast_precision_loss)] // Far below 2^52.
    fn side(&self, spot: &Spot, height: i64) -> Vertex {
        let [across, down] = self.outline(spot, height);
        let way = spot.outward();
        let free = spot.free as f64 / 4_096.0;
        // An eighth of a tile to both sides, along the outline and up.
        let along = [-way[1], way[0]];
        let [left, right] = [-512.0, 512.0].map(|by| {
            #[allow(clippy::cast_possible_truncation)]
            let aside = along.map(|along| (along * by).round() as i64);
            self.out(spot, aside, height)
        });
        let [low, high] = [-1, 1].map(|by| self.out(spot, [0; 2], height + by * self.tall / 8));
        let turn = (left - right) as f64 / 1_024.0 * free;
        let lean = (low - high) as f64 / 1_024.0 * free;
        let whole = (spot.top - spot.foot).max(1) as f64;
        Vertex {
            at: [across, down, height],
            normal: unit([way[0] + along[0] * turn, way[1] + along[1] * turn, lean]),
            up: ((height - spot.foot) as f64 / whole).clamp(0.0, 1.0),
        }
    }

    /// The points above a spot from its lowest ground to the rock's top. Where
    /// other ground, rock's own too, or a block touches it higher up, it has a
    /// point too.
    fn column(&self, spot: &Spot, at: [i64; 2]) -> Vec<Knot> {
        let mut floors: Vec<_> = Self::touching(at)
            .into_iter()
            .map(|index| self.surface(index).unwrap_or(self.floors[index]))
            .filter(|floor| *floor < spot.top)
            .collect();
        floors.sort_unstable();
        floors.dedup();
        let apart = self.row / 4;
        let bleed = if spot.below { 0 } else { BLEED };
        let mut knots: Vec<_> = floors
            .iter()
            .map(|floor| {
                let mut vertex = self.side(spot, *floor);
                vertex.at[2] -= bleed;
                Knot {
                    height: *floor,
                    last: false,
                    vertex,
                }
            })
            .collect();
        if let Some(first) = floors.first() {
            let mut height = (first.div_euclid(self.row) + 1) * self.row;
            while height < spot.top - apart {
                if floors.iter().all(|floor| (floor - height).abs() > apart) {
                    let vertex = self.side(spot, height);
                    knots.push(Knot {
                        height,
                        last: false,
                        vertex,
                    });
                }
                height += self.row;
            }
        }
        knots.sort_by_key(|knot| knot.height);
        knots.push(Knot {
            height: spot.top,
            last: true,
            vertex: self.crown(spot),
        });
        knots
    }

    /// Whether its own ground may show in front of a side, and goes on there no
    /// higher.
    fn shows_ground(&self, side: Side) -> bool {
        let beside = match side {
            Side::East => 5,
            Side::West => 3,
            _ => 7,
        };
        !self.kinds[4].below
            && !matches!(self.kinds[beside].kind, RockKind::Rock | RockKind::Block)
            && self.floors[beside] <= self.floors[4]
    }

    /// Whether the rock needs no more rows than an object may have faces.
    fn bounded(&self) -> bool {
        let heights = self.tops.iter().chain(&self.floors);
        let (low, high) = heights.fold((i64::MAX, i64::MIN), |(low, high), height| {
            (low.min(*height), high.max(*height))
        });
        usize::try_from((high - low) / self.row).is_ok_and(|rows| rows <= MAXIMUM_OBJECT_FACES)
    }

    /// The surface from back to front: the top, then each side from its left end
    /// as seen from outside, and downwards.
    fn patches(&self, sides: &[Side]) -> Vec<Patch> {
        let grain = QUARTERS / self.step;
        let place = |x: i64, y: i64| [x * self.step, y * self.step];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0 to 24.
        let index = |x: i64, y: i64| (y * (grain + 1) + x) as usize;
        let spots: Vec<_> = (0..=grain)
            .flat_map(|y| (0..=grain).map(move |x| place(x, y)))
            .map(|at| self.spot(at))
            .collect();
        let crowns: Vec<_> = spots.iter().map(|spot| self.crown(spot)).collect();
        let mut patches = Vec::new();
        for (x, y) in (0..grain).flat_map(|y| (0..grain).map(move |x| (x, y))) {
            patches.push(Patch {
                side: None,
                corners: [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)]
                    .map(|(x, y)| crowns[index(x, y)]),
            });
        }
        for side in sides {
            let beside = match side {
                Side::North => 1,
                Side::East => 5,
                Side::South => 7,
                Side::West => 3,
            };
            let Some(floor) = self.surface(beside) else {
                continue;
            };
            let columns: Vec<_> = (0..=grain)
                .map(|along| {
                    let [x, y] = match side {
                        Side::North => [grain - along, 0],
                        Side::East => [grain, grain - along],
                        Side::South => [along, grain],
                        Side::West => [0, along],
                    };
                    let mut knots = self.column(&spots[index(x, y)], place(x, y));
                    knots.retain(|knot| knot.last || knot.height >= floor);
                    knots
                })
                .collect();
            let mut strips: Vec<_> = columns
                .windows(2)
                .map(|pair| strip(*side, &pair[0], &pair[1]))
                .collect();
            if *side == Side::East {
                // From the back, which is its right end.
                strips.reverse();
            }
            patches.extend(strips.into_iter().flatten());
        }
        patches
    }
}

/// The side between two lines of points, downwards. Where only one of them has a
/// point, a triangle keeps the other whole.
fn strip(side: Side, left: &[Knot], right: &[Knot]) -> Vec<Patch> {
    let (mut a, mut b) = (0, 0);
    let mut patches = Vec::new();
    while a + 1 < left.len() || b + 1 < right.len() {
        let (up_a, up_b) = (left.get(a + 1), right.get(b + 1));
        let (go_a, go_b) = match (up_a, up_b) {
            (Some(up_a), Some(up_b)) if up_a.last && up_b.last => (true, true),
            (Some(up_a), Some(up_b)) => (up_a.height <= up_b.height, up_b.height <= up_a.height),
            (up_a, up_b) => (up_a.is_some(), up_b.is_some()),
        };
        let (low_a, low_b) = (left[a].vertex, right[b].vertex);
        a += usize::from(go_a);
        b += usize::from(go_b);
        let (high_a, high_b) = (left[a].vertex, right[b].vertex);
        patches.push(Patch {
            side: Some(side),
            corners: match (go_a, go_b) {
                (true, true) => [high_a, high_b, low_b, low_a],
                (true, false) => [high_a, low_b, low_a, low_a],
                _ => [low_a, high_b, low_b, low_b],
            },
        });
    }
    patches.reverse();
    patches
}

fn unit(way: [f64; 3]) -> [f64; 3] {
    let length = way.iter().map(|value| value * value).sum::<f64>().sqrt();
    if length < SLACK {
        way
    } else {
        way.map(|value| value / length)
    }
}

/// The way a patch looks as a whole, for which `up` heights are a tile.
#[allow(clippy::cast_precision_loss)] // Far below 2^52.
fn look(corners: &[Vertex; 4], up: f64) -> [f64; 3] {
    let between = |from: usize, to: usize| -> [f64; 3] {
        std::array::from_fn(|axis| {
            let size = if axis == 2 { up } else { UNIT as f64 };
            (corners[to].at[axis] - corners[from].at[axis]) as f64 / size
        })
    };
    let (a, b) = (between(3, 1), between(0, 2));
    unit([
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ])
}

impl Builder {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(super) fn rock(&mut self, shape: &RockShape) -> Result<(), Error> {
        // Seen from above, up is drawn as long as along the ground. Otherwise
        // the viewer looks down by 30°.
        let [across, down] = self.step[0];
        let tall = if down == 0.0 { across } else { across * 1.225 };
        let tile = [self.tile[0], -self.tile[1] - 1.0].map(|value| value as i64);
        let rock = Rock::new(shape, tile, ((tall * FINE as f64) as i64).clamp(1, 1 << 24));
        if !rock.bounded() {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
        let base = f64::from(shape.base);
        // Lumps and the foot reach a little past the heights that are allowed.
        let limit = f64::from(MAXIMUM_FACE_HEIGHT);
        // Seen from above, nothing hides the ground to the west.
        for side in [Side::West, Side::South, Side::East] {
            if rock.shows_ground(side) && (side != Side::West || down == 0.0) {
                for art in &shape.ground {
                    self.ground(*art, side, f64::from(shape.around[4].floor))?;
                }
            }
        }
        // Where a cut corner lies along the view, bumps turn some of a far side
        // towards the viewer. Those come first, as everything else covers them.
        // Seen from above, the east side is beside the top as the west one is,
        // and where the two meet on screen, a level top is always the nearer one.
        let mut patches = rock.patches(&[Side::North, Side::West, Side::East, Side::South]);
        let far = |patch: &Patch| matches!(patch.side, Some(Side::North | Side::West));
        patches.retain(|patch| !far(patch) || self.faces_viewer(patch));
        let beside = |patch: &Patch| down == 0.0 && patch.side == Some(Side::East);
        patches.sort_by_key(|patch| !far(patch) && !beside(patch));
        // A corner cut to a slanting wall is lit in front of that, at the corner it
        // lost: a lamp's light gets there from all places in front of the wall and
        // from no other. Its own south and east sides may lie behind the lamp.
        let slant = rock.cut.filter(|cut| cut.strength == CUT);
        let slant = slant.map(|cut| cut.way.map(|way| way as i8));
        for patch in patches {
            let own = look(&patch.corners, rock.tall as f64);
            let points = patch.corners.map(|corner| {
                let [x, y] = [0, 1].map(|axis| corner.at[axis] as f64 / UNIT as f64);
                let up = corner.at[2] as f64 / FINE as f64;
                Point {
                    at: [x, y, (up - base).clamp(-limit, limit)],
                    uv: self.seen(shape.repeat, [x, y], up),
                    // A little of each patch's own way keeps its edges visible.
                    normal: unit(std::array::from_fn(|axis| {
                        corner.normal[axis] * 0.75 + own[axis] * 0.25
                    })),
                    shade: match patch.side {
                        None => f64::from(shape.top_shade),
                        Some(_) => 1.0 - f64::from(shape.soften) * (1.0 - corner.up),
                    },
                    foot: false,
                }
            });
            // Of a far side one sees a part that nearly faces the side beside it.
            let side = patch.side.map(|side| match side {
                Side::North if rock.surface(5).is_some() => Side::East,
                Side::West if rock.surface(7).is_some() => Side::South,
                side => side,
            });
            let light = side.map_or([0, 0], |side| slant.unwrap_or(side.next()));
            let look = Look {
                dye: shape.dye,
                limit: shape.limit,
                side: side
                    .filter(|side| slant.is_none() && matches!(side, Side::South | Side::East)),
                wall_top: side.is_none(),
                corner_light: side.is_none(),
                ..Look::new(shape.art, light)
            };
            self.lay_seen(look, &points, shape.repeat, shape.margin)?;
        }
        Ok(())
    }

    /// The half of the tile behind a side, as its ground object shows it.
    fn ground(&mut self, art: ShapeArt, side: Side, height: f64) -> Result<(), Error> {
        let pixels = art
            .rect
            .map_or([art.texture.width, art.texture.height], |rect| {
                [rect.width, rect.height]
            });
        let [width, tall] = pixels.map(f64::from);
        // Art of an isometric tile reaches a pixel past its back edges.
        let back = -1.0 / 24.0;
        let beside = if side == Side::East {
            [1.0, back]
        } else {
            [back, 1.0]
        };
        let points = [[back, back], beside, [1.0, 1.0]].map(|[x, y]| {
            let [across, down] = [0, 1].map(|axis| x * self.step[0][axis] + y * self.step[1][axis]);
            let uv = if self.step[0][1] == 0.0 {
                [x, y]
            } else {
                // In the middle, with its lower edge half an art pixel above the
                // tile's front corner.
                let front = 2.0 * self.step[0][1];
                [across / width + 0.5, (down - front + 0.5) / tall + 1.0]
            };
            Point {
                at: [x, y, height],
                uv,
                normal: [0.0, 0.0, 1.0],
                shade: 1.0,
                foot: false,
            }
        });
        let look = Look {
            side: Some(side).filter(|side| *side != Side::West),
            ..Look::new(art, side.next())
        };
        self.push(look, &points, [0.0; 2])?;
        // Ground art may end inside its tile, so what is past its edge counts.
        if let Some(face) = self.faces.last_mut() {
            #[allow(clippy::cast_possible_truncation)]
            let uvs = points.map(|point| point.uv.map(|value| value as f32));
            face.uvs = [uvs[0], uvs[1], uvs[2], uvs[2]];
        }
        Ok(())
    }

    /// Whether some of a patch is seen from outside.
    #[allow(clippy::cast_precision_loss)] // Far below 2^52.
    fn faces_viewer(&self, patch: &Patch) -> bool {
        let [a, b, c, d] = patch.corners.map(|corner| {
            let [x, y] = [0, 1].map(|axis| corner.at[axis] as f64 / UNIT as f64);
            self.seen([1.0; 2], [x, y], corner.at[2] as f64 / FINE as f64)
        });
        let turns = |[a, b, c]: [[f64; 2]; 3]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > SLACK
        };
        turns([a, b, c]) || turns([a, c, d])
    }

    /// Where art that lies flat on the screen is at a point, in repeats.
    fn seen(&self, repeat: [f32; 2], [x, y]: [f64; 2], up: f64) -> [f64; 2] {
        let [tile_x, tile_y] = [self.tile[0], -self.tile[1] - 1.0];
        std::array::from_fn(|axis| {
            let repeat = f64::from(repeat[axis]);
            let [across, down] = [self.step[0][axis], self.step[1][axis]];
            let start = (tile_x * across + tile_y * down).rem_euclid(repeat);
            let rise = if axis == 1 { up } else { 0.0 };
            (start + x * across + y * down - rise) / repeat
        })
    }

    /// Adds a bent face whose art repeats. One that fits into the art and its
    /// margin stays whole; another is cut, and so are its halves.
    #[allow(clippy::cast_possible_truncation)]
    fn lay_seen(
        &mut self,
        look: Look,
        points: &[Point; 4],
        repeat: [f32; 2],
        margin: [f32; 2],
    ) -> Result<(), Error> {
        let ends = [0, 1].map(|axis| {
            let places = points.iter().map(|point| point.uv[axis]);
            let low = places.clone().fold(f64::INFINITY, f64::min);
            (
                (low + SLACK).floor(),
                places.fold(f64::NEG_INFINITY, f64::max),
            )
        });
        let covers = [0, 1].map(|axis| 1.0 + f64::from(margin[axis]) / f64::from(repeat[axis]));
        let first = self.faces.len();
        if (0..2).all(|axis| ends[axis].1 - ends[axis].0 <= covers[axis] + SLACK) {
            let whole = points.map(|point| Point {
                uv: std::array::from_fn(|axis| (point.uv[axis] - ends[axis].0) / covers[axis]),
                ..point
            });
            return self.push(look, &whole, [0.0; 2]);
        }
        let [a, b, c, d] = *points;
        self.lay(look, &[a, b, c])?;
        self.lay(look, &[a, c, d])?;
        for face in &mut self.faces[first..] {
            for uv in &mut face.uvs {
                *uv = std::array::from_fn(|axis| (f64::from(uv[axis]) / covers[axis]) as f32);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "rock_tests.rs"]
mod tests;
