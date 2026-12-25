// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::{
    Anchor, BlockShape, Camera, Cap, EaveShape, Error, Frame, MAXIMUM_OBJECT_FACES, Material,
    MoundShape, ObjectFace, Opening, Pane, Projection, RetainedWorld, Shape, ShapeArt, ShapePlace,
    Side, TextureRef, WallShape, WallSide, WorldObject, WorldView, compile, shape_faces,
};
use tilewright_scene::{Digest256, ResourceId, Sampling, SceneLimits, SemanticId};

const LIMIT: Error = Error::Scene(tilewright_scene::Error::LimitExceeded);
const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 48,
    tile_height: 24,
};
const SOUTH: u64 = 1;
const EAST: u64 = 2;
const TOP: u64 = 3;
const GLASS: u64 = 4;
const WOOD: u64 = 5;

fn art(id: u64) -> ShapeArt {
    ShapeArt {
        texture: TextureRef {
            id: ResourceId(id),
            revision: 1,
            digest: Digest256([7; 32]),
            width: 64,
            height: 64,
        },
        rect: None,
    }
}

/// Repeats every 4 tiles along, 2 down and 64 px up.
fn stone() -> Material {
    Material {
        south: art(SOUTH),
        east: art(EAST),
        top: art(TOP),
        tiles: [4.0, 2.0],
        rise: 64.0,
        ..Material::new(art(SOUTH), 1.0)
    }
}

fn plain(id: u64) -> Material {
    Material {
        south: art(id),
        east: art(id),
        top: art(id),
        tiles: [1.0, 1.0],
        rise: 64.0,
        ..Material::new(art(id), 1.0)
    }
}

fn wall(south: WallSide, east: WallSide) -> WallShape {
    WallShape {
        south,
        east,
        height: 48.0,
        base: 0.0,
        thickness: 0.25,
        material: stone(),
        coping: None,
        cap: None,
        soften: 0.25,
    }
}

fn opening() -> Opening {
    Opening {
        span: [0.25, 0.75],
        heights: [16.0, 40.0],
        arch: 0.0,
        depth: 0.125,
        panes: vec![],
        frame: None,
    }
}

fn block(heights: [f32; 4]) -> BlockShape {
    BlockShape {
        heights,
        south: [0.0; 2],
        east: [0.0; 2],
        base: 0.0,
        material: stone(),
        sides: None,
        shades: [1.0; 4],
        soften: 0.0,
        wall_top: false,
        cap: None,
    }
}

fn try_build(tile: [i64; 2], shapes: &[Shape]) -> Result<Vec<ObjectFace>, Error> {
    let place = ShapePlace {
        tile,
        projection: ISOMETRIC,
    };
    shape_faces(&place, shapes)
}

/// A slope that meets the floor keeps its side's upper edge there: only the
/// foot below it reaches lower.
#[test]
fn a_ramp_leaves_no_gap_above_its_side() {
    let ramp = block([24.0, 24.0, 0.0, 0.0]);
    let faces = try_build([0, 0], &[Shape::Block(ramp)]).unwrap();
    let side: Vec<_> = with(&faces, EAST).iter().map(|face| face.corners).collect();
    let top = with(&faces, SOUTH)
        .iter()
        .flat_map(|face| face.corners)
        .collect::<Vec<_>>();
    assert!(top.contains(&[1.0, 1.0, 0.0]) && top.contains(&[1.0, 0.0, 24.0]));
    assert_eq!(
        side,
        [[
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 24.0],
            [1.0, 0.0, -1.0],
            [1.0, 1.0, -1.0]
        ]]
    );
    // Nor do cuts at the height of the floor bend a side that goes on below.
    let mut deep = block([24.0; 4]);
    deep.south = [-10.0; 2];
    let faces = try_build([0, 0], &[Shape::Block(deep)]).unwrap();
    let lows: Vec<_> = with(&faces, SOUTH)
        .iter()
        .map(|face| face.corners[2][2])
        .collect();
    assert_eq!(lows, [0.0, -10.0]);
}

/// The faces of one shape, with feet at height 0 instead of just below.
fn build(tile: [i64; 2], shape: Shape) -> Vec<ObjectFace> {
    let mut faces = try_build(tile, &[shape]).unwrap();
    for corner in faces.iter_mut().flat_map(|face| &mut face.corners) {
        if corner[2] == -1.0 {
            corner[2] = 0.0;
        }
    }
    faces
}

/// The faces with this art.
fn with(faces: &[ObjectFace], id: u64) -> Vec<ObjectFace> {
    let mut faces = faces.to_vec();
    faces.retain(|face| face.texture.id.0 == id);
    faces
}

/// The area faces cover on the plane of two axes, overlaps counted twice.
fn area(faces: &[ObjectFace], [a, b]: [usize; 2]) -> f32 {
    let of = |face: &ObjectFace| {
        let sum: f32 = (0..4)
            .map(|index| {
                let (p, q) = (face.corners[index], face.corners[(index + 1) % 4]);
                p[a] * q[b] - q[a] * p[b]
            })
            .sum();
        sum.abs() / 2.0
    };
    faces.iter().map(of).sum()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1.0e-3
}

/// Every place where two faces that show the same art meet, or would, shows
/// the same texel: `uv` is one function of the corner, up to whole repeats.
fn pattern(faces: &[ObjectFace], place: impl Fn([f32; 3]) -> [f32; 2]) {
    for face in faces {
        let away: Vec<_> = (0..4)
            .map(|corner| {
                let wanted = place(face.corners[corner]);
                [0, 1].map(|axis| wanted[axis] - face.uvs[corner][axis])
            })
            .collect();
        for one in &away {
            for axis in [0, 1] {
                assert!(close(one[axis], one[axis].round()), "{face:?}");
                assert!(close(one[axis], away[0][axis]), "{face:?}");
            }
        }
    }
}

