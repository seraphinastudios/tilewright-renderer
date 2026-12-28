// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Tests that a person younger than an adult is dressed.
//! "Children and teens" in `docs/MODELS.md` has the rules.

use crate::view_file::{Result, read_bounded};
use std::{collections::BTreeMap, f64::consts::TAU, path::Path};
use tilewright_render_resources::{
    AgeGroup, MAXIMUM_MODEL_BYTES, Model, ModelBone, ModelKind, ModelSurface, PointWeights,
};

/// Skin may show where a bone holds it whose name begins with one of these words.
const OPEN: [&str; 9] = [
    "head", "neck", "lowerarm", "hand", "thumb", "index", "middle", "ring", "pinky",
];
/// Looks from around a bone at each place along it.
const AROUND: u32 = 32;
/// Places along the bones for the height from the ankle to the neck.
const PLACES: f64 = 90.0;
/// How many looks in a hundred may meet nothing at a bone, and at the uppermost one of
/// the spine, where some go into the collar.
const MOST: usize = 2;
const MOST_AT_COLLAR: usize = 5;
/// How many may meet only what may be bare, such as a hand that rests at a thigh.
const MOST_BARE: usize = 30;

pub type Point = [f64; 3];

pub fn less(a: Point, b: Point) -> Point {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

pub fn dot(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

pub fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn scaled(a: Point, by: f64) -> Point {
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

impl Line {
    fn way(&self) -> Point {
        less(self.ends[1], self.ends[0])
    }

    fn length(&self) -> f64 {
        dot(self.way(), self.way()).sqrt()
    }
}

/// What the looks at a bone from around it meet.
#[derive(Default)]
struct Looks {
    all: usize,
    nothing: usize,
    /// Something, but no clothes.
    bare: usize,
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
        let height = height(bones);
        let mut open = Vec::new();
        for line in &lines {
            let looks = looks(line, height, &triangles, model.surfaces());
            for (bad, most, meet) in [
                (looks.nothing, line.most, "nothing"),
                (looks.bare, MOST_BARE, "only what may be bare"),
            ] {
                if bad * 100 > looks.all * most {
                    let share = (bad * 100).div_ceil(looks.all);
                    let name = &line.name;
                    open.push(format!(
                        "{share} % at \"{name}\" meet {meet} (at most {most})"
                    ));
                }
            }
        }
        if !open.is_empty() {
            return Err(format!(
                "level {level}: a {group} is always dressed, but looks from outside meet no \
                 clothes: {}. Close the hole there, add the clothes that are missing, turn the \
                 triangles that show their inside, or hang skin on the bone where it is. What \
                 is cut out does not count as clothes",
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
        let line = Line {
            ends: [find(&from)?, find(&to)?],
            name: from.clone(),
            most,
        };
        // Bones rest at whole steps.
        if line.length() < 1.0 {
            return Err(format!(
                "the bones \"{from}\" and \"{to}\" rest at one place; move one of them"
            ));
        }
        lines.push(line);
    }
    // This also bounds how many places a line has.
    if let Some(line) = lines.iter().find(|line| line.length() > height(bones)) {
        return Err(format!(
            "a body stands upright at rest, but \"neck_01\" is less far above \"foot_l\" and \
             \"foot_r\" than the bone \"{}\" is long",
            line.name
        ));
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

/// Looks at a bone from all around it. The back of a triangle is not drawn unless its
/// surface has both sides, so a look goes on through it.
///
/// All looks at one place of the bone lie in the plane across it. There a triangle is a
/// line from one of its edges to another, and two triangles with a common edge share
/// that end to the last bit, so that no look goes between them.
fn looks(line: &Line, height: f64, triangles: &[Triangle], surfaces: &[ModelSurface]) -> Looks {
    let (from, length) = (line.ends[0], line.length());
    let axis = scaled(line.way(), 1.0 / length);
    // Across the bone, from the direction that lies farthest from it.
    let mut other = [0.0; 3];
    let smallest = (0..3).min_by(|a, b| axis[*a].abs().total_cmp(&axis[*b].abs()));
    other[smallest.unwrap_or(0)] = 1.0;
    let side = cross(axis, other);
    let side = scaled(side, 1.0 / dot(side, side).sqrt());
    let up = cross(axis, side);

    // No bone is longer than the height.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let places = (length / height * PLACES).ceil() as u32;
    let mut looks = Looks::default();
    for number in 0..places {
        let along = length * (f64::from(number) + 0.5) / f64::from(places);
        let cuts: Vec<_> = triangles
            .iter()
            // The picture of what is cut out can have holes, so it covers nothing for sure.
            .filter(|triangle| !surfaces[triangle.surface].cut_out)
            .filter_map(|triangle| {
                let ends = cut(triangle, from, axis, along)?;
                let [a, b, c] = triangle.places;
                let front = cross(less(b, a), less(c, a));
                let flat = [ends[0], ends[1], front].map(|end| [dot(end, side), dot(end, up)]);
                Some((&surfaces[triangle.surface], flat))
            })
            .collect();
        for turn in 0..AROUND {
            let (sin, cos) = (TAU * f64::from(turn) / f64::from(AROUND)).sin_cos();
            let beside = |[x, y]: [f64; 2]| cos * y - sin * x;
            let out = |[x, y]: [f64; 2]| cos * x + sin * y;
            let (mut met, mut clothes) = (false, false);
            for (surface, [a, b, front]) in &cuts {
                let (start, end) = (beside(*a), beside(*b));
                if (start < 0.0) == (end < 0.0) || !(surface.both_sides || out(*front) > 0.0) {
                    continue;
                }
                if out(*a) + (out(*b) - out(*a)) * start / (start - end) >= 0.0 {
                    met = true;
                    clothes |= surface.clothes;
                }
            }
            looks.all += 1;
            looks.nothing += usize::from(!met);
            looks.bare += usize::from(met && !clothes);
        }
    }
    looks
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
    let read = |path| {
        let bytes = read_bounded(Path::new(path), limit)?;
        Model::read(&bytes).map_err(|error| error.to_string())
    };
    let models: Vec<Result<Model>> = paths.iter().map(read).collect();
    let mut refused = 0;
    for (path, model) in paths.iter().zip(&models) {
        let (about, result) = match model {
            Ok(model) => {
                let group = model.age_group().name();
                let names: Vec<_> = model.movements().iter().map(|m| m.name.as_str()).collect();
                let about = format!(" age_group={group} movements={names:?}");
                (about, check_file(model, &models))
            }
            Err(error) => (String::new(), Err(error.clone())),
        };
        refused += usize::from(result.is_err());
        let result = result.map_or_else(|error| format!("refused: {error}"), str::to_owned);
        println!("model={path}{about} result={result}");
    }
    if refused > 0 {
        return Err(format!("{refused} of {} files refused", models.len()));
    }
    Ok(())
}

/// Says what is good about it.
fn check_file(model: &Model, models: &[Result<Model>]) -> Result<&'static str> {
    if model.age_group() == AgeGroup::Adult {
        return Ok("ok");
    }
    let body = if model.kind() == ModelKind::Piece {
        let mut models = models.iter().flatten();
        models.find(|body| model.fits(body).is_ok()).ok_or(
            "a piece is tested with its body, and no body of its skeleton and age group is among \
             the files; name the body's file as well",
        )?
    } else {
        model
    };
    check(model, body.bones(), |surface| {
        let picture = model.surfaces()[surface].picture.as_deref();
        let picture = picture.map_or(String::new(), |name| format!(" (picture \"{name}\")"));
        format!("{}{picture}", surface + 1)
    })?;
    Ok("ok, dressed")
}
