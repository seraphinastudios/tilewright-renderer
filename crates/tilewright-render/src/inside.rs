// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! How deep a limb is in the trunk or in another limb.

use crate::{
    dressed::{Point, cross, dot, less, scaled},
    figure::Matrix,
    rig::Rig,
};
use std::f64::consts::TAU;

/// The body around a bone is measured in so many places along it and around it.
const ALONG: usize = 14;
const AROUND: usize = 20;
/// Fewer points than this around a bone say nothing about its thickness.
const FEWEST: usize = 20;
/// The beginning of a limb, up to this share of its first bone, always lies at the trunk.
const BEGINNING: f64 = 0.5;
/// As many points must be deeper before a depth counts, so that a single one does not.
const SPARE: usize = 3;

/// The thickness of the body around a bone, from the figure at rest.
struct Shell {
    /// Its number in the figure, and in the rig.
    bone: usize,
    named: usize,
    chain: usize,
    from: Point,
    /// Along the bone, and two ways across it, all of length one.
    along: Point,
    across: [Point; 2],
    length: f64,
    radii: [[f64; AROUND]; ALONG],
}

/// Which points of a figure are tested against which bones.
pub struct Insides {
    shells: Vec<Shell>,
    /// For each limb its points, without the beginning.
    limbs: Vec<Vec<usize>>,
    /// For each limb the bone of the rig that it hangs on. A lap is always in a raised
    /// thigh, so the two are not tested against each other.
    hangs_on: Vec<Option<usize>>,
}

fn unit(way: Point) -> Point {
    scaled(way, 1.0 / dot(way, way).sqrt().max(1e-12))
}

/// A share of the way along something as a whole number below `count`.
fn step(value: f64, count: usize) -> usize {
    // Small, not below 0, and a number without a value becomes 0.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let step = value.max(0.0) as usize;
    step.min(count - 1)
}

/// A small number of steps.
#[allow(clippy::cast_precision_loss)]
fn float(count: usize) -> f64 {
    count as f64
}

impl Shell {
    fn new(
        [bone, named]: [usize; 2],
        chain: usize,
        ends: [Point; 2],
        points: &[Point],
    ) -> Option<Self> {
        let way = less(ends[1], ends[0]);
        let length = dot(way, way).sqrt();
        if length < 1e-3 {
            return None;
        }
        let along = unit(way);
        let side = if along[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let first = unit(cross(side, along));
        let mut shell = Self {
            bone,
            named,
            chain,
            from: ends[0],
            along,
            across: [first, cross(along, first)],
            length,
            radii: [[0.0; AROUND]; ALONG],
        };
        let points: Vec<_> = points
            .iter()
            .map(|point| shell.seen(*point))
            .filter(|(share, _, _)| (-0.05..1.05).contains(share))
            .collect();
        if points.len() < FEWEST {
            return None;
        }
        for row in 0..ALONG {
            let mut radii = [None; AROUND];
            for (column, radius) in radii.iter_mut().enumerate() {
                let (mut sum, mut all) = (0.0, 0.0);
                for (share, turn, far) in &points {
                    let rows = share * float(ALONG) - (float(row) + 0.5);
                    let columns = turn * float(AROUND) - float(column);
                    let half = float(AROUND) / 2.0;
                    let columns = (columns + half).rem_euclid(float(AROUND)) - half;
                    let weight = (-(rows * rows + columns * columns) / 0.64).exp();
                    sum += weight * far;
                    all += weight;
                }
                *radius = (all > 0.05).then(|| sum / all);
            }
            shell.radii[row] = filled(&radii)?;
        }
        Some(shell)
    }

    /// How far along the bone a point is (0 to 1), where around it (0 to 1), and how far
    /// from its middle.
    fn seen(&self, point: Point) -> (f64, f64, f64) {
        let way = less(point, self.from);
        let [x, y] = self.across.map(|across| dot(way, across));
        let turn = (y.atan2(x) / TAU).rem_euclid(1.0);
        (dot(way, self.along) / self.length, turn, x.hypot(y))
    }

    /// How deep a point at rest is below the surface, below 0 outside.
    fn depth(&self, point: Point) -> f64 {
        let (share, turn, far) = self.seen(point);
        if !(share > 0.0 && share < 1.0) {
            return f64::NEG_INFINITY;
        }
        let row = &self.radii[step(share * float(ALONG), ALONG)];
        let turn = turn * float(AROUND);
        let column = step(turn, AROUND);
        let part = (turn - float(column)).clamp(0.0, 1.0);
        row[column] * (1.0 - part) + row[(column + 1) % AROUND] * part - far
    }
}

/// Puts what lies between into the gaps of a ring. None if there is nothing at all.
fn filled(radii: &[Option<f64>; AROUND]) -> Option<[f64; AROUND]> {
    let next = |from: usize, step: usize| {
        (0..AROUND).find_map(|count| {
            let radius = radii[(from + count * step) % AROUND]?;
            Some((float(count), radius))
        })
    };
    let mut full = [0.0; AROUND];
    for (column, slot) in full.iter_mut().enumerate() {
        let ((after, up), (before, down)) = (next(column, 1)?, next(column, AROUND - 1)?);
        *slot = if after + before > 0.0 {
            (up * before + down * after) / (after + before)
        } else {
            up
        };
    }
    Some(full)
}

impl Insides {
    /// `joints` says for each bone of the rig which bone of the figure it is and where it
    /// rests, `points` for each point where it rests and which bone of the rig holds it.
    pub fn new(
        rig: &Rig,
        joints: &[Option<(usize, Point)>],
        points: &[(Point, Option<usize>)],
    ) -> Self {
        let chains: Vec<_> = points
            .iter()
            .map(|(_, bone)| bone.and_then(|bone| rig.chain_of(bone)))
            .collect();
        let mut insides = Self {
            shells: Vec::new(),
            limbs: Vec::new(),
            hangs_on: rig
                .chains
                .iter()
                .map(|chain| rig.bones[chain.bones[0]].parent)
                .collect(),
        };
        for (number, chain) in rig.chains.iter().enumerate() {
            for two in chain.bones.windows(2) {
                let (Some((bone, from)), Some((_, to))) = (joints[two[0]], joints[two[1]]) else {
                    continue;
                };
                // A joint of a limb is thicker than what is next to it, so there each bone
                // has its own points. Those of the trunk are of one piece.
                let of_bone = |held: Option<usize>| {
                    let mut up = held.into_iter().flat_map(|held| rig.way_up(held));
                    rig.is_trunk(number) || up.find(|up| chain.bones.contains(up)) == Some(two[0])
                };
                let own: Vec<_> = points
                    .iter()
                    .zip(&chains)
                    .filter(|((_, held), chain)| **chain == Some(number) && of_bone(*held))
                    .map(|((place, _), _)| *place)
                    .collect();
                let shell = Shell::new([bone, two[0]], number, [from, to], &own);
                insides.shells.extend(shell);
            }
            let first = [chain.bones[0], chain.bones[1]].map(|bone| joints[bone]);
            let begins = |point: Point, bone: Option<usize>| {
                let [Some((_, from)), Some((_, to))] = first else {
                    return false;
                };
                let way = less(to, from);
                let upper =
                    bone.is_some_and(|bone| !rig.way_up(bone).any(|up| up == chain.bones[1]));
                upper && dot(less(point, from), way) < BEGINNING * dot(way, way)
            };
            let limb = (0..points.len()).filter(|point| {
                let (place, bone) = points[*point];
                !rig.is_trunk(number) && chains[*point] == Some(number) && !begins(place, bone)
            });
            insides.limbs.push(limb.collect());
        }
        insides
    }

