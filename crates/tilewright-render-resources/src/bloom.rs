// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Bloom in whole numbers, so every renderer gets the same result from the
//! same picture. The bright parts are averaged over blocks of
//! [`BLOOM_BLOCK`] pixels, blurred across and down, and screened over the
//! picture with bilinear steps between the blocks. Levels between the passes
//! have 8 fractional bits.

use tilewright_scene::{Bloom, MAXIMUM_BLOOM_RADIUS};

/// Pixels along each side of a block.
pub const BLOOM_BLOCK: u32 = 4;
/// Most blocks the blur reads on each side of its middle.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub const MAXIMUM_BLOOM_REACH: usize = MAXIMUM_BLOOM_RADIUS as usize / BLOOM_BLOCK as usize;

/// What renderers compute a [`Bloom`] from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BloomKernel {
    /// Threshold in 8-bit levels.
    pub threshold: u32,
    /// Strength in 256ths.
    pub strength: u32,
    /// Blocks the blur reads on each side of its middle.
    pub reach: u32,
    /// The blur's weights from its middle outwards; both sides together with
    /// the middle sum to 65,536.
    pub weights: [u32; MAXIMUM_BLOOM_REACH + 1],
}

impl BloomKernel {
    /// The kernel of a valid bloom.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    pub fn new(bloom: &Bloom) -> Self {
        // Only arithmetic that every platform rounds the same way.
        let radius = f64::from(bloom.radius) / f64::from(BLOOM_BLOCK);
        let reach = (radius.ceil() as usize).min(MAXIMUM_BLOOM_REACH);
        let end = (radius + 1.0) * (radius + 1.0);
        let fall = |step: usize| {
            let left = (1.0 - (step * step) as f64 / end).max(0.0);
            left * left * left
        };
        let total: f64 = 1.0 + 2.0 * (1..=reach).map(fall).sum::<f64>();
        let mut weights = [0; MAXIMUM_BLOOM_REACH + 1];
        for (step, weight) in weights.iter_mut().enumerate().take(reach + 1).skip(1) {
            *weight = (fall(step) / total * 65_536.0).round() as u32;
        }
        weights[0] = 65_536 - 2 * weights[1..].iter().sum::<u32>();
        Self {
            threshold: (f64::from(bloom.threshold) * 255.0).round() as u32,
            strength: (f64::from(bloom.strength) * 256.0).round() as u32,
            reach: reach as u32,
            weights,
        }
    }
}

/// What of a pixel spreads.
fn bright(pixel: [u8; 4], threshold: u32) -> [u32; 3] {
    let [red, green, blue, _] = pixel.map(u32::from);
    let most = red.max(green).max(blue);
    if most <= threshold {
        return [0; 3];
    }
    [red, green, blue].map(|channel| (channel * (most - threshold) * 256 + most / 2) / most)
}

/// Adds a bloom to row-major RGBA8 pixels, leaving their alpha.
///
/// # Panics
/// Panics if the pixels are not `width` × `height`, or either is 0.
pub fn bloom_rgba8(pixels: &mut [u8], width: u32, height: u32, bloom: &Bloom) {
    let [wide, high] = [width, height].map(|side| side as usize);
    assert!(wide > 0 && high > 0 && pixels.len() == wide * high * 4);
    let kernel = BloomKernel::new(bloom);
    let block = BLOOM_BLOCK as usize;
    let [across, down] = [wide, high].map(|side| side.div_ceil(block));
    let pixel = |pixels: &[u8], x: usize, y: usize| -> [u8; 4] {
        let at = (y * wide + x) * 4;
        [pixels[at], pixels[at + 1], pixels[at + 2], pixels[at + 3]]
    };
    let mut blocks = Vec::with_capacity(across * down);
    for y in 0..down {
        for x in 0..across {
            let mut sum = [8_u32; 3];
            for step in 0..block * block {
                let column = (x * block + step % block).min(wide - 1);
                let row = (y * block + step / block).min(high - 1);
                let part = bright(pixel(pixels, column, row), kernel.threshold);
                sum = std::array::from_fn(|channel| sum[channel] + part[channel]);
            }
            blocks.push(sum.map(|channel| channel >> 4));
        }
    }
    let blur = |from: &[[u32; 3]], step: [usize; 2]| -> Vec<[u32; 3]> {
        let mut to = Vec::with_capacity(from.len());
        for y in 0..down {
            for x in 0..across {
                let mut sum = [32_768_u32; 3];
                for tap in 0..=kernel.reach as usize {
                    let weight = kernel.weights[tap];
                    let after = [
                        (x + tap * step[0]).min(across - 1),
                        (y + tap * step[1]).min(down - 1),
                    ];
                    let before = [
                        x.saturating_sub(tap * step[0]),
                        y.saturating_sub(tap * step[1]),
                    ];
                    let sides = if tap == 0 { 1 } else { 2 };
                    for [column, row] in [after, before].into_iter().take(sides) {
                        let level = from[row * across + column];
                        sum = std::array::from_fn(|channel| sum[channel] + weight * level[channel]);
                    }
                }
                to.push(sum.map(|channel| channel >> 16));
            }
        }
        to
    };
    let blocks = blur(&blur(&blocks, [1, 0]), [0, 1]);
    for y in 0..high {
        for x in 0..wide {
            let [columns, rows] = [(x, across), (y, down)].map(|(at, count)| spread(at, count));
            let mut sum = [0_u32; 3];
            for (column, weight) in columns {
                for (row, height) in rows {
                    let level = blocks[row * across + column];
                    sum = std::array::from_fn(|channel| {
                        sum[channel] + weight * height * level[channel]
                    });
                }
            }
            let at = (y * wide + x) * 4;
            for (value, sum) in pixels[at..at + 3].iter_mut().zip(sum) {
                *value = screen(*value, sum, kernel.strength);
            }
        }
    }
}

