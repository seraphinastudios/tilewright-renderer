// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Slope shading and cliff faces: what gives stretched terrain its form.

use crate::{Anchor, AnimationFrame, Projection, Projector, TextureRef, WorldObject, WorldView};
use tilewright_scene::{MAXIMUM_SHADE, TextureRect};

/// Shades ground by how its slope faces a distant light. Level ground keeps
/// its brightness; slopes towards the light brighten and slopes away darken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlopeLight {
    /// 0, the default, shades nothing; 1 shades fully.
    pub strength: f32,
    /// Where the light comes from, along the tile x and y axes and up. Its
    /// length does not matter, and it must come from above.
    pub toward: [f32; 3],
}

impl Default for SlopeLight {
    /// Off, and once `strength` is set, from the left of an isometric view.
    fn default() -> Self {
        Self {
            strength: 0.0,
            toward: [-0.5, 0.5, 1.0],
        }
    }
}

impl SlopeLight {
    pub(crate) fn valid(&self) -> bool {
        (0.0..=1.0).contains(&self.strength)
            && self.toward.iter().all(|value| value.is_finite())
            && self.toward[2] > 0.0
    }

    /// The brightness of a surface with this normal, whose length does not
    /// matter; exactly 1 for level ground.
    #[allow(clippy::cast_possible_truncation, clippy::manual_clamp)]
    fn shade(&self, normal: [f64; 3]) -> f32 {
        let toward = self.toward.map(f64::from);
        let length = normal.iter().map(|value| value * value).sum::<f64>().sqrt();
        let facing: f64 = normal.iter().zip(toward).map(|(a, b)| a * b).sum();
        let light = (facing / (length * toward[2])).max(0.0);
        // Not `clamp`: see `Projector::raster_estimate`.
        (1.0 + f64::from(self.strength) * (light - 1.0))
            .max(0.0)
            .min(f64::from(MAXIMUM_SHADE)) as f32
    }
}

/// The art of the cliff faces under a ground tile. A face covers the drop
/// where the tile's edge ends higher than the neighbour in front of it, once
/// across the edge and repeating downwards from the top.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CliffArt {
    pub texture: TextureRef,
    /// The part of the texture to use; `None` uses all of it.
    pub rect: Option<TextureRect>,
}

impl CliffArt {
    pub(crate) const fn frame(&self) -> AnimationFrame {
        AnimationFrame {
            texture: self.texture,
            rect: self.rect,
            millis: 0,
        }
    }
}

/// Most times a face's art repeats downwards; it stretches on taller faces.
pub(crate) const MAXIMUM_FACE_ROWS: u16 = 64;

/// One row of a cliff face: corners in world pixels, top left first and
/// clockwise, and their texture coordinates.
pub(crate) struct FaceRow {
    pub corners: [[f64; 2]; 4],
    pub uvs: [[f32; 2]; 4],
}

/// A drop in front of a tile, seen from the front.
pub(crate) struct Face {
    /// Its top left and top right corners in world pixels.
    top: [[f64; 2]; 2],
    /// How far each side drops, in world pixels, with the overlap.
    drop: [f64; 2],
    /// World pixels one repeat of the art covers.
    repeat: f64,
    pub rows: u16,
    pub shade: f32,
}

impl Face {
    fn new(top: [[f64; 2]; 2], drop: [f64; 2], overlap: f64, art: f64, shade: f32) -> Option<Self> {
        if drop.iter().all(|drop| *drop <= 0.0) {
            return None;
        }
        // The face reaches a little under the ground above and in front of
        // it, which draw over it, so no gap opens along the edges.
        let drop = drop.map(|drop| drop.max(0.0) + 2.0 * overlap);
        let deepest = drop[0].max(drop[1]);
        let repeat = art.max(deepest / f64::from(MAXIMUM_FACE_ROWS));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rows = (deepest / repeat).ceil().min(f64::from(MAXIMUM_FACE_ROWS)) as u16;
        Some(Self {
            top: top.map(|[x, y]| [x, y - overlap]),
            drop,
            repeat,
            rows,
            shade,
        })
    }

    /// Row `index`, from the top. Each side of a row ends where its drop
    /// does, so rows meet exactly and fill the face whatever its slant.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn row(&self, index: u16) -> FaceRow {
        let start = f64::from(index) * self.repeat;
        let side = |side: usize, u: f32, below: f64| {
            let depth = (start + below).min(self.drop[side]);
            let [x, y] = self.top[side];
            let v = ((depth - start) / self.repeat).max(0.0);
            ([x, y + depth], [u, v as f32])
        };
        let corners = [
            side(0, 0.0, 0.0),
            side(1, 1.0, 0.0),
            side(1, 1.0, self.repeat),
            side(0, 0.0, self.repeat),
        ];
        FaceRow {
            corners: corners.map(|corner| corner.0),
            uvs: corners.map(|corner| corner.1),
        }
    }
}

