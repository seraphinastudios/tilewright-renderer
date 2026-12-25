// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Half-clear art of one colour over several tiles, on ground of another: any
//! seam between its parts, open or drawn twice, shows as a third colour.

use crate::{FakeResourceProvider, texture_envelope};
use std::sync::Arc;
use tilewright_render_api::FrameOutput;
use tilewright_render_world::{
    Anchor, Camera, CornerRule, HeightField, Projection, RetainedWorld, TextureRef, WorldObject,
    WorldView, compile,
};
use tilewright_scene::{ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId};

const ART: SemanticId = SemanticId(900);
const SIZE: [u32; 2] = [420, 360];

/// One picture of large art, and the same with nothing half clear or below it.
pub struct SeamCase {
    pub name: String,
    pub scene: SceneBundle,
    pub outline: SceneBundle,
    /// How far from the rim of the art its colour is checked, in pixels.
    margin: usize,
}

impl SeamCase {
    /// Whether the frames of both scenes show the art without a seam.
    ///
    /// # Errors
    /// Names the first pixel that differs.
    pub fn check(&self, frame: &FrameOutput, outline: &FrameOutput) -> Result<(), String> {
        let [width, height] = SIZE.map(|side| side as usize);
        let art = |x: usize, y: usize| outline.semantic_ids[y * width + x] == ART.0;
        let mut colour = None;
        let far = self.margin;
        for y in far..height - far {
            for x in far..width - far {
                // Not asked about itself: that finds holes too.
                if !(art(x - far, y) && art(x + far, y) && art(x, y - far) && art(x, y + far)) {
                    continue;
                }
                let at = &frame.rgba8[(y * width + x) * 4..][..4];
                let first = *colour.get_or_insert(at);
                if !art(x, y) || at.iter().zip(first).any(|(a, b)| a.abs_diff(*b) > 1) {
                    let id = frame.semantic_ids[y * width + x];
                    return Err(format!(
                        "{}: {at:?} of {id} at {x}, {y}, not {first:?}",
                        self.name
                    ));
                }
            }
        }
        colour
            .map(|_| ())
            .ok_or_else(|| format!("{}: no art in view", self.name))
    }
}

