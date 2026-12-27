// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Isometric standing art over several tiles, which draws in parts, each at the place of
//! the tile it stands on.
//!
//! It falls into upright strips half a tile wide, as half of a tile
//! is what one of the two front sides of a footprint shows on screen. Each
//! sorts at the front tile of its strip.

use crate::{
    Anchor, Projection, Projector, WorldObject, WorldView,
    storeys::{MAXIMUM_PIECES, reaches},
};

/// Most strips to either side that sort on their own; those further out sort
/// with the last one.
pub(crate) const MAXIMUM_STRIPS: usize = 64;

/// Most quads that a strip of one quad turns into, for pictures and for faces,
/// whose two triangles may be cut on their own.
const SPLIT_PIECES: [usize; 2] = [9, 18];

/// Which part of an object a draw shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Part {
    Whole,
    /// Standing art above the front side `side` of a footprint, left or right,
    /// this many tiles from the front one. The first strip shows both sides.
    Strip(usize, u16),
    /// The last pixels of such a strip above the ground in front of it, which
    /// ends in steps that reach over them. They draw right after it, before
    /// whoever stands there.
    Band(usize, u16),
    /// What lies in front of all that the strips of art to stand on draw after.
    Low,
    /// Only the last pixels under one floor: on which side of the object's
    /// front it lies, how many tiles from the front one, and its index.
    LastPixels(usize, u16, u32),
}

impl Part {
    /// Its place among the parts of one object: that in which [`parts`] and
    /// [`Cut::floors`](crate::storeys::Cut::floors) list them.
    pub fn rank(self) -> (u8, usize, u16, u32) {
        match self {
            Self::Whole => (0, 0, 0, 0),
            Self::Strip(side, slot) => (1, side, slot, 0),
            Self::Band(side, slot) => (1, side, slot, 1),
            Self::Low => (2, 0, 0, 0),
            Self::LastPixels(side, slot, floor) => (3, side, slot, floor),
        }
    }
}

/// How standing art over several tiles falls into strips.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Strips {
    /// How many to the left and to the right of the front corner.
    pub counts: [u16; 2],
    footprint: [u16; 2],
    pub underfoot: bool,
}

impl Strips {
    /// How many diagonals behind the footprint's front a strip sorts. What
    /// others stand on sorts one further back than its front tile, where there
    /// is another tile behind that, and so before who stands there.
    pub fn behind(&self, side: usize, slot: u16) -> u16 {
        let further = slot == 0 || slot + 1 < self.footprint[side];
        slot + u16::from(self.underfoot && further)
    }

    /// Every part, each a draw.
    pub fn parts(self) -> impl Iterator<Item = Part> {
        let low = self.underfoot.then_some(Part::Low);
        let sides = [0, 1]
            .into_iter()
            .flat_map(move |side| (1..self.counts[side]).map(move |slot| (side, slot)));
        let strips = [(0, 0)].into_iter().chain(sides);
        strips
            .flat_map(move |(side, slot)| {
                let band = self.behind(side, slot) > 0;
                [
                    Some(Part::Strip(side, slot)),
                    band.then_some(Part::Band(side, slot)),
                ]
            })
            .flatten()
            .chain(low)
    }
}

/// The strips of a view's objects, by ascending object.
pub(crate) type AllStrips = Vec<(u32, Strips)>;

/// The strips of one object.
pub(crate) fn strips_of(strips: &AllStrips, object: u32) -> Option<Strips> {
    let index = strips.binary_search_by_key(&object, |(index, _)| *index);
    index.ok().map(|index| strips[index].1)
}

/// Per object of a view, where among the entries of `list`, by ascending
/// object, its own is.
pub(crate) fn places<T>(count: usize, list: &[T], of: impl Fn(&T) -> u32) -> Vec<Option<u32>> {
    let mut places = vec![None; if list.is_empty() { 0 } else { count }];
    for (place, entry) in (0..).zip(list) {
        places[of(entry) as usize] = Some(place);
    }
    places
}

