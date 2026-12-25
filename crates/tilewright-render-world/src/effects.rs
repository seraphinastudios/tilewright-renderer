// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Particle effects as data. Which particles an effect has at a moment, and
//! where they are, follows from its seed and the clock alone: nothing is
//! remembered from one frame to the next. See `docs/EFFECTS.md`.
//!
//! The arithmetic is `+`, `-`, `*`, `/`, square roots and whole numbers,
//! which every machine rounds alike. Sine, cosine and powers are not used.

use std::fmt;

/// Most emitters one effect may list.
pub const MAXIMUM_EFFECT_EMITTERS: usize = 8;

/// Most particles one emitter may have alive at once.
pub const MAXIMUM_EMITTER_PARTICLES: u32 = 4_096;

/// Most points `size`, `color` or `shine` may run through.
pub const MAXIMUM_EFFECT_POINTS: usize = 8;

/// Shortest and longest life of a particle, in milliseconds.
pub const EFFECT_LIFE_MILLIS: [u32; 2] = [16, 20_000];

/// Farthest from its middle an effect may start a particle, in tiles.
pub const MAXIMUM_EFFECT_RADIUS: f64 = 16.0;

/// Largest particle, in art pixels.
pub const MAXIMUM_PARTICLE_SIZE: f64 = 255.0;

/// Fastest a particle may move along the ground, in tiles a second.
pub const MAXIMUM_PARTICLE_SPEED: f64 = 64.0;

/// Highest start, fastest climb and strongest pull, in art pixels.
pub const MAXIMUM_PARTICLE_CLIMB: f64 = 4_096.0;

/// Strongest [`EmitterSpec::drag`].
pub const MAXIMUM_PARTICLE_DRAG: f64 = 64.0;

/// Fastest [`Sway`] and [`EmitterSpec::spin`], in turns a second.
pub const MAXIMUM_PARTICLE_TURNS: f64 = 16.0;

/// Most frames [`EmitterShape::Art`] may run through.
pub const MAXIMUM_PARTICLE_FRAMES: u16 = 1_024;

/// Entries in the tables of size, colour and shine.
const STEPS: usize = 64;

/// Weakest [`EmitterSpec::pull`] that is one. The squares of far weaker ones
/// would be too small for a number.
const LEAST_PULL: f64 = 1e-9;

/// How far ahead a streak looks to see where it is going, in milliseconds.
const AHEAD_MILLIS: u32 = 16;

/// Most steps towards the moment at which a particle reaches the ground, and
/// the length in seconds of a step that is the last. Weak drag needs a few, the
/// strongest about 20.
const LANDING_STEPS: u32 = 40;
const LAST_LANDING_STEP: f64 = 1e-7;

/// An effect as its file describes it, before it is checked.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectSpec {
    /// One to [`MAXIMUM_EFFECT_EMITTERS`], drawn in this order.
    pub emitters: Vec<EmitterSpec>,
    /// The moment to show when motion is turned off, in milliseconds after
    /// the start.
    pub still_millis: u32,
}

/// One source of particles that all behave alike.
///
/// Places are in tiles, heights and sizes in art pixels. A pair is the least
/// and the most, and each particle gets a value between them.
#[derive(Clone, Debug, PartialEq)]
pub struct EmitterSpec {
    pub births: Births,
    /// How long a particle lives, in milliseconds, within
    /// [`EFFECT_LIFE_MILLIS`].
    pub life: [u32; 2],
    pub from: EffectSource,
    /// How far above the effect's place particles start.
    pub height: f64,
    /// Speed along the ground, in tiles a second: away from the middle, or
    /// where `aim` says. Below 0 it is inwards.
    pub out: [f64; 2],
    pub aim: Option<Aim>,
    /// Speed upwards, in pixels a second.
    pub rise: [f64; 2],
    /// Falling, in pixels a second squared. Below a billionth it counts as 0.
    pub pull: f64,
    /// Slowing down: the way after `t` seconds is `speed * t / (1 + drag * t)`.
    pub drag: f64,
    pub sway: Sway,
    /// Turning around the middle, in turns a second.
    pub spin: [f64; 2],
    pub ground: Landing,
    pub shape: EmitterShape,
    /// How large a particle is over its life, as points of (part of its
    /// life, pixels across).
    pub size: Vec<(f64, f64)>,
    /// Red, green, blue and opacity over its life.
    pub color: Vec<(f64, [u8; 4])>,
    /// Over its life, 1 adds light and 0 covers what is behind.
    pub shine: Vec<(f64, f64)>,
    /// Takes the light of the world, as smoke does, instead of shining by
    /// itself.
    pub lit: bool,
    /// Lies on the ground.
    pub flat: bool,
    /// Moves along the ground with what the effect hangs on, instead of
    /// staying where it was born. It keeps the height of its birth, or its
    /// landing would move too; only when it can never come down, with no
    /// `pull` and no `rise` below 0, does it go up and down along with that.
    pub carried: bool,
}

impl EmitterSpec {
    /// An emitter of soft, resting, white spots that only cover, for setting
    /// the rest with struct update syntax.
    #[must_use]
    pub fn new(births: Births, life: [u32; 2], size: f64) -> Self {
        Self {
            births,
            life,
            from: EffectSource::Point,
            height: 0.0,
            out: [0.0; 2],
            aim: None,
            rise: [0.0; 2],
            pull: 0.0,
            drag: 0.0,
            sway: Sway::default(),
            spin: [0.0; 2],
            ground: Landing::End,
            shape: EmitterShape::Spot,
            size: vec![(0.0, size)],
            color: vec![(0.0, [255; 4])],
            shine: vec![(0.0, 0.0)],
            lit: false,
            flat: false,
            carried: false,
        }
    }
}

