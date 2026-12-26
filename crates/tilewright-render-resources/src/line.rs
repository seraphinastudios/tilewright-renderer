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
