// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Standing art cut off at the floor above its tile:
//! [`WorldView::cut_at_floors`].
//!
//! A floor hides what is on screen above the edge it turns to the viewer. That
//! edge runs up from the front corner of a footprint to both sides, half a
//! tile's height for every half tile's width, so the art is cut in strips of
//! half a tile's width, each along the edge over it.
//!
//! The floor's own art need not reach its edge: a pixel-art diamond ends in
//! steps. The last pixel of the cut art therefore draws before the floor, which
//! covers it wherever it has art of its own. Ground that shows a picture ends
//! exactly at its edge, and the cut follows that.

use crate::{
    Anchor, COPY_PARTS, Error, GroundKey, MAXIMUM_CUTAWAY_TILES, MAXIMUM_OBJECT_FACES, Projection,
    Projector, Sight, WorldObject, WorldView,
    large::{AllStrips, MAXIMUM_STRIPS, Part, Strips, place},
};
use std::collections::{BTreeSet, HashSet};
use tilewright_scene::{Quad, SemanticId};

/// The lowest opacity at which a floor still hides what is under it, as for
/// [`WorldObject::show_through`] or [`WorldObject::hidden_line`].
const COVERING_ALPHA: f32 = 0.5;

/// Part numbers of the pieces that draw before the floor. They lie where the
/// repeats of double-drawn art would, which never repeats under a floor. Those
/// of all other quads of cut art begin at 0: see [`Cutter::next`].
const LAST_PIXELS: u16 = 0x8000;

/// The bit of the part numbers of a double-drawn object's second copy.
const REPEAT_PARTS: u16 = 0x8000;

/// How many numbers there are for either kind, so that no part is that of a copy
/// that shows through.
const NUMBERS: [usize; 2] = [COPY_PARTS as usize, 0x8000];

/// How many pieces one object may be cut into. Its whole quads take the rest of
/// the numbers.
pub(crate) const MAXIMUM_PIECES: usize = 0x3800;
const _: () = assert!(MAXIMUM_PIECES + MAXIMUM_OBJECT_FACES <= NUMBERS[0]);

/// Most pieces that one strip of a quad turns into. If its two triangles are cut
/// on their own, each has three corners; every edge they are cut along adds at
/// most one, two for the strip and one for the floor. The last pixels take two
/// more, for which there are twice the part numbers.
const STRIP_PIECES: usize = 4;

/// How far the cut keeps off the middle of pixels, which the edges of 2:1 tiles
/// would otherwise run through, in pixels.
const CUT_TIE_OFFSET_PX: f64 = 5.0 / 256.0;

/// See [`Strip::overlap`]: as far as the samples of a pixel lie from a line
/// through its middle, in pixels.
const SMOOTH_OVERLAP_PX: f64 = 0.5;

/// How far art and floors may come to lie from where a checked frame has them,
/// for which it charges, in pixels: both move to whole pixels on their own.
const SHIFT_PX: f64 = 2.0;

/// A floor over one tile.
#[derive(Clone, Debug, PartialEq)]
struct Floor {
    /// Its index among the view's objects.
    object: u32,
    /// The heights of its edge, at the end nearer the front of the art under
    /// it and at the other.
    ends: [f64; 2],
}

/// The edge of a floor over one tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rim {
    /// The heights of its ends.
    ends: [f64; 2],
    /// Whether the floor shows a ground picture, whose edge lies where
    /// [`Projector::picture_edge`] says.
    pictured: bool,
}

/// A floor by its index, and its edge over one tile.
pub(crate) type Edge = (u32, Rim);

/// An object under some floor of the view.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    pub object: u32,
    /// Per tile along the front of its footprint, to the left and to the right
    /// from its front corner, the floors above it, lowest first.
    sides: [Vec<Vec<Floor>>; 2],
}

impl Cut {
    /// Every floor above it, with the side of its front that lies on and how
    /// many diagonals behind. The last pixels under each draw right before it, if
    /// it is the one that cuts in a frame.
    pub fn floors(&self) -> BTreeSet<(usize, u16, u32)> {
        let sides = self.sides.iter().enumerate();
        let floors = sides.flat_map(|(side, tiles)| {
            // In this order no number after the last is asked for: it may not fit.
            tiles.iter().zip(0..).flat_map(move |(floors, slot)| {
                // Both sides start with the front tile.
                let side = if slot == 0 { 0 } else { side };
                floors.iter().map(move |floor| (side, slot, floor.object))
            })
        });
        floors.collect()
    }

    /// Follows it and its floors to their new indices, and says whether it is
    /// still there. A floor that is gone keeps none that any object has.
    pub fn renumber(&mut self, places: &[Option<u32>]) -> bool {
        let floors = self.sides.iter_mut().flatten().flatten();
        for floor in floors {
            floor.object = places[floor.object as usize].unwrap_or(u32::MAX);
        }
        let place = places[self.object as usize];
        self.object = place.unwrap_or(u32::MAX);
        place.is_some()
    }

    /// How many draws its last pixels are at most.
    pub fn last_draws(&self) -> usize {
        // Both sides begin with the front tile.
        let floors = self.sides.iter().flatten().map(Vec::len).sum::<usize>();
        floors - self.sides[1][0].len()
    }

    /// Whether the floors drawn end all of its art on these tiles below what
    /// stands on this level and surface.
    pub fn ends_below(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        cut: &[bool],
        mut tiles: impl Iterator<Item = (usize, usize)>,
        on: (i16, u16),
    ) -> bool {
        tiles.all(|(side, slot)| {
            let floors = self.sides[side].get(slot);
            let mut floors = floors.into_iter().flatten();
            let lowest = floors.find(|floor| floor.covers(view, objects, cut));
            lowest.is_some_and(|floor| {
                let floor = objects[floor.object as usize];
                (floor.level, floor.surface) <= on
            })
        })
    }
}

impl Floor {
    /// Whether it is drawn, and so cuts what is under it.
    fn covers(&self, view: &WorldView, objects: &[&WorldObject], cut: &[bool]) -> bool {
        let index = self.object as usize;
        let opened = cut.get(index) == Some(&true);
        let floor = objects[index];
        let alpha = Sight::of(view, floor, opened).opacity * floor.alpha;
        !opened && alpha >= COVERING_ALPHA
    }
}

/// The floors that cut objects in one frame.
#[derive(Default)]
pub(crate) struct Edges {
    /// Per cut and tile along both sides of its front, in their order.
    all: Vec<Option<Edge>>,
    /// Where each cut's begin.
    starts: Vec<usize>,
}

/// Per side of an object's front and tile along it, the floor that cuts there.
pub(crate) type Sides<'a> = [&'a [Option<Edge>]; 2];

impl Edges {
    /// Those of `cut`, the one at `place` in the view's.
    pub fn of(&self, place: usize, cut: &Cut) -> Sides<'_> {
        let [left, right] = cut.sides.each_ref().map(Vec::len);
        let own = &self.all[self.starts[place]..];
        [&own[..left], &own[left..left + right]]
    }
}

/// No floors over any of the strips that large art may have.
const NO_EDGES: [Option<Edge>; MAXIMUM_STRIPS] = [None; MAXIMUM_STRIPS];

