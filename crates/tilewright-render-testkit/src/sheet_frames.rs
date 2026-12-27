// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! World animations drawn from sprite-sheet frames, through the reference
//! renderer that also owns the GPU backend's picking planes: each frame
//! draws exactly its rectangle of the atlas, anchored by the rectangle's
//! size, and picks where that rectangle's texels are opaque.

use crate::{ATLAS_FRAME_SIZE, ATLAS_ID, ATLAS_SHEET, atlas::frame_texel, atlas_digest};
use crate::{ReferenceRenderer, atlas_provider, offscreen_target};
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_world::{
    Anchor, Animation, AnimationMode, Camera, HeightField, Projection, Stretch, TextureRef,
    WorldObject, WorldView, compile,
};
use tilewright_scene::{Sampling, SceneLimits, SemanticId, TextureRect};

const SIZE: u32 = 64;
const GROUND: u32 = 1;
const WALKER: u32 = 2;

fn atlas() -> TextureRef {
    TextureRef {
        id: ATLAS_ID,
        revision: 1,
        digest: atlas_digest(),
        width: ATLAS_FRAME_SIZE * 4,
        height: ATLAS_FRAME_SIZE * 4,
    }
}

fn cell(column: u32, row: u32) -> TextureRect {
    ATLAS_SHEET.frame_at(column, row).unwrap()
}

/// A top-down view whose screen pixels equal world pixels: an opaque atlas
/// ground tile on (1, 1) and a walker standing on it whose frames are the
/// body steps of the atlas's first row, 100 ms each, in `mode`.
fn view(mode: AnimationMode, clock_millis: u64) -> WorldView {
    let mut ground = WorldObject::new(SemanticId(GROUND), [1, 1], 0, Anchor::Ground, atlas());
    ground.animation = Animation::sheet(atlas(), [cell(0, 3)], 0, 0);
    let mut walker = WorldObject::new(SemanticId(WALKER), [1, 1], 3, Anchor::Standing, atlas());
    walker.animation = Animation {
        mode,
        ..Animation::sheet(atlas(), (0..4).map(|step| cell(step, 0)), 100, 0)
    };
    WorldView {
        revision: 1,
        clock_millis,
        camera: Camera {
            projection: Projection::TopDown {
                tile_size: ATLAS_FRAME_SIZE,
            },
            center: [2.0, 2.0],
            zoom: 1.0,
            width: SIZE,
            height: SIZE,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.0, 0.0, 0.0, 1.0],
        heights: HeightField::empty(),
        stretch: Stretch {
            enabled: false,
            ..Stretch::default()
        },
        ground_layer_ranks: 3,
        levels: std::collections::BTreeMap::new(),
        surfaces: std::collections::BTreeMap::new(),
        cut_at_floors: false,
        cutaway: None,
        fog: std::collections::BTreeMap::new(),
        fog_style: tilewright_render_world::FogStyle::default(),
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
        effect_style: tilewright_render_world::EffectStyle::default(),
        ground_pictures: std::collections::BTreeMap::new(),
        slope_light: tilewright_render_world::SlopeLight::default(),
        objects: vec![ground, walker],
    }
}

fn render(view: &WorldView) -> FrameOutput {
    let scene = compile(view, SceneLimits::default()).unwrap();
    ReferenceRenderer::new(offscreen_target(SIZE, SIZE))
        .unwrap()
        .render(RenderRequest {
            scene: &scene,
            resources: atlas_provider().unwrap(),
        })
        .unwrap()
}

/// Checks that the walker shows body step `step` over the ground tile in
/// colour and in picking, and nothing else of the atlas.
fn assert_step(frame: &FrameOutput, step: u32) {
    // Tile (1, 1) spans pixels 16..32 on both axes; the walker's bottom
    // centre is the tile's bottom centre, so its 16 × 16 frame covers it.
    for y in 0..SIZE {
        for x in 0..SIZE {
            let index = (y * SIZE + x) as usize;
            let inside = (16..32).contains(&x) && (16..32).contains(&y);
            let (local_x, local_y) = (
                i32::try_from(x).unwrap() - 16,
                i32::try_from(y).unwrap() - 16,
            );
            let (rgba, semantic) = if inside {
                let body = frame_texel(step, 0, local_x, local_y);
                if body[3] == 255 {
                    (body, WALKER)
                } else {
                    (frame_texel(0, 3, local_x, local_y), GROUND)
                }
            } else {
                ([0, 0, 0, 255], 0)
            };
            assert_eq!(
                &frame.rgba8[index * 4..index * 4 + 4],
                rgba,
                "step {step} pixel ({x}, {y})"
            );
            assert_eq!(
                frame.semantic_ids[index], semantic,
                "step {step} pixel ({x}, {y})"
            );
        }
    }
}

#[test]
fn sheet_frames_draw_their_rectangle_and_pick_its_opaque_texels() {
    for (clock, step) in [(0, 0), (99, 0), (100, 1), (250, 2), (399, 3), (400, 0)] {
        let view = view(AnimationMode::Loop, clock);
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let quad = scene
            .quads()
            .iter()
            .find(|quad| quad.semantic_id == SemanticId(WALKER))
            .unwrap();
        assert_eq!(quad.frame, Some(cell(step, 0)), "clock {clock}");
        let rect = quad.aligned_rect().unwrap();
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (16.0, 16.0, 32.0, 32.0)
        );
        let frame = render(&view);
        assert_step(&frame, step);
        // The legs swing, so the opaque texels and the picking differ by step.
        assert!(frame.semantic_ids.contains(&WALKER));
    }
}

#[test]
fn ping_pong_and_once_choose_the_sheet_frames_they_draw() {
    for (clock, step) in [(300, 3), (400, 2), (500, 1), (600, 0), (700, 1)] {
        assert_step(&render(&view(AnimationMode::PingPong, clock)), step);
    }
    for (clock, step) in [(0, 0), (399, 3), (400, 3), (1_000_000, 3)] {
        assert_step(&render(&view(AnimationMode::Once, clock)), step);
    }
}
