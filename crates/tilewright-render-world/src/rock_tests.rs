// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::*;
use crate::{ObjectFace, Projection, Shape, ShapePlace, TextureRef, shape_faces};
use std::collections::{BTreeMap, BTreeSet};
use tilewright_scene::{Digest256, ResourceId};

const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 48,
    tile_height: 24,
};
const SIDES: [Side; 4] = [Side::North, Side::East, Side::South, Side::West];
const HEIGHT: f32 = 50.0;

fn art() -> ShapeArt {
    ShapeArt {
        texture: TextureRef {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256([7; 32]),
            width: 64,
            height: 64,
        },
        rect: None,
    }
}

const fn open(floor: f32) -> RockTile {
    RockTile {
        kind: RockKind::Open,
        floor,
        top: 0.0,
        above: false,
        below: false,
    }
}

const fn rock(floor: f32, top: f32) -> RockTile {
    RockTile {
        kind: RockKind::Rock,
        top,
        ..open(floor)
    }
}

/// A small world; heights are above its lowest ground. Outside is ground.
struct Map {
    size: [i64; 2],
    tiles: Vec<RockTile>,
    grain: u8,
    roughness: f32,
}

impl Map {
    fn new(size: [i64; 2], tile: impl FnMut([i64; 2]) -> RockTile) -> Self {
        let places = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| [x, y]));
        Self {
            size,
            tiles: places.map(tile).collect(),
            grain: 2,
            roughness: 1.0,
        }
    }

    /// `#` rock, `h` rock of half the height, `B` a block, `S`, `E` and `C` thin
    /// walls; a digit is ground that many times 8 px high.
    fn drawn(rows: &[&str]) -> Self {
        let size = [rows[0].len(), rows.len()].map(|side| i64::try_from(side).unwrap());
        Self::new(size, |[x, y]| {
            let [x, y] = [x, y].map(|at| usize::try_from(at).unwrap());
            let kind = |kind| RockTile {
                kind,
                top: 30.0,
                ..open(0.0)
            };
            match rows[y].as_bytes()[x] {
                b'#' => rock(0.0, HEIGHT),
                b'h' => rock(0.0, HEIGHT / 2.0),
                b'B' => kind(RockKind::Block),
                b'S' => kind(RockKind::South),
                b'E' => kind(RockKind::East),
                b'C' => kind(RockKind::Corner),
                digit => open(f32::from(digit - b'0') * 8.0),
            }
        })
    }

    fn at(&self, [x, y]: [i64; 2]) -> RockTile {
        if x < 0 || y < 0 || x >= self.size[0] || y >= self.size[1] {
            open(0.0)
        } else {
            self.tiles[usize::try_from(y * self.size[0] + x).unwrap()]
        }
    }

    fn places(&self) -> Vec<[i64; 2]> {
        let [width, height] = self.size;
        (0..height)
            .flat_map(|y| (0..width).map(move |x| [x, y]))
            .collect()
    }

    fn rocks(&self) -> Vec<[i64; 2]> {
        let mut places = self.places();
        places.retain(|at| self.at(*at).kind == RockKind::Rock);
        places
    }

    /// The shape of a rock whose object stands `base` above the lowest ground.
    fn shape(&self, [x, y]: [i64; 2], base: f32) -> RockShape {
        RockShape {
            around: std::array::from_fn(|index| {
                let index = i64::try_from(index).unwrap();
                let tile = self.at([x + index % 3 - 1, y + index / 3 - 1]);
                RockTile {
                    floor: tile.floor - base,
                    top: tile.top - base,
                    ..tile
                }
            }),
            grain: self.grain,
            roughness: self.roughness,
            base,
            soften: 0.25,
            top_shade: 0.75,
            art: art(),
            repeat: [256.0; 2],
            margin: [64.0; 2],
        }
    }

    /// All corners of a rock's surface, its far sides too, in the world.
    fn surface(&self, at: [i64; 2]) -> Vec<[[i64; 3]; 4]> {
        // Each rock hangs on its own ground, as objects do.
        let shape = self.shape(at, self.at(at).floor);
        Rock::new(&shape, at, 1_881)
            .patches(&SIDES)
            .iter()
            .map(|patch| {
                patch
                    .corners
                    .map(|Vertex { at: [x, y, up], .. }| [x + at[0] * UNIT, y + at[1] * UNIT, up])
            })
            .collect()
    }

    /// Fails if the surface of all rocks has a hole. Each edge of a face must be
    /// that of another one, the other way round, unless it lies no higher than
    /// what else stands there: ground or a block.
    fn assert_whole(&self, what: &str) {
        let mut edges = BTreeMap::<_, i32>::new();
        // What stands at a point before it moves is not known here, but it moves
        // by less than half a tile.
        for at in self.rocks() {
            for corners in self.surface(at) {
                for index in 0..4 {
                    let (from, to) = (corners[index], corners[(index + 1) % 4]);
                    if from != to {
                        let (key, way) = if from < to {
                            ((from, to), 1)
                        } else {
                            ((to, from), -1)
                        };
                        *edges.entry(key).or_default() += way;
                    }
                }
            }
        }
        for ((from, to), count) in edges {
            let beside = [from, to].map(|[x, y, _]| {
                let near = [[-1, -1], [1, -1], [-1, 1], [1, 1]].map(|[a, b]| {
                    let away = UNIT * 28 / 100;
                    let at = [
                        (x + a * away).div_euclid(UNIT),
                        (y + b * away).div_euclid(UNIT),
                    ];
                    let tile = self.at(at);
                    match tile.kind {
                        RockKind::Rock => f32::MIN,
                        RockKind::Block => tile.top,
                        _ => tile.floor,
                    }
                });
                near.into_iter().fold(f32::MIN, f32::max)
            });
            #[allow(clippy::cast_possible_truncation)]
            let stands = (beside[0].min(beside[1]) * 64.0) as i64;
            assert!(
                count == 0 || from[2].max(to[2]) <= stands,
                "{what}: {count} at {from:?} to {to:?}, above {stands}"
            );
        }
    }

    fn faces(&self, at: [i64; 2]) -> Vec<ObjectFace> {
        let shape = self.shape(at, self.at(at).floor);
        build(at, &shape).unwrap()
    }
}

