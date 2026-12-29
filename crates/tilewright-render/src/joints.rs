// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Whether limbs keep their length, and whether joints go farther than they may.

use crate::{
    compare::{Bones, Line, Moment, Outcome, Worst, cm},
    dressed::{Point, cross, dot, less, scaled},
    figure::{Figure, Matrix, apply},
    rig::Rig,
    view_file::Result,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// So much longer or shorter than at rest a bone of a limb may be, in metres.
const LONGER: f64 = 0.01;
/// So much farther off than in the original a length may be if both are off.
const SAME_LENGTH: f64 = 0.005;
/// So many degrees farther than the original a joint may go beyond its limit.
const SAME_ANGLE: f64 = 5.0;

/// A bone and the one that it hangs on, by their numbers in the figure.
struct Joint {
    /// Its number in the rig.
    bone: usize,
    two: [usize; 2],
    rests: [Point; 2],
    /// If it is a part of a limb, how long the way between the two is at rest.
    length: Option<f64>,
    /// If it has limits: along the bone, the way it bends, and the way to its side.
    axes: Option<[Point; 3]>,
}

/// What can be too much at a joint.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Way {
    Bend,
    Side,
    Turn,
}

fn unit(way: Point) -> Option<Point> {
    let length = dot(way, way).sqrt();
    (length > 1e-6).then(|| scaled(way, 1.0 / length))
}

/// The way along a bone at rest: to the next joint of its limb, or else to the middle of what
/// hangs on it, or else away from what it hangs on.
fn along(rig: &Rig, places: &[Option<(usize, Point)>], bone: usize) -> Option<Point> {
    let place = |bone: usize| places[bone].map(|(_, place)| place);
    let own = place(bone)?;
    let next = rig.chains.iter().find_map(|chain| {
        let at = chain.bones.iter().position(|other| *other == bone)?;
        place(*chain.bones.get(at + 1)?)
    });
    if let Some(way) = next.and_then(|next| unit(less(next, own))) {
        return Some(way);
    }
    let children = (0..rig.bones.len()).filter(|child| rig.bones[*child].parent == Some(bone));
    let ways = children.filter_map(|child| Some(less(place(child)?, own)));
    let sum = ways.fold([0.0; 3], |sum: Point, way| {
        std::array::from_fn(|axis| sum[axis] + way[axis])
    });
    unit(sum).or_else(|| unit(less(own, place(above(rig, places, bone)?)?)))
}

/// The nearest bone that one hangs on and that the figure has.
fn above(rig: &Rig, places: &[Option<(usize, Point)>], bone: usize) -> Option<usize> {
    rig.way_up(bone).skip(1).find(|up| places[*up].is_some())
}

/// The turn of a bone against another one, both from rest.
pub fn against(bone: &Matrix, other: &Matrix) -> [[f64; 3]; 3] {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..3).map(|at| other[at][row] * bone[at][column]).sum())
    })
}

/// How far around an axis a turn goes, in degrees, without what it does to the axis itself.
pub fn around(turn: &[[f64; 3]; 3], axis: Point) -> f64 {
    let [a, b, c] = turn;
    let part = dot([c[1] - b[2], a[2] - c[0], b[0] - a[1]], axis);
    (2.0 * part.atan2(1.0 + a[0] + b[1] + c[2])).to_degrees()
}

impl Joint {
    fn all(rig: &Rig, bones: &Bones) -> Result<Vec<Self>> {
        let places = &bones.of_rig;
        let mut joints = Vec::new();
        for (bone, named) in rig.bones.iter().enumerate() {
            if named.halves.is_some() {
                continue;
            }
            let two = above(rig, places, bone).and_then(|up| Some((places[bone]?, places[up]?)));
            let Some(((own, rest), (up, up_rest))) = two else {
                continue;
            };
            // Where a limb begins, what it hangs on is no part of it.
            let begins = |bone| rig.chains.iter().any(|chain| chain.bones[0] == bone);
            let in_limb = rig.chain_of(bone).is_some_and(|chain| !rig.is_trunk(chain));
            let way = less(rest, up_rest);
            let length = (in_limb && !begins(bone) && !named.fine).then(|| dot(way, way).sqrt());
            let mut axes = None;
            if let Some(limits) = &named.limits {
                let context = || format!("rig: \"limits\": \"{}\"", named.name);
                let own_way = along(rig, places, bone)
                    .ok_or_else(|| format!("{}: the bone has no length", context()))?;
                let toward = limits.toward.map(|[x, y, z]| {
                    let toward = if bones.turned_round {
                        [-x, y, -z]
                    } else {
                        [x, y, z]
                    };
                    // Only what is across the bone counts.
                    let whole = unit(toward)?;
                    let across = less(whole, scaled(own_way, dot(whole, own_way)));
                    unit(across).filter(|_| dot(across, across) > 0.01)
                });
                // Without it neither `bend` nor `side` is asked for.
                let toward = toward.unwrap_or(Some([0.0; 3])).ok_or_else(|| {
                    format!("{}: \"toward\" must point across the bone", context())
                })?;
                axes = Some([own_way, toward, cross(own_way, toward)]);
            }
            if length.is_some() || axes.is_some() {
                joints.push(Self {
                    bone,
                    two: [own, up],
                    rests: [rest, up_rest],
                    length,
                    axes,
                });
            }
        }
        Ok(joints)
    }