/// The edges of the floors that cut an object, all that its charge takes from
/// other objects.
fn rims(sides: Option<Sides>) -> impl Iterator<Item = Option<Rim>> {
    let edges = sides.into_iter().flatten().flatten();
    edges.map(|edge| edge.map(|(_, rim)| rim))
}

/// What something counts towards a view's limits.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Charge {
    pub samples: u64,
    pub quads: usize,
}

impl Charge {
    fn plus(self, other: Self) -> Self {
        Self {
            samples: self.samples.saturating_add(other.samples),
            quads: self.quads.saturating_add(other.quads),
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How many objects in pieces were charged, for tests to know what is kept.
    pub(crate) static CHARGED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Clone, Debug, PartialEq)]
struct Kept {
    id: SemanticId,
    edges: Box<[Option<Rim>]>,
    charge: Charge,
}

/// The charges of a kept world's objects in pieces, by ascending identity.
///
/// A charge is worked out from
/// - the object itself,
/// - the floors that cut it: per tile along its front, whether one is drawn and
///   where its edge lies. An entry holds them, and counts only for the same;
///   which floor it is, and why another is not drawn, does not matter,
/// - the heights near the object on its own surface,
/// - which levels there are and how high they lie, which further surfaces
///   there are and which of them lie anywhere, how heights and slopes draw, the projection, the zoom, the size
///   of the view and whether there is light, but not which: all of a view that
///   [`RetainedWorld::frame`](crate::RetainedWorld::frame) compares before it
///   lends these, and
/// - the limits, which a kept world never changes.
///
/// It is not worked out from the camera's place, the clock, the sampling, the
/// opacity of the object or whether it is in view: whether a view compiles must
/// not depend on those.
///
/// [`Self::forget`] drops those of objects that change or whose ground does,
/// [`Projector::charges`] those of objects that are gone or no longer in pieces
/// or cut elsewhere, a change to the rest all of them, and so does a refused
/// frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Charges(Vec<Kept>);

impl Charges {
    /// Forgets those of objects that change.
    pub fn forget(&mut self, changes: impl Fn(SemanticId) -> bool) {
        self.0.retain(|kept| !changes(kept.id));
    }
}

/// Objects under floors, by ascending object; empty without the option, in
/// top-down views and where nothing lies above anything. They depend on
/// neither the camera's place nor the clock, the cutaway or the fog.
pub(crate) type Cuts = Vec<Cut>;

/// The floors over an object, if it is in `cuts`.
pub(crate) fn over(cuts: &[Cut], object: u32) -> Option<&Cut> {
    let index = cuts.binary_search_by_key(&object, |cut| cut.object);
    index.ok().map(|index| &cuts[index])
}

/// Puts what was found anew for some objects, ascending, in the place of what
/// was known of them, in one pass over all.
pub(crate) fn replace(cuts: &mut Cuts, found: Vec<(u32, Option<Cut>)>) {
    if found.is_empty() {
        return;
    }
    let mut known = std::mem::take(cuts).into_iter().peekable();
    for (object, cut) in found {
        cuts.extend(std::iter::from_fn(|| {
            known.next_if(|known| known.object < object)
        }));
        known.next_if(|known| known.object == object);
        cuts.extend(cut);
    }
    cuts.extend(known);
}

/// How far an object's art reaches, in art pixels from the front corner of its
/// footprint at the height it stands at: to the left and right, and up.
#[derive(Clone, Copy)]
pub(crate) struct Reach {
    pub across: [f64; 2],
    up: f64,
    /// How many quads it is at most.
    pub quads: usize,
}

/// Every reach of an object's quads: one for a picture, one for each face.
pub(crate) fn reaches(projector: &Projector, view: &WorldView, object: &WorldObject) -> Vec<Reach> {
    let Projection::Isometric {
        tile_width,
        tile_height,
    } = projector.projection
    else {
        return Vec::new();
    };
    let [aside, down] = object.offset_px.map(f64::from);
    let lift = f64::from(object.z) * f64::from(projector.stretch.pixels_per_unit) - down;
    if !object.faces.is_empty() {
        let [across, along] = object.footprint.map(f64::from);
        let faces = object.faces.iter().map(|face| {
            let mut reach = Reach {
                across: [f64::INFINITY, f64::NEG_INFINITY],
                up: f64::NEG_INFINITY,
                quads: 1,
            };
            for corner in face.corners {
                let [x, y, z] = corner.map(f64::from);
                let (x, y) = (x - across, y - along);
                let side = (x - y) * f64::from(tile_width) / 2.0 + aside;
                let up = z - (x + y) * f64::from(tile_height) / 2.0 + lift;
                reach.across = [reach.across[0].min(side), reach.across[1].max(side)];
                reach.up = reach.up.max(up);
            }
            reach
        });
        return faces.collect();
    }
    let mut reach = Reach {
        across: [aside, aside],
        up: lift,
        // Its shadow, its halo and two halves of the art.
        quads: 4,
    };
    let [scale_x, scale_y] = object.scale.map(f64::from);
    let halo = object
        .glow
        .map_or(0.0, |glow| 2.0 * f64::from(glow.radius_px));
    for frame in &object.animation.frames {
        let (width, height) = frame.size();
        let [width, height] = [f64::from(width), f64::from(height)];
        let pivot = frame.pivot_point();
        let middle = [
            (width / 2.0 - pivot[0]) * scale_x + aside,
            (pivot[1] - height / 2.0) * scale_y + lift,
        ];
        let span = crate::rotated_span(
            (width + halo) * scale_x,
            (height + halo) * scale_y,
            f64::from(object.rotation_degrees).to_radians(),
        );
        reach.across = [
            reach.across[0].min(middle[0] - span[0] / 2.0),
            reach.across[1].max(middle[0] + span[0] / 2.0),
        ];
        reach.up = reach.up.max(middle[1] + span[1] / 2.0);
    }
    if let Some(contact) = object.contact {
        let radius = f64::from(contact.radius);
        let side = radius * f64::from(tile_width);
        reach.across = [
            reach.across[0].min(aside - side),
            reach.across[1].max(aside + side),
        ];
        // The far side of its ground, whatever `z` lifts the art to.
        let sides = object.footprint.map(f64::from);
        let far = (sides[0] + sides[1]) * f64::from(tile_height) / 2.0;
        // The shadow of one tile bends with its ground.
        let rise = if object.footprint == [1, 1] {
            let corners = projector.ground_corners(view, object).into_iter();
            let rise = corners.fold(0.0, f64::max) - projector.standing_height(view, object);
            rise.max(0.0) * f64::from(projector.stretch.pixels_per_unit)
        } else {
            0.0
        };
        reach.up = reach.up.max(far - down + rise);
    }
    vec![reach]
}

/// The floors that lie over tiles: ground and overhead art with something
/// below it, one entry a tile, by tile and then as the view lists them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Floors(Vec<(GroundKey, u32)>);

impl Floors {
    fn new(objects: &[&WorldObject]) -> Result<Self, Error> {
        let place = |object: &WorldObject| (object.level, object.surface);
        let standing = objects.iter().filter(|o| o.anchor == Anchor::Standing);
        let Some(lowest) = standing.map(|object| place(object)).min() else {
            return Ok(Self(Vec::new()));
        };
        let mut area = objects
            .iter()
            .filter(|object| object.anchor == Anchor::Standing)
            .map(|object| u64::from(object.footprint[0]) + u64::from(object.footprint[1]) - 2)
            .sum::<u64>();
        let mut floors = Vec::new();
        for (index, object) in (0_u32..).zip(objects) {
            let floor = object.overhead || object.anchor == Anchor::Ground;
            if !floor || place(object) <= lowest {
                continue;
            }
            area += u64::from(object.footprint[0]) * u64::from(object.footprint[1]);
            if area > MAXIMUM_CUTAWAY_TILES {
                return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            }
            floors.extend(crate::levels::tiles(object).map(|[x, y]| (((0, x), y, 0), index)));
        }
        floors.sort_unstable();
        Ok(Self(floors))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The objects that lie over a tile, or on it.
    fn over(&self, [x, y]: [i64; 2]) -> impl Iterator<Item = u32> + '_ {
        let key = ((0, x), y, 0);
        let start = self.0.partition_point(|(tile, _)| *tile < key);
        let floors = self.0[start..].iter();
        floors
            .take_while(move |(tile, _)| *tile == key)
            .map(|(_, index)| *index)
    }
}

/// How far the lowest corner of an object's faces lies above its base.
fn lowest_face(object: &WorldObject) -> f64 {
    crate::faces_reach(object, 0.0).map_or(0.0, |(_, low)| low)
}

impl Projector {
    /// The view's floors that may cut something.
    ///
    /// # Errors
    /// Returns a limit error if they, and the sides of what stands under
    /// them, hold more than [`MAXIMUM_CUTAWAY_TILES`] tiles together.
    pub(crate) fn floors(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
    ) -> Result<Floors, Error> {
        let isometric = matches!(self.projection, Projection::Isometric { .. });
        if !isometric || !view.cut_at_floors {
            return Ok(Floors::default());
        }
        Floors::new(objects)
    }

