// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Bodies and what they wear, with all their poses: from a `.glb` as a modelling program
//! exports it, or from finished model files.

use crate::{
    clips::{Clip, Place, UNMOVED, turned},
    dressed::Point,
    glb::{
        BYTE, BYTE_SHARE, FLOAT, Glb, LONG, Node, SHORT, SHORT_SHARE, SIGNED_BYTE_SHARE,
        SIGNED_SHORT_SHARE, unit,
    },
    model::tidy,
    rig::Rig,
    view_file::{Result, as_object, bounded, field},
};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use tilewright_render_resources::{MAXIMUM_MODEL_BONES, Model, ModelKind};

/// Most points of a file.
const MAXIMUM_POINTS: usize = 1 << 18;
/// Most triangles of a file.
const MAXIMUM_TRIANGLES: usize = 1 << 19;
/// Most meshes of a file.
const MAXIMUM_MESHES: usize = 256;
/// Most points in all moments together.
const MAXIMUM_PLACES: usize = 1 << 27;
/// Most moments of all movements together.
const MAXIMUM_MOMENTS: usize = 1 << 14;
/// Most other shapes of a mesh that count at one key.
const MAXIMUM_SHAPES: usize = 64;
/// Most nodes that move a point.
const MAXIMUM_NODES: usize = 1_024;
/// How many bones may hold a point here. A finished file allows four of them.
const HOLDERS: usize = 8;
pub const FILE_HOLDERS: usize = 4;
/// How far the weights of a point may be from 1 together.
const NEAR: f64 = 0.01;
/// Moments that lie nearer to each other are one.
const SAME_MOMENT: f64 = 1e-4;
/// Between keys that are farther apart than this, in seconds, more moments are looked at. A
/// finished file usually has as many poses.
const LONG_GAP: f64 = 1.0 / 12.0;
/// Longest clip.
const MAXIMUM_SECONDS: f64 = 3_600.0;
/// Nothing may be farther away than this, in metres.
const FAR: f64 = 1e6;

/// Farther than this, in degrees, nothing is halved.
pub const MOST_HALVED: f64 = 170.0;

/// Three rows: a turn, and a move in metres.
pub type Matrix = [[f64; 4]; 3];

pub type Object = Map<String, Value>;

pub fn apply(matrix: &Matrix, [x, y, z]: Point) -> Point {
    matrix.map(|[a, b, c, shift]| a * x + b * y + c * z + shift)
}

/// The bones that hold a point, and how much. A share of 0 ends the list.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    bones: [u8; HOLDERS],
    shares: [f64; HOLDERS],
}

impl Held {
    pub fn all(&self) -> impl Iterator<Item = (usize, f64)> + '_ {
        let shares = self.shares.iter().copied();
        let bones = self.bones.iter().map(|bone| usize::from(*bone));
        bones.zip(shares).filter(|(_, share)| *share > 0.0)
    }

    /// Where a place at rest is moved to.
    pub fn moved(&self, matrices: &[Matrix], place: Point) -> Point {
        let mut sum = [0.0; 3];
        for (bone, share) in self.all() {
            let moved = apply(&matrices[bone], place);
            for (sum, part) in sum.iter_mut().zip(moved) {
                *sum += share * part;
            }
        }
        sum
    }

    /// Gives other bones the points that these hold.
    pub fn given(&self, to: impl Fn(usize) -> usize) -> Self {
        let mut given = Self::default();
        for (bone, share) in self.all() {
            given.give(to(bone), share);
        }
        given
    }

    /// Lets a helper take what two bones share: twice the smaller part, from both as much.
    pub fn help(&self, [helper, lower, upper]: [usize; 3]) -> Self {
        let much = |bone: usize| {
            let own = self.all().find(|(other, _)| *other == bone);
            own.map_or(0.0, |(_, share)| share)
        };
        let shared = much(lower).min(much(upper));
        let mut made = Self::default();
        for (bone, share) in self.all() {
            let part = if [lower, upper].contains(&bone) {
                shared
            } else {
                0.0
            };
            // One of the two has nothing left, so there is room for the helper.
            made.give(bone, share - part);
        }
        made.give(helper, 2.0 * shared);
        made
    }

    fn give(&mut self, bone: usize, share: f64) {
        let Some(number) = u8::try_from(bone).ok().filter(|_| share > 0.0) else {
            return;
        };
        let known = |at: &usize| self.shares[*at] > 0.0 && self.bones[*at] == number;
        let free = |at: &usize| self.shares[*at] <= 0.0;
        let slot = (0..HOLDERS).find(known).or((0..HOLDERS).find(free));
        if let Some(slot) = slot {
            self.bones[slot] = number;
            self.shares[slot] += share;
        }
    }

    /// Only those that hold most, as many as a finished file allows. None if there are not
    /// more. Of two that hold as much, the first in the file stays.
    pub fn fewer(&self) -> Option<Self> {
        let mut slots: Vec<_> = (0..HOLDERS).filter(|at| self.shares[*at] > 0.0).collect();
        if slots.len() <= FILE_HOLDERS {
            return None;
        }
        slots.sort_by(|a, b| self.shares[*b].total_cmp(&self.shares[*a]));
        slots.truncate(FILE_HOLDERS);
        let sum: f64 = slots.iter().map(|slot| self.shares[*slot]).sum();
        let mut held = Self::default();
        for (to, from) in slots.into_iter().enumerate() {
            held.bones[to] = self.bones[from];
            held.shares[to] = self.shares[from] / sum;
        }
        Some(held)
    }
}

