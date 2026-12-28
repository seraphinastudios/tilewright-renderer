// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where models in space lie in a picture, and which pixels their triangles
//! cover. All in whole numbers, so every machine gets the same pixels.

use crate::{BoneMatrix, Model, ModelSurface, PixelBounds, SUBPIXEL_STEPS, covers};
use std::ops::Range;
use tilewright_scene::{LOOK_STEPS, PLACE_STEPS_PER_TILE, SolidCamera, SolidScene};

/// Steps of a tile side in the depth of a solid picture.
pub const DEPTH_STEPS: i64 = 16_384;

/// The depth of [`SolidCamera::middle`]. Larger is nearer, 0 means nothing, and
/// what is not above 0 and below twice this is not drawn: 512 tile sides either
/// way.
pub const MIDDLE_DEPTH: i64 = 1 << 23;

/// Steps of a tile side for places in the world.
pub(crate) const WORLD: i64 = 65_536;
/// Steps of 1 in sines and cosines.
pub(crate) const ONE: u32 = 30;
/// A whole turn, in a unit that makes whole numbers of both 65,536ths of a turn
/// and hundredths of a degree.
const TURN: i64 = 73_728_000;
/// A whole turn in radians, in steps of 2 to the power of -60.
const TAU: i128 = 7_244_019_458_077_122_842;
/// What [`SolidView::project`] keeps of a depth step, so that slanted surfaces
/// round only once.
pub(crate) const DEPTH_PARTS: i64 = 256;
/// Corners further away than this, in subpixels, belong to triangles that are left out.
/// No picture shows such a one of a model. Only sprites whose art has very few texels
/// for a tile side can reach so far and still be in the picture.
const FAR: i64 = 1 << 29;

/// Sine and cosine of an angle in [`TURN`]ths, in steps of 2 to the power of -30.
/// The system's own may differ between machines.
pub(crate) fn sine_cosine(angle: i64) -> [i64; 2] {
    let angle = angle.rem_euclid(TURN);
    let quarter = TURN / 4;
    let rest = angle % quarter;
    // Up to an eighth of a turn the series is short.
    let swapped = rest > quarter / 2;
    let short = if swapped { quarter - rest } else { rest };
    let x = i128::from(short) * TAU / i128::from(TURN);
    let square = (x * x) >> 60;
    let series = |first: i128, from: i128| {
        let (mut term, mut sum) = (first, first);
        for step in 0..10 {
            let divisor = (from + 2 * step) * (from + 2 * step + 1);
            term = -((term * square) >> 60) / divisor;
            sum += term;
        }
        i64::try_from((sum + (1 << 29)) >> 30).unwrap_or(0)
    };
    let (sine, cosine) = (series(x, 2), series(1 << 60, 1));
    let (sine, cosine) = if swapped {
        (cosine, sine)
    } else {
        (sine, cosine)
    };
    match angle / quarter {
        0 => [sine, cosine],
        1 => [cosine, -sine],
        2 => [-sine, -cosine],
        _ => [-cosine, sine],
    }
}

pub(crate) fn turned(turn: u16) -> [i64; 2] {
    sine_cosine(i64::from(turn) * (TURN / 65_536))
}

/// A tilt in hundredths of a degree as an angle.
pub(crate) fn tilt_angle(tilt: u16) -> i64 {
    i64::from(tilt) * (TURN / 36_000)
}

/// Divides by a power of two and rounds to the nearest, halves up. Only for
/// [`Ways`], whose numbers fit, whatever the camera and the turn.
#[allow(clippy::cast_possible_truncation)]
fn shifted(value: i128, bits: u32) -> i32 {
    let way = (value + (1 << (bits - 1))) >> bits;
    debug_assert!(i32::try_from(way).is_ok());
    way as i32
}

/// A corner of a triangle in the picture.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SolidCorner {
    /// From the left and top edge, in [`SUBPIXEL_STEPS`].
    pub x: i64,
    pub y: i64,
    /// In 256ths of [`DEPTH_STEPS`].
    pub depth: i64,
}

