// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Light a scene carries as a grid of samples, and how quads look it up.

use crate::Error;

/// Steps a light sample stores per unit of brightness: 0 is dark, this is
/// the art's own brightness, and `u16::MAX` a little over twice that. In a
/// sample's last channel it is full greyscale, and larger values count as it.
pub const LIGHT_STEPS: f32 = 32_767.0;

/// Most samples a light field may have along either side, which every
/// backend's textures can hold.
pub const MAXIMUM_LIGHT_SIDE: u32 = 2_048;

/// Most samples a light field may hold.
pub const MAXIMUM_LIGHT_SAMPLES: usize = 1 << 21;

/// Most levels a light field may have.
pub const MAXIMUM_LIGHT_LEVELS: u32 = 128;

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
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LightField {
    width: u32,
    height: u32,
    levels: u32,
    steps: u32,
    samples: Vec<[u16; 4]>,
}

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
    pub fn new(
        width: u32,
        height: u32,
        levels: u32,
        steps: u32,
        samples: Vec<[u16; 4]>,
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
        let count = side(width)
            .zip(side(height))
            .filter(|_| levels <= MAXIMUM_LIGHT_LEVELS)
            .map(|(across, down)| across * down * 2 * levels as usize)
            .filter(|count| *count <= MAXIMUM_LIGHT_SAMPLES)
            .ok_or(Error::LimitExceeded)?;
        if samples.len() != count {
            return Err(Error::InvalidValue);
        }
        Ok(Self {
            width,
            height,
            levels,
            steps,
            samples,
        })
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

    /// Every sample, in the order [`Self::new`] takes them.
    #[must_use]
    pub fn samples(&self) -> &[[u16; 4]] {
        &self.samples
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