pub struct Bone {
    pub name: String,
    /// Where it is at rest.
    pub place: Point,
}

pub struct Mesh {
    pub name: String,
    /// Where its points are at rest.
    pub places: Vec<Point>,
    /// Which way they face at rest, of length one.
    pub facings: Vec<Point>,
    /// None if another program moved the points: then each moment has a shape of its own.
    pub held: Option<Vec<Held>>,
    pub triangles: Vec<[usize; 3]>,
    /// Whether this is the skin that clothes lie on.
    pub skin: bool,
    /// How far each of its other shapes is from the first.
    shapes: Vec<Vec<Point>>,
    node: usize,
    /// Where its node stands while nothing moves. Bones do not follow it.
    stand: Matrix,
}

/// Takes away the entries that are not marked.
fn keep<T>(list: &mut Vec<T>, marked: &[bool]) {
    let mut marks = marked.iter();
    list.retain(|_| marks.next().is_some_and(|mark| *mark));
}

impl Mesh {
    /// Takes away the points without a triangle. Nobody sees them, and modelling programs
    /// leave some behind.
    fn drop_loose_points(&mut self) {
        let mut used = vec![false; self.places.len()];
        for corner in self.triangles.iter().flatten() {
            used[*corner] = true;
        }
        let mut next = 0;
        let numbers: Vec<_> = used
            .iter()
            .map(|used| {
                next += usize::from(*used);
                next.saturating_sub(1)
            })
            .collect();
        for corner in self.triangles.iter_mut().flatten() {
            *corner = numbers[*corner];
        }
        keep(&mut self.places, &used);
        keep(&mut self.facings, &used);
        if let Some(held) = &mut self.held {
            keep(held, &used);
        }
        for shape in &mut self.shapes {
            keep(shape, &used);
        }
    }

    /// Where a point is at rest, and which way it faces.
    pub fn at_rest(&self, point: usize) -> (Point, Point) {
        let (place, facing) = (self.places[point], self.facings[point]);
        if self.held.is_some() {
            return (place, facing);
        }
        let turned = self.stand.map(|[a, b, c, _]| [a, b, c, 0.0]);
        (apply(&self.stand, place), apply(&turned, facing))
    }
}

pub struct Movement {
    pub name: String,
    /// In seconds, as the file counts them. There is at least one.
    pub moments: Vec<f64>,
    /// Whether something in it stays as it is from one key to the next.
    pub steps: bool,
}

enum Moves {
    Clips {
        nodes: Vec<Node>,
        /// The nodes that move something, each after the one it hangs on.
        order: Vec<usize>,
        joints: Vec<(usize, Place)>,
        clips: Vec<Clip>,
        /// The bones that were added at the end: which bone each halves, the parent of both,
        /// and where it rests.
        helpers: Vec<([usize; 2], Point)>,
    },
    /// The matrices of each pose, movement by movement.
    Poses(Vec<Vec<Vec<Matrix>>>),
}

pub struct Figure {
    pub bones: Vec<Bone>,
    pub meshes: Vec<Mesh>,
    pub movements: Vec<Movement>,
    moves: Moves,
}