/// When particles are born. Times are milliseconds after the effect starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Births {
    /// Evenly, the first one at `after`.
    PerSecond {
        /// In steps of a thousandth.
        rate: f64,
        after: u32,
        /// For how long; `None` never stops.
        lasts: Option<u32>,
    },
    /// All at once.
    Burst { count: u32, after: u32 },
}

/// Where particles start, around the effect's place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectSource {
    Point,
    /// Anywhere within this many tiles.
    Disc(f64),
    /// At exactly this many tiles.
    Ring(f64),
    /// On the line from the effect's place to this far away: two tile
    /// coordinates and a height in pixels.
    Line([f64; 3]),
    /// On the line between the two points of an [`EffectPlace`], such as the
    /// ends of a blade, as it is when the particle is born.
    Between,
}

/// Sends particles one way instead of all around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    /// The direction in tiles; its length does not matter.
    pub toward: [f64; 2],
    /// How far they spread, as a part of a full turn: 0 is a straight line.
    pub spread: f64,
}

/// Wandering to and fro.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sway {
    /// How far to each side.
    pub tiles: f64,
    pub per_second: f64,
}

/// What a particle does where it reaches the ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Landing {
    /// It is gone.
    #[default]
    End,
    /// It lies there for the rest of its life.
    Stay,
    /// It jumps up once, with this part of its speed, and then stays.
    Bounce(f64),
}

/// What the particles of an emitter look like.
#[derive(Clone, Debug, PartialEq)]
pub enum EmitterShape {
    /// Round and soft.
    Spot,
    /// A soft ring.
    Ring,
    /// Drawn out along its way. `size` is its length, and `long` how many
    /// times longer than wide it is, 1 to 64.
    Streak { long: f64 },
    /// A small star, turned at random.
    Flake,
    /// Frames of a sprite sheet: once through over the life, or a new one
    /// every `millis`, over and over.
    Art {
        /// The picture's name, of a to z, 0 to 9 and _. Only the consumer
        /// knows which picture that is.
        name: String,
        frames: u16,
        millis: Option<u32>,
    },
}

/// What is wrong with an [`EffectSpec`], and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectError {
    /// The emitter, counted from 0, or `None` for the effect itself.
    pub emitter: Option<usize>,
    /// The field as the file names it.
    pub field: &'static str,
    pub problem: EffectProblem,
}

/// How a field of an [`EffectSpec`] breaks its rule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectProblem {
    /// Not a number from `least` to `most`.
    OutOfRange { least: f64, most: f64 },
    /// The least is more than the most.
    Reversed,
    /// The points do not each come later than the one before.
    OutOfOrder,
    /// Not from 1 to `most` entries.
    Count { most: usize },
    /// The coordinates do not say where to.
    NoDirection,
    /// Not a name of a to z, 0 to 9 and _.
    Name,
    /// More than [`MAXIMUM_EMITTER_PARTICLES`] would be alive at once.
    TooManyAlive { alive: u64 },
}

impl fmt::Display for EffectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(emitter) = self.emitter {
            write!(formatter, "emitters[{emitter}].")?;
        }
        write!(formatter, "{}: ", self.field)?;
        match self.problem {
            EffectProblem::OutOfRange { least, most } => {
                write!(formatter, "must be from {least} to {most}")
            }
            EffectProblem::Reversed => formatter.write_str("the least is more than the most"),
            EffectProblem::OutOfOrder => {
                formatter.write_str("each point must come later than the one before")
            }
            EffectProblem::Count { most } => write!(formatter, "must have 1 to {most} entries"),
            EffectProblem::NoDirection => formatter.write_str("must point somewhere"),
            EffectProblem::Name => formatter.write_str("must be a name of a to z, 0 to 9 and _"),
            EffectProblem::TooManyAlive { alive } => write!(
                formatter,
                "{alive} particles would be alive at once, more than \
                 {MAXIMUM_EMITTER_PARTICLES}"
            ),
        }
    }
}

impl std::error::Error for EffectError {}

/// A checked effect, ready to be worked out at any moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    emitters: Vec<Emitter>,
    still_millis: u32,
}

/// When an effect is looked at, and which of its many forms it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectMoment {
    pub clock_millis: u64,
    /// The clock at which the effect starts. Before it there is nothing.
    pub start_millis: u64,
    /// The clock from which nothing more is born; what is there lives out.
    pub end_millis: Option<u64>,
    /// Two effects with the same seed look alike.
    pub seed: u64,
    /// The part of the particles to show, 0 to 1. Those shown with less are
    /// also shown with more, and in the same places. Above 0, the first of a
    /// burst always shows.
    pub amount: f64,
}

/// A point over the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectPoint {
    /// In plane tile coordinates.
    pub tile: [f64; 2],
    /// In art pixels above the ground, never below 0 for a particle.
    pub height: f64,
}

/// Where an effect is at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectPlace {
    pub at: EffectPoint,
    /// The other end of [`EffectSource::Between`], as for a blade. Without
    /// one, those particles start at the one point.
    pub to: Option<EffectPoint>,
}

impl From<EffectPoint> for EffectPlace {
    fn from(at: EffectPoint) -> Self {
        Self { at, to: None }
    }
}