    /// Calls `found` for each limb and each other part of the body with how deep the one is
    /// in the other in a pose, and at which bone of the other.
    pub fn look(
        &self,
        matrices: &[Matrix],
        places: &[Point],
        mut found: impl FnMut([usize; 2], f64, usize),
    ) {
        for shell in &self.shells {
            let matrix = &matrices[shell.bone];
            for (limb, points) in self.limbs.iter().enumerate() {
                if limb == shell.chain || self.hangs_on[limb] == Some(shell.named) {
                    continue;
                }
                let mut deepest = [0.0; SPARE + 1];
                for point in points {
                    let depth = shell.depth(back(matrix, places[*point]));
                    if depth > deepest[SPARE] {
                        deepest[SPARE] = depth;
                        deepest.sort_by(|a, b| b.total_cmp(a));
                    }
                }
                if deepest[SPARE] > 0.0 {
                    found([limb, shell.chain], deepest[SPARE], shell.named);
                }
            }
        }
    }
}

/// Where a point was before a turn and a move.
fn back(matrix: &Matrix, place: Point) -> Point {
    let way: Point = std::array::from_fn(|axis| place[axis] - matrix[axis][3]);
    std::array::from_fn(|axis| (0..3).map(|row| matrix[row][axis] * way[row]).sum())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::apply;

    fn close(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12)
    }

    #[test]
    fn a_ring_is_filled_from_both_sides() {
        let mut radii = [None; AROUND];
        assert!(filled(&radii).is_none());
        radii[0] = Some(1.0);
        assert!(filled(&radii).is_some_and(|full| close(&full, &[1.0; AROUND])));
        radii[4] = Some(3.0);
        let full = filled(&radii).unwrap_or_default();
        assert!(close(&full[..5], &[1.0, 1.5, 2.0, 2.5, 3.0]));
    }

    #[test]
    fn back_undoes_a_move() {
        let matrix = [
            [0.0, -1.0, 0.0, 4.0],
            [1.0, 0.0, 0.0, 5.0],
            [0.0, 0.0, 1.0, 6.0],
        ];
        let place = back(&matrix, apply(&matrix, [1.0, 2.0, 3.0]));
        assert!(close(&place, &[1.0, 2.0, 3.0]));
    }
}