/// Everything at one moment.
pub struct Pose {
    /// For each bone, from rest.
    pub matrices: Vec<Matrix>,
    /// For each mesh that no bones hold: its own place, and which shapes count.
    own: Vec<Option<Own>>,
}

type Own = (Matrix, Vec<(usize, f64)>);

/// Half way between two bones that rest at one place and have moved from there. None near half
/// a turn, where a little more would let it jump to the other side.
pub fn half_way(upper: Place, lower: Place, place: Point) -> Option<Place> {
    let [x, y, z, w] = upper.back().after(lower).turn;
    if w.abs() < (MOST_HALVED / 2.0).to_radians().cos() {
        return None;
    }
    let half = unit([x, y, z, w + 1.0_f64.copysign(w)])?;
    let turn = Place {
        turn: half,
        ..UNMOVED
    };
    let turn = Place {
        turn: upper.turn,
        ..UNMOVED
    }
    .after(turn)
    .turn;
    let there = Place { turn, ..UNMOVED };
    let to = lower.after(at(place)).shift;
    let from = there.after(at(place)).shift;
    Some(Place {
        turn,
        shift: std::array::from_fn(|axis| to[axis] - from[axis]),
    })
}

/// A move without a turn.
fn at(shift: Point) -> Place {
    Place { shift, ..UNMOVED }
}

/// Where nodes are in the scene. `own` says where each is from the one it hangs on.
fn stand(nodes: &[Node], order: &[usize], own: impl Fn(usize) -> Place) -> Vec<Place> {
    let mut places = vec![UNMOVED; nodes.len()];
    for node in order {
        let own = own(*node);
        let parent = nodes[*node].parent;
        places[*node] = parent.map_or(own, |parent| places[parent].after(own));
    }
    places
}

fn matrix(place: Place) -> Matrix {
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let [x, y, z] = axes.map(|axis| turned(place.turn, axis));
    std::array::from_fn(|row| [x[row], y[row], z[row], place.shift[row]])
}

fn facing(place: Point, context: &str) -> Result<Point> {
    let length = place.iter().map(|part| part * part).sum::<f64>().sqrt();
    if length < 1e-6 {
        return Err(format!("{context}: a point faces nowhere (NORMAL is 0)"));
    }
    Ok(place.map(|part| part / length))
}

fn count(meshes: &[Mesh]) -> usize {
    meshes.iter().map(|mesh| mesh.places.len()).sum()
}

/// Refuses what would take too long.
fn bounds(meshes: &[Mesh], movements: &[Movement]) -> Result<()> {
    let points = count(meshes);
    let moments: usize = movements
        .iter()
        .map(|movement| movement.moments.len())
        .sum();
    if points == 0 || moments == 0 {
        return Err("there are no points or no movements".to_owned());
    }
    if moments > MAXIMUM_MOMENTS || points.saturating_mul(moments) > MAXIMUM_PLACES {
        return Err(format!(
            "{points} points in {moments} moments are too many; at most {MAXIMUM_MOMENTS} \
             moments, and {MAXIMUM_PLACES} points in all of them together"
        ));
    }
    Ok(())
}