#[test]
fn a_wall_shows_its_side_its_end_and_its_top() {
    let faces = build([5, 3], Shape::Wall(wall(WallSide::Solid, WallSide::Open)));
    assert_eq!(faces.len(), 3);
    let [side, end, top] = [SOUTH, EAST, TOP].map(|id| with(&faces, id)[0]);
    assert_eq!(
        side.corners,
        [
            [0.0, 1.0, 48.0],
            [1.0, 1.0, 48.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0]
        ]
    );
    // Column 5 is the second of four; the foot is the bottom of the art.
    assert_eq!(
        side.uvs,
        [[0.25, 0.25], [0.5, 0.25], [0.5, 1.0], [0.25, 1.0]]
    );
    assert_eq!(side.normals, [[0.0, 1.0, 0.0]; 4]);
    assert_eq!(side.shade, [1.0, 1.0, 0.75, 0.75]);
    assert_eq!((side.light_tile, end.light_tile), ([0, 1], [1, 0]));
    assert!(close(area(&[end], [1, 2]), 0.25 * 48.0));
    assert!(end.corners.iter().all(|[x, y, _]| *x == 1.0 && *y >= 0.75));
    assert!(close(area(&[top], [0, 1]), 0.25));
    assert_eq!(top.light_tile, [0, 0]);
    // Only its top is marked as one.
    assert_eq!(
        [side, end, top].map(|face| face.wall_top),
        [false, false, true]
    );

    // Its foot covers the ground art that reaches past the tile's edge, without
    // moving its pattern.
    let solid = Shape::Wall(wall(WallSide::Solid, WallSide::Open));
    let foot = try_build([5, 3], &[solid]).unwrap()[0];
    assert_eq!(
        (foot.corners[2], foot.corners[3]),
        ([1.0, 1.0, -1.0], [0.0, 1.0, -1.0])
    );
    assert_eq!(foot.uvs, side.uvs);

    // Also where the pattern repeats at the floor but for rounding.
    for (base, rise) in [(33.6, 11.2), (3.3, 1.1), (0.3, 0.1), (21.0, 7.0)] {
        let mut wall = wall(WallSide::Solid, WallSide::Open);
        (wall.base, wall.material.rise, wall.height) = (base, rise, 2.5 * rise);
        let faces = try_build([5, 3], &[Shape::Wall(wall)]).unwrap();
        let corners = faces.iter().flat_map(|face| face.corners);
        let low = corners.map(|corner| corner[2]).fold(f32::MAX, f32::min);
        assert_eq!(low, -1.0, "{base} {rise}");
    }

    // Where another wall runs on, no end shows.
    let faces = build([5, 3], Shape::Wall(wall(WallSide::Solid, WallSide::Joined)));
    assert!(with(&faces, EAST).is_empty());
    // An outside corner, and the post of an inside one.
    let faces = build([5, 3], Shape::Wall(wall(WallSide::Solid, WallSide::Solid)));
    assert!(close(area(&with(&faces, EAST), [1, 2]), 48.0));
    assert!(close(area(&with(&faces, TOP), [0, 1]), 0.4375));
    let faces = build([5, 3], Shape::Wall(wall(WallSide::Open, WallSide::Open)));
    assert!(close(area(&with(&faces, SOUTH), [0, 2]), 12.0));
    assert!(close(area(&with(&faces, EAST), [1, 2]), 12.0));
    assert!(close(area(&with(&faces, TOP), [0, 1]), 0.0625));
    let tops = |shape| {
        build([5, 3], shape)
            .into_iter()
            .filter(|face| face.wall_top)
    };
    let post = Shape::Wall(wall(WallSide::Joined, WallSide::Joined));
    assert_eq!(tops(post).count(), 1);
    // A sill is none, nor is any part of a block or a mound.
    let window = wall(WallSide::Opening(Box::new(opening())), WallSide::Joined);
    assert!(tops(Shape::Wall(window)).all(|face| face.corners[0][2] == 48.0));
    assert_eq!(tops(Shape::Block(block([48.0; 4]))).count(), 0);
    assert_eq!(tops(Shape::Mound(mound([5, 3], 2))).count(), 0);
}

#[test]
fn walls_mark_all_of_their_tops_and_nothing_else() {
    let up_to = |top| {
        WallSide::Opening(Box::new(Opening {
            heights: [10.0, top],
            ..opening()
        }))
    };
    let sides = [
        WallSide::Open,
        WallSide::Joined,
        WallSide::Solid,
        up_to(30.0),
        up_to(48.0),
    ];
    for tiles in [1.0, 0.3] {
        let material = Material {
            tiles: [tiles; 2],
            ..stone()
        };
        for (south, east) in sides
            .iter()
            .flat_map(|south| sides.iter().map(move |east| (south, east)))
        {
            let shape = WallShape {
                material,
                ..wall(south.clone(), east.clone())
            };
            let faces = build([-3, 7], Shape::Wall(shape));
            for face in &faces {
                let level = face.corners.iter().all(|corner| corner[2] == 48.0);
                assert_eq!(face.wall_top, level, "{south:?} {east:?} {face:?}");
            }
            assert!(faces.iter().any(|face| face.wall_top), "{south:?} {east:?}");
        }
        for side in [Side::North, Side::East, Side::South, Side::West] {
            let eave = EaveShape {
                side,
                height: 48.0,
                over: 0.25,
                fall: 0.0,
                ends: [0.0; 2],
                material,
                trim: Some((plain(WOOD), 3.0)),
                shade: 1.0,
            };
            let faces = build([-3, 7], Shape::Eave(eave));
            assert!(faces.iter().all(|face| !face.wall_top), "{side:?}");
        }
    }
}