/// Large ground, level and on a slope, and large standing art, at many zooms
/// and at places half a pixel apart.
///
/// # Panics
/// If a view does not compile.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn seam_cases() -> (Arc<FakeResourceProvider>, Vec<SeamCase>) {
    let resources = Arc::new(FakeResourceProvider::default());
    let picture = |id: u32, [width, height]: [u32; 2], pixel: &dyn Fn(u32, u32) -> [u8; 4]| {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let pixels: Vec<_> = places.map(|(x, y)| pixel(x, y)).collect();
        let (bytes, digest) = texture_envelope(width, height, &pixels);
        let id = ResourceId(id.into());
        resources.insert(id, 1, bytes).unwrap();
        TextureRef {
            id,
            revision: 1,
            digest,
            width,
            height,
        }
    };
    // The outline of so many tiles, in steps two pixels wide, as pixel art has.
    let tiles = |id, [across, down]: [u32; 2], colour| {
        picture(id, [24 * (across + down), 12 * (across + down)], &|x, y| {
            let [x, y] = [f64::from(x / 2) + 0.5, f64::from(y) + 0.5];
            let [left, right] = [f64::from(12 * down), f64::from(12 * across)];
            let inside = (x - left).abs() <= y && y <= left + right - (x - right).abs();
            if inside { colour } else { [0; 4] }
        })
    };
    let grass = tiles(1, [1, 1], [220, 30, 200, 255]);
    let clear = [40, 160, 90, 128];
    let solid = [40, 160, 90, 255];
    let floors = [tiles(2, [4, 3], clear), tiles(3, [4, 3], solid)];
    let walls = [clear, solid]
        .map(|colour| picture(4 + u32::from(colour[3] / 255), [150, 110], &|_, _| colour));
    let ground = |texture| {
        let mut floor = WorldObject {
            footprint: [4, 3],
            ..WorldObject::new(ART, [0, 0], 1, Anchor::Ground, texture)
        };
        floor.animation.frames[0].pivot = Some([96.0, 84.0]);
        floor
    };
    let standing = |texture, footprint: [u16; 2]| WorldObject {
        footprint,
        underfoot: footprint == [2, 2],
        ..WorldObject::new(
            ART,
            footprint.map(|side| 3 - i64::from(side)),
            3,
            Anchor::Standing,
            texture,
        )
    };
    let mut cases = Vec::new();
    for zoom in [1.0_f32, 1.25, 1.5, 2.0, 2.5, 3.0, 0.8] {
        for (place, [across, down]) in [[0.0, 0.0], [0.5, 0.0], [0.0, 0.5], [0.5, 0.5], [7.3, 3.1]]
            .into_iter()
            .enumerate()
        {
            for (kind, name) in ["level", "slope", "3 x 1", "1 x 3", "2 x 2", "turned"]
                .into_iter()
                .enumerate()
            {
                let art = |half: usize| match kind {
                    0 | 1 => ground(floors[half]),
                    2 => standing(walls[half], [3, 1]),
                    3 => standing(walls[half], [1, 3]),
                    4 => standing(walls[half], [2, 2]),
                    _ => WorldObject {
                        rotation_degrees: 25.0,
                        // Nothing below the foot, where ground in front covers art.
                        offset_px: [0.0, -40.0],
                        ..standing(walls[half], [2, 3])
                    },
                };
                // Pixels on the screen in tiles.
                let [x, y] = [across / 48.0, down / 24.0].map(|part: f64| part / f64::from(zoom));
                let camera = Camera {
                    projection: Projection::Isometric {
                        tile_width: 48,
                        tile_height: 24,
                    },
                    center: [2.0 + x + y, 1.5 - x + y],
                    zoom,
                    width: SIZE[0],
                    height: SIZE[1],
                    sampling: Sampling::Nearest,
                };
                let mut view = WorldView {
                    revision: 1,
                    clear_color: [1.0, 1.0, 0.0, 1.0],
                    ground_layer_ranks: 2,
                    ..RetainedWorld::new(camera, SceneLimits::default()).view()
                };
                if kind == 1 {
                    view.stretch.linked_corners = true;
                    view.stretch.rule = CornerRule::Max;
                    view.stretch.cliff_threshold = Some(12);
                    view.heights = HeightField {
                        origin: [0, 0],
                        width: 4,
                        height: 3,
                        heights: (0..12).map(|at| Some(at % 4 * 6 + at / 4 * 3)).collect(),
                    };
                }
                view.objects = vec![art(1)];
                let outline = compile(&view, SceneLimits::default()).unwrap();
                // In front of a slope it would rise over the rim.
                let around = if kind == 1 { 0 } else { 6 };
                let lawn =
                    (-around..3 + around).flat_map(|y| (-around..4 + around).map(move |x| [x, y]));
                view.objects = (1..)
                    .zip(lawn)
                    .map(|(id, tile)| {
                        WorldObject::new(SemanticId(id), tile, 0, Anchor::Ground, grass)
                    })
                    .chain([art(0)])
                    .collect();
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                cases.push(SeamCase {
                    name: format!("{name}, zoom {zoom}, place {place}"),
                    scene: compile(&view, SceneLimits::default()).unwrap(),
                    outline,
                    margin: (3.0 * zoom).ceil() as usize,
                });
            }
        }
    }
    (resources, cases)
}

#[cfg(test)]
mod tests {
    use super::{SIZE, seam_cases};
    use crate::{ReferenceRenderer, offscreen_target};
    use tilewright_render_api::{RenderRequest, Renderer};

    #[test]
    fn large_art_has_no_seams() {
        let (resources, cases) = seam_cases();
        let mut renderer = ReferenceRenderer::new(offscreen_target(SIZE[0], SIZE[1])).unwrap();
        let mut render = |scene| {
            let resources = resources.clone();
            renderer.render(RenderRequest { scene, resources }).unwrap()
        };
        let wrong: Vec<_> = cases
            .iter()
            .filter_map(|case| {
                case.check(&render(&case.scene), &render(&case.outline))
                    .err()
            })
            .collect();
        assert!(
            wrong.is_empty(),
            "{} of {}: {wrong:#?}",
            wrong.len(),
            cases.len()
        );
    }
}
