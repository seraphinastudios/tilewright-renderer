// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{Quad, valid_color};

/// How a quad takes part in showing things through what is drawn over them.
///
/// Each pixel of the target has a mark, clear at first. A quad changes the
/// marks of the pixels where it draws anything at all, as its variant says.
/// Glow quads, spots, faint covers and [`Self::Aside`] leave every mark as it
/// is, see [`Quad::leaves_marks`].
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Reveal {
    /// Covers what is behind it: clears the marks.
    #[default]
    None,
    /// Art that may show through what covers it: sets the marks, which stay
    /// set where it can be seen.
    Seen,
    /// A copy of [`Self::Seen`] art, drawn after everything that may cover
    /// it: draws only where the mark is clear, and sets it, so no second copy
    /// adds to it. It cannot be pickable. With a [`Quad::line`] it draws that
    /// in place of its art.
    Copy,
    /// Lies over others without covering them, as grass does: leaves the
    /// marks as they are.
    Aside,
}

/// Lines along the edge of a quad's art, inside it, drawn instead of the art.
///
/// Art counts where its alpha is at least a half. A point of it is on the first
/// line if there is none a step away to the left, right, above or below, nor
/// two steps further that way: gaps that narrow are flaws in the art, not its
/// edge. A point that is not lies on the inner line if the same holds from two
/// steps away, or from one step away along both axes. The rest of the art draws
/// nothing, but marks its pixels, so that no other copy shows there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeLine {
    /// Colour of the first line.
    pub color: [f32; 4],
    /// Colour of the inner line; without alpha there is none.
    pub inner: [f32; 4],
    /// How thick each line is, in texture coordinates per axis: above 0 and at
    /// most 1.
    pub step_uv: [f32; 2],
    /// How much of the quad's light the lines take, from 0, none, to 1.
    pub light: f32,
}

impl EdgeLine {
    /// Most texture samples a pixel takes: the art there, two each way for the
    /// first line, and two in each of eight ways for the inner one.
    #[must_use]
    pub fn samples_per_pixel(&self) -> u64 {
        if self.inner[3] > 0.0 { 25 } else { 9 }
    }

    pub(crate) fn valid(&self) -> bool {
        valid_color(self.color)
            && valid_color(self.inner)
            && self.step_uv.iter().all(|step| *step > 0.0 && *step <= 1.0)
            && (0.0..=1.0).contains(&self.light)
    }
}

impl Quad {
    /// Whether the quad leaves the marks of [`Reveal`] as they are: a glow, a
    /// spot, art that is [`Reveal::Aside`], or art that is [`Reveal::None`] with
    /// a `color` alpha below 0.5. What is behind such faint art is still in sight. The alpha of the
    /// texture does not count.
    #[must_use]
    pub fn leaves_marks(&self) -> bool {
        self.glow.is_some()
            || self.spot
            || match self.reveal {
                Reveal::None => self.color[3] < 0.5,
                Reveal::Seen | Reveal::Copy => false,
                Reveal::Aside => true,
            }
    }
}