#[test]
fn patterns_run_on_from_tile_to_tile_and_are_cut_where_they_repeat() {
    for tile in [[-3, 2], [-1, -1], [0, 0], [3, -5], [1 << 40, -(1 << 40)]] {
        let mut stone = stone();
        stone.tiles = [1.5, 0.75];
        let [x, y] = tile.map(|value| i16::try_from(value % 6).unwrap());
        let [x, y] = [f32::from(x), f32::from(y)];
        let shape = WallShape {
            height: 150.0,
            base: 20.0,
            material: stone,
            ..wall(WallSide::Solid, WallSide::Solid)
        };
        let faces = build(tile, Shape::Wall(shape));
        let (south, east) = (with(&faces, SOUTH), with(&faces, EAST));
        assert!(close(area(&south, [0, 2]), 150.0) && close(area(&east, [1, 2]), 150.0));
        // Three rows of a 64 px repeat, and a seam in some tiles.
        assert!(south.len() >= 3 && south.len() % 3 == 0);
        pattern(&south, |[a, _, up]| [(x + a) / 1.5, -(up + 20.0) / 64.0]);
        pattern(&east, |[_, b, up]| [-(y + b) / 1.5, -(up + 20.0) / 64.0]);
        let level = build(
            tile,
            Shape::Block(BlockShape {
                material: stone,
                ..block([8.0; 4])
            }),
        );
        let top = with(&level, TOP);
        assert!(close(area(&top, [0, 1]), 1.0));
        pattern(&top, |[a, b, _]| [(x + a) / 1.5, (y + b) / 0.75]);
        // Down a slope to the south, and down one to the west.
        for (heights, id) in [
            ([24.0, 24.0, 0.0, 0.0], SOUTH),
            ([0.0, 24.0, 24.0, 0.0], EAST),
        ] {
            let block = BlockShape {
                material: stone,
                south: [24.0; 2],
                east: [24.0; 2],
                ..block(heights)
            };
            let slope = with(&build(tile, Shape::Block(block)), id);
            assert!(close(area(&slope, [0, 1]), 1.0));
            pattern(&slope, |[a, b, _]| {
                if id == SOUTH {
                    [(x + a) / 1.5, (y + b) / 0.75]
                } else {
                    [-(y + b) / 1.5, -(x + a) / 0.75]
                }
            });
        }
    }
}

#[test]
fn an_opening_leaves_a_hole_and_shows_the_walls_thickness() {
    for (side, plane, across) in [(Side::South, SOUTH, 0), (Side::East, EAST, 1)] {
        let wall = |opening| {
            let hole = WallSide::Opening(Box::new(opening));
            if side == Side::South {
                wall(hole, WallSide::Joined)
            } else {
                wall(WallSide::Joined, hole)
            }
        };
        let outer = |faces: &[ObjectFace]| {
            let mut faces = with(faces, plane);
            faces.retain(|face| face.corners.iter().all(|corner| corner[1 - across] == 1.0));
            faces
        };
        let faces = build([0, 0], Shape::Wall(wall(opening())));
        assert!(close(area(&outer(&faces), [across, 2]), 48.0 - 0.5 * 24.0));
        // The sill, and one side of the hole, lit from outside.
        let jambs = with(&faces, if side == Side::South { EAST } else { SOUTH });
        assert_eq!(jambs.len(), 1);
        assert!(close(area(&jambs, [1 - across, 2]), 0.25 * 24.0));
        assert!(jambs[0].corners.iter().all(|corner| corner[across] == 0.25));
        assert_eq!(jambs[0].light_tile, side.next());
        let sill = with(&faces, TOP)[0];
        assert!(close(area(&[sill], [0, 1]), 0.5 * 0.25));
        assert!(sill.corners.iter().all(|corner| corner[2] == 16.0));

        // A door reaches the floor, so it has no sill. An arch leaves less open
        // than a square top, and more than a straight-sided one.
        let faces = build(
            [0, 0],
            Shape::Wall(wall(Opening {
                heights: [0.0, 40.0],
                arch: 12.0,
                ..opening()
            })),
        );
        assert_eq!(with(&faces, TOP).len(), 1);
        let open = 48.0 - area(&outer(&faces), [across, 2]);
        assert!(
            open < 0.5 * 40.0 - 1.0 && open > 0.5 * 28.0 + 0.25 * 12.0,
            "{open}"
        );
    }
}

#[test]
fn panes_and_frames_lie_inside_the_hole_behind_the_wall() {
    let opening = Opening {
        panes: vec![
            Pane {
                material: plain(GLASS),
                alpha: 0.5,
                shade: 1.5,
                inside: true,
            },
            Pane {
                material: plain(GLASS),
                alpha: 0.25,
                shade: 1.0,
                inside: false,
            },
        ],
        frame: Some(Frame {
            material: plain(WOOD),
            width: 3.0,
            bars: true,
        }),
        ..opening()
    };
    let faces = build(
        [0, 0],
        Shape::Wall(wall(
            WallSide::Opening(Box::new(opening.clone())),
            WallSide::Joined,
        )),
    );
    let glass = with(&faces, GLASS);
    assert_eq!(glass.len(), 2);
    assert_eq!(
        (glass[0].alpha, glass[0].shade[0], glass[0].light_tile),
        (0.5, 1.5, [0, 0])
    );
    assert_eq!((glass[1].alpha, glass[1].light_tile), (0.25, [0, 1]));
    assert!(close(area(&glass, [0, 2]), 2.0 * 0.5 * 24.0));
    let wood = with(&faces, WOOD);
    assert_eq!(wood.len(), 6);
    for [x, y, z] in glass.iter().chain(&wood).flat_map(|face| face.corners) {
        assert!((0.25..=0.75).contains(&x) && y == 0.875 && (16.0..=40.0).contains(&z));
    }
    // The wall draws over what lies behind its face.
    let last = |id| {
        faces
            .iter()
            .rposition(|face| face.texture.id.0 == id)
            .unwrap()
    };
    assert!(last(GLASS) < last(WOOD) && last(WOOD) < last(SOUTH));
    // A frame wider than its hole fills it.
    let wide = Opening {
        frame: Some(Frame {
            material: plain(WOOD),
            width: 500.0,
            bars: false,
        }),
        ..opening
    };
    let faces = build(
        [0, 0],
        Shape::Wall(wall(WallSide::Opening(Box::new(wide)), WallSide::Joined)),
    );
    assert!(
        with(&faces, WOOD)
            .iter()
            .flat_map(|face| face.corners)
            .all(|[x, ..]| (0.25..=0.75).contains(&x))
    );
}

