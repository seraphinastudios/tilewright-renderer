// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reads pictures that lie on surfaces in space. A pixel covers a slanted spot
//! of a picture, which this works out from the surface and the camera.

use crate::{Error, Texels};
use tilewright_scene::{READING_STEPS, SolidReading, TextureRect};

/// From where between two sizes on a crisp pixel takes the smaller one. The even
/// middle is the square root of 2, but tiles that are 48 pixels wide with 48 texels
/// a side lie just there, whichever way they turn, and tiles with 32 pixels a side
/// lie at 1.5. Rounding would then choose for each triangle by itself.
const NEAREST: f64 = 1.45;

/// Added to the texel that a crisp pixel shows, before it is rounded down. Where
/// the border of two texels runs just through the middles of pixels, all of them
/// then show the same one. The numbers of graphics cards are off by up to some
/// 10,000ths of a texel, and this is more, for up to 4,096 texels across all repeats.
/// Nobody sees so small a step, though a picture that repeats may begin anew just
/// before its far edge.
const BORDER: f64 = 1.0 / 1_024.0;

/// How many samples a calm pixel takes along the longer side of its spot.
const SAMPLES: [f64; 4] = [-0.375, -0.125, 0.125, 0.375];

/// The part of a picture that a pixel covers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// The way along its longer side, in texels, and how far the samples of a calm
    /// pixel reach: as far as the spot is longer than wide, which is nowhere for a
    /// round one. A sample is as wide as the spot already.
    pub long: [f64; 2],
    /// How long that side is.
    pub length: f64,
    /// How long its shorter side is.
    pub width: f64,
}

impl Spot {
    /// The spot of a pixel for which the place in the picture changes by `right`
    /// texels from one pixel to the next and by `down` texels from one row to the
    /// next. Its longer side is the true one, which turns with the surface. A round
    /// spot has none, and `long` gets short before it could jump.
    #[must_use]
    pub fn new(right: [f64; 2], down: [f64; 2]) -> Self {
        let across = right[0] * right[0] + down[0] * down[0];
        let along = right[1] * right[1] + down[1] * down[1];
        let both = right[0] * right[1] + down[0] * down[1];
        let half = (across - along) / 2.0;
        let apart = (half * half + both * both).sqrt();
        let length = (f64::midpoint(across, along) + apart).sqrt();
        // Of the two ways to get the side, the one that is not near 0 / 0.
        let way = if half >= 0.0 {
            [half + apart, both]
        } else {
            [both, apart - half]
        };
        let size = (way[0] * way[0] + way[1] * way[1]).sqrt();
        // Twice `apart` is the square of the length less that of the width.
        let reach = (2.0 * apart).sqrt();
        let long = if size > 0.0 {
            way.map(|part| part / size * reach)
        } else {
            [0.0; 2]
        };
        let area = (right[0] * down[1] - right[1] * down[0]).abs();
        let width = if length > 0.0 { area / length } else { 0.0 };
        Self {
            long,
            length,
            width,
        }
    }
}

struct Size {
    width: u32,
    height: u32,
    texels: Vec<[u8; 4]>,
}

impl Size {
    fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let at = y as usize * self.width as usize + x as usize;
        self.texels.get(at).copied().unwrap_or([0; 4])
    }

    /// Each texel is the mean of four, by how much they cover. A side of an odd
    /// number of texels leaves its last ones out.
    fn halved(&self) -> Self {
        let [width, height] = [self.width, self.height].map(|side| (side / 2).max(1));
        let texel = |x: u32, y: u32| {
            let mut sum = [0_u32; 4];
            let mut plain = [0_u32; 3];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let x = (2 * x + dx).min(self.width - 1);
                let y = (2 * y + dy).min(self.height - 1);
                let [red, green, blue, alpha] = self.texel(x, y).map(u32::from);
                for (channel, value) in [red, green, blue].into_iter().enumerate() {
                    sum[channel] += value * alpha;
                    plain[channel] += value;
                }
                sum[3] += alpha;
            }
            let covered = sum[3];
            let part = |channel: usize| match covered {
                0 => (plain[channel] + 2) / 4,
                _ => (sum[channel] + covered / 2) / covered,
            };
            let mean = [part(0), part(1), part(2), (covered + 2) / 4];
            mean.map(|value| u8::try_from(value).unwrap_or(u8::MAX))
        };
        Self {
            width,
            height,
            texels: (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| texel(x, y))
                .collect(),
        }
    }
}