/// A point of a model where it stands in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidPoint {
    pub corner: SolidCorner,
    /// Which way its surface faces: east, up and south, together 1 long, so that
    /// each corner of a triangle counts alike. All 0 where its bones cancel out.
    pub facing: [f64; 3],
}

/// Bits below a subpixel and below a 256th of a depth step in [`SolidSteps`].
const FINE: [u32; 3] = [28, 28, 24];

/// How far a step of 1/65,536 tile side east, up and south goes in the picture: to
/// the right, down and nearer, in parts of [`FINE`].
///
/// Each number is at most 2 to the power of 30, or 2 more by rounding: sines are at
/// most 1, any `u32` is a scale below 1,024 pixels, and a tile side has 16,384 steps
/// of depth. Turning a thing turns its east and south together, which makes neither
/// longer than both were.
type Ways = [[i32; 3]; 3];

/// How far from the picture's corner a thing may stand, in parts of [`FINE`]: 2 to the
/// power of 30 subpixels, or 4,096 tile sides of depth. No point of a model is more
/// than 222 tile sides from its place, which is less than 2 to the power of 26
/// subpixels. So all of a thing beyond this is further away than [`FAR`], or than any
/// depth that is drawn. Within it no sum needs more than 64 bits.
const OUTSIDE: i128 = 1 << 58;

/// Where [`SolidView::project`] ends.
const NOWHERE: i128 = 1 << 40;

/// A thing that stands so far away that no picture shows any of it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OutsidePicture;

/// Where a thing's own places show: whole numbers, and only sums of products, so
/// that a graphics card gets the same corners.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidSteps {
    /// For right, down and nearer: what one step of the thing's own east, up and
    /// south adds, in 2 to the power of -28 of a subpixel and of -24 of a 256th of a
    /// depth step.
    pub ways: [[i32; 3]; 3],
    /// What they start from, with a half for rounding. Depth counts from
    /// [`MIDDLE_DEPTH`].
    pub start: [i64; 3],
    turn: [i64; 2],
}

impl SolidSteps {
    /// The corner of a place of the thing, in steps of 1/65,536 tile side.
    #[must_use]
    pub fn corner(&self, own: [i32; 3]) -> SolidCorner {
        let [x, y, depth] = std::array::from_fn(|axis| {
            let along = self.ways[axis].iter().zip(own);
            let sum: i64 = along
                .map(|(way, own)| i64::from(*way) * i64::from(own))
                .sum();
            (self.start[axis] + sum) >> FINE[axis]
        });
        SolidCorner {
            x,
            y,
            depth: depth + MIDDLE_DEPTH * DEPTH_PARTS,
        }
    }
}

/// A camera and the size of its picture.
#[derive(Clone, Copy, Debug)]
pub struct SolidView {
    turn: [i64; 2],
    tilt: [i64; 2],
    ways: Ways,
    /// What the ways give for the camera's middle, held on a whole pixel and a whole
    /// step of depth, less the middle of the picture and a half for rounding.
    middle: [i128; 3],
    /// Bits of a whole pixel above [`FINE`], on which feet can be held.
    whole: u32,
}

/// A point of a model that holds a pose, before the model stands anywhere: its place in
/// steps of 1/65,536 tile side, and which way its surface faces, 1 long, or all 0 where
/// its bones cancel out. `matrices` are those of the body in its pose; a still thing
/// needs none. `None` as for [`Model::place`].
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn posed_point(
    model: &Model,
    matrices: &[BoneMatrix],
    number: usize,
) -> Option<([i32; 3], [f64; 3])> {
    // At most 128 tile sides, which is 2 to the power of 23 steps.
    let own = model
        .place(matrices, number)?
        .map(|part| (f64::from(part) * WORLD as f64).round() as i32);
    let facing = model.facing(matrices, number)?.map(f64::from);
    let length = facing.iter().map(|part| part * part).sum::<f64>().sqrt();
    let facing = facing.map(|part| if length > 0.0 { part / length } else { 0.0 });
    Some((own, facing))
}