/// One particle at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectParticle<'a> {
    /// Its emitter's place in the effect's list.
    pub emitter: usize,
    pub place: EffectPoint,
    /// Pixels across; for a streak, its length.
    pub size: f32,
    /// Red, green, blue and opacity.
    pub color: [u8; 4],
    /// 255 adds light, 0 covers what is behind.
    pub shine: u8,
    pub look: ParticleLook<'a>,
    /// See [`EmitterSpec::lit`].
    pub lit: bool,
    /// See [`EmitterSpec::flat`].
    pub flat: bool,
    /// See [`EmitterSpec::carried`].
    pub(crate) carried: bool,
    /// The clock of its birth.
    pub(crate) birth_millis: u64,
    /// The height it comes from, for its whole life: that of its birth, or
    /// where that has gone with the effect. One that first goes up counts from
    /// its emitter, without the line it starts on, and one that never comes
    /// down from below everything.
    pub(crate) born: f64,
}

/// An [`EmitterShape`] for one particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ParticleLook<'a> {
    Spot,
    Ring,
    Streak {
        long: f64,
        /// Where it is going: its place a moment later, or the same place
        /// when it rests.
        toward: EffectPoint,
    },
    Flake {
        /// Part of a full turn, from 0 to below 1.
        turn: f64,
    },
    Art {
        /// The emitter's picture.
        name: &'a str,
        frame: u16,
    },
}

/// A checked emitter, with its tables.
#[derive(Clone, Debug, PartialEq)]
struct Emitter {
    /// `size`, `color` and `shine` are used up into the tables.
    spec: EmitterSpec,
    births: Pace,
    /// The unit vector of `aim`.
    aim: Option<([f64; 2], f64)>,
    table: Vec<Step>,
}

/// Size, red, green, blue, opacity and shine at one part of a life.
type Step = [f64; 6];

/// [`Births`] in whole numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pace {
    Burst {
        count: u32,
        after: u32,
    },
    Rate {
        /// Births in [`Pace::CYCLE`] milliseconds.
        rate: u64,
        after: u32,
        lasts: Option<u32>,
    },
}

/// A birth: its number, and its time after the emitter starts.
#[derive(Clone, Copy)]
struct Birth {
    index: u64,
    millis: u64,
}

/// See [`Effect::reach`].
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reach {
    /// Along the ground from the effect's place, or from either end of it.
    pub tiles: f64,
    /// Upwards from there, in pixels.
    pub up: f64,
    /// The largest particle, in pixels across.
    pub size: f64,
}

