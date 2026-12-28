// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The quads of ground that shows its part of a large picture. What they look
//! like is compared pixel by pixel in the testkit.

use crate::{
    Anchor, CliffArt, Cover, Error, FACE_PARTS, GroundPicture, GroundPictureError, HeightField,
    LandField, LandTile, Level, Lighting, Projection, Projector, RetainedWorld, SlopeLight,
    TextureRef, TileRect, UpdateError, Water, WorldObject, WorldUpdate, WorldView, compile,
    tests::{field, ground, iso_view, quads_of, texture},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{
    COVER_AREAS, CoverAmount, CoverJoints, CoverKind, CoverLook, CoverWay, MAXIMUM_SHADE, Quad,
    QuadCover, SceneLimits, SemanticId, TextureRect,
};

const KIND: CoverKind = CoverKind {
    holds: 255,
    joints: CoverJoints::None,
    patch_share: 100,
    joint_share: 0,
    grain_share: 78,
    soft: 0,
    trodden: 0,
};

/// A picture over 8 × 8 tiles in double detail.
fn grass() -> GroundPicture {
    GroundPicture::new(texture(7, 768, 384), [96, 48])
}

fn pictured(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::pictured(SemanticId(id), tile, 1, 3)
}

/// These tiles, which show `picture`.
fn world(picture: GroundPicture, tiles: &[[i64; 2]], heights: HeightField) -> WorldView {
    let objects = (1..)
        .zip(tiles)
        .map(|(id, tile)| pictured(id, *tile))
        .collect();
    WorldView {
        ground_pictures: BTreeMap::from([(3, picture)]),
        ..iso_view(objects, heights)
    }
}

/// The quads of one tile, in the middle of the view.
fn alone(picture: GroundPicture, tile: [i64; 2], heights: HeightField) -> Vec<Quad> {
    let mut view = world(picture, &[tile], heights);
    #[allow(clippy::cast_precision_loss)]
    let center = tile.map(|at| at as f64 + 0.5);
    view.camera.center = center;
    quads_of(&view, 1)
}

/// A hill on the tile at its middle, 3 × 3 tiles from `origin` on.
fn hill(origin: [i64; 2]) -> HeightField {
    let heights = [0, 0, 0, 0, 16, 0, 0, 0, 0].map(Some);
    field(origin, 3, 3, &heights)
}

fn error(view: &WorldView) -> Error {
    compile(view, SceneLimits::default()).unwrap_err()
}

/// Whether two numbers are the same but for the margin at a picture's edge.
fn near(one: f32, other: f32) -> bool {
    (one - other).abs() < 1.0 / 16_384.0
}

#[test]
fn flat_ground_is_one_quad_cut_to_its_tile() {
    // The tile's back corner lies in the middle of the view's upper half, and
    // all ground 1/16 of a pixel further up and to the left.
    let quads = alone(grass(), [2, 1], HeightField::empty());
    let [quad] = quads[..] else {
        panic!("{quads:?}");
    };
    let at = |x: f32, y: f32| [x - 0.0625, y - 0.0625];
    let corners = [
        at(48.0, 20.0),
        at(72.0, 32.0),
        at(48.0, 44.0),
        at(24.0, 32.0),
    ];
    assert_eq!(quad.positions, corners);
    // It begins one half tile right of the picture's corner and three down.
    let uv = |x: f32, y: f32| [x / 768.0, y / 384.0];
    let part = [
        uv(48.0, 72.0),
        uv(96.0, 96.0),
        uv(48.0, 120.0),
        uv(0.0, 96.0),
    ];
    for (made, wanted) in quad.uvs.as_flattened().iter().zip(part.as_flattened()) {
        assert!(near(*made, *wanted), "{:?} {part:?}", quad.uvs);
    }
    assert_eq!((quad.color, quad.shade), ([1.0; 4], [1.0; 4]));
}

#[test]
fn the_edge_of_a_picture_cuts_one_tile_in_four_of_a_small_one() {
    // Over 2 × 2 tiles, its left edge runs through each fourth diagonal of
    // tiles, and its top edge through each fourth row of them.
    let small = GroundPicture::new(texture(7, 96, 48), [48, 24]);
    let mut cut = 0;
    for x in -4..4 {
        for y in -4..4 {
            let quads = alone(small, [x, y], HeightField::empty());
            let edge = (x - y).rem_euclid(4) == 0 || (x + y).rem_euclid(4) == 3;
            assert_eq!(quads.len(), if edge { 2 } else { 1 }, "{x}, {y}");
            cut += i32::from(edge);
            for quad in &quads {
                // Nothing lies outside the picture, where it would not show.
                let mut inside = quad.uvs.as_flattened().iter();
                assert!(inside.all(|uv| (0.0..=1.0).contains(uv)), "{quad:?}");
                // Each triangle has its three corners, one of them twice.
                let [last, other] = [2, 3].map(|corner| quad.positions[corner].map(f32::to_bits));
                assert_eq!(last == other, edge, "{quad:?}");
            }
        }
    }
    assert_eq!(cut, 32);
}

#[test]
fn points_stay_within_the_edges_of_the_widest_pictures() {
    // Over 2,048 tiles, whose edge runs through this one.
    let mut wide = GroundPicture::new(texture(7, 8_192, 4), [4, 2]);
    for mirrored in [false, true] {
        wide.mirrored = mirrored;
        let quads = alone(wide, [0, 0], HeightField::empty());
        let uvs = || quads.iter().flat_map(|quad| quad.uvs.as_flattened());
        assert_eq!(quads.len(), 2);
        assert!(uvs().all(|uv| *uv > 0.0 && *uv < 1.0), "{quads:?}");
        assert!(uvs().any(|uv| *uv > 0.999), "{quads:?}");
    }
}

#[test]
fn a_slope_is_one_quad_and_bent_ground_a_mesh() {
    let slope = |rows: [i32; 4]| {
        let heights: Vec<_> = rows.iter().flat_map(|row| [Some(*row); 4]).collect();
        field([0, 0], 4, 4, &heights)
    };
    // Evenly down towards the camera.
    assert_eq!(alone(grass(), [2, 1], slope([24, 16, 8, 0])).len(), 1);
    // One side of it lies level.
    assert_eq!(alone(grass(), [1, 2], slope([24, 16, 8, 8])).len(), 1);
    // The top of a hill is flat only at its corners, a tile beside it is bent.
    assert_eq!(alone(grass(), [2, 1], hill([1, 0])).len(), 1);
    assert_eq!(alone(grass(), [1, 0], hill([1, 0])).len(), 16);
    // The picture's edge runs through these two.
    assert_eq!(alone(grass(), [0, 0], hill([0, 0])).len(), 20);
    assert_eq!(alone(grass(), [8, 7], hill([8, 7])).len(), 20);
    // Seen without its height it is even.
    let mut view = world(grass(), &[[1, 0]], hill([1, 0]));
    view.stretch.pixels_per_unit = 0.0;
    assert_eq!(quads_of(&view, 1).len(), 1);
    // Light from the side shades the corners of an even tile differently.
    let mut view = world(grass(), &[[2, 1]], hill([1, 0]));
    view.camera.center = [2.5, 1.5];
    view.slope_light = SlopeLight {
        strength: 1.0,
        ..SlopeLight::default()
    };
    let quads = quads_of(&view, 1);
    assert_eq!(quads.len(), 16);
    let shades = quads.iter().flat_map(|quad| quad.shade);
    assert!(shades.clone().any(|shade| shade < 0.99), "{quads:?}");
    assert!(shades.clone().any(|shade| shade > 1.01), "{quads:?}");
    // The brightest tint is as bright as a shade goes, towards the light too.
    let bright = GroundPicture {
        tint: [2.0; 3],
        ..grass()
    };
    view.ground_pictures.insert(3, bright);
    let shades: Vec<_> = quads_of(&view, 1).iter().flat_map(|q| q.shade).collect();
    assert!(shades.contains(&2.0), "{shades:?}");
    assert!(shades.iter().any(|shade| *shade < 1.98), "{shades:?}");
}

#[test]
fn tiles_of_every_shape_meet_to_the_last_bit() {
    let tiles: Vec<_> = (0..7).flat_map(|x| (0..7).map(move |y| [x, y])).collect();
    for zoom in [1.0, 2.0, 0.75, 1.37] {
        let mut view = world(grass(), &tiles, hill([2, 2]));
        view.camera.center = [3.3, 3.4];
        view.camera.zoom = zoom;
        [view.camera.width, view.camera.height] = [1_200, 800];
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let points = scene.quads().iter().flat_map(|quad| quad.positions);
        let points: Vec<_> = points.map(|point| point.map(f64::from)).collect();
        let mut met = 0;
        for (index, one) in points.iter().enumerate() {
            // On 1/1024 of a pixel, where renderers find it exactly.
            assert!(
                one.iter()
                    .all(|at| (at * 1_024.0).fract().abs() < f64::MIN_POSITIVE)
            );
            for other in &points[..index] {
                let apart = (0..2).map(|axis| (one[axis] - other[axis]).abs());
                let apart = apart.fold(0.0, f64::max);
                assert!(!(0.0 < apart && apart < 0.1), "{one:?} {other:?}");
                met += usize::from(apart <= 0.0);
            }
        }
        assert!(met > 500, "{met}");
    }
}

/// Lines that cut floors and the sides of cliffs come to a corner by other
/// steps than the ground does, and rounding differs between them.
#[test]
fn rounding_moves_no_corner() {
    let mut view = world(grass(), &[[0, 0]], HeightField::empty());
    // Every other row of corners lies right between two places it may take.
    view.camera.zoom = 1.0 + 2.0 / 1_024.0;
    let mut places = std::collections::BTreeSet::new();
    for step in 0..500 {
        view.camera.center = [0.37 * f64::from(step), 0.21 * f64::from(step)];
        view.camera = view.camera.on_whole_pixels();
        let projector = Projector::new(&view, SceneLimits::default());
        let [_, down] = projector.screen(projector.world(1.0, 0.0, 0.0));
        let down = projector.picture_edge(1, down);
        // Cameras on whole pixels see it at the same part of one.
        places.insert(down.rem_euclid(1.0).to_bits());
    }
    assert_eq!(places.len(), 1, "{places:?}");
}

#[test]
fn a_tint_and_a_shade_multiply() {
    let tint = [2.0, 0.5, 1.0];
    let bright = GroundPicture { tint, ..grass() };
    let [quad] = alone(bright, [2, 1], HeightField::empty())[..] else {
        panic!("one quad");
    };
    // The colour of a quad is at most 1.
    assert_eq!((quad.color, quad.shade), ([1.0, 0.25, 0.5, 1.0], [2.0; 4]));
    let dark = GroundPicture {
        tint: [0.0, 0.5, 1.0],
        ..grass()
    };
    let [quad] = alone(dark, [2, 1], HeightField::empty())[..] else {
        panic!("one quad");
    };
    assert_eq!((quad.color, quad.shade), ([0.0, 0.5, 1.0, 1.0], [1.0; 4]));
    // That of the object, and its alpha, come on top.
    let mut view = world(bright, &[[0, 0]], HeightField::empty());
    view.objects[0].tint = [0.5, 1.0, 1.0];
    view.objects[0].alpha = 0.5;
    let quad = quads_of(&view, 1)[0];
    assert_eq!((quad.color, quad.shade), ([0.5, 0.25, 0.5, 0.5], [2.0; 4]));
}

/// Every part of a tile takes the kind, the layer and the place on its tile, and is
/// otherwise what it is where nothing can lie.
#[test]
#[allow(clippy::float_cmp, clippy::too_many_lines)]
fn something_lies_on_each_part_of_a_picture() {
    let small = GroundPicture::new(texture(7, 96, 48), [48, 24]);
    let tint = [1.5, 0.5, 1.0];
    let mut parts = [0; 2];
    for projection in [
        iso_view(Vec::new(), HeightField::empty()).camera.projection,
        Projection::TopDown { tile_size: 24 },
    ] {
        for (picture, lit, heights) in [
            (small, true, HeightField::empty()),
            (GroundPicture { tint, ..small }, true, hill([0, 0])),
            (
                GroundPicture {
                    mirrored: true,
                    tint,
                    ..small
                },
                false,
                hill([0, 0]),
            ),
        ] {
            let tiles: Vec<_> = (0..9).map(|at| [at % 3, at / 3]).collect();
            let mut view = world(picture, &tiles, heights);
            view.camera.projection = projection;
            view.camera.center = [1.5, 1.5];
            view.lighting = lit.then(Lighting::default);
            view.slope_light.strength = 1.0;
            view.objects[4].overhead = true;
            if matches!(projection, Projection::TopDown { .. }) {
                view.objects.truncate(1);
                view.objects[0].footprint = [3, 3];
            }
            view.cover = Some(Cover {
                amounts: [CoverAmount::default(); COVER_AREAS],
                kinds: vec![KIND; 3],
                look: CoverLook::default(),
            });
            let area = TileRect {
                origin: [0; 2],
                width: 3,
                height: 3,
            };
            let land = LandField::new(area, &[Some(LandTile::default()); 9]).unwrap();
            view.land.insert(0, Arc::new(land));
            let bare = quads_of(&view, 1);
            for object in &mut view.objects {
                object.cover = Some(2);
            }
            let covered = quads_of(&view, 1);
            assert_eq!(covered.len(), bare.len());
            for (quad, bare) in covered.iter().zip(&bare) {
                let light = quad.light.unwrap();
                let object = view
                    .objects
                    .iter()
                    .find(|o| o.semantic_id == quad.semantic_id);
                let object = object.unwrap();
                let way = match projection {
                    Projection::Isometric { .. } => CoverWay::Flat,
                    Projection::TopDown { .. } => CoverWay::Round,
                };
                let layer = u8::from(object.overhead);
                assert_eq!(Some(light.cover), QuadCover::new(2, layer, way));
                // Its place is that of its corners, seen from the camera.
                let tiles = [light.tiles[0], light.tiles[1]].map(f32::from);
                let place = light.at.map(|at| [at[0] - tiles[0], at[1] - tiles[1]]);
                let reach = object.footprint.map(f32::from);
                for (at, uv) in place.iter().zip(quad.uvs) {
                    // From above, up to 1/16 of a pixel further.
                    let over = 1.0 / 256.0;
                    assert!((0..2).all(|axis| (-over..=reach[axis] + over).contains(&at[axis])));
                    if projection == (Projection::TopDown { tile_size: 24 }) {
                        let across = if picture.mirrored { 1.0 - uv[0] } else { uv[0] };
                        let [x, y] = [at[0] / 2.0, at[1] / 2.0].map(f32::fract);
                        assert!(near(x, across.fract()) || near((x - across).abs(), 1.0));
                        assert!(near(y, uv[1].fract()) || near((y - uv[1]).abs(), 1.0));
                    }
                }
                if let Some(bare) = bare.light {
                    assert_eq!((bare.at, bare.tiles), (light.at, light.tiles));
                }
                // The tint is in the colour alone, and the art looks the same, but for
                // what the shade has no room for.
                let tint = picture.tint;
                assert_eq!(quad.color, [tint[0], tint[1], tint[2], 1.0]);
                for (own, bare_shade) in quad.shade.iter().zip(bare.shade) {
                    if bare_shade == MAXIMUM_SHADE {
                        continue;
                    }
                    for channel in 0..3 {
                        let [own, bare] =
                            [own * quad.color[channel], bare_shade * bare.color[channel]];
                        assert!((own - bare).abs() < 1.0e-5, "{quad:?} {bare:?}");
                    }
                }
                let same = Quad {
                    light: bare.light,
                    color: bare.color,
                    shade: bare.shade,
                    ..*quad
                };
                assert_eq!(same, *bare);
                parts[usize::from(way == CoverWay::Round)] += 1;
            }
        }
    }
    assert!(parts[0] > 40 && parts[1] > 10, "{parts:?}");
}

#[test]
fn a_mirrored_picture_turns_left_to_right() {
    let mirrored = GroundPicture {
        mirrored: true,
        ..grass()
    };
    for tile in [[2, 1], [0, 0], [8, 7], [-5, 900]] {
        for heights in [HeightField::empty(), hill([tile[0], tile[1]])] {
            let [quads, turned] =
                [grass(), mirrored].map(|picture| alone(picture, tile, heights.clone()));
            assert_eq!(quads.len(), turned.len());
            for (quad, turned) in quads.iter().zip(&turned) {
                assert_eq!(quad.positions, turned.positions);
                for ([u, v], [turned, same]) in quad.uvs.iter().zip(&turned.uvs) {
                    // Both keep off the borders of texels to the same side.
                    assert!((1.0 - u - turned).abs() < 1.0e-5, "{u} {turned}");
                    assert_eq!(v.to_bits(), same.to_bits());
                }
            }
        }
    }
}

#[test]
fn far_tiles_are_those_near_the_middle() {
    // A picture of 8 × 8 tiles is the same after 8 tiles along either axis
    // together, and after 16 along one.
    let near = alone(grass(), [2, 1], hill([2, 1]));
    let far = (1_i64 << 40) - 32;
    for [x, y] in [[far, far], [-far, -far], [far, -far], [16, 0], [-8, 8]] {
        let tile = [2 + x, 1 + y];
        assert_eq!(alone(grass(), tile, hill(tile)), near, "{tile:?}");
    }
}

#[test]
fn a_half_of_a_picture_shows_the_same_parts() {
    let half = GroundPicture::new(texture(8, 384, 192), [48, 24]);
    for tile in [[2, 1], [0, 0], [8, 7], [-11, 5]] {
        let [whole, half] =
            [grass(), half].map(|picture| alone(picture, tile, hill([tile[0], tile[1]])));
        for (whole, half) in whole.iter().zip(&half) {
            assert_eq!(whole.uvs, half.uvs);
            assert_eq!(whole.positions, half.positions);
        }
    }
    // A part of a texture is a picture like any other.
    let rect = TextureRect {
        x: 5,
        y: 9,
        width: 384,
        height: 192,
    };
    let part = GroundPicture {
        rect: Some(rect),
        ..GroundPicture::new(texture(9, 800, 400), [48, 24])
    };
    let quads = alone(part, [2, 1], HeightField::empty());
    assert_eq!(quads[0].frame, Some(rect));
    assert_eq!(
        quads[0].uvs,
        alone(half, [2, 1], HeightField::empty())[0].uvs
    );
}

#[test]
fn water_cliffs_levels_and_surfaces_work_as_on_other_ground() {
    let mut view = world(grass(), &[[2, 1], [2, 2]], hill([2, 1]));
    view.camera.center = [2.5, 1.5];
    view.stretch.cliff_threshold = Some(4);
    let level = Level {
        elevation: 40,
        heights: HeightField::empty(),
    };
    view.levels.insert(1, Arc::new(level));
    view.surfaces.insert((0, 1), Arc::new(hill([2, 1])));
    view.objects[0].cliff = Some(CliffArt {
        texture: texture(2, 48, 16),
        rect: None,
    });
    view.objects[0].water = Some(Water::default());
    for (id, level, surface) in [(3, 1, 0), (4, 0, 1)] {
        view.objects.push(WorldObject {
            level,
            surface,
            ..pictured(id, [2, 1])
        });
    }
    let mut other = view.clone();
    for object in &mut other.objects {
        *object = WorldObject {
            picture: None,
            animation: ground(1, [0, 0]).animation,
            ..object.clone()
        };
    }
    for id in 1..=4 {
        let [quads, others] = [&view, &other].map(|view| quads_of(view, id));
        assert!(!quads.is_empty());
        let part = |quad: &&Quad| quad.part >= FACE_PARTS;
        let (own, others_own) = (quads.iter().filter(part), others.iter().filter(part));
        assert_eq!(own.count(), others_own.count(), "{id}");
        let [first, other] = [&quads, &others].map(|quads| quads.last().unwrap());
        assert_eq!(first.depth, other.depth);
        assert_eq!(first.painter_order, other.painter_order);
        assert_eq!(first.water.is_some(), id == 1);
        let [water, others] =
            [&quads, &others].map(|quads| quads.iter().filter(|quad| quad.water.is_some()).count());
        assert_eq!(water, others, "{id}");
    }
}

/// Each part of a tile takes the light and the water of its own corners, as it
/// takes its own part of the picture.
#[test]
fn light_and_water_lie_as_the_picture_does() {
    for (tile, bent, count) in [
        ([2, 1], false, 1),
        ([0, 0], false, 2),
        ([2, 1], true, 16),
        ([0, 0], true, 20),
    ] {
        let heights = if bent {
            hill(tile)
        } else {
            HeightField::empty()
        };
        let mut view = world(grass(), &[tile], heights);
        view.camera.center = [0.5, 0.5];
        [view.camera.width, view.camera.height] = [400, 300];
        view.lighting = Some(Lighting::default());
        view.objects[0].water = Some(Water::default());
        let quads = quads_of(&view, 1);
        assert_eq!(quads.len(), count);
        let mut low = [f32::INFINITY; 2];
        for quad in &quads {
            let light = quad.light.unwrap().at.map(|[x, y, _]| [x, y]);
            let size = Water::default().size;
            let water = quad.water.unwrap().at.map(|at| at.map(|at| at * size));
            // From corner to corner in tiles, by the picture: half a tile
            // right and half a tile down are 1/16 of it.
            let steps = quad.uvs.map(|uv| {
                let [right, down] = [0, 1].map(|axis| (uv[axis] - quad.uvs[0][axis]) * 16.0);
                [f32::midpoint(right, down), (down - right) / 2.0]
            });
            for points in [light, water] {
                for (point, step) in points.iter().zip(steps) {
                    for axis in [0, 1] {
                        let moved = point[axis] - points[0][axis];
                        assert!((moved - step[axis]).abs() < 0.01, "{quad:?}");
                    }
                }
            }
            for at in light {
                low = [low[0].min(at[0]), low[1].min(at[1])];
            }
        }
        let other = WorldObject {
            picture: None,
            animation: ground(1, [0, 0]).animation,
            ..view.objects[0].clone()
        };
        view.objects = vec![other];
        // Other art fills the rectangle around the tile, so only its middle lies
        // at the same place.
        let others = quads_of(&view, 1);
        let points = others.iter().flat_map(|quad| quad.light.unwrap().at);
        let points: Vec<_> = points.collect();
        #[allow(clippy::cast_precision_loss)]
        let start = [0, 1]
            .map(|axis| points.iter().map(|at| at[axis]).sum::<f32>() / points.len() as f32 - 0.5);
        assert!(
            (0..2).all(|axis| near(low[axis], start[axis])),
            "{low:?} {start:?}"
        );
    }
}

/// The limits of a scene are checked against a count from before any quad is
/// made.
#[test]
fn every_tile_takes_as_many_quads_as_counted() {
    let small = GroundPicture::new(texture(7, 96, 48), [48, 24]);
    let mut seen = std::collections::BTreeSet::new();
    for strength in [0.0, 1.0] {
        for x in -3..4 {
            for y in -3..4 {
                for heights in [HeightField::empty(), hill([-1, -1])] {
                    let mut view = world(small, &[[x, y]], heights);
                    view.camera.width = 640;
                    view.camera.height = 640;
                    view.slope_light = SlopeLight {
                        strength,
                        ..SlopeLight::default()
                    };
                    let projector = Projector::new(&view, SceneLimits::default());
                    let counted = projector.quads_per_draw(&view, &view.objects[0]);
                    assert_eq!(counted, quads_of(&view, 1).len(), "{x}, {y}");
                    seen.insert(counted);
                }
            }
        }
    }
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), [1, 2, 16, 20]);
}

