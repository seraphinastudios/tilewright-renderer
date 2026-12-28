// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Turns and moves, and the clips of a `.glb` that change them.

use crate::{
    glb::{BYTE_SHARE, FLOAT, Glb, Node, SHORT_SHARE, SIGNED_BYTE_SHARE, SIGNED_SHORT_SHARE, unit},
    view_file::{Result, as_object, bounded, field},
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// How far a matrix may be from one that only turns and moves.
const NEAR: f64 = 0.01;

type Object = Map<String, Value>;

/// A turn and then a move, both of length one to one.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub turn: [f64; 4],
    pub shift: [f64; 3],
}

/// Neither turned nor moved.
pub const UNMOVED: Place = Place {
    turn: [0.0, 0.0, 0.0, 1.0],
    shift: [0.0; 3],
};

pub fn turned(turn: [f64; 4], place: [f64; 3]) -> [f64; 3] {
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let axis = [turn[0], turn[1], turn[2]];
    let once = cross(axis, place).map(|part| 2.0 * part);
    let twice = cross(axis, once);
    std::array::from_fn(|at| place[at] + turn[3] * once[at] + twice[at])
}

impl Place {
    /// First `other`, then this.
    pub fn after(self, other: Self) -> Self {
        let ([ax, ay, az, aw], [bx, by, bz, bw]) = (self.turn, other.turn);
        let shift = turned(self.turn, other.shift);
        Self {
            turn: [
                aw * bx + ax * bw + ay * bz - az * by,
                aw * by - ax * bz + ay * bw + az * bx,
                aw * bz + ax * by - ay * bx + az * bw,
                aw * bw - ax * bx - ay * by - az * bz,
            ],
            shift: std::array::from_fn(|axis| shift[axis] + self.shift[axis]),
        }
    }

    pub fn back(self) -> Self {
        let [x, y, z, w] = self.turn;
        let turn = [-x, -y, -z, w];
        Self {
            turn,
            shift: turned(turn, self.shift.map(|part| -part)),
        }
    }

    /// Of a matrix column by column, if it only turns and moves.
    pub fn of_matrix(m: &[f64; 16]) -> Option<Self> {
        // The largest of the four gives the others without loss.
        let trace = m[0] + m[5] + m[10];
        let sizes = [
            1.0 + 2.0 * m[0] - trace,
            1.0 + 2.0 * m[5] - trace,
            1.0 + 2.0 * m[10] - trace,
            1.0 + trace,
        ];
        let largest = (0..4).max_by(|a, b| sizes[*a].total_cmp(&sizes[*b]))?;
        let turn = unit(match largest {
            0 => [sizes[0], m[1] + m[4], m[2] + m[8], m[6] - m[9]],
            1 => [m[1] + m[4], sizes[1], m[6] + m[9], m[8] - m[2]],
            2 => [m[2] + m[8], m[6] + m[9], sizes[2], m[1] - m[4]],
            _ => [m[6] - m[9], m[8] - m[2], m[1] - m[4], sizes[3]],
        })?;
        for (column, axis) in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]
            .into_iter()
            .enumerate()
        {
            for (row, part) in turned(turn, axis).into_iter().enumerate() {
                if (part - m[4 * column + row]).abs() > NEAR {
                    return None;
                }
            }
        }
        Some(Self {
            turn,
            shift: [m[12], m[13], m[14]],
        })
    }
}

/// Between two turns, the short way and at an even speed. Halving needs no sine,
/// so every machine makes the same file.
fn between(mut from: [f64; 4], mut to: [f64; 4], mut share: f64) -> [f64; 4] {
    let along: f64 = from.iter().zip(to).map(|(a, b)| a * b).sum();
    if along < 0.0 {
        to = to.map(|part| -part);
    }
    let mix = |from: [f64; 4], to: [f64; 4], share: f64| {
        let mixed = std::array::from_fn(|at| from[at] * (1.0 - share) + to[at] * share);
        unit(mixed).unwrap_or(from)
    };
    for _ in 0..8 {
        let middle = mix(from, to, 0.5);
        if share < 0.5 {
            to = middle;
            share *= 2.0;
        } else {
            from = middle;
            share = share * 2.0 - 1.0;
        }
    }
    mix(from, to, share)
}

