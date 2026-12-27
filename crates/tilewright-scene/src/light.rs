// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Light a scene carries as a grid of samples, and how quads look it up.

use crate::{Error, QuadCover};
use std::{
    fmt,
    sync::{Arc, OnceLock},
};

/// Steps a light sample stores per unit of brightness: 0 is dark, this is
/// the art's own brightness, and `u16::MAX` a little over twice that. In a
/// sample's last channel it is full greyscale, and larger values count as it.
pub const LIGHT_STEPS: f32 = 32_767.0;

/// Most samples a light field may have along either side, which every
/// backend's textures can hold.
pub const MAXIMUM_LIGHT_SIDE: u32 = 2_048;

/// Most samples the tiles of a light field may have, 32 MiB. Its squares may
/// reach past them: those of a very narrow field can take up to 128 MiB.
pub const MAXIMUM_LIGHT_SAMPLES: usize = 1 << 22;

/// Most levels a light field may have.
pub const MAXIMUM_LIGHT_LEVELS: u32 = 128;

/// Tiles along a side of a [`LightSquare`].
pub const LIGHT_SQUARE: u32 = 4;

/// The light on [`LIGHT_SQUARE`] × [`LIGHT_SQUARE`] tiles of one level: the
/// ground plane and then the raised one, each row by row.
pub type LightSquare = Arc<[[u16; 4]]>;

/// Light over a rectangle of tiles, on one or more levels.
///
/// Every tile has `steps` × `steps` samples of its own, spread evenly from
/// one edge to the other, edges included. Light blends between the samples of
/// one tile only. Neighbours that agree on their shared edge blend into one
/// another; neighbours that differ there, as either side of a wall does, meet
/// in a hard edge, so light never leaks through.
///
/// Every level has two planes: light at the ground, and light high above it.
/// A quad blends between them.
///
/// A sample is red, green and blue brightness, which multiplies the art, and
/// a greyscale amount, all in [`LIGHT_STEPS`].
///
/// Fields share the squares of tiles whose light is the same, so one that is
/// like another but for a few squares costs little to make, to keep and to
/// draw. Two fields are equal if their samples are, wherever they lie.
#[derive(Clone)]
pub struct LightField {
    width: u32,
    height: u32,
    levels: u32,
    steps: u32,
    place: [i64; 2],
    /// Per level, its squares row by row, on whole squares from the origin of
    /// `place`; `None` where all samples are 0.
    squares: Vec<Option<LightSquare>>,
    /// All samples in the order of [`Self::new`], once somebody asks.
    samples: OnceLock<Vec<[u16; 4]>>,
}

impl fmt::Debug for LightField {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LightField")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("levels", &self.levels)
            .field("steps", &self.steps)
            .field("place", &self.place)
            .finish_non_exhaustive()
    }
}

impl PartialEq for LightField {
    fn eq(&self, other: &Self) -> bool {
        let size = |field: &Self| (field.size(), field.levels, field.steps);
        if size(self) != size(other) {
            return false;
        }
        let same = |pair: (&Option<LightSquare>, &Option<LightSquare>)| match pair {
            (Some(one), Some(other)) => Arc::ptr_eq(one, other),
            (one, other) => one.is_none() && other.is_none(),
        };
        self.inset() == other.inset() && self.squares.iter().zip(&other.squares).all(same)
            || self.samples() == other.samples()
    }
}

impl Eq for LightField {}

