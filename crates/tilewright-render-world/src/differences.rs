// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where two rectangles of tiles say something else of the world.
//!
//! A game that follows somebody sends a field again when they walk on: the
//! rectangle lies elsewhere, but says the same of nearly all tiles.

use crate::{HeightField, WorldObject, levels::heights_ok, surfaces::SurfaceKey};
use std::collections::BTreeMap;

/// How far around its footprint an object depends on the ground.
const GROUND_REACH: i64 = 2;

/// The tiles that a field covers, row by row.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Area {
    pub origin: [i64; 2],
    pub width: u32,
    pub height: u32,
}

impl Area {
    fn size(&self) -> [i64; 2] {
        [self.width, self.height].map(i64::from)
    }

    /// Where the cells of a row of the world begin among those of the field,
    /// counted from its first column, if it has that row.
    fn row(&self, y: i64) -> Option<usize> {
        let row = y.checked_sub(self.origin[1])?;
        let there = (0..i64::from(self.height)).contains(&row);
        let first = there.then(|| row.checked_mul(i64::from(self.width)))??;
        usize::try_from(first).ok()
    }
}

/// The tiles of the world of which one field does not say what another does.
#[derive(Debug, Default)]
pub(crate) struct Differences {
    first: [i64; 2],
    width: usize,
    tiles: Vec<bool>,
    /// The fields lie too far apart to compare.
    all: bool,
}

impl Differences {
    /// Compares two fields tile by tile of the world. `differ` gets the place
    /// of a tile's cell in the one and in the other, or `None` for a tile that
    /// a field does not cover, and is not asked where neither does.
    pub fn between(
        before: Area,
        after: Area,
        differ: impl Fn(Option<usize>, Option<usize>) -> bool,
    ) -> Self {
        // Where a field without tiles lies says nothing, nor how long it is.
        let none_at = |area: Area, other: Area| {
            let nothing = Area {
                origin: other.origin,
                width: 0,
                height: 0,
            };
            if area.size().contains(&0) {
                nothing
            } else {
                area
            }
        };
        let before = none_at(before, after);
        let after = none_at(after, before);
        let areas = [before, after];
        let end = |area: &Area, axis: usize| area.origin[axis].saturating_add(area.size()[axis]);
        let first = [0, 1].map(|axis| before.origin[axis].min(after.origin[axis]));
        let size = [0, 1].map(|axis| {
            let end = end(&before, axis).max(end(&after, axis));
            usize::try_from(end.saturating_sub(first[axis])).unwrap_or(usize::MAX)
        });
        let cells = |area: &Area| u64::from(area.width) * u64::from(area.height);
        let most = (cells(&before) + cells(&after)).saturating_mul(4);
        let across = size[0].saturating_mul(size[1]);
        if u64::try_from(across).is_ok_and(|across| across > most) {
            return Self {
                all: true,
                ..Self::default()
            };
        }
        let mut tiles = Vec::with_capacity(across);
        // How far the columns of either begin after the first.
        let shift = areas.map(|area| usize::try_from(area.origin[0] - first[0]).unwrap_or(0));
        #[allow(clippy::cast_possible_wrap)]
        for y in 0..size[1] {
            let rows = areas.map(|area| area.row(first[1] + y as i64));
            let cell = |field: usize, x: usize| {
                let column = x.checked_sub(shift[field])?;
                (column < areas[field].width as usize).then(|| Some(rows[field]? + column))?
            };
            tiles.extend((0..size[0]).map(|x| match [cell(0, x), cell(1, x)] {
                [None, None] => false,
                [before, after] => differ(before, after),
            }));
        }
        Self {
            first,
            width: size[0],
            tiles,
            all: false,
        }
    }

    /// Whether there are any.
    pub fn any(&self) -> bool {
        self.all || self.tiles.contains(&true)
    }

    /// Whether any lie within `reach` tiles of a footprint.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn near(&self, tile: [i64; 2], footprint: [u16; 2], reach: i64) -> bool {
        if self.all {
            return true;
        }
        if self.width == 0 {
            return false;
        }
        let size = [self.width, self.tiles.len() / self.width];
        let size = size.map(|size| i64::try_from(size).unwrap_or(i64::MAX));
        let [across, down] = [0, 1].map(|axis| {
            let first = tile[axis] - reach - self.first[axis];
            let end = first + i64::from(footprint[axis]) + 2 * reach;
            let inside = |at: i64| at.clamp(0, size[axis]) as usize;
            inside(first)..inside(end)
        });
        across.start < across.end
            && down
                .into_iter()
                .any(|row| self.tiles[row * self.width..][across.clone()].contains(&true))
    }
}

/// The surfaces whose heights changed, and where.
pub(crate) struct GroundChanges(BTreeMap<SurfaceKey, Differences>);