impl Projector {
    /// The brightness of ground art's four corners, clockwise from its
    /// tile's x and y, or `None` if nothing shades it. Tiles that blend
    /// across a corner find the same slope there, so shading runs on from
    /// one to the next; across a cliff each side keeps its own.
    #[allow(clippy::float_cmp)]
    pub(crate) fn corner_shades(&self, view: &WorldView, object: &WorldObject) -> Option<[f32; 4]> {
        if view.slope_light.strength <= 0.0 || !self.stretch.enabled {
            return None;
        }
        let (heights, _) = Self::terrain(view, object);
        let [x, y] = object.tile;
        let own = heights.get(x, y).unwrap_or(0);
        let [across, down] = object.footprint.map(i64::from);
        // The length of a tile's side on the ground, in world pixels.
        let side = match self.projection {
            Projection::Isometric { tile_width, .. } => {
                f64::from(tile_width) * std::f64::consts::FRAC_1_SQRT_2
            }
            Projection::TopDown { tile_size } => f64::from(tile_size),
        };
        let steepness = f64::from(self.stretch.pixels_per_unit) / side;
        let shades = [[0, 0], [across, 0], [across, down], [0, down]].map(|[dx, dy]| {
            let height = |east: i64, south: i64| {
                heights
                    .get(x + dx + east, y + dy + south)
                    .filter(|height| self.blends(*height, own))
                    .map_or(f64::from(own), f64::from)
            };
            let (north_west, north_east) = (height(-1, -1), height(0, -1));
            let (south_west, south_east) = (height(-1, 0), height(0, 0));
            let along_x = (north_east + south_east - north_west - south_west) / 2.0;
            let along_y = (south_west + south_east - north_west - north_east) / 2.0;
            view.slope_light
                .shade([-along_x * steepness, -along_y * steepness, 1.0])
        });
        shades.iter().any(|shade| *shade != 1.0).then_some(shades)
    }

    /// The cliff faces under a ground tile that names their art, left first.
    pub(crate) fn faces(&self, view: &WorldView, object: &WorldObject) -> [Option<Face>; 2] {
        let Some(cliff) = object.cliff.filter(|_| object.anchor == Anchor::Ground) else {
            return [None, None];
        };
        let (heights, elevation) = Self::terrain(view, object);
        let [x, y] = object.tile;
        let own = heights.get(x, y).unwrap_or(0);
        let art = f64::from(cliff.frame().size().1);
        let ppu = f64::from(self.stretch.pixels_per_unit);
        // Under the ground's edges, which snap to whole screen pixels.
        let overlap = (1.0 / self.zoom).max(1.0);
        let face = |tile: [i64; 2], ends: [[i64; 2]; 2], isometric: bool, normal: [f64; 3]| {
            let next = heights.get(tile[0], tile[1])?;
            let height = |corner: [i64; 2], of: i32| {
                if isometric {
                    self.corner_height(heights, corner, of)
                } else {
                    f64::from(of)
                }
            };
            let tops = ends.map(|corner| height(corner, own));
            let drop: [f64; 2] =
                std::array::from_fn(|end| (tops[end] - height(ends[end], next)) * ppu);
            #[allow(clippy::cast_precision_loss)]
            let top = std::array::from_fn(|end| {
                let [u, v] = ends[end].map(|value| value as f64);
                self.world(u, v, tops[end] + elevation)
            });
            let shade = if view.slope_light.strength > 0.0 {
                view.slope_light.shade(normal)
            } else {
                1.0
            };
            Face::new(top, drop, overlap, art, shade)
        };
        let (west, south, east) = ([x, y + 1], [x + 1, y + 1], [x + 1, y]);
        match self.projection {
            Projection::Isometric { .. } => [
                face([x, y + 1], [west, south], true, [0.0, 1.0, 0.0]),
                face([x + 1, y], [south, east], true, [1.0, 0.0, 0.0]),
            ],
            Projection::TopDown { .. } => [
                face([x, y + 1], [west, south], false, [0.0, 1.0, 0.0]),
                None,
            ],
        }
    }

    /// Whether a neighbour's height blends into the corners of a tile.
    pub(crate) fn blends(&self, height: i32, own: i32) -> bool {
        self.stretch.cliff_threshold.is_none_or(|threshold| {
            (i64::from(height) - i64::from(own)).abs() <= i64::from(threshold)
        })
    }
}