#[test]
fn from_above_a_picture_covers_each_footprint() {
    let picture = GroundPicture::new(texture(7, 128, 96), [32, 32]);
    let mut view = world(picture, &[[1, 1], [-3, 2]], HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 16 };
    view.camera.center = [1.0, 1.0];
    let [quad] = quads_of(&view, 1)[..] else {
        panic!("one quad");
    };
    let at = [quad.positions[0], quad.positions[2]];
    assert_eq!(at, [[48.0, 32.0], [64.0, 48.0]]);
    // The picture lies 1/16 of a pixel further up and to the left.
    let uvs = [
        [32.125 / 128.0, 32.125 / 96.0],
        [64.125 / 128.0, 64.125 / 96.0],
    ];
    for (made, wanted) in [quad.uvs[0], quad.uvs[2]].iter().zip(uvs) {
        assert!(
            (0..2).all(|axis| near(made[axis], wanted[axis])),
            "{quad:?}"
        );
    }
    // Five columns and four rows from (−3, 2): one, four; one, three.
    view.objects[1].footprint = [5, 4];
    view.camera.center = [0.0, 3.5];
    view.camera.width = 200;
    view.camera.height = 200;
    let quads = quads_of(&view, 2);
    let projector = Projector::new(&view, SceneLimits::default());
    let counted = projector.quads_per_draw(&view, &view.objects[1]);
    assert_eq!((quads.len(), counted), (4, 4));
    let sides = quads.iter().map(|quad| {
        let [first, last] = [quad.positions[0], quad.positions[2]];
        [last[0] - first[0], last[1] - first[1]]
    });
    let wide = [[48.0, 16.0], [32.0, 16.0], [48.0, 48.0], [32.0, 48.0]];
    assert_eq!(sides.collect::<Vec<_>>(), wide);
    // At the end of a wide one, as exactly as elsewhere: 1/16 of a pixel is
    // 1/24 of a texel here.
    let wide = GroundPicture::new(texture(7, 4_096, 64), [64, 64]);
    view.ground_pictures.insert(3, wide);
    view.objects[1].tile = [0, 0];
    view.objects[1].footprint = [64, 1];
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.camera.center = [63.0, 0.5];
    view.camera.zoom = 3.0;
    let quad = quads_of(&view, 2)[0];
    let ends = [quad.uvs[0][0], quad.uvs[1][0]].map(|at| f64::from(at) * 4_096.0);
    for (made, wanted) in ends.into_iter().zip([1.0 / 24.0, 4_096.0 + 1.0 / 24.0]) {
        assert!((made - wanted).abs() < 1.0e-3, "{ends:?}");
    }
    view.camera.zoom = 1.0;
    // A footprint that needs more quads than a scene or an object has.
    let small = GroundPicture::new(texture(7, 32, 32), [32, 32]);
    view.ground_pictures.insert(3, small);
    view.objects[1].footprint = [u16::MAX; 2];
    let refused = Error::Scene(tilewright_scene::Error::LimitExceeded);
    assert_eq!(error(&view), refused);
    view.objects[1].footprint = [128, 225];
    assert_eq!(error(&view), refused);
    view.objects[1].footprint = [128, 224];
    assert!(compile(&view, SceneLimits::default()).is_ok());
}