/// The sine and cosine of a thing's turn, in steps of 2 to the power of -30.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn turn_steps(turn: u16) -> [i32; 2] {
    // At most 2 to the power of 30.
    turned(turn).map(|part| part as i32)
}

/// A camera in the numbers from which a graphics card works out [`SolidSteps`] itself.
///
/// The ways of a thing are `east * cosine + south * sine` and
/// `south * cosine - east * sine`, with [`turn_steps`], plus 2 to the power of 29 and
/// shifted by 30. Its start is what `ways` give for its place, 16 times, less `middle`.
/// All in 64 bits: what does not fit cancels out for a thing that [`SolidView::shows`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CameraSteps {
    /// [`SolidSteps::ways`] of a thing that is not turned.
    pub ways: [[i32; 3]; 3],
    /// The lower 64 bits.
    pub middle: [i64; 3],
}

impl SolidSteps {
    /// A point of the thing's model, as [`posed_point`] gives it.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn point(
        &self,
        model: &Model,
        matrices: &[BoneMatrix],
        number: usize,
    ) -> Option<SolidPoint> {
        let (own, facing) = posed_point(model, matrices, number)?;
        let [sine, cosine] = self.turn.map(|part| part as f64 / f64::from(1 << ONE));
        Some(SolidPoint {
            corner: self.corner(own),
            facing: [
                facing[0] * cosine - facing[2] * sine,
                facing[1],
                facing[0] * sine + facing[2] * cosine,
            ],
        })
    }
}

impl SolidView {
    #[must_use]
    pub fn new(camera: &SolidCamera, width: u32, height: u32) -> Self {
        Self::with_samples(camera, [width, height], 0).0
    }

    /// The same with `1 << doubled` samples across a pixel, each a pixel of this view:
    /// what is held on a whole pixel is held on that many. The size counts pixels. Also
    /// how far the middle is from there, in steps of 2 to the power of -8 of a pixel,
    /// rounded down.
    pub(crate) fn with_samples(
        camera: &SolidCamera,
        [width, height]: [u32; 2],
        doubled: u32,
    ) -> (Self, [i64; 2]) {
        let (turn, tilt) = (turned(camera.turn), sine_cosine(tilt_angle(camera.tilt)));
        let [sine, cosine] = turn.map(i128::from);
        let [down, level] = tilt.map(i128::from);
        let scale = i128::from(camera.scale) << doubled;
        // 30 bits of each angle, 22 of the scale, 16 of a tile side; 8 for the parts.
        let across = |way: i128| shifted(way * scale, 30 + 22 + 16 - 8 - FINE[0]);
        let along = |way: i128| shifted(way * scale, 60 + 22 + 16 - 8 - FINE[1]);
        let near = |way: i128| shifted(way, 60 + 16 - 14 - 8 - FINE[2]);
        let ways = [
            [across(cosine), 0, across(sine)],
            [
                along(-sine * down),
                along(-(level << ONE)),
                along(cosine * down),
            ],
            [near(-sine * level), near(down << ONE), near(cosine * level)],
        ];
        let middle = camera.middle.map(in_world);
        let held = [width, height, 0].map(|side| i128::from(side / 2));
        // A whole pixel has 8 bits of parts, as a whole step of depth.
        let whole = [FINE[0] + 8 + doubled, FINE[1] + 8 + doubled, FINE[2] + 8];
        let at: [i128; 3] = std::array::from_fn(|axis| sum(ways[axis], middle));
        let rest = [0, 1].map(|axis| {
            let rest = at[axis] & ((1 << whole[axis]) - 1);
            i64::try_from(rest >> (whole[axis] - 8)).unwrap_or(0)
        });
        let view = Self {
            turn,
            tilt,
            ways,
            middle: std::array::from_fn(|axis| {
                (((at[axis] >> whole[axis]) - held[axis]) << whole[axis]) - (1 << (FINE[axis] - 1))
            }),
            whole: 8 + doubled,
        };
        (view, rest)
    }

