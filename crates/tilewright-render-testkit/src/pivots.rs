// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Art trimmed to what it shows, with a pivot that names the same point,
//! draws and picks as the whole art does; and picking follows a moved
//! picture.

use crate::world::{PILLAR, iso_world_view, levels_world_view, lit_world_view};
use crate::{ReferenceRenderer, offscreen_target, world_provider, world_texture};
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_world::{Anchor, AnimationFrame, WorldObject, WorldView, compile};
use tilewright_scene::{SceneLimits, SemanticId, TextureRect};

fn render(view: &WorldView) -> FrameOutput {
    let scene = compile(view, SceneLimits::default()).unwrap();
    ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
        .unwrap()
        .render(RenderRequest {
            scene: &scene,
            resources: world_provider().unwrap(),
        })
        .unwrap()
}

fn is_pillar(object: &WorldObject) -> bool {
    object.anchor == Anchor::Standing && object.animation.frames[0].texture == world_texture(PILLAR)
}

/// The pillar is 16 × 40 px, and what it shows is 10 × 38 px from (3, 2) on.
fn trim(object: &mut WorldObject) {
    let rect = TextureRect {
        x: 3,
        y: 2,
        width: 10,
        height: 38,
    };
    object.animation.frames = vec![AnimationFrame {
        pivot: Some([5.0, 38.0]),
        ..AnimationFrame::part(world_texture(PILLAR), rect, 0)
    }];
}

#[test]
fn trimmed_art_draws_as_the_whole_does() {
    let views = [
        iso_world_view(192, 128),
        levels_world_view(224, 160),
        lit_world_view(256, 192),
    ];
    for (index, mut view) in views.into_iter().enumerate() {
        // The last ones make texels that are not whole pixels wide.
        for zoom in [1.0, 2.0, 3.0, 0.75, 1.1, 1.25, 1.5] {
            view.camera.zoom = zoom;
            // Light bends along the sides of the wide ones.
            for (object, footprint) in view
                .objects
                .iter_mut()
                .filter(|object| is_pillar(object))
                .zip([[1, 1], [2, 1], [1, 3]].into_iter().cycle())
            {
                object.footprint = footprint;
                object.offset_px = [2.0, -1.0];
                object.animation.frames[0].pivot = Some([8.0, 40.0]);
                if !object.double_draw {
                    object.scale = [2.0, 1.0];
                    object.show_through = 0.5;
                }
            }
            let whole = render(&view);
            let mut trimmed = view.clone();
            trimmed
                .objects
                .iter_mut()
                .filter(|object| is_pillar(object))
                .for_each(trim);
            let trimmed = render(&trimmed);
            assert!(
                whole.semantic_ids == trimmed.semantic_ids,
                "{index} at {zoom}"
            );
            assert!(whole.coverage == trimmed.coverage, "{index} at {zoom}");
            let most = whole
                .rgba8
                .iter()
                .zip(&trimmed.rgba8)
                .map(|(whole, trimmed)| whole.abs_diff(*trimmed))
                .max();
            // Light is interpolated between other corners, which lie on parts
            // of a pixel at the last zooms.
            let allowed = if zoom.fract() == 0.0 { 1 } else { 2 };
            assert!(most <= Some(allowed), "{index} at {zoom}: {most:?}");
        }
    }
}

#[test]
fn picking_follows_a_moved_picture_under_a_cutaway() {
    // A pillar in the second house, under the floor the cutaway opens.
    const PILLAR_INSIDE: SemanticId = SemanticId(65);
    let columns = |pivot: Option<[f32; 2]>| {
        let mut view = levels_world_view(224, 160);
        view.objects.retain(|object| {
            object.anchor == Anchor::Ground || object.semantic_id == PILLAR_INSIDE
        });
        let pillar = view.objects.iter_mut().find(|object| is_pillar(object));
        let pillar = pillar.unwrap();
        pillar.scale = [2.0, 0.5];
        pillar.animation.frames[0].pivot = pivot;
        let frame = render(&view);
        let mut columns: Vec<usize> = frame
            .semantic_ids
            .iter()
            .enumerate()
            .filter(|(_, id)| **id == PILLAR_INSIDE.0)
            .map(|(index, _)| index % 224)
            .collect();
        columns.sort_unstable();
        columns.dedup();
        columns
    };
    let plain = columns(None);
    // The pillar's 10 px, twice as wide.
    assert_eq!(plain.len(), 20);
    // Its pivot 6 px to the left of the middle: 12 px to the right.
    let moved = columns(Some([2.0, 40.0]));
    let expected: Vec<usize> = plain.iter().map(|column| column + 12).collect();
    assert_eq!(moved, expected);
    assert!(!moved.contains(&plain[0]) && !plain.contains(&moved[19]));
}