/// Dye, brightness and limit go to all faces of a material, each side its own.
#[test]
fn one_picture_serves_all_sides() {
    let material = Material {
        dye: [0.5, 0.75, 1.75],
        brightness: [1.25, 1.75, 0.5],
        limit: 1.5,
        ..stone()
    };
    let shape = WallShape {
        material,
        soften: 0.0,
        ..wall(
            WallSide::Opening(Box::new(Opening {
                arch: 10.0,
                ..opening()
            })),
            WallSide::Solid,
        )
    };
    let dyed = |heights| BlockShape {
        material,
        ..block(heights)
    };
    let eave = EaveShape {
        side: Side::East,
        height: 9.0,
        over: 0.25,
        fall: 8.0,
        ends: [0.0; 2],
        material,
        trim: Some((material, 3.0)),
        shade: 0.5,
    };
    for (shape, plain) in [
        (
            Shape::Wall(shape.clone()),
            Shape::Wall(WallShape {
                material: stone(),
                ..shape
            }),
        ),
        (
            Shape::Block(dyed([24.0, 8.0, 0.0, 8.0])),
            Shape::Block(block([24.0, 8.0, 0.0, 8.0])),
        ),
        (
            Shape::Block(dyed([24.0; 4])),
            Shape::Block(block([24.0; 4])),
        ),
        (
            Shape::Eave(eave),
            Shape::Eave(EaveShape {
                material: stone(),
                trim: Some((stone(), 3.0)),
                ..eave
            }),
        ),
    ] {
        let (faces, plain) = (build([5, 3], shape), build([5, 3], plain));
        assert_eq!(faces.len(), plain.len());
        for (face, plain) in faces.iter().zip(plain) {
            let side = usize::try_from(face.texture.id.0 - SOUTH).unwrap();
            let lit = plain.shade.map(|own| own * material.brightness[side]);
            assert!(face.shade.iter().zip(lit).all(|(a, b)| close(*a, b)));
            let expected = ObjectFace {
                shade: face.shade,
                tint: material.dye,
                limit: material.limit,
                ..plain
            };
            assert_eq!(*face, expected);
        }
    }
}

/// Turned, art takes what ran along a surface down it, and still runs on from
/// tile to tile.
#[test]
fn turned_art_lies_the_other_way() {
    let turned = Material {
        turn: true,
        ..stone()
    };
    for tile in [[0, 0], [5, 3], [-3, 6_i16]] {
        let [x, y] = tile.map(f32::from);
        let shape = WallShape {
            material: turned,
            base: 7.0,
            ..wall(WallSide::Solid, WallSide::Solid)
        };
        let faces = build(tile.map(i64::from), Shape::Wall(shape));
        pattern(&with(&faces, SOUTH), |[a, _, up]| {
            [-(up + 7.0) / 64.0, (x + a) / 4.0]
        });
        pattern(&with(&faces, EAST), |[_, b, up]| {
            [-(up + 7.0) / 64.0, -(y + b) / 4.0]
        });
        pattern(&with(&faces, TOP), |[a, b, _]| {
            [f32::midpoint(y, b), (x + a) / 4.0]
        });
        let shape = BlockShape {
            material: turned,
            ..block([20.0, 20.0, 8.0, 8.0])
        };
        // It falls towards the south.
        let faces = build(tile.map(i64::from), Shape::Block(shape));
        let slope: Vec<_> = faces
            .into_iter()
            .filter(|face| face.light_tile == [0, 0])
            .collect();
        assert!(!slope.is_empty());
        pattern(&slope, |[a, b, _]| [f32::midpoint(y, b), (x + a) / 4.0]);
    }
}

#[test]
fn a_block_is_darker_at_its_foot_if_asked_to() {
    let shape = BlockShape {
        soften: 0.25,
        south: [0.0, 24.0],
        ..block([48.0; 4])
    };
    let faces = build([5, 3], Shape::Block(shape));
    let side = with(&faces, SOUTH)[0];
    assert_eq!(side.shade, [1.0, 1.0, 0.75, 0.75]);
    assert_eq!(side.corners[2], [1.0, 1.0, 24.0]);
    assert_eq!(with(&faces, TOP)[0].shade, [1.0; 4]);
    // Where a side runs out, its end is the foot.
    let shape = BlockShape {
        south: [0.0, 60.0],
        ..shape
    };
    let side = with(&build([5, 3], Shape::Block(shape)), SOUTH)[0];
    for (corner, shade) in side.corners.iter().zip(side.shade) {
        let foot = corner[0] > 0.0 || corner[2] == 0.0;
        assert_eq!(shade, if foot { 0.75 } else { 1.0 }, "{corner:?}");
    }
    // Cut where the pattern repeats, it is as dark at each height as whole.
    let shape = BlockShape {
        soften: 0.25,
        base: 40.0,
        ..block([48.0; 4])
    };
    let cut = with(&build([5, 3], Shape::Block(shape)), SOUTH);
    assert_eq!(cut.len(), 2);
    for (corner, shade) in cut
        .iter()
        .flat_map(|face| face.corners.iter().zip(face.shade))
    {
        assert!(close(shade, 0.75 + corner[2] / 192.0));
    }
}

#[test]
fn a_block_marks_its_level_top_as_a_wall_does_if_asked_to() {
    let marks = |heights, wall_top| {
        let shape = BlockShape {
            wall_top,
            ..block(heights)
        };
        build([5, 3], Shape::Block(shape))
            .iter()
            .map(|face| face.wall_top)
            .collect::<Vec<_>>()
    };
    assert_eq!(marks([48.0; 4], true), [false, false, true]);
    assert_eq!(marks([48.0; 4], false), [false; 3]);
    // A roof is no wall's top.
    assert_eq!(marks([48.0, 48.0, 30.0, 30.0], true), [false; 3]);
}

fn cap(ends: [bool; 2]) -> Cap {
    Cap {
        material: plain(WOOD),
        height: 5.0,
        over: 0.125,
        ends,
        shade: 0.25,
        reach: 8.0,
    }
}

/// How many of these faces cover each middle of a grid of points 1/16 apart,
/// from tile −1 to 4, seen from right above.
fn covered(faces: &[ObjectFace]) -> Vec<([f32; 2], usize)> {
    let grid = (0..80_u8).map(|step| f32::from(step).mul_add(0.0625, 0.031_25 - 1.0));
    grid.clone()
        .flat_map(|y| grid.clone().map(move |x| [x, y]))
        .map(|[x, y]| {
            let over = |face: &&ObjectFace| {
                let [low, high] = [f32::min, f32::max].map(|pick| {
                    [0, 1].map(|axis| {
                        let along = face.corners.map(|corner| corner[axis]);
                        along.into_iter().reduce(pick).unwrap()
                    })
                });
                low[0] < x && x < high[0] && low[1] < y && y < high[1]
            };
            ([x, y], faces.iter().filter(over).count())
        })
        .collect()
}