/// A picture and its smaller sizes, each half as large as the one before, down
/// to one texel.
///
/// Sides that are powers of two halve exactly. With others, a picture that
/// repeats can show faint seams when it is seen small.
pub struct SolidPicture {
    sizes: Vec<Size>,
    /// Whether it goes on past its edges or stays at them.
    repeats: bool,
}

impl SolidPicture {
    /// `cut_out` says whether its alpha counts; without it, the picture is solid.
    #[must_use]
    pub fn new(image: &impl Texels, cut_out: bool, repeats: bool) -> Self {
        let texels = image.pixels().chunks_exact(4).map(|texel| {
            let alpha = if cut_out { texel[3] } else { u8::MAX };
            [texel[0], texel[1], texel[2], alpha]
        });
        let whole = Size {
            width: image.width(),
            height: image.height(),
            texels: texels.collect(),
        };
        Self::with_sizes(whole, repeats)
    }

    /// One frame of a texture, as if it were a picture of its own: its alpha
    /// counts and it does not repeat.
    ///
    /// # Errors
    /// Returns [`Error::FrameOutOfBounds`] when the frame does not lie inside it.
    pub fn of_frame(image: &impl Texels, frame: TextureRect) -> Result<Self, Error> {
        if !frame.fits(image.width(), image.height()) {
            return Err(Error::FrameOutOfBounds);
        }
        let row = image.width() as usize * 4;
        let [first, end] = [frame.x, frame.x + frame.width].map(|x| x as usize * 4);
        let texels = (image.pixels().chunks_exact(row))
            .skip(frame.y as usize)
            .take(frame.height as usize)
            .flat_map(|row| row[first..end].chunks_exact(4))
            .map(|texel| [texel[0], texel[1], texel[2], texel[3]]);
        let whole = Size {
            width: frame.width,
            height: frame.height,
            texels: texels.collect(),
        };
        Ok(Self::with_sizes(whole, false))
    }

    fn with_sizes(whole: Size, repeats: bool) -> Self {
        let mut sizes = vec![whole];
        while let Some(last) = sizes.last()
            && (last.width > 1 || last.height > 1)
        {
            sizes.push(last.halved());
        }
        Self { sizes, repeats }
    }

    /// Width and height in texels.
    #[must_use]
    pub fn sides(&self) -> [f64; 2] {
        [
            f64::from(self.sizes[0].width),
            f64::from(self.sizes[0].height),
        ]
    }

    /// Its sizes, the whole picture first: width, height and texels, row by row. They
    /// are the levels of a texture on a graphics card.
    #[must_use]
    pub fn sizes(&self) -> impl ExactSizeIterator<Item = (u32, u32, &[[u8; 4]])> {
        self.sizes
            .iter()
            .map(|size| (size.width, size.height, size.texels.as_slice()))
    }

