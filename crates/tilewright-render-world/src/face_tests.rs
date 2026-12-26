// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, Camera, ContactShadow, Error, FogField, GlowEffect, HeightField, Lighting,
    MAXIMUM_OBJECT_FACES, Material, ObjectFace, Projection, RetainedWorld, Shape, ShapeArt,
    ShapePlace, SlopeLight, TextureRef, Visibility, WallShape, WallSide, WorldObject, WorldUpdate,
    WorldView, compile, large_tests::charge, shape_faces,
};
use std::sync::Arc;
use tilewright_scene::{
    Digest256, MAXIMUM_SCENE_TEXTURES, Quad, ResourceId, Sampling, SceneLimits, SemanticId,
    TextureRect,
};

const LIMIT: Error = Error::Scene(tilewright_scene::Error::LimitExceeded);

fn texture(id: u64) -> TextureRef {
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256([7; 32]),
        width: 48,
        height: 23,
    }
}

/// 48 × 24 tiles; the corner tiles (2, 2) and (3, 3) share is in the middle
/// of a 400 × 300 picture.
fn view(objects: Vec<WorldObject>) -> WorldView {
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.0, 3.0],
        zoom: 1.0,
        width: 400,
        height: 300,
        sampling: Sampling::Nearest,
    };
    WorldView {
        revision: 1,
        ground_layer_ranks: 2,
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

/// The south side of a tile, this high.
pub(crate) fn south(height: f32) -> ObjectFace {
    ObjectFace {
        texture: texture(2),
        rect: None,
        corners: [
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, height],
            [0.0, 1.0, height],
        ],
        uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        normals: [[0.0; 3]; 4],
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: [0, 0],
        wall_top: false,
    }
}

fn object(id: u32, tile: [i64; 2], faces: Vec<ObjectFace>) -> WorldObject {
    WorldObject {
        faces,
        ..WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, texture(1))
    }
}

fn ground(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(1))
}

fn quads(view: &WorldView) -> Vec<Quad> {
    compile(view, SceneLimits::default())
        .unwrap()
        .quads()
        .to_vec()
}

fn order(view: &WorldView) -> Vec<u32> {
    let mut ids: Vec<u32> = quads(view).iter().map(|quad| quad.semantic_id.0).collect();
    ids.dedup();
    ids
}

fn heights(values: [i32; 4]) -> HeightField {
    HeightField {
        origin: [2, 2],
        width: 2,
        height: 2,
        heights: values.map(Some).to_vec(),
    }
}

#[test]
fn corners_lie_on_the_tile_plane_and_rise_in_art_pixels() {
    let mut view = view(vec![object(1, [2, 2], vec![south(40.0)])]);
    let foot = [[176.0, 138.0], [200.0, 150.0]];
    // Less the small move off pixel ties, which is exact here.
    let place = |view: &WorldView| {
        quads(view)[0]
            .positions
            .map(|[x, y]| [x + 3.0 / 256.0, y + 1.0 / 256.0])
    };
    assert_eq!(
        place(&view),
        [foot[0], foot[1], [200.0, 110.0], [176.0, 98.0]]
    );

    // Terrain's scale moves the base only, even where it is 0.
    view.heights = heights([10, 0, 0, 0]);
    view.objects[0].z = 5;
    for (scale, rise) in [(1.0, 15.0), (2.0, 30.0), (0.0, 0.0)] {
        view.stretch.pixels_per_unit = scale;
        let [left, right, top, _] = place(&view);
        assert_eq!(left, [176.0, 138.0 - rise]);
        assert_eq!([right, top], [[200.0, 150.0 - rise], [200.0, 110.0 - rise]]);
    }
    view.stretch.pixels_per_unit = 0.0;
    view.objects[0].offset_px = [3.0, -4.0];
    view.camera.zoom = 2.0;
    assert_eq!(place(&view)[1], [206.0, 142.0]);
    assert_eq!(place(&view)[2], [206.0, 62.0]);

    view.camera.zoom = 1.0;
    view.objects[0].offset_px = [0.0; 2];
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    assert_eq!(
        place(&view),
        [
            [168.0, 150.0],
            [200.0, 150.0],
            [200.0, 110.0],
            [168.0, 110.0]
        ]
    );
}