impl LightField {
    /// A field of `width` × `height` tiles with 2 to 4 `steps`. `samples`
    /// lists each level's ground plane and then its raised plane, each row by
    /// row, `width × steps` samples a row.
    ///
    /// # Errors
    /// Returns [`Error::LimitExceeded`] for a field over
    /// [`MAXIMUM_LIGHT_SIDE`], [`MAXIMUM_LIGHT_LEVELS`] or
    /// [`MAXIMUM_LIGHT_SAMPLES`], and [`Error::InvalidValue`] for any other
    /// size or a sample count that does not match it.
    #[allow(clippy::missing_panics_doc)] // Every index is within the counts checked first.
    pub fn new(
        width: u32,
        height: u32,
        levels: u32,
        steps: u32,
        samples: Vec<[u16; 4]>,
    ) -> Result<Self, Error> {
        let mut field = Self::empty([width, height], levels, steps, [0; 2])?;
        let [across, down] = [width, height].map(|side| (side * steps) as usize);
        if samples.len() != across * down * 2 * levels as usize {
            return Err(Error::InvalidValue);
        }
        let side = (LIGHT_SQUARE * steps) as usize;
        let [columns, _] = field.squares_across().map(|side| side as usize);
        let count = field.squares.len() / levels as usize;
        for (index, square) in field.squares.iter_mut().enumerate() {
            let (level, place) = (index / count, index % count);
            let [left, top] = [place % columns * side, place / columns * side];
            let width = side.min(across - left);
            let mut own = vec![[0; 4]; 2 * side * side];
            for (row, own) in own.chunks_exact_mut(side).enumerate() {
                let (plane, row) = (2 * level + row / side, top + row % side);
                if row < down {
                    let first = (plane * down + row) * across + left;
                    own[..width].copy_from_slice(&samples[first..first + width]);
                }
            }
            *square = Some(own.into());
        }
        Ok(field)
    }

    /// A field of `size` tiles, the first of them `place`, made of squares: per
    /// level those that its tiles lie on, row by row, or `None` where it is
    /// dark. A square begins at every multiple of [`LIGHT_SQUARE`] tiles from
    /// tile 0, so those at the edges may reach past the field.
    ///
    /// # Errors
    /// As [`Self::new`]. The limits count the whole squares along each side.
    pub fn from_squares(
        size: [u32; 2],
        levels: u32,
        steps: u32,
        place: [i64; 2],
        squares: Vec<Option<LightSquare>>,
    ) -> Result<Self, Error> {
        let field = Self::empty(size, levels, steps, place)?;
        let side = LIGHT_SQUARE * steps;
        let whole = |across: u32| across * side <= MAXIMUM_LIGHT_SIDE;
        if !field.squares_across().into_iter().all(whole) {
            return Err(Error::LimitExceeded);
        }
        let count = (2 * side * side) as usize;
        let mut there = squares.iter().flatten();
        if squares.len() != field.squares.len() || !there.all(|square| square.len() == count) {
            return Err(Error::InvalidValue);
        }
        Ok(Self { squares, ..field })
    }

    /// A dark field.
    fn empty(
        [width, height]: [u32; 2],
        levels: u32,
        steps: u32,
        place: [i64; 2],
    ) -> Result<Self, Error> {
        if width == 0 || height == 0 || levels == 0 || !(2..=4).contains(&steps) {
            return Err(Error::InvalidValue);
        }
        let side = |tiles: u32| {
            tiles
                .checked_mul(steps)
                .filter(|side| *side <= MAXIMUM_LIGHT_SIDE)
                .map(|side| side as usize)
        };
        side(width)
            .zip(side(height))
            .filter(|_| levels <= MAXIMUM_LIGHT_LEVELS)
            .map(|(across, down)| across * down * 2 * levels as usize)
            .filter(|count| *count <= MAXIMUM_LIGHT_SAMPLES)
            .ok_or(Error::LimitExceeded)?;
        let mut field = Self {
            width,
            height,
            levels,
            steps,
            place,
            squares: Vec::new(),
            samples: OnceLock::new(),
        };
        let [across, down] = field.squares_across();
        field.squares = vec![None; (across * down * levels) as usize];
        Ok(field)
    }

    /// Width and height in tiles.
    #[must_use]
    pub const fn size(&self) -> [u32; 2] {
        [self.width, self.height]
    }

    #[must_use]
    pub const fn levels(&self) -> u32 {
        self.levels
    }

