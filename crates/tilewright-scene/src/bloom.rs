// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/// Largest [`Bloom::radius`], in pixels.
pub const MAXIMUM_BLOOM_RADIUS: f32 = 128.0;

/// A blurred copy of the bright parts of a scene, screened over it. It covers
/// everything but [`Layer::Interface`](crate::Layer::Interface) quads, which
/// draw over it unchanged. Its work is bounded per pixel whatever its values
/// and is not counted as raster samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bloom {
    /// How bright a pixel's strongest channel must be to spread, 0 to 1. What
    /// lies above it spreads, in the pixel's own colour.
    pub threshold: f32,
    /// How much of the blurred copy shows, 0 to 2.
    pub strength: f32,
    /// How far light spreads, in pixels, 0 to [`MAXIMUM_BLOOM_RADIUS`]. It
    /// fades smoothly to nothing about this far out.
    pub radius: f32,
}

impl Bloom {
    #[must_use]
    pub fn valid(&self) -> bool {
        (0.0..=1.0).contains(&self.threshold)
            && (0.0..=2.0).contains(&self.strength)
            && (0.0..=MAXIMUM_BLOOM_RADIUS).contains(&self.radius)
    }
}
