// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where models in space lie in a picture, and which pixels their triangles
//! cover. All in whole numbers, so every machine gets the same pixels.

use crate::{BoneMatrix, Model, ModelLevel, ModelSurface, PixelBounds, SUBPIXEL_STEPS, covers};
use tilewright_scene::{PLACE_STEPS_PER_TILE, SolidCamera, SolidThing};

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
/// Bits of a depth step in [`SolidView::seen`]: 16 of the place and 30 of each
/// angle, less 14.
const DEPTH_BITS: u32 = 16 + 2 * ONE - 14;
/// Corners further away than this, in subpixels, belong to triangles that no
/// picture shows.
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

/// Divides by a power of two and rounds to the nearest, halves up.
fn shifted(value: i128, bits: u32) -> i64 {
    // Places are far below the limits of 64 bits.
    i64::try_from((value + (1 << (bits - 1))) >> bits).unwrap_or(i64::MAX)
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

/// A camera and the size of its picture.
#[derive(Clone, Copy, Debug)]
pub struct SolidView {
    turn: [i64; 2],
    tilt: [i64; 2],
    scale: i64,
    /// What [`Self::seen`] gives for the camera's middle, held on a whole pixel.
    middle: [i64; 2],
    middle_depth: i128,
}

impl SolidView {
    #[must_use]
    pub fn new(camera: &SolidCamera, width: u32, height: u32) -> Self {
        let mut view = Self {
            turn: turned(camera.turn),
            tilt: sine_cosine(tilt_angle(camera.tilt)),
            scale: i64::from(camera.scale),
            middle: [0; 2],
            middle_depth: 0,
        };
        let ([x, y], depth) = view.seen(camera.middle.map(in_world));
        // The picture moves by whole pixels and whole steps of depth, and all
        // things in it move alike.
        let pixel = |at: i64, side: u32| {
            (at.div_euclid(SUBPIXEL_STEPS) - i64::from(side / 2)) * SUBPIXEL_STEPS
        };
        view.middle = [pixel(x, width), pixel(y, height)];
        view.middle_depth = i128::from(shifted(depth, DEPTH_BITS)) << DEPTH_BITS;
        view
    }

    pub(crate) const fn turn(&self) -> [i64; 2] {
        self.turn
    }

    pub(crate) const fn tilt(&self) -> [i64; 2] {
        self.tilt
    }

    /// Where a place is, in subpixels from the one that shows the world's origin,
    /// and how near it is.
    fn seen(&self, place: [i64; 3]) -> ([i64; 2], i128) {
        let [x, y, z] = place.map(i128::from);
        let [sine, cosine] = self.turn.map(i128::from);
        let [down, level] = self.tilt.map(i128::from);
        let right = x * cosine + z * sine;
        let ahead = x * sine - z * cosine;
        let up = ((y * level) << ONE) + ahead * down;
        let near = ((y * down) << ONE) - ahead * level;
        let scale = i128::from(self.scale);
        // 16 bits of the place, 30 of each angle and 22 of the scale, less 8 for
        // the subpixels. Without the first 16, `up` times the scale has room.
        let up = (up + (1 << 15)) >> 16;
        let across = shifted(right * scale, 16 + ONE + 22 - 8);
        ([across, -shifted(up * scale, 2 * ONE + 22 - 8)], near)
    }

    /// Where a place in the world shows. It is in steps of 1/65,536 tile side.
    #[must_use]
    pub fn project(&self, place: [i64; 3]) -> SolidCorner {
        let ([x, y], near) = self.seen(place);
        // 8 bits for the parts of a step.
        let near = shifted(near - self.middle_depth, DEPTH_BITS - 8);
        SolidCorner {
            x: x - self.middle[0],
            y: y - self.middle[1],
            depth: near + MIDDLE_DEPTH * DEPTH_PARTS,
        }
    }

    /// A model's point, for a thing that stands somewhere. `matrices` are those of
    /// the body in its pose; a still thing needs none. `None` as for
    /// [`Model::place`].
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub fn point(
        &self,
        thing: &SolidThing,
        model: &Model,
        matrices: &[BoneMatrix],
        number: usize,
    ) -> Option<SolidPoint> {
        let [sine, cosine] = turned(thing.turn);
        let [x, y, z] = model
            .place(matrices, number)?
            .map(|part| (f64::from(part) * WORLD as f64).round() as i64);
        let turn = |first: i64, second: i64| shifted(i128::from(first) + i128::from(second), ONE);
        let own = [turn(x * cosine, -z * sine), y, turn(x * sine, z * cosine)];
        let stands = thing.place.map(in_world);
        let facing = model.facing(matrices, number)?.map(f64::from);
        let length = facing.iter().map(|part| part * part).sum::<f64>().sqrt();
        let facing = facing.map(|part| if length > 0.0 { part / length } else { 0.0 });
        let [sine, cosine] = [sine, cosine].map(|part| part as f64 / f64::from(1 << ONE));
        Some(SolidPoint {
            corner: self.project(std::array::from_fn(|axis| stands[axis] + own[axis])),
            facing: [
                facing[0] * cosine - facing[2] * sine,
                facing[1],
                facing[0] * sine + facing[2] * cosine,
            ],
        })
    }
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

/// The triangles of one level of detail, or of the simplest if there are fewer.
/// Each is the numbers of three points, which share a surface.
#[must_use]
pub fn level_triangles(model: &Model, level: u8) -> impl ExactSizeIterator<Item = [usize; 3]> + '_ {
    let levels = model.levels();
    let shown = usize::from(level).min(levels.len().saturating_sub(1));
    // Each corner is two bytes.
    let end = |levels: &[ModelLevel]| {
        let corners = levels.iter().flat_map(|level| &level.corners);
        2 * corners.map(|count| *count as usize).sum::<usize>()
    };
    let bytes = end(&levels[..shown])..end(&levels[..levels.len().min(shown + 1)]);
    model.corner_block()[bytes].chunks_exact(6).map(|triangle| {
        [0, 2, 4].map(|at| usize::from(u16::from_le_bytes([triangle[at], triangle[at + 1]])))
    })
}

/// Where a point of a surface is in the surface's picture, of which 0 to 1 is
/// the whole.
#[must_use]
pub fn picture_place(texture: [u16; 2], surface: &ModelSurface) -> [f64; 2] {
    texture.map(|part| f64::from(u32::from(part) * u32::from(surface.repeat)) / 65_536.0)
}
