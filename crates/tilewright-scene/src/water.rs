// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/// The pattern of [`QuadWater`] repeats after this many units along either
/// axis.
pub const WATER_REPEAT: f32 = 16.0;

/// The largest coordinate of a [`QuadWater::at`].
pub const MAXIMUM_WATER_POINT: f32 = 1_048_576.0;

/// Water over a quad's texture: soft ripples that brighten and darken it, and
/// thin glints that add white. Its transparency stays as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadWater {
    /// Where each corner lies in the pattern, whose waves are about 1 unit
    /// long. Quads that agree on a shared edge join without a seam.
    pub at: [[f32; 2]; 4],
    /// The time, from 0 to 1. 1 looks as 0 does, so it can run in a loop.
    pub time: f32,
    /// How strong the ripples are, from 0 to 1.
    pub ripple: f32,
    /// How bright the glints are, from 0 to 1.
    pub glint: f32,
}

impl QuadWater {
    pub(crate) fn valid(&self) -> bool {
        self.at
            .iter()
            .flatten()
            .all(|value| value.abs() <= MAXIMUM_WATER_POINT)
            && [self.time, self.ripple, self.glint]
                .iter()
                .all(|value| (0.0..=1.0).contains(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_have_ranges() {
        let water = QuadWater {
            at: [[0.0; 2]; 4],
            time: 1.0,
            ripple: 0.0,
            glint: 1.0,
        };
        assert!(water.valid());
        for bad in [
            QuadWater {
                at: [[0.0, f32::NAN]; 4],
                ..water
            },
            QuadWater {
                at: [[MAXIMUM_WATER_POINT * 2.0, 0.0]; 4],
                ..water
            },
            QuadWater {
                time: -0.1,
                ..water
            },
            QuadWater {
                ripple: 1.1,
                ..water
            },
            QuadWater {
                glint: f32::NAN,
                ..water
            },
        ] {
            assert!(!bad.valid(), "{bad:?}");
        }
    }
}
