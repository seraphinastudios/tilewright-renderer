// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What the poses do to the surface: joints that get thin, edges that tear, clothes that
//! leave the skin, and what changes if fewer bones hold a point.

use crate::{
    compare::{Bones, FEW_POINTS, Line, Moment, Outcome, Worst, allowed, cm, numbered},
    dressed::{Point, cross, dot, less},
    figure::{Figure, Held, Matrix, Pose},
    joints::{Joints, degrees},
    nearest::{Near, Surface},
    rig::{Rig, RigBone},
    view_file::Result,
};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A place that keeps less than this of its thickness is thin. A tube that is turned 90 degrees
/// between two bones keeps 0.71 in the middle.
const THIN: f64 = 0.7;
/// So much more has to be left of it in the original.
const THINNER: f64 = 0.1;
/// If one bone holds more than this of a point, the others cannot make it thin.
const ALONE: f64 = 0.95;
/// An edge is torn if it is so many times as long as at rest,
const STRETCHED: f64 = 1.8;
/// and so much longer than at rest and than in the original, in metres.
const TORN: f64 = 0.01;
/// So much farther than at rest clothes may be from the skin: a pixel of a figure in a game.
const LOOSE: f64 = 0.025;
/// So far may a point move if only the bones hold it that a finished file has room for.
const LOST: f64 = 0.005;

fn far(one: Point, other: Point) -> f64 {
    let way = less(one, other);
    dot(way, way).sqrt()
}

/// How much of its thickness is left where these bones hold a place: the least that the mean of
/// their turns makes of a length.
fn left(held: impl Iterator<Item = (usize, f64)>, matrices: &[Matrix]) -> f64 {
    let mut mean = [[0.0; 3]; 3];
    for (bone, share) in held {
        for (mean, row) in mean.iter_mut().zip(&matrices[bone]) {
            for (mean, part) in mean.iter_mut().zip(row) {
                *mean += share * part;
            }
        }
    }
    least_length(&mean)
}

/// The shortest that a matrix makes a way of length one.
fn least_length(rows: &[Point; 3]) -> f64 {
    let column = |axis: usize| rows.map(|row| row[axis]);
    let square = |a: usize, b: usize| dot(column(a), column(b));
    // The smallest solution for a symmetric matrix, by the usual cosine.
    let sizes = [0, 1, 2].map(|axis| square(axis, axis));
    let mixed = [square(0, 1), square(0, 2), square(1, 2)];
    let middle = sizes.iter().sum::<f64>() / 3.0;
    let off = sizes.map(|size| size - middle);
    let radius = ((dot(off, off) + 2.0 * dot(mixed, mixed)) / 6.0).sqrt();
    if radius < 1e-12 {
        return middle.max(0.0).sqrt();
    }
    let volume = dot(
        [off[0], mixed[0], mixed[1]],
        cross([mixed[0], off[1], mixed[2]], [mixed[1], mixed[2], off[2]]),
    );
    let half = (volume / radius.powi(3) / 2.0).clamp(-1.0, 1.0);
    let angle = (half.acos() + std::f64::consts::TAU) / 3.0;
    (middle + 2.0 * radius * angle.cos()).max(0.0).sqrt()
}

/// How thin a joint is, and why.
#[derive(Clone, Copy, Default)]
struct Thin {
    left: f64,
    original: f64,
    /// The two bones of the rig that hold most of it, the lower one first.
    two: [usize; 2],
    /// How far they are turned against each other around the lower one, and in all.
    apart: [f64; 2],
}

/// An edge that is torn, its two ends, and how long it is.
#[derive(Clone, Copy, Default)]
struct Torn {
    ends: [usize; 2],
    long: f64,
    original: f64,
}

/// Two points that belong together.
struct Edge {
    ends: [usize; 2],
    long: f64,
}

/// A point of clothes that lies on skin, and where.
struct Clothes {
    point: usize,
    skin: Near,
}

pub struct Strain<'a> {
    rig: &'a Rig,
    figure: &'a Figure,
    bones: &'a Bones,
    holders: &'a [Option<usize>],
    matches: &'a [Option<Near>],
    /// For each point its mesh, and which of its points it is.
    points: Vec<(usize, usize)>,
    rests: Vec<Point>,
    edges: Vec<Edge>,
    /// Points that more bones hold than a finished file allows, and what is left of those.
    many: Vec<(usize, Held)>,
    clothes: Vec<Clothes>,
    skin: Option<Surface<'a>>,
    /// By the lower one of the two bones.
    thin: BTreeMap<usize, Worst<Thin>>,
    /// By mesh, as are the next.
    torn: BTreeMap<usize, Worst<Torn>>,
    loose: BTreeMap<usize, Worst<(usize, f64)>>,
    /// Points of clothes that are as far from the skin in the original.
    loose_as_original: BTreeSet<usize>,
    lost: Worst<(usize, f64)>,
}