    /// This view with the picture moved so that `place` comes nearer to a whole pixel,
    /// by `hold` of [`LOOK_STEPS`]. For all that stands there.
    #[must_use]
    pub fn holding(&self, place: [i32; 3], hold: u16) -> Self {
        let mut view = *self;
        for axis in [0, 1] {
            let bits = FINE[axis] + self.whole;
            // Without the half for rounding.
            let at = sum(self.ways[axis], place.map(in_world))
                - self.middle[axis]
                - (1 << (FINE[axis] - 1));
            let nearest = ((at + (1 << (bits - 1))) >> bits) << bits;
            view.middle[axis] -= (nearest - at) * i128::from(hold) / i128::from(LOOK_STEPS);
        }
        view
    }

    /// The place in the world, in tile sides, that shows at a point of the picture,
    /// which is in [`SUBPIXEL_STEPS`], and is so near, in [`DEPTH_STEPS`].
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn place_at(&self, x: i64, y: i64, depth: u32) -> [f64; 3] {
        let depth = (i64::from(depth) - MIDDLE_DEPTH) * DEPTH_PARTS;
        let mut place = [0.0; 3];
        // The three ways stand at right angles to one another.
        for (axis, at) in [x, y, depth].into_iter().enumerate() {
            let at = (i128::from(at) << FINE[axis]) + self.middle[axis] + (1 << (FINE[axis] - 1));
            let ways = self.ways[axis].map(f64::from);
            let length: f64 = ways.iter().map(|way| way * way).sum();
            let along = at as f64 / length / WORLD as f64;
            for (part, way) in place.iter_mut().zip(ways) {
                *part += way * along;
            }
        }
        place
    }

    pub(crate) const fn turn(&self) -> [i64; 2] {
        self.turn
    }

    pub(crate) const fn tilt(&self) -> [i64; 2] {
        self.tilt
    }

    /// The ways to the right, down and towards the viewer: east, up and south, 1 long.
    #[must_use]
    pub fn directions(&self) -> [[f64; 3]; 3] {
        self.ways.map(|way| {
            let way = way.map(f64::from);
            let length = way.iter().map(|part| part * part).sum::<f64>().sqrt();
            way.map(|part| part / length)
        })
    }

    /// Where a place in the world shows. It is in steps of 1/65,536 tile side.
    #[must_use]
    pub fn project(&self, place: [i64; 3]) -> SolidCorner {
        self.project_finer(place, 0)
    }

    /// The same for a place with so many more bits below a step.
    pub(crate) fn project_finer(&self, place: [i64; 3], bits: u32) -> SolidCorner {
        let [x, y, depth] = std::array::from_fn(|axis| {
            let from = self.middle[axis] << bits;
            let at = (sum(self.ways[axis], place) - from) >> (FINE[axis] + bits);
            // Any place of a scene is far within this, and what is not lies beyond
            // `FAR`.
            i64::try_from(at.clamp(-NOWHERE, NOWHERE)).unwrap_or(0)
        });
        SolidCorner {
            x,
            y,
            depth: depth + MIDDLE_DEPTH * DEPTH_PARTS,
        }
    }

    fn start(&self, place: [i32; 3]) -> Result<[i64; 3], OutsidePicture> {
        let stands = place.map(in_world);
        let mut start = [0; 3];
        for (axis, start) in start.iter_mut().enumerate() {
            let at = sum(self.ways[axis], stands) - self.middle[axis];
            if at.abs() >= OUTSIDE {
                return Err(OutsidePicture);
            }
            *start = i64::try_from(at).map_err(|_| OutsidePicture)?;
        }
        Ok(start)
    }

    /// Whether [`SolidView::steps`] has a result for a thing in this place.
    #[must_use]
    pub fn shows(&self, place: [i32; 3]) -> bool {
        self.start(place).is_ok()
    }