/// The entry of `list` for an object, as [`places`] has it.
pub(crate) fn find<'a, T>(list: &'a [T], places: &[Option<u32>], object: usize) -> Option<&'a T> {
    let place = places.get(object).copied().flatten()?;
    Some(&list[place as usize])
}

/// The draws of one object, without repeats and last pixels.
pub(crate) fn parts(strips: Option<Strips>) -> impl Iterator<Item = Part> {
    let whole = strips.is_none().then_some(Part::Whole);
    whole
        .into_iter()
        .chain(strips.into_iter().flat_map(Strips::parts))
}

/// The tile a part sorts at, and how many diagonals further back.
pub(crate) fn place(object: &WorldObject, part: Part, strips: Option<Strips>) -> ([i64; 2], i64) {
    let [x, y] = object.tile;
    let [across, down] = object.footprint.map(i64::from);
    let front = [x + across - 1, y + down - 1];
    match part {
        Part::Strip(side, slot) | Part::Band(side, slot) => {
            let mut tile = front;
            tile[side] -= i64::from(slot);
            let behind = strips.map_or(slot, |strips| strips.behind(side, slot));
            let later = i64::from(matches!(part, Part::Band(..)));
            (tile, i64::from(behind - slot) - later)
        }
        Part::Whole | Part::Low | Part::LastPixels(..) => (front, 0),
    }
}

/// The half tiles that a part shows, from its object's front corner to the
/// right, if the art falls into this many to either side. The outermost also
/// show what reaches past them.
pub(crate) fn halves(part: Part, counts: [u16; 2]) -> [f64; 2] {
    let (Part::Strip(side, slot) | Part::Band(side, slot) | Part::LastPixels(side, slot, _)) = part
    else {
        return [f64::NEG_INFINITY, f64::INFINITY];
    };
    let far = |side: usize| {
        if slot + 1 < counts[side] {
            f64::from(slot) + 1.0
        } else {
            f64::INFINITY
        }
    };
    match (slot, side) {
        // The first shows both sides.
        (0, _) => [-far(0), far(1)],
        (_, 0) => [-far(0), -f64::from(slot)],
        _ => [f64::from(slot), far(1)],
    }
}

impl Projector {
    /// The strips of all objects that fall into some.
    pub(crate) fn all_strips(&self, view: &WorldView, objects: &[&WorldObject]) -> AllStrips {
        (0_u32..)
            .zip(objects)
            .filter_map(|(index, object)| Some((index, self.strips_of(view, object)?)))
            .collect()
    }

    /// The strips of standing art over several tiles, or `None` if it draws at
    /// one place: because it covers one tile, is no wider than its front one
    /// or would fall into more pieces than there are part numbers for.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss,
        clippy::manual_clamp
    )]
    pub(crate) fn strips_of(&self, view: &WorldView, object: &WorldObject) -> Option<Strips> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return None;
        };
        if object.footprint == [1, 1] || object.anchor != Anchor::Standing {
            return None;
        }
        let half = f64::from(tile_width) / 2.0;
        let margin = 2.0 / self.zoom;
        let mut counts = [1.0_f64; 2];
        let mut strips = 0.0;
        for reach in reaches(self, view, object) {
            let [left, right] = [margin - reach.across[0], reach.across[1] + margin]
                .map(|reach| (reach / half).ceil());
            counts = [counts[0].max(left), counts[1].max(right)];
            strips += (left + right + 1.0).max(0.0) * reach.quads as f64;
        }
        let counts = std::array::from_fn(|side| {
            let most = f64::from(object.footprint[side]).min(MAXIMUM_STRIPS as f64);
            counts[side].min(most) as u16
        });
        let pieces = SPLIT_PIECES[usize::from(!object.faces.is_empty())];
        let fits = strips <= (MAXIMUM_PIECES / pieces) as f64;
        (fits && (counts != [1, 1] || object.underfoot)).then_some(Strips {
            counts,
            footprint: object.footprint,
            underfoot: object.underfoot,
        })
    }
}