/// Whatever the camera, a wall of one object a tile has no gaps.
#[test]
fn faces_of_neighbours_share_their_corners() {
    let mut view = view(
        (0..3)
            .map(|x| object(u32::try_from(x).unwrap() + 1, [x + 1, 2], vec![south(40.0)]))
            .collect(),
    );
    for (step, zoom) in [1.0, 0.75, 1.3, 2.0, 3.0].into_iter().enumerate() {
        view.camera.zoom = zoom;
        view.camera.center = [3.0 + f64::from(u8::try_from(step).unwrap()) * 0.137, 2.71];
        let quads = quads(&view);
        assert_eq!(quads.len(), 3);
        for pair in quads.windows(2) {
            assert_eq!(pair[0].positions[1], pair[1].positions[0]);
            assert_eq!(pair[0].positions[2], pair[1].positions[3]);
        }
    }
}

#[test]
fn faces_draw_in_their_own_order_with_their_own_art() {
    let rect = Some(TextureRect {
        x: 1,
        y: 2,
        width: 3,
        height: 4,
    });
    let pane = ObjectFace {
        texture: texture(9),
        rect,
        alpha: 0.5,
        ..south(20.0)
    };
    // An upright face along the line of sight covers nothing.
    let mut edge = south(40.0);
    edge.corners[0][1] = 0.0;
    edge.corners[3][1] = 0.0;
    let mut wall = object(1, [2, 2], vec![south(40.0), edge, pane]);
    wall.alpha = 0.5;
    wall.tint = [1.0, 0.5, 0.25];
    let view = view(vec![wall]);
    let quads = quads(&view);
    let seen: Vec<_> = quads
        .iter()
        .map(|quad| (quad.part, quad.resource_id.0, quad.frame, quad.color))
        .collect();
    assert_eq!(
        seen,
        [
            (0, 2, None, [1.0, 0.5, 0.25, 0.5]),
            (2, 9, rect, [1.0, 0.5, 0.25, 0.25]),
        ]
    );
    assert!(quads.iter().all(|quad| quad.pickable));

    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = WorldUpdate {
        ground_layer_ranks: Some(2),
        ..WorldUpdate::default()
    };
    update.put(view.objects[0].clone());
    let kept = world.frame(update, view.camera, 0).unwrap();
    assert_eq!(kept.quads(), quads);
}

#[test]
fn the_slope_light_shades_faces_by_their_normals() {
    let shaded = |normals: [[f32; 3]; 4], shade: [f32; 4], strength: f32| {
        let face = ObjectFace {
            normals,
            shade,
            ..south(40.0)
        };
        let mut view = view(vec![object(1, [2, 2], vec![face])]);
        view.slope_light = SlopeLight {
            strength,
            toward: [0.0, 3.0, 4.0],
        };
        quads(&view)[0].shade
    };
    let ways = [
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
        [0.0, -3.0, -4.0],
        [0.0; 3],
    ];
    let close = |found: [f32; 4], expected: [f32; 4]| {
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{found:?} {expected:?}"
        );
    };
    // Level, towards the light, right away from it, and without a normal.
    close(shaded(ways, [1.0; 4], 1.0), [1.0, 1.6 / 1.8, 0.0, 1.0]);
    close(shaded(ways, [1.0; 4], 0.5), [1.0, 1.7 / 1.8, 0.5, 1.0]);
    assert_eq!(
        shaded(ways, [0.5, 1.0, 1.5, 2.0], 0.0),
        [0.5, 1.0, 1.5, 2.0]
    );
    // The two together stay in a scene's bounds.
    assert_eq!(shaded([[0.0, 3.0, 4.0]; 4], [2.0; 4], 1.0), [2.0; 4]);
}

#[test]
fn a_face_shows_the_light_of_the_tile_it_names() {
    let outside = ObjectFace {
        light_tile: [0, 1],
        ..south(40.0)
    };
    let mut view = view(vec![object(1, [2, 2], vec![south(40.0), outside])]);
    assert!(quads(&view).iter().all(|quad| quad.light.is_none()));
    view.lighting = Some(Lighting::default());
    let lights: Vec<_> = quads(&view)
        .iter()
        .map(|quad| quad.light.unwrap())
        .collect();
    let [inside, outside] = lights[..] else {
        panic!("{lights:?}")
    };
    // The same line, seen from the tiles on its two sides.
    assert_eq!(inside.at, outside.at);
    assert_eq!(inside.tiles[0], outside.tiles[0]);
    assert_eq!(inside.tiles[1] + 1, outside.tiles[1]);
    assert_eq!(inside.tiles[3], outside.tiles[1]);
    // Light rises and moves with the object, as it does for a sprite.
    view.stretch.pixels_per_unit = 2.0;
    view.objects[0].z = 12;
    view.objects[0].offset_px = [12.0, -8.0];
    let moved = quads(&view)[0].light.unwrap();
    let full = f64::from(Lighting::default().fade_height);
    for (from, to) in inside.at.iter().zip(moved.at) {
        assert_eq!(to[0] - from[0], 0.25);
        assert_eq!(to[1] - from[1], -0.25);
        assert!((f64::from(to[2] - from[2]) - 32.0 / full).abs() < 1e-6);
    }
    let sprite = |z: i32| {
        let mut view = view.clone();
        view.objects[0].faces.clear();
        view.objects[0].z = z;
        quads(&view)[0].light.unwrap().at[0][2]
    };
    let raised = f64::from(sprite(12) - sprite(0));
    assert!((raised - 24.0 / full).abs() < 1e-6);
    view.objects[0].emissive = true;
    assert!(quads(&view).iter().all(|quad| quad.light.is_none()));
}

