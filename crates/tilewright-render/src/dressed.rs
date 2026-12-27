// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Tests that a person younger than an adult is dressed.
//! "Children and teens" in `docs/MODELS.md` has the rules.

use crate::view_file::{Result, read_bounded};
use std::{collections::BTreeMap, f64::consts::TAU, path::Path};
use tilewright_render_resources::{
    AgeGroup, MAXIMUM_MODEL_BYTES, Model, ModelBone, ModelKind, PointWeights,
};

/// Skin may show where a bone holds it whose name begins with one of these words.
const OPEN: [&str; 9] = [
    "head", "neck", "lowerarm", "hand", "thumb", "index", "middle", "ring", "pinky",
];
/// Looks from around a bone at each place along it.
const AROUND: u32 = 32;
/// Places along the bones for the height from the ankle to the neck.
const PLACES: f64 = 90.0;
/// From how far away from a bone a look begins, as a share of that height.
const REACH: f64 = 0.45;
/// How many looks in a hundred may meet no clothes at a bone, and at the uppermost one
/// of the spine, where some go into the collar.
const MOST: usize = 2;
const MOST_AT_COLLAR: usize = 5;

type Point = [f64; 3];

fn less(a: Point, b: Point) -> Point {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn dot(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn scaled(a: Point, by: f64) -> Point {
    a.map(|part| part * by)
}

fn may_be_bare(name: &str) -> bool {
    OPEN.iter().any(|word| {
        name.strip_prefix(word)
            .is_some_and(|rest| !rest.starts_with(|next: char| next.is_ascii_alphabetic()))
    })
}

struct Triangle {
    surface: usize,
    places: [Point; 3],
    /// The bones that may be bare hold more than half of it.
    open: bool,
    /// The bone that may not be bare and holds most of it.
    bone: usize,
}

/// A bone that has to be covered, from its joint to the next one.
struct Line {
    name: String,
    ends: [Point; 2],
    most: usize,
}

/// Refuses a person younger than an adult who is not dressed. `bones` are those of the
/// body, also for a piece, and `called` gives a surface its name in a message.
pub fn check(model: &Model, bones: &[ModelBone], called: impl Fn(usize) -> String) -> Result<()> {
    let group = model.age_group().name();
    if model.age_group() == AgeGroup::Adult {
        return Ok(());
    }
    if model.levels().is_empty() {
        return Err(format!(
            "a body for a {group} needs shapes of its own, with clothes"
        ));
    }
    // A piece only adds something to a body, which is covered by itself.
    let lines = if model.kind() == ModelKind::Body {
        lines(bones, group)?
    } else {
        Vec::new()
    };
    for (level, triangles) in (1..).zip(triangles(model, bones)) {
        let mut bare = BTreeMap::new();
        for triangle in &triangles {
            if !triangle.open && !model.surfaces()[triangle.surface].clothes {
                bare.entry(triangle.surface)
                    .or_insert((0_usize, triangle.bone))
                    .0 += 1;
            }
        }
        if !bare.is_empty() {
            let places: Vec<_> = bare
                .iter()
                .map(|(surface, (count, bone))| {
                    let (surface, bone) = (called(*surface), &bones[*bone].name);
                    format!("surface {surface} with {count} triangles, such as at \"{bone}\"")
                })
                .collect();
            return Err(format!(
                "level {level}: a {group} is always dressed, but there is something other than \
                 clothes where only clothes may be: {}. Mark the surfaces that are clothes with \
                 \"clothes\": true, take away the skin below them, and hang hair on the head",
                places.join("; ")
            ));
        }
        // The picture of what is cut out can have holes, so it covers nothing for sure.
        let solid: Vec<_> = triangles
            .iter()
            .filter(|triangle| !model.surfaces()[triangle.surface].cut_out)
            .collect();
        let height = height(bones);
        let open: Vec<_> = lines
            .iter()
            .filter_map(|line| {
                let (bad, all) = looks(line, height, &solid, |triangle| {
                    model.surfaces()[triangle.surface].clothes
                });
                (bad * 100 > all * line.most).then(|| {
                    let share = (bad * 100).div_ceil(all);
                    format!("{share} % at \"{}\" (at most {})", line.name, line.most)
                })
            })
            .collect();
        if !open.is_empty() {
            return Err(format!(
                "level {level}: a {group} is always dressed, but looks from outside meet no \
                 clothes: {}. Close the hole there, add the clothes that are missing, or turn \
                 the triangles that show their inside",
                open.join(", ")
            ));
        }
    }
    Ok(())
}

/// From the lower ankle to the neck, once [`lines`] has found both.
fn height(bones: &[ModelBone]) -> f64 {
    let up = |name: &str| place(bones, name).map_or(0.0, |place| place[1]);
    up("neck_01") - up("foot_l").min(up("foot_r"))
}

fn place(bones: &[ModelBone], name: &str) -> Option<Point> {
    let bone = bones.iter().find(|bone| bone.name == name)?;
    Some(bone.place.map(f64::from))
}

fn lines(bones: &[ModelBone], group: &str) -> Result<Vec<Line>> {
    let spine = (1..)
        .map(|number| format!("spine_{number:02}"))
        .take_while(|name| place(bones, name).is_some());
    let mut chain = vec!["pelvis".to_owned()];
    chain.extend(spine);
    if chain.len() == 1 {
        chain.push("spine_01".to_owned());
    }
    chain.push("neck_01".to_owned());
    let mut pairs: Vec<_> = chain
        .windows(2)
        .map(|pair| (pair[0].clone(), pair[1].clone(), MOST))
        .collect();
    if let Some(collar) = pairs.last_mut() {
        collar.2 = MOST_AT_COLLAR;
    }
    for side in ["l", "r"] {
        for (from, to) in [
            ("upperarm", "lowerarm"),
            ("thigh", "calf"),
            ("calf", "foot"),
        ] {
            pairs.push((format!("{from}_{side}"), format!("{to}_{side}"), MOST));
        }
    }
    let mut lines = Vec::new();
    for (from, to, most) in pairs {
        let find = |name: &str| {
            place(bones, name).ok_or_else(|| {
                format!(
                    "a body for a {group} needs a bone \"{name}\"; without it nobody can test \
                     that the {group} is dressed"
                )
            })
        };
        let ends = [find(&from)?, find(&to)?];
        let way = less(ends[1], ends[0]);
        // Bones rest at whole steps.
        if dot(way, way) < 1.0 {
            return Err(format!(
                "the bones \"{from}\" and \"{to}\" rest at one place"
            ));
        }
        lines.push(Line {
            name: from,
            ends,
            most,
        });
    }
    if height(bones) <= 0.0 {
        return Err("the bone \"neck_01\" must rest above \"foot_l\" and \"foot_r\"".to_owned());
    }
    Ok(lines)
}

/// The triangles of each level.
fn triangles(model: &Model, bones: &[ModelBone]) -> Vec<Vec<Triangle>> {
    let open: Vec<bool> = bones.iter().map(|bone| may_be_bare(&bone.name)).collect();
    let corners: Vec<u16> = model.corners().collect();
    let mut corners = corners.chunks_exact(3);
    let mut levels = Vec::new();
    for level in model.levels() {
        let mut triangles = Vec::new();
        for (surface, count) in level.corners.iter().enumerate() {
            for corners in corners
                .by_ref()
                .take(usize::try_from(count / 3).unwrap_or(0))
            {
                let numbers = [corners[0], corners[1], corners[2]].map(usize::from);
                let held = numbers.map(|number| model.weights(number));
                let (open, bone) = holds(&held, &open);
                let place = |number| model.point(number).map_or([0; 3], |point| point.place);
                triangles.push(Triangle {
                    surface,
                    places: numbers.map(|number| place(number).map(f64::from)),
                    open,
                    bone,
                });
            }
        }
        levels.push(triangles);
    }
    levels
}

/// Whether the bones that may be bare hold more than half of three points, and which
/// other bone holds most.
fn holds(held: &[Option<PointWeights>; 3], open: &[bool]) -> (bool, usize) {
    let mut shares = BTreeMap::new();
    for held in held.iter().flatten() {
        for (bone, share) in held.bones.into_iter().zip(held.shares) {
            *shares.entry(usize::from(bone)).or_insert(0) += u32::from(share);
        }
    }
    let (bare, dressed): (Vec<_>, Vec<_>) = shares.into_iter().partition(|(bone, _)| open[*bone]);
    let sum = |shares: &[(usize, u32)]| shares.iter().map(|(_, share)| share).sum::<u32>();
    let most = dressed.iter().max_by_key(|(_, share)| *share);
    (
        sum(&bare) > sum(&dressed),
        most.map_or(0, |(bone, _)| *bone),
    )
}

/// How many looks at a bone from around it meet neither clothes from outside nor what
/// may be bare, and how many there are.
///
/// All looks at one place of the bone lie in the plane across it. There a triangle is a
/// line from one of its edges to another, and two triangles with a common edge share
/// that end to the last bit, so that no look goes between them.
fn looks(
    line: &Line,
    height: f64,
    triangles: &[&Triangle],
    clothes: impl Fn(&Triangle) -> bool,
) -> (usize, usize) {
    let [from, to] = line.ends;
    let way = less(to, from);
    let length = dot(way, way).sqrt();
    let axis = scaled(way, 1.0 / length);
    // Across the bone, from the direction that lies farthest from it.
    let mut other = [0.0; 3];
    let smallest = (0..3).min_by(|a, b| axis[*a].abs().total_cmp(&axis[*b].abs()));
    other[smallest.unwrap_or(0)] = 1.0;
    let side = cross(axis, other);
    let side = scaled(side, 1.0 / dot(side, side).sqrt());
    let up = cross(axis, side);

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // At most a few thousand.
    let places = (length / height * PLACES).ceil().clamp(1.0, 10_000.0) as u32;
    let (mut bad, mut all) = (0, 0);
    for number in 0..places {
        let along = length * (f64::from(number) + 0.5) / f64::from(places);
        let cuts: Vec<_> = triangles
            .iter()
            .filter_map(|triangle| {
                let ends = cut(triangle, from, axis, along)?;
                let flat = ends.map(|end| [dot(end, side), dot(end, up)]);
                Some((*triangle, flat))
            })
            .collect();
        for turn in 0..AROUND {
            let (sin, cos) = (TAU * f64::from(turn) / f64::from(AROUND)).sin_cos();
            let mut first: Option<(f64, &Triangle)> = None;
            for (triangle, [a, b]) in &cuts {
                let beside = |[x, y]: [f64; 2]| cos * y - sin * x;
                let (start, end) = (beside(*a), beside(*b));
                if (start < 0.0) == (end < 0.0) {
                    continue;
                }
                let out = |[x, y]: [f64; 2]| cos * x + sin * y;
                let far = out(*a) + (out(*b) - out(*a)) * start / (start - end);
                if (0.0..=REACH * height).contains(&far)
                    && first.is_none_or(|(before, _)| far > before)
                {
                    first = Some((far, triangle));
                }
            }
            all += 1;
            let covered = first.is_some_and(|(_, triangle)| {
                let [a, b, c] = triangle.places;
                let front = cross(less(b, a), less(c, a));
                let outside = cos * dot(front, side) + sin * dot(front, up) > 0.0;
                triangle.open || (clothes(triangle) && outside)
            });
            bad += usize::from(!covered);
        }
    }
    (bad, all)
}

/// Where the plane across `axis` cuts a triangle, counted from `from`.
fn cut(triangle: &Triangle, from: Point, axis: Point, along: f64) -> Option<[Point; 2]> {
    let places = triangle.places.map(|place| less(place, from));
    let beyond = places.map(|place| dot(place, axis) - along);
    let mut ends = [None; 2];
    for (a, b) in [(0, 1), (1, 2), (2, 0)] {
        if (beyond[a] < 0.0) == (beyond[b] < 0.0) {
            continue;
        }
        // The same way round for both triangles at an edge.
        let (low, high) = if beyond[a] < 0.0 { (a, b) } else { (b, a) };
        let share = beyond[low] / (beyond[low] - beyond[high]);
        let way = scaled(less(places[high], places[low]), share);
        let end = std::array::from_fn(|axis| places[low][axis] + way[axis]);
        *ends.iter_mut().find(|end| end.is_none())? = Some(end);
    }
    Some([ends[0]?, ends[1]?])
}

/// Tests finished files again and prints a line for each. A piece is tested with its
/// body, which must be one of the files.
pub fn check_files(paths: &[String]) -> Result<()> {
    let limit = u64::try_from(MAXIMUM_MODEL_BYTES).unwrap_or(u64::MAX);
    let mut models = Vec::new();
    for path in paths {
        let bytes = read_bounded(Path::new(path), limit)?;
        models.push(Model::read(&bytes).map_err(|error| format!("{path}: {error}"))?);
    }
    let mut refused = 0;
    for (path, model) in paths.iter().zip(&models) {
        let result = check_file(model, &models);
        refused += usize::from(result.is_err());
        let movements: Vec<_> = model.movements().iter().map(|m| m.name.as_str()).collect();
        println!(
            "model={path} age_group={} movements={movements:?} result={}",
            model.age_group().name(),
            match result {
                Ok(()) if model.age_group() == AgeGroup::Adult => "ok".to_owned(),
                Ok(()) => "ok, dressed".to_owned(),
                Err(error) => format!("refused: {error}"),
            }
        );
    }
    if refused > 0 {
        return Err(format!("{refused} of {} files refused", models.len()));
    }
    Ok(())
}

fn check_file(model: &Model, models: &[Model]) -> Result<()> {
    let body = if model.kind() == ModelKind::Piece && model.age_group() != AgeGroup::Adult {
        models
            .iter()
            .find(|body| model.fits(body).is_ok())
            .ok_or("a piece is tested with its body; name the body's file as well")?
    } else {
        model
    };
    check(model, body.bones(), |surface| {
        let picture = model.surfaces()[surface].picture.as_deref();
        let picture = picture.map_or(String::new(), |name| format!(" (picture \"{name}\")"));
        format!("{}{picture}", surface + 1)
    })
}