    /// This view for a graphics card.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn camera_steps(&self) -> CameraSteps {
        CameraSteps {
            ways: self.ways,
            middle: self.middle.map(|part| part as i64),
        }
    }

    /// Where the places of a thing show that stands somewhere.
    ///
    /// # Errors
    /// [`OutsidePicture`] for a thing of which no picture of this camera shows
    /// anything, because it is so far away.
    pub fn steps(&self, place: [i32; 3], turn: u16) -> Result<SolidSteps, OutsidePicture> {
        let start = self.start(place)?;
        let turn = turned(turn);
        let [sine, cosine] = turn.map(i128::from);
        let ways = self.ways.map(|[east, up, south]| {
            let [east, south] = [east, south].map(i128::from);
            [
                shifted(east * cosine + south * sine, ONE),
                up,
                shifted(south * cosine - east * sine, ONE),
            ]
        });
        Ok(SolidSteps { ways, start, turn })
    }
}

fn sum(ways: [i32; 3], place: [i64; 3]) -> i128 {
    let along = ways.into_iter().zip(place);
    along
        .map(|(way, place)| i128::from(way) * i128::from(place))
        .sum()
}

pub(crate) fn in_world(step: i32) -> i64 {
    i64::from(step) * (WORLD / i64::from(PLACE_STEPS_PER_TILE))
}

/// A triangle in the picture.
#[derive(Clone, Copy, Debug)]
pub struct SolidTriangle {
    /// Clockwise as seen, so that the weights inside are above 0.
    corners: [SolidCorner; 3],
    /// Whether the last two corners changed places for that.
    swapped: bool,
    area: i64,
}

/// A pixel that a triangle covers.
#[derive(Clone, Copy, Debug)]
pub struct SolidPixel {
    pub x: u32,
    pub y: u32,
    /// In [`DEPTH_STEPS`], around [`MIDDLE_DEPTH`].
    pub depth: u32,
    /// How much each corner of the triangle counts, together 1.
    pub weights: [f64; 3],
}

impl SolidTriangle {
    /// `None` for one that shows no area.
    #[must_use]
    pub fn new(corners: [SolidCorner; 3]) -> Option<Self> {
        let near = |corner: &SolidCorner| corner.x.abs() <= FAR && corner.y.abs() <= FAR;
        if !corners.iter().all(near) {
            return None;
        }
        let [first, second, third] = corners;
        let area = weight(first, second, third.x, third.y);
        let swapped = area < 0;
        (area != 0).then(|| Self {
            corners: if swapped {
                [first, third, second]
            } else {
                corners
            },
            swapped,
            area: area.abs(),
        })
    }

    /// Whether its front is seen: that from which its corners run
    /// counterclockwise.
    #[must_use]
    pub const fn front(&self) -> bool {
        self.swapped
    }

    /// The pixels it can cover in a picture of this size.
    #[must_use]
    pub fn bounds(&self, width: u32, height: u32) -> PixelBounds {
        let span = |at: fn(&SolidCorner) -> i64, side: u32| {
            let all = self.corners.map(|corner| at(&corner));
            let low = all.into_iter().min().unwrap_or(0);
            let high = all.into_iter().max().unwrap_or(0);
            // The first pixel whose middle is not before, and the last.
            let half = SUBPIXEL_STEPS / 2;
            let first = -(half - low).div_euclid(SUBPIXEL_STEPS);
            let end = (high - half).div_euclid(SUBPIXEL_STEPS) + 1;
            [first, end].map(|at| u32::try_from(at.clamp(0, i64::from(side))).unwrap_or(0))
        };
        let [left, right] = span(|corner| corner.x, width);
        let [top, bottom] = span(|corner| corner.y, height);
        PixelBounds {
            left,
            top,
            right,
            bottom,
        }
    }

