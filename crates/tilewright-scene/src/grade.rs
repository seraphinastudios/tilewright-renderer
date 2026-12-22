// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/// A change of colour over a finished scene, after its
/// [`Bloom`](crate::Bloom). It covers everything but
/// [`Layer::Interface`](crate::Layer::Interface) quads, which draw over it
/// unchanged. The default changes nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    /// Multiplies red, green and blue, 0 to 2, after the rest.
    pub tint: [f32; 3],
    /// How far colours stand from middle grey, 0 to 2: 0 is all grey, 1 as
    /// drawn.
    pub contrast: f32,
    /// How far colours stand from their own grey, 0 to 2: 0 is greyscale, 1
    /// as drawn.
    pub saturation: f32,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            tint: [1.0; 3],
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}

impl Grade {
    #[must_use]
    pub fn valid(&self) -> bool {
        let range = 0.0..=2.0;
        self.tint.iter().all(|value| range.contains(value))
            && range.contains(&self.contrast)
            && range.contains(&self.saturation)
    }
}
