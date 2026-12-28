// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The light, the spots, the line and the small picture of a solid scene.

use crate::{DEPTH_STEPS, GRAYSCALE_WEIGHTS, SUBPIXEL_STEPS, SolidView, sample_light};
use tilewright_scene::{
    Bloom, LOOK_STEPS, LightField, PLACE_STEPS_PER_TILE, QuadCover, QuadLight, SolidCamera,
    SolidLight, SolidLine, SolidLook, SolidSides, SolidSpot, Vignette,
};

/// A face is steep if less than this of its facing looks up or down: the sine of 37
/// degrees, moved to where no facing of three `i8`s comes within 3 millionths. So all
/// points of a flat face count alike, on every machine.
const STEEP: f64 = 0.601_987;

/// A face that looks just between two sides counts as one to the north or south, on
/// every machine.
const BETWEEN: f64 = 1.0 / 64.0;

/// Red, green and blue brightness and greyscale, as [`sample_light`] gives them.
pub type Light = [f32; 4];

/// All tiles there are.
const ANY: [f64; 4] = [
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
    f64::INFINITY,
    f64::INFINITY,
];

fn steps(value: i32) -> f64 {
    f64::from(value) / f64::from(PLACE_STEPS_PER_TILE)
}

/// The light at a point of the field, from the tile that `within` is in, or the nearest
/// one of some.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn light_of_tile(
    field: &LightField,
    level: u16,
    within: [f64; 2],
    [west, north, east, south]: [f64; 4],
    at: impl Fn([f64; 2]) -> [f64; 2],
    lift: f64,
) -> Light {
    let size = field.size();
    let tile = [0, 1].map(|axis| {
        let last = f64::from(size[axis]) - 1.0;
        (within[axis] + f64::from(crate::LIGHT_NUDGE))
            .floor()
            .min([east, south][axis] - 1.0)
            .max([west, north][axis])
            .clamp(0.0, last)
    });
    let [x, y] = at(tile);
    let [column, row] = tile.map(|side| side as u16);
    let light = QuadLight {
        level,
        tiles: [column, row, column + 1, row + 1],
        at: [[0.0; 3]; 4],
        cover: QuadCover::NONE,
    };
    sample_light(field, &light, [x as f32, y as f32, lift as f32])
}

/// The light of a [`SolidLight::At`] on the ground plane and on the raised one, and the
/// height in tile sides at which each counts. `None` for any other light. A renderer
/// needs it once for each thing.
#[must_use]
pub fn light_at_foot(
    field: &LightField,
    look: &SolidLook,
    light: SolidLight,
) -> Option<([Light; 2], [f64; 2])> {
    let SolidLight::At {
        level,
        place,
        floor,
        tall,
    } = light
    else {
        return None;
    };
    let place = [0, 1].map(|axis| steps(place[axis]) - f64::from(look.light_from[axis]));
    let planes = [0.0, 1.0].map(|lift| light_of_tile(field, level, place, ANY, |_| place, lift));
    let floor = steps(floor);
    let tall = f64::from(tall) / f64::from(PLACE_STEPS_PER_TILE);
    Some((planes, [floor, floor + tall]))
}

/// The blend of [`light_at_foot`] at a height in tile sides.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn light_at_height([ground, raised]: [Light; 2], [low, high]: [f64; 2], height: f64) -> Light {
    let lift = ((height - low) / (high - low)).clamp(0.0, 1.0) as f32;
    std::array::from_fn(|part| ground[part] + (raised[part] - ground[part]) * lift)
}

/// The light of a [`SolidLight::Own`] at a place in the world, in tile sides, of a
/// surface that faces a way that is 1 long. `None` for any other light.
#[must_use]
pub fn light_at_place(
    field: &LightField,
    look: &SolidLook,
    light: SolidLight,
    place: [f64; 3],
    facing: [f64; 3],
) -> Option<Light> {
    let SolidLight::Own {
        ground,
        tiles,
        sides,
        floor,
        tall,
    } = light
    else {
        return None;
    };
    let lift = (place[1] - steps(floor)) * f64::from(PLACE_STEPS_PER_TILE) / f64::from(tall);
    let from = look.light_from.map(f64::from);
    let mut at = [0, 1].map(|axis| place[2 * axis] - from[axis]);
    let mut tiles: [f64; 4] = std::array::from_fn(|side| f64::from(tiles[side]) - from[side % 2]);
    let [east, up, south] = facing;
    let Some(SolidSides { front, back, out }) = sides.filter(|_| up.abs() < STEEP) else {
        return Some(light_of_tile(field, ground, at, tiles, |_| at, lift));
    };
    // The axis that it faces along, and whether towards higher numbers.
    let axis = usize::from(east.abs() <= south.abs() + BETWEEN);
    let ahead = [east, south][axis] >= 0.0;
    let nudge = f64::from(crate::LIGHT_NUDGE);
    let out = steps(out.into()) + nudge;
    // The nudge of the lookup is towards higher numbers already.
    at[axis] += if ahead { out - nudge } else { -out - nudge };
    // Beyond its own tiles only that way: the next face along may look into a room.
    (tiles[axis], tiles[axis + 2]) = (f64::NEG_INFINITY, f64::INFINITY);
    let along = at[1 - axis];
    let kept = |tile: [f64; 2]| {
        // Along the first row for faces to the south and north, else along the last.
        let way = (along - tile[1 - axis]).clamp(0.0, 1.0);
        let [first, last] = [0.0, 1.0];
        [
            tile[0] + way,
            tile[1] + if axis == 1 { first } else { last },
        ]
    };
    let level = if ahead { front } else { back };
    Some(light_of_tile(field, level, at, tiles, kept, lift))
}