impl Figure {
    /// Reads the bones, the movements and the meshes that hang on the skeleton, or only the
    /// meshes named in `wanted`.
    pub fn of_glb(bytes: &[u8], wanted: Option<&[String]>) -> Result<Self> {
        let glb = Glb::parse(bytes)?;
        let nodes = glb.nodes()?;
        let (joints, matrices) = glb.skin()?;
        if joints.len() > MAXIMUM_MODEL_BONES {
            return Err(format!("more than {MAXIMUM_MODEL_BONES} bones"));
        }
        let mut bones: Vec<Bone> = Vec::new();
        let mut known = HashSet::new();
        for (node, matrix) in joints.iter().zip(&matrices) {
            let name = tidy(glb.name("nodes", *node)?);
            if !known.insert(name.clone()) {
                return Err(format!("two bones are called \"{name}\""));
            }
            let back = Place::of_matrix(matrix)
                .ok_or_else(|| format!("bone \"{name}\" is scaled or stretched at rest"))?;
            bones.push(Bone {
                name,
                place: back.back().shift,
            });
        }
        let mut meshes = read_meshes(&glb, bones.len(), wanted)?;
        let mut order = BTreeSet::new();
        let hung = meshes.iter().filter(|mesh| mesh.held.is_none());
        for node in joints.iter().copied().chain(hung.map(|mesh| mesh.node)) {
            let way = std::iter::successors(Some(node), |node| nodes[*node].parent);
            let way: Vec<_> = way.take(MAXIMUM_NODES + 1).collect();
            // Those that hang on nothing first, and each after the one that it hangs on.
            order.extend(way.iter().rev().copied().enumerate());
            if order.len() > MAXIMUM_NODES {
                return Err(format!(
                    "the bones, the meshes and what they hang on are more than {MAXIMUM_NODES} nodes"
                ));
            }
        }
        if let Some((_, node)) = order.iter().find(|(_, node)| nodes[*node].is_scaled()) {
            let name = glb.name("nodes", *node).unwrap_or("without a name");
            return Err(format!(
                "node {node} (\"{name}\") is scaled; apply its scale before the export"
            ));
        }
        let order: Vec<_> = order.into_iter().map(|(_, node)| node).collect();
        let rest = stand(&nodes, &order, |node| Place {
            turn: nodes[node].turn,
            shift: nodes[node].shift,
        });
        for mesh in &mut meshes {
            mesh.stand = matrix(rest[mesh.node]);
        }
        let (movements, clips) = read_clips(&glb, &meshes)?;
        bounds(&meshes, &movements)?;
        let backs = matrices.iter().filter_map(Place::of_matrix);
        Ok(Self {
            bones,
            meshes,
            movements,
            moves: Moves::Clips {
                nodes,
                order,
                joints: joints.into_iter().zip(backs).collect(),
                clips,
                helpers: Vec::new(),
            },
        })
    }

    /// Of a finished body and the pieces it wears. `scale` is how many tile sides a metre is.
    pub fn of_models(models: &[(String, Model)], scale: f64) -> Result<Self> {
        let mut bodies = models
            .iter()
            .filter(|(_, model)| model.kind() == ModelKind::Body);
        let (Some((_, body)), None) = (bodies.next(), bodies.next()) else {
            return Err("name one body, and the pieces that it wears".to_owned());
        };
        let metres = |place: [i16; 3], grid: u8| {
            place.map(|part| f64::from(part) / f64::from(1_u32 << grid) / scale)
        };
        let bones = body.bones().iter().map(|bone| Bone {
            name: bone.name.clone(),
            place: metres(bone.place, body.grid()),
        });
        let mut meshes = Vec::new();
        for (name, model) in models {
            if model.kind() != ModelKind::Body {
                model
                    .fits(body)
                    .map_err(|error| format!("{name}: {error}"))?;
            }
            let places = (0..model.point_count()).filter_map(|number| model.point(number));
            let (places, facings): (Vec<_>, Vec<_>) = places
                .map(|point| {
                    (
                        metres(point.place, model.grid()),
                        point.facing.map(f64::from),
                    )
                })
                .unzip();
            if places.is_empty() {
                continue;
            }
            let held = (0..model.point_count()).filter_map(|number| model.weights(number));
            let held = held.map(|weights| {
                let mut held = Held::default();
                held.bones[..4].copy_from_slice(&weights.bones);
                for (share, whole) in held.shares.iter_mut().zip(weights.shares) {
                    *share = f64::from(whole) / 255.0;
                }
                held
            });
            let corners: Vec<_> = model.corners().map(usize::from).collect();
            let mut mesh = Mesh {
                name: name.clone(),
                places,
                facings: facings
                    .into_iter()
                    .map(|toward| facing(toward, name))
                    .collect::<Result<_>>()?,
                held: Some(held.collect()),
                triangles: corners
                    .chunks_exact(3)
                    .map(|three| [three[0], three[1], three[2]])
                    .collect(),
                skin: false,
                shapes: Vec::new(),
                node: 0,
                stand: matrix(UNMOVED),
            };
            mesh.drop_loose_points();
            meshes.push(mesh);
        }
        let mut poses = 0..body.pose_count();
        let mut moves = Vec::new();
        let mut movements = Vec::new();
        for movement in body.movements() {
            let spans = movement
                .poses
                .saturating_sub(u16::from(movement.stops))
                .max(1);
            let step = f64::from(movement.millis) / 1_000.0 / f64::from(spans);
            movements.push(Movement {
                name: movement.name.clone(),
                moments: (0..movement.poses)
                    .map(|pose| f64::from(pose) * step)
                    .collect(),
                steps: true,
            });
            let poses = poses.by_ref().take(usize::from(movement.poses));
            let poses = poses
                .filter_map(|pose| body.matrices(pose))
                .map(|matrices| {
                    let metres = |row: [f32; 4]| {
                        let [a, b, c, shift] = row.map(f64::from);
                        [a, b, c, shift / scale]
                    };
                    matrices
                        .into_iter()
                        .map(|matrix| matrix.map(metres))
                        .collect()
                });
            moves.push(poses.collect());
        }
        bounds(&meshes, &movements)?;
        Ok(Self {
            bones: bones.collect(),
            meshes,
            movements,
            moves: Moves::Poses(moves),
        })
    }