impl Effect {
    /// Checks an effect and works out its tables.
    ///
    /// # Errors
    /// Returns the first rule the effect breaks, with the emitter and field.
    pub fn new(spec: &EffectSpec) -> Result<Self, EffectError> {
        let count = spec.emitters.len();
        if !(1..=MAXIMUM_EFFECT_EMITTERS).contains(&count) {
            return Err(EffectError {
                emitter: None,
                field: "emitters",
                problem: EffectProblem::Count {
                    most: MAXIMUM_EFFECT_EMITTERS,
                },
            });
        }
        let emitters = spec
            .emitters
            .iter()
            .enumerate()
            .map(|(index, emitter)| {
                Emitter::new(emitter).map_err(|(field, problem)| EffectError {
                    emitter: Some(index),
                    field,
                    problem,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            emitters,
            still_millis: spec.still_millis,
        })
    }

    /// See [`EffectSpec::still_millis`].
    #[must_use]
    pub const fn still_millis(&self) -> u32 {
        self.still_millis
    }

    /// How long after its start the last particle is surely gone, or `None`
    /// for an effect that goes on until it is told to end.
    #[must_use]
    pub fn length_millis(&self) -> Option<u64> {
        self.emitters
            .iter()
            .map(|emitter| {
                let born = match emitter.births {
                    Pace::Burst { after, .. } => u64::from(after),
                    Pace::Rate { after, lasts, .. } => u64::from(after) + u64::from(lasts?),
                };
                Some(born + u64::from(emitter.spec.life[1]))
            })
            .try_fold(0, |longest, length| Some(longest.max(length?)))
    }

    /// The longest any particle of it lives, in milliseconds: how long it
    /// takes to be gone once it is told to end.
    #[must_use]
    pub fn longest_life_millis(&self) -> u32 {
        self.emitters
            .iter()
            .map(|emitter| emitter.spec.life[1])
            .max()
            .unwrap_or(0)
    }

    /// How long after its start its first particle is born.
    pub(crate) fn first_birth_millis(&self) -> u32 {
        self.emitters
            .iter()
            .map(|emitter| match emitter.births {
                Pace::Burst { after, .. } | Pace::Rate { after, .. } => after,
            })
            .min()
            .unwrap_or(0)
    }

    /// The pictures its emitters show, with how many frames each needs.
    pub(crate) fn art(&self) -> impl Iterator<Item = (&str, u16)> {
        let shapes = self.emitters.iter().map(|emitter| &emitter.spec.shape);
        shapes.filter_map(|shape| match shape {
            EmitterShape::Art { name, frames, .. } => Some((name.as_str(), *frames)),
            _ => None,
        })
    }

    /// The farthest any of its particles can come, whatever chance gives.
    pub(crate) fn reach(&self) -> Reach {
        let mut reach = Reach::default();
        for Emitter { spec, table, .. } in &self.emitters {
            let far = |[least, most]: [f64; 2]| least.abs().max(most.abs());
            let ([x, y], up) = match spec.from {
                EffectSource::Point | EffectSource::Between => ([0.0; 2], 0.0),
                EffectSource::Disc(radius) | EffectSource::Ring(radius) => ([radius, 0.0], 0.0),
                EffectSource::Line([x, y, up]) => ([x, y], up),
            };
            let way = slowed(f64::from(spec.life[1]) / 1_000.0, spec.drag);
            let sway = spec.sway.tiles * std::f64::consts::SQRT_2;
            let tiles = (x * x + y * y).sqrt() + far(spec.out) * way + sway;
            // What falls gains no height by bouncing, but what is thrown down
            // may.
            let back = match spec.ground {
                Landing::Bounce(part) => part * -spec.rise[0],
                Landing::End | Landing::Stay => 0.0,
            };
            let up = spec.height + up.max(0.0) + spec.rise[1].max(back).max(0.0) * way;
            let size = table.iter().map(|step| step[0]).fold(0.0, f64::max);
            reach = Reach {
                tiles: reach.tiles.max(tiles),
                up: reach.up.max(up),
                size: reach.size.max(size),
            };
        }
        reach
    }

    /// A bound for the particles it has at any moment, all emitters taken
    /// together: never fewer than [`Self::particles`] gives.
    #[must_use]
    pub fn most_particles(&self) -> u32 {
        self.emitters
            .iter()
            .map(|emitter| emitter.births.most_alive(emitter.spec.life[1]))
            .map(|alive| u32::try_from(alive).unwrap_or(u32::MAX))
            .fold(0, u32::saturating_add)
    }

    /// Gives `each` every particle that shows at a moment: emitter after
    /// emitter, and in each the oldest first.
    ///
    /// `place` says where the effect is, or was, at a clock from the start
    /// up to now: an [`EffectPoint`], or an [`EffectPlace`] with two. It must
    /// give the same finite answer for the same clock whenever it is asked,
    /// or particles jump.
    pub fn particles<'a, P: Into<EffectPlace>>(
        &'a self,
        moment: &EffectMoment,
        place: impl Fn(u64) -> P,
        mut each: impl FnMut(EffectParticle<'a>),
    ) {
        let Some(age) = moment.clock_millis.checked_sub(moment.start_millis) else {
            return;
        };
        let end = moment
            .end_millis
            .map(|end| end.saturating_sub(moment.start_millis));
        let place = |clock| -> EffectPlace { place(clock).into() };
        let now = place(moment.clock_millis).at;
        for (number, emitter) in self.emitters.iter().enumerate() {
            let seed = mixed(
                moment
                    .seed
                    .wrapping_add(GOLDEN.wrapping_mul(number as u64 + 1)),
            );
            let spec = &emitter.spec;
            for birth in emitter.births.alive(age, end, spec.life[1]) {
                let luck = Luck::new(seed, birth.index);
                let life = spec.life[0] + luck.whole(LIFE, spec.life[1] - spec.life[0]);
                // At most the longest life, so it fits.
                let old = u32::try_from(age - birth.millis).unwrap_or(u32::MAX);
                // An amount that is not a number shows nothing.
                let shows = luck.part(AMOUNT) < moment.amount
                    || (moment.amount > 0.0 && emitter.births.keeps(birth));
                if old >= life || !shows {
                    continue;
                }
                let (size, color, shine) = emitter.step(old, life);
                if size <= 0.0 || color[3] == 0 {
                    continue;
                }
                let mut from = emitter.born(&luck, place(moment.start_millis + birth.millis));
                if spec.carried {
                    from.follow(now, emitter.never_lands());
                }
                let Some((at, rests)) = emitter.place(&luck, &from, old, life, false) else {
                    continue;
                };
                each(EffectParticle {
                    emitter: number,
                    place: at,
                    size,
                    color,
                    shine,
                    look: emitter.look(&luck, &from, (at, rests), old, life),
                    lit: spec.lit,
                    flat: spec.flat,
                    carried: spec.carried,
                    birth_millis: moment.start_millis + birth.millis,
                    born: if emitter.never_lands() {
                        f64::NEG_INFINITY
                    } else if luck.between(RISE, spec.rise) > 0.0 {
                        from.middle.height + spec.height
                    } else {
                        (from.middle.height + from.height).max(0.0)
                    },
                });
            }
        }
    }
}

impl Pace {
    /// A rate is births in a million milliseconds, so that a thousandth of a
    /// birth a second is a whole number. After each million the pattern
    /// starts again, which keeps every product small however late it is.
    const CYCLE: u64 = 1_000_000;

    fn most_alive(self, life: u32) -> u64 {
        match self {
            Self::Burst { count, .. } => u64::from(count),
            Self::Rate { rate, lasts, .. } => {
                let time = u64::from(lasts.map_or(life, |lasts| lasts.min(life)));
                (time * rate).div_ceil(Self::CYCLE)
            }
        }
    }

    /// Whether a particle shows with any amount above 0: the first of a burst,
    /// so that something is seen of a hit.
    const fn keeps(self, birth: Birth) -> bool {
        matches!(self, Self::Burst { .. }) && birth.index == 0
    }

    /// The births from which a particle may still be there, oldest first.
    /// `age` and `end` count from the start of the effect, and nothing is
    /// born from `end` on.
    fn alive(self, age: u64, end: Option<u64>, life: u32) -> impl Iterator<Item = Birth> {
        let (Self::Burst { after, .. } | Self::Rate { after, .. }) = self;
        let after = u64::from(after);
        // Births happen from `oldest` to before `until`, both after `after`.
        let mut until = age
            .saturating_add(1)
            .min(end.unwrap_or(u64::MAX))
            .saturating_sub(after);
        let oldest = age
            .saturating_add(1)
            .saturating_sub(after + u64::from(life));
        let (first, last) = match self {
            Self::Burst { count, .. } => {
                let born = until > 0 && oldest == 0;
                (0, if born { u64::from(count) } else { 0 })
            }
            Self::Rate { rate, lasts, .. } => {
                until = until.min(lasts.map_or(u64::MAX, u64::from));
                let first = Self::born_before(oldest, rate);
                (first, Self::born_before(until, rate).max(first))
            }
        };
        (first..last).map(move |index| {
            let millis = match self {
                Self::Burst { .. } => 0,
                Self::Rate { rate, .. } => {
                    index / rate * Self::CYCLE + (index % rate * Self::CYCLE).div_ceil(rate)
                }
            };
            Birth {
                index,
                millis: after + millis,
            }
        })
    }

    /// How many are born in the first `millis` milliseconds. A birth is at
    /// the first whole millisecond that is not too early.
    fn born_before(millis: u64, rate: u64) -> u64 {
        let Some(last) = millis.checked_sub(1) else {
            return 0;
        };
        (last / Self::CYCLE)
            .saturating_mul(rate)
            .saturating_add(last % Self::CYCLE * rate / Self::CYCLE + 1)
    }
}

type Checked<T> = Result<T, (&'static str, EffectProblem)>;

/// Refuses anything that is not a number in the range.
fn within(field: &'static str, value: f64, least: f64, most: f64) -> Checked<()> {
    if (least..=most).contains(&value) {
        Ok(())
    } else {
        Err((field, EffectProblem::OutOfRange { least, most }))
    }
}

fn span(field: &'static str, [low, high]: [f64; 2], least: f64, most: f64) -> Checked<()> {
    within(field, low, least, most)?;
    within(field, high, least, most)?;
    if low > high {
        return Err((field, EffectProblem::Reversed));
    }
    Ok(())
}

/// Checks the times of a list of points.
fn points<T>(field: &'static str, points: &[(f64, T)]) -> Checked<()> {
    if !(1..=MAXIMUM_EFFECT_POINTS).contains(&points.len()) {
        return Err((
            field,
            EffectProblem::Count {
                most: MAXIMUM_EFFECT_POINTS,
            },
        ));
    }
    for (time, _) in points {
        within(field, *time, 0.0, 1.0)?;
    }
    if points.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
        return Err((field, EffectProblem::OutOfOrder));
    }
    Ok(())
}

/// The value at a part of the life: straight from point to point, and level
/// before the first and after the last.
fn along<T, const N: usize>(
    points: &[(f64, T)],
    at: f64,
    value: impl Fn(&T) -> [f64; N],
) -> [f64; N] {
    let next = points.partition_point(|point| point.0 < at);
    if next == 0 || next == points.len() {
        return value(&points[next.saturating_sub(1)].1);
    }
    let (before, after) = (&points[next - 1], &points[next]);
    let (from, to) = (value(&before.1), value(&after.1));
    let way = (at - before.0) / (after.0 - before.0);
    std::array::from_fn(|index| between([from[index], to[index]], way))
}

impl Emitter {
    fn new(spec: &EmitterSpec) -> Checked<Self> {
        let [shortest, longest] = EFFECT_LIFE_MILLIS.map(f64::from);
        span("life", spec.life.map(f64::from), shortest, longest)?;
        let births = Self::pace(spec)?;
        let climb = MAXIMUM_PARTICLE_CLIMB;
        let radius = MAXIMUM_EFFECT_RADIUS;
        match spec.from {
            EffectSource::Point | EffectSource::Between => {}
            EffectSource::Disc(value) | EffectSource::Ring(value) => {
                within("from", value, 0.0, radius)?;
            }
            EffectSource::Line([x, y, height]) => {
                within("from", x, -radius, radius)?;
                within("from", y, -radius, radius)?;
                within("from", height, -climb, climb)?;
            }
        }
        within("height", spec.height, 0.0, climb)?;
        let speed = MAXIMUM_PARTICLE_SPEED;
        span("out", spec.out, -speed, speed)?;
        let aim = match spec.aim {
            None => None,
            Some(Aim {
                toward: [x, y],
                spread,
            }) => {
                within("aim", spread, 0.0, 1.0)?;
                // Made small or large enough to be squared.
                let longest = x.abs().max(y.abs());
                if !(x.is_finite() && y.is_finite() && longest > 0.0) {
                    return Err(("aim", EffectProblem::NoDirection));
                }
                let (x, y) = (x / longest, y / longest);
                let length = (x * x + y * y).sqrt();
                Some(([x / length, y / length], spread))
            }
        };
        span("rise", spec.rise, -climb, climb)?;
        within("pull", spec.pull, 0.0, climb)?;
        within("drag", spec.drag, 0.0, MAXIMUM_PARTICLE_DRAG)?;
        let turns = MAXIMUM_PARTICLE_TURNS;
        within("sway", spec.sway.tiles, 0.0, radius)?;
        within("sway", spec.sway.per_second, 0.0, turns)?;
        span("spin", spec.spin, -turns, turns)?;
        if let Landing::Bounce(part) = spec.ground {
            within("ground", part, 0.0, 1.0)?;
        }
        match &spec.shape {
            EmitterShape::Streak { long } => within("shape", *long, 1.0, 64.0)?,
            EmitterShape::Art {
                name,
                frames,
                millis,
            } => {
                let fits = |byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_');
                if name.is_empty() || !name.bytes().all(fits) {
                    return Err(("shape", EffectProblem::Name));
                }
                let most = f64::from(MAXIMUM_PARTICLE_FRAMES);
                within("shape", f64::from(*frames), 1.0, most)?;
                if let Some(millis) = millis {
                    within("shape", f64::from(*millis), 1.0, f64::from(u32::MAX))?;
                }
            }
            EmitterShape::Spot | EmitterShape::Ring | EmitterShape::Flake => {}
        }
        points("size", &spec.size)?;
        for (_, size) in &spec.size {
            within("size", *size, 0.0, MAXIMUM_PARTICLE_SIZE)?;
        }
        points("color", &spec.color)?;
        points("shine", &spec.shine)?;
        for (_, shine) in &spec.shine {
            within("shine", *shine, 0.0, 1.0)?;
        }
        Ok(Self {
            births,
            aim,
            table: (0..STEPS).map(|step| entry(spec, step)).collect(),
            spec: EmitterSpec {
                size: Vec::new(),
                color: Vec::new(),
                shine: Vec::new(),
                pull: if spec.pull < LEAST_PULL {
                    0.0
                } else {
                    spec.pull
                },
                ..spec.clone()
            },
        })
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn pace(spec: &EmitterSpec) -> Checked<Pace> {
        let most = f64::from(MAXIMUM_EMITTER_PARTICLES);
        let pace = match spec.births {
            Births::Burst { count, after } => {
                within("births", f64::from(count), 1.0, most)?;
                Pace::Burst { count, after }
            }
            Births::PerSecond { rate, after, lasts } => {
                let fastest = most * 1_000.0 / f64::from(EFFECT_LIFE_MILLIS[0]);
                within("births", rate, 0.001, fastest)?;
                if let Some(lasts) = lasts {
                    within("births", f64::from(lasts), 1.0, f64::from(u32::MAX))?;
                }
                Pace::Rate {
                    rate: (rate * 1_000.0 + 0.5).floor() as u64,
                    after,
                    lasts,
                }
            }
        };
        let alive = pace.most_alive(spec.life[1]);
        if alive > u64::from(MAXIMUM_EMITTER_PARTICLES) {
            return Err(("births", EffectProblem::TooManyAlive { alive }));
        }
        Ok(pace)
    }

    /// Whether its particles can only stay level or climb.
    fn never_lands(&self) -> bool {
        self.spec.pull == 0.0 && self.spec.rise[0] >= 0.0
    }

    /// Size, colour and shine at an age below the life.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn step(&self, old: u32, life: u32) -> (f32, [u8; 4], u8) {
        let at = f64::from(old * (STEPS as u32 - 1)) / f64::from(life);
        let before = at.floor();
        // Below the last entry, as `old` is below `life`.
        let entry = before as usize;
        let (from, to) = (self.table[entry], self.table[entry + 1]);
        let value = |index: usize| between([from[index], to[index]], at - before);
        let byte = |index| (value(index) + 0.5).floor() as u8;
        (value(0) as f32, [1, 2, 3, 4].map(byte), byte(5))
    }

    /// Where a particle starts, for an effect that is at `place` then.
    fn born(&self, luck: &Luck, place: EffectPlace) -> Start {
        let mut offset = [0.0; 2];
        let mut height = self.spec.height;
        let mut line = |[x, y, up]: [f64; 3]| {
            let part = luck.part(DISTANCE);
            offset = [x * part, y * part];
            height += up * part;
        };
        match (self.spec.from, place.to) {
            (EffectSource::Point, _) | (EffectSource::Between, None) => {}
            (EffectSource::Disc(radius), _) => {
                let radius = radius * luck.part(DISTANCE).sqrt();
                offset = circle(luck.part(DIRECTION)).map(|axis| axis * radius);
            }
            (EffectSource::Ring(radius), _) => {
                offset = circle(luck.part(DIRECTION)).map(|axis| axis * radius);
            }
            (EffectSource::Line(to), _) => line(to),
            (EffectSource::Between, Some(to)) => line([
                to.tile[0] - place.at.tile[0],
                to.tile[1] - place.at.tile[1],
                to.height - place.at.height,
            ]),
        }
        Start {
            middle: place.at,
            offset,
            height,
        }
    }

    /// Where a particle is, and whether it lies still, or `None` when it ended on the ground, unless it
    /// `stays` there.
    fn place(
        &self,
        luck: &Luck,
        from: &Start,
        old: u32,
        life: u32,
        stays: bool,
    ) -> Option<(EffectPoint, bool)> {
        let spec = &self.spec;
        let start = (from.middle.height + from.height).max(0.0);
        let climb = Climb {
            rise: luck.between(RISE, spec.rise),
            pull: spec.pull,
            drag: spec.drag,
        };
        let (time, whole) = (f64::from(old) / 1_000.0, f64::from(life) / 1_000.0);
        let (time, height, rests) = climb.landed(start, time, whole, spec.ground, stays)?;

        let way = match self.aim {
            None => circle(luck.part(DIRECTION)),
            Some((toward, spread)) => {
                turned(toward, circle((luck.part(DIRECTION) - 0.5) * spread + 1.0))
            }
        };
        let far = luck.between(OUT, spec.out) * slowed(time, spec.drag);
        let mut offset = [from.offset[0] + way[0] * far, from.offset[1] + way[1] * far];
        let spin = luck.between(SPIN, spec.spin);
        if spin != 0.0 {
            offset = turned(offset, circle(spin * time));
        }
        if spec.sway.tiles != 0.0 {
            // It starts where it was born and has its full swing after a
            // third of a second. The two axes keep different times.
            let swing = (time * 3.0).min(1.0) * spec.sway.tiles;
            let phase = time * spec.sway.per_second;
            offset[0] += wave(phase + luck.part(SWAY_X)) * swing;
            offset[1] += wave(phase * 0.77 + luck.part(SWAY_Y)) * swing;
        }
        let on_ground = [
            from.middle.tile[0] + offset[0],
            from.middle.tile[1] + offset[1],
        ];
        Some((
            EffectPoint {
                tile: on_ground,
                height,
            },
            rests,
        ))
    }

    fn look(
        &self,
        luck: &Luck,
        from: &Start,
        (at, rests): (EffectPoint, bool),
        old: u32,
        life: u32,
    ) -> ParticleLook<'_> {
        match &self.spec.shape {
            EmitterShape::Spot => ParticleLook::Spot,
            EmitterShape::Ring => ParticleLook::Ring,
            EmitterShape::Streak { long } => ParticleLook::Streak {
                long: *long,
                toward: if rests {
                    at
                } else {
                    self.place(luck, from, old + AHEAD_MILLIS, life, true)
                        .map_or(at, |(ahead, _)| ahead)
                },
            },
            EmitterShape::Flake => ParticleLook::Flake {
                turn: luck.part(TURN),
            },
            EmitterShape::Art {
                name,
                frames,
                millis,
            } => {
                let count = u32::from(*frames);
                let frame = match millis {
                    // Below the count, as `old` is below `life`.
                    None => old * count / life,
                    Some(millis) => old / millis % count,
                };
                ParticleLook::Art {
                    name,
                    frame: u16::try_from(frame).unwrap_or(0),
                }
            }
        }
    }
}

/// Where a particle was born.
struct Start {
    /// The effect's place, around which it turns.
    middle: EffectPoint,
    /// From there along the ground, in tiles.
    offset: [f64; 2],
    /// Above there, in pixels.
    height: f64,
}

impl Start {
    /// Moves it along with an effect that is now at `now`.
    fn follow(&mut self, now: EffectPoint, up_and_down: bool) {
        self.middle.tile = now.tile;
        if up_and_down {
            self.middle.height = now.height;
        }
    }
}

/// One entry of an emitter's table.
#[allow(clippy::cast_precision_loss)]
fn entry(spec: &EmitterSpec, step: usize) -> Step {
    let at = step as f64 / (STEPS - 1) as f64;
    let [size] = along(&spec.size, at, |size| [*size]);
    let [red, green, blue, opacity] = along(&spec.color, at, |color| color.map(f64::from));
    let [shine] = along(&spec.shine, at, |shine| [*shine]);
    [size, red, green, blue, opacity, shine * 255.0]
}

/// Movement up and down. Its speed only ever falls, so a particle that
/// starts on or above the ground comes down through it once at most.
#[derive(Clone, Copy, Debug)]
struct Climb {
    rise: f64,
    pull: f64,
    drag: f64,
}

impl Climb {
    /// How far above its start it is. The pull ends in an even fall.
    fn height(self, time: f64) -> f64 {
        self.rise * slowed(time, self.drag)
            - 0.5 * self.pull * time * time / (1.0 + 0.5 * self.drag * time)
    }