/// The edges of all meshes, and which points are at one place at rest.
fn edges(figure: &Figure, rests: &[Point]) -> Vec<Edge> {
    let mut all = BTreeSet::new();
    let mut first = 0;
    for mesh in &figure.meshes {
        for [a, b, c] in &mesh.triangles {
            for (one, other) in [(a, b), (b, c), (c, a)] {
                all.insert([first + one.min(other), first + one.max(other)]);
            }
        }
        let mut known = HashMap::new();
        for (at, place) in rests.iter().enumerate().skip(first).take(mesh.places.len()) {
            // Adding 0 makes one number of 0 and -0.
            let same = known.entry(place.map(|part| (part + 0.0).to_bits()));
            let same = *same.or_insert(at);
            if same != at {
                all.insert([same, at]);
            }
        }
        first += mesh.places.len();
    }
    let edge = |ends: [usize; 2]| Edge {
        long: far(rests[ends[0]], rests[ends[1]]),
        ends,
    };
    all.into_iter()
        .filter(|[one, other]| one != other)
        .map(edge)
        .collect()
}

impl<'a> Strain<'a> {
    pub fn new(
        rig: &'a Rig,
        figure: &'a Figure,
        bones: &'a Bones,
        holders: &'a [Option<usize>],
        matches: &'a [Option<Near>],
    ) -> Result<Self> {
        let points: Vec<_> = numbered(&figure.meshes).collect();
        let at_rest = |(mesh, point): &(usize, usize)| figure.meshes[*mesh].at_rest(*point);
        let rests: Vec<_> = points.iter().map(|point| at_rest(point).0).collect();
        let many = points.iter().enumerate().filter_map(|(at, (mesh, point))| {
            let held = figure.meshes[*mesh].held.as_ref()?;
            Some((at, held[*point].fewer()?))
        });
        let has_skin = figure.meshes.iter().any(|mesh| mesh.skin);
        let skin = has_skin.then(|| {
            let meshes = figure.meshes.iter().enumerate();
            Surface::new(meshes.filter(|(_, mesh)| mesh.skin))
        });
        let mut clothes = Vec::new();
        for (at, point) in points.iter().enumerate() {
            let Some(skin) = skin.as_ref().filter(|_| !figure.meshes[point.0].skin) else {
                continue;
            };
            let (place, facing) = at_rest(point);
            clothes.extend(
                skin.find(place, facing)
                    .map(|skin| Clothes { point: at, skin }),
            );
        }
        no_heap(skin.as_ref())?;
        Ok(Self {
            edges: if matches.iter().any(Option::is_some) {
                edges(figure, &rests)
            } else {
                Vec::new()
            },
            many: many.collect(),
            rig,
            figure,
            bones,
            holders,
            matches,
            points,
            rests,
            clothes,
            skin,
            thin: BTreeMap::new(),
            torn: BTreeMap::new(),
            loose: BTreeMap::new(),
            loose_as_original: BTreeSet::new(),
            lost: Worst::default(),
        })
    }

    /// Looks at one moment: the pose, where all points are, and the original with its pose.
    pub fn look(
        &mut self,
        when: Moment,
        pose: &Pose,
        here: &[Point],
        original: Option<(&Figure, &Pose)>,
    ) -> Result<()> {
        if let Some(original) = original {
            self.look_for_thin(when, pose, original.1);
            self.look_for_torn(when, here, original);
        }
        for (point, held) in &self.many {
            let lost = far(here[*point], held.moved(&pose.matrices, self.rests[*point]));
            self.lost.meet(lost, *point, when, (*point, lost));
        }
        self.look_at_clothes(when, pose, here, original)
    }

