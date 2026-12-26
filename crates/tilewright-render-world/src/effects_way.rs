// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where a moving effect was: what lets its flames stay behind it.
//!
//! The way is part of a [`PlacedEffect`], so a view says all that its picture
//! depends on.

use crate::{EffectPlace, EffectPoint, PlacedEffect};

/// A step of an effect to another place, for
/// [`WorldUpdate::effect_moves`](crate::WorldUpdate::effect_moves).
///
/// What is left out stays as it was. Particles that are not
/// [`carried`](crate::EmitterSpec::carried) stay where they were born.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EffectMove {
    /// In plane tile coordinates.
    pub tile: [f64; 2],
    /// In art pixels above the ground there.
    pub height: Option<f64>,
    /// The other end, as [`EffectPlace::to`]. Left out, it stays where it is.
    pub to: Option<EffectPoint>,
    pub level: Option<i16>,
    /// Left out, it is 0 if there is a `level`.
    pub surface: Option<u16>,
    pub sub_layer: Option<i16>,
    /// It was put there and did not go: nothing is born on the way between. A
    /// step to another level or surface is always one.
    pub jump: bool,
}

/// Where an effect is or was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stand {
    pub place: EffectPlace,
    pub level: i16,
    pub surface: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    clock: u64,
    stand: Stand,
    /// Nothing lies between it and the step before.
    jump: bool,
}

/// The places an effect had while its living particles were born, from
/// [`PlacedEffect::go`]. Empty for one that never moved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectWay {
    /// By clock; at most two have the same.
    steps: Vec<Step>,
}

/// Most steps an effect keeps.
const MOST_STEPS: usize = 62;

impl EffectWay {
    pub(crate) fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    pub(crate) fn stands(&self) -> impl Iterator<Item = &Stand> {
        self.steps.iter().map(|step| &step.stand)
    }

    /// Where the effect was at a clock, if it is at `now` since its last step.
    pub(crate) fn at(&self, clock: u64, now: Stand) -> Stand {
        self.near(&mut self.steps.len(), clock, now)
    }

    /// The same. `next` is where to start to look for the step after the clock:
    /// particles are born one after another, so the next one is close.
    pub(crate) fn near(&self, next: &mut usize, clock: u64, now: Stand) -> Stand {
        let steps = &self.steps[..];
        while *next > 0 && steps[*next - 1].clock > clock {
            *next -= 1;
        }
        while steps.get(*next).is_some_and(|step| step.clock <= clock) {
            *next += 1;
        }
        let Some(after) = steps.get(*next) else {
            return now;
        };
        let Some(before) = next.checked_sub(1).map(|last| &steps[last]) else {
            return after.stand;
        };
        if after.jump {
            return before.stand;
        }
        #[allow(clippy::cast_precision_loss)]
        let part = (clock - before.clock) as f64 / (after.clock - before.clock) as f64;
        Stand {
            place: between(&before.stand.place, &after.stand.place, part),
            ..before.stand
        }
    }

    /// Goes from one place to another. `last` is the clock of the last frame,
    /// up to which it was at `from`, and particles live up to `life`.
    fn step(
        &mut self,
        (last, from): (u64, Stand),
        (clock, to): (u64, Stand),
        jump: bool,
        life: u32,
    ) {
        // If the clock went back, what came later is forgotten.
        let last = last.min(clock);
        let from = self.at(last, from);
        let steps = &mut self.steps;
        while steps.last().is_some_and(|step| step.clock > last) {
            steps.pop();
        }
        // Every frame makes a copy, which has no room left.
        steps.reserve_exact(2);
        // It stood there until then.
        if steps.last().is_none_or(|step| step.clock < last) {
            steps.push(Step {
                clock: last,
                stand: from,
                jump: false,
            });
        }
        let jump = jump || (from.level, from.surface) != (to.level, to.surface);
        if let [.., one, _] = &steps[..]
            && one.clock == clock
        {
            steps.pop();
        }
        steps.push(Step {
            clock,
            stand: to,
            jump,
        });
        // The last one before the oldest birth is still needed.
        let past = steps.partition_point(|step| step.clock.saturating_add(life.into()) <= clock);
        steps.drain(..past.saturating_sub(1));
        while steps.len() > MOST_STEPS {
            // The one between the two closest goes: the way there is as good
            // as straight. Jumps stay, or their flames would be on a line.
            let closest = (1..steps.len() - 1)
                .filter(|at| !steps[*at].jump && !steps[at + 1].jump)
                .min_by_key(|at| steps[at + 1].clock - steps[at - 1].clock);
            steps.remove(closest.unwrap_or(0));
        }
    }
}

fn between(from: &EffectPlace, to: &EffectPlace, part: f64) -> EffectPlace {
    let point = |from: EffectPoint, to: EffectPoint| {
        let value = |from: f64, to: f64| from + (to - from) * part;
        EffectPoint {
            tile: [0, 1].map(|axis| value(from.tile[axis], to.tile[axis])),
            height: value(from.height, to.height),
        }
    };
    EffectPlace {
        at: point(from.at, to.at),
        to: from
            .to
            .map(|end| to.to.map_or(end, |next| point(end, next))),
    }
}

impl PlacedEffect {
    /// Moves it at a clock. It was in its old place until `last`, the clock of
    /// the last picture that showed it; without one it was never seen there and
    /// is only put elsewhere.
    pub fn go(&mut self, to: &EffectMove, clock_millis: u64, last: Option<u64>) {
        let from = self.stand();
        let at = EffectPoint {
            tile: to.tile,
            height: to.height.unwrap_or(from.place.at.height),
        };
        self.place = EffectPlace {
            at,
            to: to.to.or(from.place.to),
        };
        self.surface = to
            .surface
            .unwrap_or(if to.level.is_some() { 0 } else { self.surface });
        self.level = to.level.unwrap_or(self.level);
        self.sub_layer = to.sub_layer.unwrap_or(self.sub_layer);
        if let Some(last) = last {
            let now = (clock_millis, self.stand());
            let life = self.effect.longest_life_millis();
            self.way.step((last, from), now, to.jump, life);
        }
    }

    /// Where it is since its last step.
    pub(crate) fn stand(&self) -> Stand {
        Stand {
            place: self.place,
            level: self.level,
            surface: self.surface,
        }
    }

    /// The clock from which nothing of it is left, if it ends.
    pub(crate) fn over_millis(&self) -> Option<u64> {
        let itself = self.effect.length_millis();
        let itself = itself.map(|length| self.start_millis.saturating_add(length));
        let life = u64::from(self.effect.longest_life_millis());
        let told = self.end_millis.map(|end| end.saturating_add(life));
        match (itself, told) {
            (Some(one), Some(other)) => Some(one.min(other)),
            (one, other) => one.or(other),
        }
    }
}