/// How bright [`SolidLook::sides`] make a surface that faces a way that is 1 long, or
/// all 0 where it faces nowhere: then they change nothing.
#[must_use]
pub fn side_share(sides: [u16; 6], facing: [f64; 3]) -> f64 {
    if facing.iter().all(|part| *part == 0.0) {
        return 1.0;
    }
    let along = facing.iter().enumerate().map(|(axis, part)| {
        let side = sides[if *part < 0.0 { axis + 3 } else { axis }];
        part * part * f64::from(side)
    });
    along.sum::<f64>() / f64::from(LOOK_STEPS)
}

/// A stored colour in a light, `share` times as bright.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn lit_rgb(stored: [u8; 3], light: Light, share: f64) -> [u8; 3] {
    let share = share as f32;
    let lit: [f32; 3] =
        std::array::from_fn(|channel| f32::from(stored[channel]) * share * light[channel]);
    let gray: f32 = (lit.iter().zip(GRAYSCALE_WEIGHTS))
        .map(|(part, weight)| part * weight)
        .sum();
    lit.map(|part| (part + (gray - part) * light[3]).round().clamp(0.0, 255.0) as u8)
}

/// Where the middle of the spot of a thing in a place lies, in tile sides: at its foot.
/// If that is held on a whole pixel, by [`SolidLook::hold`], it is where that pixel shows
/// the level of the foot. All else about the spot is seen with the view itself.
#[must_use]
pub fn spot_middle(view: &SolidView, place: [i32; 3], hold: u16) -> [f64; 3] {
    let [free, moved] = [*view, view.holding(place, hold)].map(|view| view.place_at(0, 0, 0));
    // Along the picture, and then along the way of sight. That has no end where the
    // view is level.
    let by: [f64; 3] = std::array::from_fn(|axis| free[axis] - moved[axis]);
    let near = view.directions()[2];
    let back = by[1] / near[1].max(0.1);
    std::array::from_fn(|axis| steps(place[axis]) + by[axis] - near[axis] * back)
}

/// How much of a colour a spot leaves, at a place so far from its middle: east, up and
/// south, in tile sides.
#[must_use]
pub fn spot_share(spot: SolidSpot, off: [f64; 3]) -> f64 {
    let radius = f64::from(spot.radius) / f64::from(PLACE_STEPS_PER_TILE);
    let away: f64 = off.iter().map(|part| part * part).sum();
    let left = (1.0 - away / (radius * radius)).max(0.0);
    1.0 - left * left * f64::from(spot.strength) / f64::from(LOOK_STEPS)
}

/// A colour of which a spot leaves so much.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn spotted_rgb(stored: [u8; 3], share: f64) -> [u8; 3] {
    stored.map(|part| (f64::from(part) * share).round() as u8)
}

/// What the line needs to know of a sample.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LineSample {
    pub line: SolidLine,
    /// In [`DEPTH_STEPS`], larger is nearer, and 0 is nothing.
    pub depth: u32,
    /// Which way it faces: east, up and south, 127 long.
    pub facing: [i8; 3],
}

/// How much is left of a colour on a line, for all samples of a picture.
#[derive(Clone, Copy, Debug)]
pub struct LineRule {
    line: u16,
    crease: u16,
    /// The ways to the right of, down and towards the viewer, 1 long.
    ways: [[f64; 3]; 3],
    /// Small pixels for a tile side.
    scale: f64,
}

/// Two surfaces that face further apart than this meet at an angle: the product of their
/// facings, three quarters of 127 times 127.
const ANGLE: i32 = 12_097;

/// The least that a facing counts as looking at the viewer.
const EDGE_ON: f64 = 0.05;

impl LineRule {
    #[must_use]
    pub fn new(camera: &SolidCamera, look: &SolidLook, view: &SolidView) -> Self {
        Self {
            line: look.line,
            crease: look.crease,
            ways: view.directions(),
            scale: f64::from(camera.scale) / f64::from(tilewright_scene::SCALE_STEPS),
        }
    }