/// What one channel of a clip does to a node.
pub struct Track {
    pub times: Vec<f64>,
    /// Three numbers or four.
    values: Vec<[f64; 4]>,
    pub steps: bool,
}

/// The two keys around a time, and how far it is between them.
fn around(times: &[f64], steps: bool, time: f64) -> (usize, usize, f64) {
    // The times of a .glb are rounded, so a step may seem to come a little late.
    let reached = if steps { time + 1e-4 } else { time };
    let next = times.partition_point(|key| *key <= reached);
    let after = next.min(times.len() - 1);
    let before = next.saturating_sub(1);
    let span = times[after] - times[before];
    let share = if span > 0.0 && !steps {
        (time - times[before]) / span
    } else {
        0.0
    };
    (before, after, share)
}

impl Track {
    fn at(&self, time: f64) -> ([f64; 4], [f64; 4], f64) {
        let (before, after, share) = around(&self.times, self.steps, time);
        (self.values[before], self.values[after], share)
    }
}

/// How much each of the other shapes of a mesh (morph targets) counts.
pub struct Shapes {
    pub times: Vec<f64>,
    /// For each time one number for each shape.
    values: Vec<f64>,
    pub steps: bool,
}

impl Shapes {
    pub fn count(&self) -> usize {
        self.values.len() / self.times.len()
    }

    /// How many of them count at a key at most.
    pub fn most(&self) -> usize {
        let keys = self.values.chunks(self.count());
        let counts = keys.map(|key| key.iter().filter(|much| **much != 0.0).count());
        counts.max().unwrap_or(0)
    }

    /// The shapes that count at a time, and how much.
    pub fn at(&self, time: f64) -> Vec<(usize, f64)> {
        let (before, after, share) = around(&self.times, self.steps, time);
        let count = self.count();
        (0..count)
            .map(|shape| {
                let at = |key: usize| self.values[key * count + shape];
                (shape, at(before) * (1.0 - share) + at(after) * share)
            })
            .filter(|(_, much)| *much != 0.0)
            .collect()
    }
}

#[derive(Default)]
pub struct Tracks {
    pub shift: Option<Track>,
    pub turn: Option<Track>,
    pub shapes: Option<Shapes>,
}

pub struct Clip {
    /// For each node that moves.
    pub tracks: BTreeMap<usize, Tracks>,
    /// The times of its first key and its last.
    pub start: f64,
    pub end: f64,
}

impl Clip {
    /// Where a node is at a time, seen from the one it hangs on.
    pub fn place(&self, node: usize, rest: Node, time: f64) -> Place {
        let tracks = self.tracks.get(&node);
        let shift = tracks.and_then(|tracks| tracks.shift.as_ref());
        let turn = tracks.and_then(|tracks| tracks.turn.as_ref());
        Place {
            shift: shift.map_or(rest.shift, |track| {
                let (from, to, share) = track.at(time);
                std::array::from_fn(|axis| from[axis] * (1.0 - share) + to[axis] * share)
            }),
            turn: turn.map_or(rest.turn, |track| {
                let (from, to, share) = track.at(time);
                between(from, to, share)
            }),
        }
    }