    /// How fast it goes down.
    fn falls(self, time: f64) -> f64 {
        let (risen, fallen) = (1.0 + self.drag * time, 1.0 + 0.5 * self.drag * time);
        self.pull * (time + 0.25 * self.drag * time * time) / (fallen * fallen)
            - self.rise / (risen * risen)
    }

    /// The moment it reaches the ground, for one that is below it at `time`.
    /// One that comes down within its `whole` life gets the same answer
    /// whenever it is asked, so what lies on the ground lies still. A streak
    /// also looks a little past the end of its life.
    fn landing(self, start: f64, time: f64, whole: f64) -> f64 {
        let Self { rise, pull, drag } = self;
        if start == 0.0 {
            // Back where it started: a quadratic, also with drag.
            let even = pull - drag * rise;
            let root = (even * even + 8.0 * pull * drag * rise).sqrt();
            return if rise <= 0.0 {
                0.0
            } else if even >= 0.0 {
                4.0 * rise / (even + root)
            } else {
                (root - even) / (2.0 * pull * drag)
            };
        }
        let root = (rise * rise + 2.0 * pull * start).sqrt();
        // Written so that nothing is lost by taking near numbers apart.
        let free = if rise > 0.0 {
            (rise + root) / pull
        } else {
            2.0 * start / (root - rise)
        };
        if drag == 0.0 {
            return free;
        }
        // With drag the height times both of its divisors is a cubic, which is
        // above 0 before the landing and below 0 after it. Newton's steps
        // lead there, and halving helps out where one would leave the span.
        let one = rise + 1.5 * drag * start;
        let two = 0.5 * (drag * (drag * start + rise) - pull);
        let three = -0.5 * pull * drag;
        let lands = start + self.height(whole) < 0.0;
        let (mut above, mut below) = (0.0, if lands { whole } else { time });
        let mut at = free.min(below);
        for _ in 0..LANDING_STEPS {
            let value = start + at * (one + at * (two + at * three));
            if value >= 0.0 {
                above = at;
            } else {
                below = at;
            }
            let slope = one + at * (2.0 * two + at * 3.0 * three);
            let mut next = at - value / slope;
            // Also when it is not a number.
            if !(above..=below).contains(&next) {
                next = (above + below) * 0.5;
            }
            let step = (next - at).abs();
            at = next;
            if step < LAST_LANDING_STEP {
                break;
            }
        }
        at
    }