    /// How much longer than at rest it is in a pose, below 0 if it is shorter.
    fn longer(&self, matrices: &[Matrix]) -> Option<f64> {
        let [own, up] = [0, 1].map(|at| apply(&matrices[self.two[at]], self.rests[at]));
        let way = less(own, up);
        Some(dot(way, way).sqrt() - self.length?)
    }

    /// How far it goes in each way and how much of that is beyond its limits, in degrees.
    fn angles(&self, rig: &Rig, matrices: &[Matrix]) -> Vec<(Way, f64, f64)> {
        let (Some([axis, toward, side]), Some(limits)) = (self.axes, &rig.bones[self.bone].limits)
        else {
            return Vec::new();
        };
        let turn = against(&matrices[self.two[0]], &matrices[self.two[1]]);
        let moved = turn.map(|row| dot(row, axis));
        let mut angles = Vec::new();
        if let Some([low, high]) = limits.bend {
            let bend = dot(moved, toward).atan2(dot(moved, axis)).to_degrees();
            angles.push((Way::Bend, bend, (low - bend).max(bend - high)));
        }
        if let Some(most) = limits.side {
            let side = dot(moved, side).clamp(-1.0, 1.0).asin().to_degrees();
            angles.push((Way::Side, side, side.abs() - most));
        }
        if let Some(most) = limits.turn {
            let turn = around(&turn, axis);
            angles.push((Way::Turn, turn, turn.abs() - most));
        }
        angles
    }
}

/// All joints of a figure and what was seen of them.
pub struct Joints<'a> {
    rig: &'a Rig,
    own: Vec<Joint>,
    /// For each of them the same joint of the original.
    original: Vec<Option<Joint>>,
    /// The bones that are too long or too short, and how much.
    lengths: BTreeMap<usize, Worst<f64>>,
    /// The most that any other is longer or shorter.
    even: f64,
    angles: BTreeMap<(usize, Way), Worst<f64>>,
    /// Joints that go as far beyond their limits as in the original.
    as_original: BTreeSet<usize>,
}

impl<'a> Joints<'a> {
    pub fn new(rig: &'a Rig, bones: &Bones, original: Option<&Bones>) -> Result<Self> {
        let own = Joint::all(rig, bones)?;
        let others = original.map(|bones| Joint::all(rig, bones));
        let mut others = others.transpose()?.unwrap_or_default();
        let original = own.iter().map(|joint| {
            let at = others.iter().position(|other| other.bone == joint.bone)?;
            Some(others.swap_remove(at))
        });
        Ok(Self {
            original: original.collect(),
            rig,
            own,
            lengths: BTreeMap::new(),
            even: 0.0,
            angles: BTreeMap::new(),
            as_original: BTreeSet::new(),
        })
    }