    /// Finds what these floors may cut, and then what stands under one but is
    /// too short to reach it.
    ///
    /// # Errors
    /// Returns a limit error if one
    /// object would fall into more pieces than there are part numbers for, or
    /// more floors lie over all of them together than `maximum_draws`, as the
    /// last pixels under each are a draw.
    pub(crate) fn cuts(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        floors: &Floors,
        maximum_draws: usize,
    ) -> Result<[Cuts; 2], Error> {
        let [mut cuts, mut short] = [Vec::new(), Vec::new()];
        if floors.is_empty() {
            return Ok([cuts, short]);
        }
        let mut last_draws = 0_usize;
        for index in (0_u32..).take(objects.len()) {
            let Some((cut, reaches)) = self.cut_of(view, objects, floors, index)? else {
                continue;
            };
            if !reaches {
                short.push(cut);
                continue;
            }
            last_draws = last_draws.saturating_add(cut.last_draws());
            if last_draws > maximum_draws {
                return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            }
            cuts.push(cut);
        }
        Ok([cuts, short])
    }

    /// The floors above one object, and whether it reaches one, which may then
    /// cut it, or `None` if there are none. Nothing else of other objects
    /// counts.
    pub(crate) fn cut_of(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        floors: &Floors,
        index: u32,
    ) -> Result<Option<(Cut, bool)>, Error> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return Ok(None);
        };
        let object = objects[index as usize];
        let ppu = f64::from(self.stretch.pixels_per_unit);
        // What the pixel grid may move, and the last pixel, in art pixels.
        let margin = self.last_pixel() / self.zoom + 2.0 / self.zoom;
        // Art that repeats has no floor above it but overhead art of a
        // surface that lies nowhere.
        if floors.is_empty() || object.anchor != Anchor::Standing || self.repeats(object) {
            return Ok(None);
        }
        let [x, y] = object.tile;
        let [across, down] = object.footprint.map(i64::from);
        let front = [x + across - 1, y + down - 1];
        let own = crate::Terrain::of(view, object);
        // All heights here are in art pixels, as those of faces are. At a
        // scale of 0 level floors thus lie above nothing, as they draw.
        let ground = f64::from(own.heights.get(front[0], front[1]).unwrap_or(0));
        let foot = (ground + own.elevation + f64::from(object.z)) * ppu + lowest_face(object);
        let mut lowest = f64::INFINITY;
        let mut above = |tile: [i64; 2], far: usize| {
            let mut found: Vec<(f64, Floor)> = Vec::new();
            for index in floors.over(tile) {
                let floor = objects[index as usize];
                if (floor.level, floor.surface) <= (object.level, object.surface) {
                    continue;
                }
                let (height, ends) = if floor.anchor == Anchor::Ground {
                    let corners = self.ground_corners(view, floor);
                    let ends = [corners[2] * ppu, corners[far] * ppu];
                    (Self::tile_height(view, floor) * ppu, ends)
                } else {
                    // It lies over what stands lower than its tile, but
                    // draws on the ground as stretched.
                    let above = f64::from(floor.z) * ppu + lowest_face(floor);
                    let drawn = self.standing_height(view, floor) * ppu + above;
                    (Self::tile_height(view, floor) * ppu + above, [drawn; 2])
                };
                if height > foot {
                    lowest = lowest.min(ends[0]).min(ends[1]);
                    found.push((
                        height,
                        Floor {
                            object: index,
                            ends,
                        },
                    ));
                }
            }
            found.sort_by(|a, b| a.0.total_cmp(&b.0));
            found.into_iter().map(|(_, floor)| floor).collect()
        };
        let sides: [Vec<Vec<Floor>>; 2] = [
            (0..across)
                .map(|i| above([front[0] - i, front[1]], 3))
                .collect(),
            (0..down)
                .map(|i| above([front[0], front[1] - i], 1))
                .collect(),
        ];
        if lowest == f64::INFINITY {
            return Ok(None);
        }
        let room = lowest - self.standing_height(view, object) * ppu - margin;
        let half = f64::from(tile_width) / 2.0;
        // How many strips its quads fall into, all told.
        let strips = reaches(self, view, object)
            .into_iter()
            .filter(|reach| reach.up > room)
            .fold(0.0, |sum, reach| {
                let [left, right] = reach.across;
                let strips = ((right + margin) / half).ceil() - ((left - margin) / half).floor();
                #[allow(clippy::cast_precision_loss)]
                let quads = reach.quads as f64;
                sum + strips * quads
            });
        #[allow(clippy::cast_precision_loss)]
        let limit = (MAXIMUM_PIECES / STRIP_PIECES) as f64;
        if strips > limit {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
        let cut = Cut {
            object: index,
            sides,
        };
        Ok(Some((cut, strips > 0.0)))
    }

    /// The width of the part of cut art that draws before the floor, to either
    /// side of the floor's edge: an art pixel, but no less than one on screen.
    fn last_pixel(&self) -> f64 {
        self.zoom.max(1.0)
    }

    /// The floors that cut in this frame: of those over each tile, the lowest
    /// that is drawn. `cut` says which objects the cutaway opens.
    pub(crate) fn edges(
        view: &WorldView,
        objects: &[&WorldObject],
        cut: &[bool],
        cuts: &[Cut],
    ) -> Edges {
        let mut edges = Edges::default();
        for found in cuts {
            edges.starts.push(edges.all.len());
            for floors in found.sides.iter().flatten() {
                let mut floors = floors.iter();
                let floor = floors.find(|floor| floor.covers(view, objects, cut));
                edges.all.push(floor.map(|floor| {
                    let rim = Rim {
                        ends: floor.ends,
                        pictured: objects[floor.object as usize].picture.is_some(),
                    };
                    (floor.object, rim)
                }));
            }
        }
        edges
    }