    /// How a value that the corners have changes from one pixel to the next, to
    /// the right and down. It is the same all over the triangle.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn slope(&self, values: [f64; 3]) -> [f64; 2] {
        let [first, second, third] = self.in_order(values);
        let [a, b, c] = self.corners;
        let (up, over) = (second - first, third - first);
        let area = self.area as f64 / SUBPIXEL_STEPS as f64;
        let [bx, by, cx, cy] = [b.x - a.x, b.y - a.y, c.x - a.x, c.y - a.y].map(|part| part as f64);
        [(up * cy - over * by) / area, (over * bx - up * cx) / area]
    }

    fn in_order<T: Copy>(&self, [first, second, third]: [T; 3]) -> [T; 3] {
        if self.swapped {
            [first, third, second]
        } else {
            [first, second, third]
        }
    }

    /// Visits each pixel whose middle it covers and whose depth can be drawn. Of
    /// two triangles that share an edge, each pixel on it belongs to one.
    #[allow(clippy::cast_precision_loss)]
    pub fn for_each_pixel(&self, width: u32, height: u32, mut visit: impl FnMut(SolidPixel)) {
        let bounds = self.bounds(width, height);
        let [a, b, c] = self.corners;
        let edges = [(b, c), (c, a), (a, b)];
        let depths = self.corners.map(|corner| i128::from(corner.depth));
        let whole = i128::from(self.area) * i128::from(DEPTH_PARTS);
        let middle = |pixel: u32| i64::from(pixel) * SUBPIXEL_STEPS + SUBPIXEL_STEPS / 2;
        for y in bounds.top..bounds.bottom {
            for x in bounds.left..bounds.right {
                let weights = edges.map(|(from, to)| weight(from, to, middle(x), middle(y)));
                let covered = edges.iter().zip(weights).all(|((from, to), weight)| {
                    covers(i128::from(weight), (from.x, from.y), (to.x, to.y))
                });
                if !covered {
                    continue;
                }
                let sum: i128 = weights
                    .into_iter()
                    .zip(depths)
                    .map(|(weight, depth)| i128::from(weight) * depth)
                    .sum();
                let depth = (2 * sum + whole).div_euclid(2 * whole);
                if !(1..2 * i128::from(MIDDLE_DEPTH)).contains(&depth) {
                    continue;
                }
                let shares = weights.map(|weight| weight as f64 / self.area as f64);
                visit(SolidPixel {
                    x,
                    y,
                    depth: u32::try_from(depth).unwrap_or(0),
                    weights: self.in_order(shares),
                });
            }
        }
    }
}

/// Twice the area of the triangle that an edge makes with a point.
const fn weight(from: SolidCorner, to: SolidCorner, x: i64, y: i64) -> i64 {
    (to.x - from.x) * (y - from.y) - (to.y - from.y) * (x - from.x)
}

/// The level of detail that shows for one that a thing asks for: the simplest if the
/// model has fewer. A body may have none at all, and then shows nothing.
#[must_use]
pub fn shown_level(model: &Model, level: u8) -> usize {
    usize::from(level).min(model.levels().len().saturating_sub(1))
}

/// The numbers of the points that a level of detail has, which no other level uses.
/// There are none in a level that the model has not.
#[must_use]
pub fn level_points(model: &Model, level: usize) -> Range<usize> {
    let mut counts = model.levels().iter().map(|level| level.points as usize);
    let first = counts.by_ref().take(level).sum();
    first..first + counts.next().unwrap_or(0)
}

/// Where the corners of surfaces are in [`Model::corner_block`], in a level of detail
/// that the model has, or nowhere for a model without any. Each corner is two bytes.
fn corner_bytes(model: &Model, level: usize, surfaces: Range<usize>) -> Range<usize> {
    let count = |corners: &[u32]| corners.iter().map(|count| *count as usize).sum::<usize>();
    let mut levels = model.levels().iter().map(|level| &level.corners[..]);
    let before: usize = levels.by_ref().take(level).map(count).sum();
    let own = levels.next().unwrap_or_default();
    let first = before + count(&own[..surfaces.start]);
    2 * first..2 * (first + count(&own[surfaces]))
}