    /// The bytes that all of its sizes take.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.sizes
            .iter()
            .map(|size| size.texels.len() as u64 * 4)
            .sum()
    }

    /// The colour of a pixel whose middle shows the place `at`, where 0 to 1 is
    /// the whole picture: red, green, blue and alpha, from 0 to 255.
    #[must_use]
    pub fn read(&self, at: [f64; 2], spot: &Spot, reading: SolidReading) -> [f64; 4] {
        let calm = f64::from(reading.calm) / f64::from(READING_STEPS);
        let mut sum = [0.0; 4];
        if calm < 1.0 {
            self.crisp(&mut sum, 1.0 - calm, at, spot);
        }
        if calm > 0.0 {
            self.calm(&mut sum, calm, at, spot, reading.softness);
        }
        let [red, green, blue, alpha] = sum;
        if alpha > 0.0 {
            [red / alpha, green / alpha, blue / alpha, alpha]
        } else {
            [0.0; 4]
        }
    }

    /// One texel of the size whose texels are nearest to the longer side.
    fn crisp(&self, sum: &mut [f64; 4], share: f64, at: [f64; 2], spot: &Spot) {
        let (size, rest) = self.size_for(spot.length);
        let size = self.size(if 1.0 + rest >= NEAREST {
            size + 1
        } else {
            size
        });
        let texel = |at: f64, side: u32| self.held((at * f64::from(side) + BORDER).floor(), side);
        let (x, y) = (texel(at[0], size.width), texel(at[1], size.height));
        add(sum, share, size.texel(x, y));
    }

    /// Four soft samples along the longer side, each as wide as the shorter one or
    /// a quarter of the longer, whichever is more.
    fn calm(&self, sum: &mut [f64; 4], share: f64, at: [f64; 2], spot: &Spot, softness: u16) {
        let steps = READING_STEPS;
        let softer = f64::from(1_u32 << (softness / steps).min(8))
            * (1.0 + f64::from(softness % steps) / f64::from(steps));
        let wide = spot.width.max(spot.length / 4.0).max(1.0) * softer;
        let (first, rest) = self.size_for(wide);
        let sides = self.sides();
        for along in SAMPLES {
            let at = std::array::from_fn(|axis| at[axis] + spot.long[axis] * along / sides[axis]);
            for (size, part) in [(first, 1.0 - rest), (first + 1, rest)] {
                if part > 0.0 {
                    self.soft(sum, share / 4.0 * part, at, self.size(size));
                }
            }
        }
    }

    /// The four texels around a place, by how near they are.
    fn soft(&self, sum: &mut [f64; 4], share: f64, at: [f64; 2], size: &Size) {
        let axis = |at: f64, side: u32| {
            let place = at * f64::from(side) - 0.5;
            let low = place.floor();
            let texels = [low, low + 1.0].map(|texel| self.held(texel, side));
            (texels, [1.0 - (place - low), place - low])
        };
        let (columns, across) = axis(at[0], size.width);
        let (rows, down) = axis(at[1], size.height);
        for (row, down) in rows.into_iter().zip(down) {
            for (column, across) in columns.into_iter().zip(across) {
                add(sum, share * down * across, size.texel(column, row));
            }
        }
    }

    /// A texel past an edge, on the other side or held at the edge.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn held(&self, texel: f64, side: u32) -> u32 {
        let side = i64::from(side);
        let texel = texel as i64;
        let held = if self.repeats {
            texel.rem_euclid(side)
        } else {
            texel.clamp(0, side - 1)
        };
        held as u32
    }

    fn size(&self, number: usize) -> &Size {
        &self.sizes[number.min(self.sizes.len() - 1)]
    }

    /// The last size whose texels are not longer than `texels` of the whole
    /// picture, and how far it is to the next one, below 1. The way between two
    /// sizes is even, not a logarithm, so that it is exact everywhere.
    fn size_for(&self, texels: f64) -> (usize, f64) {
        let mut size = 0;
        let mut left = texels;
        while left >= 2.0 && size < self.sizes.len() {
            left /= 2.0;
            size += 1;
        }
        (size, (left - 1.0).clamp(0.0, 1.0))
    }
}

/// Adds a texel, its colour by how much it covers.
fn add(sum: &mut [f64; 4], share: f64, texel: [u8; 4]) {
    let [red, green, blue, alpha] = texel.map(f64::from);
    for (sum, value) in sum
        .iter_mut()
        .zip([red * alpha, green * alpha, blue * alpha, alpha])
    {
        *sum += share * value;
    }
}
