// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, Camera, CornerRule, Error, GlowEffect, HeightField, Projection, Stretch,
    TextureRef, WorldObject, WorldView, compile,
};
use tilewright_scene::{Digest256, Quad, ResourceId, Sampling, SceneLimits, SemanticId};

fn texture(id: u64, width: u32, height: u32) -> TextureRef {
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256([7; 32]),
        width,
        height,
    }
}

fn iso_view(objects: Vec<WorldObject>, heights: HeightField) -> WorldView {
    WorldView {
        revision: 1,
        clock_millis: 0,
        camera: Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [0.5, 0.5],
            zoom: 1.0,
            width: 96,
            height: 64,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.0, 0.0, 0.0, 1.0],
        heights,
        stretch: Stretch::default(),
        ground_layer_ranks: 2,
        objects,
    }
}

fn ground(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(1, 48, 23))
}

fn field(origin: [i64; 2], width: u32, height: u32, heights: &[Option<i32>]) -> HeightField {
    HeightField {
        origin,
        width,
        height,
        heights: heights.to_vec(),
    }
}

/// Semantic IDs in painter order, one per object (its last quad).
fn painter_ids(view: &WorldView) -> Vec<u32> {
    let mut order: Vec<u32> = Vec::new();
    for quad in compile(view, SceneLimits::default()).unwrap().quads() {
        if order.last() != Some(&quad.semantic_id.0) {
            order.push(quad.semantic_id.0);
        }
    }
    order
}

fn quads_of(view: &WorldView, id: u32) -> Vec<Quad> {
    compile(view, SceneLimits::default())
        .unwrap()
        .quads()
        .iter()
        .filter(|quad| quad.semantic_id == SemanticId(id))
        .copied()
        .collect()
}

#[test]
fn flat_isometric_tile_maps_its_diamond_onto_the_tile() {
    let view = iso_view(vec![ground(1, [0, 0])], HeightField::empty());
    let quads = quads_of(&view, 1);
    assert_eq!(quads.len(), 1);
    let rect = quads[0].aligned_rect().expect("flat tiles are rectangles");
    // The tile centre is at the viewport centre (48, 32); the art's diamond
    // centre is at (24, 11.5) in a 48 × 23 image, so the top edge at 20.5
    // snaps up to the pixel grid.
    assert_eq!(
        (rect.left, rect.top, rect.right, rect.bottom),
        (24.0, 21.0, 72.0, 44.0)
    );
}

#[test]
fn neighbouring_flat_tiles_tessellate_on_the_half_tile_steps() {
    let view = iso_view(
        vec![ground(1, [0, 0]), ground(2, [1, 0]), ground(3, [0, 1])],
        HeightField::empty(),
    );
    let first = quads_of(&view, 1)[0].aligned_rect().unwrap();
    let east = quads_of(&view, 2)[0].aligned_rect().unwrap();
    let south = quads_of(&view, 3)[0].aligned_rect().unwrap();
    assert_eq!((east.left - first.left, east.top - first.top), (24.0, 12.0));
    assert_eq!(
        (south.left - first.left, south.top - first.top),
        (-24.0, 12.0)
    );
}

#[test]
fn stretched_tile_bends_to_shared_corner_heights() {
    let heights = HeightField {
        origin: [0, 0],
        width: 2,
        height: 1,
        heights: vec![Some(0), Some(8)],
    };
    let view = iso_view(vec![ground(1, [0, 0]), ground(2, [1, 0])], heights);
    let left = quads_of(&view, 1);
    let right = quads_of(&view, 2);
    assert_eq!(left.len(), 16, "a sloped tile becomes a 4 × 4 mesh");
    assert!(left.iter().all(|quad| quad.aligned_rect().is_none()));
    let parts: std::collections::BTreeSet<u16> = left.iter().map(|quad| quad.part).collect();
    assert_eq!(parts.len(), 16);
    // The shared edge between the two tiles takes the mean height 4 at both
    // ends, so the meshes meet without a gap.
    let right_edge_of_left = left
        .iter()
        .flat_map(|quad| quad.positions)
        .fold(f32::MIN, |best, point| best.max(point[0]));
    let left_edge_of_right = right
        .iter()
        .flat_map(|quad| quad.positions)
        .fold(f32::MAX, |best, point| best.min(point[0]));
    assert!(right_edge_of_left > left_edge_of_right);
}

#[test]
fn cliff_threshold_keeps_hard_edges() {
    let heights = HeightField {
        origin: [0, 0],
        width: 2,
        height: 1,
        heights: vec![Some(0), Some(100)],
    };
    let mut view = iso_view(vec![ground(1, [0, 0])], heights);
    view.stretch = Stretch {
        cliff_threshold: Some(12),
        ..Stretch::default()
    };
    assert_eq!(
        quads_of(&view, 1).len(),
        1,
        "the cliff neighbour does not bend the tile"
    );
    view.stretch.rule = CornerRule::Max;
    view.stretch.cliff_threshold = None;
    // Without a threshold the tile bends toward its 100-unit neighbour; parts
    // lifted above the viewport are culled.
    let bent = quads_of(&view, 1);
    assert!(bent.len() > 1 && bent.iter().all(|quad| quad.aligned_rect().is_none()));
}

#[test]
fn standing_art_sits_on_the_tile_and_rises_with_height() {
    let tree = |id| {
        WorldObject::new(
            SemanticId(id),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, 40, 60),
        )
    };
    let flat = iso_view(vec![tree(1)], HeightField::empty());
    let rect = quads_of(&flat, 1)[0].aligned_rect().unwrap();
    // Bottom centre at the diamond's front edge (48, 32 + 11.5), snapped to
    // the pixel grid like the diamond itself.
    assert_eq!(
        (rect.left, rect.bottom, rect.right - rect.left),
        (28.0, 44.0, 40.0)
    );
    let raised = iso_view(
        vec![tree(1)],
        HeightField {
            origin: [0, 0],
            width: 1,
            height: 1,
            heights: vec![Some(10)],
        },
    );
    let raised_rect = quads_of(&raised, 1)[0].aligned_rect().unwrap();
    assert!((raised_rect.bottom - (rect.bottom - 10.0)).abs() < 1e-4);
}

#[test]
fn isometric_order_interleaves_ground_and_objects_by_diagonal() {
    let objects = vec![
        WorldObject::new(
            SemanticId(10),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, 40, 60),
        ),
        ground(11, [1, 1]),
        ground(12, [0, 0]),
    ];
    let scene = compile(
        &iso_view(objects, HeightField::empty()),
        SceneLimits::default(),
    )
    .unwrap();
    let order: Vec<u32> = scene
        .quads()
        .iter()
        .map(|quad| quad.semantic_id.0)
        .collect();
    assert_eq!(order, [12, 10, 11]);
}

#[test]
fn top_down_draws_ground_first_then_rows() {
    let mut view = iso_view(Vec::new(), HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.camera.center = [1.0, 1.0];
    view.objects = vec![
        WorldObject::new(
            SemanticId(1),
            [0, 1],
            3,
            Anchor::Standing,
            texture(2, 32, 48),
        ),
        WorldObject::new(
            SemanticId(2),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, 32, 48),
        ),
        WorldObject::new(SemanticId(3), [1, 1], 0, Anchor::Ground, texture(1, 32, 32)),
    ];
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let order: Vec<u32> = scene
        .quads()
        .iter()
        .map(|quad| quad.semantic_id.0)
        .collect();
    assert_eq!(order, [3, 2, 1]);
    let tile = scene.quads()[0].aligned_rect().unwrap();
    assert_eq!(
        (tile.left, tile.top, tile.right, tile.bottom),
        (48.0, 32.0, 80.0, 64.0)
    );
}

