// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Slope shading and cliff faces: what gives stretched terrain its form.

use crate::{
    Anchor, AnimationFrame, Projection, Projector, TextureRef, WorldObject, WorldView,
    surfaces::Terrain,
};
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
            pivot: None,
        }
    }
}

/// Most times a face's art repeats downwards; it stretches on taller faces.
pub(crate) const MAXIMUM_FACE_ROWS: u16 = 64;

/// Most quads one face becomes: the row where its lower side ends takes two.
pub(crate) const MAXIMUM_FACE_PARTS: u16 = MAXIMUM_FACE_ROWS + 1;

/// One quad of a cliff face. Each point is how far along the face it lies,
/// from 0 at its left side to 1 at its right, and its depth under the top
/// edge there, in world pixels.
pub(crate) struct FacePiece {
    pub points: [[f64; 2]; 4],
    pub uvs: [[f32; 2]; 4],
}

/// A drop in front of a tile, seen from the front.
pub(crate) struct Face {
    /// Its top left and top right corners in world pixels.
    pub top: [[f64; 2]; 2],
    /// How far each side drops, in world pixels, with the overlap.
    drop: [f64; 2],
    /// World pixels one repeat of the art covers.
    repeat: f64,
    rows: u16,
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

    /// The face's quads, from the top. Each row is a level band of the art,
    /// cut off along the face's bottom edge, so courses run straight whatever
    /// the edge's slant. Pieces share whole edges, so nothing opens between
    /// them.
    #[allow(clippy::manual_clamp)]
    pub(crate) fn pieces(&self) -> impl Iterator<Item = FacePiece> + '_ {
        // Worked out from the side that drops less, and turned round after.
        let turned = self.drop[0] > self.drop[1];
        let [low, high] = [
            self.drop[usize::from(turned)],
            self.drop[usize::from(!turned)],
        ];
        // How far along the bottom edge reaches a depth between the two.
        let reaches = move |depth: f64| ((depth - low) / (high - low)).max(0.0).min(1.0);
        (0..self.rows).flat_map(move |row| {
            let start = f64::from(row) * self.repeat;
            let end = start + self.repeat;
            let piece = |points: [[f64; 2]; 4]| {
                let points =
                    points.map(|[along, depth]| [if turned { 1.0 - along } else { along }, depth]);
                #[allow(clippy::cast_possible_truncation)]
                let uvs = points
                    .map(|[along, depth]| [along as f32, ((depth - start) / self.repeat) as f32]);
                FacePiece { points, uvs }
            };
            let from = if low < start { reaches(start) } else { 0.0 };
            let bottom = if low >= end {
                [0.0, end]
            } else if high > end {
                [reaches(end), end]
            } else if low < start {
                [from, start]
            } else {
                [0.0, low]
            };
            let band = piece([[from, start], [1.0, start], [1.0, end.min(high)], bottom]);
            // Where the bottom edge leaves both the side and the band, a
            // corner is left.
            let corner = (low >= start && low < end && high > end)
                .then(|| piece([[0.0, start], bottom, [0.0, low], [0.0, start]]));
            [Some(band), corner].into_iter().flatten()
        })
    }
}

impl Projector {
    /// The brightness of ground art's four corners, clockwise from its
    /// tile's x and y, or `None` if nothing shades it. Tiles that blend
    /// with the same neighbours at a corner find the same slope there, so
    /// shading runs on from one to the next; across a cliff each side keeps
    /// its own.
    #[cfg(test)]
    pub(crate) fn corner_shades(&self, view: &WorldView, object: &WorldObject) -> Option<[f32; 4]> {
        self.corner_shades_at(view, object, object.tile, object.footprint)
    }