/// Light, waves and the shade of a slope run on over a picture's edge, as over
/// ground that one quad of its own art covers.
#[test]
fn from_above_a_footprint_looks_whole() {
    let picture = GroundPicture::new(texture(7, 64, 64), [32, 32]);
    let heights: Vec<_> = (0..100).map(|at| Some((at * at) % 23)).collect();
    let mut view = world(picture, &[[1, 1]], field([-2, -2], 10, 10, &heights));
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.camera.center = [3.0, 3.0];
    [view.camera.width, view.camera.height] = [400, 400];
    view.lighting = Some(Lighting::default());
    view.slope_light = SlopeLight {
        strength: 1.0,
        ..SlopeLight::default()
    };
    view.objects[0].footprint = [4, 3];
    view.objects[0].water = Some(Water::default());
    let cut = quads_of(&view, 1);
    assert_eq!(cut.len(), 6);
    view.objects[0].picture = None;
    view.objects[0].animation = ground(1, [0, 0]).animation;
    let [whole] = quads_of(&view, 1)[..] else {
        panic!("one quad");
    };
    let shades = whole.shade;
    assert!(
        shades[0].to_bits() != shades[1].to_bits() && shades[0].to_bits() != shades[3].to_bits()
    );
    let laid = |quad: &Quad, corner: usize| {
        let light = quad.light.unwrap().at[corner];
        let water = quad.water.unwrap().at[corner];
        [light[0], light[1], water[0], water[1], quad.shade[corner]]
    };
    let corners: [_; 4] = std::array::from_fn(|corner| laid(&whole, corner));
    let [first, last] = [whole.positions[0], whole.positions[2]];
    for quad in &cut {
        for (corner, at) in quad.positions.iter().enumerate() {
            let [east, south] =
                [0, 1].map(|axis| (at[axis] - first[axis]) / (last[axis] - first[axis]));
            for (axis, made) in laid(quad, corner).into_iter().enumerate() {
                let [back, right, front, left] = corners.map(|corner| corner[axis]);
                let above = back + (right - back) * east;
                let below = left + (front - left) * east;
                let wanted = above + (below - above) * south;
                assert!((made - wanted).abs() < 0.01, "{axis}: {made} {wanted}");
            }
        }
    }
}