#[test]
fn glow_adds_an_unpickable_halo_before_the_art() {
    let mut lamp = WorldObject::new(
        SemanticId(5),
        [0, 0],
        3,
        Anchor::Standing,
        texture(3, 20, 20),
    );
    lamp.glow = Some(GlowEffect {
        color: [1.0, 0.8, 0.2, 1.0],
        radius_px: 4.0,
        pulse_millis: 1000,
    });
    let mut view = iso_view(vec![lamp], HeightField::empty());
    view.clock_millis = 250;
    let quads = quads_of(&view, 5);
    assert_eq!(quads.len(), 2);
    let halo = quads[0];
    assert!(!halo.pickable);
    let glow = halo.glow.unwrap();
    assert!((glow.radius_uv[0] - 0.2).abs() < 1e-6);
    assert!(
        (glow.color[3] - 0.7).abs() < 1e-6,
        "pulse at a quarter period"
    );
    let halo_rect = halo.aligned_rect().unwrap();
    let art = quads[1].aligned_rect().unwrap();
    assert!((art.left - halo_rect.left - 4.0).abs() < 1e-4);
    assert!(quads[1].pickable && quads[1].glow.is_none());
}

#[test]
fn effects_reach_the_quads() {
    let mut object = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(2, 20, 30),
    );
    object.scale = [2.0, 0.5];
    object.alpha = 0.5;
    object.tint = [1.0, 0.0, 0.5];
    object.grayscale = 0.25;
    object.offset_px = [3.0, -2.0];
    let quad = quads_of(&iso_view(vec![object.clone()], HeightField::empty()), 1)[0];
    assert_eq!(quad.color, [1.0, 0.0, 0.5, 0.5]);
    assert!((quad.grayscale - 0.25).abs() < f32::EPSILON);
    let rect = quad.aligned_rect().unwrap();
    assert_eq!(
        (rect.right - rect.left, rect.bottom - rect.top),
        (40.0, 15.0)
    );
    assert_eq!(rect.left, 48.0 - 20.0 + 3.0);
    object.rotation_degrees = 30.0;
    let rotated = quads_of(&iso_view(vec![object], HeightField::empty()), 1)[0];
    assert!(rotated.aligned_rect().is_none());
    let center = rotated.positions.iter().fold([0.0_f32; 2], |sum, point| {
        [sum[0] + point[0] / 4.0, sum[1] + point[1] / 4.0]
    });
    assert!((center[0] - f32::midpoint(rect.left, rect.right)).abs() < 1e-3);
    assert!((center[1] - f32::midpoint(rect.top, rect.bottom)).abs() < 1e-3);
}

#[test]
fn animation_frames_follow_the_clock() {
    let mut object = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(20, 16, 16),
    );
    object.animation = Animation {
        frames: vec![
            texture(20, 16, 16),
            texture(21, 16, 16),
            texture(22, 16, 16),
        ],
        frame_millis: 100,
        phase_millis: 50,
    };
    let mut view = iso_view(vec![object], HeightField::empty());
    for (clock, expected) in [(0, 20), (49, 20), (50, 21), (200, 22), (250, 20)] {
        view.clock_millis = clock;
        assert_eq!(
            quads_of(&view, 1)[0].resource_id,
            ResourceId(expected),
            "clock {clock}"
        );
    }
}

#[test]
fn double_draw_repeats_after_the_next_diagonal_without_picking() {
    let mut tall = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(2, 20, 80),
    );
    tall.double_draw = true;
    let objects = vec![tall, ground(2, [1, 0])];
    let picks = |heights: HeightField| -> Vec<(u32, bool)> {
        let mut picks: Vec<(u32, bool)> =
            compile(&iso_view(objects.clone(), heights), SceneLimits::default())
                .unwrap()
                .quads()
                .iter()
                .map(|quad| (quad.semantic_id.0, quad.pickable))
                .collect();
        // A bent tile is one mesh of quads.
        picks.dedup();
        picks
    };
    // Flat ground on the next diagonal draws first, so only the repeat
    // follows it.
    assert_eq!(
        picks(HeightField::empty()),
        [(2, true), (1, true), (1, false)]
    );
    // Ground raised in front covers the first copy, and the repeat draws
    // over it as before.
    assert_eq!(
        picks(field([0, 0], 2, 1, &[Some(0), Some(16)])),
        [(1, true), (2, true), (1, false)]
    );
}

#[test]
fn objects_outside_the_viewport_are_culled() {
    let view = iso_view(
        vec![ground(1, [0, 0]), ground(2, [40, 40])],
        HeightField::empty(),
    );
    let scene = compile(&view, SceneLimits::default()).unwrap();
    assert!(scene.quads().iter().all(|quad| quad.semantic_id.0 == 1));
}

