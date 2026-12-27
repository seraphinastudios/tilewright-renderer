// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Isometric standing art draws over flat ground on the next diagonal, in
//! colour and in the picking planes, through the reference renderer that
//! also owns the GPU backend's picking planes.

use crate::{FakeResourceProvider, ReferenceRenderer, offscreen_target, texture_envelope};
use std::sync::Arc;
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_world::{
    Anchor, Camera, HeightField, Projection, Stretch, TextureRef, WorldObject, WorldView, compile,
};
use tilewright_scene::{ResourceId, Sampling, SceneLimits, SemanticId};

const WIDTH: u32 = 160;
const HEIGHT: u32 = 120;
const GROUND: u64 = 1;
const BLOCK: u64 = 2;
/// Ground tiles (0, 0), (1, 0), (0, 1) and (1, 1).
const TILES: [(u32, [i64; 2]); 4] = [(1, [0, 0]), (2, [1, 0]), (3, [0, 1]), (4, [1, 1])];
const STANDING: u32 = 10;

/// Opaque 48 × 23 diamonds in two checker colours, and a 40 × 60 block.
fn provider() -> (Arc<FakeResourceProvider>, TextureRef, TextureRef) {
    let mut diamond = vec![[0_u8; 4]; 48 * 23];
    for row in 0..23_usize {
        let half = 2 + 2 * row.min(22 - row);
        for column in (24 - half)..(24 + half) {
            diamond[row * 48 + column] = if (column / 6 + row / 3) % 2 == 0 {
                [60, 140, 60, 255]
            } else {
                [40, 110, 50, 255]
            };
        }
    }
    let provider = Arc::new(FakeResourceProvider::default());
    let texture = |id: u64, width: u32, height: u32, pixels: &[[u8; 4]]| {
        let (bytes, digest) = texture_envelope(width, height, pixels);
        provider.insert(ResourceId(id), 1, bytes).unwrap();
        TextureRef {
            id: ResourceId(id),
            revision: 1,
            digest,
            width,
            height,
        }
    };
    let ground = texture(GROUND, 48, 23, &diamond);
    let block = texture(BLOCK, 40, 60, &vec![[200, 60, 40, 255]; 40 * 60]);
    (provider, ground, block)
}

fn view(standing: Option<WorldObject>, heights: HeightField, ground: TextureRef) -> WorldView {
    let mut objects: Vec<WorldObject> = TILES
        .iter()
        .map(|(id, tile)| WorldObject::new(SemanticId(*id), *tile, 1, Anchor::Ground, ground))
        .collect();
    objects.extend(standing);
    WorldView {
        revision: 1,
        clock_millis: 0,
        camera: Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [1.0, 1.0],
            zoom: 1.0,
            width: WIDTH,
            height: HEIGHT,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.0, 0.0, 0.0, 1.0],
        heights,
        stretch: Stretch {
            enabled: false,
            ..Stretch::default()
        },
        ground_layer_ranks: 2,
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
        objects,
    }
}

fn render(view: &WorldView, provider: &Arc<FakeResourceProvider>) -> FrameOutput {
    let scene = compile(view, SceneLimits::default()).unwrap();
    ReferenceRenderer::new(offscreen_target(WIDTH, HEIGHT))
        .unwrap()
        .render(RenderRequest {
            scene: &scene,
            resources: provider.clone(),
        })
        .unwrap()
}

/// The pixel indices inside the standing object's quad.
fn standing_pixels(view: &WorldView) -> Vec<usize> {
    let scene = compile(view, SceneLimits::default()).unwrap();
    let rect = scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == SemanticId(STANDING))
        .unwrap()
        .aligned_rect()
        .unwrap();
    let mut pixels = Vec::new();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            #[allow(clippy::cast_precision_loss)]
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            if cx > rect.left && cx < rect.right && cy > rect.top && cy < rect.bottom {
                pixels.push((y * WIDTH + x) as usize);
            }
        }
    }
    pixels
}

/// Pixels of the standing object's quad that ground on the next diagonal
/// (tiles 2 and 3) covers in a frame of the ground alone. 0.8 drew that
/// ground after the object, cutting it there.
fn formerly_cut(
    view: &WorldView,
    provider: &Arc<FakeResourceProvider>,
    ground: TextureRef,
) -> (Vec<usize>, FrameOutput) {
    let bare = render(&view_like(view, ground), provider);
    let cut: Vec<usize> = standing_pixels(view)
        .into_iter()
        .filter(|index| matches!(bare.semantic_ids[*index], 2 | 3))
        .collect();
    assert!(cut.len() > 40, "the object overlaps the next diagonal");
    (cut, bare)
}

fn view_like(view: &WorldView, ground: TextureRef) -> WorldView {
    let mut bare = self::view(None, view.heights.clone(), ground);
    bare.stretch = view.stretch;
    bare
}