/// Which ground draws first follows from how far it reaches: as far as art of
/// its own that fills its tile.
#[test]
fn it_draws_in_the_order_of_other_ground() {
    let heights: Vec<_> = (0..64).map(|at| Some(at * 7 % 4 * 4)).collect();
    let tiles: Vec<_> = (0..8).flat_map(|x| (0..8).map(move |y| [x, y])).collect();
    for width in (4..160).step_by(6) {
        let mut view = world(grass(), &tiles, field([0, 0], 8, 8, &heights));
        for (id, tile) in [(100, [1, 1]), (101, [4, 3]), (102, [2, 5])] {
            let art = texture(2, width, 90);
            let tall = WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, art);
            view.objects.push(tall);
        }
        let first = |view: &WorldView| {
            let objects: Vec<_> = view.objects.iter().collect();
            Projector::new(view, SceneLimits::default()).ground_first(view, &objects)
        };
        let made = first(&view);
        for object in &mut view.objects[..64] {
            object.picture = None;
            object.animation = ground(1, [0, 0]).animation;
        }
        assert_eq!(made, first(&view), "{width}");
    }
}

#[test]
fn the_textures_of_pictures_count() {
    let view = |count: u16| {
        let objects = (0..count).map(|number| {
            // Out of view.
            let id = SemanticId(u32::from(number) + 1);
            WorldObject::pictured(id, [i64::from(number), 900], 1, number)
        });
        WorldView {
            ground_pictures: (0..count)
                .map(|number| {
                    let art = texture(u64::from(number) + 1, 48, 24);
                    (number, GroundPicture::new(art, [48, 24]))
                })
                .collect(),
            ..iso_view(objects.collect(), HeightField::empty())
        }
    };
    assert!(compile(&view(4_096), SceneLimits::default()).is_ok());
    let refused = Error::Scene(tilewright_scene::Error::LimitExceeded);
    assert_eq!(error(&view(4_097)), refused);
}