    /// Whether the original, which is moved at every moment of this figure, is too much.
    pub fn bounds_with(&self, original: &Self) -> Result<()> {
        bounds(&original.meshes, &self.movements).map_err(|error| format!("the original: {error}"))
    }

    /// From the lowest point at rest to the highest, in metres.
    pub fn height<'a>(&'a self) -> f64 {
        let points =
            |mesh: &'a Mesh| (0..mesh.places.len()).map(move |point| mesh.at_rest(point).0[1]);
        let nothing = (f64::INFINITY, f64::NEG_INFINITY);
        let (low, high) = (self.meshes.iter().flat_map(points))
            .fold(nothing, |(low, high), up| (low.min(up), high.max(up)));
        high - low
    }

    /// Gives an original the helpers that a figure made from it has, so that both are held in
    /// the same way.
    pub fn add_helpers(&mut self, rig: &Rig, figure: &Self) {
        let has = |bones: &[Bone], name: &str| bones.iter().position(|bone| bone.name == name);
        for three in rig.helpers() {
            let [name, lower, upper] = three.map(|bone| rig.bones[bone].name.as_str());
            if has(&figure.bones, name).is_none() || has(&self.bones, name).is_some() {
                continue;
            }
            let (Some(lower), Some(upper)) = (has(&self.bones, lower), has(&self.bones, upper))
            else {
                continue;
            };
            let Moves::Clips { helpers, .. } = &mut self.moves else {
                return;
            };
            let (place, helper) = (self.bones[lower].place, self.bones.len());
            helpers.push(([lower, upper], place));
            self.bones.push(Bone {
                name: name.to_owned(),
                place,
            });
            let held = self.meshes.iter_mut().filter_map(|mesh| mesh.held.as_mut());
            for held in held.flatten() {
                *held = held.help([helper, lower, upper]);
            }
        }
    }

    /// Whether it is of model files. These look towards negative z.
    pub fn is_finished(&self) -> bool {
        matches!(self.moves, Moves::Poses(_))
    }

    /// Marks the meshes that are skin. All others are clothes then.
    pub fn mark_skin(&mut self, names: &[String]) -> Result<()> {
        for name in names {
            let mut found = false;
            for mesh in self.meshes.iter_mut().filter(|mesh| mesh.name == *name) {
                (mesh.skin, found) = (true, true);
            }
            if !found {
                return Err(format!("--skin: there is no mesh \"{name}\""));
            }
        }
        Ok(())
    }

    pub fn point_count(&self) -> usize {
        count(&self.meshes)
    }

    pub fn moment_count(&self) -> usize {
        let moments = self.movements.iter().map(|movement| movement.moments.len());
        moments.sum()
    }

    /// The pose of a moment of a movement, by their numbers.
    pub fn pose(&self, movement: usize, moment: usize) -> Pose {
        match &self.moves {
            Moves::Clips { .. } => self.pose_at(movement, self.movements[movement].moments[moment]),
            Moves::Poses(poses) => Pose {
                matrices: poses[movement][moment].clone(),
                own: self.meshes.iter().map(|_| None).collect(),
            },
        }
    }

    /// The pose of a movement at a time, before its first key the first one. Finished files
    /// have nothing between their poses, so there it is the last one before.
    pub fn pose_at(&self, movement: usize, seconds: f64) -> Pose {
        let Moves::Clips {
            nodes,
            order,
            joints,
            clips,
            helpers,
        } = &self.moves
        else {
            let moments = &self.movements[movement].moments;
            let next = moments.partition_point(|moment| *moment <= seconds + SAME_MOMENT);
            return self.pose(movement, next.saturating_sub(1));
        };
        let clip = &clips[movement];
        let places = stand(nodes, order, |node| clip.place(node, nodes[node], seconds));
        let own = self.meshes.iter().map(|mesh| {
            let shapes = clip
                .tracks
                .get(&mesh.node)
                .and_then(|tracks| tracks.shapes.as_ref());
            let shapes = shapes.map_or(Vec::new(), |shapes| shapes.at(seconds));
            mesh.held
                .is_none()
                .then(|| (matrix(places[mesh.node]), shapes))
        });
        let moved = joints.iter().map(|(node, back)| places[*node].after(*back));
        let mut moved: Vec<_> = moved.collect();
        for ([lower, upper], place) in helpers {
            let (lower, upper) = (moved[*lower], moved[*upper]);
            // Near half a turn nobody makes such a helper.
            moved.push(half_way(upper, lower, *place).unwrap_or(lower));
        }
        Pose {
            matrices: moved.into_iter().map(matrix).collect(),
            own: own.collect(),
        }
    }
}