    /// The lines to cut an object along in this frame, or `None` if it draws
    /// at one place and no floor above it is drawn, or shows nothing in view.
    /// `sides` are the floors that cut it.
    pub(crate) fn cutter<'a>(
        &self,
        view: &WorldView,
        object: &WorldObject,
        sides: Option<Sides<'a>>,
        strips: Option<Strips>,
        shown: Part,
    ) -> Option<Cutter<'a>> {
        let [x, y] = object.tile;
        let [across, down] = object.footprint.map(i64::from);
        let front = [x + across, y + down];
        if let Part::LastPixels(side, slot, under) = shown {
            let sides = sides.as_ref()?;
            let (floor, _) = (*sides[side].get(usize::from(slot))?)?;
            if floor != under || !self.shows_edge(front, sides, side, usize::from(slot)) {
                return None;
            }
        }
        let ends = match sides.filter(|sides| sides.iter().copied().flatten().any(Option::is_some))
        {
            Some(sides) => sides,
            None => strips?.counts.map(|count| &NO_EDGES[..usize::from(count)]),
        };
        Some(Cutter {
            front,
            ends,
            strips,
            ground: strips.map_or_else(Default::default, |strips| {
                self.ground_before(view, object, strips)
            }),
            last: self.last_pixel(),
            shown,
            charges: false,
            turned: object.rotation_degrees % 90.0 != 0.0 && self.bends(object),
            pieces: 0,
            parts: Vec::new(),
            next: 0,
        })
    }

    /// Whether the edge of a floor over one tile along the front of a footprint
    /// can lie in view, with the last pixels around it.
    #[allow(clippy::cast_precision_loss)]
    fn shows_edge(&self, front: [i64; 2], sides: &Sides, side: usize, slot: usize) -> bool {
        let Projection::Isometric {
            tile_width,
            tile_height,
        } = self.projection
        else {
            return true;
        };
        let [x, y] = front.map(|value| value as f64);
        let [x, y] = self.screen(self.world(x, y, 0.0));
        let half = [tile_width, tile_height].map(|size| f64::from(size) / 2.0 * self.zoom);
        let margin = self.last_pixel() + SHIFT_PX;
        // Both sides start with the front tile, and end with what lies past it.
        let slot_at = slot as f64;
        let reach = |own: usize| {
            if slot > 0 && own != side {
                f64::NEG_INFINITY
            } else if slot + 1 == sides[own].len() {
                f64::INFINITY
            } else {
                (slot_at + 1.0) * half[0]
            }
        };
        let near = if slot == 0 { 0.0 } else { slot_at * half[0] };
        let across = match (slot, side) {
            (0, _) => [x - reach(0), x + reach(1)],
            (_, 0) => [x - reach(0), x - near],
            _ => [x + near, x + reach(1)],
        };
        let heights = [0, 1]
            .into_iter()
            .filter(|own| slot == 0 || *own == side)
            .filter_map(|own| sides[own][slot])
            .flat_map(|(_, rim)| rim.ends)
            .map(|height| height * self.zoom);
        let [low, high] = heights.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], at| {
            [low.min(at), high.max(at)]
        });
        self.local.is_some()
            || across[0] - margin < self.viewport[0]
                && across[1] + margin > 0.0
                && y - (slot_at + 1.0) * half[1] - high - margin < self.viewport[1]
                && y - slot_at * half[1] - low + margin > 0.0
    }

    /// What every object in pieces counts towards a view's limits, as long as
    /// `edges` are the floors that cut: the raster samples and the quads of its
    /// costliest frame, wherever it lies. What did not change is taken from
    /// `kept`, which then holds all of them.
    ///
    /// # Errors
    /// Returns an error if a frame of any of them is invalid.
    pub(crate) fn charges(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        cuts: &[Cut],
        edges: &Edges,
        strips: &AllStrips,
        kept: &mut Charges,
    ) -> Result<Charge, Error> {
        let mut projector = self.clone();
        projector.local = None;
        let mut before = std::mem::take(kept).0.into_iter().peekable();
        let mut total = Charge::default();
        let mut cuts = cuts.iter().enumerate().peekable();
        let mut strips = strips.iter().peekable();
        loop {
            let next = [
                cuts.peek().map(|(_, cut)| cut.object),
                strips.peek().map(|(index, _)| *index),
            ];
            let Some(index) = next.into_iter().flatten().min() else {
                return Ok(total);
            };
            let found = cuts.next_if(|(_, cut)| cut.object == index);
            let sides = found.map(|(place, cut)| edges.of(place, cut));
            let strips = strips.next_if(|(object, _)| *object == index);
            let strips = strips.map(|(_, strips)| *strips);
            let object = objects[index as usize];
            let id = object.semantic_id;
            // Objects without a kept order may come in any other.
            while before.next_if(|kept| kept.id < id).is_some() {}
            let same = before.next_if(|kept| {
                let known = kept.edges.iter().copied();
                kept.id == id && known.eq(rims(sides))
            });
            let entry = if let Some(same) = same {
                same
            } else {
                #[cfg(test)]
                CHARGED.with(|count| count.set(count.get() + 1));
                Kept {
                    id,
                    edges: rims(sides).collect(),
                    charge: projector.charge(view, object, sides, strips)?,
                }
            };
            total = total.plus(entry.charge);
            kept.0.push(entry);
        }
    }

    /// The charge of one object, worked out with it in the middle of the view:
    /// where the camera is must not decide whether a view compiles.
    #[allow(clippy::cast_precision_loss)]
    fn charge(
        &mut self,
        view: &WorldView,
        object: &WorldObject,
        sides: Option<Sides>,
        strips: Option<Strips>,
    ) -> Result<Charge, Error> {
        let [x, y] = object.tile;
        self.light_origin = object.tile;
        self.camera_world = self.world(x as f64, y as f64, 0.0);
        let last_pixels = sides.into_iter().flat_map(|sides| {
            let sides = sides.into_iter().enumerate();
            sides.flat_map(|(side, edges)| {
                // As in `Cut::floors`, whose numbers these are.
                let edges = edges.iter().zip(0..);
                // Both sides start with the front tile.
                let edges = edges.filter(move |(_, slot)| side == 0 || *slot > 0);
                edges.filter_map(move |(edge, slot)| {
                    let (floor, _) = (*edge)?;
                    Some(Part::LastPixels(side, slot, floor))
                })
            })
        });
        let mut total = Charge::default();
        // Whichever part of it, as all strips are worked out at once.
        for part in [Part::Whole].into_iter().chain(last_pixels) {
            let shown = matches!(part, Part::LastPixels(..)).then_some(part);
            // No part of the last pixels is out of view here, but its edge may be.
            let Some(mut cutter) = self.cutter(view, object, sides, strips, Part::Whole) else {
                continue;
            };
            cutter.shown = shown.unwrap_or(Part::Whole);
            cutter.charges = true;
            // Frames of other kinds give other quads at another clock.
            let mut kinds = HashSet::new();
            let mut most = Charge::default();
            for frame in &object.animation.frames {
                if !kinds.insert(self.kind(object, *frame, true)) {
                    continue;
                }
                cutter.pieces = 0;
                let sight = Sight::plain();
                let samples = self.emit(
                    view,
                    object,
                    *frame,
                    0,
                    false,
                    sight,
                    Some(&mut cutter),
                    None,
                )?;
                most.samples = most.samples.max(samples);
                most.quads = most.quads.max(cutter.pieces);
            }
            let draws = self.draws(object);
            most.samples = self.all_samples(object, most.samples);
            // Last pixels neither repeat nor show through.
            if shown.is_none() {
                most.quads *= draws;
            }
            total = total.plus(most);
        }
        Ok(total)
    }

    /// Per side and strip, the height of the drawn ground that starts below it,
    /// at the two ends of `Strip::low`: that under the feet, or what goes on
    /// from the ground of the strip's own tile and rises above that.
    fn ground_before(
        &self,
        view: &WorldView,
        object: &WorldObject,
        strips: Strips,
    ) -> [Vec<[f64; 2]>; 2] {
        let ground = self.standing_height(view, object);
        let linked = self.stretch.linked_corners && object.faces.is_empty();
        [0, 1].map(|side| {
            let ends = |slot: u16| {
                let ([x, y], further) = place(object, Part::Strip(side, slot), Some(strips));
                let near = [x + 1, y + 1];
                let (mut before, mut far) = ([x, y], near);
                before[1 - side] += 1;
                far[1 - side] += 1;
                let foot = self.corner_at(view, object, near, [x, y]);
                #[allow(clippy::float_cmp)]
                let goes_on = foot == self.corner_at(view, object, near, before);
                if !linked || further > 0 || !goes_on {
                    return [ground; 2];
                }
                [foot, self.corner_at(view, object, far, before)].map(|at| at.max(ground))
            };
            (0..strips.counts[side]).map(ends).collect()
        })
    }

    /// The strip `index` half tiles to one side of the front corner.
    fn strip(&self, cutter: &Cutter<'_>, side: usize, index: usize) -> Strip {
        let tilt = match self.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => f64::from(tile_height) / f64::from(tile_width),
            Projection::TopDown { .. } => 0.0,
        };
        let ends = &cutter.ends[side];
        // Past the footprint the edge goes on as if the floor did: down to the
        // front corner of the next tile, and up again.
        let inner = index.min(ends.len() - 1);
        let heights = ends[inner].map(|(_, rim)| {
            let [near, far] = rim.ends;
            if index < ends.len() {
                [near, far]
            } else {
                [far; 2]
            }
        });
        let point = |steps: usize, height: f64| {
            let back = if steps <= ends.len() {
                steps
            } else {
                ends.len() - (steps - ends.len()) % 2
            };
            #[allow(clippy::cast_precision_loss)]
            let [steps, back] = [steps as f64, back as f64];
            // Half tiles across and down.
            let out = if side == 0 { -steps } else { steps };
            #[allow(clippy::cast_precision_loss)]
            let [x, y] = cutter.front.map(|value| value as f64);
            let [across, down] = self.world(x + (out - back) / 2.0, y + (-out - back) / 2.0, 0.0);
            self.screen([across, down - height])
        };
        // Where the ground starts that draws after this strip: in steps of
        // half a tile down for every half tile to the side, and up again.
        let low = cutter.strips.and_then(|strips| {
            #[allow(clippy::cast_possible_truncation)]
            let slot = index.min(usize::from(strips.counts[side]) - 1) as u16;
            let behind = i64::from(strips.behind(side, slot));
            (behind > 0).then(|| {
                [0, 1].map(|end| {
                    let steps = index + end;
                    #[allow(clippy::cast_possible_wrap)]
                    let down = (steps as i64 - behind).rem_euclid(2) - behind;
                    #[allow(clippy::cast_possible_wrap, clippy::cast_precision_loss)]
                    let [x, y, down, steps] =
                        [cutter.front[0], cutter.front[1], down, steps as i64]
                            .map(|value| value as f64);
                    let out = if side == 0 { -steps } else { steps };
                    // Where level ground draws its art, which ends half an art
                    // pixel above the corners of its tile.
                    let [across, corner] =
                        self.world(x + f64::midpoint(out, down), y + (down - out) / 2.0, 0.0);
                    // Art wider than its footprint goes on level.
                    let ground = cutter.ground[side].get(index);
                    let last = || cutter.ground[side].last().map_or(0.0, |ends| ends[1]);
                    let ground = ground.map_or_else(last, |ends| ends[end]);
                    let rise = ground * f64::from(self.stretch.pixels_per_unit);
                    let edge = corner - 0.5;
                    let [left, top] = self.screen([across, edge - rise]);
                    [
                        left + self.ground_shift(0, across, rise),
                        top + self.ground_shift(1, edge, rise),
                    ]
                })
            })
        });
        let sorts = cutter.strips.map_or((0, 0), |strips| {
            let last = usize::from(strips.counts[side]) - 1;
            match u16::try_from(index.min(last)).unwrap_or(u16::MAX) {
                0 => (0, 0),
                slot => (side, slot),
            }
        });
        let [near, far] = heights.unwrap_or([0.0; 2]);
        let line = [point(index, near), point(index + 1, far)];
        // Ground that draws between the parts covers whole pixels, and with
        // smooth edges what draws after it only samples of them. At whole zooms
        // the edges of 2:1 tiles keep clear of the samples.
        #[allow(clippy::float_cmp)]
        let overlaps = self.smooth_edges && (self.zoom.fract() != 0.0 || tilt != 0.5);
        Strip {
            // On whole pixels, so that no pixel's middle lies between two.
            between: if side == 0 {
                [line[1][0], line[0][0]]
            } else {
                [line[0][0], line[1][0]]
            }
            .map(crate::snap),
            line: ends[inner].map(|(_, rim)| {
                if rim.pictured {
                    line.map(|[x, y]| [self.picture_edge(0, x), self.picture_edge(1, y)])
                } else {
                    line
                }
            }),
            slot: inner,
            low,
            overlap: if overlaps { SMOOTH_OVERLAP_PX } else { 0.0 },
            sorts,
            side,
            floor: ends[inner].map(|(object, _)| object),
            tilt,
            outward: index < ends.len() || (index - ends.len()) % 2 == 1,
        }
    }

    /// The strips, `half` pixels wide, that take part in a span of the screen.
    fn strips(&self, cutter: &Cutter<'_>, [first, last]: [f64; 2], half: f64) -> Vec<Strip> {
        #[allow(clippy::cast_precision_loss)]
        let [x, y] = cutter.front.map(|value| value as f64);
        let middle = self.screen(self.world(x, y, 0.0))[0];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let whole = |strips: f64| strips.max(0.0) as usize;
        // One more to either side, as their edges are moved to whole pixels.
        let near = |reach: f64| whole((reach / half).floor()).saturating_sub(1);
        let count = |reach: f64| whole((reach / half).ceil()) + 1;
        let sides = [
            (0, near(middle - last)..count(middle - first)),
            (1, near(first - middle)..count(last - middle)),
        ];
        sides
            .into_iter()
            .flat_map(|(side, range)| range.map(move |index| (side, index)))
            .map(|(side, index)| self.strip(cutter, side, index))
            .filter(|strip| strip.between[0] < last && strip.between[1] > first)
            .collect()
    }

    /// Adds the pieces of a quad with these `corners` that `cutter` leaves of
    /// it, or the whole quad if no floor reaches it. As [`Self::push`]
    /// otherwise, but returns what it counts only if the cutter charges, and
    /// then adds nothing.
    #[allow(clippy::large_types_passed_by_value)]
    pub(crate) fn push_cut(
        &self,
        cutter: &mut Cutter<'_>,
        mut quads: Option<&mut Vec<Quad>>,
        quad: Quad,
        corners: [[f64; 2]; 4],
        span: [f64; 2],
        skewed: bool,
    ) -> Result<u64, Error> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return self.push(quads, quad, corners, span, skewed);
        };
        let half = f64::from(tile_width) / 2.0 * self.zoom;
        // Checked as a whole, wherever it is cut.
        let whole = self.push(None, quad, corners, span, skewed)?;
        if cutter.charges {
            let quad = off_ties(quad, corners);
            let here = [halves(&quad, corners)];
            let ways: &[Halves] = if cutter.turned && quad.light.is_some() {
                &[ONE_PICTURE, TWO_TRIANGLES]
            } else {
                &here
            };
            let before = cutter.pieces;
            let (mut cost, mut pieces) = (0, 0);
            for halves in ways {
                cutter.pieces = before;
                let way = self.charge_cut(cutter, whole, &quad, (corners, halves), skewed, half);
                cost = cost.max(way);
                pieces = pieces.max(cutter.pieces);
            }
            cutter.pieces = pieces;
            return Ok(cost);
        }
        // Taken wherever it lies, in view or not.
        let part = quad.part & REPEAT_PARTS | cutter.next()?;
        let quad = Quad { part, ..quad };
        let [[low, top], [high, bottom]] = bounds(corners);
        // Nothing of it is in view, but for what rounding may bring there.
        let everywhere = self.local.is_some();
        if quads.is_none() || !everywhere && (top > self.viewport[1] + 1.0 || bottom < -1.0) {
            return Ok(0);
        }
        // Only strips in view are worked out; the first ones past its edges
        // take part, as what lies beyond is culled.
        let [first, last] = if everywhere {
            [low, high]
        } else {
            [low.max(-1.0), high.min(self.viewport[0] + 1.0)]
        };
        if first >= last {
            return Ok(0);
        }
        let strips = self.strips(cutter, [first, last], half);
        let edge = cutter.last + CUT_TIE_OFFSET_PX;
        let last_pixels = matches!(cutter.shown, Part::LastPixels(..));
        let split = cutter.strips.is_some() && !last_pixels;
        if !split && !strips.iter().any(|strip| strip.reaches(edge, top)) {
            if !last_pixels {
                self.push(quads, quad, corners, span, skewed)?;
            }
            return Ok(0);
        }
        // What the pieces show is worked out from the whole.
        let quad = off_ties(quad, corners);
        let sorted = split.then_some(cutter.last);
        for strip in &strips {
            for half in halves(&quad, corners) {
                let mut shape = shape(corners, half);
                strip.keep_between(&mut shape);
                let clear = !skewed && !strip.reaches(edge + SHIFT_PX, top);
                let shapes = strip.shapes(shape, last_pixels, (edge, 0.0), sorted, clear);
                for (index, shape) in shapes.iter().enumerate() {
                    let part = match index {
                        0 | 1 => Part::Strip(strip.sorts.0, strip.sorts.1),
                        2 => Part::Band(strip.sorts.0, strip.sorts.1),
                        _ if cutter.strips.is_some_and(|strips| strips.underfoot) => Part::Low,
                        // The front strip of other art lies as far in front.
                        _ => Part::Strip(0, 0),
                    };
                    let wanted = strip.shows(cutter.shown, index);
                    for start in (1..shape.len().saturating_sub(1)).step_by(2) {
                        let last = (start + 2).min(shape.len() - 1);
                        let points = [0, start, start + 1, last].map(|index| shape[index]);
                        let number = cutter.next()?;
                        if wanted {
                            let at = points.map(|point| point.at);
                            let mut piece = piece(&quad, quad.part & REPEAT_PARTS | number, points);
                            if index == 0 {
                                // To the last bit, for the scene to see it.
                                let [first, _, last, _] = piece.uvs;
                                piece.uvs = [first, [last[0], first[1]], last, [first[0], last[1]]];
                            }
                            self.push(quads.as_deref_mut(), piece, at, span, true)?;
                            if let Some(quads) = quads.as_deref().filter(|_| split) {
                                cutter.parts.resize(quads.len(), part);
                            }
                        }
                    }
                }
            }
        }
        Ok(0)
    }

    /// The raster samples of the pieces of a quad, which costs `whole` in one
    /// piece, and counts the pieces: the most of either wherever it lies.
    fn charge_cut(
        &self,
        cutter: &mut Cutter<'_>,
        whole: u64,
        quad: &Quad,
        (corners, halves): ([[f64; 2]; 4], Halves),
        skewed: bool,
        half: f64,
    ) -> u64 {
        let [[low, top], [high, _]] = bounds(corners);
        let last_pixels = matches!(cutter.shown, Part::LastPixels(..));
        let split = cutter.strips.is_some() && !last_pixels;
        if low >= high {
            return whole;
        }
        let strips = self.strips(cutter, [low, high], half);
        let edge = cutter.last + CUT_TIE_OFFSET_PX;
        // It draws whole where no strip in view is reached.
        let drawn = if split || last_pixels { 0 } else { whole };
        // What no floor reaches here, one may reach a part of a pixel on, up or
        // to the side.
        let near = if split {
            Vec::new()
        } else {
            self.strips(cutter, [low - SHIFT_PX, high + SHIFT_PX], half)
        };
        if !split && !near.iter().any(|strip| strip.reaches(edge + SHIFT_PX, top)) {
            return drawn;
        }
        // Below a zoom of 1 every strip's corners may add a piece.
        let spare = usize::from(self.zoom < 1.0);
        // An edge right between two strips may lie in either of them, and a
        // corner may add a piece. The third is a margin that no test holds: with
        // two, 1 of some 100,000 random worlds took one quad more than charged.
        // Below a zoom of 1 what every strip adds makes up for it. Both ends of
        // large art may reach into one more strip each, which takes several.
        // Two triangles may each take as many.
        cutter.pieces += halves.len() * if split { 5 } else { 3 - spare };
        let sorted = split.then_some(cutter.last);
        let mut cost = 0_u64;
        for strip in &strips {
            for half in halves {
                let mut shape = shape(corners, half);
                strip.keep_between(&mut shape);
                // The most each part takes wherever the lines end up.
                let mut most = [(0, 0); 4];
                for shift in [-SHIFT_PX, 0.0, SHIFT_PX] {
                    let clear = !skewed && !strip.reaches(edge + shift + SHIFT_PX, top);
                    let lines = (edge, shift);
                    let shapes = strip.shapes(shape.clone(), last_pixels, lines, sorted, clear);
                    for (index, (most, shape)) in most.iter_mut().zip(&shapes).enumerate() {
                        most.0 = most.0.max(pieces(shape));
                        most.1 = most.1.max(if index == 0 {
                            self.rectangle_cost(shape, quad.glow)
                        } else {
                            self.piece_cost(shape, quad.glow)
                        });
                    }
                }
                for (index, (most, costliest)) in most.into_iter().enumerate() {
                    if strip.shows(cutter.shown, index) && most > 0 {
                        cost = cost.saturating_add(costliest);
                        cutter.pieces += most + if index == 0 { 0 } else { spare };
                    }
                }
            }
        }
        cost.max(drawn)
    }

    /// The same as below for an upright rectangle, which only others cut.
    fn rectangle_cost(&self, shape: &[Point], glow: Option<tilewright_scene::Glow>) -> u64 {
        if shape.is_empty() {
            return 0;
        }
        let corners: Vec<_> = shape.iter().map(|point| point.at).collect();
        let span = crate::span_of(&corners).map(|extent| extent + 1.0);
        self.raster_estimate(span, false, glow)
    }

    /// Raster samples a cut shape may cost wherever it lies: its box for every
    /// triangle, and for the two more that corners may add which a shift of
    /// less than a pixel brings out.
    fn piece_cost(&self, shape: &[Point], glow: Option<tilewright_scene::Glow>) -> u64 {
        if shape.len() < 3 {
            return 0;
        }
        let corners: Vec<_> = shape.iter().map(|point| point.at).collect();
        let span = crate::span_of(&corners);
        self.raster_estimate(span.map(|extent| extent + 1.0), true, glow)
            .saturating_mul(pieces(shape) as u64 + 1)
    }
}