    /// Samples along each side of a tile.
    #[must_use]
    pub const fn steps(&self) -> u32 {
        self.steps
    }

    /// The first tile, in the tiles of the world that the field is a part of.
    /// It says nothing about light: only that a square of one field may lie at
    /// the same place as one of another.
    #[must_use]
    pub const fn place(&self) -> [i64; 2] {
        self.place
    }

    /// Per level, the squares its tiles lie on, as [`Self::from_squares`] takes
    /// them.
    #[must_use]
    pub fn squares(&self) -> &[Option<LightSquare>] {
        &self.squares
    }

    /// How many squares lie along each side.
    #[must_use]
    pub fn squares_across(&self) -> [u32; 2] {
        let inset = self.inset();
        [0, 1].map(|axis| (inset[axis] + self.size()[axis]).div_ceil(LIGHT_SQUARE))
    }

    /// The tiles of the first square before the field's first.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Below the divisor.
    fn inset(&self) -> [u32; 2] {
        self.place
            .map(|first| first.rem_euclid(i64::from(LIGHT_SQUARE)) as u32)
    }

    /// One sample of a plane, of which each level has two, by its column and row
    /// on all of the field.
    ///
    /// # Panics
    /// Panics if the field has no such sample.
    #[must_use]
    pub fn sample(&self, plane: u32, at: [u32; 2]) -> [u16; 4] {
        let steps = self.steps;
        assert!(
            plane < 2 * self.levels && at[0] < self.width * steps && at[1] < self.height * steps
        );
        let (inset, side) = (self.inset(), LIGHT_SQUARE * steps);
        let [x, y] = [0, 1].map(|axis| at[axis] + inset[axis] * steps);
        let [across, down] = self.squares_across();
        let square = (plane / 2 * down + y / side) * across + x / side;
        let own = ((plane % 2) * side + y % side) * side + x % side;
        self.squares[square as usize]
            .as_ref()
            .map_or([0; 4], |square| square[own as usize])
    }

    /// Every sample, in the order [`Self::new`] takes them. A field that was made
    /// of squares lays them out when this is first called; [`Self::sample`]
    /// does not need that.
    #[must_use]
    pub fn samples(&self) -> &[[u16; 4]] {
        self.samples.get_or_init(|| {
            let [across, down] = self.size().map(|side| side * self.steps);
            let planes = 0..2 * self.levels;
            planes
                .flat_map(|plane| (0..down).map(move |y| (plane, y)))
                .flat_map(|(plane, y)| (0..across).map(move |x| self.sample(plane, [x, y])))
                .collect()
        })
    }
}

/// Where a quad takes its light from the scene's [`LightField`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadLight {
    /// The field's level.
    pub level: u16,
    /// The tiles whose light the quad may show: the first x and y, and the x
    /// and y after the last. Points outside take the nearest edge's light.
    pub tiles: [u16; 4],
    /// Per corner, x and y in tiles from the field's first corner, and the
    /// blend from the ground plane, at 0, to the raised one, at 1. They blend
    /// across the quad as [`crate::Quad::shade`] does; the last is held
    /// within 0–1 at every pixel.
    pub at: [[f32; 3]; 4],
    /// What can lie on the quad: [`QuadCover::NONE`] for nothing. Only quads
    /// that show art have any: no water, spots, lines or interface.
    pub cover: QuadCover,
}

/// Largest accepted magnitude of [`QuadLight::at`].
const MAXIMUM_AT: f32 = 65_536.0;

