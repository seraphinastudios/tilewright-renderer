// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Isometric art over several tiles, which draws in parts, each at the place of
//! the tile it stands on.
//!
//! Standing art falls into upright strips half a tile wide, as half of a tile
//! is what one of the two front sides of a footprint shows on screen. Each
//! sorts at the front tile of its strip. Ground falls into its tiles.

use crate::{
    Anchor, Error, Projection, Projector, WorldObject, WorldView, levels,
    storeys::{MAXIMUM_PIECES, Point, clip, clip_by, flat, piece, reaches},
};
use tilewright_scene::Quad;

/// Most tiles that isometric ground may cover.
pub const MAXIMUM_GROUND_TILES: u32 = 256;

/// Most strips to either side that sort on their own; those further out sort
/// with the last one.
const MAXIMUM_STRIPS: f64 = 64.0;

/// Most quads that a strip of one quad turns into, for pictures and for faces,
/// whose two triangles may be cut on their own.
const SPLIT_PIECES: [usize; 2] = [9, 18];

/// Most quads one tile of ground of several tiles takes if it is level, and
/// if it is a mesh.
pub(crate) const TILE_QUADS: [usize; 2] = [10, 96];

/// Part numbers set aside for each tile.
const TILE_PARTS: u16 = 127;

/// How far the lines between the tiles of one picture keep off the middle of
/// pixels, which they would run through at 2:1, in tiles.
const TILE_TIE_OFFSET: f64 = 1.0 / 1_024.0;

/// Which part of an object a draw shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Part {
    Whole,
    /// Standing art above the front side `side` of a footprint, left or right,
    /// this many tiles from the front one. The first strip shows both sides.
    Strip(usize, u16),
    /// The last pixels of such a strip above the ground in front of it, which
    /// ends in steps that reach over them. They draw right after it, before
    /// whoever stands there.
    Band(usize, u16),
    /// What lies in front of all that the strips of art to stand on draw after.
    Low,
    /// Only the last pixels under one floor: on which side of the object's
    /// front it lies, how many tiles from the front one, and its index.
    LastPixels(usize, u16, u32),
    /// Ground on this tile of the footprint.
    Tile([u16; 2]),
}

/// How standing art over several tiles falls into strips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Strips {
    /// How many to the left and to the right of the front corner.
    pub counts: [u16; 2],
    footprint: [u16; 2],
    pub underfoot: bool,
}

impl Strips {
    /// How many diagonals behind the footprint's front a strip sorts. What
    /// others stand on sorts one further back than its front tile, where there
    /// is another tile behind that, and so before who stands there.
    pub fn behind(&self, side: usize, slot: u16) -> u16 {
        let further = slot == 0 || slot + 1 < self.footprint[side];
        slot + u16::from(self.underfoot && further)
    }

    /// Every part, each a draw.
    pub fn parts(self) -> impl Iterator<Item = Part> {
        let low = self.underfoot.then_some(Part::Low);
        let sides = [0, 1]
            .into_iter()
            .flat_map(move |side| (1..self.counts[side]).map(move |slot| (side, slot)));
        let strips = [(0, 0)].into_iter().chain(sides);
        strips
            .flat_map(move |(side, slot)| {
                let band = self.behind(side, slot) > 0;
                [
                    Some(Part::Strip(side, slot)),
                    band.then_some(Part::Band(side, slot)),
                ]
            })
            .flatten()
            .chain(low)
    }
}

/// The strips of a view's objects, by ascending object.
pub(crate) type AllStrips = Vec<(u32, Strips)>;

pub(crate) fn find(strips: &AllStrips, object: u32) -> Option<Strips> {
    let index = strips.binary_search_by_key(&object, |(index, _)| *index);
    index.ok().map(|index| strips[index].1)
}

/// The draws of one object, without repeats and last pixels.
pub(crate) fn parts(
    projector: &Projector,
    object: &WorldObject,
    strips: Option<Strips>,
) -> Vec<Part> {
    if let Some(strips) = strips {
        return strips.parts().collect();
    }
    if projector.tiled(object) {
        let [across, down] = object.footprint;
        let tiles = (0..down).flat_map(|y| (0..across).map(move |x| Part::Tile([x, y])));
        return tiles.collect();
    }
    vec![Part::Whole]
}

/// The number of a tile of large ground, row by row; 0 for all else.
pub(crate) fn number(object: &WorldObject, part: Part) -> usize {
    match part {
        Part::Tile([x, y]) if object.anchor == Anchor::Ground => {
            usize::from(y) * usize::from(object.footprint[0]) + usize::from(x)
        }
        _ => 0,
    }
}

/// The tile a part sorts at, and how many diagonals further back.
pub(crate) fn place(object: &WorldObject, part: Part, strips: Option<Strips>) -> ([i64; 2], i64) {
    let [x, y] = object.tile;
    let [across, down] = object.footprint.map(i64::from);
    let front = [x + across - 1, y + down - 1];
    match part {
        Part::Strip(side, slot) | Part::Band(side, slot) => {
            let mut tile = front;
            tile[side] -= i64::from(slot);
            let behind = strips.map_or(slot, |strips| strips.behind(side, slot));
            let later = i64::from(matches!(part, Part::Band(..)));
            (tile, i64::from(behind - slot) - later)
        }
        Part::Tile([a, b]) => ([x + i64::from(a), y + i64::from(b)], 0),
        Part::Whole | Part::Low | Part::LastPixels(..) => (front, 0),
    }
}