    /// Reads an animation. If `bones` are given, only they may move: nodes that are a bone or
    /// above one. Without them a mesh may also change its shape.
    pub fn read(
        glb: &Glb,
        animation: &Object,
        name: &str,
        bones: Option<&[bool]>,
        context: &str,
    ) -> Result<Self> {
        let wrong = || format!("{context}: clip \"{name}\" is broken");
        let array = |key: &str| {
            animation
                .get(key)
                .and_then(Value::as_array)
                .ok_or_else(wrong)
        };
        let samplers = array("samplers")?;
        let mut clip = Clip {
            tracks: BTreeMap::new(),
            start: f64::INFINITY,
            end: 0.0,
        };
        for channel in array("channels")? {
            let target = channel.get("target").ok_or_else(wrong)?;
            let node: usize = bounded(target.get("node").ok_or_else(wrong)?, context)?;
            let part = target
                .get("path")
                .and_then(Value::as_str)
                .ok_or_else(wrong)?;
            let sampler: usize = bounded(channel.get("sampler").ok_or_else(wrong)?, context)?;
            let sampler = as_object(samplers.get(sampler).ok_or_else(wrong)?, context)?;
            if part == "weights" && bones.is_none() {
                let shapes = read_shapes(glb, sampler, context)?;
                clip.reach(&shapes.times);
                let slot = &mut clip.tracks.entry(node).or_default().shapes;
                if slot.replace(shapes).is_some() {
                    return Err(wrong());
                }
                continue;
            }
            let track = read_track(glb, sampler, part, context)?;
            if bones.is_some_and(|bones| bones.get(node) != Some(&true)) {
                return Err(format!(
                    "{context}: clip \"{name}\" moves node {node}, which holds no bone"
                ));
            }
            clip.reach(&track.times);
            let tracks = clip.tracks.entry(node).or_default();
            let slot = match part {
                "translation" => &mut tracks.shift,
                "rotation" => &mut tracks.turn,
                _ => {
                    let still = |row: &[f64; 4]| row[..3].iter().all(|s| (s - 1.0).abs() <= 1e-4);
                    if track.values.iter().all(still) {
                        continue;
                    }
                    let bone = glb.name("nodes", node).unwrap_or("without a name");
                    return Err(format!(
                        "{context}: clip \"{name}\" scales a bone, node {node} (\"{bone}\")"
                    ));
                }
            };
            if slot.replace(track).is_some() {
                return Err(wrong());
            }
        }
        // Without a channel there is no first key.
        clip.start = clip.start.min(clip.end);
        Ok(clip)
    }

    /// Begins no later and ends no sooner than these keys.
    fn reach(&mut self, times: &[f64]) {
        for time in times {
            self.start = self.start.min(*time);
            self.end = self.end.max(*time);
        }
    }
}

/// The times of a channel's keys, and whether it goes from one to the next in steps.
fn read_times(glb: &Glb, sampler: &Object, context: &str) -> Result<(Vec<f64>, bool)> {
    let steps = match sampler.get("interpolation").map(Value::as_str) {
        None | Some(Some("LINEAR")) => false,
        Some(Some("STEP")) => true,
        _ => {
            return Err(format!(
                "{context}: only straight and stepped keys can be read; bake the clip"
            ));
        }
    };
    let input = bounded(field(sampler, "input", context)?, context)?;
    let times: Vec<f64> = glb
        .accessor::<1>(input, &["SCALAR"], &[FLOAT])?
        .into_iter()
        .flatten()
        .collect();
    if times.is_empty() || times[0] < 0.0 || !times.windows(2).all(|pair| pair[0] < pair[1]) {
        return Err(out_of_order(context));
    }
    Ok((times, steps))
}

fn out_of_order(context: &str) -> String {
    format!("{context}: the keys of a clip are out of order")
}

fn read_shapes(glb: &Glb, sampler: &Object, context: &str) -> Result<Shapes> {
    let (times, steps) = read_times(glb, sampler, context)?;
    let output = bounded(field(sampler, "output", context)?, context)?;
    let formats = [
        FLOAT,
        BYTE_SHARE,
        SHORT_SHARE,
        SIGNED_BYTE_SHARE,
        SIGNED_SHORT_SHARE,
    ];
    let values: Vec<f64> = glb
        .accessor::<1>(output, &["SCALAR"], &formats)?
        .into_iter()
        .flatten()
        .collect();
    if values.is_empty() || !values.len().is_multiple_of(times.len()) {
        return Err(out_of_order(context));
    }
    Ok(Shapes {
        times,
        values,
        steps,
    })
}

fn read_track(glb: &Glb, sampler: &Object, part: &str, context: &str) -> Result<Track> {
    let kind = match part {
        "translation" | "scale" => "VEC3",
        "rotation" => "VEC4",
        _ => return Err(format!("{context}: \"{part}\" cannot be moved here")),
    };
    let (times, steps) = read_times(glb, sampler, context)?;
    let output = bounded(field(sampler, "output", context)?, context)?;
    let formats: &[_] = if part == "rotation" {
        &[FLOAT, SIGNED_BYTE_SHARE, SIGNED_SHORT_SHARE]
    } else {
        &[FLOAT]
    };
    let mut values = glb.accessor::<4>(output, &[kind], formats)?;
    if times.len() != values.len() {
        return Err(out_of_order(context));
    }
    if part == "rotation" {
        for value in &mut values {
            *value = unit(*value).ok_or_else(|| format!("{context}: a turn is nothing"))?;
        }
    }
    Ok(Track {
        times,
        values,
        steps,
    })
}