#[test]
fn tall_art_is_not_cut_by_flat_ground_and_picks_where_it_was() {
    let (provider, ground, block) = provider();
    let standing = WorldObject::new(SemanticId(STANDING), [0, 0], 3, Anchor::Standing, block);
    let view = view(Some(standing), HeightField::empty(), ground);
    let (cut, _) = formerly_cut(&view, &provider, ground);
    let frame = render(&view, &provider);
    for index in standing_pixels(&view) {
        assert_eq!(frame.semantic_ids[index], STANDING, "pixel {index}");
        assert_eq!(frame.coverage[index], 255, "pixel {index}");
        assert_eq!(
            &frame.rgba8[index * 4..index * 4 + 4],
            [200, 60, 40, 255],
            "pixel {index}"
        );
    }
    assert!(!cut.is_empty());
}

#[test]
fn raised_ground_in_front_still_covers_the_art() {
    let (provider, ground, block) = provider();
    let standing = WorldObject::new(SemanticId(STANDING), [0, 0], 3, Anchor::Standing, block);
    // Tile (1, 0) rises 6 px; tile (0, 1) stays level with the object.
    let heights = HeightField {
        origin: [0, 0],
        width: 2,
        height: 2,
        heights: vec![Some(0), Some(6), Some(0), Some(0)],
    };
    let view = view(Some(standing), heights, ground);
    let (cut, bare) = formerly_cut(&view, &provider, ground);
    let frame = render(&view, &provider);
    let mut raised = 0;
    for index in cut {
        let expected = match bare.semantic_ids[index] {
            2 => {
                raised += 1;
                2
            }
            _ => STANDING,
        };
        assert_eq!(frame.semantic_ids[index], expected, "pixel {index}");
        if expected == 2 {
            assert_eq!(
                frame.rgba8[index * 4..index * 4 + 4],
                bare.rgba8[index * 4..index * 4 + 4],
                "pixel {index}"
            );
        }
    }
    assert!(raised > 20, "the raised tile overlaps the object");
}

#[test]
fn translucent_tall_art_composites_once_over_the_next_diagonal() {
    let (provider, ground, block) = provider();
    let mut standing = WorldObject::new(SemanticId(STANDING), [0, 0], 3, Anchor::Standing, block);
    standing.alpha = 0.5;
    let view = view(Some(standing), HeightField::empty(), ground);
    let (cut, bare) = formerly_cut(&view, &provider, ground);
    let frame = render(&view, &provider);
    // Over its own tile, which drew first in 0.8 too, the art blends once
    // over each ground colour. The formerly cut pixels must match.
    let mut once = std::collections::HashMap::new();
    for index in standing_pixels(&view) {
        if bare.semantic_ids[index] == 1 {
            once.insert(
                bare.rgba8[index * 4..index * 4 + 4].to_vec(),
                frame.rgba8[index * 4..index * 4 + 4].to_vec(),
            );
        }
    }
    assert_eq!(once.len(), 2, "both checker colours of tile (0, 0)");
    for index in cut {
        let ground_colour = bare.rgba8[index * 4..index * 4 + 4].to_vec();
        assert_eq!(
            frame.rgba8[index * 4..index * 4 + 4],
            once[&ground_colour][..],
            "pixel {index}"
        );
        assert_ne!(frame.rgba8[index * 4..index * 4 + 4], ground_colour[..]);
        assert_eq!(frame.semantic_ids[index], STANDING);
    }
}

#[test]
fn a_double_draw_repeat_stays_under_raised_ground_in_colour_and_picking() {
    let (provider, ground, _) = provider();
    let (bytes, digest) = texture_envelope(20, 80, &vec![[200, 60, 40, 255]; 20 * 80]);
    provider.insert(ResourceId(3), 1, bytes).unwrap();
    let slim = TextureRef {
        id: ResourceId(3),
        revision: 1,
        digest,
        width: 20,
        height: 80,
    };
    let mut standing = WorldObject::new(SemanticId(STANDING), [0, 0], 3, Anchor::Standing, slim);
    standing.double_draw = true;
    // Tile (1, 1), two diagonals ahead, rises 16 px over the object's foot.
    let heights = HeightField {
        origin: [0, 0],
        width: 2,
        height: 2,
        heights: vec![Some(0), Some(0), Some(0), Some(16)],
    };
    let view = view(Some(standing), heights, ground);
    let bare = render(&view_like(&view, ground), &provider);
    let frame = render(&view, &provider);
    let mut covered = 0;
    for index in standing_pixels(&view) {
        let colour = &frame.rgba8[index * 4..index * 4 + 4];
        if bare.semantic_ids[index] == 4 {
            covered += 1;
            assert_eq!(frame.semantic_ids[index], 4, "pixel {index}");
            assert_eq!(
                colour,
                &bare.rgba8[index * 4..index * 4 + 4],
                "pixel {index}"
            );
        } else {
            assert_eq!(frame.semantic_ids[index], STANDING, "pixel {index}");
            assert_eq!(colour, [200, 60, 40, 255], "pixel {index}");
        }
    }
    assert!(covered > 20, "the raised tile overlaps the object");
}