impl GroundChanges {
    /// Compares surfaces that were replaced: what they were and what they are.
    /// Invalid fields are left out, as no view that has one is drawn.
    pub fn new<'a>(
        fields: impl Iterator<Item = (SurfaceKey, &'a HeightField, &'a HeightField)>,
    ) -> Self {
        let area = |field: &HeightField| Area {
            origin: field.origin,
            width: field.width,
            height: field.height,
        };
        let changes = fields
            .filter(|(_, before, after)| heights_ok(after).is_ok() && before != after)
            .map(|(key, before, after)| {
                let get = |field: &'a HeightField, cell: Option<usize>| field.heights.get(cell?);
                // Outside a field is not the same as a hole in it.
                let found = Differences::between(area(before), area(after), |was, is| {
                    get(before, was) != get(after, is)
                });
                (key, found)
            });
        Self(changes.filter(|(_, found)| found.any()).collect())
    }

    /// Whether the ground changed that an object's quads depend on, and what they
    /// count towards the limits. Where ground draws also depends on what stands
    /// on other surfaces of its level, which this does not look at.
    pub fn under(&self, object: &WorldObject) -> bool {
        // Surfaces never join each other.
        let own = self.0.get(&(object.level, object.surface));
        own.is_some_and(|own| own.near(object.tile, object.footprint, GROUND_REACH))
    }

    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(origin: [i64; 2], width: u32, height: u32) -> Area {
        Area {
            origin,
            width,
            height,
        }
    }

    /// The tiles that differ, one by one.
    fn found(changes: &Differences) -> Vec<[i64; 2]> {
        let place = |index: usize| {
            let place = [index % changes.width, index / changes.width];
            [0, 1].map(|axis| changes.first[axis] + i64::try_from(place[axis]).unwrap())
        };
        let tiles = (0..changes.tiles.len()).filter(|index| changes.tiles[*index]);
        tiles.map(place).collect()
    }

    #[test]
    fn fields_are_compared_by_the_tiles_of_the_world() {
        // A window that moves over a world in which one tile changes.
        let world = |[x, y]: [i64; 2]| x * 10 + y;
        let read = |area: Area| -> Vec<i64> {
            let rows = 0..i64::from(area.height);
            rows.flat_map(|y| (0..i64::from(area.width)).map(move |x| [x, y]))
                .map(|[x, y]| world([area.origin[0] + x, area.origin[1] + y]))
                .collect()
        };
        for (before, after) in [
            (area([0, 0], 4, 3), area([1, 0], 4, 3)),
            (area([0, 0], 4, 3), area([-1, -2], 4, 3)),
            (area([2, 1], 2, 2), area([0, 0], 6, 5)),
            (area([0, 0], 6, 5), area([2, 1], 2, 2)),
            (area([0, 0], 3, 3), area([5, 0], 3, 3)),
            (area([-3, 7], 5, 1), area([-3, 7], 5, 1)),
            (area([0, 0], 0, 0), area([4, 4], 2, 2)),
        ] {
            let (old, mut new) = (read(before), read(after));
            let other = after.origin;
            new[0] += 1;
            let what = format!("{before:?} {after:?}");
            let get = |cells: &[i64], cell: Option<usize>| cell.map(|cell| cells[cell]);
            let changes =
                Differences::between(before, after, |was, is| get(&old, was) != get(&new, is));
            let has = |area: &Area, tile: [i64; 2]| {
                (0..2)
                    .all(|axis| (0..area.size()[axis]).contains(&(tile[axis] - area.origin[axis])))
            };
            let all = (-9..15).flat_map(|y| (-9..15).map(move |x| [x, y]));
            let mut wanted: Vec<_> = all
                .filter(|tile| has(&before, *tile) != has(&after, *tile) || *tile == other)
                .collect();
            wanted.sort_by_key(|[x, y]| [*y, *x]);
            assert_eq!(found(&changes), wanted, "{what}");
            assert!(changes.any(), "{what}");
            for tile in (-9..15).flat_map(|y| (-9..15).map(move |x| [x, y])) {
                let near = wanted.iter().any(|[x, y]| {
                    (tile[0] - 1..tile[0] + 3).contains(x) && (tile[1] - 1..tile[1] + 2).contains(y)
                });
                assert_eq!(changes.near(tile, [2, 1], 1), near, "{what} {tile:?}");
            }
            // Nothing else is asked about.
            let same = Differences::between(before, after, |was, is| {
                assert!(was.is_some() || is.is_some());
                false
            });
            assert!(!same.any() && !same.near([0, 0], [9, 9], 9), "{what}");
        }
    }

    #[test]
    fn fields_far_apart_differ_everywhere() {
        let far = area([1 << 40, -(1 << 40)], 2, 2);
        let changes = Differences::between(area([0, 0], 2, 2), far, |_, _| false);
        assert!(changes.any() && changes.near([7, 7], [1, 1], 0));
        let nothing = area([1 << 40, 0], 0, 0);
        let changes = Differences::between(area([0, 0], 0, 0), nothing, |_, _| true);
        assert!(!changes.any() && !changes.near([0, 0], [1, 1], 9));
    }

    #[test]
    fn fields_without_tiles_have_no_size() {
        let long = [area([3, 0], 0, u32::MAX), area([0, 3], u32::MAX, 0)];
        let some = area([5, 5], 2, 1);
        for empty in long {
            for other in long {
                let changes = Differences::between(empty, other, |_, _| true);
                assert!(!changes.any() && !changes.near([0, 0], [9, 9], 9));
            }
            for (before, after) in [(empty, some), (some, empty)] {
                let changes = Differences::between(before, after, |_, _| true);
                assert_eq!(found(&changes), [[5, 5], [6, 5]]);
            }
        }
    }
}