impl Projector {
    /// Whether an object is ground that draws tile by tile.
    pub(crate) fn tiled(&self, object: &WorldObject) -> bool {
        object.anchor == Anchor::Ground
            && object.footprint != [1, 1]
            && matches!(self.projection, Projection::Isometric { .. })
    }

    /// The strips of standing art over several tiles, or `None` if it draws at
    /// one place: because it covers one tile, is no wider than its front one
    /// or would fall into more pieces than there are part numbers for.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        clippy::manual_clamp
    )]
    pub(crate) fn strips_of(&self, view: &WorldView, object: &WorldObject) -> Option<Strips> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return None;
        };
        if object.footprint == [1, 1] || object.anchor != Anchor::Standing {
            return None;
        }
        let half = f64::from(tile_width) / 2.0;
        let margin = 2.0 / self.zoom;
        let mut counts = [1.0_f64; 2];
        let mut strips = 0.0;
        for reach in reaches(self, view, object) {
            let [left, right] = [margin - reach.across[0], reach.across[1] + margin]
                .map(|reach| (reach / half).ceil());
            counts = [counts[0].max(left), counts[1].max(right)];
            strips += (left + right + 1.0).max(0.0) * reach.quads as f64;
        }
        let counts = std::array::from_fn(|side| {
            let most = f64::from(object.footprint[side]).min(MAXIMUM_STRIPS);
            counts[side].min(most) as u16
        });
        let pieces = SPLIT_PIECES[usize::from(!object.faces.is_empty())];
        let fits = strips <= (MAXIMUM_PIECES[0] / pieces) as f64;
        (fits && (counts != [1, 1] || object.underfoot)).then_some(Strips {
            counts,
            footprint: object.footprint,
            underfoot: object.underfoot,
        })
    }

    /// Where the lines between the tiles of large ground lie. Level art ends in
    /// whole pixels half of one above the corners of its tile; bent art lies on
    /// the corners, and what lies under it reaches a little over them.
    pub(crate) fn seams(&self, view: &WorldView, object: &WorldObject) -> Seams {
        let level = levels::tiles(object).all(|tile| Self::level_ground(view, object, tile));
        let pixel = self.last_pixel() / self.zoom;
        if level {
            return Seams {
                level,
                down: 0.0,
                band: pixel,
                corner: 0.0,
            };
        }
        Seams {
            level,
            down: 0.5,
            band: 4.0 * pixel,
            corner: 2.0 * pixel,
        }
    }

    /// Adds one piece of a tile of ground: the part of a quad on it. What
    /// reaches past the footprint goes with the tile beside it. `at` gives the
    /// place of each corner in tiles of the footprint, `art_pixel` how much of a
    /// tile an art pixel down is.
    #[allow(clippy::too_many_arguments, clippy::large_types_passed_by_value)]
    pub(crate) fn push_tile(
        &self,
        object: &WorldObject,
        (tile, piece_of): ([u16; 2], TilePiece),
        (seams, art_pixel): (Seams, f64),
        at: [[f64; 2]; 4],
        next: &mut u16,
        mut quads: Option<&mut Vec<Quad>>,
        quad: Quad,
        corners: [[f64; 2]; 4],
        span: [f64; 2],
    ) -> Result<u64, Error> {
        self.push(None, quad, corners, span, true)?;
        // Fits, as ground covers a limited number of tiles.
        #[allow(clippy::cast_possible_truncation)]
        let first =
            (tile[0] + tile[1] * object.footprint[0]) * TILE_PARTS + PIECE_PARTS[piece_of as usize];
        // The mesh of a bent tile has its lines there.
        let sides = if seams.level {
            piece_of.sides(tile, object.footprint, seams, art_pixel)
        } else {
            Vec::new()
        };
        let mut cost = 0_u64;
        let halves: &[&[usize]] = if flat(&quad, corners) {
            &[&[0, 1, 2, 3]]
        } else {
            &[&[0, 1, 2], &[0, 2, 3]]
        };
        for half in halves {
            let mut shape: Vec<Point> = half
                .iter()
                .map(|corner| Point::corner(at, *corner))
                .collect();
            for ([x, y], from) in &sides {
                clip(&mut shape, |at| x * at[0] + y * at[1] - from);
            }
            // The mesh of a tile at the rim goes on past the art.
            if !seams.level {
                let uvs = quad.uvs.map(|uv| uv.map(f64::from));
                for axis in 0..2 {
                    clip_by(&mut shape, |point| point.of(uvs)[axis]);
                    clip_by(&mut shape, |point| 1.0 - point.of(uvs)[axis]);
                }
            }
            // Sizes come from the art where it is level, as its corners move
            // to whole pixels.
            let sized = |point: Point| {
                if seams.level {
                    let [x, y] = point.at.map(|at| at / art_pixel * self.zoom);
                    [x - y, f64::midpoint(x, y)]
                } else {
                    point.of(corners)
                }
            };
            for start in (1..shape.len().saturating_sub(1)).step_by(2) {
                let last = (start + 2).min(shape.len() - 1);
                let points = [0, start, start + 1, last].map(|index| shape[index]);
                let part = quad.part & 0x8000 | (first + *next);
                *next += 1;
                // Not a little more in one place than in another by rounding.
                let span = crate::span_of(&points.map(sized))
                    .map(|extent| (extent * 1024.0).round() / 1024.0 + 1.0);
                let at = points.map(|point| point.of(corners));
                let quads = quads.as_deref_mut();
                let samples = self.push(quads, piece(&quad, part, points), at, span, true)?;
                cost = cost.saturating_add(samples);
            }
        }
        Ok(cost)
    }
}