impl Movement {
    pub fn end(&self) -> f64 {
        self.moments.last().copied().unwrap_or(0.0)
    }
}

impl Pose {
    /// Whether every bone is at a place that one can count with.
    pub fn is_sound(&self) -> bool {
        let own = self.own.iter().flatten().map(|(matrix, _)| matrix);
        let shifts = self.matrices.iter().chain(own).flatten().map(|row| row[3]);
        // A number without a value is not below anything.
        shifts.map(f64::abs).all(|shift| shift < FAR)
    }

    /// Where a point of a mesh is.
    pub fn place(&self, meshes: &[Mesh], mesh: usize, point: usize) -> Point {
        let shape = &meshes[mesh];
        let mut place = shape.places[point];
        match (&shape.held, &self.own[mesh]) {
            (Some(held), _) => held[point].moved(&self.matrices, place),
            (None, Some((matrix, shapes))) => {
                for (number, much) in shapes {
                    for (part, way) in place.iter_mut().zip(shape.shapes[*number][point]) {
                        *part += much * way;
                    }
                }
                apply(matrix, place)
            }
            (None, None) => place,
        }
    }
}

/// The moments of a clip, by their number of ticks.
#[derive(Default)]
pub struct Moments(pub BTreeMap<u64, f64>);

impl Moments {
    /// Adds the times of keys, and what lies between them where it is long.
    pub fn add(&mut self, times: &[f64], steps: bool) -> Result<()> {
        for (number, time) in times.iter().enumerate() {
            self.put(*time)?;
            let gap = times.get(number + 1).map_or(0.0, |next| next - time);
            let mut next = LONG_GAP;
            while !steps && next < gap - SAME_MOMENT {
                self.put(time + next)?;
                next += LONG_GAP;
            }
        }
        Ok(())
    }

    fn put(&mut self, time: f64) -> Result<()> {
        // Never below 0, and too large ones become the largest.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let tick = (time / SAME_MOMENT).round() as u64;
        self.0.entry(tick).or_insert(time);
        if self.0.len() > MAXIMUM_MOMENTS || time > MAXIMUM_SECONDS {
            return Err(format!(
                "a clip is too long; at most {MAXIMUM_MOMENTS} moments and {MAXIMUM_SECONDS} \
                 seconds"
            ));
        }
        Ok(())
    }
}

/// All clips of the file, each with the moments that have keys.
fn read_clips(glb: &Glb, meshes: &[Mesh]) -> Result<(Vec<Movement>, Vec<Clip>)> {
    let mut movements: Vec<Movement> = Vec::new();
    let mut clips = Vec::new();
    let mut all = 0;
    for (number, animation) in glb.list("animations")?.iter().enumerate() {
        let raw = glb.name("animations", number)?;
        let (name, context) = (tidy(raw), format!("clip \"{raw}\""));
        if movements.iter().any(|movement| movement.name == name) {
            return Err(format!("two clips are called \"{name}\""));
        }
        let animation = as_object(animation, &context)?;
        let clip = Clip::read(glb, animation, raw, None, &context)?;
        let mut moments = Moments::default();
        let mut steps = false;
        for (node, tracks) in &clip.tracks {
            for track in [&tracks.shift, &tracks.turn].into_iter().flatten() {
                moments.add(&track.times, track.steps)?;
                steps |= track.steps;
            }
            let Some(shapes) = &tracks.shapes else {
                continue;
            };
            moments.add(&shapes.times, shapes.steps)?;
            steps |= shapes.steps;
            if shapes.most() > MAXIMUM_SHAPES {
                return Err(format!(
                    "{context}: more than {MAXIMUM_SHAPES} shapes of a mesh count at one key"
                ));
            }
            for mesh in meshes.iter().filter(|mesh| mesh.node == *node) {
                if shapes.count() != mesh.shapes.len() {
                    return Err(format!(
                        "{context}: not one weight for each shape of mesh \"{}\"",
                        mesh.name
                    ));
                }
            }
        }
        // A clip that changes nothing still is one moment.
        moments.add(&[clip.start], true)?;
        let moments: Vec<_> = moments.0.into_values().collect();
        // Each clip has one, so there are not too many clips either.
        all += moments.len();
        if all > MAXIMUM_MOMENTS {
            return Err(format!("more than {MAXIMUM_MOMENTS} moments in all clips"));
        }
        movements.push(Movement {
            name,
            moments,
            steps,
        });
        clips.push(clip);
    }
    Ok((movements, clips))
}