/// The upper left and the lower right corner of the box around a quad.
fn bounds(corners: [[f64; 2]; 4]) -> [[f64; 2]; 2] {
    corners
        .into_iter()
        .fold([[f64::MAX; 2], [f64::MIN; 2]], |[low, high], corner| {
            [
                [0, 1].map(|axis| low[axis].min(corner[axis])),
                [0, 1].map(|axis| high[axis].max(corner[axis])),
            ]
        })
}

/// The corners of each shape that a quad is cut in.
type Halves = &'static [&'static [usize]];

const ONE_PICTURE: Halves = &[&[0, 1, 2, 3]];
const TWO_TRIANGLES: Halves = &[&[0, 1, 2], &[0, 2, 3]];

/// All of a quad if it is one flat picture, or its two triangles.
fn halves(quad: &Quad, corners: [[f64; 2]; 4]) -> Halves {
    if flat(quad, corners) {
        ONE_PICTURE
    } else {
        TWO_TRIANGLES
    }
}

fn shape(corners: [[f64; 2]; 4], of: &[usize]) -> Vec<Point> {
    let points = of.iter().map(|corner| Point::corner(corners, *corner));
    points.collect()
}

/// The quads a cut shape takes: one for two triangles.
fn pieces(shape: &[Point]) -> usize {
    if shape.len() < 3 {
        return 0;
    }
    (shape.len() - 1) / 2
}