/// The level faces of shapes on several tiles, from the first one's corner.
fn tops(shapes: Vec<([i16; 2], Shape)>) -> Vec<ObjectFace> {
    let mut all = Vec::new();
    for (tile, shape) in shapes {
        for mut face in build(tile.map(i64::from), shape) {
            if face.normals[0] == [0.0, 0.0, 1.0] {
                for corner in &mut face.corners {
                    for axis in [0, 1] {
                        corner[axis] += f32::from(tile[axis]);
                    }
                }
                all.push(face);
            }
        }
    }
    all
}

#[test]
fn caps_of_neighbouring_blocks_make_one_top() {
    // Three tiles around a corner, on different art tiles.
    let fort = [[1, 1], [2, 1], [1, 2]];
    let solid = |tile: [i16; 2]| fort.contains(&tile);
    let shapes = fort
        .map(|[x, y]| {
            let height = |tile| [if solid(tile) { 48.0 } else { 0.0 }; 2];
            let shape = BlockShape {
                south: height([x, y + 1]),
                east: height([x + 1, y]),
                cap: Some(cap([!solid([x, y - 1]), !solid([x - 1, y])])),
                ..block([48.0; 4])
            };
            ([x, y], Shape::Block(shape))
        })
        .to_vec();
    let faces = tops(shapes);
    for ([x, y], count) in covered(&faces) {
        // A tile's own square, grown where nothing is beside it.
        let on = fort.iter().any(|[column, row]| {
            let away = [x - f32::from(*column) - 0.5, y - f32::from(*row) - 0.5];
            away.iter().all(|away| away.abs() < 0.625)
        });
        assert_eq!(count > 0, on, "{x} {y}");
        // Only in the inner corner two lie on each other.
        let inner = x > 2.0 && y > 2.0;
        assert!(count <= 1 || inner, "{x} {y}: {count}");
    }
    for face in &faces {
        assert!(face.wall_top && face.side.is_none() && face.light_tile == [0, 0]);
        assert_eq!(face.shade, [1.12; 4]);
    }
}

#[test]
fn caps_of_a_room_make_one_ring() {
    use WallSide::{Joined, Open, Solid};
    // A room of 2 by 2 tiles from tile 1 on: its far walls stand on the tiles
    // behind it, and a post closes the corner between them.
    let mut shapes = Vec::new();
    for (tile, south, east) in [
        ([0, 0], Joined, Joined),
        ([1, 0], Solid, Joined),
        ([2, 0], Solid, Open),
        ([0, 1], Joined, Solid),
        ([0, 2], Open, Solid),
        ([2, 1], Joined, Solid),
        ([1, 2], Solid, Joined),
        ([2, 2], Solid, Solid),
    ] {
        let shape = WallShape {
            cap: Some(cap([false; 2])),
            ..wall(south, east)
        };
        shapes.push((tile, Shape::Wall(shape)));
    }
    for ([x, y], count) in covered(&tops(shapes)) {
        let [across, down] = [x, y].map(|at| at - 0.625);
        let far = |low: f32, high: f32| across > low && across < high && down > low && down < high;
        // 0.25 thick and 0.125 more on both sides, all around, inside the
        // tiles' own lines at 1 and 3.
        let ring = far(0.0, 2.5) && !far(0.5, 2.0);
        assert_eq!(count > 0, ring, "{x} {y}: {count}");
    }
    // One wall on its own sticks out all around, where asked to.
    for (ends, joined, wanted) in [
        ([false, true], false, [-0.125, 1.125]),
        ([false, false], false, [0.0, 1.125]),
        ([true, true], true, [-0.125, 1.0]),
    ] {
        for south in [true, false] {
            let other = if joined { Joined } else { Open };
            let ends = if south { ends } else { [ends[1], ends[0]] };
            let shape = WallShape {
                cap: Some(cap(ends)),
                ..if south {
                    wall(Solid, other)
                } else {
                    wall(other, Solid)
                }
            };
            let faces = build([5, 3], Shape::Wall(shape));
            let reach = |axis: usize| {
                let along = faces.iter().filter(|face| face.wall_top);
                let along = along
                    .flat_map(|face| face.corners)
                    .map(|corner| corner[axis]);
                [
                    along.clone().fold(f32::MAX, f32::min),
                    along.fold(f32::MIN, f32::max),
                ]
            };
            assert_eq!(reach(usize::from(!south)), wanted);
            assert_eq!(reach(usize::from(south)), [0.625, 1.125]);
        }
    }
}

#[test]
fn a_cap_shows_its_edge_in_front_and_shades_what_is_under_it() {
    let shape = WallShape {
        soften: 0.5,
        cap: Some(cap([false, true])),
        ..wall(WallSide::Solid, WallSide::Open)
    };
    let faces = build([5, 3], Shape::Wall(shape));
    let wood = with(&faces, WOOD);
    let edges: Vec<_> = wood.iter().filter(|face| !face.wall_top).collect();
    for (side, normal, tile) in [
        (Side::South, [0.0, 1.0, 0.0], [0, 1]),
        (Side::East, [1.0, 0.0, 0.0], [1, 0]),
    ] {
        let axis = usize::from(side == Side::South);
        let own: Vec<_> = edges
            .iter()
            .filter(|face| face.side == Some(side))
            .collect();
        let mut long = [f32::MAX, f32::MIN];
        for face in own {
            assert_eq!((face.normals, face.light_tile), ([normal; 4], tile));
            for corner in face.corners {
                assert_eq!(corner[axis], 1.125);
                assert!(corner[2] == 48.0 || corner[2] == 43.0);
                let along = corner[1 - axis];
                long = [long[0].min(along), long[1].max(along)];
            }
            // Its art hangs from its upper edge.
            let top = face
                .corners
                .iter()
                .zip(face.uvs)
                .all(|(corner, uv)| close(uv[1], (48.0 - corner[2]) / 64.0));
            assert!(top);
        }
        let start = if side == Side::South { -0.125 } else { 0.625 };
        assert_eq!(long, [start, 1.125]);
    }
    // Below its shade nothing changes; right under it and behind it the wall has 3/4.
    for side in [SOUTH, EAST] {
        let own = with(&faces, side);
        let light = |up: f32| 0.5 + up / 96.0;
        assert_eq!(own.len(), 3);
        let start = if side == SOUTH { 5.0 } else { -3.0 };
        pattern(&own, |[x, y, up]| {
            let along = if side == SOUTH { x } else { -y };
            [(start + along) / 4.0, -up / 64.0]
        });
        for (own, heights) in own.iter().zip([[0.0, 35.0], [35.0, 43.0], [43.0, 48.0]]) {
            for (corner, shade) in own.corners.iter().zip(own.shade) {
                let up = corner[2].max(0.0);
                assert!(heights.contains(&up));
                let under = 1.0 - 0.25 * ((up - 35.0) / 8.0).clamp(0.0, 1.0);
                assert!((shade - light(up) * under).abs() < 0.02, "{up} {shade}");
            }
        }
    }
}