fn read_meshes(glb: &Glb, bones: usize, wanted: Option<&[String]>) -> Result<Vec<Mesh>> {
    let mut meshes: Vec<Mesh> = Vec::new();
    for (number, value) in glb.list("nodes")?.iter().enumerate() {
        let node = as_object(value, "a node")?;
        let Some(mesh) = node.get("mesh") else {
            continue;
        };
        let name = glb.name("nodes", number)?;
        let context = format!("mesh \"{name}\"");
        if wanted.is_some_and(|wanted| !wanted.iter().any(|wanted| wanted == name)) {
            continue;
        }
        let mesh: usize = bounded(mesh, &context)?;
        let mesh = glb.list("meshes")?.get(mesh);
        let primitives = mesh
            .and_then(|mesh| mesh.get("primitives"))
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{context} has no shapes"))?;
        let on_bones = node.contains_key("skin");
        let mut read = Mesh {
            name: name.to_owned(),
            places: Vec::new(),
            facings: Vec::new(),
            held: on_bones.then(Vec::new),
            triangles: Vec::new(),
            skin: false,
            shapes: Vec::new(),
            node: number,
            stand: matrix(UNMOVED),
        };
        for primitive in primitives {
            read_part(
                glb,
                as_object(primitive, &context)?,
                bones,
                &mut read,
                &context,
            )?;
            let triangles: usize = meshes.iter().map(|mesh| mesh.triangles.len()).sum();
            let points: usize = meshes.iter().map(|mesh| mesh.places.len()).sum();
            if points + read.places.len() > MAXIMUM_POINTS
                || triangles + read.triangles.len() > MAXIMUM_TRIANGLES
            {
                return Err(format!(
                    "more than {MAXIMUM_POINTS} points or {MAXIMUM_TRIANGLES} triangles"
                ));
            }
        }
        read.drop_loose_points();
        meshes.push(read);
        if meshes.len() > MAXIMUM_MESHES {
            return Err(format!("more than {MAXIMUM_MESHES} meshes"));
        }
    }
    let has = |name: &&String| !meshes.iter().any(|mesh| mesh.name == **name);
    if let Some(name) = wanted.into_iter().flatten().find(has) {
        return Err(format!("the .glb has no mesh \"{name}\""));
    }
    Ok(meshes)
}

/// Which bones hold the points of a primitive, and how much.
pub fn read_held(
    glb: &Glb,
    attributes: &Object,
    count: usize,
    bones: usize,
    context: &str,
) -> Result<Vec<Held>> {
    let mut held = vec![Held::default(); count];
    for set in 0.. {
        let (joints, weights) = (format!("JOINTS_{set}"), format!("WEIGHTS_{set}"));
        if set > 0 && !attributes.contains_key(&joints) && !attributes.contains_key(&weights) {
            break;
        }
        let number = |key: &str| bounded(field(attributes, key, context)?, context);
        let joints = glb.accessor::<4>(number(&joints)?, &["VEC4"], &[BYTE, SHORT])?;
        let formats = [FLOAT, BYTE_SHARE, SHORT_SHARE];
        let weights = glb.accessor::<4>(number(&weights)?, &["VEC4"], &formats)?;
        if joints.len() != count || weights.len() != count {
            return Err(format!("{context}: not the same number of everything"));
        }
        for ((held, joints), weights) in held.iter_mut().zip(joints).zip(weights) {
            for (joint, share) in joints.into_iter().zip(weights) {
                held.add(joint, share, bones, context)?;
            }
        }
    }
    for held in &mut held {
        let sum: f64 = held.shares.iter().sum();
        if (sum - 1.0).abs() > NEAR {
            return Err(format!(
                "{context}: the weights of a point make {sum:.3} and not 1"
            ));
        }
        held.shares = held.shares.map(|share| share / sum);
    }
    Ok(held)
}