/// Whether a shape is an upright rectangle, from its top left corner on.
#[allow(clippy::float_cmp)]
fn is_rectangle(shape: &[Point]) -> bool {
    let [a, b, c, d] = shape else { return false };
    let [a, b, c, d] = [a.at, b.at, c.at, d.at];
    a[1] == b[1] && b[0] == c[0] && c[1] == d[1] && d[0] == a[0] && a[0] < b[0] && a[1] < d[1]
}

/// Cuts an object's quads in one draw.
pub(crate) struct Cutter<'a> {
    /// The front corner of the object's footprint, in tiles.
    front: [i64; 2],
    /// Per side and tile, the floor that cuts there and the heights of the ends
    /// of its edge.
    ends: Sides<'a>,
    /// See [`Projector::last_pixel`].
    last: f64,
    strips: Option<Strips>,
    /// See [`Projector::ground_before`].
    ground: [Vec<[f64; 2]>; 2],
    shown: Part,
    /// Whether to work out what the pieces count and not the pieces.
    charges: bool,
    /// Whether it is turned art over several tiles in light. Where that light
    /// bends lies on a corner here and beside it there, as corners move to whole
    /// pixels, so the art is one flat picture or two triangles by its place.
    /// Turned by quarters its corners lie above each other in pairs, and it is
    /// always flat.
    turned: bool,
    /// How many quads this draw takes at most, wherever the object lies. Known
    /// only if it charges.
    pieces: usize,
    /// The part each quad belongs to, if the object draws in strips. All of
    /// them are worked out at once.
    pub parts: Vec<Part>,
    /// The number of the next quad, or piece in view. Both kinds of draws count
    /// all.
    next: u16,
}