    /// What is left of the colour of a sample, in [`LOOK_STEPS`]. Its `neighbours` are
    /// a small pixel to the right, left, up and down, `None` outside the picture.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn left(&self, sample: LineSample, neighbours: [Option<LineSample>; 4]) -> u16 {
        let most = match sample.line {
            SolidLine::None => return LOOK_STEPS,
            SolidLine::Thing => 0.07,
            SolidLine::Map => 0.16,
        };
        let facing = sample.facing.map(|part| f64::from(part) / 127.0);
        let [right, down, near] = self.ways.map(|way| -> f64 {
            way.iter()
                .zip(facing)
                .map(|(way, part)| way * part)
                .sum::<f64>()
        });
        let near = near.max(EDGE_ON);
        // How much further away the surface itself is, a small pixel on.
        let slopes = [right, -right, -down, down].map(|part| part / near / self.scale);
        let mut left = LOOK_STEPS;
        for (number, (other, slope)) in neighbours.into_iter().zip(slopes).enumerate() {
            let Some(other) = other else { continue };
            let behind =
                (i64::from(sample.depth) - i64::from(other.depth)) as f64 / DEPTH_STEPS as f64;
            if behind > 0.0 && (behind - slope) * near > most {
                left = left.min(self.line);
            } else if number % 2 == 0
                && [sample.line, other.line] == [SolidLine::Map; 2]
                && product(sample.facing, other.facing) < ANGLE
            {
                // Only on one side of where they meet.
                left = left.min(self.crease);
            }
        }
        left
    }
}

fn product(one: [i8; 3], other: [i8; 3]) -> i32 {
    let along = one.into_iter().zip(other);
    along.map(|(a, b)| i32::from(a) * i32::from(b)).sum()
}

/// A colour of which a line leaves so much, in [`LOOK_STEPS`].
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn lined_rgb(stored: [u8; 3], left: u16) -> [u8; 3] {
    stored.map(|part| ((u32::from(part) * u32::from(left) + 128) >> 8) as u8)
}

/// The small picture of a solid scene, and where it lies in the target.
#[derive(Clone, Copy, Debug)]
pub struct SmallPicture {
    /// Its pixels across and down.
    pub size: [u32; 2],
    /// Samples across a pixel of it, and as many down.
    pub samples: u32,
    /// Pixels of the target across one of it.
    pub step: u32,
    /// How many pixels of the target its corner is left of and above the target's.
    pub shift: [u32; 2],
    /// The camera for its samples.
    pub view: SolidView,
}

impl SmallPicture {
    /// For a target of this size, and a camera and look that
    /// [`SceneBundle::with_solid`](tilewright_scene::SceneBundle::with_solid) accepts.
    ///
    /// # Panics
    /// It may for others, here or later.
    #[must_use]
    pub fn new(camera: &SolidCamera, look: &SolidLook, width: u32, height: u32) -> Self {
        let size = look.small_size(width, height);
        let (samples, step) = (u32::from(look.samples), u32::from(look.step));
        let (view, rest) = SolidView::with_samples(camera, size, samples.trailing_zeros());
        let shift = [(width, 0), (height, 1)].map(|(side, axis)| {
            let rest = rest[axis] * i64::from(step) / SUBPIXEL_STEPS;
            let middle = size[axis] / 2 * step - side / 2;
            middle + u32::try_from(rest).unwrap_or(0)
        });
        Self {
            size,
            samples,
            step,
            shift,
            view,
        }
    }

    /// The pixel of it that shows at one of the target.
    #[must_use]
    pub fn pixel(&self, [x, y]: [u32; 2]) -> [u32; 2] {
        [
            (x + self.shift[0]) / self.step,
            (y + self.shift[1]) / self.step,
        ]
    }

    /// Where a place in the world shows in the target, in pixels from its left and top
    /// edge. `place` is in [`PLACE_STEPS_PER_TILE`]. For names and bars; `hold` is
    /// [`SolidLook::hold`] for what is held, and otherwise 0.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn screen(&self, place: [i32; 3], foot: [i32; 3], hold: u16) -> [f64; 2] {
        let corner = self
            .view
            .holding(foot, hold)
            .project(place.map(crate::solid::in_world));
        let side = (SUBPIXEL_STEPS * i64::from(self.samples)) as f64;
        [(corner.x, 0), (corner.y, 1)]
            .map(|(at, axis)| at as f64 / side * f64::from(self.step) - f64::from(self.shift[axis]))
    }

    /// A bloom of the scene, which counts pixels of the target, for the small picture.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn bloom(&self, bloom: Bloom) -> Bloom {
        Bloom {
            radius: bloom.radius / self.step as f32,
            ..bloom
        }
    }

    /// A vignette of the scene, which counts pixels of the target, for the small picture.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn vignette(&self, vignette: Vignette) -> Vignette {
        if self.step == 1 && self.shift == [0; 2] {
            return vignette;
        }
        let step = self.step as f32;
        Vignette {
            center: [0, 1].map(|axis| (vignette.center[axis] + self.shift[axis] as f32) / step),
            radius: vignette.radius.map(|radius| (radius / step).max(1.0)),
            ..vignette
        }
    }
}
