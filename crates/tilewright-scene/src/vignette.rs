// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/// Widest [`Vignette`] on either axis, in pixels.
pub const MAXIMUM_VIGNETTE_RADIUS: f32 = 262_144.0;

/// Farthest a [`Vignette`]'s centre may lie from the origin on either axis, in
/// pixels.
pub const MAXIMUM_VIGNETTE_CENTER: f32 = 1_048_576.0;

/// An ellipse in which a finished scene is clear, and which fades smoothly
/// into another look around it. It comes after [`Bloom`](crate::Bloom) and
/// before [`Grade`](crate::Grade), and covers everything but
/// [`Layer::Interface`](crate::Layer::Interface) quads, which draw over it
/// unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vignette {
    /// In pixels of the viewport, which it may lie outside of.
    pub center: [f32; 2],
    /// Where the fade ends on each axis, in pixels, from 1 to
    /// [`MAXIMUM_VIGNETTE_RADIUS`].
    pub radius: [f32; 2],
    /// The share of the way to there that stays clear, 0 to 1.
    pub clear: f32,
    /// Multiplies red, green and blue outside, 0 to 1.
    pub tint: [f32; 3],
    /// How grey it is outside, 0 to 1.
    pub grayscale: f32,
}

impl Vignette {
    #[must_use]
    pub fn valid(&self) -> bool {
        let share = 0.0..=1.0;
        self.center
            .iter()
            .all(|value| value.abs() <= MAXIMUM_VIGNETTE_CENTER)
            && self
                .radius
                .iter()
                .all(|value| (1.0..=MAXIMUM_VIGNETTE_RADIUS).contains(value))
            && share.contains(&self.clear)
            && self.tint.iter().all(|value| share.contains(value))
            && share.contains(&self.grayscale)
    }
}