#[test]
fn a_cap_leaves_the_sides_it_covers_as_they_are() {
    // Beside a higher block the end of what sticks out is open, and one higher
    // than its block reaches down to the foot.
    for (height, high) in [(48.0, 5.0), (4.0, 6.0)] {
        let shape = |cap| {
            let shape = BlockShape {
                south: [64.0; 2],
                cap,
                ..block([height; 4])
            };
            let faces = build([5, 3], Shape::Block(shape));
            area(&with(&faces, EAST), [1, 2])
        };
        let capped = shape(Some(Cap {
            height: high,
            over: 0.0,
            ..cap([false; 2])
        }));
        assert!(close(capped, shape(None)), "{capped}");
    }
}

#[test]
fn a_cap_has_edges_only_where_it_ends() {
    // An outside corner has one edge on each side, and none across its top.
    let shape = WallShape {
        cap: Some(cap([false; 2])),
        ..wall(WallSide::Solid, WallSide::Solid)
    };
    let corner = build([5, 3], Shape::Wall(shape));
    for (side, axis) in [(Side::South, 1), (Side::East, 0)] {
        let mut own = corner.iter().filter(|face| face.side == Some(side));
        assert!(own.all(|face| face.corners.iter().all(|corner| corner[axis] == 1.125)));
    }
    // A block's sticks out only where the block in front is lower.
    for (south, east, wanted) in [(48.0, 0.0, [1.125, 1.0]), (0.0, 48.0, [1.0, 1.125])] {
        let shape = BlockShape {
            south: [south; 2],
            east: [east; 2],
            cap: Some(cap([false; 2])),
            ..block([48.0; 4])
        };
        let faces = build([5, 3], Shape::Block(shape));
        let corners = faces.iter().flat_map(|face| face.corners);
        for axis in [0, 1] {
            let far = corners.clone().map(|corner| corner[axis]);
            assert_eq!(far.fold(0.0, f32::max), wanted[axis]);
        }
    }
    // It hides no more than it has to: sills, and a door through the whole wall.
    let door = WallSide::Opening(Box::new(Opening {
        heights: [16.0, 48.0],
        ..opening()
    }));
    let shape = WallShape {
        cap: Some(cap([false; 2])),
        ..wall(door, WallSide::Joined)
    };
    let faces = build([5, 3], Shape::Wall(shape));
    assert_eq!(with(&faces, TOP).len(), 1);
    assert!(with(&faces, TOP).iter().all(|face| !face.wall_top));
    let edge: Vec<_> = with(&faces, WOOD);
    assert!(close(area(&edge, [0, 2]), 5.0));
    // Nor does it shine through where blocks in front are as high.
    for (south, east, sides) in [(48.0, 48.0, 0), (45.0, 48.0, 1), (0.0, 0.0, 2)] {
        let shape = BlockShape {
            south: [south; 2],
            east: [east; 2],
            cap: Some(Cap {
                over: 0.0,
                ..cap([false; 2])
            }),
            ..block([48.0; 4])
        };
        let faces = build([5, 3], Shape::Block(shape));
        let edges = with(&faces, WOOD);
        let edges: Vec<_> = edges.iter().filter(|face| !face.wall_top).collect();
        assert_eq!(edges.len(), sides);
        for corner in edges.iter().flat_map(|face| face.corners) {
            assert!(corner[2] >= south.max(43.0));
        }
    }
}

#[test]
fn a_block_folds_as_roofs_do_and_shows_only_what_stands_out() {
    let top = |heights: [f32; 4]| {
        let block = BlockShape {
            south: [heights[3], heights[2]],
            east: [heights[1], heights[2]],
            ..block(heights)
        };
        build([0, 0], Shape::Block(block))
    };
    let has = |faces: &[ObjectFace], a: [f32; 2], b: [f32; 2]| {
        faces.iter().all(|face| {
            [a, b]
                .iter()
                .all(|end| face.corners.iter().any(|[x, y, _]| [*x, *y] == *end))
        })
    };
    // Level or flat tops are one face.
    for heights in [[8.0; 4], [24.0, 24.0, 0.0, 0.0], [24.0, 12.0, 0.0, 12.0]] {
        assert_eq!(top(heights).len(), 1);
    }
    // A hip and a valley fold through their odd corner, a ridge along its top.
    for heights in [
        [24.0, 0.0, 0.0, 0.0],
        [0.0, 24.0, 24.0, 24.0],
        [24.0, 0.0, 24.0, 0.0],
    ] {
        let faces = top(heights);
        assert!(
            faces.len() == 2 && has(&faces, [0.0, 0.0], [1.0, 1.0]),
            "{faces:?}"
        );
    }
    for heights in [
        [0.0, 0.0, 24.0, 0.0],
        [0.0, 24.0, 0.0, 0.0],
        [0.0, 24.0, 0.0, 24.0],
    ] {
        let through = if heights[2] > 0.0 {
            [[0.0, 0.0], [1.0, 1.0]]
        } else {
            [[1.0, 0.0], [0.0, 1.0]]
        };
        let faces = top(heights);
        assert!(
            faces.len() == 2 && has(&faces, through[0], through[1]),
            "{faces:?}"
        );
    }
    for face in top([24.0, 0.0, 0.0, 0.0]) {
        assert!(face.normals[0][2] > 0.0 && face.normals[0][0] + face.normals[0][1] > 0.0);
    }

    // Sides show down to the neighbours: all, part or none of them.
    let side = |south| {
        let block = BlockShape {
            south,
            east: [20.0; 2],
            ..block([20.0; 4])
        };
        let faces = build([0, 0], Shape::Block(block));
        assert!(with(&faces, EAST).is_empty());
        area(&with(&faces, SOUTH), [0, 2])
    };
    assert!(close(side([0.0, 0.0]), 20.0) && close(side([10.0, 0.0]), 15.0));
    assert!(close(side([40.0, 0.0]), 5.0) && close(side([0.0, 40.0]), 5.0));
    assert!(close(side([20.0, 20.0]), 0.0) && close(side([40.0, 30.0]), 0.0));
}