    fn look_for_thin(&mut self, when: Moment, pose: &Pose, original: &Pose) {
        for (at, (mesh, point)) in self.points.iter().enumerate() {
            let (Some(held), Some(near)) = (&self.figure.meshes[*mesh].held, &self.matches[at])
            else {
                continue;
            };
            let held = &held[*point];
            if held.all().any(|(_, share)| share > ALONE) {
                continue;
            }
            let own = left(held.all(), &pose.matrices);
            if own >= THIN {
                continue;
            }
            let there = near.held();
            let there = there.map(|held| left(held.iter().copied(), &original.matrices));
            let there = there.fold(f64::INFINITY, f64::min);
            if !there.is_finite() || own > there - THINNER {
                continue;
            }
            let mut all: Vec<_> = held.all().collect();
            all.sort_by(|a, b| b.1.total_cmp(&a.1));
            let named = all
                .iter()
                .filter_map(|(bone, _)| self.bones.of_figure[*bone]);
            // A helper stands for the two that it lies between.
            let mut named = named.flat_map(|bone| {
                let RigBone { halves, parent, .. } = self.rig.bones[bone];
                let two = halves.map_or([Some(bone), None], |lower| [Some(lower), parent]);
                two.into_iter().flatten()
            });
            let one = named.next();
            let other = named.find(|other| Some(*other) != one);
            let (Some(one), Some(other)) = (one, other) else {
                continue;
            };
            // Where two bones meet is the joint of the one that is farther from the root.
            let two = [one.max(other), one.min(other)];
            let apart = Joints::apart(self.rig, self.bones, two, &pose.matrices);
            let thin = Thin {
                left: own,
                original: there,
                two,
                apart: apart.unwrap_or_default(),
            };
            let worst = self.thin.entry(two[0]).or_default();
            worst.meet(there - own, at, when, thin);
        }
    }

    fn look_for_torn(&mut self, when: Moment, here: &[Point], (original, pose): (&Figure, &Pose)) {
        for (number, edge) in self.edges.iter().enumerate() {
            let [one, other] = edge.ends;
            let long = far(here[one], here[other]);
            if long <= edge.long * STRETCHED || long <= edge.long + TORN {
                continue;
            }
            let (Some(near), Some(other_near)) = (&self.matches[one], &self.matches[other]) else {
                continue;
            };
            let nowhere = [0.0; 3];
            let ends = near.moved(&original.meshes, pose, self.rests[one], nowhere);
            let ends = ends.flat_map(|end| {
                let others = other_near.moved(&original.meshes, pose, self.rests[other], nowhere);
                others.map(move |other| far(end, other))
            });
            let there = ends.fold(0.0, f64::max);
            if long > there + TORN {
                let torn = Torn {
                    ends: edge.ends,
                    long,
                    original: there,
                };
                let worst = self.torn.entry(self.points[one].0).or_default();
                worst.meet(long - there, number, when, torn);
            }
        }
    }

    fn look_at_clothes(
        &mut self,
        when: Moment,
        pose: &Pose,
        here: &[Point],
        original: Option<(&Figure, &Pose)>,
    ) -> Result<()> {
        let Some(skin) = &mut self.skin else {
            return Ok(());
        };
        let meshes = &self.figure.meshes;
        let mut moved = false;
        for clothes in &self.clothes {
            let (at, rest) = (clothes.point, self.rests[clothes.point]);
            // From where its own place on the skin would take it: the skin is not farther.
            let off = clothes.skin.off(meshes, pose, rest, here[at]);
            if off <= LOOSE {
                continue;
            }
            if !moved {
                skin.move_to(|mesh, point| pose.place(meshes, mesh, point));
                moved = true;
            }
            let most = off + clothes.skin.distance + LOOSE;
            let more = skin.distance(here[at], most) - clothes.skin.distance;
            if more <= LOOSE {
                continue;
            }
            let there = original.zip(self.matches[at].as_ref());
            let as_original = there.is_some_and(|((original, pose), near)| {
                near.off(&original.meshes, pose, rest, here[at]) <= allowed(near)
            });
            if as_original {
                self.loose_as_original.insert(at);
                continue;
            }
            let worst = self.loose.entry(self.points[at].0).or_default();
            worst.meet(more, at, when, (at, more));
        }
        no_heap(self.skin.as_ref())
    }

    /// The name of the bone that holds most of a point.
    fn holder(&self, point: usize) -> Option<&str> {
        Some(self.rig.bones[self.holders[point]?].name.as_str())
    }

    pub fn report(&self, has_original: bool, lines: &mut Vec<Line>) {
        if has_original {
            self.report_thin(lines);
            self.report_torn(lines);
        }
        if self.skin.is_some() {
            self.report_clothes(lines);
        }
        if self.many.is_empty() {
            return;
        }
        let (point, lost) = self.lost.what;
        let mut words = vec![("points", json!(self.many.len())), ("cm", cm(lost))];
        let outcome = if lost > LOST {
            words.push(("bone", json!(self.holder(point))));
            words.extend(self.lost.when(self.figure));
            words.push(("why", json!("moves so far if only four bones hold it")));
            Outcome::Reported
        } else {
            Outcome::Ok
        };
        lines.push(Line {
            check: "four_bones",
            outcome,
            words,
        });
    }