/// Coordinates on the art's edge move inside it, so that no pixel on the line
/// where two faces meet falls outside both; those beyond stay transparent.
#[test]
fn art_reaches_the_edges_of_its_face() {
    let mut face = south(40.0);
    face.uvs = [[0.0, 1.0], [0.5, 1.25], [-0.25, 0.0], [1.0, 0.75]];
    let margin = 1.0 / 65_536.0;
    assert_eq!(
        quads(&view(vec![object(1, [2, 2], vec![face])]))[0].uvs,
        [
            [margin, 1.0 - margin],
            [0.5, 1.25],
            [-0.25, margin],
            [1.0 - margin, 0.75]
        ]
    );
}

/// The object's own tile hides it, whatever tiles its faces take light from.
#[test]
fn an_unseen_object_shows_none_of_its_faces() {
    let outside = ObjectFace {
        light_tile: [0, 1],
        ..south(40.0)
    };
    let mut view = view(vec![object(1, [2, 2], vec![outside])]);
    view.lighting = Some(Lighting::default());
    let mut drawn = |tiles: [Visibility; 2]| {
        let fog = FogField {
            origin: [2, 2],
            width: 1,
            height: 2,
            tiles: tiles.to_vec(),
        };
        view.fog = [(0, Arc::new(fog))].into();
        quads(&view).len()
    };
    assert_eq!(drawn([Visibility::Unseen, Visibility::Visible]), 0);
    assert_eq!(drawn([Visibility::Visible, Visibility::Unseen]), 1);
}

/// Ground in front draws first only where it rises above no covered face.
#[test]
fn ground_in_front_keeps_clear_of_what_faces_cover() {
    // Tile (3, 2) is right in front of (2, 2), and to its right.
    let ordered = |rise: i32, faces: Vec<ObjectFace>| {
        let mut view = view(vec![ground(1, [3, 2]), object(2, [2, 2], faces)]);
        view.stretch.enabled = false;
        view.heights = heights([0, rise, 0, 0]);
        order(&view)
    };
    let lifted = |by: f32| {
        let mut face = south(40.0);
        for corner in &mut face.corners {
            corner[2] += by;
        }
        face
    };
    assert_eq!(ordered(0, vec![south(40.0)]), [1, 2]);
    assert_eq!(ordered(8, vec![south(40.0)]), [2, 1]);
    // A roof above that ground, and a wall that reaches below its own.
    assert_eq!(ordered(8, vec![lifted(16.0)]), [1, 2]);
    assert_eq!(ordered(0, vec![lifted(-16.0)]), [2, 1]);
    assert_eq!(ordered(8, vec![lifted(16.0), south(40.0)]), [2, 1]);

    // The foot of a wall shape reaches down only to cover seams: level ground
    // still goes first, so that it never covers what stands beside the wall.
    let art = ShapeArt {
        texture: south(40.0).texture,
        rect: None,
    };
    let wall = WallShape {
        south: WallSide::Solid,
        east: WallSide::Solid,
        height: 40.0,
        base: 0.0,
        thickness: 0.25,
        material: Material {
            south: art,
            east: art,
            top: art,
            tiles: [1.0; 2],
            rise: 40.0,
        },
        coping: None,
        soften: 0.0,
    };
    let place = ShapePlace {
        tile: [2, 2],
        projection: view(Vec::new()).camera.projection,
    };
    let built = shape_faces(&place, &[Shape::Wall(wall)]).unwrap();
    assert_eq!(built[0].corners[2][2], -1.0);
    assert_eq!(ordered(0, built.clone()), [1, 2]);
    assert_eq!(ordered(8, built), [2, 1]);
    assert_eq!(ordered(0, vec![lifted(-2.0)]), [2, 1]);

    // Ground six columns away matters only to a face that reaches it,
    // measured from the object's own tiles.
    let far = |reach: f32, footprint: [u16; 2]| {
        let mut face = south(40.0);
        face.corners[1][0] = reach;
        face.corners[2][0] = reach;
        let mut wall = object(2, [1, 2], vec![face]);
        wall.footprint = footprint;
        let last = [i64::from(footprint[0]), i64::from(footprint[1])];
        let front = [wall.tile[0] + last[0] - 1, wall.tile[1] + last[1] - 1];
        let mut view = view(vec![ground(1, [front[0] + 4, front[1] - 3]), wall]);
        view.stretch.enabled = false;
        view.heights = HeightField {
            origin: [front[0] + 4, front[1] - 3],
            width: 1,
            height: 1,
            heights: vec![Some(8)],
        };
        order(&view)
    };
    assert_eq!(far(1.0, [1, 1]), [1, 2]);
    assert_eq!(far(8.0, [1, 1]), [2, 1]);
    // The strips above its rear tiles draw before.
    assert_eq!(far(4.0, [4, 1]), [2, 1, 2]);
    assert_eq!(far(11.0, [4, 1]), [2, 1]);
}