    /// The same for part of its footprint.
    #[allow(clippy::float_cmp)]
    pub(crate) fn corner_shades_at(
        &self,
        view: &WorldView,
        object: &WorldObject,
        [x, y]: [i64; 2],
        footprint: [u16; 2],
    ) -> Option<[f32; 4]> {
        if view.slope_light.strength <= 0.0 || !self.stretch.enabled {
            return None;
        }
        let terrain = Terrain::of(view, object);
        let own = terrain.heights.get(x, y).unwrap_or(0);
        let [across, down] = footprint.map(i64::from);
        // The length of a tile's side on the ground, in world pixels.
        let side = match self.projection {
            Projection::Isometric { tile_width, .. } => {
                f64::from(tile_width) * std::f64::consts::FRAC_1_SQRT_2
            }
            Projection::TopDown { tile_size } => f64::from(tile_size),
        };
        let steepness = f64::from(self.stretch.pixels_per_unit) / side;
        // Most ground is level.
        if footprint == [1, 1] && terrain.heights.level_around([x, y], own) {
            let shade = view.slope_light.shade([-0.0, -0.0, 1.0]);
            return (shade != 1.0).then_some([shade; 4]);
        }
        let shades = [[0, 0], [across, 0], [across, down], [0, down]].map(|[dx, dy]| {
            // Only slopes between two tiles that blend here count, so every
            // tile that blends with the same neighbours finds the same one,
            // beside a cliff, a hole or the field's edge too. Tiles linked
            // only through others have a cliff between them, not a slope.
            let inside = [x + (dx - 1).max(0), y + (dy - 1).max(0)];
            let [north_west, north_east, south_west, south_east] =
                self.around(terrain, [x + dx, y + dy], inside, own);
            let slope = |pairs: [[Option<i32>; 2]; 2]| {
                let mut slopes = pairs.into_iter().filter_map(|[from, to]| {
                    let (from, to) = (from?, to?);
                    (!self.stretch.linked_corners || self.blends(from, to))
                        .then(|| f64::from(to) - f64::from(from))
                });
                match (slopes.next(), slopes.next()) {
                    (Some(first), Some(second)) => f64::midpoint(first, second),
                    (Some(only), None) => only,
                    _ => 0.0,
                }
            };
            let along_x = slope([[north_west, north_east], [south_west, south_east]]);
            let along_y = slope([[north_west, south_west], [north_east, south_east]]);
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
        let terrain = Terrain::of(view, object);
        let [x, y] = object.tile;
        let own = terrain.heights.get(x, y).unwrap_or(0);
        let art = f64::from(cliff.frame().size().1);
        let ppu = f64::from(self.stretch.pixels_per_unit);
        // Under the ground's edges, which snap to whole screen pixels.
        let overlap = (1.0 / self.zoom).max(1.0);
        let face = |tile: [i64; 2], ends: [[i64; 2]; 2], isometric: bool, normal: [f64; 3]| {
            let next = terrain.heights.get(tile[0], tile[1])?;
            let height = |corner: [i64; 2], tile: [i64; 2], of: i32| {
                if isometric {
                    self.corner_height(terrain, corner, tile, of)
                } else {
                    f64::from(of)
                }
            };
            let tops = ends.map(|corner| height(corner, object.tile, own));
            let drop: [f64; 2] =
                std::array::from_fn(|end| (tops[end] - height(ends[end], tile, next)) * ppu);
            #[allow(clippy::cast_precision_loss)]
            let top = std::array::from_fn(|end| {
                let [u, v] = ends[end].map(|value| value as f64);
                self.world(u, v, tops[end] + terrain.elevation)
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

    /// The heights that `tile`, which is `own` high, lets shape one of its
    /// corners: those of the four tiles around it, row by row, without the
    /// ones that do not blend.
    pub(crate) fn around(
        &self,
        terrain: Terrain<'_>,
        corner: [i64; 2],
        tile: [i64; 2],
        own: i32,
    ) -> [Option<i32>; 4] {
        let tiles = [[-1, -1], [0, -1], [-1, 0], [0, 0]]
            .map(|[east, south]| [corner[0] + east, corner[1] + south]);
        let found = tiles.map(|[x, y]| terrain.heights.get(x, y));
        if !self.stretch.linked_corners {
            return found.map(|height| height.filter(|height| self.blends(*height, own)));
        }
        // Outside a level's field, ground may lie at height 0; in a hole, none
        // does.
        let links: [Option<i32>; 4] = std::array::from_fn(|index| {
            let [x, y] = tiles[index];
            let beyond = || terrain.open && terrain.heights.index(x, y).is_none();
            found[index].or_else(|| beyond().then_some(0))
        });
        let mut linked = tiles.map(|other| other == tile);
        // The furthest tile is three links away, and a round finds at least one.
        for _ in 0..3 {
            for (from, to) in [(0, 1), (1, 3), (3, 2), (2, 0)] {
                if let (Some(a), Some(b)) = (links[from], links[to])
                    && self.blends(a, b)
                {
                    let either = linked[from] || linked[to];
                    (linked[from], linked[to]) = (either, either);
                }
            }
        }
        std::array::from_fn(|index| found[index].filter(|_| linked[index]))
    }
}
