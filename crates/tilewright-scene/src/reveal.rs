// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/// How a quad takes part in showing things through what is drawn over them.
///
/// Each pixel of the target has a mark, clear at first. A quad changes the
/// marks of the pixels where it draws anything at all, as its variant says.
/// Glow quads and spots leave every mark as it is.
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
