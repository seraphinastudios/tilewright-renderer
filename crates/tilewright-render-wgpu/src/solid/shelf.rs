// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Which points of posed models are kept, and where.

use std::collections::{BTreeMap, HashMap};
use tilewright_render_api::Error;

/// Points are given out in blocks of so many.
const BLOCK: u32 = 64;

/// A pose of one level of detail of a model. Models have numbers of their own, as
/// their names are long.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(super) struct PoseKey {
    pub model: u64,
    pub level: u8,
    /// The body and its pose, for a thing that is not still.
    pub pose: Option<(u64, u16)>,
}

/// Points in a row, counted in blocks.
#[derive(Clone, Copy, Debug)]
struct Kept {
    first: u32,
    count: u32,
    /// The frame that last needed it.
    used: u64,
}

/// More points in one frame than there is room for.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Full;

impl From<Full> for Error {
    fn from(_: Full) -> Self {
        let what = "solid scene: its poses have more points than the graphics card keeps";
        Self::Resource(what.to_owned())
    }
}

/// Room for a number of points. What was not needed for longest goes first.
pub(super) struct Shelf {
    blocks: u32,
    kept: HashMap<PoseKey, Kept>,
    /// The free rows of blocks: where each begins, and how many they are.
    free: BTreeMap<u32, u32>,
    frame: u64,
}

impl Shelf {
    pub fn new(points: u32) -> Self {
        let blocks = points / BLOCK;
        Self {
            blocks,
            kept: HashMap::new(),
            free: BTreeMap::from([(0, blocks)]),
            frame: 0,
        }
    }

    /// Whether there is room for all poses of a frame, each once, with its number of
    /// points.
    ///
    /// # Errors
    /// [`Full`] if not.
    pub fn check(&self, needed: &[(PoseKey, u32)]) -> Result<(), Full> {
        let blocks = |points: u32| u64::from(points.div_ceil(BLOCK));
        let all: u64 = needed.iter().map(|(_, points)| blocks(*points)).sum();
        if all > u64::from(self.blocks) {
            return Err(Full);
        }
        Ok(())
    }

    /// Finds room for all poses of a frame. Returns those that are new and have to be
    /// written, with their first point.
    ///
    /// # Errors
    /// As [`Self::check`]. Nothing changes then.
    pub fn frame(&mut self, needed: &[(PoseKey, u32)]) -> Result<Vec<(PoseKey, u32)>, Full> {
        self.check(needed)?;
        self.frame += 1;
        let mut missing = Vec::new();
        for (key, points) in needed {
            match self.kept.get_mut(key) {
                Some(kept) => kept.used = self.frame,
                None => missing.push((*key, *points)),
            }
        }
        if missing.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(new) = self.place(&missing) {
            return Ok(new);
        }
        // There is room for all, but in pieces that are too small. So all go together
        // anew, which leaves no holes.
        self.kept.clear();
        self.free = BTreeMap::from([(0, self.blocks)]);
        self.place(needed).ok_or(Full)
    }

    /// The first point of a pose that the last frame needed.
    pub fn first(&self, key: &PoseKey) -> Option<u32> {
        self.kept.get(key).map(|kept| kept.first * BLOCK)
    }

    fn place(&mut self, missing: &[(PoseKey, u32)]) -> Option<Vec<(PoseKey, u32)>> {
        // Found when first needed: the oldest last, to take them from the end.
        let mut old: Option<Vec<(u64, PoseKey)>> = None;
        let mut new = Vec::with_capacity(missing.len());
        for (key, points) in missing {
            let count = points.div_ceil(BLOCK);
            let first = loop {
                if let Some(first) = self.take(count) {
                    break first;
                }
                let old = old.get_or_insert_with(|| {
                    let unused = self.kept.iter().filter(|(_, kept)| kept.used < self.frame);
                    let mut old: Vec<_> = unused.map(|(key, kept)| (kept.used, *key)).collect();
                    old.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
                    old
                });
                let (_, key) = old.pop()?;
                if let Some(kept) = self.kept.remove(&key) {
                    self.give_back(kept.first, kept.count);
                }
            };
            let used = self.frame;
            self.kept.insert(*key, Kept { first, count, used });
            new.push((*key, first * BLOCK));
        }
        Some(new)
    }

    fn take(&mut self, count: u32) -> Option<u32> {
        let (first, free) = self
            .free
            .iter()
            .find(|(_, free)| **free >= count)
            .map(|(first, free)| (*first, *free))?;
        self.free.remove(&first);
        if free > count {
            self.free.insert(first + count, free - count);
        }
        Some(first)
    }

