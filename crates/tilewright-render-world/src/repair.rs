// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Repairs the draw order of a kept world of which only a part has changed, such
//! as people who walk and land that comes into view and goes, instead of working
//! it out anew, and says which changes leave it as it is, such as those of things
//! that fade.

use crate::{
    Anchor, Entry, GroundKey, Order, Projector, WorldObject, WorldView, by_place, counted,
    differences::GroundChanges,
    large::{self, Part},
    lines_fit, storeys,
    surfaces::Terrain,
    textures_of, widest_ground,
};
use std::sync::Arc;
use tilewright_scene::{MAXIMUM_SCENE_TEXTURES, SceneLimits};

/// Most people for whose steps only the ground around them is looked at anew. For
/// more, all of it takes no longer.
pub(crate) const MOST_NEAR: usize = 64;

/// Most tiles of one piece of ground that are looked at one by one.
const MOST_TILES: u32 = 256;

/// Most tiles of changed floors, together, under which cuts are looked for. For
/// more, a new order takes no longer.
const MOST_ROOF_TILES: u64 = 1 << 14;

#[cfg(test)]
thread_local! {
    /// How often an order was repaired, for tests to know that they try it.
    pub(crate) static REPAIRED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What of a world's objects is not where it was.
#[derive(Default)]
pub(crate) struct Moves {
    /// The index of every object that is new or draws elsewhere, with what it was
    /// before if it was there, ascending.
    pub changed: Vec<(u32, Option<Arc<WorldObject>>)>,
    /// Those that are no longer there.
    pub gone: Vec<Arc<WorldObject>>,
    /// Per object before, its index now, or `None` if it is gone. `None` if all
    /// have the same as before.
    pub places: Option<Vec<Option<u32>>>,
    /// The objects, ascending, that are not among the changed but whose ground
    /// changed.
    pub ground: Vec<u32>,
}

impl Moves {
    /// What became of the objects `before`, on ground that changed so. Both lists
    /// are by ascending identity.
    pub fn new(
        before: &[Arc<WorldObject>],
        after: &[Arc<WorldObject>],
        ground: &GroundChanges,
    ) -> Self {
        let mut moves = Self::default();
        let mut places = Vec::with_capacity(before.len());
        let mut old = before.iter().peekable();
        for (index, object) in (0_u32..).zip(after) {
            while let Some(gone) = old.next_if(|old| old.semantic_id < object.semantic_id) {
                moves.gone.push(Arc::clone(gone));
                places.push(None);
            }
            let known = old.next_if(|old| old.semantic_id == object.semantic_id);
            if known.is_some() {
                places.push(Some(index));
            }
            if known.is_none_or(|known| !Arc::ptr_eq(known, object) && !keeps_place(known, object))
            {
                moves.changed.push((index, known.cloned()));
            } else if ground.any() && ground.under(object) {
                moves.ground.push(index);
            }
        }
        for gone in old {
            moves.gone.push(Arc::clone(gone));
            places.push(None);
        }
        // Without the last of both, one that comes may take the place of one
        // that goes.
        let all_stay = moves.gone.is_empty() && before.len() == after.len();
        moves.places = (!all_stay).then_some(places);
        moves
    }

    /// Whether everything draws where it did.
    pub fn is_empty(&self) -> bool {
        self.changed.is_empty() && self.gone.is_empty() && self.ground.is_empty()
    }

    /// All that is not where it was, as it was before and as one of `objects`.
    fn both<'a>(&'a self, objects: &'a [&WorldObject]) -> impl Iterator<Item = &'a WorldObject> {
        let changed = self.changed.iter().flat_map(|(index, before)| {
            let after = objects[*index as usize];
            before.as_deref().into_iter().chain([after])
        });
        changed.chain(self.gone.iter().map(|gone| &**gone))
    }

    /// Whether only a few that stand are not where they were, on the same ground.
    fn few_stand(&self, objects: &[&WorldObject]) -> bool {
        let few = self.changed.len() + self.gone.len() <= MOST_NEAR;
        let mut both = self.both(objects);
        self.ground.is_empty() && few && both.all(|object| object.anchor == Anchor::Standing)
    }

    /// Whether the [`Floors`](crate::storeys::Floors) are still the same.
    fn keeps_floors(&self, objects: &[&WorldObject]) -> bool {
        self.places.is_none()
            && self.changed.iter().all(|(index, before)| {
                let after = objects[*index as usize];
                before.as_deref().is_some_and(|before| {
                    !lies_over(before)
                        && !lies_over(after)
                        && before.footprint == after.footprint
                        && (before.level, before.surface) == (after.level, after.surface)
                })
            })
    }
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
        cover: _,
        show_through: _,
        hidden_line,
        hides: _,
        faces,
        picture,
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
        && *picture == after.picture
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

/// Whether an object is one that may lie over others, as the
/// [`Floors`](crate::storeys::Floors) list them.
fn lies_over(object: &WorldObject) -> bool {
    object.overhead || object.anchor == Anchor::Ground
}

/// Whether an object lies on a surface that is there, has ground on all of its
/// tiles if it is ground itself, and shows no picture that the view lacks.
fn lies_well(view: &WorldView, object: &WorldObject) -> bool {
    let level = object.level == 0 || view.levels.contains_key(&object.level);
    let place = (object.level, object.surface);
    if object.picture.is_some() && object.picture_in(view).is_none() {
        return false;
    }
    if !level || object.surface != 0 && !view.surfaces.contains_key(&place) {
        return false;
    }
    let terrain = Terrain::of(view, object);
    // Of more, a new order finds it out sooner.
    let [across, down] = object.footprint.map(u32::from);
    object.anchor != Anchor::Ground
        || across * down <= MOST_TILES
            && crate::levels::tiles(object).all(|[x, y]| {
                let outside = terrain.heights.index(x, y).is_none();
                terrain.heights.get(x, y).is_some() || terrain.open && outside
            })
}

/// The tiles of floors that are not what they were, by tile, and how high each
/// lies: a number that grows with its level and surface. Tiles are `((0, x), y,
/// 0)`, as code to sort pairs of numbers of another kind weighs on browsers.
struct Roofs(Vec<(GroundKey, u32)>);

impl Roofs {
    fn new<'a>(floors: impl Iterator<Item = &'a WorldObject>) -> Self {
        let mut roofs: Vec<(GroundKey, u32)> = floors
            .flat_map(|floor| {
                let height = Self::height(floor);
                crate::levels::tiles(floor).map(move |[x, y]| (((0, x), y, 0), height))
            })
            .collect();
        roofs.sort_unstable();
        Self(roofs)
    }

    fn height(object: &WorldObject) -> u32 {
        (u32::from(object.level.abs_diff(i16::MIN)) << 16) | u32::from(object.surface)
    }

    /// Whether one lies over a tile along the front of an object.
    fn over(&self, object: &WorldObject) -> bool {
        if self.0.is_empty() || object.anchor != Anchor::Standing {
            return false;
        }
        let own = Self::height(object);
        let [x, y] = object.tile;
        let [across, down] = object.footprint.map(i64::from);
        let [front_x, front_y] = [x + across - 1, y + down - 1];
        let sides = (x..=front_x)
            .map(|x| [x, front_y])
            .chain((y..front_y).map(|y| [front_x, y]));
        sides.into_iter().any(|[x, y]| {
            let key = ((0, x), y, 0);
            let start = self.0.partition_point(|(tile, _)| *tile < key);
            let mut roofs = self.0[start..].iter().take_while(|(tile, _)| *tile == key);
            roofs.any(|(_, height)| *height > own)
        })
    }
}

impl Order {
    /// Makes this the order of `objects`, of which only what `moves` names is not
    /// as it was when it was made, in a view whose other checks and keys still
    /// hold. Then it is what [`draw_order`](crate::draw_order) gives, but for
    /// textures that nothing shows any more.
    ///
    /// Returns `false` if it has to be worked out anew, and is of no more use:
    /// if something is not valid or a limit may be passed. A new order then says
    /// which.
    pub fn repair(
        &mut self,
        view: &WorldView,
        objects: &[&WorldObject],
        moves: &Moves,
        limits: SceneLimits,
    ) -> bool {
        let count = moves.changed.len() + moves.gone.len() + moves.ground.len();
        if count > objects.len() / 2 && count > MOST_NEAR {
            return false;
        }
        if counted(objects, limits).is_none() || !lines_fit(objects) {
            return false;
        }
        if let Some(places) = &moves.places {
            self.renumber(places, objects.len());
        }
        let projector = Projector::new(view, limits);
        // Whose draws are made again.
        let mut again = vec![false; objects.len()];
        let changed = moves.changed.iter().map(|(index, _)| *index);
        for index in changed.chain(moves.ground.iter().copied()) {
            let (at, object) = (index as usize, objects[index as usize]);
            if !lies_well(view, object) {
                return false;
            }
            again[at] = true;
            self.quads[at] = projector.quads_per_draw(view, object) * projector.draws(object);
        }
        for (index, _) in &moves.changed {
            self.textures
                .extend(textures_of(view, objects[*index as usize]));
        }
        // The limits here are those of a new order. The scene checks that on quads
        // too, but later: here it names the same error as a new world, where
        // something else is wrong besides.
        if self.whole_quads() > limits.maximum_quads || self.textures.len() > MAXIMUM_SCENE_TEXTURES
        {
            return false;
        }
        self.strips = projector.all_strips(view, objects);
        if !self.cut_again(&projector, view, objects, moves, &mut again, limits) {
            return false;
        }
        let after = if moves.few_stand(objects) {
            self.ground_near(&projector, view, objects, moves)
        } else {
            self.ground_reach = widest_ground(objects, projector.half_width());
            let strips_at = large::places(objects.len(), &self.strips, |(object, _)| *object);
            let strips = |index: usize| large::find(&self.strips, &strips_at, index);
            let strips = |index: usize| strips(index).map(|(_, strips)| *strips);
            projector.ground_after(view, objects, &strips, self.ground_reach)
        };
        for (again, places) in again.iter_mut().zip(self.after.iter().zip(&after)) {
            *again |= places.0 != places.1;
        }
        self.after = after;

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
        for (index, _) in (0_u32..).zip(&again).filter(|(_, again)| **again) {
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

    /// Follows objects to their new indices, of which there are `count`. They
    /// keep their sequence, and so do their draws. What is gone leaves its cuts
    /// in others behind: they are found anew.
    fn renumber(&mut self, places: &[Option<u32>], count: usize) {
        self.entries.retain_mut(|(.., draw)| {
            let Some(object) = places[draw.object as usize] else {
                return false;
            };
            draw.object = object;
            if let Part::LastPixels(.., floor) = &mut draw.part {
                let Some(place) = places[*floor as usize] else {
                    return false;
                };
                *floor = place;
            }
            true
        });
        for cuts in [&mut self.cuts, &mut self.short] {
            cuts.retain_mut(|cut| cut.renumber(places));
        }
        let pairs = || {
            (0..)
                .zip(places)
                .filter_map(|(old, new)| Some((old, (*new)? as usize)))
        };
        let mut quads = vec![0; count];
        pairs().for_each(|(old, new): (usize, _)| quads[new] = self.quads[old]);
        self.quads = quads;
        // Seen from above, ground has no such place.
        if !self.after.is_empty() {
            let mut after = vec![None; count];
            pairs().for_each(|(old, new)| after[new] = self.after[old]);
            self.after = after;
        }
    }

    /// Finds anew what cuts the objects that are made `again` and all that stand
    /// under floors that are not what they were, and marks those that are cut in
    /// another way. Returns `false` as [`Self::repair`] does.
    fn cut_again(
        &mut self,
        projector: &Projector,
        view: &WorldView,
        objects: &[&WorldObject],
        moves: &Moves,
        again: &mut [bool],
        limits: SceneLimits,
    ) -> bool {
        if !moves.keeps_floors(objects) {
            let Ok(floors) = projector.floors(view, objects) else {
                return false;
            };
            self.floors = floors;
        }
        // Without floors nothing is cut, and no limit holds for the tiles looked at
        // below.
        if self.floors.is_empty() {
            for cut in self.cuts.drain(..).chain(self.short.drain(..)) {
                again[cut.object as usize] = true;
            }
            return true;
        }
        let ground = moves.ground.iter().map(|index| objects[*index as usize]);
        let floors = || {
            moves
                .both(objects)
                .chain(ground.clone())
                .filter(|o| lies_over(o))
        };
        let tiles =
            |floor: &WorldObject| u64::from(floor.footprint[0]) * u64::from(floor.footprint[1]);
        if floors().map(tiles).sum::<u64>() > MOST_ROOF_TILES {
            return false;
        }
        let roofs = Roofs::new(floors());
        let mut found = [Vec::new(), Vec::new()];
        for (index, object) in (0_u32..).zip(objects) {
            let at = index as usize;
            if !again[at] && !roofs.over(object) {
                continue;
            }
            let Ok(cut) = projector.cut_of(view, objects, &self.floors, index) else {
                return false;
            };
            let cuts = match cut {
                Some((cut, true)) => [Some(cut), None],
                Some((cut, false)) => [None, Some(cut)],
                None => [None, None],
            };
            let known = [&self.cuts, &self.short].map(|cuts| storeys::over(cuts, index));
            if known != cuts.each_ref().map(Option::as_ref) {
                again[at] = true;
                for (found, cut) in found.iter_mut().zip(cuts) {
                    found.push((index, cut));
                }
            }
        }
        for (cuts, found) in [&mut self.cuts, &mut self.short].into_iter().zip(found) {
            storeys::replace(cuts, found);
        }
        let last_draws = self
            .cuts
            .iter()
            .map(storeys::Cut::last_draws)
            .sum::<usize>();
        last_draws <= limits.maximum_quads
    }

    /// Finds anew what the ground near a few that stood or stand elsewhere draws
    /// after, and gives that of all objects.
    fn ground_near(
        &self,
        projector: &Projector,
        view: &WorldView,
        objects: &[&WorldObject],
        moves: &Moves,
    ) -> Vec<Option<u16>> {
        let mut all = self.after.clone();
        if all.is_empty() {
            return all;
        }
        let held: Vec<_> = moves.both(objects).map(holds).collect();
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
        for ((index, object), after) in near.iter().zip(&there).zip(after) {
            let diagonal = object.tile[0] + object.tile[1];
            // Of other ground, not all that holds it back is here.
            let known = held.iter().any(|(level, [from, to])| {
                object.level == *level && (*from..=*to).contains(&diagonal)
            });
            if known && object.anchor == Anchor::Ground {
                all[*index as usize] = after;
            }
        }
        all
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
