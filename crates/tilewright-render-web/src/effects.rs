// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Particle effects as a page sends them. The TypeScript package reads the
//! file of `docs/EFFECTS.md` and writes it down as plain numbers, which are
//! read here. The rules of an effect stay with `Effect::new`.

use crate::{
    errors::{CodedError, safe_integer},
    textures::WebTextures,
    world::{OBJECT_FRAME_BYTES, Words, decode_frame, malformed},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Aim, Births, Effect, EffectArt, EffectMove, EffectPlace, EffectPoint, EffectSource, EffectSpec,
    EmitterShape, EmitterSpec, Landing, PlacedEffect, Sway,
};
use tilewright_scene::TextureRect;

/// The emitter takes the light of the world.
pub const EFFECT_LIT: u32 = 1;
/// The emitter's particles lie on the ground.
pub const EFFECT_FLAT: u32 = 1 << 1;
/// The emitter's particles move with the effect.
pub const EFFECT_CARRIED: u32 = 1 << 2;

/// Numbers read one after another.
struct Numbers<'a>(&'a [f64]);

impl Numbers<'_> {
    fn next<const N: usize>(&mut self) -> Result<[f64; N], CodedError> {
        let (first, rest) = self
            .0
            .split_first_chunk::<N>()
            .ok_or_else(|| malformed("the effect ends too soon"))?;
        self.0 = rest;
        Ok(*first)
    }

    fn one(&mut self) -> Result<f64, CodedError> {
        self.next().map(|[value]| value)
    }

    fn whole(&mut self) -> Result<u32, CodedError> {
        self.one().and_then(whole)
    }

    /// A whole number, or `None` for one below 0.
    fn maybe(&mut self) -> Result<Option<u32>, CodedError> {
        let value = self.one()?;
        (value >= 0.0).then(|| whole(value)).transpose()
    }

    /// As many points as the next number says.
    fn points<const N: usize, T>(
        &mut self,
        read: impl Fn([f64; N]) -> Result<T, CodedError>,
    ) -> Result<Vec<T>, CodedError> {
        // It fails at the end of the numbers, however many it is to read.
        (0..self.whole()?)
            .map(|_| self.next().and_then(&read))
            .collect()
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn whole(value: f64) -> Result<u32, CodedError> {
    if value.trunc().to_bits() == value.to_bits() && (0.0..=f64::from(u32::MAX)).contains(&value) {
        Ok(value as u32)
    } else {
        Err(malformed("the effect needs a whole number"))
    }
}

/// An effect from its numbers: the moment to show without motion, then each
/// emitter as `packages/tilewright-render/src/effects.ts` writes it. `names`
/// holds one line for each emitter: the name of its art, or nothing.
///
/// # Errors
/// Returns `invalid-world` for numbers that are not an effect, and
/// `invalid-argument` for an effect that breaks one of its rules, naming the
/// emitter and the field.
pub fn decode_effect(numbers: &[f64], names: &str) -> Result<Effect, CodedError> {
    let mut numbers = Numbers(numbers);
    let still_millis = numbers.whole()?;
    let mut names = names.split('\n');
    let mut emitters = Vec::new();
    while !numbers.0.is_empty() {
        emitters.push(decode_emitter(
            &mut numbers,
            names.next().unwrap_or_default(),
        )?);
    }
    let spec = EffectSpec {
        emitters,
        still_millis,
    };
    Effect::new(&spec).map_err(|error| CodedError::new("invalid-argument", error.to_string()))
}

fn decode_emitter(numbers: &mut Numbers<'_>, name: &str) -> Result<EmitterSpec, CodedError> {
    let kind = numbers.whole()?;
    let (rate, after, lasts) = (numbers.one()?, numbers.whole()?, numbers.maybe()?);
    let births = match kind {
        0 => Births::PerSecond { rate, after, lasts },
        1 => Births::Burst {
            count: whole(rate)?,
            after,
        },
        _ => return Err(malformed("unknown births")),
    };
    let life = [numbers.whole()?, numbers.whole()?];
    let kind = numbers.whole()?;
    let stretch @ [radius, ..] = numbers.next::<3>()?;
    let from = match kind {
        0 => EffectSource::Point,
        1 => EffectSource::Disc(radius),
        2 => EffectSource::Ring(radius),
        3 => EffectSource::Line(stretch),
        4 => EffectSource::Between,
        _ => return Err(malformed("unknown source of particles")),
    };
    let (height, out) = (numbers.one()?, numbers.next()?);
    let aimed = numbers.whole()? != 0;
    let (toward, spread) = (numbers.next()?, numbers.one()?);
    let (rise, pull, drag) = (numbers.next()?, numbers.one()?, numbers.one()?);
    let (tiles, per_second) = (numbers.one()?, numbers.one()?);
    let spin = numbers.next()?;
    let (kind, speed) = (numbers.whole()?, numbers.one()?);
    let ground = match kind {
        0 => Landing::End,
        1 => Landing::Stay,
        2 => Landing::Bounce(speed),
        _ => return Err(malformed("unknown landing")),
    };
    let (kind, value, millis) = (numbers.whole()?, numbers.one()?, numbers.maybe()?);
    let shape = match kind {
        0 => EmitterShape::Spot,
        1 => EmitterShape::Ring,
        2 => EmitterShape::Streak { long: value },
        3 => EmitterShape::Flake,
        4 => EmitterShape::Art {
            name: name.to_owned(),
            // More than fit is more than an effect may have.
            frames: u16::try_from(whole(value)?).unwrap_or(u16::MAX),
            millis,
        },
        _ => return Err(malformed("unknown shape of particles")),
    };
    let flags = numbers.whole()?;
    if flags & !(EFFECT_LIT | EFFECT_FLAT | EFFECT_CARRIED) != 0 {
        return Err(malformed("unknown emitter flag"));
    }
    Ok(EmitterSpec {
        births,
        life,
        from,
        height,
        out,
        aim: aimed.then_some(Aim { toward, spread }),
        rise,
        pull,
        drag,
        sway: Sway { tiles, per_second },
        spin,
        ground,
        shape,
        size: numbers.points(|[at, size]| Ok((at, size)))?,
        color: numbers.points(|[at, red, green, blue, opacity]| {
            let channel = |value| {
                u8::try_from(whole(value)?).map_err(|_| malformed("a color goes from 0 to 255"))
            };
            let color = [
                channel(red)?,
                channel(green)?,
                channel(blue)?,
                channel(opacity)?,
            ];
            Ok((at, color))
        })?,
        shine: numbers.points(|[at, shine]| Ok((at, shine)))?,
        lit: flags & EFFECT_LIT != 0,
        flat: flags & EFFECT_FLAT != 0,
        carried: flags & EFFECT_CARRIED != 0,
    })
}

/// The pictures of an effect: a name on each line of `names`, how many
/// frames each has, and all of the frames as objects have them.
///
/// # Errors
/// Returns `unknown-texture` for one that is not uploaded,
/// `invalid-argument` for a frame that is not within its texture, and
/// `invalid-world` for frames of one picture that are not of one texture, or
/// not as many as `counts` says.
pub fn decode_art(
    names: &str,
    counts: &[u32],
    mut frames: &[u8],
    textures: &WebTextures,
) -> Result<BTreeMap<String, EffectArt>, CodedError> {
    let mut art = BTreeMap::new();
    for (name, count) in names.split('\n').zip(counts) {
        let (own, rest) = (*count as usize)
            .checked_mul(OBJECT_FRAME_BYTES)
            .and_then(|bytes| frames.split_at_checked(bytes))
            .ok_or_else(|| malformed("the effect's art ends inside a frame"))?;
        frames = rest;
        let own = own
            .chunks_exact(OBJECT_FRAME_BYTES)
            .map(|frame| decode_frame(&Words(frame), textures))
            .collect::<Result<Vec<_>, _>>()?;
        let texture = own
            .first()
            .map(|frame| frame.texture)
            .filter(|texture| own.iter().all(|frame| frame.texture == *texture))
            .ok_or_else(|| malformed("the frames of an effect's art need one texture"))?;
        let whole = TextureRect::whole(texture.width, texture.height);
        let frames = own.iter().map(|frame| frame.rect.unwrap_or(whole));
        let frames: Vec<_> = frames.collect();
        if !frames
            .iter()
            .all(|frame| frame.fits(texture.width, texture.height))
        {
            return Err(CodedError::new(
                "invalid-argument",
                format!(
                    "art {name} has a frame outside its texture of {} × {}",
                    texture.width, texture.height
                ),
            ));
        }
        art.insert(name.to_owned(), EffectArt { texture, frames });
    }
    if frames.is_empty() {
        Ok(art)
    } else {
        Err(malformed("the effect's art has frames without a name"))
    }
}

/// An effect in a world: its two coordinates and its height, the same of its
/// other end if it has one, the clocks at which it starts and ends, the end
/// below 0 for none, and its seed. The caller sets the rest.
///
/// # Errors
/// Returns `invalid-world` for another count of numbers, and
/// `invalid-argument` for a clock or a seed that is no whole number.
pub fn decode_placed(
    effect: Arc<Effect>,
    art: Arc<BTreeMap<String, EffectArt>>,
    place: &[f64],
    [start, end, seed]: [f64; 3],
) -> Result<PlacedEffect, CodedError> {
    let point = |[x, y, height]: [f64; 3]| EffectPoint {
        tile: [x, y],
        height,
    };
    let mut place = Numbers(place);
    let at = point(place.next()?);
    let to = (!place.0.is_empty()).then(|| place.next().map(point));
    let to = to.transpose()?;
    if !place.0.is_empty() {
        return Err(malformed("an effect has at most two ends"));
    }
    let end = (end >= 0.0).then(|| safe_integer(end, "endMillis"));
    Ok(PlacedEffect {
        place: EffectPlace { at, to },
        start_millis: safe_integer(start, "startMillis")?,
        end_millis: end.transpose()?,
        seed: safe_integer(seed, "seed")?,
        art,
        ..PlacedEffect::new(effect, at)
    })
}

/// How many numbers [`decode_moves`] reads for each move.
const MOVE_NUMBERS: usize = 11;

/// The steps of effects, from 11 numbers for each: the effect, `x`, `y` and
/// height, the same three for the other end, the level, the surface, the
/// sublayer, and 1 for a jump. NaN stands for what stays as it was; of the
/// other end, `x` tells.
///
/// # Errors
/// Returns `invalid-world` for anything else.
pub fn decode_moves(
    numbers: &[f64],
) -> Result<impl Iterator<Item = (u32, EffectMove)>, CodedError> {
    let (moves, rest) = numbers.as_chunks::<MOVE_NUMBERS>();
    if !rest.is_empty() {
        return Err(malformed("a move ends too soon"));
    }
    let maybe = |value: f64| (!value.is_nan()).then_some(value);
    let moves = moves.iter().map(|numbers| {
        let [id, x, y, height, to_x, to_y, to_height, ..] = *numbers;
        let [.., level, surface, sub_layer, jump] = *numbers;
        let step = EffectMove {
            tile: [x, y],
            height: maybe(height),
            to: maybe(to_x).map(|to_x| EffectPoint {
                tile: [to_x, to_y],
                height: to_height,
            }),
            level: maybe(level).map(small).transpose()?,
            surface: maybe(surface).map(small).transpose()?,
            sub_layer: maybe(sub_layer).map(small).transpose()?,
            jump: jump > 0.0,
        };
        Ok((whole(id)?, step))
    });
    Ok(moves.collect::<Result<Vec<_>, CodedError>>()?.into_iter())
}

/// A whole number that may be below 0.
#[allow(clippy::cast_possible_truncation)]
fn small<T: TryFrom<i64>>(value: f64) -> Result<T, CodedError> {
    let whole = (value.fract() == 0.0).then_some(value as i64);
    whole
        .and_then(|value| T::try_from(value).ok())
        .ok_or_else(|| malformed("a move needs a whole number"))
}

#[cfg(test)]
mod tests {
    use super::{decode_art, decode_effect, decode_moves, decode_placed};
    use crate::{textures::WebTextures, world::OBJECT_FRAME_BYTES};
    use std::sync::Arc;
    use tilewright_render_world::{
        Aim, Births, Effect, EffectMove, EffectPlace, EffectPoint, EffectSource, EffectSpec,
        EmitterShape, EmitterSpec, Landing, Sway,
    };
    use tilewright_scene::{ResourceId, TextureRect};

    /// The numbers of [`every_field`].
    fn numbers() -> Vec<f64> {
        [
            // Still, births, life, from, height, out.
            &[400.0, 0.0, 7.5, 20.0, 900.0, 300.0, 700.0][..],
            &[3.0, 1.0, -2.0, 30.0, 5.0, -0.5, 1.5],
            // Aim, rise, pull, drag, sway, spin.
            &[
                1.0, 0.0, -1.0, 0.25, -3.0, 40.0, 9.0, 2.0, 0.5, 1.25, -1.0, 2.0,
            ],
            // Ground, shape, flags, size, color, shine.
            &[2.0, 0.5, 4.0, 3.0, 50.0, 5.0],
            &[2.0, 0.0, 7.0, 1.0, 2.0],
            &[1.0, 0.0, 10.0, 20.0, 30.0, 40.0],
            &[1.0, 0.5, 1.0],
        ]
        .concat()
    }

    fn every_field() -> EffectSpec {
        EffectSpec {
            still_millis: 400,
            emitters: vec![EmitterSpec {
                births: Births::PerSecond {
                    rate: 7.5,
                    after: 20,
                    lasts: Some(900),
                },
                life: [300, 700],
                from: EffectSource::Line([1.0, -2.0, 30.0]),
                height: 5.0,
                out: [-0.5, 1.5],
                aim: Some(Aim {
                    toward: [0.0, -1.0],
                    spread: 0.25,
                }),
                rise: [-3.0, 40.0],
                pull: 9.0,
                drag: 2.0,
                sway: Sway {
                    tiles: 0.5,
                    per_second: 1.25,
                },
                spin: [-1.0, 2.0],
                ground: Landing::Bounce(0.5),
                shape: EmitterShape::Art {
                    name: "leaf".into(),
                    frames: 3,
                    millis: Some(50),
                },
                size: vec![(0.0, 7.0), (1.0, 2.0)],
                color: vec![(0.0, [10, 20, 30, 40])],
                shine: vec![(0.5, 1.0)],
                lit: true,
                flat: false,
                carried: true,
            }],
        }
    }

    #[test]
    fn numbers_give_every_field_of_an_effect() {
        let whole = numbers();
        let effect = decode_effect(&whole, "leaf").unwrap();
        assert_eq!(effect, Effect::new(&every_field()).unwrap());
        for length in 0..whole.len() {
            let error = decode_effect(&whole[..length], "leaf").unwrap_err();
            // One number is an effect without emitters.
            let code = if length == 1 {
                "invalid-argument"
            } else {
                "invalid-world"
            };
            assert_eq!(error.code, code, "{length}");
        }
    }

    #[test]
    fn a_move_says_only_what_changes() {
        const NAN: f64 = f64::NAN;
        let all = [7.0, 1.5, 2.5, 3.0, 4.0, 5.0, 6.0, -1.0, 2.0, -3.0, 1.0];
        let few = [9.0, 0.5, 0.0, NAN, NAN, NAN, NAN, NAN, NAN, NAN, 0.0];
        let numbers = [all, few].concat();
        let moves: Vec<_> = decode_moves(&numbers).unwrap().collect();
        let whole = EffectMove {
            tile: [1.5, 2.5],
            height: Some(3.0),
            to: Some(EffectPoint {
                tile: [4.0, 5.0],
                height: 6.0,
            }),
            level: Some(-1),
            surface: Some(2),
            sub_layer: Some(-3),
            jump: true,
        };
        let little = EffectMove {
            tile: [0.5, 0.0],
            ..EffectMove::default()
        };
        assert_eq!(moves, [(7, whole), (9, little)]);
        assert!(decode_moves(&numbers[..21]).is_err());
        for (at, value) in [(0, -1.0), (0, NAN), (7, 0.5), (8, -1.0), (9, 1e300)] {
            let mut wrong = all;
            wrong[at] = value;
            assert_eq!(decode_moves(&wrong).err().unwrap().code, "invalid-world");
        }
    }

    #[test]
    fn a_broken_rule_names_its_field() {
        let refused = |at: usize, value: f64| {
            let mut numbers = numbers();
            numbers[at] = value;
            decode_effect(&numbers, "leaf").unwrap_err()
        };
        let error = refused(5, 10.0);
        assert_eq!(error.code, "invalid-argument");
        assert!(error.detail.starts_with("emitters[0].life: "));
        for (at, value) in [(1, 2.0), (3, 0.5), (3, f64::NAN), (7, 5.0), (31, 8.0)] {
            assert_eq!(refused(at, value).code, "invalid-world", "{at}");
        }
    }

    #[test]
    fn art_is_named_and_whole() {
        let textures = WebTextures::default();
        let digest = textures
            .insert(ResourceId(7), 1, 8, 4, &[9; 8 * 4 * 4])
            .unwrap();
        let frame = |id: u8, rect: [u8; 4]| {
            let mut frame = [0_u8; OBJECT_FRAME_BYTES];
            frame[0] = id;
            frame[8] = 1;
            for (at, value) in rect.into_iter().enumerate() {
                frame[16 + at * 4] = value;
            }
            frame[36..].copy_from_slice(&digest.0);
            frame
        };
        let frames = [frame(7, [0; 4]), frame(7, [4, 0, 4, 4]), frame(7, [0; 4])].concat();
        let art = decode_art("leaf\nstar", &[2, 1], &frames, &textures).unwrap();
        let right = TextureRect {
            x: 4,
            y: 0,
            width: 4,
            height: 4,
        };
        assert_eq!(art["leaf"].frames, [TextureRect::whole(8, 4), right]);
        assert_eq!(art["star"].frames, [TextureRect::whole(8, 4)]);
        let code = |counts: &[u32], frames: &[u8]| {
            decode_art("leaf\nstar", counts, frames, &textures)
                .unwrap_err()
                .code
        };
        assert_eq!(code(&[2, 2], &frames), "invalid-world");
        assert_eq!(code(&[2, 0], &frames), "invalid-world");
        assert_eq!(code(&[1, 1], &frames), "invalid-world");
        assert_eq!(code(&[1], &frame(8, [0; 4])), "unknown-texture");
        for outside in [[4, 0, 5, 4], [8, 0, 1, 1], [0, 1, 8, 4]] {
            let frames = [frame(7, [0; 4]), frame(7, outside)].concat();
            let error = decode_art("leaf", &[2], &frames, &textures).unwrap_err();
            assert_eq!(error.code, "invalid-argument");
            assert!(error.detail.starts_with("art leaf has a frame outside"));
        }
        assert!(decode_art("", &[], &[], &textures).unwrap().is_empty());
    }

    #[test]
    fn a_place_has_one_end_or_two() {
        let effect = Arc::new(decode_effect(&numbers(), "leaf").unwrap());
        let placed =
            |place: &[f64], times| decode_placed(effect.clone(), Arc::default(), place, times);
        let point = |x, y, height| EffectPoint {
            tile: [x, y],
            height,
        };
        let one = placed(&[1.5, 2.5, 3.0], [100.0, -1.0, 9.0]).unwrap();
        assert_eq!(one.place, EffectPlace::from(point(1.5, 2.5, 3.0)));
        assert_eq!((one.start_millis, one.end_millis, one.seed), (100, None, 9));
        let two = placed(&[1.5, 2.5, 3.0, 4.0, 5.0, 6.0], [0.0, 0.0, 0.0]).unwrap();
        assert_eq!(two.place.to, Some(point(4.0, 5.0, 6.0)));
        assert_eq!(two.end_millis, Some(0));
        for length in [0, 2, 4, 7] {
            let error = placed(&[0.0; 7][..length], [0.0; 3]).unwrap_err();
            assert_eq!(error.code, "invalid-world");
        }
        for times in [[0.5, -1.0, 0.0], [0.0, 0.5, 0.0], [0.0, -1.0, -1.0]] {
            let error = placed(&[0.0; 3], times).unwrap_err();
            assert_eq!(error.code, "invalid-argument");
        }
    }
}
