// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::Quad;

/// How a quad takes part in showing things through what is drawn over them.
///
/// Each pixel of the target has a mark, clear at first. A quad changes the
/// marks of the pixels where it draws anything at all, as its variant says.
/// Glow quads, spots and faint covers leave every mark as it is, see
/// [`Quad::leaves_marks`].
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
    /// adds to it. It cannot be pickable.
    Copy,
}

impl Quad {
    /// Whether the quad leaves the marks of [`Reveal`] as they are: a glow, a
    /// spot, or art that is [`Reveal::None`] with a `color` alpha below 0.5.
    /// What is behind such faint art is still in sight. The alpha of the
    /// texture does not count.
    #[must_use]
    pub fn leaves_marks(&self) -> bool {
        self.glow.is_some() || self.spot || (self.reveal == Reveal::None && self.color[3] < 0.5)
    }
}