    /// Joins free blocks that lie side by side.
    fn give_back(&mut self, mut first: u32, mut count: u32) {
        if let Some(after) = self.free.remove(&(first + count)) {
            count += after;
        }
        if let Some((before, free)) = self.free.range(..first).next_back()
            && before + free == first
        {
            first = *before;
            count += free;
        }
        self.free.insert(first, count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(model: u64) -> PoseKey {
        PoseKey {
            model,
            level: 0,
            pose: None,
        }
    }

    fn all(models: impl IntoIterator<Item = u64>, points: u32) -> Vec<(PoseKey, u32)> {
        models
            .into_iter()
            .map(|model| (key(model), points))
            .collect()
    }

    #[test]
    fn what_was_not_needed_for_longest_goes_first() {
        let mut shelf = Shelf::new(4 * BLOCK);
        assert_eq!(
            shelf.frame(&all(1..=4, 1)).unwrap(),
            [(key(1), 0), (key(2), 64), (key(3), 128), (key(4), 192)]
        );
        assert_eq!(shelf.frame(&all([1, 2, 4], BLOCK)), Ok(Vec::new()));
        assert_eq!(shelf.frame(&all([2, 4], BLOCK)), Ok(Vec::new()));
        // 3 is the oldest, then 1.
        assert_eq!(shelf.frame(&all([5], 1)).unwrap(), [(key(5), 128)]);
        assert_eq!(shelf.first(&key(3)), None);
        assert_eq!(shelf.first(&key(1)), Some(0));
        assert_eq!(shelf.frame(&all([6, 2, 4, 5], 1)).unwrap(), [(key(6), 0)]);
        assert_eq!(shelf.first(&key(1)), None);
    }

    #[test]
    fn more_than_there_is_room_for_is_refused_and_changes_nothing() {
        let mut shelf = Shelf::new(4 * BLOCK);
        shelf.frame(&all(1..=3, 1)).unwrap();
        assert_eq!(shelf.frame(&all(4..=8, 1)), Err(Full));
        assert_eq!(shelf.frame(&all([9], 4 * BLOCK + 1)), Err(Full));
        assert_eq!(shelf.first(&key(1)), Some(0));
        assert_eq!(shelf.frame(&all([9], 4 * BLOCK)).unwrap(), [(key(9), 0)]);
    }

    #[test]
    fn holes_are_closed_when_a_large_pose_needs_them() {
        let mut shelf = Shelf::new(4 * BLOCK);
        shelf.frame(&all(1..=4, 1)).unwrap();
        // Two free blocks that do not lie side by side.
        let mut needed = all([2, 4], 1);
        needed.extend(all([5], 2 * BLOCK));
        let mut new = shelf.frame(&needed).unwrap();
        new.sort_by_key(|(_, first)| *first);
        assert_eq!(new, [(key(2), 0), (key(4), 64), (key(5), 128)]);
        // Side by side they are joined.
        shelf.frame(&all([5], 2 * BLOCK)).unwrap();
        assert_eq!(shelf.frame(&all([6], 4 * BLOCK)).unwrap(), [(key(6), 0)]);
    }

    #[test]
    fn poses_never_share_points() {
        let mut shelf = Shelf::new(100 * BLOCK);
        let mut dice = 7_u64;
        let mut next = |below: u64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            dice % below
        };
        for _ in 0..2_000 {
            let models: std::collections::BTreeSet<_> = (0..=next(12)).map(|_| next(60)).collect();
            // Each model always has the same number of points, of up to 8 blocks.
            let points = |model: u64| u32::try_from(1 + model * 53 % 512).unwrap();
            let needed: Vec<_> = models.iter().map(|at| (key(*at), points(*at))).collect();
            shelf.frame(&needed).unwrap();
            let mut taken = vec![0; 100];
            for (key, kept) in &shelf.kept {
                assert_eq!(kept.count, points(key.model).div_ceil(BLOCK));
                for block in kept.first..kept.first + kept.count {
                    taken[block as usize] += 1;
                }
            }
            for (first, count) in &shelf.free {
                for block in *first..first + count {
                    taken[block as usize] += 1;
                }
            }
            assert_eq!(taken, vec![1; 100]);
            assert!(needed.iter().all(|(key, _)| shelf.first(key).is_some()));
        }
    }
}
