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
//! covers it wherever it has art of its own.

use crate::{
    Anchor, Error, GroundKey, MAXIMUM_CUTAWAY_TILES, Projection, Projector, Sight, WorldObject,
    WorldView,
    large::{Part, Strips, place},
};
use std::collections::BTreeSet;
use tilewright_scene::Quad;

/// The lowest opacity at which a floor still hides what is under it, as for
/// [`WorldObject::show_through`].
const COVERING_ALPHA: f32 = 0.5;

/// Part numbers of the pieces of cut art, above all parts of whole standing art,
/// and of those that draw before the floor. The latter lie where the repeats of
/// double-drawn art would, which never repeats under a floor.
const PIECES: u16 = 0x0800;
const LAST_PIXELS: u16 = 0x8000;

/// The bit of the part numbers of a double-drawn object's second copy.
const REPEAT_PARTS: u16 = 0x8000;

/// How many pieces of either kind one object may be cut into, so that no part
/// is that of a copy that shows through.
pub(crate) const MAXIMUM_PIECES: [usize; 2] = [0x3800, 0x8000];

/// Most pieces that one strip of a quad turns into. If its two triangles are cut
/// on their own, each has three corners; every edge they are cut along adds at
/// most one, two for the strip and one for the floor. The last pixels take two
/// more, for which there are twice the part numbers.
const STRIP_PIECES: usize = 4;

/// How far the cut keeps off the middle of pixels, which the edges of 2:1 tiles
/// would otherwise run through, in pixels.
const CUT_TIE_OFFSET_PX: f64 = 5.0 / 256.0;

/// How far art and floors may come to lie from where a checked frame has them,
/// for which it charges, in pixels: both move to whole pixels on their own.
const SHIFT_PX: f64 = 2.0;

/// A floor over one tile.
#[derive(Debug)]
struct Floor {
    /// Its index among the view's objects.
    object: u32,
    /// The heights of its edge, at the end nearer the front of the art under
    /// it and at the other.
    ends: [f64; 2],
}

/// A floor by its index, and the heights of the ends of its edge over one tile.
type Edge = (u32, [f64; 2]);

/// An object under some floor of the view.
#[derive(Debug)]
pub(crate) struct Cut {
    object: u32,
    /// Whether its art may reach a floor, which then cuts it.
    pub reaches: bool,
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
            let tiles = (0..).zip(tiles);
            tiles.flat_map(move |(slot, floors)| {
                // Both sides start with the front tile.
                let side = if slot == 0 { 0 } else { side };
                floors.iter().map(move |floor| (side, slot, floor.object))
            })
        });
        floors.collect()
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

/// What stands under the view's floors, by ascending object; empty without the
/// option, in top-down views and where nothing lies above anything. It depends
/// on neither the camera's place nor the clock, the cutaway or the fog.
pub(crate) type Cuts = Vec<Cut>;

/// The floors over an object, if any of them may cut it.
pub(crate) fn find(cuts: &[Cut], object: u32) -> Option<&Cut> {
    over(cuts, object).filter(|cut| cut.reaches)
}

