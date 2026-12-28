// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, AnimationFrame, AnimationMode, Camera, ContactShadow, CornerRule, Error,
    GlowEffect, HeightField, Projection, RetainedWorld, RoundFog, Stretch, TextureRef, UpdateError,
    Water, WorldObject, WorldUpdate, WorldView, compile,
};
use tilewright_scene::{
    Bloom, Digest256, Grade, MAXIMUM_BLOOM_RADIUS, Quad, ResourceId, Reveal, Sampling, SceneLimits,
    SemanticId, TextureRect, WATER_REPEAT,
};

pub(crate) fn texture(id: u64, width: u32, height: u32) -> TextureRef {
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256([7; 32]),
        width,
        height,
    }
}

pub(crate) fn iso_view(objects: Vec<WorldObject>, heights: HeightField) -> WorldView {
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
        levels: std::collections::BTreeMap::new(),
        surfaces: std::collections::BTreeMap::new(),
        cut_at_floors: false,
        cutaway: None,
        fog: std::collections::BTreeMap::new(),
        fog_style: crate::FogStyle::default(),
        lighting: None,
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        cover: None,
        land: std::collections::BTreeMap::new(),
        smooth_edges: false,
        lights: std::collections::BTreeMap::new(),
        walls: std::collections::BTreeMap::new(),
        ambient: std::collections::BTreeMap::new(),
        effects: std::collections::BTreeMap::new(),
        effect_style: crate::EffectStyle::default(),
        slope_light: crate::SlopeLight::default(),
        ground_pictures: std::collections::BTreeMap::new(),
        objects,
    }
}

pub(crate) fn ground(id: u32, tile: [i64; 2]) -> WorldObject {
    WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture(1, 48, 23))
}