#[test]
fn compiling_is_deterministic_and_validates_input() {
    let view = iso_view(
        vec![ground(1, [0, 0]), ground(2, [1, 0])],
        HeightField::empty(),
    );
    assert_eq!(
        compile(&view, SceneLimits::default()).unwrap(),
        compile(&view, SceneLimits::default()).unwrap()
    );
    let mut bad = view.clone();
    bad.camera.zoom = 0.0;
    assert_eq!(
        compile(&bad, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    let mut bad = view.clone();
    bad.objects[0].footprint = [0, 1];
    assert_eq!(
        compile(&bad, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    let mut bad = view;
    bad.heights = HeightField {
        origin: [0, 0],
        width: 2,
        height: 2,
        heights: vec![Some(0)],
    };
    assert_eq!(
        compile(&bad, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
}

#[test]
fn top_down_ground_and_standing_art_rise_with_tile_height() {
    let mut view = iso_view(Vec::new(), HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.camera.center = [1.0, 1.0];
    view.objects = vec![
        WorldObject::new(SemanticId(1), [1, 1], 0, Anchor::Ground, texture(1, 32, 32)),
        WorldObject::new(
            SemanticId(2),
            [1, 1],
            3,
            Anchor::Standing,
            texture(2, 32, 48),
        ),
    ];
    let flat = compile(&view, SceneLimits::default()).unwrap();
    view.heights = HeightField {
        origin: [1, 1],
        width: 1,
        height: 1,
        heights: vec![Some(10)],
    };
    let raised = compile(&view, SceneLimits::default()).unwrap();
    for (before, after) in flat.quads().iter().zip(raised.quads()) {
        let (before, after) = (
            before.aligned_rect().unwrap(),
            after.aligned_rect().unwrap(),
        );
        assert!((before.top - after.top - 10.0).abs() < 1e-4);
        assert!((before.bottom - after.bottom - 10.0).abs() < 1e-4);
    }
}

#[test]
fn coordinates_and_tile_widths_are_bounded() {
    let mut far = iso_view(vec![ground(1, [i64::MAX, 0])], HeightField::empty());
    assert_eq!(
        compile(&far, SceneLimits::default()),
        Err(crate::Error::InvalidValue)
    );
    far.objects[0].tile = [
        super::MAXIMUM_TILE_COORDINATE,
        -super::MAXIMUM_TILE_COORDINATE,
    ];
    assert!(compile(&far, SceneLimits::default()).is_ok());
    let mut narrow = iso_view(vec![ground(1, [0, 0])], HeightField::empty());
    narrow.camera.projection = Projection::Isometric {
        tile_width: 2,
        tile_height: 2,
    };
    assert_eq!(
        compile(&narrow, SceneLimits::default()),
        Err(crate::Error::InvalidValue)
    );
}

#[test]
fn draws_are_bounded_before_culling() {
    let limits = SceneLimits {
        maximum_quads: 2,
        ..SceneLimits::default()
    };
    // Both objects are far outside the viewport, so neither emits a quad.
    let mut view = iso_view(
        vec![ground(1, [40, 40]), ground(2, [41, 40])],
        HeightField::empty(),
    );
    assert!(compile(&view, limits).unwrap().quads().is_empty());
    view.objects[0].double_draw = true;
    assert_eq!(
        compile(&view, limits),
        Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
    );
    view.objects[0].double_draw = false;
    view.objects.push(ground(3, [42, 40]));
    assert_eq!(
        compile(&view, limits),
        Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
    );
}

#[test]
fn every_animation_frame_is_validated() {
    let valid = texture(2, 16, 16);
    let frames = [
        TextureRef {
            id: ResourceId(0),
            ..valid
        },
        TextureRef {
            revision: 0,
            ..valid
        },
        TextureRef {
            digest: Digest256([0; 32]),
            ..valid
        },
        TextureRef {
            width: SceneLimits::default().maximum_dimension + 1,
            ..valid
        },
    ];
    for frame in frames {
        let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, valid);
        // The clock selects only the first frame; the second is never drawn.
        object.animation = Animation {
            frames: vec![valid, frame],
            frame_millis: 100,
            phase_millis: 0,
        };
        assert_eq!(
            compile(
                &iso_view(vec![object], HeightField::empty()),
                SceneLimits::default()
            ),
            Err(Error::InvalidValue),
            "{frame:?}"
        );
    }
}

#[test]
fn semantic_ids_are_validated_whether_or_not_they_are_in_view() {
    let offscreen = ground(0, [40, 40]);
    assert_eq!(
        compile(
            &iso_view(vec![ground(1, [0, 0]), offscreen], HeightField::empty()),
            SceneLimits::default()
        ),
        Err(Error::InvalidValue)
    );
    assert_eq!(
        compile(
            &iso_view(
                vec![ground(1, [0, 0]), ground(1, [40, 40])],
                HeightField::empty()
            ),
            SceneLimits::default()
        ),
        Err(Error::Scene(tilewright_scene::Error::DuplicateSemanticId))
    );
}

#[test]
fn ground_rejects_effects_it_cannot_apply() {
    let edits: [fn(&mut WorldObject); 6] = [
        |object| object.offset_px = [1.0, 0.0],
        |object| object.z = 4,
        |object| object.scale = [2.0, 1.0],
        |object| object.rotation_degrees = 15.0,
        |object| {
            object.glow = Some(GlowEffect {
                color: [1.0; 4],
                radius_px: 2.0,
                pulse_millis: 0,
            });
        },
        |object| object.footprint = [2, 1],
    ];
    for edit in edits {
        let mut tile = ground(1, [0, 0]);
        edit(&mut tile);
        assert_eq!(
            compile(
                &iso_view(vec![tile.clone()], HeightField::empty()),
                SceneLimits::default()
            ),
            Err(Error::InvalidValue),
            "{tile:?}"
        );
    }
    // Top-down ground stretches across its footprint.
    let mut view = iso_view(Vec::new(), HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    let mut wide = WorldObject::new(SemanticId(1), [0, 0], 0, Anchor::Ground, texture(1, 32, 32));
    wide.footprint = [2, 1];
    view.objects = vec![wide];
    let rect = compile(&view, SceneLimits::default()).unwrap().quads()[0]
        .aligned_rect()
        .unwrap();
    assert_eq!(rect.right - rect.left, 64.0);
}

#[test]
fn glow_radius_stays_within_every_frame() {
    let lamp = |radius_px, frames: &[TextureRef]| {
        let mut object = WorldObject::new(
            SemanticId(1),
            [0, 0],
            3,
            Anchor::Standing,
            texture(3, 20, 10),
        );
        object.animation.frames.extend_from_slice(frames);
        object.glow = Some(GlowEffect {
            color: [1.0; 4],
            radius_px,
            pulse_millis: 0,
        });
        iso_view(vec![object], HeightField::empty())
    };
    // The 20 × 10 frame's halo reaches the full 10 px on both axes.
    let halo = quads_of(&lamp(10.0, &[]), 1)[0];
    assert_eq!(halo.glow.unwrap().radius_uv, [0.5, 1.0]);
    // A radius past the art, in the shown frame or in one the clock never
    // selects, is rejected instead of being truncated.
    for view in [lamp(10.5, &[]), lamp(10.0, &[texture(4, 30, 8)])] {
        assert_eq!(
            compile(&view, SceneLimits::default()),
            Err(Error::InvalidValue)
        );
    }
}

#[test]
fn projection_overflow_is_rejected_rather_than_culled() {
    let tree = || {
        WorldObject::new(
            SemanticId(1),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, 16, 16),
        )
    };
    let mut view = iso_view(vec![tree()], HeightField::empty());
    view.camera.center = [f64::MAX, f64::MAX];
    assert_eq!(
        compile(&view, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    let bound = 1_099_511_627_776.0;
    assert_eq!(super::MAXIMUM_TILE_COORDINATE, 1 << 40);
    view.camera.center = [bound, -bound];
    assert!(compile(&view, SceneLimits::default()).is_ok());
    view.camera.center = [bound * 2.0, 0.0];
    assert_eq!(
        compile(&view, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    // Finite inputs whose projection overflows `f32` are invalid too.
    let mut lifted = iso_view(
        vec![tree()],
        HeightField {
            origin: [0, 0],
            width: 1,
            height: 1,
            heights: vec![Some(i32::MAX)],
        },
    );
    lifted.stretch.pixels_per_unit = f32::MAX;
    assert_eq!(
        compile(&lifted, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    let mut pushed = iso_view(vec![tree()], HeightField::empty());
    pushed.objects[0].offset_px = [f32::MAX, 0.0];
    pushed.camera.zoom = 8.0;
    assert_eq!(
        compile(&pushed, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
}

#[test]
fn height_lookups_never_overflow() {
    // A malformed field whose dimensions overflow the row arithmetic.
    let field = HeightField {
        origin: [0, 0],
        width: u32::MAX,
        height: u32::MAX,
        heights: vec![Some(5)],
    };
    assert_eq!(field.get(0, 0), Some(5));
    assert_eq!(field.get(1, 3_000_000_000), None);
    assert_eq!(field.get(i64::MIN, 0), None);
}

#[test]
fn quad_spans_are_validated_before_culling() {
    let limits = SceneLimits {
        maximum_dimension: 256,
        ..SceneLimits::default()
    };
    let art = |tile, side| {
        WorldObject::new(
            SemanticId(1),
            tile,
            3,
            Anchor::Standing,
            texture(2, side, side),
        )
    };
    for tile in [[0, 0], [40, 40]] {
        let mut view = iso_view(vec![art(tile, 31)], HeightField::empty());
        view.camera.zoom = 8.0;
        // 31 px art at 8× spans 248 px, within 256 less the 1 px margin.
        assert!(compile(&view, limits).is_ok(), "{tile:?}");
        // 32 px spans 256 px; in view or culled, the view is invalid.
        view.objects = vec![art(tile, 32)];
        assert_eq!(compile(&view, limits), Err(Error::InvalidValue), "{tile:?}");
        // Rotation widens the bounding box: 248 px at 45° spans 351 px.
        view.objects = vec![art(tile, 31)];
        view.objects[0].rotation_degrees = 45.0;
        assert_eq!(compile(&view, limits), Err(Error::InvalidValue), "{tile:?}");
        // Glow padding counts too: 28 px art with a 2 px halo spans 256 px.
        view.objects = vec![art(tile, 28)];
        view.objects[0].glow = Some(GlowEffect {
            color: [1.0; 4],
            radius_px: 2.0,
            pulse_millis: 0,
        });
        assert_eq!(compile(&view, limits), Err(Error::InvalidValue), "{tile:?}");
        // So does a frame the clock does not select yet.
        view.objects = vec![art(tile, 31)];
        view.objects[0].animation = Animation {
            frames: vec![texture(2, 31, 31), texture(3, 32, 32)],
            frame_millis: 100,
            phase_millis: 0,
        };
        assert_eq!(compile(&view, limits), Err(Error::InvalidValue), "{tile:?}");
    }
}

#[test]
fn bent_ground_spans_do_not_depend_on_position() {
    let limits = SceneLimits {
        maximum_dimension: 256,
        ..SceneLimits::default()
    };
    // A 1,200-unit step stretches each quarter-tile cell past 255 px.
    for tile in [[0, 0], [40, 40]] {
        let heights = HeightField {
            origin: tile,
            width: 2,
            height: 1,
            heights: vec![Some(0), Some(1_200)],
        };
        let mut view = iso_view(vec![ground(1, tile)], heights);
        view.stretch.rule = CornerRule::Max;
        assert_eq!(compile(&view, limits), Err(Error::InvalidValue), "{tile:?}");
        view.heights.heights[1] = Some(100);
        assert!(compile(&view, limits).is_ok(), "{tile:?}");
    }
}

#[test]
fn double_draw_is_for_opaque_art() {
    let tall = || {
        let mut object = WorldObject::new(
            SemanticId(1),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, 20, 80),
        );
        object.double_draw = true;
        object
    };
    let compiles = |object: WorldObject| {
        compile(
            &iso_view(vec![object], HeightField::empty()),
            SceneLimits::default(),
        )
    };
    assert!(compiles(tall()).is_ok());
    let mut faded = tall();
    faded.alpha = 0.5;
    assert_eq!(compiles(faded.clone()), Err(Error::InvalidValue));
    let mut glowing = tall();
    glowing.glow = Some(GlowEffect {
        color: [1.0; 4],
        radius_px: 2.0,
        pulse_millis: 0,
    });
    assert_eq!(compiles(glowing.clone()), Err(Error::InvalidValue));
    // Without the repeat, the same effects are fine.
    for mut object in [faded, glowing] {
        object.double_draw = false;
        assert!(compiles(object).is_ok());
    }
}

#[test]
fn ground_cannot_fill_height_field_holes() {
    let field = HeightField {
        origin: [0, 0],
        width: 2,
        height: 1,
        heights: vec![Some(4), None],
    };
    // The explicit hole at [1, 0] has no ground to draw.
    let holed = iso_view(vec![ground(1, [0, 0]), ground(2, [1, 0])], field.clone());
    assert_eq!(
        compile(&holed, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    // Standing art may still stand there, and tiles outside the field count
    // as height 0, like a view with no field at all.
    let mut tree = WorldObject::new(
        SemanticId(2),
        [1, 0],
        3,
        Anchor::Standing,
        texture(2, 16, 16),
    );
    let standing = iso_view(vec![ground(1, [0, 0]), tree.clone()], field.clone());
    assert!(compile(&standing, SceneLimits::default()).is_ok());
    tree.tile = [5, 5];
    let outside = iso_view(vec![ground(1, [0, 0]), ground(3, [5, 5]), tree], field);
    assert!(compile(&outside, SceneLimits::default()).is_ok());
}

#[test]
fn ground_footprints_cannot_cover_holes() {
    let mut view = iso_view(Vec::new(), HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.heights = HeightField {
        origin: [0, 0],
        width: 3,
        height: 2,
        heights: vec![Some(0), None, Some(0), Some(0), Some(0), Some(0)],
    };
    let wide = |tile, footprint| {
        let mut object =
            WorldObject::new(SemanticId(1), tile, 0, Anchor::Ground, texture(1, 32, 32));
        object.footprint = footprint;
        object
    };
    // The head tile [0, 0] has ground, but the footprint reaches the hole.
    view.objects = vec![wide([0, 0], [2, 1])];
    assert_eq!(
        compile(&view, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    view.objects = vec![wide([-5, -5], [7, 6])];
    assert_eq!(
        compile(&view, SceneLimits::default()),
        Err(Error::InvalidValue)
    );
    // Footprints that miss the hole, or lie outside the field, are fine.
    for (tile, footprint) in [([0, 1], [3, 1]), ([2, 0], [1, 2]), ([5, 5], [9, 9])] {
        view.objects = vec![wide(tile, footprint)];
        assert!(
            compile(&view, SceneLimits::default()).is_ok(),
            "{tile:?} {footprint:?}"
        );
    }
}

#[test]
fn animation_frames_are_bounded_before_traversal() {
    let animated = |id, frames: usize| {
        let mut object = WorldObject::new(
            SemanticId(id),
            [40, 40],
            3,
            Anchor::Standing,
            texture(2, 16, 16),
        );
        object.animation.frames = vec![texture(2, 16, 16); frames];
        object
    };
    let limit = Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    let view = |objects| iso_view(objects, HeightField::empty());
    assert!(compile(&view(vec![animated(1, 1_024)]), SceneLimits::default()).is_ok());
    assert_eq!(
        compile(&view(vec![animated(1, 1_025)]), SceneLimits::default()),
        limit
    );
    // Together, a view's animations list at most twice the quad budget.
    let small = SceneLimits {
        maximum_quads: 2,
        ..SceneLimits::default()
    };
    assert!(compile(&view(vec![animated(1, 2), animated(2, 2)]), small).is_ok());
    assert_eq!(
        compile(&view(vec![animated(1, 3), animated(2, 2)]), small),
        limit
    );
}

#[test]
fn height_fields_are_bounded_before_scanning() {
    let side = 2_049_u32;
    let mut view = iso_view(
        Vec::new(),
        HeightField {
            origin: [0, 0],
            width: side,
            height: side,
            heights: vec![None; (side * side) as usize],
        },
    );
    assert_eq!(
        compile(&view, SceneLimits::default()),
        Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
    );
    view.heights.width = 2_048;
    view.heights.height = 2_048;
    view.heights.heights.truncate(2_048 * 2_048);
    assert!(compile(&view, SceneLimits::default()).is_ok());
}

#[test]
fn every_emitted_quad_is_counted_before_culling() {
    let limits = |maximum_quads| SceneLimits {
        maximum_quads,
        ..SceneLimits::default()
    };
    // A glowing object emits a halo and its art, in view or not.
    for tile in [[0, 0], [40, 40]] {
        let mut lamp =
            WorldObject::new(SemanticId(1), tile, 3, Anchor::Standing, texture(3, 20, 20));
        lamp.glow = Some(GlowEffect {
            color: [1.0; 4],
            radius_px: 2.0,
            pulse_millis: 0,
        });
        let view = iso_view(vec![lamp], HeightField::empty());
        assert_eq!(
            compile(&view, limits(1)),
            Err(Error::Scene(tilewright_scene::Error::LimitExceeded)),
            "{tile:?}"
        );
        assert!(compile(&view, limits(2)).is_ok(), "{tile:?}");
    }
    // A bent isometric tile emits its whole mesh; a flat one a single quad.
    for tile in [[0, 0], [40, 40]] {
        let heights = HeightField {
            origin: tile,
            width: 2,
            height: 1,
            heights: vec![Some(0), Some(8)],
        };
        let bent = iso_view(vec![ground(1, tile)], heights);
        assert_eq!(
            compile(&bent, limits(15)),
            Err(Error::Scene(tilewright_scene::Error::LimitExceeded)),
            "{tile:?}"
        );
        assert!(compile(&bent, limits(16)).is_ok(), "{tile:?}");
        let flat = iso_view(vec![ground(1, tile)], HeightField::empty());
        assert!(compile(&flat, limits(1)).is_ok(), "{tile:?}");
    }
}

#[test]
fn animation_phase_holds_across_the_whole_clock() {
    let mut object = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(20, 16, 16),
    );
    object.animation = Animation {
        frames: vec![texture(20, 16, 16), texture(21, 16, 16)],
        frame_millis: 3,
        phase_millis: 1,
    };
    let mut view = iso_view(vec![object], HeightField::empty());
    // (2⁶⁴ − 1 + 1) / 3 is odd, so the second frame shows; a wrapped sum
    // would give 0 and the first.
    view.clock_millis = u64::MAX;
    assert_eq!(quads_of(&view, 1)[0].resource_id, ResourceId(21));
}

#[test]
fn texture_identities_are_bounded_across_every_frame() {
    // Off-screen objects and unselected frames count toward the bound.
    let named = |count: u64| {
        let mut object = WorldObject::new(
            SemanticId(1),
            [40, 40],
            3,
            Anchor::Standing,
            texture(1, 16, 16),
        );
        object.animation.frames = (1..=count).map(|id| texture(id, 16, 16)).collect();
        object.animation.frames.truncate(1_024);
        object
    };
    let objects = |total: u64| -> Vec<WorldObject> {
        (0..total.div_ceil(1_024))
            .map(|index| {
                let mut object = named(1_024);
                object.semantic_id = SemanticId(u32::try_from(index).unwrap() + 1);
                for (offset, frame) in object.animation.frames.iter_mut().enumerate() {
                    frame.id = ResourceId(index * 1_024 + offset as u64 + 1);
                }
                object
                    .animation
                    .frames
                    .truncate(usize::try_from((total - index * 1_024).min(1_024)).unwrap());
                object
            })
            .collect()
    };
    let view = |total| iso_view(objects(total), HeightField::empty());
    assert!(compile(&view(4_096), SceneLimits::default()).is_ok());
    assert_eq!(
        compile(&view(4_097), SceneLimits::default()),
        Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
    );
}

#[test]
fn raster_work_is_charged_before_culling() {
    let limits = SceneLimits {
        maximum_raster_samples: 1_000,
        ..SceneLimits::default()
    };
    let art = |id, tile, side| {
        WorldObject::new(
            SemanticId(id),
            tile,
            3,
            Anchor::Standing,
            texture(2, side, side),
        )
    };
    for tile in [[0, 0], [40, 40]] {
        // Each 20 px object costs at most 21 × 21 samples wherever it lies.
        let two = iso_view(
            vec![art(1, tile, 20), art(2, tile, 20)],
            HeightField::empty(),
        );
        assert!(compile(&two, limits).is_ok(), "{tile:?}");
        let three = iso_view(
            vec![art(1, tile, 20), art(2, tile, 20), art(3, tile, 20)],
            HeightField::empty(),
        );
        assert_eq!(
            compile(&three, limits),
            Err(Error::Scene(tilewright_scene::Error::LimitExceeded)),
            "{tile:?}"
        );
        // A frame the clock does not select yet counts at its own size.
        let mut animated = art(1, tile, 10);
        animated.animation = Animation {
            frames: vec![texture(2, 10, 10), texture(3, 40, 40)],
            frame_millis: 100,
            phase_millis: 0,
        };
        assert_eq!(
            compile(&iso_view(vec![animated], HeightField::empty()), limits),
            Err(Error::Scene(tilewright_scene::Error::LimitExceeded)),
            "{tile:?}"
        );
    }
}

/// Edges and texture-coordinate ranges of an axis-aligned quad.
fn edges(quad: &Quad) -> ([f32; 4], [f32; 4]) {
    let rect = quad.aligned_rect().expect("ground is a rectangle");
    (
        [rect.left, rect.top, rect.right, rect.bottom],
        [
            rect.uv_min[0],
            rect.uv_min[1],
            rect.uv_max[0],
            rect.uv_max[1],
        ],
    )
}

#[test]
fn neighbouring_ground_shares_pixel_edges_at_fractional_zoom() {
    let top_down = |zoom| {
        let mut view = iso_view(Vec::new(), HeightField::empty());
        view.camera.projection = Projection::TopDown { tile_size: 32 };
        view.camera.center = [1.37, 0.81];
        (view.camera.width, view.camera.height) = (197, 129);
        view.camera.zoom = zoom;
        view.objects = [[0, 0], [1, 0], [0, 1]]
            .iter()
            .zip(1..)
            .map(|(tile, id)| {
                WorldObject::new(SemanticId(id), *tile, 0, Anchor::Ground, texture(1, 32, 32))
            })
            .collect();
        view
    };
    // Full-size isometric art abuts its neighbours across the row and down
    // the column.
    let isometric = |zoom| {
        let mut view = iso_view(
            [[0, 0], [1, -1], [1, 1]]
                .iter()
                .zip(1..)
                .map(|(tile, id)| {
                    WorldObject::new(SemanticId(id), *tile, 1, Anchor::Ground, texture(1, 48, 24))
                })
                .collect(),
            HeightField::empty(),
        );
        view.camera.center = [0.63, 0.29];
        (view.camera.width, view.camera.height) = (197, 129);
        view.camera.zoom = zoom;
        view
    };
    for zoom in [0.3, 0.7, 1.1, 1.3, 2.6] {
        for view in [top_down(zoom), isometric(zoom)] {
            let (first, _) = edges(&quads_of(&view, 1)[0]);
            let (across, _) = edges(&quads_of(&view, 2)[0]);
            let (down, _) = edges(&quads_of(&view, 3)[0]);
            assert_eq!(first[2], across[0], "zoom {zoom}: right edge");
            assert_eq!(first[3], down[1], "zoom {zoom}: bottom edge");
            assert!(first.iter().all(|edge| edge.fract() == 0.0), "{first:?}");
        }
    }
}

#[test]
fn ground_texels_keep_their_world_positions_at_fractional_zoom() {
    // Diagonal neighbours overlap by half a tile, so one screen point lies
    // in both: it must fall 24 texels further right and 12 further down in
    // the western tile's art than in the eastern's, as it does unsnapped.
    for zoom in [0.3_f32, 0.7, 1.1, 1.3, 2.6] {
        let mut view = iso_view(
            vec![ground(1, [0, 0]), ground(2, [1, 0])],
            HeightField::empty(),
        );
        view.camera.center = [0.63, 0.29];
        view.camera.zoom = zoom;
        let texel = |id, axis: usize, at: f32| {
            let (edges, uvs) = edges(&quads_of(&view, id)[0]);
            let size = [48.0, 23.0][axis];
            let along = (at - edges[axis]) / (edges[axis + 2] - edges[axis]);
            (uvs[axis] + along * (uvs[axis + 2] - uvs[axis])) * size
        };
        let point = [52.5, 38.5];
        for (axis, offset) in [(0, 24.0), (1, 12.0)] {
            let shift = texel(1, axis, point[axis]) - texel(2, axis, point[axis]);
            assert!(
                (shift - offset).abs() < 0.01,
                "zoom {zoom} axis {axis}: {shift}"
            );
        }
        // Every pixel centre the art covers samples strictly inside it,
        // interpolated in `f32` as the reference rasteriser does.
        for id in [1, 2] {
            let (edges, uvs) = edges(&quads_of(&view, id)[0]);
            for axis in 0..2 {
                let (low, high) = (edges[axis], edges[axis + 2]);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                for pixel in low as u32..high as u32 {
                    #[allow(clippy::cast_precision_loss)]
                    let along = (pixel as f32 + 0.5 - low) / (high - low);
                    let uv = uvs[axis] + along * (uvs[axis + 2] - uvs[axis]);
                    assert!(uv > 0.0 && uv < 1.0, "zoom {zoom} axis {axis}: {uv}");
                }
            }
        }
    }
}

#[test]
fn whole_zooms_keep_ground_art_on_the_pixel_grid() {
    // The art moves onto the pixel grid as one piece and keeps its whole
    // texture, so pixel centres sample texel centres.
    for zoom in [1.0_f32, 2.0, 3.0] {
        let mut view = iso_view(
            vec![ground(1, [0, 0]), ground(2, [1, 0])],
            HeightField::empty(),
        );
        view.camera.center = [0.63, 0.29];
        view.camera.zoom = zoom;
        for id in [1, 2] {
            let (edges, uvs) = edges(&quads_of(&view, id)[0]);
            assert_eq!(uvs, [0.0, 0.0, 1.0, 1.0]);
            assert!(edges.iter().all(|edge| edge.fract() == 0.0), "{edges:?}");
            assert_eq!(
                [edges[2] - edges[0], edges[3] - edges[1]],
                [48.0 * zoom, 23.0 * zoom]
            );
        }
    }
}

#[test]
fn standing_art_keeps_its_exact_size_at_fractional_zoom() {
    // Standing art moves freely rather than tiling, so it keeps its scaled
    // size wherever it lies instead of gaining or losing a pixel.
    for center in [[0.5, 0.5], [0.61, 0.47], [0.83, 0.12]] {
        let mut view = iso_view(
            vec![WorldObject::new(
                SemanticId(1),
                [0, 0],
                3,
                Anchor::Standing,
                texture(2, 40, 60),
            )],
            HeightField::empty(),
        );
        view.camera.center = center;
        view.camera.zoom = 0.7;
        let (edges, uvs) = edges(&quads_of(&view, 1)[0]);
        assert_eq!(uvs, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!([edges[0].fract(), edges[1].fract()], [0.0, 0.0]);
        assert!((edges[2] - edges[0] - 28.0).abs() < 1e-4, "{edges:?}");
        assert!((edges[3] - edges[1] - 42.0).abs() < 1e-4, "{edges:?}");
    }
}

#[test]
fn ground_under_a_pixel_keeps_texture_coordinates_in_bounds() {
    // Tiles a tenth of a pixel across either cover one pixel or none.
    let mut view = iso_view(Vec::new(), HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 2 };
    view.camera.zoom = 0.05;
    view.objects = (0..400)
        .map(|index| {
            WorldObject::new(
                SemanticId(index + 1),
                [i64::from(index % 20) - 10, i64::from(index / 20) - 10],
                0,
                Anchor::Ground,
                texture(1, 2, 2),
            )
        })
        .collect();
    let scene = compile(&view, SceneLimits::default()).unwrap();
    assert!(!scene.quads().is_empty());
    for quad in scene.quads() {
        let (edges, uvs) = edges(quad);
        assert!(uvs.iter().all(|uv| (0.0..=1.0).contains(uv)));
        assert_eq!([uvs[0], uvs[1]], [uvs[2], uvs[3]]);
        assert_eq!([edges[2] - edges[0], edges[3] - edges[1]], [1.0, 1.0]);
    }
}

#[test]
fn ground_edges_at_the_view_origin_are_positive_zero() {
    // Consumers may hash or pack quad positions bit for bit, so an edge on
    // the view's top or left side must not be negative zero.
    for zoom in [0.25_f32, 0.5, 1.0, 2.0] {
        let mut view = iso_view(Vec::new(), HeightField::empty());
        view.camera.projection = Projection::TopDown { tile_size: 32 };
        // The tile's top-left corner lands on the view's.
        view.camera.center = [1.0 / f64::from(zoom); 2];
        (view.camera.width, view.camera.height) = (64, 64);
        view.camera.zoom = zoom;
        view.objects = vec![WorldObject::new(
            SemanticId(1),
            [0, 0],
            0,
            Anchor::Ground,
            texture(1, 32, 32),
        )];
        let quad = quads_of(&view, 1)[0];
        assert!(
            quad.positions
                .iter()
                .flatten()
                .all(|value| value.to_bits() != (-0.0_f32).to_bits()),
            "zoom {zoom}: {:?}",
            quad.positions
        );
        assert_eq!(quad.positions[0], [0.0, 0.0], "zoom {zoom}");
    }
}

#[test]
fn ground_tie_offset_and_margin_keep_their_reviewed_values() {
    // The testkit's tie cameras (`tie_centres` in its seams tests) are
    // built for exactly this offset, and the margin is what covers them:
    // changing either needs new tie cameras there, not just a new value.
    assert_eq!(super::GROUND_TIE_OFFSET_PX, 1.0 / 128.0);
    assert_eq!(super::GROUND_UV_MARGIN, 1.0 / 65_536.0);
}

/// A larger isometric view centred near the origin, so no test tile is
/// culled.
fn ground_first_view(objects: Vec<WorldObject>, heights: HeightField) -> WorldView {
    let mut view = iso_view(objects, heights);
    view.camera.width = 320;
    view.camera.height = 240;
    view.camera.center = [1.0, 1.0];
    view
}

fn tall(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::new(
        SemanticId(id),
        tile,
        3,
        Anchor::Standing,
        texture(2, 40, 90),
    )
}

/// Ground on tiles (0, 0) to (1, 1) as IDs 1 to 4, and a tall object on
/// (0, 0) as ID 10.
fn tall_on_a_square(heights: HeightField) -> WorldView {
    let objects = vec![
        tall(10, [0, 0]),
        ground(1, [0, 0]),
        ground(2, [1, 0]),
        ground(3, [0, 1]),
        ground(4, [1, 1]),
    ];
    ground_first_view(objects, heights)
}

#[test]
fn tall_art_draws_over_flat_ground_on_the_next_diagonal() {
    // Ground on diagonal 1 draws before the tall object on diagonal 0;
    // ground on diagonal 2 still draws after it.
    let view = tall_on_a_square(HeightField::empty());
    assert_eq!(painter_ids(&view), [1, 3, 2, 10, 4]);
    // A raised object stands over flat ground the same way.
    let raised = tall_on_a_square(field([0, 0], 2, 2, &[Some(8), Some(8), Some(8), Some(8)]));
    assert_eq!(painter_ids(&raised), [1, 3, 2, 10, 4]);
}

#[test]
fn ground_raised_in_front_still_hides_the_art_behind() {
    // Without stretching, tile (1, 0) is a flat raised tile.
    let mut view = tall_on_a_square(field([0, 0], 2, 2, &[Some(0), Some(16), Some(0), Some(0)]));
    view.stretch.enabled = false;
    assert_eq!(painter_ids(&view), [1, 3, 10, 2, 4]);
    // Ground exactly at the object's base does not rise in front of it.
    view.objects[0].z = 16;
    assert_eq!(painter_ids(&view), [1, 3, 2, 10, 4]);
    // With no lift per height unit, nothing rises on screen.
    view.objects[0].z = 0;
    view.stretch.pixels_per_unit = 0.0;
    assert_eq!(painter_ids(&view), [1, 3, 2, 10, 4]);
}

#[test]
fn ramps_and_cliffs_in_front_keep_hiding_what_they_rise_over() {
    // A ramp: with mean corners, tile (1, 0) rises away from the object and
    // the corner the object stands on rises too, so both tiles of the next
    // diagonal climb above its base.
    let heights = field([0, 0], 2, 2, &[Some(0), Some(8), Some(0), Some(0)]);
    let ramp = tall_on_a_square(heights.clone());
    assert_eq!(painter_ids(&ramp), [1, 10, 3, 2, 4]);
    // A cliff: beyond the threshold tile (1, 0) keeps a hard edge, so tile
    // (0, 1) stays flat at the object's base and draws first.
    let mut cliff = tall_on_a_square(field([0, 0], 2, 2, &[Some(0), Some(24), Some(0), Some(0)]));
    cliff.stretch.cliff_threshold = Some(8);
    assert_eq!(painter_ids(&cliff), [1, 3, 10, 2, 4]);
    // Standing on top of the cliff, art draws over the lower ground in
    // front of it.
    cliff.objects[0].tile = [1, 0];
    cliff.objects.push(ground(5, [2, 0]));
    cliff.heights = field(
        [0, 0],
        3,
        2,
        &[Some(0), Some(24), Some(0), Some(0), Some(0), Some(0)],
    );
    assert_eq!(painter_ids(&cliff), [1, 3, 2, 4, 5, 10]);
}

#[test]
fn translucent_and_glowing_tall_art_draws_once_over_flat_ground() {
    let mut view = tall_on_a_square(HeightField::empty());
    view.objects[0].alpha = 0.5;
    view.objects[0].glow = Some(GlowEffect {
        color: [1.0, 0.5, 0.0, 1.0],
        radius_px: 4.0,
        pulse_millis: 0,
    });
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let parts: Vec<(u32, u16)> = scene
        .quads()
        .iter()
        .map(|quad| (quad.semantic_id.0, quad.part))
        .collect();
    assert_eq!(
        parts,
        [(1, 0), (3, 0), (2, 0), (10, 1), (10, 2), (4, 0)],
        "halo and art each draw once, after the ground they stand in front of"
    );
}

#[test]
fn wide_footprints_draw_over_flat_ground_along_their_front() {
    // A 2 × 2 object 96 px wide fronts on tile (1, 1), diagonal 2. Ground
    // IDs are 100 × diagonal + x.
    let mut wide = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(2, 96, 120),
    );
    wide.footprint = [2, 2];
    let mut objects = vec![wide];
    for diagonal in 0..=4_i64 {
        for x in 0..=diagonal {
            let id = u32::try_from(100 * diagonal + x).unwrap() + 100;
            objects.push(ground(id, [x, diagonal - x]));
        }
    }
    let mut view = ground_first_view(objects, HeightField::empty());
    let order = painter_ids(&view);
    let wide_at = order.iter().position(|id| *id == 1).unwrap();
    // Every ground tile of diagonals 0 to 3 draws first: on diagonal 3 the
    // art reaches all four tiles. Diagonal 4 follows.
    assert!(order[..wide_at].iter().all(|id| *id < 500));
    assert_eq!(order[..wide_at].len(), 10);
    assert!(order[wide_at + 1..].iter().all(|id| *id >= 500));
    // Raising one tile of diagonal 3 sends only that tile after the object.
    view.heights = field([0, 0], 4, 1, &[Some(0), Some(0), Some(0), Some(16)]);
    view.stretch.enabled = false;
    let order = painter_ids(&view);
    let wide_at = order.iter().position(|id| *id == 1).unwrap();
    assert_eq!(
        order[wide_at + 1],
        403,
        "raised tile (3, 0) still covers the object"
    );
    assert_eq!(order[..wide_at].len(), 9);
}

#[test]
fn only_standing_art_the_ground_can_overlap_holds_it_back() {
    // Two objects on diagonal 0 far apart along it: a low one at (4, -4)
    // and a raised one at (0, 0) whose next-diagonal ground is level with
    // its base. The low one does not reach the raised one's neighbours.
    let mut objects = vec![
        tall(10, [0, 0]),
        tall(11, [4, -4]),
        ground(1, [1, 0]),
        ground(2, [0, 1]),
        ground(3, [5, -4]),
    ];
    objects[0].z = 0;
    let mut view = ground_first_view(objects, HeightField::empty());
    view.camera.width = 640;
    view.camera.center = [2.0, -1.0];
    view.stretch.enabled = false;
    view.heights = field(
        [0, -4],
        6,
        6,
        &(0..36)
            .map(|index| {
                let (x, y) = (index % 6, index / 6 - 4);
                Some(if (x, y) == (4, -4) || (x, y) == (5, -4) {
                    0
                } else {
                    8
                })
            })
            .collect::<Vec<_>>(),
    );
    // Tile (0, 0) and its neighbours stand at 8, (4, -4) and (5, -4) at 0.
    assert_eq!(painter_ids(&view), [2, 1, 3, 10, 11]);
}

#[test]
fn art_too_wide_to_mark_tiles_holds_back_its_whole_next_diagonal() {
    // Object 10 sinks 1 unit below the flat ground. Ground 1 is far along
    // diagonal 1, beyond the reach of any art here; ground 2 is beside the
    // object.
    let view = |width: u32| {
        let mut object = WorldObject::new(
            SemanticId(10),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, width, 40),
        );
        object.z = -1;
        let mut view = ground_first_view(
            vec![object, ground(1, [30, -29]), ground(2, [1, 0])],
            HeightField::empty(),
        );
        view.camera.width = 4_000;
        view
    };
    // Narrow art holds back only the ground it can reach.
    assert_eq!(painter_ids(&view(40)), [1, 10, 2]);
    // Art reaching more tiles than the bound marks holds back the whole
    // diagonal.
    assert_eq!(painter_ids(&view(2_000)), [10, 2, 1]);
}

#[test]
fn ground_first_ordering_is_deterministic() {
    // Many standing objects and ground tiles on hilly terrain: every
    // compile, each with freshly seeded maps, gives the same scene.
    let mut objects = Vec::new();
    let mut heights = Vec::new();
    for y in 0..8_i64 {
        for x in 0..8_i64 {
            heights.push(Some(i32::try_from((x * 3 + y * 5) % 4).unwrap() * 4));
            objects.push(ground(u32::try_from(1 + y * 8 + x).unwrap(), [x, y]));
            if (x + y) % 3 == 0 {
                let mut object = tall(u32::try_from(100 + y * 8 + x).unwrap(), [x, y]);
                object.z = i32::try_from(x % 3).unwrap();
                objects.push(object);
            }
        }
    }
    let view = ground_first_view(objects, field([0, 0], 8, 8, &heights));
    let first = compile(&view, SceneLimits::default()).unwrap();
    for _ in 0..16 {
        assert_eq!(compile(&view, SceneLimits::default()).unwrap(), first);
    }
    // The object order of the input does not change which ground goes
    // first, only how exact ties fall.
    let mut reversed = view.clone();
    reversed.objects.reverse();
    assert_eq!(painter_ids(&reversed), painter_ids(&view));
}

#[test]
fn top_down_order_ignores_ground_first() {
    // Tall art on row 0 over ground ranks and over a ground-anchored
    // object above the ground ranks: top-down keeps ground ranks first and
    // orders everything else by row, whatever the heights.
    let mut view = iso_view(Vec::new(), field([0, 0], 2, 2, &[Some(0); 4]));
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.camera.center = [1.0, 1.0];
    view.objects = vec![
        WorldObject::new(
            SemanticId(1),
            [0, 0],
            3,
            Anchor::Standing,
            texture(2, 32, 80),
        ),
        WorldObject::new(SemanticId(2), [0, 1], 0, Anchor::Ground, texture(1, 32, 32)),
        WorldObject::new(SemanticId(3), [0, 1], 2, Anchor::Ground, texture(1, 32, 32)),
        WorldObject::new(SemanticId(4), [0, 0], 0, Anchor::Ground, texture(1, 32, 32)),
    ];
    assert_eq!(painter_ids(&view), [4, 2, 1, 3]);
    view.heights = field([0, 0], 2, 2, &[Some(0), Some(0), Some(-8), Some(0)]);
    assert_eq!(painter_ids(&view), [4, 2, 1, 3]);
}

#[test]
fn ground_first_reach_stays_bounded_at_tiny_zooms() {
    // The snapping margin grows as the zoom shrinks; at the smallest zooms
    // every object holds back its whole next diagonal instead of
    // overflowing the column arithmetic.
    let mut view = tall_on_a_square(HeightField::empty());
    for zoom in [1e-3, 1e-12, f32::MIN_POSITIVE, 1e-45] {
        view.camera.zoom = zoom;
        compile(&view, SceneLimits::default()).unwrap();
    }
    // With the object sunk below the ground, it holds back all of its next
    // diagonal; the order is decided before culling drops the quads.
    view.objects[0].z = -1;
    view.camera.zoom = 1e-12;
    let first = super::Projector::new(&view, SceneLimits::default()).ground_first(&view);
    // Objects: the tall one, then ground (0, 0), (1, 0), (0, 1), (1, 1).
    assert_eq!(first, [false, true, false, false, true]);
}

#[test]
fn double_draw_repeats_stay_under_raised_ground_two_diagonals_ahead() {
    // The repeat draws in the slot of diagonal 2, so raised ground there
    // must still follow it, or the unpickable repeat would paint over
    // ground that picking reports.
    let mut object = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(2, 20, 80),
    );
    object.double_draw = true;
    let mut view = ground_first_view(
        vec![
            object,
            ground(2, [1, 0]),
            ground(3, [0, 1]),
            ground(4, [1, 1]),
        ],
        field([0, 0], 2, 2, &[Some(0), Some(0), Some(0), Some(16)]),
    );
    view.stretch.enabled = false;
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let order: Vec<(u32, bool)> = scene
        .quads()
        .iter()
        .map(|quad| (quad.semantic_id.0, quad.pickable))
        .collect();
    assert_eq!(
        order,
        [(3, true), (2, true), (1, true), (1, false), (4, true)]
    );
    // Flat ground on diagonal 2 still draws first.
    view.heights = HeightField::empty();
    assert_eq!(painter_ids(&view), [3, 2, 1, 4, 1]);
}

#[test]
fn double_drawn_ground_repeats_before_the_ground_it_reaches() {
    // Ground (0, 0) repeats in the slot of diagonal 2. The ground there it
    // can reach, (1, 1) and (2, 0), follows the repeat as in 0.8; (3, -1)
    // is out of reach and draws first.
    let mut repeated = ground(1, [0, 0]);
    repeated.double_draw = true;
    let view = ground_first_view(
        vec![
            repeated,
            ground(4, [1, 1]),
            ground(5, [2, 0]),
            ground(6, [3, -1]),
        ],
        HeightField::empty(),
    );
    let scene = compile(&view, SceneLimits::default()).unwrap();
    let order: Vec<(u32, bool)> = scene
        .quads()
        .iter()
        .map(|quad| (quad.semantic_id.0, quad.pickable))
        .collect();
    assert_eq!(
        order,
        [(1, true), (6, true), (1, false), (4, true), (5, true)]
    );
}

#[test]
fn huge_offsets_cannot_overflow_the_ground_first_columns() {
    // Objects on both diagonal parities with offsets far beyond any tile,
    // and with ranges that straddle the edge of where ground can lie.
    #[allow(clippy::cast_precision_loss)]
    let bound = 2.0 * super::MAXIMUM_TILE_COORDINATE as f32;
    for tile in [[0, 1], [-3, -3], [super::MAXIMUM_TILE_COORDINATE, 0]] {
        for offset in [1e38, -1e38, f32::MAX, -f32::MAX, 1e15, -1e15, bound * 24.0] {
            let mut object = tall(10, tile);
            object.offset_px = [offset, 0.0];
            object.double_draw = true;
            let view = ground_first_view(
                vec![object, ground(1, [1, 1]), ground(2, [-2, -2])],
                HeightField::empty(),
            );
            let first = super::Projector::new(&view, SceneLimits::default()).ground_first(&view);
            assert_eq!(first.len(), 3);
            // Emission may reject the view; ordering must not panic first.
            let _ = compile(&view, SceneLimits::default());
        }
    }
}

/// Which of [object, (1, 0), (2, -1), (-1, 2)] go first, with the object
/// on (0, 0) sunk below the flat ground so any tile it reaches is held
/// back. (2, -1) and (-1, 2) are on diagonal 1 at columns 3 and -3, 72 px
/// either side of the object's foot.
fn reached(object: WorldObject, zoom: f32, heights: HeightField) -> Vec<bool> {
    let mut view = ground_first_view(
        vec![
            object,
            ground(1, [1, 0]),
            ground(2, [2, -1]),
            ground(3, [-1, 2]),
        ],
        heights,
    );
    view.camera.zoom = zoom;
    super::Projector::new(&view, SceneLimits::default()).ground_first(&view)
}

fn sunk(width: u32, height: u32) -> WorldObject {
    let mut object = WorldObject::new(
        SemanticId(10),
        [0, 0],
        3,
        Anchor::Standing,
        texture(2, width, height),
    );
    object.z = -1;
    object
}

// Ground art 48 px wide reaches 24 × 24 / 23 px from its centre when bent,
// and the margin is 2 / zoom px, so art reaches column 3 once its own half
// width passes 72 − 25.04 − 2 / zoom px.

#[test]
fn the_x_offset_moves_what_art_reaches() {
    assert_eq!(
        reached(sunk(20, 40), 1.0, HeightField::empty())[1..],
        [false, true, true]
    );
    let mut right = sunk(20, 40);
    right.offset_px = [40.0, 0.0];
    assert_eq!(
        reached(right, 1.0, HeightField::empty())[1..],
        [false, false, true]
    );
    let mut left = sunk(20, 40);
    left.offset_px = [-40.0, 0.0];
    // Shifted left, it no longer reaches (1, 0) either.
    assert_eq!(
        reached(left, 1.0, HeightField::empty())[1..],
        [true, true, false]
    );
}

#[test]
fn scale_widens_what_art_reaches() {
    let mut scaled = sunk(20, 40);
    scaled.scale = [5.0, 1.0];
    assert_eq!(
        reached(scaled, 1.0, HeightField::empty())[1..],
        [false, false, false]
    );
}

#[test]
fn rotation_widens_what_art_reaches() {
    assert_eq!(
        reached(sunk(80, 80), 1.0, HeightField::empty())[1..],
        [false, true, true]
    );
    let mut rotated = sunk(80, 80);
    rotated.rotation_degrees = 45.0;
    assert_eq!(
        reached(rotated, 1.0, HeightField::empty())[1..],
        [false, false, false]
    );
}

#[test]
fn glow_widens_what_art_reaches() {
    let mut glowing = sunk(80, 80);
    glowing.glow = Some(GlowEffect {
        color: [1.0; 4],
        radius_px: 5.0,
        pulse_millis: 0,
    });
    assert_eq!(
        reached(glowing, 1.0, HeightField::empty())[1..],
        [false, false, false]
    );
}

#[test]
fn bent_ground_reaches_past_its_cell() {
    // Tile (2, -1) is raised and bent by its flat neighbours, and the
    // object stands at height 0. Art 90 px wide reaches it only through the
    // bent mesh's extra reach: 45 + 25.04 + 2 ≥ 72 > 45 + 24 + 2.
    let mut heights = vec![Some(0); 9];
    heights[4] = Some(8);
    let mut object = sunk(90, 40);
    object.z = 0;
    let first = reached(object, 1.0, field([1, -2], 3, 3, &heights));
    assert!(!first[2], "the bent raised tile is held back");
    // Art 88 px wide does not reach it.
    let mut object = sunk(88, 40);
    object.z = 0;
    let first = reached(object, 1.0, field([1, -2], 3, 3, &heights));
    assert!(first[2]);
}

#[test]
fn the_snapping_margin_widens_reach_at_fractional_zoom() {
    // At zoom 1.5 the margin is 4/3 px: 46 + 25.04 + 1.33 ≥ 72, while
    // 45 + 25.04 + 1.33 < 72.
    assert_eq!(
        reached(sunk(92, 40), 1.5, HeightField::empty())[1..],
        [false, false, false]
    );
    assert_eq!(
        reached(sunk(90, 40), 1.5, HeightField::empty())[1..],
        [false, true, true]
    );
}

#[test]
fn wide_double_drawn_art_holds_back_raised_ground_two_diagonals_ahead() {
    // Art 800 px wide reaches more tiles than the bound marks, so it holds
    // back whole diagonals; its repeat's diagonal 2 holds back raised (1, 1)
    // while flat (1, 0) and (0, 1) on diagonal 1 still draw first.
    let mut object = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(2, 800, 80),
    );
    object.double_draw = true;
    let mut view = ground_first_view(
        vec![
            object,
            ground(2, [1, 0]),
            ground(3, [0, 1]),
            ground(4, [1, 1]),
        ],
        field([0, 0], 2, 2, &[Some(0), Some(0), Some(0), Some(16)]),
    );
    view.stretch.enabled = false;
    let first = super::Projector::new(&view, SceneLimits::default()).ground_first(&view);
    assert_eq!(first, [false, true, true, false]);
}