    /// How long it has been moving along the ground, its height, and whether
    /// it lies still, or `None` when it is gone.
    fn landed(
        self,
        start: f64,
        time: f64,
        whole: f64,
        ground: Landing,
        stays: bool,
    ) -> Option<(f64, f64, bool)> {
        let height = start + self.height(time);
        if height >= 0.0 {
            return Some((time, height, false));
        }
        let part = match ground {
            Landing::End if !stays => return None,
            Landing::End | Landing::Stay => 0.0,
            Landing::Bounce(part) => part,
        };
        // Not after `time`, however it was rounded.
        let first = self.landing(start, time, whole).min(time);
        if part == 0.0 {
            return Some((first, 0.0, true));
        }
        let again = Self {
            rise: self.falls(first).max(0.0) * part,
            ..self
        };
        let height = again.height(time - first);
        if height >= 0.0 {
            return Some((time, height, false));
        }
        let second = again.landing(0.0, time - first, whole - first);
        Some((first + second, 0.0, true))
    }
}

/// The seconds a movement counts for when it slows down.
fn slowed(time: f64, drag: f64) -> f64 {
    time / (1.0 + drag * time)
}

fn between([least, most]: [f64; 2], part: f64) -> f64 {
    least + (most - least) * part
}

/// To and fro between -1 and 1 once for each whole number: two parabolas.
fn wave(at: f64) -> f64 {
    let way = 1.0 - 2.0 * (at - at.floor());
    4.0 * way * (1.0 - way.abs())
}

/// The unit vector after a part of a full turn. The parabolas are bent to
/// within a thousandth of a sine, so directions spread evenly.
pub(crate) fn circle(turn: f64) -> [f64; 2] {
    let sine = |at: f64| {
        let wave = wave(at);
        wave + 0.225 * (wave * wave.abs() - wave)
    };
    let (x, y) = (sine(turn + 0.25), sine(turn));
    let length = (x * x + y * y).sqrt();
    [x / length, y / length]
}

/// A vector turned by the angle of a unit vector.
fn turned([x, y]: [f64; 2], [along, across]: [f64; 2]) -> [f64; 2] {
    [x * along - y * across, x * across + y * along]
}

const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

/// The `SplitMix64` finaliser.
fn mixed(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

/// What chance gives one particle: twelve numbers of 16 bits each.
struct Luck([u64; 3]);

// Which number decides what.
const LIFE: usize = 0;
const DIRECTION: usize = 1;
const DISTANCE: usize = 2;
const OUT: usize = 3;
const RISE: usize = 4;
const SWAY_X: usize = 5;
const SWAY_Y: usize = 6;
const AMOUNT: usize = 7;
const SPIN: usize = 8;
const TURN: usize = 9;

impl Luck {
    fn new(seed: u64, index: u64) -> Self {
        let first = index.wrapping_mul(3);
        Self([1, 2, 3].map(|number| {
            mixed(seed.wrapping_add(GOLDEN.wrapping_mul(first.wrapping_add(number))))
        }))
    }

    fn bits(&self, which: usize) -> u32 {
        let bytes = self.0[which / 4].to_le_bytes();
        let at = which % 4 * 2;
        u32::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
    }

    /// From 0 to below 1.
    fn part(&self, which: usize) -> f64 {
        f64::from(self.bits(which)) / 65_536.0
    }

    fn between(&self, which: usize, range: [f64; 2]) -> f64 {
        between(range, self.part(which))
    }

    /// A whole number from 0 to `most`, which is at most 65,535.
    fn whole(&self, which: usize, most: u32) -> u32 {
        self.bits(which) * (most + 1) / 65_536
    }
}

#[cfg(test)]
mod tests {
    use super::Climb;

    /// Halves until nothing is left to halve.
    fn slowly(climb: Climb, start: f64, [mut above, mut below]: [f64; 2]) -> f64 {
        for _ in 0..80 {
            let middle = (above + below) * 0.5;
            if start + climb.height(middle) >= 0.0 {
                above = middle;
            } else {
                below = middle;
            }
        }
        above
    }

    #[test]
    fn landings_are_found_closely() {
        let whole = 20.0;
        let mut found = [0, 0];
        for rise in [-4_096.0, -60.0, -0.5, 0.0, 0.5, 60.0, 4_096.0] {
            for pull in [0.0, 0.5, 30.0, 4_096.0] {
                for drag in [0.0, 0.001, 0.6, 8.0, 64.0] {
                    for start in [0.0, 0.02, 1.0, 200.0, 4_096.0] {
                        let climb = Climb { rise, pull, drag };
                        if start + climb.height(whole) >= 0.0 {
                            continue;
                        }
                        let first = climb.landing(start, whole, whole);
                        let off = first - slowly(climb, start, [0.0, whole]);
                        assert!(off.abs() < 1e-6, "{climb:?} from {start}: {off}");
                        found[0] += 1;
                        // Up again with all of its speed.
                        let again = Climb {
                            rise: climb.falls(first).max(0.0),
                            ..climb
                        };
                        if again.rise == 0.0 || again.height(whole) >= 0.0 {
                            continue;
                        }
                        let second = again.landing(0.0, whole, whole);
                        // Not from 0, which is on the ground too.
                        let off = second - slowly(again, 0.0, [second * 0.5, whole]);
                        assert!(off.abs() < 1e-6, "{again:?}: {off}");
                        found[1] += 1;
                    }
                }
            }
        }
        assert!(found[0] > 400 && found[1] > 250, "{found:?}");
    }
}