#[test]
fn eaves_meet_the_roof_and_each_other() {
    let eave = |side, ends| EaveShape {
        side,
        height: 0.0,
        over: 0.25,
        fall: 24.0,
        ends,
        material: stone(),
        trim: Some((plain(WOOD), 3.0)),
        shade: 1.0,
    };
    let at = |side, ends| build([1, 1], Shape::Eave(eave(side, ends)));
    let south = at(Side::South, [0.0, 0.25]);
    assert_eq!(south[0].corners[..2], [[0.0, 1.0, 0.0], [1.0, 1.0, 0.0]]);
    assert_eq!(
        south[0].corners[2..],
        [[1.25, 1.25, -6.0], [0.0, 1.25, -6.0]]
    );
    let trim = with(&south, WOOD);
    assert!(close(area(&trim, [0, 2]), 1.25 * 3.0));
    assert!(
        trim.iter()
            .flat_map(|face| face.corners)
            .all(|[_, y, z]| y == 1.25 && (-9.0..=-6.0).contains(&z))
    );
    // The roof's pattern runs on over the edge.
    let roof = build(
        [1, 1],
        Shape::Block(BlockShape {
            south: [0.0; 2],
            east: [24.0; 2],
            ..block([24.0, 24.0, 0.0, 0.0])
        }),
    );
    let shown = |faces: &[ObjectFace]| with(faces, SOUTH);
    pattern(&[shown(&roof), shown(&south)].concat(), |[x, y, _]| {
        [(1.0 + x) / 4.0, (1.0 + y) * 0.5]
    });
    // Around the corner they share an edge.
    let east = at(Side::East, [0.25, 0.0]);
    assert!(
        east[0].corners.contains(&[1.25, 1.25, -6.0]) && east[0].corners.contains(&[1.0, 1.0, 0.0])
    );
    // On the far sides, they show no trim.
    for (side, corner) in [
        (Side::North, [0.0, -0.25, -6.0]),
        (Side::West, [-0.25, 1.0, -6.0]),
    ] {
        let faces = at(side, [0.0; 2]);
        assert!(
            with(&faces, WOOD).is_empty() && faces[0].corners.contains(&corner),
            "{faces:?}"
        );
    }
}

/// Rough ground, the same function for every tile.
fn mound(tile: [i64; 2], steps: u8) -> MoundShape {
    let points = |ring: i16| {
        let steps = i16::from(steps);
        (-ring..=steps + ring)
            .flat_map(move |row| (-ring..=steps + ring).map(move |column| [column, row]))
            .map(move |point| [0, 1].map(|axis| f32::from(point[axis]) / f32::from(steps)))
    };
    let [x, y] = tile.map(|value| f32::from(i16::try_from(value).unwrap()));
    MoundShape {
        steps,
        heights: points(1)
            .map(|[a, b]| 20.0 + 12.0 * ((x + a) * 1.7).sin() * ((y + b) * 2.3).cos())
            .collect(),
        shades: points(0)
            .map(|[a, b]| 1.0 + 0.1 * (x + a - y - b).sin())
            .collect(),
        relief: 1.5,
        art: art(TOP),
        repeat: [50.0, 37.0],
    }
}

#[test]
fn mounds_of_neighbouring_tiles_make_one_surface() {
    let at = |tile| build(tile, Shape::Mound(mound(tile, 3)));
    let edge = |faces: &[ObjectFace], x: f32| {
        let mut points: Vec<_> = faces
            .iter()
            .flat_map(|face| {
                (0..4).map(|corner| {
                    (
                        face.corners[corner],
                        face.normals[corner],
                        face.shade[corner],
                    )
                })
            })
            .filter(|(at, ..)| at[0] == x)
            .map(|([_, y, z], normal, shade)| {
                [y, z, normal[0], normal[1], shade].map(|value| (value * 1000.0).round())
            })
            .collect();
        points.sort_by(|a, b| a.partial_cmp(b).unwrap());
        points.dedup();
        points
    };
    let (west, east) = (at([4, -2]), at([5, -2]));
    assert!(edge(&west, 1.0).len() >= 4);
    assert_eq!(edge(&west, 1.0), edge(&east, 0.0));
    // Its art lies flat on the screen, 24 × 12 px a tile step.
    for (faces, tile) in [(west, [4.0, -2.0]), (east, [5.0, -2.0])] {
        assert!(close(area(&faces, [0, 1]), 1.0));
        assert!(faces.len() > 9);
        pattern(&faces, |[a, b, up]| {
            let [x, y] = [tile[0] + a, tile[1] + b];
            [(x - y) * 24.0 / 50.0, ((x + y) * 12.0 - up) / 37.0]
        });
    }
}

#[test]
fn shapes_compile_in_every_projection() {
    for projection in [ISOMETRIC, Projection::TopDown { tile_size: 32 }] {
        let place = ShapePlace {
            tile: [2, 2],
            projection,
        };
        let hole = Opening {
            arch: 10.0,
            panes: vec![Pane {
                material: plain(GLASS),
                alpha: 0.5,
                shade: 1.0,
                inside: true,
            }],
            frame: Some(Frame {
                material: plain(WOOD),
                width: 2.0,
                bars: true,
            }),
            ..opening()
        };
        let shapes = [
            Shape::Wall(wall(
                WallSide::Opening(Box::new(hole.clone())),
                WallSide::Opening(Box::new(hole)),
            )),
            Shape::Block(block([24.0, 0.0, 0.0, 0.0])),
            Shape::Block(BlockShape {
                cap: Some(cap([true; 2])),
                ..block([24.0; 4])
            }),
            Shape::Mound(mound([2, 2], 4)),
        ];
        let faces = shape_faces(&place, &shapes).unwrap();
        let count = faces.len();
        let camera = Camera {
            projection,
            center: [2.5, 2.5],
            zoom: 2.0,
            width: 400,
            height: 300,
            sampling: Sampling::Nearest,
        };
        let object = WorldObject::new(SemanticId(1), [2, 2], 3, Anchor::Standing, art(1).texture);
        let view = WorldView {
            revision: 1,
            objects: vec![WorldObject { faces, ..object }],
            ..RetainedWorld::new(camera, SceneLimits::default()).view()
        };
        let quads = compile(&view, SceneLimits::default())
            .unwrap()
            .quads()
            .len();
        // From above, a side that faces along the rows has no width.
        assert!(quads > count / 2 && quads <= count, "{quads} of {count}");
    }
}

