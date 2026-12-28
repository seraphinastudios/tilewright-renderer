// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Finds the place on a body at rest that a point of another shape belongs to.

use crate::{
    dressed::{Point, cross, dot, less, scaled},
    figure::{Mesh, Pose, apply},
};
use std::{cell::Cell, collections::BTreeSet};

/// Farther than this from the original a point cannot be compared, in metres.
const REACH: f64 = 0.02;
/// A place that faces the other way counts as if it were this far off, times two.
const FACING: f64 = 0.01;
/// The inner side of cloth faces the skin. Where the skin below is this much nearer than
/// a place that faces the same way, the point is left out.
const INNER: f64 = 0.002;
/// Places that are so near to each other are as good as one.
const TOUCHING: f64 = 0.000_5;
const MOST_PLACES: usize = 16;
/// Most triangles that all searches together look at. A test would take long to get there.
const MOST_LOOKS: u32 = if cfg!(test) { 1 << 21 } else { 1 << 30 };
/// Most triangles in one box of the search.
const TOGETHER: usize = 4;

struct Face<'a> {
    places: [Point; 3],
    facings: [Point; 3],
    /// The mesh with its number, and which of its points these are.
    mesh: (usize, &'a Mesh),
    corners: [usize; 3],
}

/// What moves a place.
enum Tie {
    /// Bones, and how much each counts.
    Bones(Vec<(usize, f64)>),
    /// The points of a mesh without bones.
    Shape {
        mesh: usize,
        corners: [usize; 3],
        shares: Point,
        /// How far the point is from the place at rest.
        way: Point,
    },
}

struct Branch {
    low: Point,
    high: Point,
    /// Of the triangles from the first to the second.
    faces: (usize, usize),
    /// The two halves, if it has any.
    halves: Option<[usize; 2]>,
}

/// The shapes of a body.
pub struct Surface<'a> {
    faces: Vec<Face<'a>>,
    branches: Vec<Branch>,
    /// How many triangles may still be looked at. Only shapes that lie in a heap need more.
    looks: Cell<u32>,
}

/// The places that a point belongs to.
pub struct Near {
    /// Where an original has points at one place that hang on different bones, there is more
    /// than one.
    ties: Vec<Tie>,
    /// How far away the nearest is, in metres.
    pub distance: f64,
}

impl Near {
    /// How far a point is from where its place on the original would move it.
    pub fn off(&self, meshes: &[Mesh], pose: &Pose, rest: Point, place: Point) -> f64 {
        let off = |tie: &Tie| {
            let mut off = scaled(place, -1.0);
            let mut add = |part: Point, share: f64| {
                for (off, part) in off.iter_mut().zip(part) {
                    *off += share * part;
                }
            };
            match tie {
                Tie::Bones(held) => {
                    for (bone, share) in held {
                        add(apply(&pose.matrices[*bone], rest), *share);
                    }
                }
                Tie::Shape {
                    mesh,
                    corners,
                    shares,
                    way,
                } => {
                    for (corner, share) in corners.iter().zip(shares) {
                        add(pose.place(meshes, *mesh, *corner), *share);
                    }
                    add(*way, 1.0);
                }
            }
            dot(off, off).sqrt()
        };
        self.ties.iter().map(off).fold(f64::INFINITY, f64::min)
    }

    /// The bone that holds most of the nearest place, if bones hold it.
    pub fn bone(&self) -> Option<usize> {
        let Some(Tie::Bones(held)) = self.ties.first() else {
            return None;
        };
        let most = (held.iter()).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
        most.map(|(bone, _)| *bone)
    }
}

/// What moves a place on a triangle that belongs to a point: the bones, each once, or the
/// corners.
fn tie(face: &Face, shares: Point, point: Point) -> Tie {
    let Some(held) = &face.mesh.1.held else {
        return Tie::Shape {
            mesh: face.mesh.0,
            corners: face.corners,
            shares,
            way: less(point, mixed(face.places, shares)),
        };
    };
    let mut all: Vec<(usize, f64)> = Vec::new();
    for (corner, share) in face.corners.iter().zip(shares) {
        for (bone, part) in held[*corner].all().filter(|_| share > 0.0) {
            match all.iter_mut().find(|(known, _)| *known == bone) {
                Some((_, sum)) => *sum += share * part,
                None => all.push((bone, share * part)),
            }
        }
    }
    all.sort_by_key(|(bone, _)| *bone);
    Tie::Bones(all)
}

