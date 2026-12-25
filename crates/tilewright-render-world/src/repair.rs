// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Repairs the draw order of a kept world in which only a few things that stand
//! have changed, such as people who walk, instead of working it out anew.

use crate::{
    Anchor, Cut, Entry, Order, Projector, WorldObject, WorldView, by_place, counted,
    large::{self, Part},
    textures_of,
};
use std::sync::Arc;
use tilewright_scene::{MAXIMUM_SCENE_TEXTURES, SceneLimits};

/// Most changed objects for which it is worth it.
pub(crate) const MOST: usize = 64;

#[cfg(test)]
thread_local! {
    /// How often an order was repaired, for tests to know that they try it.
    pub(crate) static REPAIRED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// An object that changed: its index, and what it was before.
pub(crate) type Changed = (u32, Arc<WorldObject>);

/// Whether an order can be repaired after `before` became `after`: things that
/// stand, hold up nothing and stay on their surface with their footprint. No
/// other object's cut and no floor then changes, nor how much ground
/// [`Projector::floors`] counts.
pub(crate) fn repairable(before: &WorldObject, after: &WorldObject) -> bool {
    let plain = |object: &WorldObject| object.anchor == Anchor::Standing && !object.overhead;
    plain(before)
        && plain(after)
        && before.footprint == after.footprint
        && (before.level, before.surface) == (after.level, after.surface)
}

/// The diagonals of a level whose ground may draw before or after an object:
/// see `holds_back`. The last is that which a repeat of it reaches.
fn holds(object: &WorldObject) -> (i16, [i64; 2]) {
    let [x, y] = object.tile;
    let [across, down] = object.footprint.map(i64::from);
    (object.level, [x + y + 1, x + y + across + down])
}

impl Order {
    /// Makes this the order of `objects`, of which only `changed` are not as
    /// they were when it was made, all of them [`repairable`], in a view whose
    /// other checks and keys still hold. Then it is what
    /// [`draw_order`](crate::draw_order) gives, but for textures that nothing
    /// shows any more.
    ///
    /// Returns `false` if it has to be worked out anew, and is of no more use:
    /// if too much changed or a limit may be passed.
    pub fn repair(
        &mut self,
        view: &WorldView,
        objects: &[&WorldObject],
        changed: &[Changed],
        limits: SceneLimits,
    ) -> bool {
        if counted(objects, limits).is_none() {
            return false;
        }
        let projector = Projector::new(view, limits);
        let whole =
            |object: &WorldObject| projector.quads_per_draw(view, object) * projector.draws(object);
        // The limits here are those of a new order. Those on quads and draws only
        // bound the work: what the scene counts afterwards passes them too.
        // Whose draws are made again.
        let mut again = vec![false; objects.len()];
        for (index, before) in changed {
            let object = objects[*index as usize];
            again[*index as usize] = true;
            self.quads = (self.quads - whole(before)).saturating_add(whole(object));
            self.textures.extend(textures_of(object));
        }
        if self.quads > limits.maximum_quads || self.textures.len() > MAXIMUM_SCENE_TEXTURES {
            return false;
        }
        self.cuts.retain(|cut| !again[cut.object as usize]);
        self.strips.retain(|(index, _)| !again[*index as usize]);
        for (index, _) in changed {
            match projector.cut_of(view, objects, &self.floors, *index) {
                Ok(cut) => self.cuts.extend(cut),
                Err(_) => return false,
            }
            let strips = projector.strips_of(view, objects[*index as usize]);
            self.strips.extend(strips.map(|strips| (*index, strips)));
        }
        self.cuts.sort_by_key(|cut| cut.object);
        self.strips.sort_by_key(|(index, _)| *index);
        let last_draws = self.cuts.iter().map(Cut::last_draws).sum::<usize>();
        if last_draws > limits.maximum_quads {
            return false;
        }
        let strips_at = large::places(objects.len(), &self.strips, |(index, _)| *index);
        let moved = self.place_ground(&projector, view, objects, changed, &strips_at);
        for index in &moved {
            again[*index as usize] = true;
        }

        let mut fresh: Vec<Entry> = Vec::new();
        self.entries.retain(|(_, own, draw)| {
            if again[draw.object as usize] {
                return false;
            }
            if let Part::LastPixels(side, slot, floor) = draw.part
                && again[floor as usize]
            {
                let object = objects[draw.object as usize];
                let floor = (side, slot, floor);
                let key = projector.under(view, objects, &self.after, object, floor);
                fresh.push((key, *own, *draw));
                return false;
            }
            true
        });
        for index in changed.iter().map(|(index, _)| *index).chain(moved) {
            let at = index as usize;
            let strips = large::find(&self.strips, &strips_at, at).map(|(_, strips)| *strips);
            let cut = self.cuts.binary_search_by_key(&index, |cut| cut.object);
            let cut = cut.ok().map(|cut| &self.cuts[cut]);
            projector.entries(view, objects, index, strips, cut, &self.after, &mut fresh);
        }
        if self.entries.len() + fresh.len() > limits.maximum_quads.saturating_mul(2) {
            return false;
        }
        fresh.sort_unstable_by(by_place);
        insert(&mut self.entries, &fresh);
        #[cfg(test)]
        REPAIRED.with(|count| count.set(count.get() + 1));
        true
    }

    /// Finds anew what the ground near the changed objects draws after. Returns
    /// that which now draws elsewhere.
    fn place_ground(
        &mut self,
        projector: &Projector,
        view: &WorldView,
        objects: &[&WorldObject],
        changed: &[Changed],
        strips_at: &[Option<u32>],
    ) -> Vec<u32> {
        // Seen from above, ground has no such place.
        if self.after.is_empty() {
            return Vec::new();
        }
        let held: Vec<_> = changed
            .iter()
            .flat_map(|(index, before)| [holds(before), holds(objects[*index as usize])])
            .collect();
        // The ground there, and all that may hold it back.
        let near: Vec<u32> = (0..)
            .zip(objects)
            .filter(|(_, object)| {
                let (own, [first, last]) = holds(object);
                let meets = |(level, [from, to]): &(i16, [i64; 2])| {
                    own == *level && first - 1 <= *to && last >= *from
                };
                held.iter().any(meets)
            })
            .map(|(index, _)| index)
            .collect();
        let there: Vec<_> = near.iter().map(|index| objects[*index as usize]).collect();
        let strips = |at: usize| {
            let strips = large::find(&self.strips, strips_at, near[at] as usize);
            strips.map(|(_, strips)| *strips)
        };
        let after = projector.ground_after(view, &there, &strips, self.ground_reach);
        let mut moved = Vec::new();
        for ((index, object), after) in near.iter().zip(&there).zip(after) {
            let diagonal = object.tile[0] + object.tile[1];
            // Of other ground, not all that holds it back is here.
            let known = held.iter().any(|(level, [from, to])| {
                object.level == *level && (*from..=*to).contains(&diagonal)
            });
            if known && object.anchor == Anchor::Ground && self.after[*index as usize] != after {
                self.after[*index as usize] = after;
                moved.push(*index);
            }
        }
        moved
    }
}

/// Puts entries, in order, in their places among others.
fn insert(entries: &mut Vec<Entry>, fresh: &[Entry]) {
    let mut unmoved = entries.len();
    entries.extend_from_slice(fresh);
    let mut end = entries.len();
    for entry in fresh.iter().rev() {
        let at = entries[..unmoved].partition_point(|known| by_place(known, entry).is_lt());
        end -= unmoved - at;
        entries.copy_within(at..unmoved, end);
        unmoved = at;
        end -= 1;
        entries[end] = *entry;
    }
}