#[test]
#[allow(clippy::too_many_lines)] // A list of cases.
fn values_out_of_range_are_refused() {
    let hole = |change: fn(&mut Opening)| {
        let mut opening = opening();
        change(&mut opening);
        Shape::Wall(wall(WallSide::Opening(Box::new(opening)), WallSide::Open))
    };
    let walled = |change: fn(&mut WallShape)| {
        let mut wall = wall(WallSide::Solid, WallSide::Open);
        change(&mut wall);
        Shape::Wall(wall)
    };
    let capped = |change: fn(&mut Cap)| {
        let mut cap = cap([true; 2]);
        change(&mut cap);
        Shape::Wall(WallShape {
            cap: Some(cap),
            ..wall(WallSide::Solid, WallSide::Open)
        })
    };
    let blocked = |change: fn(&mut BlockShape)| {
        let mut block = block([8.0; 4]);
        change(&mut block);
        Shape::Block(block)
    };
    let eaved = |change: fn(&mut EaveShape)| {
        let mut eave = EaveShape {
            side: Side::South,
            height: 0.0,
            over: 0.25,
            fall: 24.0,
            ends: [0.0; 2],
            material: stone(),
            trim: None,
            shade: 1.0,
        };
        change(&mut eave);
        Shape::Eave(eave)
    };
    let heaped = |change: fn(&mut MoundShape)| {
        let mut mound = mound([0, 0], 2);
        change(&mut mound);
        Shape::Mound(mound)
    };
    let fine = [
        hole(|_| ()),
        walled(|_| ()),
        blocked(|_| ()),
        capped(|_| ()),
        eaved(|_| ()),
        heaped(|_| ()),
    ];
    assert!(try_build([0, 0], &fine).is_ok());
    let bad = vec![
        hole(|hole| hole.span = [0.5, 0.5]),
        hole(|hole| hole.span = [-0.1, 0.5]),
        hole(|hole| hole.span[1] = f32::NAN),
        hole(|hole| hole.heights = [0.0, 49.0]),
        hole(|hole| hole.heights = [20.0, 10.0]),
        hole(|hole| hole.arch = 25.0),
        hole(|hole| hole.depth = 0.3),
        hole(|hole| {
            hole.panes = vec![
                Pane {
                    material: plain(GLASS),
                    alpha: 0.5,
                    shade: 1.0,
                    inside: true
                };
                5
            ];
        }),
        hole(|hole| {
            hole.panes = vec![Pane {
                material: plain(GLASS),
                alpha: 1.5,
                shade: 1.0,
                inside: true,
            }];
        }),
        hole(|hole| {
            hole.frame = Some(Frame {
                material: plain(WOOD),
                width: 0.0,
                bars: true,
            });
        }),
        walled(|wall| wall.height = 0.0),
        walled(|wall| wall.height = 9_000.0),
        walled(|wall| wall.thickness = 1.5),
        walled(|wall| wall.base = f32::INFINITY),
        walled(|wall| wall.soften = 1.5),
        walled(|wall| wall.material.tiles = [0.0, 1.0]),
        walled(|wall| wall.material.rise = f32::NAN),
        walled(|wall| {
            wall.coping = Some(Material {
                rise: -1.0,
                ..stone()
            });
        }),
        blocked(|block| block.heights[0] = f32::NAN),
        blocked(|block| block.south[0] = 9_000.0),
        blocked(|block| block.shades[3] = 2.5),
        blocked(|block| block.soften = -0.5),
        blocked(|block| (block.cap, block.heights[2]) = (Some(cap([false; 2])), 9.0)),
        walled(|wall| wall.material.dye[0] = 2.5),
        walled(|wall| wall.material.dye[2] = f32::NAN),
        walled(|wall| wall.material.brightness[1] = -1.0),
        walled(|wall| wall.material.limit = 2.5),
        capped(|cap| cap.height = 0.0),
        capped(|cap| cap.height = 49.0),
        capped(|cap| cap.over = 1.5),
        capped(|cap| cap.over = -0.5),
        capped(|cap| cap.shade = f32::NAN),
        capped(|cap| cap.reach = -1.0),
        capped(|cap| cap.reach = f32::INFINITY),
        capped(|cap| cap.material.rise = 0.0),
        eaved(|eave| eave.over = 0.0),
        eaved(|eave| eave.fall = -1.0),
        eaved(|eave| eave.ends = [0.5, 0.0]),
        eaved(|eave| eave.trim = Some((stone(), 0.0))),
        heaped(|mound| mound.steps = 0),
        heaped(|mound| mound.steps = 9),
        heaped(|mound| mound.heights.truncate(24)),
        heaped(|mound| mound.shades.truncate(8)),
        heaped(|mound| mound.relief = f32::NAN),
        heaped(|mound| mound.repeat = [0.0, 8.0]),
    ];
    for shape in bad {
        assert_eq!(
            try_build([0, 0], std::slice::from_ref(&shape)),
            Err(Error::InvalidValue),
            "{shape:?}"
        );
    }
    for tile in [[i64::MIN, 0], [0, (1 << 40) + 1]] {
        assert_eq!(try_build(tile, &fine), Err(Error::InvalidValue));
    }
    // Too many faces, in one surface or all together, stop before they are made.
    for (tiles, rise) in [
        ([1.0e-30; 2], 1.0e-30),
        ([f32::MIN_POSITIVE; 2], 1.0),
        ([1.0e-3; 2], 16.0),
    ] {
        let mut wall = wall(WallSide::Solid, WallSide::Open);
        wall.material = Material {
            tiles,
            rise,
            ..stone()
        };
        assert_eq!(try_build([7, 7], &[Shape::Wall(wall)]), Err(LIMIT));
    }
    let many = vec![Shape::Block(block([0.0; 4])); MAXIMUM_OBJECT_FACES + 1];
    assert_eq!(
        try_build([0, 0], &many[1..]).unwrap().len(),
        MAXIMUM_OBJECT_FACES
    );
    assert_eq!(try_build([0, 0], &many), Err(LIMIT));
}
