// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A soft ellipse in whole numbers, so every renderer gets the same result
//! from the same picture.

use crate::GradeMatrix;
use tilewright_scene::{Grade, Vignette};

/// Parts of a pixel in which the ellipse is placed.
const PARTS: f64 = 16.0;

/// What renderers compute a [`Vignette`] from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VignetteKernel {
    /// The middle, in sixteenths of a pixel.
    pub center: [i32; 2],
    /// The radius on each axis, in sixteenths of a pixel.
    pub radius: [u32; 2],
    /// Turns sixteenths of a pixel into 4,096ths of the radius, in 65,536ths;
    /// rounded up, so that the radius itself reaches all of them.
    pub scale: [u32; 2],
    /// Where the fade begins, in 4,096ths of the radius, less than all of them.
    pub clear: u32,
    /// For red, green and blue outside, how much of each 8-bit channel of the
    /// picture it takes, in 4,096ths.
    pub rows: [[u32; 3]; 3],
}

impl VignetteKernel {
    /// The kernel of a valid vignette.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(vignette: &Vignette) -> Self {
        let radius = vignette
            .radius
            .map(|value| (f64::from(value) * PARTS).round() as u32);
        let matrix = GradeMatrix::new(&Grade {
            tint: vignette.tint,
            contrast: 1.0,
            saturation: 1.0 - vignette.grayscale,
        });
        Self {
            center: vignette
                .center
                .map(|value| (f64::from(value) * PARTS).round() as i32),
            radius,
            scale: radius.map(|value| (1_u32 << 28).div_ceil(value)),
            clear: ((f64::from(vignette.clear) * 4_096.0).round() as u32).min(4_095),
            rows: matrix
                .rows
                .map(|[red, green, blue, _]| [red, green, blue].map(|part| part.max(0) as u32)),
        }
    }

    /// How much of the look outside shows at a pixel, in 1,024ths.
    fn share(&self, pixel: [u32; 2]) -> u32 {
        let [across, down] = [0, 1].map(|axis| {
            let at = i32::try_from(pixel[axis] * 16 + 8).unwrap_or(i32::MAX);
            let away = at.abs_diff(self.center[axis]).min(self.radius[axis]);
            (away * self.scale[axis]) >> 16
        });
        let away = (across * across + down * down).isqrt();
        let part = (away.saturating_sub(self.clear) * 1_024 / (4_096 - self.clear)).min(1_024);
        (part * part * (3_072 - 2 * part)) >> 20
    }

    fn apply(&self, color: [u8; 3], share: u32) -> [u8; 3] {
        let [red, green, blue] = color.map(u32::from);
        std::array::from_fn(|channel| {
            let row = self.rows[channel];
            let outside = row[0] * red + row[1] * green + row[2] * blue;
            let inside = u32::from(color[channel]) * 4_096;
            let sum = inside * (1_024 - share) + outside * share;
            u8::try_from((sum + (1 << 21)) >> 22).unwrap_or(u8::MAX)
        })
    }
}

/// Draws a vignette over RGBA8 rows of `width` pixels, leaving their alpha.
pub fn vignette_rgba8(pixels: &mut [u8], width: u32, vignette: &Vignette) {
    let kernel = VignetteKernel::new(vignette);
    let pixels = pixels.as_chunks_mut::<4>().0;
    for (y, row) in (0..).zip(pixels.chunks_mut((width as usize).max(1))) {
        for (x, pixel) in (0..).zip(row) {
            let [red, green, blue, alpha] = *pixel;
            let [red, green, blue] = kernel.apply([red, green, blue], kernel.share([x, y]));
            *pixel = [red, green, blue, alpha];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{VignetteKernel, vignette_rgba8};
    use tilewright_scene::{MAXIMUM_VIGNETTE_CENTER, MAXIMUM_VIGNETTE_RADIUS, Vignette};

    const ROUND: Vignette = Vignette {
        center: [100.0, 50.0],
        radius: [80.0, 40.0],
        clear: 0.5,
        tint: [0.5, 0.25, 0.0],
        grayscale: 0.0,
    };

    #[test]
    fn the_middle_stays_clear_and_the_outside_is_another_look() {
        let mut pixels = [200, 100, 50, 91].repeat(200 * 100);
        vignette_rgba8(&mut pixels, 200, &ROUND);
        let at =
            |x: usize, y: usize| <[u8; 4]>::try_from(&pixels[(y * 200 + x) * 4..][..4]).unwrap();
        // Just within half the way, across and down.
        for (x, y) in [(100, 50), (61, 50), (138, 50), (100, 31), (100, 68)] {
            assert_eq!(at(x, y), [200, 100, 50, 91], "{x} {y}");
        }
        for (x, y) in [(0, 0), (199, 99), (180, 50), (19, 50), (100, 9), (100, 90)] {
            assert_eq!(at(x, y), [100, 25, 0, 91], "{x} {y}");
        }
        // Three quarters of the way there it is half and half.
        assert!((149..=152).contains(&at(159, 50)[0]));
        assert!((146..=154).contains(&at(100, 79)[0]));
    }

    #[test]
    fn it_only_ever_grows_outwards() {
        let kernel = VignetteKernel::new(&ROUND);
        for y in [0, 40, 50, 77] {
            let row: Vec<u32> = (100..300).map(|x| kernel.share([x, y])).collect();
            assert!(row.is_sorted(), "{y}");
            assert_eq!(row[199], 1_024);
        }
    }

    #[test]
    fn greys_stay_grey() {
        let grey = Vignette {
            tint: [1.0; 3],
            grayscale: 1.0,
            ..ROUND
        };
        let kernel = VignetteKernel::new(&grey);
        assert_eq!(kernel.apply([200, 100, 50], 1_024), [124; 3]);
        for level in [0, 1, 128, 255] {
            for share in [0, 1, 511, 1_024] {
                assert_eq!(kernel.apply([level; 3], share), [level; 3]);
            }
        }
    }

    #[test]
    fn extremes_fit() {
        for center in [-MAXIMUM_VIGNETTE_CENTER, 0.0, MAXIMUM_VIGNETTE_CENTER] {
            for radius in [1.0, MAXIMUM_VIGNETTE_RADIUS] {
                for clear in [0.0, 1.0] {
                    let vignette = Vignette {
                        center: [center; 2],
                        radius: [radius; 2],
                        clear,
                        ..ROUND
                    };
                    assert!(vignette.valid());
                    let kernel = VignetteKernel::new(&vignette);
                    for pixel in [[0; 2], [8_191; 2], [16_383, 0]] {
                        let share = kernel.share(pixel);
                        assert!(share <= 1_024);
                        assert_eq!(
                            share == 1_024,
                            center != 0.0 || (radius < 2.0 && pixel != [0; 2])
                        );
                        kernel.apply([255; 3], share);
                    }
                }
            }
        }
    }
}