impl Cutter<'_> {
    /// The part number of the next quad or piece. Each quad of an object takes
    /// one, whether a floor reaches it or not, and then its pieces, so they draw
    /// in the order of the quads.
    fn next(&mut self) -> Result<u16, Error> {
        let (first, maximum) = if matches!(self.shown, Part::LastPixels(..)) {
            (LAST_PIXELS, NUMBERS[1])
        } else {
            (0, NUMBERS[0])
        };
        let next = self.next;
        if usize::from(next) >= maximum {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
        self.next += 1;
        Ok(first + next)
    }
}

/// A piece of `quad`, with what its corners give these points.
fn piece(quad: &Quad, part: u16, points: [Point; 4]) -> Quad {
    Quad {
        part,
        uvs: points.map(|point| point.mix(quad.uvs)),
        shade: points.map(|point| point.mix(quad.shade.map(|shade| [shade]))[0]),
        light: quad.light.map(|light| tilewright_scene::QuadLight {
            at: points.map(|point| point.mix(light.at)),
            ..light
        }),
        ..*quad
    }
}

/// Part of the screen half a tile wide.
struct Strip {
    /// Its left and right edge.
    between: [f64; 2],
    /// Two points on the edge of the floor over it, if one lies there.
    line: Option<[[f64; 2]; 2]>,
    /// How many diagonals behind the front that floor lies.
    slot: usize,
    /// Two points on the line below which art lies over ground that draws after
    /// this strip, if it does not draw last.
    low: Option<[[f64; 2]; 2]>,
    /// How far the last pixel above that line, and what lies below it, reach up
    /// over the part that draws before them.
    overlap: f64,
    /// The side and number of the strip it sorts with.
    sorts: (usize, u16),
    /// Which side of the front corner it lies on.
    side: usize,
    floor: Option<u32>,
    /// How far a level edge rises for every pixel to the side.
    tilt: f64,
    /// Whether the edge leads from the front corner of its tile to the side,
    /// and not back to the front corner of the next one.
    outward: bool,
}