/// See [`Projector::seams`]; all in art pixels.
#[derive(Clone, Copy)]
pub(crate) struct Seams {
    /// Whether all of it is as high, and so is the ground around.
    pub level: bool,
    /// How far below the point `at` counts from the lines lie.
    pub down: f64,
    /// How much of a tile draws with the one in front, and at its front corner
    /// with the one in front of both.
    band: f64,
    corner: f64,
}

/// A piece of a tile of large ground. Ground under it ends in steps, which on
/// the next diagonal draw over the last pixels of this one. These therefore
/// draw with the tile in front of them, and nothing draws twice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TilePiece {
    Rest,
    East,
    South,
    Corner,
}

/// The first part number of each piece.
const PIECE_PARTS: [u16; 4] = [0, 88, 102, 116];

impl TilePiece {
    /// What a tile's draw shows: its own and those behind it.
    pub fn drawn_with([x, y]: [u16; 2]) -> impl Iterator<Item = ([u16; 2], Self)> {
        let west = x.checked_sub(1);
        let north = y.checked_sub(1);
        [
            Some(([x, y], Self::Rest)),
            west.map(|west| ([west, y], Self::East)),
            north.map(|north| ([x, north], Self::South)),
            west.zip(north)
                .map(|(west, north)| ([west, north], Self::Corner)),
        ]
        .into_iter()
        .flatten()
    }

    /// Lines of the mesh of a bent tile along one axis, from 0 to 1. The same
    /// for all tiles, so that no corner of one lies on the edge of another.
    pub fn lines(seams: Seams, art_pixel: f64) -> [f64; 6] {
        let band = (seams.band * art_pixel).min(0.2);
        [0.0, 0.25, 0.5, 0.75, 1.0 - band, 1.0]
    }

    /// Which corners of a cell of that mesh, from the back to the right, this
    /// piece shows. The cell at the front corner falls into two triangles.
    pub fn of_cell(
        self,
        middle: [f64; 2],
        tile: [u16; 2],
        footprint: [u16; 2],
        lines: [f64; 6],
    ) -> Option<[usize; 4]> {
        let past = |axis: usize| tile[axis] + 1 < footprint[axis] && middle[axis] > lines[4];
        let whole = [0, 1, 2, 3];
        match ([past(0), past(1)], self) {
            ([true, true], Self::Corner) => Some([1, 2, 3, 3]),
            ([true, true], Self::East) => Some([0, 1, 3, 3]),
            ([true, false], Self::East)
            | ([false, true], Self::South)
            | ([false, false], Self::Rest) => Some(whole),
            _ => None,
        }
    }

    /// The lines around it: how much each axis counts, and from which value on.
    fn sides(
        self,
        tile: [u16; 2],
        footprint: [u16; 2],
        seams: Seams,
        art_pixel: f64,
    ) -> Vec<([f64; 2], f64)> {
        let near = tile.map(|tile| f64::from(tile) - TILE_TIE_OFFSET);
        let more = [0, 1].map(|axis| tile[axis] + 1 < footprint[axis]);
        let far = near.map(|near| near + 1.0);
        let band = seams.band * art_pixel;
        let corner = far[0] + far[1] - 2.0 * seams.corner * art_pixel;
        let axes = [[1.0, 0.0], [0.0, 1.0]];
        let back = |axis: usize| axes[axis].map(|part: f64| -part);
        let mut sides = Vec::new();
        for axis in 0..2 {
            if tile[axis] > 0 {
                sides.push((axes[axis], near[axis]));
            }
            if more[axis] {
                let kept = if self == Self::Rest { band } else { 0.0 };
                sides.push((back(axis), kept - far[axis]));
            }
        }
        let front = match self {
            Self::Rest => return sides,
            Self::Corner => {
                sides.push(([1.0, 1.0], corner));
                return sides;
            }
            Self::East => 0,
            Self::South => 1,
        };
        sides.push((axes[front], far[front] - band));
        if more == [true; 2] {
            // The two bands meet above the front corner.
            let way = if front == 0 { [1.0, -1.0] } else { [-1.0, 1.0] };
            sides.push((way, way[0] * near[0] + way[1] * near[1]));
            sides.push(([-1.0, -1.0], -corner));
        }
        sides
    }
}