/// The floors over an object, also if it is too short for them.
pub(crate) fn over(cuts: &[Cut], object: u32) -> Option<&Cut> {
    let index = cuts.binary_search_by_key(&object, |cut| cut.object);
    index.ok().map(|index| &cuts[index])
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
struct Floors(Vec<(GroundKey, u32)>);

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
    /// Finds what the view's floors may cut.
    ///
    /// # Errors
    /// Returns a limit error if the floors, and the sides of what stands under
    /// them, hold more than [`MAXIMUM_CUTAWAY_TILES`] tiles together, or one
    /// object would fall into more pieces than there are part numbers for, or
    /// more floors lie over all of them together than `maximum_draws`, as the
    /// last pixels under each are a draw.
    pub(crate) fn cuts(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        maximum_draws: usize,
    ) -> Result<Cuts, Error> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return Ok(Vec::new());
        };
        if !view.cut_at_floors {
            return Ok(Vec::new());
        }
        let floors = Floors::new(objects)?;
        if floors.0.is_empty() {
            return Ok(Vec::new());
        }
        let ppu = f64::from(self.stretch.pixels_per_unit);
        // What the pixel grid may move, and the last pixel, in art pixels.
        let margin = self.last_pixel() / self.zoom + 2.0 / self.zoom;
        let mut cuts = Vec::new();
        let mut last_draws = 0_usize;
        for (index, object) in (0_u32..).zip(objects) {
            // Art that repeats has no floor above it but overhead art of a
            // surface that lies nowhere.
            if object.anchor != Anchor::Standing || self.repeats(object) {
                continue;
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
                continue;
            }
            let room = lowest - self.standing_height(view, object) * ppu - margin;
            let half = f64::from(tile_width) / 2.0;
            // How many strips its quads fall into, all told.
            let strips = reaches(self, view, object)
                .into_iter()
                .filter(|reach| reach.up > room)
                .fold(0.0, |sum, reach| {
                    let [left, right] = reach.across;
                    let strips =
                        ((right + margin) / half).ceil() - ((left - margin) / half).floor();
                    #[allow(clippy::cast_precision_loss)]
                    let quads = reach.quads as f64;
                    sum + strips * quads
                });
            let reaches = strips > 0.0;
            #[allow(clippy::cast_precision_loss)]
            let limit = (MAXIMUM_PIECES[0] / STRIP_PIECES) as f64;
            if strips > limit {
                return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            }
            if reaches {
                // Both sides begin with the front tile.
                let floors = sides.iter().flatten().map(Vec::len).sum::<usize>();
                last_draws = last_draws.saturating_add(floors - sides[1][0].len());
            }
            if last_draws > maximum_draws {
                return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            }
            cuts.push(Cut {
                object: index,
                reaches,
                sides,
            });
        }
        Ok(cuts)
    }

    /// The width of the part of cut art that draws before the floor, to either
    /// side of the floor's edge: an art pixel, but no less than one on screen.
    fn last_pixel(&self) -> f64 {
        self.zoom.max(1.0)
    }

    /// The lines to cut an object along in this frame, or `None` if it draws
    /// at one place and no floor above it is drawn. `cut` says which objects the
    /// cutaway opens.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cutter(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        cut: &[bool],
        object: &WorldObject,
        found: Option<&Cut>,
        strips: Option<Strips>,
        shown: Part,
        check: bool,
    ) -> Option<Cutter> {
        let [x, y] = object.tile;
        let [across, down] = object.footprint.map(i64::from);
        let front = [x + across, y + down];
        let sides = found.map(|found| {
            found.sides.each_ref().map(|side| {
                side.iter()
                    .map(|floors| {
                        let mut floors = floors.iter();
                        let floor = floors.find(|floor| floor.covers(view, objects, cut))?;
                        Some((floor.object, floor.ends))
                    })
                    .collect::<Vec<_>>()
            })
        });
        let cuts = |ends: &[Vec<Option<(u32, _)>>; 2]| match shown {
            Part::LastPixels(side, slot, under) => {
                let floor = ends[side].get(usize::from(slot)).copied().flatten();
                floor.is_some_and(|(object, _)| object == under)
            }
            _ => ends.iter().flatten().any(Option::is_some),
        };
        let ends = match sides.filter(cuts) {
            Some(ends) => ends,
            None if matches!(shown, Part::LastPixels(..)) => return None,
            None => strips?.counts.map(|count| vec![None; usize::from(count)]),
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
            check,
            pieces: 0,
            parts: Vec::new(),
            next: 0,
        })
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
    fn strip(&self, cutter: &Cutter, side: usize, index: usize) -> Strip {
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
        let heights = ends[inner].map(|(_, [near, far])| {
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
        Strip {
            // On whole pixels, so that no pixel's middle lies between two.
            between: if side == 0 {
                [line[1][0], line[0][0]]
            } else {
                [line[0][0], line[1][0]]
            }
            .map(crate::snap),
            line: heights.map(|_| line),
            slot: inner,
            low,
            sorts,
            side,
            floor: ends[inner].map(|(object, _)| object),
            tilt,
            outward: index < ends.len() || (index - ends.len()) % 2 == 1,
        }
    }

    /// The strips, `half` pixels wide, that take part in a span of the screen.
    fn strips(&self, cutter: &Cutter, [first, last]: [f64; 2], half: f64) -> Vec<Strip> {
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
    /// otherwise.
    #[allow(clippy::large_types_passed_by_value, clippy::too_many_lines)]
    pub(crate) fn push_cut(
        &self,
        cutter: &mut Cutter,
        mut quads: Option<&mut Vec<Quad>>,
        quad: Quad,
        corners: [[f64; 2]; 4],
        span: [f64; 2],
        skewed: bool,
    ) -> Result<u64, Error> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return self.push(quads, quad, corners, span, skewed);
        };
        // Checked as a whole, wherever it is cut.
        let whole = self.push(None, quad, corners, span, skewed)?;
        let half = f64::from(tile_width) / 2.0 * self.zoom;
        let low = corners.map(|[x, _]| x).into_iter().fold(f64::MAX, f64::min);
        let high = corners.map(|[x, _]| x).into_iter().fold(f64::MIN, f64::max);
        let top = corners.map(|[_, y]| y).into_iter().fold(f64::MAX, f64::min);
        // Only strips in view are worked out; the first ones past its edges
        // take part, as what lies beyond is culled. To charge a quad wherever
        // it lies, all of them are.
        let view = [low.max(-1.0), high.min(self.viewport[0] + 1.0)];
        let [first, last] = if cutter.check { [low, high] } else { view };
        if first >= last {
            return Ok(whole);
        }
        let strips = self.strips(cutter, [first, last], half);
        let edge = cutter.last + CUT_TIE_OFFSET_PX;
        // A frame that does not charge knows no other strips.
        let in_view = |strip: &Strip| {
            view[0] < view[1] && strip.between[0] < view[1] && strip.between[1] > view[0]
        };
        let last_pixels = matches!(cutter.shown, Part::LastPixels(..));
        let split = cutter.strips.is_some() && !last_pixels;
        let reaches = |strip: &Strip, by: f64| {
            let line = strip.line.iter().flatten();
            line.into_iter().any(|[_, y]| *y + by > top)
        };
        let mut shown = strips.iter().filter(|strip| in_view(strip));
        let uncut = !split && !shown.any(|strip| reaches(strip, edge));
        let drawn = if uncut && !last_pixels {
            self.push(quads.as_deref_mut(), quad, corners, span, skewed)?
        } else {
            0
        };
        // What no floor reaches here, one may reach a part of a pixel on, up or
        // to the side.
        let near = if cutter.check && !split {
            &self.strips(cutter, [first - SHIFT_PX, last + SHIFT_PX], half)
        } else {
            &strips
        };
        if !split && !near.iter().any(|strip| reaches(strip, edge + SHIFT_PX)) {
            return Ok(drawn);
        }
        // What the pieces show is worked out from the whole.
        let quad = off_ties(quad, corners);
        // Below a zoom of 1 every strip's corners may add a piece.
        let spare = usize::from(self.zoom < 1.0);
        // An edge right between two strips may lie in either of them, and a
        // corner may add a piece. The third is a margin that no test holds: with
        // two, 1 of some 100,000 random worlds took one quad more than charged.
        // Below a zoom of 1 what every strip adds makes up for it. Both ends of
        // large art may reach into one more strip each, which takes several.
        cutter.pieces += if split { 5 } else { 3 - spare };
        let mut cost = 0_u64;
        let halves: &[&[usize]] = if flat(&quad, corners) {
            &[&[0, 1, 2, 3]]
        } else {
            &[&[0, 1, 2], &[0, 2, 3]]
        };
        let draw = cutter.shown;
        for strip in &strips {
            let in_view = in_view(strip);
            for half in halves {
                let mut shape: Vec<Point> = half
                    .iter()
                    .map(|corner| Point::corner(corners, *corner))
                    .collect();
                strip.keep_between(&mut shape);
                let wanted = |index: usize| match draw {
                    Part::LastPixels(side, slot, floor) => {
                        index == 1
                            && strip.floor == Some(floor)
                            && strip.slot == usize::from(slot)
                            && (slot == 0 || strip.side == side)
                    }
                    _ => true,
                };
                let sorted = split.then_some(cutter.last);
                if cutter.check {
                    // The most each part takes wherever the lines end up.
                    let mut most = [(0, 0); 4];
                    for shift in [-SHIFT_PX, 0.0, SHIFT_PX] {
                        let clear = !skewed && !reaches(strip, edge + shift + SHIFT_PX);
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
                        if wanted(index) && most > 0 {
                            cost = cost.saturating_add(costliest);
                            cutter.pieces += most + if index == 0 { 0 } else { spare };
                        }
                    }
                }
                if uncut || !in_view {
                    continue;
                }
                let clear = !skewed && !reaches(strip, edge + SHIFT_PX);
                let shapes = strip.shapes(shape, last_pixels, (edge, 0.0), sorted, clear);
                for (index, shape) in shapes.iter().enumerate() {
                    let part = match index {
                        0 | 1 => Part::Strip(strip.sorts.0, strip.sorts.1),
                        2 => Part::Band(strip.sorts.0, strip.sorts.1),
                        _ if cutter.strips.is_some_and(|strips| strips.underfoot) => Part::Low,
                        // The front strip of other art lies as far in front.
                        _ => Part::Strip(0, 0),
                    };
                    let wanted = wanted(index);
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
        Ok(cost.max(drawn))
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
pub(crate) struct Cutter {
    /// The front corner of the object's footprint, in tiles.
    front: [i64; 2],
    /// Per side and tile, the floor that cuts there and the heights of the ends
    /// of its edge.
    ends: [Vec<Option<Edge>>; 2],
    /// See [`Projector::last_pixel`].
    last: f64,
    strips: Option<Strips>,
    /// See [`Projector::ground_before`].
    ground: [Vec<[f64; 2]>; 2],
    shown: Part,
    /// Whether to charge what lies out of view too.
    check: bool,
    /// How many quads this draw takes at most, wherever the object lies. Known
    /// only with `check`.
    pub pieces: usize,
    /// The part each quad belongs to, if the object draws in strips. All of
    /// them are worked out at once.
    pub parts: Vec<Part>,
    /// The number of the next piece in view. Both kinds of draws count all.
    next: u16,
}

impl Cutter {
    /// Starts over, for another frame of the same object.
    pub fn restart(&mut self) {
        self.next = 0;
        self.pieces = 0;
    }

    fn next(&mut self) -> Result<u16, Error> {
        let (first, maximum) = if matches!(self.shown, Part::LastPixels(..)) {
            (LAST_PIXELS, MAXIMUM_PIECES[1])
        } else {
            (PIECES, MAXIMUM_PIECES[0])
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
            clip(&mut band, |at| under(at) - high);
            clip(&mut band, |at| CUT_TIE_OFFSET_PX - under(at));
            clip(&mut lower, |at| under(at) - CUT_TIE_OFFSET_PX);
        }
        [above, shape, band, lower]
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
