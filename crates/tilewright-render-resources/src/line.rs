// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Lines along the edge of a quad's art: see [`EdgeLine`].

use crate::{Texels, sample_quad_rgba8};
use tilewright_scene::{EdgeLine, Sampling, TextureRect};

/// Where the art beside a pixel is read, in parts of a texel right of and below
/// a whole step. Art at half its size has its texels' edges on pixel centres,
/// where rounding would take now one texel and now the other.
const NUDGE: f32 = 1.0 / 64.0;

/// The ways to look for the edge, in steps: from the first line, then from the
/// inner one.
const FIRST: [[f32; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
const INNER: [[f32; 2]; 8] = [
    [2.0, 0.0],
    [-2.0, 0.0],
    [0.0, 2.0],
    [0.0, -2.0],
    [1.0, 1.0],
    [-1.0, 1.0],
    [1.0, -1.0],
    [-1.0, -1.0],
];

/// The colour a quad's [`EdgeLine`] gives at a texture coordinate, in this
/// light, as [`crate::sample_light`] gives it; its greyscale is not used.
/// Without alpha the pixel stays as it is but is marked, and `None`, where
/// there is no art, leaves it alone.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn line_rgba8(
    image: &impl Texels,
    frame: TextureRect,
    u: f32,
    v: f32,
    line: &EdgeLine,
    light: [f32; 4],
    sampling: Sampling,
) -> Option<[u8; 4]> {
    let art = |u, v| sample_quad_rgba8(image, frame, u, v, sampling)[3] >= 128;
    if !art(u, v) {
        return None;
    }
    let nudge = [frame.width, frame.height].map(|side| NUDGE / side as f32);
    let beside = |x: f32, y: f32| {
        art(
            u + (x * line.step_uv[0] + nudge[0]),
            v + (y * line.step_uv[1] + nudge[1]),
        )
    };
    // Two steps further must be free too.
    let further = |at: f32| {
        if at == 0.0 {
            at
        } else {
            at + 2.0_f32.copysign(at)
        }
    };
    let free = |[x, y]: &[f32; 2]| !beside(*x, *y) && !beside(further(*x), further(*y));
    let color = if FIRST.iter().any(free) {
        line.color
    } else if line.inner[3] > 0.0 && INNER.iter().any(free) {
        line.inner
    } else {
        return Some([0; 4]);
    };
    let mut lit = color;
    for (channel, light) in lit.iter_mut().zip(&light[..3]) {
        *channel *= 1.0 + (light - 1.0) * line.light;
    }
    Some(lit.map(|channel| (channel * 255.0).round().clamp(0.0, 255.0) as u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Art that counts how often it is read.
    struct Read {
        side: u32,
        pixels: Vec<u8>,
        times: Cell<u64>,
    }

    impl Texels for Read {
        fn width(&self) -> u32 {
            self.side
        }
        fn height(&self) -> u32 {
            self.side
        }
        fn pixels(&self) -> &[u8] {
            self.times.set(self.times.get() + 1);
            &self.pixels
        }
    }

    /// How often the point in the middle of 11 × 11 texels reads this art.
    fn reads(art: impl Fn(i32, i32) -> bool, inner: f32) -> u64 {
        let texels = (-5..=5).flat_map(|y| (-5..=5).map(move |x| (x, y)));
        let art = Read {
            side: 11,
            pixels: texels
                .flat_map(|(x, y)| [255, 255, 255, if art(x, y) { 255 } else { 0 }])
                .collect(),
            times: Cell::new(0),
        };
        let line = EdgeLine {
            color: [1.0; 4],
            inner: [0.0, 0.0, 0.0, inner],
            step_uv: [1.0 / 11.0; 2],
            light: 0.0,
        };
        let frame = TextureRect {
            x: 0,
            y: 0,
            width: 11,
            height: 11,
        };
        let _ = line_rgba8(&art, frame, 0.5, 0.5, &line, [1.0; 4], Sampling::Nearest);
        assert!(art.times.get() <= line.samples_per_pixel());
        art.times.get()
    }

    /// What `EdgeLine::samples_per_pixel` counts can happen, but only in art
    /// full of narrow gaps.
    #[test]
    fn a_pixel_takes_as_many_samples_as_it_counts_for() {
        let gaps = |x: i32, y: i32| {
            let [x, y] = [x.abs(), y.abs()];
            matches!((x.min(y), x.max(y)), (0, 0 | 3 | 4) | (3, 3))
        };
        assert_eq!([reads(gaps, 1.0), reads(gaps, 0.0)], [25, 9]);
        let whole = |_, _| true;
        assert_eq!([reads(whole, 1.0), reads(whole, 0.0)], [13, 5]);
        let none = |_, _| false;
        assert_eq!([reads(none, 1.0), reads(none, 0.0)], [1, 1]);
    }
}