#[test]
fn bad_pictures_are_refused_with_their_number() {
    let refused = |picture: GroundPicture| {
        // Shown or not.
        let mut view = world(grass(), &[[0, 0]], HeightField::empty());
        view.ground_pictures.insert(12, picture);
        match error(&view) {
            Error::GroundPicture(12, error) => error,
            other => panic!("{other:?}"),
        }
    };
    let sized = |size: [u32; 2], tile| GroundPicture::new(texture(7, size[0], size[1]), tile);
    for (size, tile) in [
        ([760, 384], [96, 48]),
        ([768, 383], [96, 48]),
        ([48, 24], [96, 48]),
        ([768, 384], [0, 48]),
        ([768, 384], [96, 0]),
    ] {
        let error = refused(sized(size, tile));
        assert_eq!(error, GroundPictureError::Size { size, tile });
    }
    let view = WorldView {
        ground_pictures: BTreeMap::from([(12, sized([760, 384], [96, 48]))]),
        ..iso_view(Vec::new(), HeightField::empty())
    };
    assert_eq!(
        error(&view).to_string(),
        "ground picture 12: 760 × 384 texels are no whole number of tiles of 96 × 48"
    );
    for tint in [[-0.1, 1.0, 1.0], [1.0, 2.1, 1.0], [1.0, 1.0, f32::NAN]] {
        let error = refused(GroundPicture { tint, ..grass() });
        assert_eq!(error, GroundPictureError::Tint);
    }
    let rect = |x, width| {
        let rect = TextureRect {
            x,
            y: 0,
            width,
            height: 48,
        };
        refused(GroundPicture {
            rect: Some(rect),
            ..grass()
        })
    };
    assert_eq!(rect(700, 96), GroundPictureError::Texture);
    assert_eq!(rect(0, 0), GroundPictureError::Texture);
    let nothing = TextureRef {
        revision: 0,
        ..texture(7, 96, 48)
    };
    let error = refused(GroundPicture::new(nothing, [96, 48]));
    assert_eq!(error, GroundPictureError::Texture);
}