/// The two blocks a pixel lies between and its eighths of each.
#[allow(clippy::cast_possible_truncation)]
fn spread(at: usize, count: usize) -> [(usize, u32); 2] {
    // In eighths of a block from the middle of the block before the first.
    let place = 2 * at + 1 + 4;
    let (next, part) = (place / 8, (place % 8) as u32);
    [
        (next.saturating_sub(1), 8 - part),
        (next.min(count - 1), part),
    ]
}

/// Screens 64 times a level over a channel.
#[allow(clippy::cast_possible_truncation)]
fn screen(channel: u8, sum: u32, strength: u32) -> u8 {
    let light = ((sum * strength + 8_192) >> 14).min(65_280);
    let channel = u32::from(channel);
    (channel + ((255 - channel) * light + 32_640) / 65_280) as u8
}

#[cfg(test)]
mod tests {
    use super::{BLOOM_BLOCK, BloomKernel, MAXIMUM_BLOOM_REACH, bloom_rgba8};
    use tilewright_scene::{Bloom, MAXIMUM_BLOOM_RADIUS};

    const BLOOM: Bloom = Bloom {
        threshold: 0.5,
        strength: 1.0,
        radius: 24.0,
    };

    #[test]
    fn kernels_keep_the_light_they_spread() {
        for quarter in 0..=512_u16 {
            let radius = f32::from(quarter) / 4.0;
            let kernel = BloomKernel::new(&Bloom { radius, ..BLOOM });
            let sides: u32 = kernel.weights[1..].iter().sum();
            assert_eq!(kernel.weights[0] + 2 * sides, 65_536);
            assert!(kernel.weights.is_sorted_by(|left, right| left >= right));
            assert!(kernel.reach as usize <= MAXIMUM_BLOOM_REACH);
            assert!(
                kernel.weights[kernel.reach as usize + 1..]
                    .iter()
                    .all(|weight| *weight == 0)
            );
        }
    }

    #[test]
    fn the_brightest_picture_stays_in_range() {
        for size in [[1, 1], [3, 9], [130, 7]] {
            let mut pixels = vec![255; size[0] * size[1] * 4];
            let kept = pixels.clone();
            let bloom = Bloom {
                threshold: 0.0,
                strength: 2.0,
                radius: MAXIMUM_BLOOM_RADIUS,
            };
            #[allow(clippy::cast_possible_truncation)]
            bloom_rgba8(&mut pixels, size[0] as u32, size[1] as u32, &bloom);
            assert_eq!(pixels, kept);
        }
    }

    #[test]
    fn light_spreads_from_bright_pixels_in_their_colour_and_fades() {
        let (width, height) = (129_u32, 65_u32);
        let mut pixels = [20, 20, 20, 255].repeat((width * height) as usize);
        let at = |x: u32, y: u32| ((y * width + x) * 4) as usize;
        for y in 28..36 {
            for x in 60..68 {
                pixels[at(x, y)..at(x, y) + 3].copy_from_slice(&[250, 125, 0]);
            }
        }
        let plain = pixels.clone();
        bloom_rgba8(&mut pixels, width, height, &BLOOM);
        let red: Vec<u8> = (68..100).map(|x| pixels[at(x, 32)]).collect();
        assert!(red[0] > 25 && red.is_sorted_by(|near, far| near >= far));
        let side = &pixels[at(70, 32)..at(70, 32) + 4];
        assert!(side[0] > side[1] && side[1] > side[2] && side[2] == 20);
        assert_eq!(side[3], 255);
        // Nothing reaches past the blur and the blocks at both its ends.
        let far = 68 + 24 + 3 * BLOOM_BLOCK;
        assert_eq!(
            pixels[at(far, 32)..at(width - 1, 32)],
            plain[at(far, 32)..at(width - 1, 32)]
        );

        for dark in [
            Bloom {
                threshold: 1.0,
                ..BLOOM
            },
            Bloom {
                strength: 0.0,
                ..BLOOM
            },
        ] {
            let mut pixels = plain.clone();
            bloom_rgba8(&mut pixels, width, height, &dark);
            assert_eq!(pixels, plain);
        }
    }
}