fn build(tile: [i64; 2], shape: &RockShape) -> Result<Vec<ObjectFace>, Error> {
    let place = ShapePlace {
        tile,
        projection: ISOMETRIC,
    };
    shape_faces(&place, &[Shape::Rock(Box::new(shape.clone()))])
}

/// Numbers that look random, from 0 to `below`.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, below: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(0x5851_f42d_4c95_7f2d)
            .wrapping_add(0x1405_7b7e_f767_814f);
        (self.0 >> 33) % below
    }
}

/// All 256 neighbourhoods of a rock, each in a place of its own. The rocks
/// around have other neighbours again, so each is built from another view.
#[test]
fn all_neighbourhoods_share_their_points() {
    for grain in [1, 2, 4] {
        for around in 0..256_u32 {
            let mut map = Map::new([5, 5], |[x, y]| {
                let ring = [
                    [1, 1],
                    [2, 1],
                    [3, 1],
                    [1, 2],
                    [3, 2],
                    [1, 3],
                    [2, 3],
                    [3, 3],
                ];
                let there = match ring.iter().position(|at| *at == [x, y]) {
                    Some(bit) => around >> bit & 1 == 1,
                    None => [x, y] == [2, 2] || (x * 3 + y * 5 + i64::from(around)) % 3 == 0,
                };
                if there { rock(0.0, HEIGHT) } else { open(0.0) }
            });
            map.grain = grain;
            map.assert_whole(&format!("neighbourhood {around} in grain {grain}"));
        }
    }
}

#[test]
fn random_maps_have_no_holes() {
    let mut dice = Dice(5);
    for round in 0..160 {
        let mut map = Map::new([12, 12], |_| {
            let floor = [0.0, 0.0, 6.0, 12.0, 24.0, 48.0]
                [usize::try_from(dice.roll(if round % 2 == 0 { 1 } else { 6 })).unwrap()];
            let high = if dice.roll(4) == 0 {
                HEIGHT / 2.0
            } else {
                HEIGHT
            };
            match dice.roll(if round % 3 == 0 { 16 } else { 10 }) {
                0..=5 => rock(floor, floor + high),
                10 | 11 => RockTile {
                    kind: RockKind::Block,
                    top: floor + 40.0,
                    ..open(floor)
                },
                12 => RockTile {
                    kind: RockKind::South,
                    ..open(floor)
                },
                13 => RockTile {
                    kind: RockKind::East,
                    ..open(floor)
                },
                14 => RockTile {
                    kind: RockKind::Corner,
                    ..open(floor)
                },
                _ => open(floor),
            }
        });
        map.grain = [1, 2, 4][round % 3];
        map.roughness = [1.0, 2.0, 0.0, 0.5][round % 4];
        map.assert_whole(&format!("map {round}"));
    }
}