fn triangles(bytes: &[u8]) -> impl ExactSizeIterator<Item = [usize; 3]> + '_ {
    bytes.chunks_exact(6).map(|triangle| {
        [0, 2, 4].map(|at| usize::from(u16::from_le_bytes([triangle[at], triangle[at + 1]])))
    })
}

/// The triangles of one level of detail, or of the simplest if there are fewer.
/// Each is the numbers of three points, which share a surface.
#[must_use]
pub fn level_triangles(model: &Model, level: u8) -> impl ExactSizeIterator<Item = [usize; 3]> + '_ {
    let all = 0..model.surfaces().len();
    let bytes = corner_bytes(model, shown_level(model, level), all);
    triangles(&model.corner_block()[bytes])
}

/// One surface of one thing in a solid world.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidPart {
    /// Its place in [`SolidScene::things`].
    pub thing: usize,
    /// The level of detail that shows.
    pub level: usize,
    /// Its place among the surfaces of the model.
    pub surface: usize,
}

impl SolidPart {
    /// Where its corners are among all of the thing's model, each two bytes in
    /// [`Model::corner_block`].
    #[must_use]
    pub fn corners(&self, model: &Model) -> Range<usize> {
        let bytes = corner_bytes(model, self.level, self.surface..self.surface + 1);
        bytes.start / 2..bytes.end / 2
    }

    /// Its triangles, of the thing's model. Each is the numbers of three points.
    #[must_use]
    pub fn triangles<'a>(
        &self,
        model: &'a Model,
    ) -> impl ExactSizeIterator<Item = [usize; 3]> + use<'a> {
        let bytes = corner_bytes(model, self.level, self.surface..self.surface + 1);
        triangles(&model.corner_block()[bytes])
    }
}

/// All surfaces of a solid world's things, in the order that decides at equal depth:
/// the later one shows. It goes by the names of the model and of its textures, the level
/// of detail, the surface, and then the thing's semantic identity and part. So all
/// things of one model can be drawn together, and nothing depends on what else is in
/// [`SolidScene::models`], or where. `models` are those of the scene, in its order.
///
/// # Panics
/// For a scene that [`with_solid`](tilewright_scene::SceneBundle::with_solid) refuses, or
/// for fewer `models` than it has.
#[must_use]
pub fn solid_parts<'a>(scene: &SolidScene, models: impl Fn(usize) -> &'a Model) -> Vec<SolidPart> {
    let mut by_name: Vec<_> = (0..scene.models.len()).collect();
    by_name.sort_by_key(|at| &scene.models[*at]);
    // A model that is there twice counts as one.
    let mut order = vec![0; by_name.len()];
    for pair in by_name.windows(2) {
        let same = scene.models[pair[0]] == scene.models[pair[1]];
        order[pair[1]] = order[pair[0]] + usize::from(!same);
    }
    let mut parts = Vec::new();
    for (thing, stands) in scene.things.iter().enumerate() {
        let model = models(stands.model as usize);
        let level = shown_level(model, stands.level);
        let shown = model.levels().get(level).into_iter();
        for (surface, corners) in shown.flat_map(|level| &level.corners).enumerate() {
            if *corners > 0 {
                parts.push(SolidPart {
                    thing,
                    level,
                    surface,
                });
            }
        }
    }
    parts.sort_by_key(|part| {
        let model = order[scene.things[part.thing].model as usize];
        (model, part.level, part.surface, part.thing)
    });
    parts
}

/// Where a point of a surface is in the surface's picture, of which 0 to 1 is
/// the whole.
#[must_use]
pub fn picture_place(texture: [u16; 2], surface: &ModelSurface) -> [f64; 2] {
    texture.map(|part| f64::from(u32::from(part) * u32::from(surface.repeat)) / 65_536.0)
}