impl Strip {
    /// What a draw shows of a shape from this strip. With `sorted`, the art is
    /// large and this its last pixel: then the parts before, right at and
    /// behind the start of the ground that draws after the strip. Of the first,
    /// most is an upright rectangle, which costs half as much to draw and comes
    /// on its own. It is only looked for in upright art `clear` of floors. Both
    /// lines lie `shift` lower than they do.
    fn shapes(
        &self,
        mut shape: Vec<Point>,
        last_pixels: bool,
        (edge, shift): (f64, f64),
        sorted: Option<f64>,
        clear: bool,
    ) -> [Vec<Point>; 4] {
        self.cut(&mut shape, last_pixels, edge + shift);
        let low = self.low.map(|low| low.map(|[x, y]| [x, y + shift]));
        let [mut above, mut band, mut lower] = [Vec::new(), Vec::new(), Vec::new()];
        if clear && sorted.is_some() && is_rectangle(&shape) {
            let end = low.zip(sorted).map_or(f64::INFINITY, |(low, last)| {
                let start = self.between.map(|x| -line(low)([x, 0.0]));
                (start[0].min(start[1]) + CUT_TIE_OFFSET_PX - last - 1.0).floor()
            });
            above.clone_from(&shape);
            clip(&mut above, |[_, y]| end - y);
            clip(&mut shape, |[_, y]| y - end);
        }
        if let (Some(low), Some(last)) = (low, sorted) {
            let under = line(low);
            let high = CUT_TIE_OFFSET_PX - last;
            band.clone_from(&shape);
            lower.clone_from(&shape);
            clip(&mut shape, |at| high - under(at));
            clip(&mut band, |at| under(at) + self.overlap - high);
            clip(&mut band, |at| CUT_TIE_OFFSET_PX - under(at));
            clip(&mut lower, |at| {
                under(at) + self.overlap - CUT_TIE_OFFSET_PX
            });
        }
        [above, shape, band, lower]
    }

    /// Whether the floor's edge, this much lower, lies below `top` anywhere.
    fn reaches(&self, by: f64, top: f64) -> bool {
        let line = self.line.iter().flatten();
        line.into_iter().any(|[_, y]| *y + by > top)
    }

    /// Whether a draw shows the shape at `index` of [`Self::shapes`].
    fn shows(&self, shown: Part, index: usize) -> bool {
        let Part::LastPixels(side, slot, floor) = shown else {
            return true;
        };
        index == 1
            && self.floor == Some(floor)
            && self.slot == usize::from(slot)
            && (slot == 0 || self.side == side)
    }

    /// Keeps the part of a shape in this strip.
    fn keep_between(&self, shape: &mut Vec<Point>) {
        let [left, right] = self.between;
        clip(shape, |[x, _]| x - left);
        clip(shape, |[x, _]| right - x);
    }

    /// Keeps the part of a shape from this strip that a draw shows, with the
    /// last pixels reaching `edge` to either side of the floor's edge.
    fn cut(&self, shape: &mut Vec<Point>, last_pixels: bool, edge: f64) {
        let Some([near, far]) = self.line else { return };
        let under = line([near, far]);
        if !last_pixels {
            clip(shape, |at| under(at) - edge);
            return;
        }
        clip(shape, |at| edge - under(at));
        clip(shape, |at| under(at) + edge);
        // Not past the floor's other edge, which meets this one at the tile's
        // side: the art ends short of it too.
        let [side, front] = if self.outward {
            [far, near]
        } else {
            [near, far]
        };
        if side[1] < front[1] {
            clip(shape, |[_, y]| y - side[1]);
        } else {
            clip(shape, |[x, y]| {
                y - front[1] + (x - front[0]).abs() * self.tilt
            });
        }
    }
}

/// How far a point lies below the line through two others.
fn line([near, far]: [[f64; 2]; 2]) -> impl Fn([f64; 2]) -> f64 {
    let slope = (far[1] - near[1]) / (far[0] - near[0]);
    move |[x, y]| y - near[1] - (x - near[0]) * slope
}

/// A point of a quad, and how much each of the quad's corners counts there.
#[derive(Clone, Copy)]
struct Point {
    at: [f64; 2],
    weights: [f64; 4],
}

impl Point {
    fn corner(corners: [[f64; 2]; 4], corner: usize) -> Self {
        let mut weights = [0.0; 4];
        weights[corner] = 1.0;
        Self {
            at: corners[corner],
            weights,
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn mix<const N: usize>(&self, values: [[f32; N]; 4]) -> [f32; N] {
        std::array::from_fn(|axis| {
            let parts = self.weights.iter().zip(values);
            parts
                .map(|(weight, value)| weight * f64::from(value[axis]))
                .sum::<f64>() as f32
        })
    }

    /// The point a share of the way to another.
    fn toward(&self, other: &Self, share: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * share;
        Self {
            at: [0, 1].map(|axis| mix(self.at[axis], other.at[axis])),
            weights: std::array::from_fn(|corner| mix(self.weights[corner], other.weights[corner])),
        }
    }
}

/// How far upright art moves up and left under the pixels of its pieces, in
/// pixels.
const TEXEL_TIE_OFFSET_PX: f64 = 1.0 / 128.0;

/// Moves the texture under an upright quad by a tiny part of a pixel.
///
/// At zooms such as 1.5 the edges of texels run through the middle of pixels.
/// Whole art takes the later texel there. Pieces have other corners, whose
/// rounding would pick the one or the other, and so another row or column of
/// texels from frame to frame.
#[allow(clippy::cast_possible_truncation, clippy::float_cmp)]
fn off_ties(mut quad: Quad, corners: [[f64; 2]; 4]) -> Quad {
    let size = [corners[1][0] - corners[0][0], corners[3][1] - corners[0][1]];
    let upright = corners[0][1] == corners[1][1] && corners[0][0] == corners[3][0];
    if !upright || size.iter().any(|size| *size <= 0.0) {
        return quad;
    }
    let ends = [quad.uvs[1][0], quad.uvs[3][1]];
    let first = quad.uvs[0];
    for uv in &mut quad.uvs {
        for axis in 0..2 {
            let texture = f64::from(ends[axis]) - f64::from(first[axis]);
            uv[axis] = (f64::from(uv[axis]) + texture / size[axis] * TEXEL_TIE_OFFSET_PX) as f32;
        }
    }
    quad
}

/// Whether a quad's two triangles are one flat picture: all it takes from its
/// corners changes evenly across it.
fn flat(quad: &Quad, corners: [[f64; 2]; 4]) -> bool {
    fn even<const N: usize>([a, b, c, d]: [[f64; N]; 4], share: f64) -> bool {
        (0..N).all(|axis| {
            let [a, b, c, d] = [a, b, c, d].map(|at| at[axis]);
            let most = [a, b, c, d]
                .into_iter()
                .fold(0.0, |most: f64, at| most.max(at.abs()));
            (a - b + c - d).abs() < 1.0e-5 + most * share
        })
    }
    // Light counts from a point that may lie far off, and rounds more the
    // farther it does.
    let light = |at: [[f32; 3]; 4]| even(at.map(|at| at.map(f64::from)), 5.0e-7);
    quad.light.is_none_or(|quad| light(quad.at))
        && even(corners, 0.0)
        && even(quad.uvs.map(|uv| uv.map(f64::from)), 0.0)
        && even(quad.shade.map(|shade| [f64::from(shade)]), 0.0)
}

/// Keeps the part of a convex shape where `inside` is not negative.
fn clip(shape: &mut Vec<Point>, inside: impl Fn([f64; 2]) -> f64) {
    if shape.iter().all(|point| inside(point.at) >= 0.0) {
        return;
    }
    let mut kept = Vec::with_capacity(shape.len() + 1);
    for (index, point) in shape.iter().enumerate() {
        let next = &shape[(index + 1) % shape.len()];
        let (here, there) = (inside(point.at), inside(next.at));
        if here >= 0.0 {
            kept.push(*point);
        }
        if (here >= 0.0) != (there >= 0.0) {
            // From the same end whichever side is kept, so both agree.
            kept.push(if here >= 0.0 {
                point.toward(next, here / (here - there))
            } else {
                next.toward(point, there / (there - here))
            });
        }
    }
    *shape = kept;
}
