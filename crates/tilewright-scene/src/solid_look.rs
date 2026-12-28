// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! How the pixels of a solid scene are made, and how its things take light.

use crate::{Error, LightField, MAXIMUM_SCALE, SolidScene, Viewport};

/// What a share of 1 is in [`SolidLook`] and [`SolidSpot::strength`].
pub const LOOK_STEPS: u16 = 256;

/// The largest [`SolidLook::step`].
pub const MAXIMUM_PIXEL_STEP: u8 = 16;

/// Most samples that the picture of a scene may have when [`SolidLook::samples`] is 2.
pub const MAXIMUM_SOLID_SAMPLES: u64 = 1 << 25;

/// Most [`SolidSpot`]s in a scene.
pub const MAXIMUM_SOLID_SPOTS: usize = 4_096;

/// The largest [`SolidSpot::radius`]: two tile sides.
pub const MAXIMUM_SPOT_RADIUS: u16 = 8_192;

/// The largest [`SolidSides::out`]: half a tile side.
pub const MAXIMUM_LIGHT_OUT: u16 = 2_048;

/// How a solid world becomes pixels. The default changes nothing: a pixel of the
/// picture is one of the target.
///
/// First the world is drawn small, each pixel from its samples. Then come the spots, the
/// line and the scene's finishes, and in the end each small pixel becomes a square of
/// `step` pixels. [`crate::SolidCamera::scale`] counts small pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidLook {
    /// How many samples a small pixel has across, and as many down: 1 or 2. It shows
    /// their mean.
    pub samples: u8,
    /// How many pixels of the target a small one has across, and as many down: 1 to
    /// [`MAXIMUM_PIXEL_STEP`]. Above 1, moving the camera moves the picture by single
    /// pixels of the target, while the small picture itself moves by whole pixels.
    pub step: u8,
    /// What is left of a colour on the line along the edge of a thing, in
    /// [`LOOK_STEPS`]. All of it means no line. See [`SolidLine`].
    pub line: u16,
    /// The same where two surfaces of a [`SolidLine::Map`] meet at an angle, or one
    /// shows right behind another, to its left or below it.
    pub crease: u16,
    /// How bright models are that face east, up, south, west, down and north, in
    /// [`LOOK_STEPS`] up to twice as bright. What faces between them gets a mix. It
    /// is on top of any light, and leaves sprites alone.
    pub sides: [u16; 6],
    /// How far the foot of what is [`SolidMarks::held`] goes to the nearest whole small
    /// pixel, in [`LOOK_STEPS`]. All the way keeps who walks as calm as the ground
    /// under them. While the camera turns, 0 is calmer.
    pub hold: u16,
    /// The tile, east and south, at which the scene's light field begins.
    pub light_from: [i32; 2],
}

impl Default for SolidLook {
    fn default() -> Self {
        Self {
            samples: 1,
            step: 1,
            line: LOOK_STEPS,
            crease: LOOK_STEPS,
            sides: [LOOK_STEPS; 6],
            hold: 0,
            light_from: [0; 2],
        }
    }
}

/// Where a model or sprite takes its light from. It counts as that of painted art does:
/// it multiplies the stored colour. Tiles outside the field get the light of the
/// nearest one in it.
///
/// `floor` is the height, in [`crate::PLACE_STEPS_PER_TILE`], at which the light of the ground
/// plane counts, and `tall` how far above it that of the raised plane does. Between
/// them it blends.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SolidLight {
    /// It shows as it is.
    #[default]
    Full,
    /// All of it takes the light of one place, usually that of its foot, and only from
    /// the tile of that place. For people, furniture, plants and sprites.
    At {
        /// The level of the light field.
        level: u16,
        /// East and south, in [`crate::PLACE_STEPS_PER_TILE`].
        place: [i32; 2],
        floor: i32,
        tall: u32,
    },
    /// Each point takes the light of its own place. For models that are pieces of the
    /// map; sprites cannot.
    Own {
        /// The level of the light field.
        ground: u16,
        /// The tiles that it may take light from: the first one, east and south, and the
        /// one after the last. Without that the top of a wall would show a hair of the
        /// light beside it. Only steep faces with `sides` look beyond them, and only
        /// the way that they face.
        tiles: [i32; 4],
        /// Where faces that are upright, or steep, take theirs instead. Without it they
        /// are like any other: right for roofs and hills, but on a wall light from
        /// behind it would show.
        sides: Option<SolidSides>,
        floor: i32,
        tall: u32,
    },
}

/// Where steep faces take their light from, whichever way they face: the tile in
/// front of them, and never the one behind. A face is steep if it is within 37 degrees
/// of upright.
///
/// The samples of these levels are not those of the ground. In `front` the first row of
/// a tile is the light in front of faces to the south, from west to east, and its last
/// row that in front of faces to the east, from north to south. In `back` they are that
/// of faces to the north and to the west. The rows between them are not used.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidSides {
    pub front: u16,
    pub back: u16,
    /// How far in front of a face its tile is looked for, in
    /// [`crate::PLACE_STEPS_PER_TILE`] up to [`MAXIMUM_LIGHT_OUT`]. 0 is right for faces
    /// on the edge of a tile. Rock whose faces lie further in needs as much more, and
    /// half a tile side is right for all that fills a tile more or less.
    pub out: u16,
}

impl SolidLight {
    /// The levels it reads.
    fn levels(self) -> impl Iterator<Item = u16> {
        let levels = match self {
            Self::Full => [None; 3],
            Self::At { level, .. } => [Some(level), None, None],
            Self::Own { ground, sides, .. } => {
                let [front, back] = [
                    sides.map(|sides| sides.front),
                    sides.map(|sides| sides.back),
                ];
                [Some(ground), front, back]
            }
        };
        levels.into_iter().flatten()
    }

