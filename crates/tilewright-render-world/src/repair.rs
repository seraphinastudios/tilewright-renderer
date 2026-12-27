// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Repairs the draw order of a kept world in which only a few things that stand
//! have changed, such as people who walk, instead of working it out anew, and
//! says which changes leave it as it is, such as those of things that fade.

use crate::{
    Anchor, Cut, Entry, Order, Projector, WorldObject, WorldView, by_place, counted,
    large::{self, Part},
    lines_fit, storeys, textures_of,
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

/// Whether every draw stays where it is after `before` became `after`, and so do
/// the cuts, the floors, the textures and what counts towards the limits: only
/// the looks of its quads may differ, what light and shadow do with it, and what
/// it hides.
#[allow(clippy::float_cmp)] // Any other bits may draw elsewhere.
pub(crate) fn keeps_place(before: &WorldObject, after: &WorldObject) -> bool {
    // Every field is named, so that a new one has to be thought of.
    let WorldObject {
        semantic_id,
        tile,
        footprint,
        layer_rank,
        sub_layer,
        anchor,
        animation,
        offset_px,
        z,
        scale,
        rotation_degrees,
        alpha: _,
        tint: _,
        grayscale: _,
        glow,
        double_draw,
        pickable: _,
        level,
        surface,
        overhead,
        underfoot,
        cliff,
        emissive,
        shadow: _,
        contact,
        water: _,
        show_through: _,
        hidden_line,
        hides: _,
        faces,
    } = before;
    *semantic_id == after.semantic_id
        && *tile == after.tile
        && *footprint == after.footprint
        && (*level, *surface) == (after.level, after.surface)
        && (*layer_rank, *sub_layer) == (after.layer_rank, after.sub_layer)
        && *anchor == after.anchor
        && *z == after.z
        && *offset_px == after.offset_px
        && (*scale, *rotation_degrees) == (after.scale, after.rotation_degrees)
        && [*double_draw, *overhead, *underfoot, *emissive]
            == [
                after.double_draw,
                after.overhead,
                after.underfoot,
                after.emissive,
            ]
        && before.shows_covered() == after.shows_covered()
        && hidden_line.is_some() == after.hidden_line.is_some()
        && *glow == after.glow
        && *contact == after.contact
        && *cliff == after.cliff
        && *animation == after.animation
        && *faces == after.faces
}

/// Whether its [`Charges`](crate::storeys::Charges) hold as well.
pub(crate) fn keeps_charge(before: &WorldObject, after: &WorldObject) -> bool {
    let shows = |object: &WorldObject| (object.show_through > 0.0, object.hidden_line);
    keeps_place(before, after) && shows(before) == shows(after)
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
        if counted(objects, limits).is_none() || !lines_fit(objects) {
            return false;
        }
        let projector = Projector::new(view, limits);
        let whole =
            |object: &WorldObject| projector.quads_per_draw(view, object) * projector.draws(object);
        // Whose draws are made again.
        let mut again = vec![false; objects.len()];
        for (index, before) in changed {
            let object = objects[*index as usize];
            again[*index as usize] = true;
            self.quads = (self.quads - whole(before)).saturating_add(whole(object));
            self.textures.extend(textures_of(object));
        }
        // The limits here are those of a new order. The scene checks that on quads
        // too, but later: here it names the same error as a new world, where
        // something else is wrong besides.
        if self.quads > limits.maximum_quads || self.textures.len() > MAXIMUM_SCENE_TEXTURES {
            return false;
        }
        for cuts in [&mut self.cuts, &mut self.short] {
            cuts.retain(|cut| !again[cut.object as usize]);
        }
        self.strips.retain(|(index, _)| !again[*index as usize]);
        for (index, _) in changed {
            let Ok(cut) = projector.cut_of(view, objects, &self.floors, *index) else {
                return false;
            };
            // Put in one by one, as code to sort them takes 11 KB in browsers.
            if let Some((cut, reaches)) = cut {
                let cuts = if reaches {
                    &mut self.cuts
                } else {
                    &mut self.short
                };
                let at = cuts.partition_point(|other| other.object < *index);
                cuts.insert(at, cut);
            }
            if let Some(strips) = projector.strips_of(view, objects[*index as usize]) {
                let at = self.strips.partition_point(|(other, _)| other < index);
                self.strips.insert(at, (*index, strips));
            }
        }
        let last_draws = self.cuts.iter().map(Cut::last_draws).sum::<usize>();
        if last_draws > limits.maximum_quads {
            return false;
        }
        let moved = self.place_ground(&projector, view, objects, changed);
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
            let strips = large::strips_of(&self.strips, index);
            let cut = storeys::over(&self.cuts, index);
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
        let strips = |at: usize| large::strips_of(&self.strips, near[at]);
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