    fn report_thin(&self, lines: &mut Vec<Line>) {
        let mut few = 0;
        for worst in self.thin.values() {
            if worst.points.len() <= FEW_POINTS {
                few += worst.points.len();
                continue;
            }
            let thin = &worst.what;
            let [bone, other] = thin.two.map(|bone| self.rig.bones[bone].name.as_str());
            let [turned, all] = thin.apart;
            let percent = |left: f64| degrees(left * 100.0);
            let mut words = vec![
                ("bone", json!(bone)),
                ("against", json!(other)),
                ("points", json!(worst.points.len())),
                ("percent", percent(thin.left)),
                ("original_percent", percent(thin.original)),
                ("degrees", degrees(all)),
            ];
            words.extend(worst.when(self.figure));
            // Most of it goes around the bone, or most of it does not.
            let wrung = turned > all * std::f64::consts::FRAC_1_SQRT_2;
            let why = if wrung {
                "wrung: gets thin where it turns around itself"
            } else {
                "gets thin where it bends"
            };
            words.push(("why", json!(why)));
            lines.push(Line {
                check: "thin",
                outcome: Outcome::Reported,
                words,
            });
        }
        lines.push(Line {
            check: "thin",
            outcome: Outcome::Ok,
            words: vec![("points", json!(few))],
        });
    }

    fn report_torn(&self, lines: &mut Vec<Line>) {
        let mut few = 0;
        for (mesh, worst) in &self.torn {
            if worst.points.len() <= FEW_POINTS {
                few += worst.points.len();
                continue;
            }
            let torn = &worst.what;
            let mut words = vec![
                ("mesh", json!(self.figure.meshes[*mesh].name)),
                ("edges", json!(worst.points.len())),
                ("bones", json!(torn.ends.map(|end| self.holder(end)))),
                ("cm", cm(torn.long)),
                ("original_cm", cm(torn.original)),
            ];
            words.extend(worst.when(self.figure));
            lines.push(Line {
                check: "torn",
                outcome: Outcome::Reported,
                words,
            });
        }
        lines.push(Line {
            check: "torn",
            outcome: Outcome::Ok,
            words: vec![("edges", json!(self.edges.len())), ("longer", json!(few))],
        });
    }

    fn report_clothes(&self, lines: &mut Vec<Line>) {
        let mut few = 0;
        for (mesh, worst) in &self.loose {
            if worst.points.len() <= FEW_POINTS {
                few += worst.points.len();
                continue;
            }
            let (point, more) = worst.what;
            let mut words = vec![
                ("mesh", json!(self.figure.meshes[*mesh].name)),
                ("points", json!(worst.points.len())),
                ("bone", json!(self.holder(point))),
                ("cm", cm(more)),
            ];
            words.extend(worst.when(self.figure));
            words.push(("why", json!("so much farther from the skin than at rest")));
            lines.push(Line {
                check: "clothes",
                outcome: Outcome::Reported,
                words,
            });
        }
        lines.push(Line {
            check: "clothes",
            outcome: Outcome::Ok,
            words: vec![
                ("points", json!(self.clothes.len())),
                ("loose", json!(few)),
                ("loose_as_in_original", json!(self.loose_as_original.len())),
            ],
        });
    }
}

fn no_heap(skin: Option<&Surface>) -> Result<()> {
    if skin.is_some_and(Surface::is_a_heap) {
        return Err("too many triangles of the skin lie at the same places".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_between_two_turned_bones_keeps_the_cosine_of_half_the_turn() {
        let still = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 5.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        for degrees in [0.0_f64, 1.0, 90.0, 118.0, 179.0, 180.0] {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let around = [
                [cos, 0.0, sin, 1.0],
                [0.0, 1.0, 0.0, 0.0],
                [-sin, 0.0, cos, 2.0],
            ];
            let kept = left([(0, 0.5), (1, 0.5)].into_iter(), &[still, around]);
            let right = (degrees.to_radians() / 2.0).cos();
            assert!(
                (kept - right).abs() < 1e-6,
                "{degrees}: {kept} and not {right}"
            );
            // Alone neither of them makes anything thin.
            assert!((left([(1, 1.0)].into_iter(), &[still, around]) - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn the_shortest_way_is_found_in_any_matrix() {
        // Lengths of 3, 2 and 0.5 along ways that are turned.
        let (sin, cos) = 0.7_f64.sin_cos();
        let turn = [[cos, -sin, 0.0], [sin, cos, 0.0], [0.0, 0.0, 1.0]];
        let other = [[1.0, 0.0, 0.0], [0.0, cos, -sin], [0.0, sin, cos]];
        let times = |one: [Point; 3], two: [Point; 3]| -> [Point; 3] {
            one.map(|row| std::array::from_fn(|at| dot(row, two.map(|row| row[at]))))
        };
        let sizes = [[3.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 2.0]];
        let least = least_length(&times(turn, times(sizes, other)));
        assert!((least - 0.5).abs() < 1e-9, "{least}");
    }
}