impl QuadLight {
    pub(crate) fn fits(&self, field: &LightField) -> bool {
        let [left, top, right, bottom] = self.tiles;
        u32::from(self.level) < field.levels
            && left < right
            && top < bottom
            && u32::from(right) <= field.width
            && u32::from(bottom) <= field.height
            && self
                .at
                .iter()
                .flatten()
                .all(|value| value.is_finite() && value.abs() <= MAXIMUM_AT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples that all differ.
    fn samples(count: usize) -> Vec<[u16; 4]> {
        let value = |index: usize| u16::try_from(index % 65_521).unwrap();
        (0..count)
            .map(|index| [value(index), value(index * 7), value(index / 65_521), 1])
            .collect()
    }

    #[test]
    fn a_field_gives_the_samples_it_was_made_of() {
        for (size, levels, steps) in [
            ([1, 1], 1, 2),
            ([5, 3], 2, 4),
            ([8, 9], 3, 3),
            ([682, 1], 1, 3),
        ] {
            let [across, down] = size.map(|side: u32| side * steps);
            let count = (across * down * 2 * levels) as usize;
            let all = samples(count);
            let field = LightField::new(size[0], size[1], levels, steps, all.clone()).unwrap();
            assert!(field.samples() == all);
            for (index, sample) in (0..).zip(&all) {
                let (plane, place) = (index / (across * down), index % (across * down));
                assert_eq!(
                    field.sample(plane, [place % across, place / across]),
                    *sample
                );
            }
            let short = LightField::new(size[0], size[1], levels, steps, all[1..].to_vec());
            assert_eq!(short, Err(Error::InvalidValue));
        }
    }

    #[test]
    fn squares_lie_on_the_worlds_and_not_on_the_fields_tiles() {
        // From tile -3 to tile 5: three squares, and two of them in part.
        let square = |light: u16| -> Option<LightSquare> {
            let tile = |index: u16| [light, index % 8 / 2, index / 8 % 8 / 2, index / 64];
            Some((0..128).map(tile).collect())
        };
        let make =
            |size, place, squares| LightField::from_squares([size, 1], 1, 2, [place, 0], squares);
        let field = make(9, -3, vec![square(1), None, square(3)]).unwrap();
        assert_eq!(field.squares_across(), [3, 1]);
        for plane in 0..2_u32 {
            for x in 0..18 {
                // The world's tile, from -4 on.
                let tile = 1 + x / 2;
                let expected = match tile / 4 {
                    1 => [0; 4],
                    square => {
                        [square + 1, tile % 4, 0, plane].map(|value| value.try_into().unwrap())
                    }
                };
                assert_eq!(field.sample(plane, [x, 0]), expected);
            }
        }
        // The same light elsewhere, laid out plainly, is the same field.
        let plain = LightField::new(9, 1, 1, 2, field.samples().to_vec()).unwrap();
        assert!(field == plain && field.place() != plain.place());
        assert!(field != make(9, -3, vec![square(1), None, square(4)]).unwrap());
        // A square that is left out is as dark as one of zeros, and as no other.
        let [dark, zeros] =
            [None, Some(vec![[0; 4]; 128].into())].map(|square| make(4, 0, vec![square]).unwrap());
        let lit = make(4, 0, vec![square(1)]).unwrap();
        assert!(dark == zeros && dark != lit && lit != dark);
        // Other tiles of one square have other light.
        let one = square(1);
        let [first, second] = [0, 1].map(|place| make(1, place, vec![one.clone()]).unwrap());
        assert!(first != second);

        assert_eq!(make(9, -4, vec![None; 2]), Err(Error::InvalidValue));
        let small = Some(vec![[0; 4]; 127].into());
        assert_eq!(make(1, 0, vec![small]), Err(Error::InvalidValue));
        // A side that only fits without the rest of its squares.
        assert!(make(1_024, 0, vec![None; 256]).is_ok());
        assert_eq!(make(1_024, 1, vec![None; 257]), Err(Error::LimitExceeded));
    }

    #[test]
    #[should_panic(expected = "assertion failed")]
    fn a_field_has_no_samples_past_its_tiles() {
        // The square has more columns than the field's one tile.
        let square = Some(vec![[1; 4]; 128].into());
        let field = LightField::from_squares([1, 1], 1, 2, [0; 2], vec![square]).unwrap();
        let _ = field.sample(0, [2, 0]);
    }
}