#[test]
fn what_faces_do_not_do_is_refused() {
    let wall = || object(1, [2, 2], vec![south(40.0)]);
    let refused = |object: WorldObject| {
        assert_eq!(
            compile(&view(vec![object.clone()]), SceneLimits::default()),
            Err(Error::InvalidValue),
            "{object:?}"
        );
    };
    assert_eq!(quads(&view(vec![wall()])).len(), 1);
    let plain = wall;
    refused(WorldObject {
        anchor: Anchor::Ground,
        ..plain()
    });
    refused(WorldObject {
        scale: [1.0, 2.0],
        ..plain()
    });
    refused(WorldObject {
        rotation_degrees: 90.0,
        ..plain()
    });
    refused(WorldObject {
        show_through: 0.5,
        ..plain()
    });
    refused(WorldObject {
        double_draw: true,
        ..plain()
    });
    refused(WorldObject {
        glow: Some(GlowEffect {
            color: [1.0; 4],
            radius_px: 1.0,
            pulse_millis: 0,
        }),
        ..plain()
    });
    refused(WorldObject {
        contact: Some(ContactShadow {
            radius: 0.5,
            strength: 0.5,
        }),
        ..plain()
    });
    refused(WorldObject {
        animation: Animation::uniform([texture(1), texture(2)], 100, 0),
        ..plain()
    });
    refused(object(
        1,
        [2, 2],
        vec![south(1.0); MAXIMUM_OBJECT_FACES + 1],
    ));

    let changes: [fn(&mut ObjectFace); 16] = [
        |face| face.texture.id = ResourceId(0),
        |face| {
            face.rect = Some(TextureRect {
                x: 40,
                y: 0,
                width: 9,
                height: 1,
            });
        },
        |face| face.corners[1][0] = 64.5,
        |face| face.corners[2][1] = -64.5,
        |face| face.corners[3][2] = 8_193.0,
        |face| face.corners[0][0] = f32::NAN,
        |face| face.uvs[1][0] = 17.0,
        |face| face.uvs[2][1] = f32::NAN,
        |face| face.normals[3][2] = f32::INFINITY,
        |face| face.shade[0] = 2.5,
        |face| face.shade[1] = -0.5,
        |face| face.shade[2] = f32::NAN,
        |face| face.alpha = 1.5,
        |face| face.alpha = f32::NAN,
        |face| face.light_tile[0] = 9,
        |face| face.light_tile[1] = i8::MIN,
    ];
    for change in changes {
        let mut bad = wall();
        change(&mut bad.faces[0]);
        refused(bad);
    }
}

/// Limits count every face, in view or not.
#[test]
fn faces_count_towards_the_limits() {
    let far = [500, 500];
    let limits = SceneLimits {
        maximum_quads: 4,
        ..SceneLimits::default()
    };
    let compiled = |count: usize| {
        compile(
            &view(vec![object(1, far, vec![south(40.0); count])]),
            limits,
        )
        .map(|_| ())
    };
    assert_eq!(compiled(4), Ok(()));
    assert_eq!(compiled(5), Err(LIMIT));
    assert_eq!(compiled(9), Err(LIMIT));

    // Their art too: each object's own is one more texture here.
    let painted = |textures: usize| {
        let faces: Vec<ObjectFace> = (0..textures)
            .map(|index| ObjectFace {
                texture: texture(10 + index as u64),
                ..south(1.0)
            })
            .collect();
        let objects = (1..)
            .zip(faces.chunks(MAXIMUM_OBJECT_FACES))
            .map(|(id, faces)| object(id, far, faces.to_vec()))
            .collect();
        compile(&view(objects), SceneLimits::default()).map(|_| ())
    };
    assert_eq!(painted(MAXIMUM_SCENE_TEXTURES - 1), Ok(()));
    assert_eq!(painted(MAXIMUM_SCENE_TEXTURES), Err(LIMIT));

    // 24 × 53 pixels, a pixel wider each way, once for each triangle.
    let raster = |maximum_raster_samples| {
        let limits = SceneLimits {
            maximum_raster_samples,
            ..SceneLimits::default()
        };
        compile(&view(vec![object(1, far, vec![south(41.0)])]), limits).map(|_| ())
    };
    assert_eq!(raster(2 * 25 * 54), Ok(()));
    assert_eq!(raster(2 * 25 * 54 - 1), Err(LIMIT));
}

