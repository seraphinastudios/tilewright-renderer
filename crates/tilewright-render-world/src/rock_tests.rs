// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::*;
use crate::{ObjectFace, Projection, Shape, ShapePlace, TextureRef, shape_faces};
use std::collections::BTreeMap;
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

    /// `#` rock, `r` rock on ground 24 px higher, `B` a block, `S`, `E` and `C` thin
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
                b'.' => open(0.0),
                b'#' => rock(0.0, HEIGHT),
                b'r' => rock(24.0, HEIGHT + 24.0),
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
            dye: [1.0; 3],
            limit: 2.0,
            ground: Vec::new(),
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
            // Points move by up to a third of a tile, so look that far around.
            let beside = [from, to].map(|[x, y, _]| {
                let own = self.at([x.div_euclid(UNIT), y.div_euclid(UNIT)]).floor;
                let near = [[-1, -1], [1, -1], [-1, 1], [1, 1]].map(|[a, b]| {
                    let away = UNIT * 36 / 100;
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
                let near = near.into_iter().fold(f32::MIN, f32::max);
                // A cut corner stands on its own tile's ground.
                if near == f32::MIN { own } else { near }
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
            match dice.roll(if round % 3 == 0 { 16 } else { 10 }) {
                0..=5 => rock(floor, floor + HEIGHT),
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

/// Rock on low ground climbs to its neighbour on high ground within its own tile.
#[test]
fn rock_on_a_step_in_the_ground_is_joined() {
    let map = Map::drawn(&["....", "rr##", "...."]);
    map.assert_whole("a step in the ground");
    let top = |at: [i64; 2], x: f32| {
        let mut heights: Vec<_> = map
            .surface(at)
            .into_iter()
            .flatten()
            .map(|corner| {
                #[allow(clippy::cast_precision_loss)]
                let [across, _, up] = corner.map(|value| value as f32);
                (across / 4_096.0 - x, up / 64.0)
            })
            .filter(|(away, _)| away.abs() < 0.2)
            .map(|(_, up)| up)
            .collect();
        heights.sort_by(f32::total_cmp);
        heights[heights.len() - 1]
    };
    assert!(top([0, 1], 1.0) > 66.0 && top([2, 1], 2.0) > 66.0);
    assert!(top([2, 1], 3.0) < 60.0 && top([3, 1], 3.0) < 60.0);
}

/// Points that touch only rock have their foot on the lowest ground there, which
/// all tiles around them know, and not on that of the tile that asks.
#[test]
fn rock_on_a_step_is_joined_below_a_much_higher_one() {
    let mut map = Map::new([4, 52], |at| match at {
        [1, 49] => rock(24.0, HEIGHT),
        [1, 50] => rock(0.0, HEIGHT),
        [2, 49 | 50] => rock(0.0, 200.0),
        _ => open(0.0),
    });
    (map.grain, map.roughness) = (4, 2.0);
    map.assert_whole("a step below higher rock");
}

/// A cliff's top goes on in the ground behind it, with no gap between the two.
#[test]
fn rock_meets_ground_as_high_as_its_top() {
    let map = Map::new([5, 3], |[_, y]| match y {
        0 => open(HEIGHT),
        1 => rock(0.0, HEIGHT),
        _ => open(0.0),
    });
    map.assert_whole("a cliff below a plateau");
    let rock = Rock::new(&map.shape([2, 1], 0.0), [2, 1], 1_881);
    let tops = rock
        .patches(&[])
        .into_iter()
        .flat_map(|patch| patch.corners);
    let (behind, front): (Vec<_>, Vec<_>) = tops
        .map(|corner| corner.at)
        .filter(|at| !(UNIT / 4..UNIT * 5 / 8).contains(&at[1]))
        .partition(|at| at[1] < UNIT / 4);
    let level = 50 * FINE;
    assert!(behind.iter().all(|at| at[1..] == [0, level]), "{behind:?}");
    assert!(front.iter().all(|at| at[2] < level), "{front:?}");
}

/// Seen from above, a side to the east lies behind the top wherever both are
/// on one pixel; otherwise the parts of a cut corner that face away would show.
#[test]
fn the_top_covers_the_east_side_seen_from_above() {
    let map = Map::drawn(&["#...", "##..", "###.", "####"]);
    for (projection, first) in [
        (Projection::TopDown { tile_size: 32 }, true),
        (ISOMETRIC, false),
    ] {
        for tile in [[1, 1], [2, 2]] {
            let shape = Shape::Rock(Box::new(map.shape(tile, 0.0)));
            let faces = shape_faces(&ShapePlace { tile, projection }, &[shape]).unwrap();
            let top = faces.iter().position(|face| face.wall_top).unwrap();
            // Its cut side, lit at the corner it lost.
            let east = faces
                .iter()
                .rposition(|face| !face.wall_top && face.light_tile == [1, -1]);
            assert_eq!(east.unwrap() < top, first, "{tile:?} in {projection:?}");
        }
    }
}

/// Ground of a rock's tile may be drawn after the rock beside it, as at the edge
/// of raised ground. So both stay on the tiles' edge up to that ground.
#[test]
fn rocks_at_the_edge_of_raised_ground_meet_on_its_corner() {
    let map = Map::drawn(&["rr", ".."]);
    for at in map.rocks() {
        let corner = [UNIT, UNIT, 24 * FINE - BLEED];
        let mut points = map.surface(at).into_iter().flatten();
        assert!(points.any(|point| point == corner), "{at:?}");
    }
}

/// Somebody may stand right beside rock, so it takes no room from the ground there.
#[test]
fn rock_never_reaches_over_the_ground_beside_it() {
    let mut dice = Dice(11);
    for round in 0..60 {
        let mut map = Map::new([10, 10], |_| {
            if dice.roll(2) == 0 {
                rock(0.0, HEIGHT)
            } else {
                open(0.0)
            }
        });
        map.grain = [1, 2, 4][round % 3];
        map.roughness = [1.0, 2.0, 0.0][round / 3 % 3];
        for [x, y, _] in map
            .rocks()
            .into_iter()
            .flat_map(|at| map.surface(at))
            .flatten()
        {
            // A point on a line belongs to the tiles on both sides.
            let over = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[a, b]| {
                map.at([(x - a).div_euclid(UNIT), (y - b).div_euclid(UNIT)])
                    .kind
            });
            assert!(over.contains(&RockKind::Rock), "{x} {y} in map {round}");
        }
    }
}

/// Beside something flat, rock ends in the plane of the tile's edge.
#[test]
fn rock_beside_masonry_and_doors_is_flat() {
    let map = Map::drawn(&["#S.", "..#", "#B#", "..C"]);
    map.assert_whole("masonry");
    let ends = |at: [i64; 2], x: f32, y: [f32; 2]| {
        map.faces(at)
            .iter()
            .flat_map(|face| face.corners)
            .filter(|corner| (corner[0] - x).abs() < 0.3 && y.contains(&corner[1]))
            .map(|corner| corner[0])
            .collect::<Vec<_>>()
    };
    let block = ends([0, 2], 1.0, [0.0, 0.5]);
    assert!(
        block.len() > 2 && block.iter().all(|x| *x == 1.0),
        "{block:?}"
    );
    // Where the wall's end stands; its other corner is free.
    let faces = map.faces([0, 0]);
    let points = || faces.iter().flat_map(|face| face.corners);
    assert!(points().any(|[x, y, up]| [x, y] == [1.0, 1.0] && up == HEIGHT));
    // Rock shows above a block, down to its top and no lower.
    let sides: Vec<_> = map.faces([0, 2]);
    let east = sides.iter().filter(|face| face.light_tile == [1, 0]);
    let lowest = east
        .flat_map(|face| face.corners)
        .map(|corner| corner[2])
        .fold(f32::MAX, f32::min);
    assert_eq!(lowest, 29.0);
}

#[test]
fn storeys_of_rock_meet_without_a_groove() {
    let rows = ["##.", "#..", "###"];
    let storey = |level: u8| {
        let mut map = Map::drawn(&rows);
        for tile in &mut map.tiles {
            if tile.kind == RockKind::Rock {
                tile.top = HEIGHT;
                tile.above = level == 0;
                tile.below = level == 1;
            }
        }
        map
    };
    let base = f32::from(1_u8) * HEIGHT;
    let ring = |level: u8, at: [i64; 2]| {
        let map = storey(level);
        let shape = map.shape(at, 0.0);
        let shape = RockShape {
            base: if level == 0 { 0.0 } else { base },
            ..shape
        };
        let mut points: Vec<_> = Rock::new(&shape, at, 1_881)
            .patches(&SIDES)
            .iter()
            .filter(|patch| patch.side.is_some())
            .flat_map(|patch| patch.corners)
            .map(|corner| corner.at)
            .filter(|at| at[2] == 50 * FINE)
            .collect();
        points.sort_unstable();
        points.dedup();
        points
    };
    for at in storey(0).rocks() {
        let lower = ring(0, at);
        assert!(lower.len() >= 3, "{at:?}");
        assert_eq!(lower, ring(1, at), "{at:?}");
    }
}

/// Its own ring of neighbours is all a rock looks at.
#[test]
fn a_change_reaches_the_nine_tiles_around_it() {
    let before = Map::drawn(&["#######", "#..#..#", "#.###.#", "#..#..#", "#######"]);
    let mut after = Map::drawn(&["#######", "#..#..#", "#.###.#", "#..#..#", "#######"]);
    after.tiles[2 * 7 + 3] = open(0.0);
    after.assert_whole("after the change");
    for at in after.rocks() {
        let near = (at[0] - 3).abs() <= 1 && (at[1] - 2).abs() <= 1;
        assert_eq!(before.faces(at) != after.faces(at), near, "{at:?}");
    }
}

/// Beyond the map's edge may be ground or more rock, which shows no side.
#[test]
fn the_edge_of_a_map_is_what_the_caller_says() {
    let map = Map::drawn(&["##", "##"]);
    let sides = |shape: &RockShape| {
        let faces = build([1, 1], shape).unwrap();
        faces
            .iter()
            .filter(|face| face.light_tile != [0, 0])
            .count()
    };
    let mut shape = map.shape([1, 1], 0.0);
    assert!(sides(&shape) >= 8);
    shape.around = [rock(0.0, HEIGHT); 9];
    assert_eq!(sides(&shape), 0);
}

#[test]
fn rock_stays_near_its_tile_and_within_its_budget() {
    let mut dice = Dice(9);
    let mut map = Map::new([16, 16], |_| {
        if dice.roll(5) < 2 {
            rock(0.0, HEIGHT)
        } else {
            open(0.0)
        }
    });
    for (roughness, grain, most) in [(1.0, 2, 14.0), (2.0, 2, 14.0), (2.0, 4, 60.0)] {
        (map.roughness, map.grain) = (roughness, grain);
        let mut count = 0;
        for at in map.rocks() {
            let faces = map.faces(at);
            count += faces.len();
            for face in &faces {
                assert!(face.corners.iter().all(|[x, y, up]| {
                    [x, y].iter().all(|at| (-0.35..=1.35).contains(*at))
                        && (-1.0..=65.0).contains(up)
                }));
                for normal in face.normals {
                    let size: f32 = normal.iter().map(|value| value * value).sum();
                    assert!((size - 1.0).abs() < 1.0e-4, "{normal:?}");
                }
            }
        }
        #[allow(clippy::cast_precision_loss)]
        let mean = count as f64 / map.rocks().len() as f64;
        assert!(mean < most, "{mean} faces a tile in grain {grain}");
    }
}

/// Art that lies flat on the screen runs on from face to face. Without a
/// margin faces are cut, and the pieces show the same.
#[test]
fn art_runs_on_and_is_cut_where_it_has_no_margin() {
    let map = Map::drawn(&["##", "#."]);
    for (repeat, margin) in [([256.0; 2], [64.0; 2]), ([23.0, 17.0], [0.0; 2])] {
        for at in map.rocks() {
            let shape = RockShape {
                repeat,
                margin,
                ..map.shape(at, 0.0)
            };
            let faces = build(at, &shape).unwrap();
            for face in &faces {
                for (corner, uv) in face.corners.iter().zip(face.uvs) {
                    #[allow(clippy::cast_precision_loss)]
                    let [x, y] = [0, 1].map(|axis| corner[axis] + at[axis] as f32);
                    let seen = [(x - y) * 24.0, (x + y) * 12.0 - corner[2]];
                    for axis in 0..2 {
                        let shown = uv[axis] * (repeat[axis] + margin[axis]);
                        let turns = (seen[axis] - shown) / repeat[axis];
                        assert!((turns - turns.round()).abs() < 1.0e-3, "{turns}");
                    }
                }
            }
        }
    }
}

/// A tile far out in the world has bumps too, and shares them.
#[test]
fn rock_far_away_is_as_exact() {
    let map = Map::drawn(&["##", "##"]);
    let far = crate::MAXIMUM_TILE_COORDINATE - 2;
    let edge = |at: [i64; 2], x: f32| {
        let [column, row] = at;
        let faces = build([column + far, row - far], &map.shape(at, 0.0)).unwrap();
        let mut points: Vec<_> = faces
            .iter()
            .flat_map(|face| face.corners)
            .filter(|corner| (corner[0] - x).abs() < 0.1)
            .map(|[across, y, up]| [across - x, y, up].map(f32::to_bits))
            .collect();
        points.sort_unstable();
        points.dedup();
        points
    };
    let left = edge([0, 1], 1.0);
    assert!(left.len() > 3);
    assert_eq!(left, edge([1, 1], 0.0));
}

/// Only corners of a staircase are cut: by all if both sides end after one tile,
/// by half if one of them goes on.
#[test]
fn corners_of_staircases_are_cut() {
    let cut = |rows: &[&str], at| {
        let map = Map::drawn(rows);
        let cut = Rock::new(&map.shape(at, 0.0), at, 1_881).cut;
        cut.map(|cut| (cut.way, cut.strength))
    };
    let stairs = ["###", "##.", "#.."];
    assert_eq!(cut(&stairs, [1, 1]), Some(([1, 1], CUT)));
    assert_eq!(cut(&["###", ".##", "..#"], [1, 1]), Some(([-1, 1], CUT)));
    assert_eq!(cut(&["#..", "##.", "###"], [1, 1]), Some(([1, -1], CUT)));
    assert_eq!(cut(&["..#", ".##", "###"], [1, 1]), Some(([-1, -1], CUT)));
    // One tile thick.
    assert_eq!(cut(&["#..", "##.", ".##"], [1, 1]), Some(([1, -1], CUT)));
    // Steps of two tiles.
    assert_eq!(cut(&["###", "##.", "..."], [1, 1]), Some(([1, 1], CUT / 2)));
    for whole in [
        ["...", ".#.", "..."], // A pillar,
        [".#.", ".#.", "..."], // the end of a wall,
        ["##.", "##.", "..."], // a right-angled corner,
        ["###", "##B", "#.."], // and masonry, other ground and a straight
        ["###", "##2", "#.."], // wall beside it.
        ["###", "###", "..."],
    ] {
        assert_eq!(cut(&whole, [1, 1]), None, "{whole:?}");
    }
    let map = Map::drawn(&stairs);
    let foot = map
        .surface([1, 1])
        .into_iter()
        .flatten()
        .filter(|at| at[2] < 0);
    let farthest = foot.map(|[x, y, _]| x + y - 2 * UNIT).max().unwrap();
    // Both sides start at the line, one tile from the corner across.
    assert!((UNIT..UNIT * 13 / 10).contains(&farthest), "{farthest}");
}

/// Along the view, a cut wall has far sides that turn towards the viewer.
#[test]
fn far_sides_are_built_only_where_they_are_seen() {
    let far = |map: &Map| {
        let faces = map.rocks().into_iter().flat_map(|at| map.faces(at));
        faces
            .filter(|face| {
                let [x, y, _] = face.normals[0];
                !face.wall_top && x + y < 0.0
            })
            .count()
    };
    let slope = Map::new(
        [12, 12],
        |[x, y]| {
            if x <= y { rock(0.0, HEIGHT) } else { open(0.0) }
        },
    );
    let all = slope.rocks().into_iter().map(|at| {
        let patches = Rock::new(&slope.shape(at, 0.0), at, 1_881).patches(&SIDES[..1]);
        patches.iter().filter(|patch| patch.side.is_some()).count()
    });
    let (seen, all) = (far(&slope), all.sum::<usize>());
    assert!(seen > 10 && seen < all, "{seen} of {all}");
    assert_eq!(
        far(&Map::drawn(&["......", ".####.", ".####.", "......"])),
        0
    );
}

/// The two halves of the tile that show the ground in front, if they may be seen,
/// come first.
#[test]
fn rock_brings_the_ground_below_its_sides() {
    let map = Map::drawn(&["#B#", "##2", "#r."]);
    let shape = |at: [i64; 2]| RockShape {
        dye: [2.0, 1.0, 0.5],
        limit: 1.5,
        ground: vec![art(), art()],
        ..map.shape(at, map.at(at).floor)
    };
    for (at, sides) in [
        ([0, 0], vec![]),
        ([2, 0], vec![Side::East]),
        ([1, 1], vec![]),
        ([0, 2], vec![Side::South]),
        ([1, 2], vec![Side::South, Side::East]),
    ] {
        let faces = build(at, &shape(at)).unwrap();
        let grounds = sides.len() * 2;
        for (index, face) in faces.iter().enumerate() {
            if index < grounds {
                let side = sides[index / 2];
                assert_eq!((face.side, face.light_tile), (Some(side), side.next()));
                assert_eq!((face.tint, face.limit), ([1.0; 3], 2.0));
                assert_eq!(face.normals, [[0.0, 0.0, 1.0]; 4]);
                assert!(face.corners.iter().all(|corner| corner[2] == 0.0));
                // Past the back edges, as art does, but not past the front ones.
                let [low, high] = [f32::min, f32::max].map(|pick| {
                    let sides = face
                        .corners
                        .iter()
                        .flat_map(|corner| [corner[0], corner[1]]);
                    sides.reduce(pick).unwrap()
                });
                assert!((-0.05..-0.03).contains(&low) && high == 1.0);
            } else {
                assert_eq!((face.tint, face.limit), ([2.0, 1.0, 0.5], 1.5));
                assert_eq!(face.side.is_none(), face.wall_top);
                let light = face.side.map_or([0, 0], Side::next);
                assert_eq!(face.light_tile, light);
            }
        }
        // Nothing else changes, and rock that goes on below has no ground.
        let mut bare = shape(at);
        bare.ground.clear();
        assert_eq!(build(at, &bare).unwrap(), faces[grounds..]);
        let mut storey = shape(at);
        storey.around[4].below = true;
        assert!(build(at, &storey).unwrap()[0].normals != [[0.0, 0.0, 1.0]; 4]);
    }
}

/// Seen from above, nothing hides the ground beside the west side.
#[test]
fn rock_seen_from_above_brings_the_ground_to_the_west_too() {
    let map = Map::drawn(&[".#.", ".#.", ".#."]);
    let shape = RockShape {
        ground: vec![art()],
        ..map.shape([1, 1], 0.0)
    };
    let grounds = |projection| {
        let place = ShapePlace {
            tile: [1, 1],
            projection,
        };
        let faces = shape_faces(&place, &[Shape::Rock(Box::new(shape.clone()))]).unwrap();
        let level = faces.into_iter().filter(|face| !face.wall_top);
        level
            .filter(|face| face.normals == [[0.0, 0.0, 1.0]; 4])
            .map(|face| (face.side, face.light_tile))
            .collect::<Vec<_>>()
    };
    let east = (Some(Side::East), [1, 0]);
    let above = Projection::TopDown { tile_size: 48 };
    assert_eq!(grounds(above), [(None, [-1, 0]), east]);
    let isometric = Projection::Isometric {
        tile_width: 96,
        tile_height: 48,
    };
    assert_eq!(grounds(isometric), [east]);
}

/// Every machine must build the same bytes.
#[test]
fn the_same_rock_has_the_same_bytes_everywhere() {
    let map = Map::drawn(&[
        "##S#r", "#..2.", "#B.##", ".r.#4", "...##", "#..##", "##..#",
    ]);
    let mut sum = 0xcbf2_9ce4_8422_2325_u64;
    for at in map.rocks() {
        for face in map.faces(at) {
            let floats = face.corners.iter().chain(&face.normals).flatten();
            for value in floats.chain(face.uvs.iter().flatten()).chain(&face.shade) {
                sum = (sum ^ u64::from(value.to_bits())).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    assert_eq!(sum, 0x3233_d51e_64b5_bf9e, "{sum:#x}");
}

#[test]
fn values_out_of_range_are_refused() {
    let shape = Map::drawn(&["#"]).shape([0, 0], 0.0);
    assert!(build([0, 0], &shape).is_ok());
    let mut open_middle = shape.clone();
    open_middle.around[4].kind = RockKind::Open;
    let mut steep = shape.clone();
    steep.around[0].floor = f32::NAN;
    for wrong in [
        open_middle,
        steep,
        RockShape {
            grain: 0,
            ..shape.clone()
        },
        RockShape {
            grain: 3,
            ..shape.clone()
        },
        RockShape {
            roughness: 2.5,
            ..shape.clone()
        },
        RockShape {
            roughness: f32::NAN,
            ..shape.clone()
        },
        RockShape {
            base: f32::INFINITY,
            ..shape.clone()
        },
        RockShape {
            soften: 1.5,
            ..shape.clone()
        },
        RockShape {
            top_shade: -1.0,
            ..shape.clone()
        },
        RockShape {
            repeat: [0.0, 9.0],
            ..shape.clone()
        },
        RockShape {
            margin: [-1.0, 0.0],
            ..shape.clone()
        },
        RockShape {
            dye: [1.0, 2.5, 1.0],
            ..shape.clone()
        },
        RockShape {
            limit: f32::NAN,
            ..shape.clone()
        },
        RockShape {
            ground: vec![art(); 5],
            ..shape.clone()
        },
    ] {
        assert_eq!(build([0, 0], &wrong), Err(Error::InvalidValue));
    }
    // Heights at the ends of what is allowed make faces that are allowed.
    let place = ShapePlace {
        tile: [0, 0],
        projection: Projection::Isometric {
            tile_width: 128,
            tile_height: 64,
        },
    };
    for (floor, top) in [(0.0, 8_192.0), (-8_192.0, 0.0)] {
        let mut high = shape.clone();
        high.around = [open(floor); 9];
        high.around[4] = rock(0.0, top);
        let faces = shape_faces(&place, &[Shape::Rock(Box::new(high))]).unwrap();
        let mut heights = faces.iter().flat_map(|face| face.corners).map(|at| at[2]);
        assert!(heights.all(|up| up.abs() <= 8_192.0), "{floor} to {top}");
    }
    // Far too many rows are refused before they are built.
    let place = ShapePlace {
        tile: [0, 0],
        projection: Projection::TopDown { tile_size: 1 },
    };
    let mut tall = shape;
    tall.around[4].top = 8_192.0;
    let error = shape_faces(&place, &[Shape::Rock(Box::new(tall))]);
    assert_eq!(
        error,
        Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
    );
}