pub(crate) fn field(
    origin: [i64; 2],
    width: u32,
    height: u32,
    heights: &[Option<i32>],
) -> HeightField {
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

pub(crate) fn quads_of(view: &WorldView, id: u32) -> Vec<Quad> {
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
    object.animation = Animation::uniform(
        [
            texture(20, 16, 16),
            texture(21, 16, 16),
            texture(22, 16, 16),
        ],
        100,
        50,
    );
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
        object.animation = Animation::uniform([valid, frame], 100, 0);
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
    let edits: [fn(&mut WorldObject); 7] = [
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
        |object| object.underfoot = true,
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
        object
            .animation
            .frames
            .extend(frames.iter().map(|frame| AnimationFrame::whole(*frame, 0)));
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
        view.objects[0].animation =
            Animation::uniform([texture(2, 31, 31), texture(3, 32, 32)], 100, 0);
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
        object.animation.frames = vec![AnimationFrame::whole(texture(2, 16, 16), 0); frames];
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
    object.animation = Animation::uniform([texture(20, 16, 16), texture(21, 16, 16)], 3, 1);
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
        object.animation.frames = (1..=count)
            .map(|id| AnimationFrame::whole(texture(id, 16, 16), 0))
            .collect();
        object.animation.frames.truncate(1_024);
        object
    };
    let objects = |total: u64| -> Vec<WorldObject> {
        (0..total.div_ceil(1_024))
            .map(|index| {
                let mut object = named(1_024);
                object.semantic_id = SemanticId(u32::try_from(index).unwrap() + 1);
                for (offset, frame) in object.animation.frames.iter_mut().enumerate() {
                    frame.texture.id = ResourceId(index * 1_024 + offset as u64 + 1);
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
        animated.animation = Animation::uniform([texture(2, 10, 10), texture(3, 40, 40)], 100, 0);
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
pub(crate) fn ground_first_view(objects: Vec<WorldObject>, heights: HeightField) -> WorldView {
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
    // Its front draws last, after all that lies above its rear tiles.
    let wide_at = order.iter().rposition(|id| *id == 1).unwrap();
    let ground_before = |order: &[u32]| order.iter().filter(|id| **id != 1).count();
    // Every ground tile of diagonals 0 to 3 draws first: on diagonal 3 the
    // art reaches all four tiles. Diagonal 4 follows.
    assert!(order[..wide_at].iter().all(|id| *id < 500));
    assert_eq!(ground_before(&order[..wide_at]), 10);
    assert!(order[wide_at + 1..].iter().all(|id| *id >= 500));
    // Raising one tile of diagonal 3 sends only that tile after the object.
    view.heights = field([0, 0], 4, 1, &[Some(0), Some(0), Some(0), Some(16)]);
    view.stretch.enabled = false;
    let order = painter_ids(&view);
    let wide_at = order.iter().rposition(|id| *id == 1).unwrap();
    assert_eq!(
        order[wide_at + 1],
        403,
        "raised tile (3, 0) still covers the object"
    );
    assert_eq!(ground_before(&order[..wide_at]), 9);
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
    let first = super::Projector::new(&view, SceneLimits::default())
        .ground_first(&view, &view.objects.iter().collect::<Vec<_>>());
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
            let first = super::Projector::new(&view, SceneLimits::default())
                .ground_first(&view, &view.objects.iter().collect::<Vec<_>>());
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
pub(crate) fn reached(object: WorldObject, zoom: f32, heights: HeightField) -> Vec<bool> {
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
    super::Projector::new(&view, SceneLimits::default())
        .ground_first(&view, &view.objects.iter().collect::<Vec<_>>())
}

pub(crate) fn sunk(width: u32, height: u32) -> WorldObject {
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
    let first = super::Projector::new(&view, SceneLimits::default())
        .ground_first(&view, &view.objects.iter().collect::<Vec<_>>());
    assert_eq!(first, [false, true, true, false]);
}

fn texels(x: u32, y: u32, width: u32, height: u32) -> TextureRect {
    TextureRect {
        x,
        y,
        width,
        height,
    }
}

/// The texture ID each animation frame shows over `clocks`, for frames
/// whose textures are IDs 1, 2, 3, ….
fn shown(animation: &Animation, clocks: impl IntoIterator<Item = u64>) -> Vec<u64> {
    let mut object = WorldObject::new(
        SemanticId(1),
        [0, 0],
        3,
        Anchor::Standing,
        texture(1, 16, 16),
    );
    object.animation = animation.clone();
    let mut view = iso_view(vec![object], HeightField::empty());
    clocks
        .into_iter()
        .map(|clock| {
            view.clock_millis = clock;
            quads_of(&view, 1)[0].resource_id.0
        })
        .collect()
}

/// Frames with textures 1, 2, 3, … lasting `millis` each.
fn timed(millis: &[u32], mode: AnimationMode, phase_millis: u32) -> Animation {
    Animation {
        frames: (1..)
            .zip(millis)
            .map(|(id, millis)| AnimationFrame::whole(texture(id, 16, 16), *millis))
            .collect(),
        mode,
        phase_millis,
    }
}

#[test]
fn a_sheet_frame_draws_its_rectangle_at_the_rectangle_size() {
    let sheet = texture(9, 64, 64);
    let cell = texels(16, 32, 16, 24);
    let mut framed = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
    framed.animation = Animation::sheet(sheet, [cell], 0, 0);
    framed.offset_px = [2.0, -3.0];
    framed.scale = [2.0, 1.0];
    let quad = quads_of(&iso_view(vec![framed.clone()], HeightField::empty()), 1)[0];
    assert_eq!(quad.frame, Some(cell));
    assert_eq!(quad.resource_id, ResourceId(9));
    assert_eq!(quad.uvs, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    // It sits exactly where a whole texture of the rectangle's size would.
    let mut whole = framed.clone();
    whole.animation = Animation::still(texture(9, 16, 24));
    let reference = quads_of(&iso_view(vec![whole], HeightField::empty()), 1)[0];
    assert_eq!(quad.positions, reference.positions);
    assert_eq!(reference.frame, None);
    let rect = quad.aligned_rect().unwrap();
    assert_eq!(
        (rect.right - rect.left, rect.bottom - rect.top),
        (32.0, 24.0)
    );
    // So does ground: a top-down tile maps its rectangle onto the tile.
    let mut ground = WorldObject::new(SemanticId(2), [0, 0], 0, Anchor::Ground, sheet);
    ground.animation = Animation::sheet(sheet, [texels(0, 48, 16, 16)], 0, 0);
    let mut view = iso_view(vec![ground], HeightField::empty());
    view.camera.projection = Projection::TopDown { tile_size: 16 };
    let quad = quads_of(&view, 2)[0];
    assert_eq!(quad.frame, Some(texels(0, 48, 16, 16)));
}

#[test]
fn sheet_frames_of_other_sizes_follow_the_clock() {
    let sheet = texture(9, 64, 64);
    let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
    object.animation =
        Animation::sheet(sheet, [texels(0, 0, 16, 16), texels(16, 0, 8, 32)], 100, 0);
    let mut view = iso_view(vec![object], HeightField::empty());
    let size = |view: &WorldView| {
        let quad = quads_of(view, 1)[0];
        let rect = quad.aligned_rect().unwrap();
        (quad.frame, rect.right - rect.left, rect.bottom - rect.top)
    };
    assert_eq!(size(&view), (Some(texels(0, 0, 16, 16)), 16.0, 16.0));
    view.clock_millis = 100;
    assert_eq!(size(&view), (Some(texels(16, 0, 8, 32)), 8.0, 32.0));
}

#[test]
fn frame_rectangles_are_nonempty_and_inside_their_texture() {
    let sheet = texture(9, 64, 32);
    let compiles = |cell: TextureRect| {
        let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
        // The clock selects only the first frame; the second is checked too.
        object.animation = Animation::sheet(sheet, [texels(0, 0, 16, 16), cell], 100, 0);
        compile(
            &iso_view(vec![object], HeightField::empty()),
            SceneLimits::default(),
        )
    };
    for valid in [
        texels(0, 0, 64, 32),
        texels(63, 31, 1, 1),
        texels(48, 16, 16, 16),
    ] {
        assert!(compiles(valid).is_ok(), "{valid:?}");
    }
    for invalid in [
        texels(0, 0, 0, 16),
        texels(0, 0, 16, 0),
        texels(49, 0, 16, 16),
        texels(0, 17, 16, 16),
        texels(64, 0, 1, 1),
        texels(u32::MAX, 0, 2, 2),
        texels(0, u32::MAX, 1, 1),
        texels(0, 0, u32::MAX, 1),
    ] {
        assert_eq!(compiles(invalid), Err(Error::InvalidValue), "{invalid:?}");
    }
}

#[test]
fn glow_radius_and_sample_budget_use_the_frame_rectangle() {
    let sheet = texture(9, 64, 64);
    let glowing = |cell: TextureRect, radius_px: f32| {
        let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
        object.animation = Animation::sheet(sheet, [cell], 0, 0);
        object.glow = Some(GlowEffect {
            color: [1.0; 4],
            radius_px,
            pulse_millis: 0,
        });
        compile(
            &iso_view(vec![object], HeightField::empty()),
            SceneLimits::default(),
        )
    };
    assert!(glowing(texels(0, 0, 8, 12), 8.0).is_ok());
    assert_eq!(glowing(texels(0, 0, 8, 12), 9.0), Err(Error::InvalidValue));
    // A frame the clock does not select is charged at its rectangle's size.
    let limits = SceneLimits {
        maximum_raster_samples: 17 * 17,
        ..SceneLimits::default()
    };
    let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
    object.animation = Animation::sheet(sheet, [texels(0, 0, 16, 16)], 100, 0);
    let view = |object: &WorldObject| iso_view(vec![object.clone()], HeightField::empty());
    assert!(compile(&view(&object), limits).is_ok());
    object.animation =
        Animation::sheet(sheet, [texels(0, 0, 16, 16), texels(0, 0, 16, 17)], 100, 0);
    assert_eq!(
        compile(&view(&object), limits),
        Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
    );
}

#[test]
fn a_sheet_counts_as_one_texture_however_many_frames_it_gives() {
    let sheet = texture(9, 64, 64);
    // More frames than the scene may name textures, all from one sheet.
    let objects = (0..5_u32)
        .map(|index| {
            let mut object = WorldObject::new(
                SemanticId(index + 1),
                [i64::from(index), 0],
                3,
                Anchor::Standing,
                sheet,
            );
            object.animation = Animation::sheet(
                sheet,
                (0..1_024).map(|frame| texels(frame % 64, frame / 64 % 64, 1, 1)),
                10,
                0,
            );
            object
        })
        .collect();
    assert!(
        compile(
            &iso_view(objects, HeightField::empty()),
            SceneLimits::default()
        )
        .is_ok()
    );
}

#[test]
fn per_frame_durations_switch_frames_at_their_boundaries() {
    let animation = timed(&[100, 1, 250], AnimationMode::Loop, 0);
    assert_eq!(
        shown(&animation, [0, 99, 100, 101, 350, 351, 451, 452, 702]),
        [1, 1, 2, 3, 3, 1, 2, 3, 1]
    );
    // The phase shifts the clock.
    let shifted = timed(&[100, 1, 250], AnimationMode::Loop, 100);
    assert_eq!(shown(&shifted, [0, 1, 250, 251]), [2, 3, 3, 1]);
    // A uniform loop is the 0.9 animation.
    let uniform = Animation::uniform(
        [texture(1, 16, 16), texture(2, 16, 16), texture(3, 16, 16)],
        100,
        50,
    );
    assert_eq!(
        uniform,
        Animation {
            phase_millis: 50,
            ..timed(&[100, 100, 100], AnimationMode::Loop, 0)
        }
    );
    assert_eq!(shown(&uniform, [0, 49, 50, 200, 250]), [1, 1, 2, 3, 1]);
}

#[test]
fn ping_pong_turns_without_repeating_its_end_frames() {
    let clocks = |step: u64, count: u64| (0..count).map(move |index| index * step);
    let three = timed(&[10, 10, 10], AnimationMode::PingPong, 0);
    assert_eq!(shown(&three, clocks(10, 9)), [1, 2, 3, 2, 1, 2, 3, 2, 1]);
    let four = timed(&[5, 20, 30, 10], AnimationMode::PingPong, 0);
    // Forward 0..65, back through 2 (30 ms) and 1 (20 ms), then 0 again at 115.
    assert_eq!(
        shown(
            &four,
            [
                0, 4, 5, 24, 25, 54, 55, 64, 65, 94, 95, 114, 115, 120, 179, 180
            ]
        ),
        [1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 2, 2, 1, 2, 4, 3]
    );
    let two = timed(&[10, 30], AnimationMode::PingPong, 0);
    assert_eq!(shown(&two, [0, 10, 39, 40, 50, 80]), [1, 2, 2, 1, 2, 1]);
    let one = timed(&[10], AnimationMode::PingPong, 0);
    assert_eq!(shown(&one, [0, 15]), [1, 1]);
    // The phase shifts the clock as in a loop.
    let shifted = timed(&[10, 10, 10], AnimationMode::PingPong, 30);
    assert_eq!(shown(&shifted, [0, 10, 20]), [2, 1, 2]);
}

#[test]
fn once_holds_its_last_frame_and_ignores_the_phase() {
    let once = timed(&[100, 50, 25], AnimationMode::Once, 0);
    let clocks = [0, 99, 100, 149, 150, 174, 175, 10_000, u64::MAX];
    let expected = [1, 1, 2, 2, 3, 3, 3, 3, 3];
    assert_eq!(shown(&once, clocks), expected);
    for phase in [1, 75, 100, 174, u32::MAX] {
        let phased = timed(&[100, 50, 25], AnimationMode::Once, phase);
        assert_eq!(shown(&phased, clocks), expected, "phase {phase}");
    }
}

#[test]
fn animations_whose_frames_all_last_zero_show_the_first() {
    for mode in [
        AnimationMode::Loop,
        AnimationMode::PingPong,
        AnimationMode::Once,
    ] {
        let paused = timed(&[0, 0, 0], mode, 7);
        assert_eq!(shown(&paused, [0, 1, 1_000, u64::MAX]), [1, 1, 1, 1]);
    }
}

#[test]
fn frame_timing_is_validated() {
    let compiles = |animation: Animation| {
        let mut object = WorldObject::new(
            SemanticId(1),
            [0, 0],
            3,
            Anchor::Standing,
            texture(1, 16, 16),
        );
        object.animation = animation;
        compile(
            &iso_view(vec![object], HeightField::empty()),
            SceneLimits::default(),
        )
    };
    for mode in [
        AnimationMode::Loop,
        AnimationMode::PingPong,
        AnimationMode::Once,
    ] {
        // A frame with no time in an animation that moves is refused.
        for millis in [[0, 10, 10], [10, 0, 10], [10, 10, 0]] {
            assert_eq!(
                compiles(timed(&millis, mode, 0)),
                Err(Error::InvalidValue),
                "{mode:?} {millis:?}"
            );
        }
        // A single frame may last anything.
        assert!(compiles(timed(&[0], mode, 0)).is_ok());
        assert!(compiles(timed(&[u32::MAX], mode, 0)).is_ok());
        // A pass lasts at most the period bound.
        assert!(compiles(timed(&[u32::MAX - 1, 1], mode, 0)).is_ok());
        assert_eq!(
            compiles(timed(&[u32::MAX, 1], mode, 0)),
            Err(Error::InvalidValue),
            "{mode:?}"
        );
    }
    assert_eq!(super::MAXIMUM_ANIMATION_PERIOD_MILLIS, u64::from(u32::MAX));
}

/// The frame a naive, fully expanded timeline shows at `clock`.
fn expanded(millis: &[u32], mode: AnimationMode, phase: u32, clock: u64) -> u64 {
    let mut timeline: Vec<u64> = Vec::new();
    let mut order: Vec<usize> = (0..millis.len()).collect();
    if mode == AnimationMode::PingPong && millis.len() > 2 {
        order.extend((1..millis.len() - 1).rev());
    }
    for index in order {
        timeline.extend(std::iter::repeat_n(
            index as u64 + 1,
            millis[index] as usize,
        ));
    }
    let length = timeline.len() as u128;
    match mode {
        AnimationMode::Once => timeline
            .get(usize::try_from(clock).unwrap_or(usize::MAX))
            .copied()
            .unwrap_or(millis.len() as u64),
        _ => timeline[((u128::from(clock) + u128::from(phase)) % length) as usize],
    }
}

#[test]
fn frame_choice_matches_an_expanded_timeline() {
    // A small deterministic generator, so the cases are the same every run.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    for case in 0..60 {
        let count = 1 + usize::try_from(next(6)).unwrap();
        let millis: Vec<u32> = (0..count)
            .map(|_| 1 + u32::try_from(next(40)).unwrap())
            .collect();
        let mode = [
            AnimationMode::Loop,
            AnimationMode::PingPong,
            AnimationMode::Once,
        ][case % 3];
        let phase = u32::try_from(next(500)).unwrap();
        let animation = timed(&millis, mode, phase);
        let mut clocks: Vec<u64> = (0..120).map(|step| step * 3 + next(3)).collect();
        clocks.extend([u64::MAX - next(1_000), u64::MAX]);
        let expected: Vec<u64> = clocks
            .iter()
            .map(|clock| expanded(&millis, mode, phase, *clock))
            .collect();
        assert_eq!(
            shown(&animation, clocks.clone()),
            expected,
            "{mode:?} {millis:?} phase {phase}"
        );
        check_queries(&animation, &millis, mode, phase, &clocks);
    }
}

/// Checks the public queries against [`expanded`]: `frame_index_at` gives the
/// same frame, `next_change_after` the first later clock whose frame
/// differs (or none before `u64::MAX`, or ever for a held once), and
/// `period_millis` the expanded timeline's length.
fn check_queries(
    animation: &Animation,
    millis: &[u32],
    mode: AnimationMode,
    phase: u32,
    clocks: &[u64],
) {
    let total: u64 = millis.iter().map(|value| u64::from(*value)).sum();
    let inner: u64 = if millis.len() > 2 {
        millis[1..millis.len() - 1]
            .iter()
            .map(|value| u64::from(*value))
            .sum()
    } else {
        0
    };
    let period = match mode {
        _ if millis.len() <= 1 => None,
        AnimationMode::PingPong => Some(total + inner),
        _ => Some(total),
    };
    assert_eq!(animation.period_millis(), period, "{mode:?} {millis:?}");
    let frame = |clock| expanded(millis, mode, phase, clock);
    for &clock in clocks {
        let shown = frame(clock);
        assert_eq!(
            animation.frame_index_at(clock) as u64 + 1,
            shown,
            "{mode:?} {millis:?} phase {phase} clock {clock}"
        );
        // Every frame lasts at most 40 ms, so a change comes within 41 ms
        // unless the frame is held for good.
        let mut expected = None;
        let mut next = clock;
        for _ in 0..=41 {
            let Some(later) = next.checked_add(1) else {
                break;
            };
            next = later;
            if frame(next) != shown {
                expected = Some(next);
                break;
            }
        }
        assert_eq!(
            animation.next_change_after(clock),
            expected,
            "{mode:?} {millis:?} phase {phase} clock {clock}"
        );
    }
}

#[test]
fn frame_queries_follow_the_turn_and_saturate() {
    let turn = timed(&[10, 20, 30], AnimationMode::PingPong, 0);
    assert_eq!(turn.period_millis(), Some(80));
    // 0 1 2 then back through 1, and 0 again at the turn's end.
    let changes: Vec<Option<u64>> = [0, 9, 10, 29, 30, 59, 60, 79, 80]
        .into_iter()
        .map(|clock| turn.next_change_after(clock))
        .collect();
    assert_eq!(
        changes,
        [
            Some(10),
            Some(10),
            Some(30),
            Some(30),
            Some(60),
            Some(60),
            Some(80),
            Some(80),
            Some(90)
        ]
    );
    assert_eq!(
        [60, 79, 80].map(|clock| turn.frame_index_at(clock)),
        [1, 1, 0]
    );
    // Phase shifts the changes with the clock.
    let phased = timed(&[10, 20, 30], AnimationMode::Loop, 5);
    assert_eq!(phased.next_change_after(0), Some(5));
    // A change past u64::MAX is none.
    let looped = timed(&[2, 3], AnimationMode::Loop, 0);
    assert_eq!(looped.next_change_after(u64::MAX), None);
    let at = looped.next_change_after(u64::MAX - 5).unwrap();
    assert_ne!(
        looped.frame_index_at(at),
        looped.frame_index_at(u64::MAX - 5)
    );
    // Once changes until its last frame, then never.
    let once = timed(&[10, 20], AnimationMode::Once, 99);
    assert_eq!(once.period_millis(), Some(30));
    assert_eq!(once.next_change_after(0), Some(10));
    assert_eq!(once.next_change_after(10), None);
    assert_eq!(once.next_change_after(u64::MAX), None);
    // Stills and paused animations never change.
    for animation in [
        Animation::still(texture(1, 16, 16)),
        timed(&[0, 0], AnimationMode::Loop, 3),
        timed(&[25], AnimationMode::PingPong, 3),
    ] {
        assert_eq!(animation.period_millis(), None);
        assert_eq!(animation.next_change_after(7), None);
        assert_eq!(animation.frame_index_at(7), 0);
    }
}

#[test]
fn frame_index_at_is_the_compiled_choice() {
    let sheet = texture(9, 64, 64);
    for mode in [
        AnimationMode::Loop,
        AnimationMode::PingPong,
        AnimationMode::Once,
    ] {
        let animation = Animation {
            mode,
            phase_millis: 17,
            frames: [5, 40, 1, 9]
                .into_iter()
                .zip(0..)
                .map(|(millis, index)| {
                    AnimationFrame::part(sheet, texels(index * 16, 0, 16, 16), millis)
                })
                .collect(),
        };
        let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
        object.animation = animation.clone();
        let mut view = iso_view(vec![object], HeightField::empty());
        for clock in (0..200).chain([u64::MAX - 3, u64::MAX]) {
            view.clock_millis = clock;
            let drawn = quads_of(&view, 1)[0].frame.unwrap().x / 16;
            assert_eq!(
                animation.frame_index_at(clock),
                drawn as usize,
                "{mode:?} clock {clock}"
            );
        }
    }
}

#[test]
fn animation_validation_names_the_problem() {
    use super::AnimationError;
    let limits = SceneLimits::default();
    let sheet = texture(9, 64, 32);
    let check = |frames: Vec<AnimationFrame>| {
        Animation {
            frames,
            mode: AnimationMode::Loop,
            phase_millis: 0,
        }
        .validate(limits)
    };
    let part = |rect, millis| AnimationFrame::part(sheet, rect, millis);
    assert_eq!(check(vec![part(texels(0, 0, 64, 32), 10)]), Ok(()));
    assert_eq!(check(Vec::new()), Err(AnimationError::NoFrames));
    assert_eq!(
        check(vec![part(texels(0, 0, 1, 1), 1); 1_025]),
        Err(AnimationError::TooManyFrames)
    );
    assert_eq!(
        check(vec![
            part(texels(0, 0, 1, 1), 1),
            AnimationFrame::whole(texture(0, 4, 4), 1)
        ]),
        Err(AnimationError::InvalidTexture { frame: 1 })
    );
    for rect in [texels(0, 0, 0, 1), texels(60, 0, 5, 1), texels(0, 32, 1, 1)] {
        assert_eq!(
            check(vec![part(texels(0, 0, 1, 1), 1), part(rect, 1)]),
            Err(AnimationError::RectOutsideTexture { frame: 1 }),
            "{rect:?}"
        );
    }
    assert_eq!(
        check(vec![
            part(texels(0, 0, 1, 1), 10),
            part(texels(0, 0, 1, 1), 0)
        ]),
        Err(AnimationError::ZeroDuration { frame: 1 })
    );
    assert_eq!(
        check(vec![
            part(texels(0, 0, 1, 1), u32::MAX),
            part(texels(0, 0, 1, 1), 1)
        ]),
        Err(AnimationError::PeriodTooLong)
    );
    assert_eq!(
        AnimationError::ZeroDuration { frame: 3 }.to_string(),
        "frames[3]: lasts 0 ms while other frames last longer"
    );
}

#[test]
fn isometric_ground_from_a_sheet_frame_matches_a_texture_of_its_size() {
    let sheet = texture(9, 64, 64);
    let ground = |animation: Animation| {
        let mut object = WorldObject::new(SemanticId(1), [1, 1], 0, Anchor::Ground, sheet);
        object.animation = animation;
        object
    };
    let framed = ground(Animation::sheet(sheet, [texels(16, 8, 32, 24)], 0, 0));
    let whole = ground(Animation::still(texture(9, 32, 24)));
    let raised = HeightField {
        origin: [0, 0],
        width: 3,
        height: 3,
        heights: vec![
            Some(0),
            Some(0),
            Some(0),
            Some(0),
            Some(0),
            Some(6),
            Some(0),
            Some(3),
            Some(9),
        ],
    };
    for heights in [HeightField::empty(), raised] {
        let bent = !heights.heights.is_empty();
        let framed = quads_of(&iso_view(vec![framed.clone()], heights.clone()), 1);
        let whole = quads_of(&iso_view(vec![whole.clone()], heights), 1);
        assert_eq!(framed.len(), if bent { 16 } else { 1 });
        assert_eq!(framed.len(), whole.len());
        for (framed, whole) in framed.iter().zip(&whole) {
            assert_eq!(framed.positions, whole.positions, "bent {bent}");
            assert_eq!(framed.uvs, whole.uvs, "bent {bent}");
            assert_eq!(framed.part, whole.part);
            assert_eq!(framed.frame, Some(texels(16, 8, 32, 24)));
        }
    }
}

#[test]
fn ground_first_measures_a_sheet_frame_by_its_rectangle() {
    // Ground raised above a standing object's base on the next diagonal,
    // five tiles' width to its side: narrow art cannot reach it, so the
    // ground draws first; art 400 px wide can, so it holds the ground back.
    let ground = WorldObject::new(
        SemanticId(1),
        [3, -2],
        1,
        Anchor::Ground,
        texture(2, 48, 23),
    );
    let heights = HeightField {
        origin: [3, -2],
        width: 1,
        height: 1,
        heights: vec![Some(16)],
    };
    let wide = texture(9, 400, 60);
    let first = |animation: Animation| {
        let mut standing = WorldObject::new(SemanticId(2), [0, 0], 3, Anchor::Standing, wide);
        standing.animation = animation;
        let mut view = iso_view(vec![ground.clone(), standing], heights.clone());
        view.stretch.enabled = false;
        view.camera.width = 640;
        view.camera.height = 320;
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let order = |id| {
            scene
                .quads()
                .iter()
                .find(|quad| quad.semantic_id == SemanticId(id))
                .unwrap()
                .painter_order
        };
        order(1) < order(2)
    };
    assert!(first(Animation::still(texture(9, 20, 60))));
    assert!(first(Animation::sheet(wide, [texels(0, 0, 20, 60)], 0, 0)));
    assert!(!first(Animation::still(wide)));
}

#[test]
fn a_glow_on_a_sheet_frame_pads_by_the_rectangle() {
    let sheet = texture(9, 64, 64);
    let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
    object.animation = Animation::sheet(sheet, [texels(16, 16, 16, 16)], 0, 0);
    object.glow = Some(GlowEffect {
        color: [1.0; 4],
        radius_px: 4.0,
        pulse_millis: 0,
    });
    let quads = quads_of(&iso_view(vec![object], HeightField::empty()), 1);
    let halo = quads.iter().find(|quad| quad.glow.is_some()).unwrap();
    assert_eq!(halo.glow.unwrap().radius_uv, [0.25, 0.25]);
    assert_eq!(
        halo.uvs,
        [[-0.25, -0.25], [1.25, -0.25], [1.25, 1.25], [-0.25, 1.25]]
    );
    assert_eq!(halo.frame, Some(texels(16, 16, 16, 16)));
    let art = quads.iter().find(|quad| quad.glow.is_none()).unwrap();
    let (halo, art) = (halo.aligned_rect().unwrap(), art.aligned_rect().unwrap());
    assert_eq!((halo.right - halo.left, art.right - art.left), (24.0, 16.0));
}

#[test]
fn large_clocks_keep_their_place_in_every_mode() {
    // 2⁶⁴ − 1 + 3 = 2⁶⁴ + 2; 2⁶⁴ mod 7 = 2, so time is 4 of 7: frame 3.
    let looped = timed(&[2, 2, 3], AnimationMode::Loop, 3);
    assert_eq!(shown(&looped, [u64::MAX]), [3]);
    // Ping-pong period 2 + 2 + 3 + 2 = 9; 2⁶⁴ mod 9 = 7, plus 2 is 0: frame 1.
    let turned = timed(&[2, 2, 3], AnimationMode::PingPong, 3);
    assert_eq!(shown(&turned, [u64::MAX]), [1]);
    let once = timed(&[2, 2, 3], AnimationMode::Once, 3);
    assert_eq!(shown(&once, [u64::MAX]), [3]);
    // The longest pass still loops exactly.
    let long = timed(&[u32::MAX - 1, 1], AnimationMode::PingPong, u32::MAX);
    assert_eq!(shown(&long, [0, 1]), [expanded_long(0), expanded_long(1)]);
    assert_eq!(shown(&long, [u64::MAX]), [expanded_long(u64::MAX)]);
}

/// [`large_clocks_keep_their_place_in_every_mode`]'s long ping-pong, which
/// has two frames, so it loops with period 2³² − 1.
fn expanded_long(clock: u64) -> u64 {
    let time = (u128::from(clock) + u128::from(u32::MAX)) % u128::from(u32::MAX);
    if time < u128::from(u32::MAX - 1) {
        1
    } else {
        2
    }
}

#[test]
fn frame_choice_is_part_of_the_compiled_scene() {
    // The frame is chosen while compiling, from the clock alone, so every
    // backend draws the scene's choice: two compiles of one view give
    // identical quads and the scene carries the clock.
    let sheet = texture(9, 64, 64);
    let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
    object.animation = Animation {
        mode: AnimationMode::PingPong,
        ..Animation::sheet(
            sheet,
            (0..4).map(|index| texels(index * 16, 0, 16, 16)),
            40,
            13,
        )
    };
    let mut view = iso_view(vec![object], HeightField::empty());
    for clock in [0, 39, 40, 1_000, u64::MAX] {
        view.clock_millis = clock;
        let first = compile(&view, SceneLimits::default()).unwrap();
        let second = compile(&view.clone(), SceneLimits::default()).unwrap();
        assert_eq!(first.quads(), second.quads(), "clock {clock}");
        assert_eq!(first.clock_millis(), clock);
    }
}

#[test]
fn the_documented_lantern_example_holds() {
    // docs/WORLD-VIEW.md#animation: a 64 × 32 sheet of four 16 × 32 frames.
    let sheet = texture(4, 64, 32);
    let lantern = |mode, phase_millis| Animation {
        frames: [300, 100, 100, 500]
            .into_iter()
            .zip(0..)
            .map(|(millis, index)| {
                AnimationFrame::part(sheet, texels(index * 16, 0, 16, 32), millis)
            })
            .collect(),
        mode,
        phase_millis,
    };
    let mut object = WorldObject::new(SemanticId(1), [0, 0], 3, Anchor::Standing, sheet);
    let mut frames = |animation: Animation, clocks: &[u64]| -> Vec<u32> {
        object.animation = animation;
        let mut view = iso_view(vec![object.clone()], HeightField::empty());
        clocks
            .iter()
            .map(|clock| {
                view.clock_millis = *clock;
                let quad = quads_of(&view, 1)[0];
                let rect = quad.aligned_rect().unwrap();
                assert_eq!(
                    (rect.right - rect.left, rect.bottom - rect.top),
                    (16.0, 32.0)
                );
                quad.frame.unwrap().x / 16
            })
            .collect()
    };
    assert_eq!(
        frames(lantern(AnimationMode::PingPong, 50), &[0, 1_000, 1_150]),
        [0, 2, 0]
    );
    assert_eq!(
        frames(lantern(AnimationMode::Once, 50), &[0, 450, 1_000, 99_999]),
        [0, 2, 3, 3]
    );
}

mod levels {
    use super::super::{
        Cutaway, Error, FogField, FogStyle, Level, RetainedWorld, Visibility, WorldUpdate,
    };
    use super::*;
    use std::{collections::BTreeMap, sync::Arc};

    const STOREY: i32 = 48;

    fn storey(elevation: i32) -> Arc<Level> {
        Arc::new(Level {
            elevation,
            heights: HeightField::empty(),
        })
    }

    fn floor(id: u32, tile: [i64; 2], level: i16) -> WorldObject {
        WorldObject {
            level,
            ..ground(id, tile)
        }
    }

    fn post(id: u32, tile: [i64; 2], level: i16, height: u32) -> WorldObject {
        let texture = texture(7, 48, height);
        WorldObject {
            level,
            ..WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, texture)
        }
    }

    fn stacked(objects: Vec<WorldObject>) -> WorldView {
        let mut view = ground_first_view(objects, HeightField::empty());
        view.levels = BTreeMap::from([(1, storey(STOREY)), (-1, storey(-STOREY))]);
        view
    }

    /// The semantic IDs in painter order, each once.
    fn order(view: &WorldView) -> Vec<u32> {
        let scene = compile(view, SceneLimits::default()).unwrap();
        let mut quads: Vec<_> = scene
            .quads()
            .iter()
            .map(|quad| (quad.painter_order, quad.semantic_id.0))
            .collect();
        quads.sort_unstable();
        quads.dedup();
        quads.into_iter().map(|(_, id)| id).collect()
    }

    #[test]
    fn a_level_lifts_its_objects_by_its_elevation() {
        let view = stacked(vec![
            floor(1, [0, 0], 0),
            floor(2, [0, 0], 1),
            post(3, [0, 0], 1, 40),
        ]);
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let top = |id: u32| {
            scene
                .quads()
                .iter()
                .find(|quad| quad.semantic_id.0 == id)
                .unwrap()
                .positions[0][1]
        };
        assert_eq!(top(1) - top(2), 48.0);
        let mut lower = view.clone();
        lower.objects[2].level = 0;
        let lower = compile(&lower, SceneLimits::default()).unwrap();
        let foot = lower.quads().iter().find(|quad| quad.semantic_id.0 == 3);
        assert_eq!(foot.unwrap().positions[0][1] - top(3), 48.0);
    }

    #[test]
    fn upper_floors_cover_the_walls_under_them_and_not_the_feet_on_them() {
        // Walls of one storey under two upper tiles, one behind the other,
        // with someone standing on each.
        let view = stacked(vec![
            floor(1, [0, 0], 0),
            floor(2, [1, 0], 0),
            post(3, [0, 0], 0, 48),
            post(4, [1, 0], 0, 48),
            floor(5, [0, 0], 1),
            floor(6, [1, 0], 1),
            post(7, [0, 0], 1, 40),
            post(8, [1, 0], 1, 40),
        ]);
        let order = order(&view);
        let at = |id| order.iter().position(|entry| *entry == id).unwrap();
        assert!(at(3) < at(6), "a wall behind draws over the floor");
        assert!(at(6) < at(7), "the next floor tile cuts feet");
        assert!(at(5) < at(7) && at(6) < at(8));
        assert!(at(7) < at(8));
    }

    #[test]
    fn art_taller_than_its_storey_shows_above_the_floor_but_not_in_front() {
        for height in [20, 48, 60, 90] {
            let view = stacked(vec![
                post(1, [0, 0], 0, height),
                floor(2, [0, 0], 1),
                floor(3, [1, 0], 1),
                post(4, [0, 0], 1, 40),
            ]);
            assert_eq!(order(&view), [2, 1, 3, 4], "{height}");
        }
    }

    #[test]
    fn upper_floors_cover_raised_ground_whoever_stands_behind_it() {
        // Steps up to the floor, with and without someone behind the last,
        // who holds that ground back until after them.
        let mut view = stacked(vec![
            floor(1, [0, 0], 0),
            floor(2, [1, 0], 0),
            floor(3, [1, 0], 1),
            post(4, [0, 0], 1, 40),
        ]);
        view.stretch.enabled = false;
        view.heights = field([0, 0], 2, 1, &[Some(0), Some(STOREY)]);
        assert_eq!(order(&view), [1, 2, 3, 4]);
        view.objects.push(post(5, [0, 0], 0, 40));
        assert_eq!(order(&view), [1, 5, 2, 3, 4]);
    }

    #[test]
    fn higher_levels_cover_lower_ones_however_close_they_are() {
        let mut view = stacked(vec![
            post(1, [0, 0], 0, 60),
            floor(2, [0, 0], 1),
            floor(3, [0, 0], 2),
        ]);
        for elevation in [STOREY, STOREY + 12, 2 * STOREY] {
            view.levels.insert(2, storey(elevation));
            assert_eq!(order(&view), [2, 3, 1]);
        }
    }

    #[test]
    fn art_under_another_level_never_repeats_over_it() {
        let mut wall = post(1, [0, 0], 0, 48);
        wall.double_draw = true;
        let copies = |view: &WorldView| {
            let scene = compile(view, SceneLimits::default()).unwrap();
            let quads = scene.quads().iter();
            quads.filter(|quad| quad.semantic_id.0 == 1).count()
        };
        let mut view = stacked(vec![wall, floor(2, [1, 0], 1), floor(3, [1, 1], 1)]);
        assert_eq!(order(&view), [1, 2, 3]);
        assert_eq!(copies(&view), 1);
        // Nothing covers the highest level, nor any in top-down views,
        // where levels draw one after another.
        view.objects[0].level = 1;
        assert_eq!(copies(&view), 2);
        view.objects[0].level = 0;
        view.camera.projection = Projection::TopDown { tile_size: 16 };
        assert_eq!(copies(&view), 2);
        // The base level covers a basement without being listed.
        view.camera.projection = stacked(Vec::new()).camera.projection;
        view.levels.remove(&1);
        view.objects.truncate(1);
        view.objects[0].level = -1;
        assert_eq!(copies(&view), 1);
    }

    #[test]
    fn a_repeat_that_never_draws_costs_nothing_and_holds_nothing_back() {
        let mut wall = post(1, [0, 0], 0, 48);
        wall.double_draw = true;
        let mut view = stacked(vec![wall, floor(2, [1, 1], 0)]);
        view.stretch.enabled = false;
        view.heights = field([0, 0], 2, 2, &[Some(0), Some(0), Some(0), Some(9)]);
        let first = |view: &WorldView| {
            super::super::Projector::new(view, SceneLimits::default())
                .ground_first(view, &view.objects.iter().collect::<Vec<_>>())[1]
        };
        let least = |view: &WorldView| {
            (0..20_000)
                .find(|samples| {
                    let limits = SceneLimits {
                        maximum_raster_samples: *samples,
                        ..SceneLimits::default()
                    };
                    compile(view, limits).is_ok()
                })
                .unwrap()
        };
        assert!(first(&view), "covered, so nothing repeats over it");
        let once = least(&view);
        view.levels.remove(&1);
        assert!(!first(&view), "the repeat holds it back");
        assert!(least(&view) > once);
    }

    #[test]
    fn tall_art_in_front_of_a_house_covers_its_upper_floor() {
        let view = stacked(vec![
            floor(1, [0, 0], 1),
            post(2, [0, 0], 1, 40),
            post(3, [1, 1], 0, 160),
        ]);
        assert_eq!(order(&view), [1, 2, 3]);
    }

    #[test]
    fn top_down_views_draw_level_by_level() {
        let mut view = stacked(vec![
            post(1, [0, 0], 1, 16),
            floor(2, [0, 0], 1),
            post(3, [0, 2], 0, 16),
            floor(4, [0, 2], 0),
            floor(5, [0, 1], -1),
        ]);
        view.camera.projection = Projection::TopDown { tile_size: 16 };
        assert_eq!(order(&view), [5, 4, 3, 2, 1]);
    }

    #[test]
    fn one_level_orders_as_before_whatever_its_number() {
        let mut objects = Vec::new();
        for y in 0..5_i64 {
            for x in 0..5_i64 {
                let id = u32::try_from(y * 5 + x + 1).unwrap();
                objects.push(floor(id, [x, y], 0));
                if (x * 3 + y) % 4 == 0 {
                    objects.push(post(id + 100, [x, y], 0, 70));
                }
            }
        }
        let heights: Vec<_> = (0..25).map(|index| Some((index * 7) % 11)).collect();
        let heights = field([0, 0], 5, 5, &heights);
        let mut base = stacked(objects);
        base.heights = heights.clone();
        let mut raised = base.clone();
        raised.heights = HeightField::empty();
        raised.levels.insert(
            1,
            Arc::new(Level {
                elevation: 0,
                heights,
            }),
        );
        for object in &mut raised.objects {
            object.level = 1;
        }
        assert_eq!(
            compile(&base, SceneLimits::default()).unwrap(),
            compile(&raised, SceneLimits::default()).unwrap()
        );
    }

    #[test]
    fn levels_must_exist_and_rise() {
        let good = stacked(vec![floor(1, [0, 0], 1)]);
        assert!(compile(&good, SceneLimits::default()).is_ok());
        let refused = |change: &dyn Fn(&mut WorldView)| {
            let mut view = good.clone();
            change(&mut view);
            compile(&view, SceneLimits::default()).unwrap_err()
        };
        assert_eq!(
            refused(&|view| view.objects[0].level = 2),
            Error::InvalidValue
        );
        let set = |level, elevation| {
            move |view: &mut WorldView| {
                view.levels.insert(level, storey(elevation));
            }
        };
        assert_eq!(refused(&set(0, 0)), Error::InvalidValue);
        assert_eq!(refused(&set(1, -1)), Error::InvalidValue);
        assert_eq!(refused(&set(-1, 1)), Error::InvalidValue);
        assert_eq!(refused(&set(2, STOREY - 1)), Error::InvalidValue);
        let many = refused(&|view| {
            view.levels.remove(&-1);
            for level in 1..=64 {
                view.levels.insert(level, storey(STOREY));
            }
        });
        assert_eq!(many, Error::Scene(tilewright_scene::Error::LimitExceeded));
        // 63 more levels than the base one fit.
        let mut most = good.clone();
        most.levels.remove(&-1);
        for level in 1..=63 {
            most.levels.insert(level, storey(STOREY));
        }
        assert!(compile(&most, SceneLimits::default()).is_ok());
        // Terrain and fog are each bounded over all levels together.
        let wide = |_: i16| {
            let heights = vec![Some(0); 1_500 * 1_500];
            Arc::new(Level {
                elevation: STOREY,
                heights: field([0, 0], 1_500, 1_500, &heights),
            })
        };
        let cells = refused(&|view| {
            view.levels = [1, 2].map(|level| (level, wide(level))).into();
        });
        assert_eq!(cells, Error::Scene(tilewright_scene::Error::LimitExceeded));
        let fog = Arc::new(FogField {
            origin: [0, 0],
            width: 1_500,
            height: 1_500,
            tiles: vec![Visibility::Visible; 1_500 * 1_500],
        });
        let fogs = refused(&|view| {
            view.fog = [0, 1].map(|level| (level, fog.clone())).into();
        });
        assert_eq!(fogs, Error::Scene(tilewright_scene::Error::LimitExceeded));
        let hole = Arc::new(Level {
            elevation: STOREY,
            heights: HeightField {
                origin: [0, 0],
                width: 1,
                height: 1,
                heights: vec![None],
            },
        });
        let hole = refused(&|view| {
            view.levels.insert(1, hole.clone());
        });
        assert_eq!(hole, Error::InvalidValue);
    }

    /// Two houses with a gap between them; the first has an upper floor of
    /// three tiles and a wall beside it.
    fn houses() -> WorldView {
        let mut view = stacked(vec![
            floor(1, [0, 0], 0),
            floor(2, [0, 0], 1),
            floor(3, [1, 0], 1),
            floor(4, [1, 1], 1),
            post(5, [2, 2], 1, 40),
            floor(6, [4, 0], 1),
            post(7, [0, 0], 0, 20),
        ]);
        let mut roof = post(8, [3, 3], 0, 40);
        roof.overhead = true;
        view.objects.push(roof);
        view
    }

    fn shown(view: &WorldView) -> Vec<u32> {
        let mut ids = order(view);
        ids.sort_unstable();
        ids
    }

    #[test]
    fn a_cutaway_opens_the_connected_surface_and_its_walls() {
        let mut view = houses();
        let cut = |view: &mut WorldView, tile, level, opacity| {
            view.cutaway = Some(Cutaway {
                tile,
                level,
                opacity,
            });
        };
        cut(&mut view, [0, 0], 0, 0.0);
        assert_eq!(shown(&view), [1, 6, 7, 8]);
        // Beside the house, over the gap, or already upstairs: nothing.
        for (tile, level) in [([0, 1], 0), ([3, 0], 0), ([0, 0], 1)] {
            cut(&mut view, tile, level, 0.0);
            assert_eq!(shown(&view), [1, 2, 3, 4, 5, 6, 7, 8]);
        }
        // A roof covers its own level, not the ones above it.
        cut(&mut view, [3, 3], 1, 0.0);
        assert_eq!(shown(&view), [1, 2, 3, 4, 5, 6, 7, 8]);
        cut(&mut view, [3, 3], 0, 0.0);
        assert_eq!(shown(&view), [1, 2, 3, 4, 6, 7]);

        cut(&mut view, [0, 0], 0, 0.25);
        view.objects[4].double_draw = true;
        let scene = compile(&view, SceneLimits::default()).unwrap();
        for quad in scene.quads() {
            let faded = [2, 3, 4, 5].contains(&quad.semantic_id.0);
            assert_eq!(quad.color[3], if faded { 0.25 } else { 1.0 });
            assert_eq!(quad.pickable, !faded);
        }
        let copies = scene.quads().iter().filter(|quad| quad.semantic_id.0 == 5);
        assert_eq!(copies.count(), 1);
    }

    #[test]
    fn a_cutaway_of_too_many_tiles_is_refused() {
        let mut view = houses();
        view.camera.projection = Projection::TopDown { tile_size: 1 };
        view.objects.truncate(2);
        view.cutaway = Some(Cutaway {
            tile: [0, 0],
            level: 0,
            opacity: 1.0,
        });
        for (footprint, fits) in [
            ([512, 512], true),
            ([513, 512], false),
            ([u16::MAX, u16::MAX], false),
        ] {
            view.objects[1].footprint = footprint;
            let cut = super::super::cut_away(&view, &view.objects.iter().collect::<Vec<_>>());
            let limit = Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            assert!(if fits { cut.is_ok() } else { cut == limit });
        }
    }

    #[test]
    fn glows_and_large_footprints_follow_cutaways_and_fog() {
        let mut lamp = post(1, [1, 1], 1, 40);
        lamp.glow = Some(GlowEffect {
            color: [1.0, 0.5, 0.25, 0.5],
            radius_px: 2.0,
            pulse_millis: 0,
        });
        let mut view = stacked(vec![lamp, floor(2, [1, 1], 1), post(3, [0, 0], 0, 40)]);
        view.objects[2].footprint = [2, 1];
        view.cutaway = Some(Cutaway {
            tile: [1, 1],
            level: 0,
            opacity: 0.5,
        });
        let fog = |width, tiles: Vec<Visibility>| {
            Arc::new(FogField {
                origin: [0, 0],
                width,
                height: u32::try_from(tiles.len()).unwrap() / width,
                tiles,
            })
        };
        view.fog = [
            (0, fog(2, vec![Visibility::Visible, Visibility::Unseen])),
            (1, fog(2, vec![Visibility::Remembered; 4])),
        ]
        .into();
        view.fog_style.tint = [0.5, 1.0, 0.5];
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let glow = scene.quads().iter().find_map(|quad| quad.glow).unwrap();
        assert_eq!(glow.color, [0.5, 0.5, 0.125, 0.25]);
        // The front tile of a footprint decides.
        assert!(scene.quads().iter().all(|quad| quad.semantic_id.0 != 3));
        view.fog.remove(&0);
        assert_eq!(shown(&view), [1, 2, 3]);
    }

    #[test]
    fn fog_hides_unseen_tiles_and_dims_remembered_ones() {
        let mut view = stacked(vec![
            floor(1, [0, 0], 0),
            floor(2, [1, 0], 0),
            floor(3, [2, 0], 0),
            floor(4, [0, 0], 1),
        ]);
        view.objects[1].tint = [0.5, 1.0, 1.0];
        view.fog = BTreeMap::from([(
            0,
            Arc::new(FogField {
                origin: [0, 0],
                width: 2,
                height: 1,
                tiles: vec![Visibility::Unseen, Visibility::Remembered],
            }),
        )]);
        view.fog_style = FogStyle {
            tint: [0.5, 0.25, 1.0],
            grayscale: 0.75,
        };
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let mut quads: Vec<_> = scene
            .quads()
            .iter()
            .map(|quad| (quad.semantic_id.0, quad.color, quad.grayscale))
            .collect();
        quads.sort_by_key(|quad| quad.0);
        assert_eq!(
            quads,
            [
                (2, [0.25, 0.25, 1.0, 1.0], 0.75),
                (3, [1.0; 4], 0.0),
                (4, [1.0; 4], 0.0)
            ]
        );
        view.fog_style.grayscale = 1.5;
        assert_eq!(
            compile(&view, SceneLimits::default()),
            Err(Error::InvalidValue)
        );
    }

    #[test]
    fn covered_art_gets_copies_that_draw_last_front_ones_first() {
        let mut view = houses();
        view.cutaway = None;
        view.objects = vec![
            floor(1, [0, 0], 1),
            WorldObject {
                show_through: 0.5,
                alpha: 0.5,
                glow: Some(crate::GlowEffect {
                    color: [1.0; 4],
                    radius_px: 2.0,
                    pulse_millis: 0,
                }),
                contact: Some(crate::ContactShadow {
                    radius: 0.25,
                    strength: 0.5,
                }),
                ..post(2, [0, 0], 0, 40)
            },
            WorldObject {
                show_through: 0.25,
                ..post(3, [1, 0], 0, 40)
            },
            post(4, [1, 1], 0, 40),
        ];
        let limits = SceneLimits::default();
        let scene = compile(&view, limits).unwrap();
        let copies: Vec<_> = scene
            .quads()
            .iter()
            .filter(|quad| quad.reveal == Reveal::Copy)
            .map(|quad| (quad.semantic_id.0, quad.color[3], quad.pickable))
            .collect();
        assert_eq!(copies, [(3, 0.25, false), (2, 0.25, false)]);
        let quads = scene.quads();
        assert!(
            quads[quads.len() - 2..]
                .iter()
                .all(|quad| quad.reveal == Reveal::Copy)
        );
        // The art is marked, and neither its glow nor its contact shadow.
        let seen: Vec<u32> = quads
            .iter()
            .filter(|quad| quad.reveal == Reveal::Seen)
            .map(|quad| quad.semantic_id.0)
            .collect();
        assert_eq!(seen, [2, 3]);

        // Copies count towards the quad limit: 1 floor, 2 × 3 with a glow and
        // a contact shadow, 2 and 1.
        let limited = |maximum_quads| {
            compile(
                &view,
                SceneLimits {
                    maximum_quads,
                    ..limits
                },
            )
        };
        assert!(limited(10).is_ok());
        assert!(limited(9).is_err());

        // What the fog hides stays hidden.
        view.fog = BTreeMap::from([(
            0,
            Arc::new(FogField {
                origin: [0, 0],
                width: 2,
                height: 1,
                tiles: vec![Visibility::Unseen, Visibility::Visible],
            }),
        )]);
        let scene = compile(&view, limits).unwrap();
        assert!(scene.reveals());
        assert!(scene.quads().iter().all(|quad| quad.semantic_id.0 != 2));

        for bad in [-0.1, 1.1, f32::NAN] {
            let mut view = view.clone();
            view.objects[1].show_through = bad;
            assert_eq!(compile(&view, limits), Err(Error::InvalidValue));
        }
        view.objects[0].show_through = 0.5;
        assert_eq!(compile(&view, limits), Err(Error::InvalidValue));
    }

    /// Art the cutaway opens is in the way itself, so it gets no copy.
    #[test]
    fn opened_art_does_not_show_through() {
        let mut view = houses();
        for object in &mut view.objects {
            if object.anchor == Anchor::Standing {
                object.show_through = 0.5;
            }
        }
        let copies = |view: &WorldView| -> Vec<u32> {
            let scene = compile(view, SceneLimits::default()).unwrap();
            let copies = scene
                .quads()
                .iter()
                .filter(|quad| quad.reveal == Reveal::Copy);
            copies.map(|quad| quad.semantic_id.0).collect()
        };
        view.cutaway = None;
        let closed = copies(&view);
        view.cutaway = Some(Cutaway {
            tile: [0, 0],
            level: 0,
            opacity: 0.5,
        });
        let open = copies(&view);
        let cut = crate::cut_away(&view, &view.objects.iter().collect::<Vec<_>>()).unwrap();
        let kept: Vec<u32> = closed
            .iter()
            .copied()
            .filter(|id| {
                let index = view
                    .objects
                    .iter()
                    .position(|object| object.semantic_id.0 == *id);
                !cut[index.unwrap()]
            })
            .collect();
        assert!(kept.len() < closed.len());
        assert_eq!(open, kept);
    }

    #[test]
    fn a_kept_world_follows_levels_cutaways_and_fog() {
        let houses = houses();
        let limits = SceneLimits::default();
        let mut world = RetainedWorld::new(houses.camera, limits);
        let mut first = WorldUpdate {
            levels: houses
                .levels
                .iter()
                .map(|(level, terrain)| (*level, Some(terrain.clone())))
                .collect(),
            ..WorldUpdate::default()
        };
        for object in houses.objects.clone() {
            first.put(object);
        }
        let cutaway = |tile, opacity| WorldUpdate {
            cutaway: Some(Some(Cutaway {
                tile,
                level: 0,
                opacity,
            })),
            ..WorldUpdate::default()
        };
        let fog = |level, tiles: Option<Vec<Visibility>>| WorldUpdate {
            fog: BTreeMap::from([(
                level,
                tiles.map(|tiles| {
                    Arc::new(FogField {
                        origin: [0, 0],
                        width: 2,
                        height: 1,
                        tiles,
                    })
                }),
            )]),
            ..WorldUpdate::default()
        };
        let mut moved = WorldUpdate::default();
        moved.put(floor(3, [0, 1], 1));
        // A floor that leaves the surface stays when the surface opens.
        let mut apart = WorldUpdate::default();
        apart.put(floor(3, [7, 7], 1));
        let mut shown = WorldUpdate::default();
        for object in &houses.objects {
            if object.anchor == Anchor::Standing {
                shown.put(WorldObject {
                    show_through: 0.5,
                    ..object.clone()
                });
            }
        }
        let mut lowered = WorldUpdate::default();
        lowered.levels.insert(1, Some(storey(20)));
        let mut seen = std::collections::HashSet::new();
        for update in [
            first,
            cutaway([0, 0], 0.0),
            cutaway([0, 0], 0.5),
            shown,
            moved,
            apart,
            cutaway([4, 0], 0.5),
            fog(0, Some(vec![Visibility::Remembered, Visibility::Unseen])),
            fog(1, Some(vec![Visibility::Unseen; 2])),
            fog(0, None),
            lowered,
            WorldUpdate {
                cutaway: Some(None),
                ..WorldUpdate::default()
            },
        ] {
            let scene = world.frame(update, houses.camera, 0).unwrap();
            assert_eq!(scene, compile(&world.view(), limits).unwrap());
            seen.insert(format!("{:?}", scene.quads()));
        }
        assert_eq!(seen.len(), 12, "every update changes the picture");
        // Refused changes to sight keep the world.
        let before = world.view();
        for update in [
            cutaway([0, 0], 2.0),
            fog(0, Some(vec![Visibility::Unseen])),
            WorldUpdate {
                levels: BTreeMap::from([(1, None)]),
                ..WorldUpdate::default()
            },
        ] {
            assert!(world.frame(update, houses.camera, 0).is_err());
            assert_eq!(world.view(), before);
        }
    }
}

mod terrain {
    use super::super::{CliffArt, Error, RetainedWorld, SlopeLight, WorldUpdate};
    use super::*;

    const LIGHT: SlopeLight = SlopeLight {
        strength: 1.0,
        toward: [-0.5, 0.5, 1.0],
    };

    fn stone() -> CliffArt {
        CliffArt {
            texture: texture(9, 16, 16),
            rect: None,
        }
    }

    /// A `size` × `size` field of ground with cliff art; IDs count from 1.
    fn land(size: u32, heights: &[i32]) -> WorldView {
        let across = i64::from(size);
        let objects = (0..across * across)
            .map(|index| WorldObject {
                cliff: Some(stone()),
                ..ground(
                    u32::try_from(index).unwrap() + 1,
                    [index % across, index / across],
                )
            })
            .collect();
        let heights: Vec<_> = heights.iter().copied().map(Some).collect();
        let mut view = ground_first_view(objects, field([0, 0], size, size, &heights));
        view.stretch.cliff_threshold = Some(10);
        view
    }

    fn quads(view: &WorldView) -> Vec<Quad> {
        compile(view, SceneLimits::default())
            .unwrap()
            .quads()
            .to_vec()
    }

    fn is_face(quad: &Quad) -> bool {
        quad.resource_id.0 == 9
    }

    #[test]
    fn level_ground_and_a_light_that_is_off_change_nothing() {
        let mut view = land(3, &[0; 9]);
        let plain = quads(&view);
        view.slope_light = LIGHT;
        assert_eq!(quads(&view), plain);
        let mut hill = land(3, &[0, 0, 0, 0, 8, 0, 0, 0, 0]);
        let plain = quads(&hill);
        hill.slope_light.toward = [1.0, 1.0, 0.25];
        assert_eq!(quads(&hill), plain);
        // Without stretching, ground is level whatever its height.
        hill.slope_light = LIGHT;
        hill.stretch.enabled = false;
        hill.stretch.cliff_threshold = None;
        assert!(
            quads(&hill)
                .iter()
                .all(|quad| is_face(quad) || quad.shade == [1.0; 4])
        );
    }

    #[test]
    fn slopes_brighten_towards_the_light_and_run_on_across_tiles() {
        // An even ramp falling along x, and one rising.
        for (step, brighter) in [(-8, false), (8, true)] {
            let heights: Vec<i32> = (0..25).map(|index| (index % 5) * step).collect();
            let mut view = land(5, &heights);
            view.slope_light = LIGHT;
            let projector = super::super::Projector::new(&view, SceneLimits::default());
            let shades = |tile: usize| projector.corner_shades(&view, &view.objects[tile]).unwrap();
            let middle = shades(12);
            assert!(middle.iter().all(|shade| *shade == middle[0]));
            assert_eq!(middle[0] > 1.0, brighter, "{middle:?}");
            // The field's edge along the ramp changes nothing.
            for tile in (0..25).filter(|tile| (1..4).contains(&(tile % 5))) {
                assert_eq!(shades(tile), middle, "{tile}");
            }
        }
    }

    /// Tiles that blend with the same neighbours shade their corners alike,
    /// whatever lies beside them: cliffs, holes or nothing.
    #[test]
    fn blending_tiles_shade_shared_corners_alike() {
        // Ramps along x and y, cut by a cliff, with a hole.
        let mut heights: Vec<i32> = (0..64)
            .map(|index| index % 8 * 5 + index / 8 * 3 + if index / 8 > 4 { 100 } else { 0 })
            .collect();
        heights[20] += 2;
        let mut view = land(8, &heights);
        view.heights.heights[10] = None;
        view.objects.remove(10);
        view.slope_light = LIGHT;
        let projector = super::super::Projector::new(&view, SceneLimits::default());
        let mut corners = std::collections::BTreeMap::new();
        for object in &view.objects {
            let [x, y] = object.tile;
            let shades = projector.corner_shades(&view, object).unwrap_or([1.0; 4]);
            for (shade, [dx, dy]) in shades.into_iter().zip([[0, 0], [1, 0], [1, 1], [0, 1]]) {
                // The cliff parts each corner's tiles into two groups.
                let first = *corners.entry(([x + dx, y + dy], y > 4)).or_insert(shade);
                assert_eq!(shade, first, "corner {dx},{dy} of {x},{y}");
            }
        }
    }

    /// Art that reaches far above its diamond keeps its slope's brightness.
    #[test]
    fn tall_ground_art_is_not_shaded_beyond_its_slope() {
        let range = |height: u32| {
            let mut view = land(3, &[0, 0, 0, 0, 8, 0, 0, 0, 0]);
            view.slope_light = LIGHT;
            for object in &mut view.objects {
                object.animation = Animation::still(texture(3, 48, height));
                object.cliff = None;
            }
            let shades = quads(&view).into_iter().flat_map(|quad| quad.shade);
            shades.fold((2.0_f32, 0.0_f32), |(low, high), shade| {
                (low.min(shade), high.max(shade))
            })
        };
        let ((low, high), (tall_low, tall_high)) = (range(23), range(96));
        assert!(
            tall_low > low - 0.2 && tall_high < high + 0.2,
            "{tall_low} {tall_high}"
        );
    }

    #[test]
    fn flat_tiles_beside_a_slope_split_without_moving() {
        let mut heights = [0; 25];
        heights[12] = 8;
        for zoom in [1.0, 1.37, 0.4, 3.0] {
            let mut view = land(5, &heights);
            view.camera.zoom = zoom;
            let whole: Vec<_> = quads(&view);
            view.slope_light = LIGHT;
            let split = quads(&view);
            // Tile 1 touches no raised corner, but its slope light differs.
            for id in [1, 2, 6] {
                let of = |quads: &[Quad]| -> Vec<Quad> {
                    let own = quads.iter().filter(|quad| quad.semantic_id.0 == id);
                    own.copied().collect()
                };
                let (whole, split) = (of(&whole), of(&split));
                if whole.len() != 1 {
                    continue;
                }
                let area = |quad: &Quad| {
                    let rect = quad.aligned_rect().unwrap();
                    (rect.right - rect.left) * (rect.bottom - rect.top)
                };
                let total: f32 = split.iter().map(area).sum();
                assert_eq!(total, area(&whole[0]), "{id} at {zoom}");
                let whole = whole[0].aligned_rect().unwrap();
                for part in split {
                    let part = part.aligned_rect().unwrap();
                    assert!(part.left.fract() == 0.0 && part.top.fract() == 0.0);
                    let along = (part.left - whole.left) / (whole.right - whole.left);
                    let u = whole.uv_min[0] + along * (whole.uv_max[0] - whole.uv_min[0]);
                    assert!((u - part.uv_min[0]).abs() < 1.0e-6);
                }
            }
        }
    }

    #[test]
    fn cliffs_face_the_viewer_and_fill_the_drop() {
        let mut heights = [0; 9];
        heights[4] = 40;
        let view = land(3, &heights);
        let faces: Vec<Quad> = quads(&view).into_iter().filter(is_face).collect();
        assert!(faces.iter().all(|quad| quad.semantic_id.0 == 5));
        // 40 pixels and one of overlap at each end, in rows of 16, on each
        // of the two sides in front.
        assert_eq!(faces.len(), 6);
        for side in faces.chunks(3) {
            for column in [(0, 3), (1, 2)] {
                let depth: f32 = side
                    .iter()
                    .map(|quad| quad.positions[column.1][1] - quad.positions[column.0][1])
                    .sum();
                assert_eq!(depth, 42.0);
                assert_eq!(side[2].uvs[column.1][1], 10.0 / 16.0);
            }
            assert_eq!(side[0].positions[3], side[1].positions[0]);
            assert_eq!(side[1].positions[2], side[2].positions[1]);
        }
        // The ground of the tile draws after its faces.
        let own: Vec<bool> = quads(&view)
            .iter()
            .filter(|quad| quad.semantic_id.0 == 5)
            .map(is_face)
            .collect();
        assert_eq!(own, [true, true, true, true, true, true, false]);

        // From above, only the side towards the viewer shows.
        let mut above = view.clone();
        above.camera.projection = Projection::TopDown { tile_size: 16 };
        assert_eq!(quads(&above).iter().filter(|quad| is_face(quad)).count(), 3);
        // Blended ground has no faces, and neither has the field's edge.
        let mut blended = view.clone();
        blended.stretch.cliff_threshold = None;
        assert!(!quads(&blended).iter().any(is_face));
        assert!(!quads(&land(1, &[40])).iter().any(is_face));
    }

    #[test]
    fn slanted_and_tall_cliffs_stay_whole_and_bounded() {
        // The bottom slopes: the near neighbours differ.
        let view = land(3, &[0, 0, 0, 40, 40, 40, 0, 8, 0]);
        let faces: Vec<Quad> = quads(&view).into_iter().filter(is_face).collect();
        assert!(!faces.is_empty());
        // Courses run along the top edge, with the art neither bent nor
        // squeezed, and the pieces fill the whole face.
        let mut area = std::collections::BTreeMap::new();
        for quad in &faces {
            let [first, ..] = quad.positions;
            let side = quad.part / super::super::MAXIMUM_FACE_PARTS;
            let slant = if side == 0 { 0.5 } else { -0.5 };
            for (point, uv) in quad.positions.iter().zip(quad.uvs) {
                let along = point[0] - first[0];
                let depth = point[1] - first[1] - along * slant;
                assert!((along - (uv[0] - quad.uvs[0][0]) * 24.0).abs() < 1.0e-3);
                assert!((depth - (uv[1] - quad.uvs[0][1]) * 16.0).abs() < 1.0e-3);
            }
            let twice: f32 = (0..4)
                .map(|index| {
                    let (a, b) = (quad.positions[index], quad.positions[(index + 1) % 4]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum();
            *area.entry((quad.semantic_id.0, side)).or_insert(0.0) += twice.abs() / 2.0;
        }
        // Tile (1, 1) stands 40 above neighbours that meet at 0, 4 and 4.
        assert!((area[&(5, 0)] - 24.0 * (f32::midpoint(36.0, 36.0) + 2.0)).abs() < 60.0);
        assert!(
            faces
                .iter()
                .flat_map(|quad| quad.uvs)
                .flatten()
                .all(|uv| (0.0..=1.0).contains(&uv))
        );
        // 3,000 pixels would take 188 rows.
        let mut tall = land(2, &[3_000, 0, 0, 0]);
        tall.camera.height = 8_000;
        let faces = quads(&tall).into_iter().filter(is_face).count();
        // The bottom slopes, so each face has a row of two pieces.
        assert_eq!(faces, 128);
        let projector = super::super::Projector::new(&tall, SceneLimits::default());
        assert_eq!(projector.quads_per_draw(&tall, &tall.objects[0]), 129);
    }

    /// Faces and the ground beside them share their pixel edges, so no slit
    /// of background shows at any camera position or zoom.
    #[test]
    fn no_slit_opens_beside_a_face() {
        let mut heights = [0; 36];
        heights[..18].fill(30);
        for zoom in [1.0, 1.1, 1.37, 2.0, 0.8] {
            for step in 0..400_u32 {
                let mut view = land(6, &heights);
                view.camera = Camera {
                    projection: Projection::TopDown { tile_size: 16 },
                    center: [2.9 + f64::from(step) / 1_600.0, 2.5],
                    zoom,
                    width: 141,
                    height: 141,
                    ..view.camera
                };
                let (faces, ground): (Vec<_>, Vec<_>) = quads(&view).into_iter().partition(is_face);
                assert!(!faces.is_empty());
                for face in faces {
                    let own = ground
                        .iter()
                        .find(|quad| quad.semantic_id == face.semantic_id)
                        .unwrap();
                    for corner in 0..4 {
                        assert_eq!(face.positions[corner][0], own.positions[corner][0]);
                    }
                }
            }
        }
    }

    /// Faces are drawn, charged and counted once, whatever the frames.
    #[test]
    fn faces_do_not_depend_on_the_animation() {
        let mut view = land(2, &[40, 0, 0, 0]);
        let still = quads(&view);
        let small = AnimationFrame::whole(texture(4, 24, 12), 10);
        let shown = view.objects[0].animation.frames[0];
        view.objects[0].animation.frames = vec![
            AnimationFrame {
                millis: 10,
                ..shown
            },
            small,
        ];
        assert_eq!(quads(&view), still);
        // The faces' level lifts them, and their art counts as a texture.
        let faces =
            |view: &WorldView| -> Vec<Quad> { quads(view).into_iter().filter(is_face).collect() };
        let base = faces(&view);
        let mut upper = view.clone();
        upper.levels.insert(
            1,
            std::sync::Arc::new(crate::Level {
                elevation: 7,
                heights: view.heights.clone(),
            }),
        );
        for object in &mut upper.objects {
            object.level = 1;
        }
        for (low, high) in base.iter().zip(faces(&upper)) {
            assert_eq!(low.positions[0][1] - 7.0, high.positions[0][1]);
        }
        let mut many = land(2, &[0; 4]);
        many.objects[0].animation.frames = (0..1_024)
            .map(|index| AnimationFrame::whole(texture(100 + index, 48, 23), 1))
            .collect();
        for (index, first) in [(1, 2_000), (2, 4_000), (3, 6_000)] {
            many.objects[index].animation.frames = (0..1_024)
                .map(|index| AnimationFrame::whole(texture(first + index, 48, 23), 1))
                .collect();
        }
        assert_eq!(
            compile(&many, SceneLimits::default()),
            Err(Error::Scene(tilewright_scene::Error::LimitExceeded))
        );
        for object in &mut many.objects {
            object.cliff = None;
        }
        assert!(compile(&many, SceneLimits::default()).is_ok());
    }

    #[test]
    fn the_quad_budget_counts_what_terrain_emits() {
        let mut view = land(4, &[0, 0, 0, 0, 0, 8, 30, 0, 0, 5, 40, 0, 0, 0, 0, 0]);
        view.slope_light = LIGHT;
        view.camera.width = 2_000;
        view.camera.height = 2_000;
        let projector = super::super::Projector::new(&view, SceneLimits::default());
        let counted: usize = view
            .objects
            .iter()
            .map(|object| projector.quads_per_draw(&view, object))
            .sum();
        assert_eq!(quads(&view).len(), counted);
    }

    #[test]
    fn unusable_lights_and_cliff_art_are_refused() {
        let good = land(2, &[0; 4]);
        let refused = |change: &dyn Fn(&mut WorldView)| {
            let mut view = good.clone();
            change(&mut view);
            assert_eq!(
                compile(&view, SceneLimits::default()),
                Err(Error::InvalidValue)
            );
        };
        refused(&|view| view.slope_light.strength = 1.5);
        refused(&|view| view.slope_light.strength = f32::NAN);
        refused(&|view| view.slope_light.toward = [0.0, 0.0, 0.0]);
        refused(&|view| view.slope_light.toward[0] = f32::INFINITY);
        refused(&|view| view.objects[0].anchor = Anchor::Standing);
        refused(&|view| {
            view.objects[0].cliff = Some(CliffArt {
                texture: texture(9, 16, 16),
                rect: Some(TextureRect {
                    x: 8,
                    y: 0,
                    width: 9,
                    height: 1,
                }),
            });
        });
        refused(&|view| {
            view.camera.projection = Projection::TopDown { tile_size: 16 };
            view.objects[0].footprint = [2, 1];
        });
    }

    /// Everything `view` holds, as one update.
    fn filled(view: &WorldView) -> WorldUpdate {
        let mut update = WorldUpdate {
            heights: Some(view.heights.clone()),
            stretch: Some(view.stretch),
            ..WorldUpdate::default()
        };
        for object in view.objects.clone() {
            update.put(object);
        }
        update
    }

    #[test]
    fn a_kept_world_follows_the_light() {
        let hill = land(3, &[0, 0, 0, 0, 40, 6, 0, 0, 0]);
        let mut world = RetainedWorld::new(hill.camera, SceneLimits::default());
        let first = filled(&hill);
        let light = |light| WorldUpdate {
            slope_light: Some(light),
            ..WorldUpdate::default()
        };
        let mut last = Vec::new();
        for update in [first, light(LIGHT), light(SlopeLight::default())] {
            let scene = world.frame(update, hill.camera, 0).unwrap();
            assert_eq!(
                scene,
                compile(&world.view(), SceneLimits::default()).unwrap()
            );
            assert_ne!(scene.quads(), last);
            last = scene.quads().to_vec();
        }
        // Light cuts flat tiles beside a slope, which a tight budget refuses.
        let mut heights = [0; 25];
        heights[12] = 8;
        let hill = land(5, &heights);
        let limits = SceneLimits {
            maximum_quads: quads(&hill).len(),
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(hill.camera, limits);
        world.frame(filled(&hill), hill.camera, 0).unwrap();
        assert!(world.frame(light(LIGHT), hill.camera, 0).is_err());
    }
}

#[test]
fn contact_shadows_lie_on_the_ground_under_the_art() {
    let contact = |radius, strength| Some(ContactShadow { radius, strength });
    let mut object = tall(10, [0, 0]);
    object.contact = contact(0.25, 0.5);
    let shadow = |object: &WorldObject, heights: HeightField| {
        let quads = quads_of(&iso_view(vec![object.clone()], heights), 10);
        assert!(quads[0].spot && !quads[0].pickable && quads[0].light.is_none());
        assert!(quads[1..].iter().all(|quad| !quad.spot));
        quads[0]
    };
    // Tile (0, 0) has its middle in the middle of the view, at (48, 32).
    let level = shadow(&object, HeightField::empty());
    let around = [[48.0, 26.0], [60.0, 32.0], [48.0, 38.0], [36.0, 32.0]];
    assert_eq!(level.positions, around);
    assert_eq!(level.color, [0.0, 0.0, 0.0, 0.5]);
    // It moves and fades with the object, but does not rise with it.
    object.offset_px = [6.0, -3.0];
    object.z = 20;
    object.alpha = 0.5;
    let moved = shadow(&object, HeightField::empty());
    assert_eq!(moved.positions, around.map(|[x, y]| [x + 6.0, y - 3.0]));
    assert_eq!(moved.color[3], 0.25);
    // On a slope that is 4 high along its edge towards x, a quarter and
    // three quarters of the way there.
    (object.offset_px, object.z, object.alpha) = ([0.0; 2], 0, 1.0);
    let slope = field([0, 0], 2, 1, &[Some(0), Some(8)]);
    let bent = shadow(&object, slope);
    assert_eq!(
        bent.positions,
        [[48.0, 25.0], [60.0, 29.0], [48.0, 35.0], [36.0, 31.0]]
    );
    // A repeat adds no second shadow.
    object.double_draw = true;
    let quads = quads_of(&iso_view(vec![object.clone()], HeightField::empty()), 10);
    assert_eq!(quads.iter().filter(|quad| quad.spot).count(), 1);
    object.double_draw = false;

    let accepted = |object: WorldObject| {
        compile(
            &iso_view(vec![object], HeightField::empty()),
            SceneLimits::default(),
        )
        .is_ok()
    };
    for (radius, strength, fits) in [
        (0.5, 1.0, true),
        (0.51, 1.0, false),
        (0.0, 1.0, false),
        (f32::NAN, 1.0, false),
        (0.2, 1.1, false),
        (0.2, f32::NAN, false),
    ] {
        object.contact = contact(radius, strength);
        assert_eq!(accepted(object.clone()), fits, "{radius} {strength}");
    }
    object.contact = contact(1.0, 1.0);
    object.footprint = [2, 3];
    assert!(accepted(object.clone()));
    // The shorter side counts.
    object.contact = contact(1.5, 1.0);
    assert!(!accepted(object));
    let mut floor = ground(1, [0, 0]);
    floor.contact = contact(0.2, 0.5);
    assert!(!accepted(floor));
}

#[test]
fn bloom_follows_the_zoom_and_changes_with_a_kept_world() {
    let bloom = Bloom {
        threshold: 0.5,
        strength: 1.0,
        radius: 40.0,
    };
    let mut view = iso_view(Vec::new(), HeightField::empty());
    let plain = compile(&view, SceneLimits::default()).unwrap();
    assert_eq!(plain.bloom(), None);
    view.bloom = Some(bloom);
    for (zoom, radius) in [(1.0, 40.0), (0.5, 20.0), (8.0, MAXIMUM_BLOOM_RADIUS)] {
        view.camera.zoom = zoom;
        let scene = compile(&view, SceneLimits::default()).unwrap();
        assert_eq!(scene.bloom(), Some(Bloom { radius, ..bloom }));
    }
    for bad in [
        Bloom {
            radius: 128.5,
            ..bloom
        },
        Bloom {
            strength: f32::NAN,
            ..bloom
        },
        Bloom {
            threshold: -0.1,
            ..bloom
        },
    ] {
        view.bloom = Some(bad);
        assert_eq!(
            compile(&view, SceneLimits::default()).err(),
            Some(Error::InvalidValue)
        );
    }

    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut frame = |bloom| {
        let update = WorldUpdate {
            bloom,
            ..WorldUpdate::default()
        };
        world
            .frame(update, view.camera, 0)
            .map(|scene| scene.bloom().is_some())
    };
    assert_eq!(frame(None), Ok(false));
    assert_eq!(frame(Some(Some(bloom))), Ok(true));
    assert_eq!(frame(None), Ok(true));
    let bad = Bloom {
        radius: -1.0,
        ..bloom
    };
    assert_eq!(
        frame(Some(Some(bad))),
        Err(UpdateError::World(Error::InvalidValue))
    );
    assert_eq!(frame(None), Ok(true));
    assert_eq!(frame(Some(None)), Ok(false));
}

#[test]
fn contact_shadows_fit_their_footprint_at_any_zoom_and_fade_with_sight() {
    let mut object = tall(10, [0, 0]);
    object.contact = Some(ContactShadow {
        radius: 1.0,
        strength: 0.5,
    });
    object.footprint = [2, 3];
    object.offset_px = [4.0, 2.0];
    let raised = field([0, 0], 1, 1, &[Some(6)]);
    let mut view = iso_view(vec![object.clone()], raised);
    view.camera.zoom = 2.0;
    // Its middle is tile point (1, 1.5) on ground 6 high, and the view's
    // middle is (0.5, 0.5), all at twice the size.
    let quads = quads_of(&view, 10);
    let shadow = quads.iter().filter(|quad| quad.spot);
    let corners: Vec<_> = shadow.flat_map(|quad| quad.positions).collect();
    let [x, y] = [
        48.0 + 2.0 * (-0.5 * 24.0 + 4.0),
        32.0 + 2.0 * (1.5 * 12.0 - 6.0 + 2.0),
    ];
    // It is drawn in strips, those in view.
    let within = |[a, b]: &[f32; 2]| (a - x).abs() / 2.0 + (b - y).abs() < 48.1;
    assert!(
        corners.len() > 4 && corners.iter().all(within),
        "{corners:?}"
    );
    let top = corners.iter().map(|at| at[1]).fold(f32::MAX, f32::min);
    assert!((top - (y - 48.0)).abs() < 0.1, "{top}");
    view.objects[0].footprint = [1, 1];
    view.objects[0].contact.as_mut().unwrap().radius = 0.5;

    // The budgets count it: one quad and the whole view, twice as it is skewed.
    let accepted = |view: &WorldView, limits| compile(view, limits).is_ok();
    let cost = |view: &WorldView| {
        let quads = |count| SceneLimits {
            maximum_quads: count,
            ..SceneLimits::default()
        };
        let samples = |count| SceneLimits {
            maximum_raster_samples: count,
            ..SceneLimits::default()
        };
        let fewest = |accepts: &dyn Fn(u32) -> bool| {
            let (mut low, mut high) = (0, 1 << 20);
            while low < high {
                let middle = u32::midpoint(low, high);
                if accepts(middle) {
                    high = middle;
                } else {
                    low = middle + 1;
                }
            }
            low
        };
        (
            fewest(&|count| accepted(view, quads(count as usize))),
            fewest(&|count| accepted(view, samples(u64::from(count)))),
        )
    };
    let with = cost(&view);
    // Out of view, too, so that moving the camera never breaks a budget.
    let mut away = view.clone();
    away.camera.center = [500.0; 2];
    assert_eq!(cost(&away), with);
    view.objects[0].contact = None;
    let without = cost(&view);
    assert_eq!(with.0, without.0 + 1);
    assert_eq!(with.1, without.1 + 2 * 96 * 49);

    // One that stops nothing draws nothing.
    let mut view = iso_view(vec![object], HeightField::empty());
    view.objects[0].contact.as_mut().unwrap().strength = 0.0;
    assert!(quads_of(&view, 10).iter().all(|quad| !quad.spot));

    // It is only as visible as the art of a storey cut away.
    view.objects[0].contact.as_mut().unwrap().strength = 0.5;
    view.levels.insert(
        1,
        std::sync::Arc::new(crate::Level {
            elevation: 40,
            heights: HeightField::empty(),
        }),
    );
    let post = &mut view.objects[0];
    post.level = 1;
    post.footprint = [1, 1];
    post.contact.as_mut().unwrap().radius = 0.5;
    let mut roof = ground(2, [0, 0]);
    roof.level = 1;
    view.objects.extend([ground(1, [0, 0]), roof]);
    view.cutaway = Some(crate::Cutaway {
        tile: [0, 0],
        level: 0,
        opacity: 0.5,
    });
    assert_eq!(quads_of(&view, 10)[0].color[3], 0.25);
}

#[test]
fn raised_ground_in_front_covers_a_wide_contact_shadow() {
    // Thin art moved away from the ground in front, which is 8 high.
    let mut object = tall(10, [0, 0]);
    object.scale[0] = 0.1;
    object.offset_px[0] = -6.0;
    let front = field([1, 0], 1, 1, &[Some(8)]);
    let mut view = iso_view(vec![ground(1, [0, 0]), ground(2, [1, 0]), object], front);
    view.stretch.enabled = false;
    let after = |view: &WorldView| {
        let ids = painter_ids(view);
        ids.iter().position(|id| *id == 2) > ids.iter().position(|id| *id == 10)
    };
    assert!(!after(&view));
    view.objects[2].contact = Some(ContactShadow {
        radius: 0.5,
        strength: 0.5,
    });
    assert!(after(&view));
}

#[test]
fn water_runs_on_from_tile_to_tile() {
    let water = Water {
        size: 1.5,
        flow: [0.5, 0.0],
        ..Water::default()
    };
    let wet = |id, tile| {
        let mut object = ground(id, tile);
        object.water = Some(water);
        object
    };
    let far = 1_000_000;
    let slope = field([0, 0], 2, 1, &[Some(0), Some(8)]);
    let mut view = iso_view(
        vec![wet(1, [0, 0]), wet(2, [0, 1]), wet(3, [far, 0])],
        slope,
    );
    view.clock_millis = 4_000;
    // The middle of the tile in the pattern, from the corners of its quads.
    let middle = |view: &WorldView, id| {
        let points: Vec<_> = quads_of(view, id)
            .iter()
            .flat_map(|quad| quad.water.unwrap().at)
            .collect();
        let count = f32::from(u16::try_from(points.len()).unwrap());
        [0, 1].map(|axis| points.iter().map(|point| point[axis]).sum::<f32>() / count)
    };
    let close = |a: [f32; 2], b: [f32; 2]| {
        for axis in 0..2 {
            let apart = (a[axis] - b[axis]).rem_euclid(WATER_REPEAT);
            assert!(apart.min(WATER_REPEAT - apart) < 0.02, "{a:?} {b:?}");
        }
    };
    // Bent tiles next to each other, after two tiles of flow.
    assert_eq!(quads_of(&view, 1).len(), 16);
    close(middle(&view, 1), [-1.5 / 1.5, 0.5 / 1.5]);
    close(middle(&view, 2), [-1.5 / 1.5, 1.5 / 1.5]);
    let shown = quads_of(&view, 2)[0].water.unwrap();
    assert_eq!((shown.time, shown.ripple, shown.glint), (0.125, 0.5, 0.5));
    // Far tiles lie in the same pattern.
    #[allow(clippy::cast_precision_loss)]
    let place = (far as f64 - 1.5) / 1.5;
    view.camera.center = [1_000_000.5, 0.5];
    #[allow(clippy::cast_possible_truncation)]
    close(
        middle(&view, 3),
        [place.rem_euclid(f64::from(WATER_REPEAT)) as f32, 0.5 / 1.5],
    );
    // At any clock and place.
    view.clock_millis = u64::MAX;
    assert!(quads_of(&view, 3)[0].water.is_some());

    // From above, over a larger footprint.
    let mut pond = wet(1, [0, 0]);
    pond.footprint = [3, 2];
    let mut above = iso_view(vec![pond, ground(2, [0, 2])], HeightField::empty());
    above.camera.projection = Projection::TopDown { tile_size: 16 };
    let at = quads_of(&above, 1)[0].water.unwrap().at;
    for (corner, expected) in at.iter().zip([[0.0, 0.0], [2.0, 0.0], [2.0, 4.0 / 3.0]]) {
        close(*corner, expected);
    }
    assert!(quads_of(&above, 2)[0].water.is_none());

    let accepted = |change: &dyn Fn(&mut WorldObject)| {
        let mut object = wet(1, [0, 0]);
        change(&mut object);
        compile(
            &iso_view(vec![object], HeightField::empty()),
            SceneLimits::default(),
        )
        .is_ok()
    };
    assert!(accepted(&|_| ()));
    assert!(!accepted(&|object| object.anchor = Anchor::Standing));
    for bad in [
        Water { size: 0.2, ..water },
        Water {
            speed: -1.0,
            ..water
        },
        Water {
            flow: [0.0, f32::NAN],
            ..water
        },
        Water {
            ripple: 1.5,
            ..water
        },
        Water {
            glint: -0.5,
            ..water
        },
    ] {
        assert!(!accepted(&|object| object.water = Some(bad)), "{bad:?}");
    }
}

#[test]
fn a_grade_reaches_the_scene_and_changes_with_a_kept_world() {
    let grade = Grade {
        tint: [1.0, 0.9, 0.7],
        contrast: 1.1,
        saturation: 0.8,
    };
    let mut view = iso_view(Vec::new(), HeightField::empty());
    let scene = |view: &WorldView| compile(view, SceneLimits::default());
    assert_eq!(scene(&view).unwrap().grade(), None);
    view.grade = Some(grade);
    assert_eq!(scene(&view).unwrap().grade(), Some(grade));
    for bad in [
        Grade {
            tint: [1.0, 2.1, 1.0],
            ..grade
        },
        Grade {
            contrast: f32::NAN,
            ..grade
        },
        Grade {
            saturation: -0.1,
            ..grade
        },
    ] {
        view.grade = Some(bad);
        assert_eq!(scene(&view).err(), Some(Error::InvalidValue));
    }

    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut frame = |grade| {
        let update = WorldUpdate {
            grade,
            ..WorldUpdate::default()
        };
        world
            .frame(update, view.camera, 0)
            .map(|scene| scene.grade())
    };
    assert_eq!(frame(None), Ok(None));
    assert_eq!(frame(Some(Some(grade))), Ok(Some(grade)));
    assert_eq!(frame(None), Ok(Some(grade)));
    let bad = Grade {
        contrast: 3.0,
        ..grade
    };
    assert_eq!(
        frame(Some(Some(bad))),
        Err(UpdateError::World(Error::InvalidValue))
    );
    assert_eq!(frame(None), Ok(Some(grade)));
    assert_eq!(frame(Some(None)), Ok(None));
}

#[test]
fn water_has_no_seams_on_level_and_bent_ground() {
    let water = Water {
        size: 1.5,
        ..Water::default()
    };
    let objects = (0..6)
        .flat_map(|y| (0..6).map(move |x| [x, y]))
        .zip(1..)
        .map(|(tile, id)| {
            let mut object = ground(id, tile);
            object.water = Some(water);
            object
        })
        .collect();
    // Level on one side, a slope on the other.
    let heights: Vec<_> = (0..36)
        .map(|index| Some((index % 6 - 2).max(0) * 7))
        .collect();
    let mut view = iso_view(objects, field([0, 0], 6, 6, &heights));
    view.camera.center = [3.0, 3.0];
    [view.camera.width, view.camera.height] = [384, 256];
    // Half a tile, and the middle of the view.
    let [half_w, half_h] = [24.0, 12.0];
    let middle = [192.0, 128.0];
    let mut kinds = [0; 2];
    for id in 1..=36 {
        let quads = quads_of(&view, id);
        let level = quads.len() == 1;
        assert!(level || quads.len() == 16);
        kinds[usize::from(level)] += 1;
        for quad in quads {
            for (position, at) in quad.positions.iter().zip(quad.water.unwrap().at) {
                // Heights move ground up and down but never sideways.
                let [x, y] = at.map(|value| value * water.size);
                let off = |shown: f32, expected: f32, half: f32| {
                    let repeat = WATER_REPEAT * water.size * half;
                    let apart = (shown - expected).rem_euclid(repeat);
                    apart.min(repeat - apart)
                };
                let across = off(position[0] - middle[0], (x - y) * half_w, half_w);
                assert!(across < 0.02, "tile {id}: {across} px across");
                if level {
                    // Level art moves to whole pixels, all of it alike.
                    let lattice = middle[1] + 0.5 + (x + y - 6.0) * half_h;
                    let down = off(position[1], lattice, half_h);
                    assert!(down < 0.02, "tile {id}: {down} px down");
                }
            }
        }
    }
    assert!(kinds[0] > 5 && kinds[1] > 5, "{kinds:?}");
}

#[test]
fn round_fog_becomes_an_ellipse_around_its_middle_in_the_view() {
    let fog = RoundFog {
        center: [3.0, 1.0],
        clear: 2.0,
        reach: 8.0,
        tint: [0.5, 0.6, 0.7],
        grayscale: 0.4,
    };
    let mut view = iso_view(Vec::new(), HeightField::empty());
    let scene = |view: &WorldView| compile(view, SceneLimits::default());
    assert_eq!(scene(&view).unwrap().vignette(), None);
    view.round_fog = Some(fog);
    view.camera.center = fog.center;
    view.camera.zoom = 2.0;
    view.camera.projection = Projection::Isometric {
        tile_width: 48,
        tile_height: 24,
    };
    #[allow(clippy::cast_precision_loss)]
    let half = [view.camera.width, view.camera.height].map(|side| side as f32 / 2.0);
    let ellipse = scene(&view).unwrap().vignette().unwrap();
    assert_eq!(ellipse.center, half);
    // 8 tiles straight across the view, along x and against y.
    let across = 8.0 * std::f32::consts::FRAC_1_SQRT_2 * 48.0 * 2.0;
    assert!((ellipse.radius[0] - across).abs() < 0.01);
    assert!((ellipse.radius[1] - across / 2.0).abs() < 0.01);
    assert_eq!(
        (ellipse.clear, ellipse.tint, ellipse.grayscale),
        (0.25, fog.tint, 0.4)
    );

    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view.camera.center = [2.0, 1.5];
    let round = scene(&view).unwrap().vignette().unwrap();
    assert_eq!(round.center, [half[0] + 64.0, half[1] - 32.0]);
    assert_eq!(round.radius, [512.0; 2]);

    // However far away, the view stays valid.
    view.round_fog = Some(RoundFog {
        center: [-1e12, 1e12],
        reach: 256.0,
        ..fog
    });
    view.camera.zoom = 8.0;
    view.camera.projection = Projection::TopDown { tile_size: 1024 };
    assert!(scene(&view).is_ok());
    for bad in [
        RoundFog {
            center: [f64::NAN, 0.0],
            ..fog
        },
        RoundFog { clear: -1.0, ..fog },
        RoundFog { clear: 8.0, ..fog },
        RoundFog {
            reach: 257.0,
            ..fog
        },
        RoundFog {
            reach: f32::NAN,
            ..fog
        },
        RoundFog {
            tint: [1.1, 1.0, 1.0],
            ..fog
        },
        RoundFog {
            grayscale: 2.0,
            ..fog
        },
    ] {
        view.round_fog = Some(bad);
        assert_eq!(scene(&view).err(), Some(Error::InvalidValue), "{bad:?}");
    }
}

#[test]
fn a_kept_world_keeps_its_round_fog_until_told_otherwise() {
    let fog = RoundFog {
        center: [0.0; 2],
        clear: 2.0,
        reach: 8.0,
        tint: [0.5; 3],
        grayscale: 0.4,
    };
    let view = iso_view(Vec::new(), HeightField::empty());
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut frame = |round_fog| {
        let update = WorldUpdate {
            round_fog,
            ..WorldUpdate::default()
        };
        world
            .frame(update, view.camera, 0)
            .map(|scene| scene.vignette().map(|vignette| vignette.clear))
    };
    assert_eq!(frame(Some(Some(fog))), Ok(Some(0.25)));
    assert_eq!(frame(None), Ok(Some(0.25)));
    let bad = RoundFog { clear: 9.0, ..fog };
    assert_eq!(
        frame(Some(Some(bad))),
        Err(UpdateError::World(Error::InvalidValue))
    );
    assert_eq!(frame(None), Ok(Some(0.25)));
    assert_eq!(frame(Some(None)), Ok(None));
}