    fn fits(self, field: Option<&LightField>) -> bool {
        let sizes = match self {
            Self::Full => return true,
            Self::At { tall, .. } => tall > 0,
            Self::Own {
                tiles: [west, north, east, south],
                tall,
                sides,
                ..
            } => {
                west < east
                    && north < south
                    && tall > 0
                    && sides.is_none_or(|sides| sides.out <= MAXIMUM_LIGHT_OUT)
            }
        };
        sizes
            && field
                .is_some_and(|field| self.levels().all(|level| u32::from(level) < field.levels()))
    }
}

/// Which line a model or sprite gets where something behind it shows: its own colour,
/// darker. A slanted surface has none against itself.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SolidLine {
    /// None. For small plants, and for sprites, whose art has its own.
    #[default]
    None,
    /// For people and things: where what is behind is over 0.07 of a tile side away.
    Thing,
    /// For pieces of the map: over 0.16 of a tile side, and also, with
    /// [`SolidLook::crease`], where two of its surfaces meet at an angle.
    Map,
}

/// A soft round shadow under a thing, on whatever [`SolidMarks::takes_spots`]. It fades
/// out up and down as it does around, like a ball around the thing's place.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidSpot {
    /// Where it has faded out, in [`crate::PLACE_STEPS_PER_TILE`]: 1 to
    /// [`MAXIMUM_SPOT_RADIUS`].
    pub radius: u16,
    /// How much of the colour it takes in the middle, in [`LOOK_STEPS`].
    pub strength: u16,
}

/// How a [`crate::SolidThing`] or [`crate::SolidSprite`] takes part in the look of a
/// scene. The default is as if there were none.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SolidMarks {
    pub light: SolidLight,
    pub line: SolidLine,
    pub spot: Option<SolidSpot>,
    /// Whether the spots of others show on its faces that look up. For ground, floors
    /// and stairs. A carpet that is a sprite needs a low rank: a spot on it is off by as
    /// much as the rank brings it nearer.
    pub takes_spots: bool,
    /// Whether [`SolidLook::hold`] moves it. For who walks, with all they wear, and not
    /// for pieces that touch one another.
    pub held: bool,
}

impl SolidLook {
    /// Pixels across and down of the small picture for a target of this size. With a
    /// step above 1 it has room to move under the target, and with a line it has a pixel
    /// more on each side, so that the line there knows what is beside it.
    #[must_use]
    pub fn small_size(&self, width: u32, height: u32) -> [u32; 2] {
        let step = u32::from(self.step.max(1));
        let room = if step > 1 { 2 } else { 0 };
        let beside = if self.draws_line() { 2 } else { 0 };
        [width, height].map(|side| side.div_ceil(step) + room + beside)
    }

    /// Whether there is any line, or crease.
    #[must_use]
    pub const fn draws_line(&self) -> bool {
        self.line < LOOK_STEPS || self.crease < LOOK_STEPS
    }

    fn check(&self, scale: u32, viewport: Viewport) -> Result<(), Error> {
        let share = |value: u16| value <= LOOK_STEPS;
        if !(1..=2).contains(&self.samples)
            || !(1..=MAXIMUM_PIXEL_STEP).contains(&self.step)
            || !share(self.line)
            || !share(self.crease)
            || !share(self.hold)
            || !self.sides.iter().all(|side| *side <= 2 * LOOK_STEPS)
            || u64::from(scale) * u64::from(self.samples) > u64::from(MAXIMUM_SCALE)
        {
            return Err(Error::InvalidValue);
        }
        let [across, down] = self
            .small_size(viewport.width, viewport.height)
            .map(u64::from);
        if self.samples > 1 && across * down * 4 > MAXIMUM_SOLID_SAMPLES {
            return Err(Error::LimitExceeded);
        }
        Ok(())
    }
}

impl SolidScene {
    /// The marks of all its things and sprites.
    pub fn marks(&self) -> impl Iterator<Item = &SolidMarks> + '_ {
        let things = self.things.iter().map(|thing| &thing.marks);
        things.chain(self.sprites.iter().map(|sprite| &sprite.marks))
    }

    /// Whether it is drawn as if there were neither [`SolidLook`] nor [`SolidMarks`].
    #[must_use]
    pub fn is_plain(&self) -> bool {
        let look = SolidLook {
            light_from: self.look.light_from,
            ..SolidLook::default()
        };
        self.look == look && self.marks().all(|marks| *marks == SolidMarks::default())
    }

    pub(crate) fn check_look(
        &self,
        field: Option<&LightField>,
        viewport: Viewport,
    ) -> Result<(), Error> {
        self.look.check(self.camera.scale, viewport)?;
        let spot_ok = |spot: SolidSpot| {
            (1..=MAXIMUM_SPOT_RADIUS).contains(&spot.radius) && spot.strength <= LOOK_STEPS
        };
        let marks_ok =
            |marks: &SolidMarks| marks.light.fits(field) && marks.spot.is_none_or(spot_ok);
        let own = |marks: &SolidMarks| matches!(marks.light, SolidLight::Own { .. });
        if !self.marks().all(marks_ok) || self.sprites.iter().any(|sprite| own(&sprite.marks)) {
            return Err(Error::InvalidValue);
        }
        if self.marks().filter(|marks| marks.spot.is_some()).count() > MAXIMUM_SOLID_SPOTS {
            return Err(Error::LimitExceeded);
        }
        Ok(())
    }
}