#[test]
fn objects_that_cannot_show_a_picture_are_refused() {
    let view = world(grass(), &[[0, 0]], HeightField::empty());
    let refused = |change: &dyn Fn(&mut WorldObject)| {
        let mut view = view.clone();
        change(&mut view.objects[0]);
        error(&view)
    };
    let missing = Error::GroundPicture(4, GroundPictureError::Missing);
    assert_eq!(refused(&|object| object.picture = Some(4)), missing);
    // Without one it has no art at all.
    assert_eq!(
        refused(&|object| object.picture = None),
        Error::InvalidValue
    );
    let stands = refused(&|object| object.anchor = Anchor::Standing);
    assert_eq!(stands, Error::InvalidValue);
    let both = refused(&|object| object.animation = ground(1, [0, 0]).animation);
    assert_eq!(both, Error::InvalidValue);
}

#[test]
fn a_kind_of_ground_changes_without_its_tiles() {
    let view = world(grass(), &[[0, 0], [2, 1], [5, 5]], HeightField::empty());
    let mut kept = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = WorldUpdate::default();
    update.ground_pictures.insert(3, Some(grass()));
    for object in view.objects {
        update.put(object);
    }
    let first = kept.frame(update, view.camera, 0).unwrap();
    let ids = |quads: &[Quad]| {
        quads
            .iter()
            .map(|quad| quad.resource_id)
            .collect::<Vec<_>>()
    };
    assert!(ids(first.quads()).iter().all(|id| id.0 == 7));
    // The same in another detail, then one with other edges.
    for (id, size, tile) in [(8, [384, 192], [48, 24]), (9, [48, 24], [48, 24])] {
        let picture = GroundPicture::new(texture(id, size[0], size[1]), tile);
        let mut update = WorldUpdate::default();
        update.ground_pictures.insert(3, Some(picture));
        let scene = kept.frame(update, view.camera, 0).unwrap();
        assert!(ids(scene.quads()).iter().all(|shown| shown.0 == id));
        assert_eq!(
            scene,
            compile(&kept.view(), SceneLimits::default()).unwrap()
        );
    }
    // One that is shown stays, and so does everything else, whether or not
    // anything else changes.
    let bad = GroundPicture {
        tint: [f32::NAN; 3],
        ..grass()
    };
    for (picture, error) in [
        (None, GroundPictureError::Missing),
        (Some(bad), GroundPictureError::Tint),
    ] {
        for more in [false, true] {
            // Order and limits are those of the frame before.
            kept.frame(WorldUpdate::default(), view.camera, 0).unwrap();
            let before = kept.view();
            let mut update = WorldUpdate::default();
            update.ground_pictures.insert(3, picture);
            if more {
                update.put(pictured(9, [1, 1]));
            }
            let refused = kept.frame(update, view.camera, 0).unwrap_err();
            assert_eq!(refused, UpdateError::World(Error::GroundPicture(3, error)));
            assert_eq!(kept.view(), before);
        }
    }
}