fn corners_that_count(tie: &Tie) -> BTreeSet<usize> {
    let Tie::Shape {
        corners, shares, ..
    } = tie
    else {
        return BTreeSet::new();
    };
    let counted = corners
        .iter()
        .zip(shares)
        .filter(|(_, share)| **share > 1e-6);
    counted.map(|(corner, _)| *corner).collect()
}

fn alike(one: &Tie, other: &Tie) -> bool {
    let (a, b) = match (one, other) {
        (Tie::Bones(a), Tie::Bones(b)) => (a, b),
        // Both sides of a slit are at one place at rest, but on different corners.
        (Tie::Shape { mesh: a, .. }, Tie::Shape { mesh: b, .. }) => {
            return a == b && corners_that_count(one) == corners_that_count(other);
        }
        _ => return false,
    };
    let much = |all: &[(usize, f64)], bone: usize| {
        all.iter()
            .find(|(other, _)| *other == bone)
            .map_or(0.0, |(_, share)| *share)
    };
    let close = |(bone, _): &(usize, f64)| (much(a, *bone) - much(b, *bone)).abs() < 0.01;
    a.iter().all(close) && b.iter().all(close)
}

/// How much each corner counts at the place of a triangle that is nearest to a point.
fn nearest(corners: [Point; 3], point: Point) -> Point {
    let [first, second, third] = corners;
    let sides = [less(second, first), less(third, first)];
    let way = less(point, first);
    let normal = cross(sides[0], sides[1]);
    let area = dot(normal, normal);
    if area > 0.0 {
        let shares = [
            dot(cross(way, sides[1]), normal) / area,
            dot(cross(sides[0], way), normal) / area,
        ];
        let left = 1.0 - shares[0] - shares[1];
        if left >= 0.0 && shares[0] >= 0.0 && shares[1] >= 0.0 {
            return [left, shares[0], shares[1]];
        }
    }
    let on_side = |from: usize| {
        let to = (from + 1) % 3;
        let way = less(corners[to], corners[from]);
        let length = dot(way, way);
        let share = if length > 0.0 {
            (dot(less(point, corners[from]), way) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut shares = [0.0; 3];
        (shares[from], shares[to]) = (1.0 - share, share);
        shares
    };
    let far = |shares: &Point| {
        let way = less(mixed(corners, *shares), point);
        dot(way, way)
    };
    let nearest = [0, 1, 2].map(on_side).into_iter();
    let nearest = nearest.min_by(|one, other| far(one).total_cmp(&far(other)));
    nearest.unwrap_or([1.0, 0.0, 0.0])
}

fn mixed(corners: [Point; 3], shares: Point) -> Point {
    std::array::from_fn(|axis| {
        (0..3)
            .map(|corner| corners[corner][axis] * shares[corner])
            .sum()
    })
}

/// What a search meets: how good it is, the squared distance, and the place.
type Met<'s, 'a> = (f64, f64, &'s Face<'a>, Point);

impl<'a> Surface<'a> {
    /// Of meshes with their numbers.
    pub fn new(meshes: impl IntoIterator<Item = (usize, &'a Mesh)>) -> Self {
        let mut faces = Vec::new();
        for mesh in meshes {
            faces.extend(mesh.1.triangles.iter().map(|corners| Face {
                places: corners.map(|corner| mesh.1.at_rest(corner).0),
                facings: corners.map(|corner| mesh.1.at_rest(corner).1),
                mesh,
                corners: *corners,
            }));
        }
        let mut surface = Self {
            branches: Vec::new(),
            looks: Cell::new(MOST_LOOKS),
            faces,
        };
        if !surface.faces.is_empty() {
            surface.grow(0, surface.faces.len());
        }
        surface
    }

    /// Whether so many triangles lie at the same places that the search had to stop.
    pub fn is_a_heap(&self) -> bool {
        self.looks.get() == 0
    }

    fn grow(&mut self, from: usize, to: usize) -> usize {
        let faces = &mut self.faces[from..to];
        let (mut low, mut high) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for place in faces.iter().flat_map(|face| face.places) {
            for axis in 0..3 {
                low[axis] = low[axis].min(place[axis]);
                high[axis] = high[axis].max(place[axis]);
            }
        }
        let number = self.branches.len();
        self.branches.push(Branch {
            low,
            high,
            faces: (from, to),
            halves: None,
        });
        if to - from > TOGETHER {
            let size = less(high, low);
            let longest = (0..3)
                .max_by(|a, b| size[*a].total_cmp(&size[*b]))
                .unwrap_or(0);
            let middle = |face: &Face| face.places.iter().map(|place| place[longest]).sum::<f64>();
            let half = (to - from) / 2;
            faces.select_nth_unstable_by(half, |a, b| middle(a).total_cmp(&middle(b)));
            let halves = [self.grow(from, from + half), self.grow(from + half, to)];
            self.branches[number].halves = Some(halves);
        }
        number
    }

    /// Goes through all places with a measure below a limit, which `met` may lower. The
    /// measure must never be below the squared distance.
    fn search<'s>(
        &'s self,
        point: Point,
        measure: impl Fn(&Face, Point, f64) -> f64,
        mut limit: f64,
        mut met: impl FnMut(Met<'s, 'a>) -> f64,
    ) {
        let mut open = vec![0];
        while let Some(branch) = open.pop().and_then(|number| self.branches.get(number)) {
            let gap: Point = std::array::from_fn(|axis| {
                (branch.low[axis] - point[axis])
                    .max(point[axis] - branch.high[axis])
                    .max(0.0)
            });
            if dot(gap, gap) >= limit.min(REACH * REACH) {
                continue;
            }
            if let Some(halves) = branch.halves {
                open.extend(halves);
                continue;
            }
            let faces = &self.faces[branch.faces.0..branch.faces.1];
            let some = u32::try_from(faces.len()).unwrap_or(u32::MAX);
            let looks = self.looks.get().saturating_sub(some);
            self.looks.set(looks);
            if looks == 0 {
                return;
            }
            for face in faces {
                let shares = nearest(face.places, point);
                let way = less(mixed(face.places, shares), point);
                let squared = dot(way, way);
                let good = measure(face, shares, squared);
                if squared < REACH * REACH && good < limit {
                    limit = met((good, squared, face, shares));
                }
            }
        }
    }

    /// Where a point at rest belongs, or none if it is too far from the original or on the
    /// inner side of cloth.
    pub fn find(&self, point: Point, facing: Point) -> Option<Near> {
        let toward = |face: &Face, shares: Point| {
            let mean = mixed(face.facings, shares);
            let length = dot(mean, mean).sqrt();
            if length > 0.0 {
                dot(scaled(mean, 1.0 / length), facing)
            } else {
                -1.0
            }
        };
        let same_side = |face: &Face, shares: Point, squared: f64| {
            let toward = toward(face, shares);
            if toward > 0.0 {
                // Rounded, two directions may be a little more than the same.
                squared + FACING * FACING * (2.0 - 2.0 * toward).max(0.0)
            } else {
                f64::INFINITY
            }
        };
        let (mut least, mut distance) = (f64::INFINITY, f64::INFINITY);
        self.search(point, same_side, f64::INFINITY, |(good, squared, _, _)| {
            (least, distance) = (good, squared.sqrt());
            good
        });
        if !least.is_finite() {
            return None;
        }
        let other_side = |face: &Face, shares: Point, squared: f64| {
            if toward(face, shares) > 0.0 {
                f64::INFINITY
            } else {
                squared
            }
        };
        let mut inner = false;
        let nearer = (distance - INNER).max(0.0);
        self.search(point, other_side, nearer * nearer, |_| {
            inner = true;
            0.0
        });
        if inner {
            return None;
        }
        let limit = (least.sqrt() + TOUCHING).powi(2);
        let mut places: Vec<(f64, Tie)> = Vec::new();
        self.search(point, same_side, limit, |(good, _, face, shares)| {
            let tie = tie(face, shares, point);
            if let Some((known, _)) = places.iter_mut().find(|(_, other)| alike(other, &tie)) {
                *known = known.min(good);
            } else if places.len() < MOST_PLACES {
                places.push((good, tie));
            }
            limit
        });
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Near {
            ties: places.into_iter().map(|(_, tie)| tie).collect(),
            distance,
        })
    }
}