    /// Looks at one moment, with the bones of the original then.
    pub fn look(&mut self, when: Moment, matrices: &[Matrix], original: Option<&[Matrix]>) {
        for (joint, other) in self.own.iter().zip(&self.original) {
            let other = other.as_ref().zip(original);
            if let Some(longer) = joint.longer(matrices) {
                let there = other.and_then(|(joint, matrices)| joint.longer(matrices));
                let same = there.is_some_and(|there| longer.abs() <= there.abs() + SAME_LENGTH);
                if longer.abs() > LONGER && !same {
                    let worst = self.lengths.entry(joint.bone).or_default();
                    worst.meet(longer.abs(), joint.bone, when, longer);
                } else {
                    self.even = self.even.max(longer.abs());
                }
            }
            let angles = joint.angles(self.rig, matrices);
            if angles.iter().all(|(_, _, beyond)| *beyond <= 0.0) {
                continue;
            }
            let there = other.map(|(joint, matrices)| joint.angles(self.rig, matrices));
            for (at, (way, angle, beyond)) in angles.into_iter().enumerate() {
                if beyond <= 0.0 {
                    continue;
                }
                let there = there.as_ref().and_then(|there| there.get(at));
                if there.is_some_and(|(_, _, there)| beyond <= there.max(0.0) + SAME_ANGLE) {
                    self.as_original.insert(joint.bone);
                } else {
                    let worst = self.angles.entry((joint.bone, way)).or_default();
                    worst.meet(beyond, joint.bone, when, angle);
                }
            }
        }
    }

    pub fn report(&self, figure: &Figure, lines: &mut Vec<Line>) {
        let name = |bone: usize| self.rig.bones[bone].name.as_str();
        if self.own.iter().any(|joint| joint.length.is_some()) {
            for (bone, worst) in &self.lengths {
                let joint = self.own.iter().find(|joint| joint.bone == *bone);
                let rest = joint.and_then(|joint| joint.length).unwrap_or(0.0);
                let up = self.rig.bones[*bone].parent.map(name);
                let why = if worst.what > 0.0 {
                    "too long"
                } else {
                    "too short"
                };
                let mut words = vec![
                    ("bone", json!(name(*bone))),
                    ("from", json!(up)),
                    ("cm", cm(rest + worst.what)),
                    ("rest_cm", cm(rest)),
                ];
                words.extend(worst.when(figure));
                words.push(("why", json!(why)));
                lines.push(Line {
                    check: "length",
                    outcome: Outcome::Refused,
                    words,
                });
            }
            lines.push(Line {
                check: "length",
                outcome: Outcome::Ok,
                words: vec![("cm", cm(self.even))],
            });
        }
        if !self.own.iter().any(|joint| joint.axes.is_some()) {
            return;
        }
        for ((bone, way), worst) in &self.angles {
            let Some(limits) = &self.rig.bones[*bone].limits else {
                continue;
            };
            let [low, high] = limits.bend.unwrap_or_default();
            let (why, most) = match way {
                Way::Bend if worst.what > high => ("bends too far", high),
                Way::Bend => ("bends the wrong way", low),
                Way::Side => ("goes too far to the side", limits.side.unwrap_or(0.0)),
                Way::Turn => ("turns too far around itself", limits.turn.unwrap_or(0.0)),
            };
            let shown = if *way == Way::Bend {
                worst.what
            } else {
                worst.what.abs()
            };
            let mut words = vec![
                ("bone", json!(name(*bone))),
                ("degrees", degrees(shown)),
                ("limit", degrees(most)),
            ];
            words.extend(worst.when(figure));
            words.push(("why", json!(why)));
            lines.push(Line {
                check: "joints",
                outcome: Outcome::Reported,
                words,
            });
        }
        let count = self.own.iter().filter(|joint| joint.axes.is_some()).count();
        let mut words = vec![("bones", json!(count))];
        if !self.as_original.is_empty() {
            let names: Vec<_> = self.as_original.iter().map(|bone| name(*bone)).collect();
            words.push(("beyond_as_in_original", json!(names)));
        }
        lines.push(Line {
            check: "joints",
            outcome: Outcome::Ok,
            words,
        });
    }

    /// How far a bone goes around itself against another at a moment, and how far in all, in
    /// degrees.
    pub fn apart(
        rig: &Rig,
        bones: &Bones,
        [bone, other]: [usize; 2],
        matrices: &[Matrix],
    ) -> Option<[f64; 2]> {
        let number = |bone: usize| bones.of_rig[bone].map(|(number, _)| number);
        let turn = against(&matrices[number(bone)?], &matrices[number(other)?]);
        let trace = turn[0][0] + turn[1][1] + turn[2][2];
        let all = f64::midpoint(trace, -1.0).clamp(-1.0, 1.0).acos();
        let axis = along(rig, &bones.of_rig, bone)?;
        Some([around(&turn, axis).abs(), all.to_degrees()])
    }
}

/// Whole degrees.
pub fn degrees(angle: f64) -> Value {
    // An angle has at most three digits.
    #[allow(clippy::cast_possible_truncation)]
    let whole = angle.round() as i64;
    json!(whole)
}
