// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The surfaces of a level: its own ground, and more ground on the same tiles.

use crate::{HeightField, Projector, WorldObject, WorldView};
use std::{
    ops::Bound::{self, Excluded, Included, Unbounded},
    sync::Arc,
};

/// Most further surfaces a view may have, on all of its levels together.
pub const MAXIMUM_SURFACES: usize = 256;

/// A level, and the number of one of its surfaces; 0 is its own ground.
pub(crate) type SurfaceKey = (i16, u16);

/// The ground an object is on.
#[derive(Clone, Copy)]
pub(crate) struct Terrain<'view> {
    pub heights: &'view HeightField,
    /// The elevation of its level.
    pub elevation: f64,
    /// Whether tiles outside the field have ground at height 0. Only a
    /// level's own ground goes on there.
    pub open: bool,
}

impl<'view> Terrain<'view> {
    /// The surface an object names. One the view does not have, which no
    /// valid view leads to, has no height anywhere.
    pub(crate) fn of(view: &'view WorldView, object: &WorldObject) -> Self {
        Self::at(view, object.level, object.surface)
    }

    /// As [`Self::of`], by the surface's level and number.
    pub(crate) fn at(view: &'view WorldView, level: i16, surface: u16) -> Self {
        static NOWHERE: HeightField = HeightField::empty();
        let (own, elevation) = view
            .levels
            .get(&level)
            .map_or((&view.heights, 0.0), |level| {
                (&level.heights, f64::from(level.elevation))
            });
        let open = surface == 0;
        let heights = if open {
            own
        } else {
            let further = view.surfaces.get(&(level, surface));
            further.map_or(&NOWHERE, Arc::as_ref)
        };
        Self {
            heights,
            elevation,
            open,
        }
    }
}

/// Every surface of the view's levels, in ascending order.
pub(crate) fn fields(view: &WorldView) -> impl Iterator<Item = (SurfaceKey, &HeightField)> {
    let level = |range| {
        let levels = view.levels.range::<i16, (Bound<i16>, Bound<i16>)>(range);
        levels.map(|(number, level)| (*number, &level.heights))
    };
    level((Unbounded, Excluded(0)))
        .chain([(0, &view.heights)])
        .chain(level((Excluded(0), Unbounded)))
        .flat_map(|(level, heights)| {
            let further = view.surfaces.range((level, 1)..=(level, u16::MAX));
            [((level, 0), heights)]
                .into_iter()
                .chain(further.map(|(key, heights)| (*key, &**heights)))
        })
}

/// Whether a further surface lies anywhere: one of holes only does not.
pub(crate) fn lies(heights: &HeightField) -> bool {
    heights.heights.iter().any(Option::is_some)
}

/// The further surfaces that lie anywhere, in ascending order.
pub(crate) fn laid(view: &WorldView) -> Vec<SurfaceKey> {
    let laid = view.surfaces.iter();
    laid.filter(|(_, heights)| lies(heights))
        .map(|(key, _)| *key)
        .collect()
}

/// The lowest surface of its level that lies above an object on its front tile.
pub(crate) fn cover(view: &WorldView, object: &WorldObject) -> Option<u16> {
    let from = (object.level, object.surface);
    let above = (Excluded(from), Included((object.level, u16::MAX)));
    let mut above = view.surfaces.range(above).peekable();
    above.peek()?;
    let [x, y] = [0, 1].map(|axis| object.tile[axis] + i64::from(object.footprint[axis]) - 1);
    let terrain = Terrain::of(view, object);
    let own = i64::from(terrain.heights.get(x, y).unwrap_or(0)) + i64::from(object.z);
    let over = above.find(|(_, heights)| {
        let height = heights.get(x, y);
        height.is_some_and(|height| i64::from(height) > own)
    });
    over.map(|(key, _)| key.1)
}

impl Projector {
    /// Whether an object's level has a surface above the object's own.
    pub(crate) fn under_surface(&self, object: &WorldObject) -> bool {
        let up_to = (object.level, u16::MAX);
        let next = self.surfaces.partition_point(|key| *key <= up_to);
        // The last surface of this level or one below.
        self.surfaces[..next]
            .last()
            .is_some_and(|key| *key > (object.level, object.surface))
    }
}