#[test]
fn smooth_edges_raise_faces_alone_by_a_quarter_pixel() {
    let wall = object(2, [2, 2], vec![south(40.0)]);
    let mut view = view(vec![ground(1, [2, 2]), wall.clone()]);
    for zoom in [1.0, 1.5, 3.0] {
        view.camera.zoom = zoom;
        view.smooth_edges = false;
        let plain = quads(&view);
        view.smooth_edges = true;
        let raised = quads(&view);
        assert_eq!(plain[0], raised[0]);
        for (plain, raised) in plain[1].positions.iter().zip(raised[1].positions) {
            assert_eq!([plain[0], plain[1] - 0.25], raised);
        }
        assert_eq!(plain[1].light, raised[1].light);
    }

    // A kept world changes with it, and keeps it until told otherwise.
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut frame = |smooth_edges, objects: Vec<WorldObject>| {
        let mut update = WorldUpdate {
            smooth_edges,
            ..WorldUpdate::default()
        };
        for object in objects {
            update.put(object);
        }
        world.frame(update, view.camera, 0).unwrap().quads()[0].positions[0][1]
    };
    let low = frame(None, vec![wall]);
    assert_eq!(frame(Some(true), Vec::new()), low - 0.25);
    assert_eq!(frame(None, Vec::new()), low - 0.25);
    assert_eq!(frame(Some(false), Vec::new()), low);
}

/// Below zoom 1 the top of a side moves up for smooth edges and its foot does
/// not, so it is taller than its corners say.
#[test]
fn a_camera_move_brings_out_no_more_of_faces_than_was_charged() {
    let side = ObjectFace {
        corners: [
            [0.0, 1.0, 17.0],
            [1.0, 1.0, 17.0],
            [1.0, 1.0, -1.0],
            [0.0, 1.0, -1.0],
        ],
        ..south(17.0)
    };
    let mut view = view(vec![object(1, [2, 2], vec![side])]);
    view.camera.zoom = 0.5;
    view.smooth_edges = true;
    let limits = SceneLimits {
        maximum_raster_samples: charge(&view),
        ..SceneLimits::default()
    };
    for step in 0_u8..70 {
        view.camera.center[1] = 3.0 + f64::from(step) / 400.0;
        assert!(compile(&view, limits).is_ok(), "{step}");
    }
}

/// Its art is not stretched, so nothing about it changes.
#[test]
fn smooth_edges_leave_level_ground_and_its_light_alone() {
    let mut view = view(vec![ground(1, [2, 2]), ground(2, [3, 2])]);
    view.lighting = Some(Lighting {
        ambient: [0.1; 3],
        ..Lighting::default()
    });
    for zoom in [0.25, 0.5, 1.0, 1.5] {
        view.camera.zoom = zoom;
        view.smooth_edges = false;
        let plain = quads(&view);
        assert!(plain.iter().all(|quad| quad.light.is_some()));
        view.smooth_edges = true;
        assert_eq!(plain, quads(&view), "zoom {zoom}");
    }
}

/// However far out, bent ground reaches at most half a tile past its own.
#[test]
fn smooth_edges_never_turn_bent_ground_over() {
    let mut view = view(vec![ground(1, [2, 2])]);
    view.heights = heights([4, 0, 0, 0]);
    view.smooth_edges = true;
    for zoom in [0.5_f32, 0.1, 0.04, 0.02] {
        view.camera.zoom = zoom;
        let quads = quads(&view);
        let across = quads.iter().flat_map(|quad| quad.positions).map(|at| at[0]);
        let [low, high] = [
            across.clone().fold(f32::MAX, f32::min),
            across.fold(f32::MIN, f32::max),
        ];
        assert!(high - low <= 2.0 * 48.0 * zoom + 0.1, "zoom {zoom}");
    }
}