/// Adds a primitive to a mesh.
fn read_part(
    glb: &Glb,
    primitive: &Object,
    bones: usize,
    mesh: &mut Mesh,
    context: &str,
) -> Result<()> {
    if primitive
        .get("mode")
        .is_some_and(|mode| mode.as_u64() != Some(4))
    {
        return Err(format!("{context} is not made of single triangles"));
    }
    let attributes = as_object(field(primitive, "attributes", context)?, context)?;
    let number = |object: &Object, key: &str| -> Result<usize> {
        bounded(field(object, key, context)?, context)
    };
    let facings = [FLOAT, SIGNED_BYTE_SHARE, SIGNED_SHORT_SHARE];
    let first = mesh.places.len();
    let places = glb.accessor::<3>(number(attributes, "POSITION")?, &["VEC3"], &[FLOAT])?;
    let normals = glb.accessor::<3>(number(attributes, "NORMAL")?, &["VEC3"], &facings)?;
    let uneven = || format!("{context}: not the same number of everything");
    if normals.len() != places.len() {
        return Err(uneven());
    }
    for normal in normals {
        mesh.facings.push(facing(normal, context)?);
    }
    let count = places.len();
    mesh.places.extend(places);
    if let Some(held) = &mut mesh.held {
        held.extend(read_held(glb, attributes, count, bones, context)?);
    }
    let targets = primitive.get("targets").map_or(Some(&[][..]), |targets| {
        targets.as_array().map(Vec::as_slice)
    });
    let targets = targets.ok_or_else(|| format!("{context}: its other shapes are no list"))?;
    if mesh.held.is_some() && !targets.is_empty() {
        return Err(format!(
            "{context} has other shapes and hangs on bones; export it with one of the two"
        ));
    }
    if first > 0 && targets.len() != mesh.shapes.len() {
        return Err(format!(
            "{context}: its parts do not have the same number of shapes"
        ));
    }
    mesh.shapes.resize_with(targets.len(), Vec::new);
    for (shape, target) in mesh.shapes.iter_mut().zip(targets) {
        let target = number(as_object(target, context)?, "POSITION")?;
        let ways = glb.accessor::<3>(target, &["VEC3"], &[FLOAT])?;
        if ways.len() != count {
            return Err(uneven());
        }
        shape.extend(ways);
    }
    let corners = glb.accessor::<1>(
        number(primitive, "indices")?,
        &["SCALAR"],
        &[BYTE, SHORT, LONG],
    )?;
    if !corners.len().is_multiple_of(3) {
        return Err(format!("{context} ends within a triangle"));
    }
    for three in corners.chunks_exact(3) {
        let mut triangle = [0; 3];
        for (slot, [corner]) in triangle.iter_mut().zip(three) {
            // A whole number of at most 32 bits.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let corner = *corner as usize;
            if corner >= count {
                return Err(format!("{context}: there is no point {corner}"));
            }
            *slot = first + corner;
        }
        mesh.triangles.push(triangle);
    }
    Ok(())
}

impl Held {
    /// Adds a bone. One that is there already gets more.
    fn add(&mut self, joint: f64, share: f64, bones: usize, context: &str) -> Result<()> {
        if share < 0.0 {
            return Err(format!("{context}: a weight is below 0"));
        }
        if share == 0.0 {
            return Ok(());
        }
        // A whole number of at most 16 bits.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let joint = joint as usize;
        let bone = u8::try_from(joint).ok().filter(|_| joint < bones);
        let bone = bone.ok_or_else(|| format!("{context}: there is no bone {joint}"))?;
        let used = self.shares.iter().take_while(|share| **share > 0.0).count();
        let slot = self.bones[..used].iter().position(|known| *known == bone);
        let slot = slot.unwrap_or(used);
        if slot == HOLDERS {
            return Err(format!("{context}: more than {HOLDERS} bones hold a point"));
        }
        self.bones[slot] = bone;
        self.shares[slot] += share;
        Ok(())
    }
}
