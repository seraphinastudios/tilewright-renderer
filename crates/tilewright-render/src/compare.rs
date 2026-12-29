// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Tests a figure in every pose: against the original it was made from, and against what
//! no body can do. `docs/FIGURE-CHECKS.md` has the rules.

use crate::{
    dressed::{Point, dot, less},
    figure::{Figure, Mesh, Pose},
    glb::MAXIMUM_GLB_BYTES,
    inside::Insides,
    joints::Joints,
    nearest::{Near, Surface},
    persist_new,
    rig::{Known, Rig, load_known},
    strain::Strain,
    view_file::{Result, read_bounded},
};
use serde_json::{Map, Value, json};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, HashSet},
    path::Path,
};
use tilewright_render_resources::{MAXIMUM_MODEL_BYTES, Model};

/// So far may a point be from where the original has it, in metres, and so much more for
/// each metre that it lies above the skin at rest. Between two keys a quick hand can be
/// almost 2 cm elsewhere only because another program blends them in another way.
const OFF: f64 = 0.02;
const OFF_ABOVE: f64 = 1.5;
/// So many points may be farther off.
pub const FEW_POINTS: usize = 2;
/// Bones that are fewer steps apart may hold neighbours.
const APART: usize = 3;
/// So many points of a mesh may have no place on the original before somebody hears of it.
const FEW_LEFT_OUT: usize = 24;
/// So much sooner than in the original a movement may end, in seconds.
const SOONER: f64 = 0.05;
/// So many edges of a mesh may have ends on bones that are farther apart, besides those
/// that the original has too.
const FEW_EDGES: usize = 24;
/// An edge goes from one bone to another if both hold more than this of its middle. Of four bones,
/// the one that holds most of an end has at least a quarter of it, and so an eighth of the middle.
const REACHES: f64 = 0.1;
/// Somebody sees it from so many metres on: how much deeper than the original a limb may
/// be in the body, or a point in the ground.
const SEEN: f64 = 0.025;
/// Deeper than this no limb may be in the body, whatever the original does.
const DEEP: f64 = 0.05;
/// A listed fault may be this much deeper than the list says. So much changes when a file
/// is packed.
const LISTED: f64 = 0.005;
/// So far may the bones of a figure rest from those of its original, in metres.
const SAME_PLACE: f64 = 0.005;
/// So many bones are named, those with the points that are farthest off or most of them.
const WORST_BONES: usize = 6;
/// Most files that one comparison takes.
const MAXIMUM_FILES: usize = 64;

/// What a check says about one thing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Ok,
    /// Not good, but nobody can say here whether it has to be so.
    Reported,
    /// On the list of known faults.
    Known,
    Refused,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Reported => "reported",
            Self::Known => "known",
            Self::Refused => "refused",
        }
    }
}

/// A line of the report.
pub struct Line {
    pub check: &'static str,
    pub outcome: Outcome,
    pub words: Vec<(&'static str, Value)>,
}

/// A moment of a movement, by their numbers.
pub type Moment = (usize, usize);

pub fn cm(metres: f64) -> Value {
    json!((metres * 1_000.0).round() / 10.0)
}

/// How far a point may be from where the original has it.
pub fn allowed(near: &Near) -> f64 {
    OFF + OFF_ABOVE * near.distance
}

/// The bones of a figure in the rig.
pub struct Bones {
    /// For each bone of the figure.
    pub of_figure: Vec<Option<usize>>,
    /// For each bone of the rig its number in the figure, and where it rests.
    pub of_rig: Vec<Option<(usize, Point)>>,
    /// Whether the figure looks the other way than the rig says.
    pub turned_round: bool,
}

impl Bones {
    fn new(rig: &Rig, figure: &Figure) -> Self {
        let of_figure: Vec<_> = figure
            .bones
            .iter()
            .map(|bone| rig.find(&bone.name))
            .collect();
        let mut of_rig = vec![None; rig.bones.len()];
        for (number, bone) in of_figure.iter().enumerate() {
            if let Some(bone) = bone {
                of_rig[*bone] = Some((number, figure.bones[number].place));
            }
        }
        Self {
            of_figure,
            of_rig,
            turned_round: rig.looks_south && figure.is_finished(),
        }
    }
}

/// A mesh's points in the list of all points of a figure.
pub fn numbered(meshes: &[Mesh]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let points =
        |(number, mesh): (usize, &Mesh)| (0..mesh.places.len()).map(move |point| (number, point));
    meshes.iter().enumerate().flat_map(points)
}

/// The bone of the rig that holds most of each point, where bones hold them.
fn holders(figure: &Figure, bones: &Bones) -> Vec<Option<usize>> {
    numbered(&figure.meshes)
        .map(|(mesh, point)| {
            let held = figure.meshes[mesh].held.as_ref()?;
            let most = held[point]
                .all()
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)));
            bones.of_figure[most?.0]
        })
        .collect()
}

fn places(figure: &Figure, pose: &Pose) -> Vec<Point> {
    numbered(&figure.meshes)
        .map(|(mesh, point)| pose.place(&figure.meshes, mesh, point))
        .collect()
}

/// The original with what is known about it.
struct Original<'a> {
    figure: &'a Figure,
    bones: Bones,
    insides: Insides,
    /// For each movement of the figure, its number here.
    movements: Vec<Option<usize>>,
}

impl<'a> Original<'a> {
    fn new(rig: &Rig, original: &'a Figure, figure: &Figure, own: &Bones) -> Result<Self> {
        let bones = Bones::new(rig, original);
        for (number, two) in own.of_rig.iter().zip(&bones.of_rig).enumerate() {
            if let (Some((_, here)), Some((_, there))) = two {
                let way = less(*here, *there);
                let far = dot(way, way).sqrt();
                if far > SAME_PLACE {
                    return Err(format!(
                        "bone \"{}\" rests {:.1} cm from where it rests in the original; compare \
                         with the body that the figure was made from",
                        rig.bones[number].name,
                        far * 100.0
                    ));
                }
            }
        }
        let find = |name: &String| {
            original
                .movements
                .iter()
                .position(|other| other.name == *name)
        };
        let movements: Vec<_> = figure.movements.iter().map(|own| find(&own.name)).collect();
        if movements.iter().all(Option::is_none) {
            return Err("the original has none of the movements".to_owned());
        }
        Ok(Self {
            insides: insides(rig, original, &bones, &holders(original, &bones)),
            figure: original,
            bones,
            movements,
        })
    }

    /// The movements that only the figure has, those that only the original has, and those
    /// that end sooner in the figure. The last pose of one with steps lasts on.
    fn other_movements(&self, figure: &Figure) -> [Vec<String>; 3] {
        let [mut without, mut shorter] = [Vec::new(), Vec::new()];
        for (own, other) in figure.movements.iter().zip(&self.movements) {
            match other.map(|other| &self.figure.movements[other]) {
                None => without.push(own.name.clone()),
                Some(other) if !own.steps && own.end() + SOONER < other.end() => {
                    shorter.push(own.name.clone());
                }
                Some(_) => {}
            }
        }
        let known = |other: &usize| self.movements.contains(&Some(*other));
        let lost = (0..self.figure.movements.len()).filter(|other| !known(other));
        let lost = lost.map(|other| self.figure.movements[other].name.clone());
        [without, lost.collect(), shorter]
    }
}

fn insides(rig: &Rig, figure: &Figure, bones: &Bones, holders: &[Option<usize>]) -> Insides {
    // Fingers and held things touch everything.
    let coarse = |bone: &usize| !rig.bones[*bone].fine;
    let points: Vec<_> = numbered(&figure.meshes)
        .zip(holders)
        .map(|((mesh, point), bone)| (figure.meshes[mesh].at_rest(point).0, bone.filter(coarse)))
        .collect();
    Insides::new(rig, &bones.of_rig, &points)
}

/// How deep something is at a moment.
#[derive(Clone, Copy, Default)]
struct Depth {
    own: f64,
    /// How deep it is in the original then.
    original: Option<f64>,
    /// The bone of the rig that this is at.
    bone: Option<usize>,
    when: Moment,
}

impl Depth {
    /// How much deeper than the original.
    fn more(&self) -> f64 {
        self.original.map_or(0.0, |original| self.own - original)
    }
}

/// The moments of a movement that say most.
#[derive(Clone, Copy, Default)]
struct Depths {
    deepest: Depth,
    /// When it is most deeper than the original.
    worse: Depth,
}

impl Depths {
    fn meet(&mut self, depth: Depth) {
        if depth.own > self.deepest.own {
            self.deepest = depth;
        }
        if depth.more() > self.worse.more() {
            self.worse = depth;
        }
    }
}

/// A limb and another part of the body, the smaller number first, in a movement.
type Meeting = ((usize, usize), usize);

/// How far a point is from where the original has it, and how much more than it may be.
#[derive(Clone, Copy, Default)]
struct Off {
    far: f64,
    over: f64,
    when: Moment,
}

/// Everything that one look at all poses gathers.
struct Seen {
    /// For each point the moment when it is most farther off than it may be.
    off: Vec<Off>,
    /// How far off the worst of the points that may be so is.
    fine: f64,
    inside: BTreeMap<Meeting, Depths>,
    /// For each movement how deep the lowest point is in the ground.
    ground: Vec<Depths>,
}

fn look(
    figure: &Figure,
    own: &Insides,
    original: Option<&Original>,
    matches: &[Option<Near>],
    joints: &mut Joints,
    strain: &mut Strain,
) -> Result<Seen> {
    let mut seen = Seen {
        off: vec![Off::default(); matches.len()],
        fine: 0.0,
        inside: BTreeMap::new(),
        ground: vec![Depths::default(); figure.movements.len()],
    };
    let rests: Vec<_> = numbered(&figure.meshes)
        .map(|(mesh, point)| figure.meshes[mesh].at_rest(point).0)
        .collect();
    let lowest = |places: &[Point]| {
        let low = places
            .iter()
            .map(|place| place[1])
            .fold(f64::INFINITY, f64::min);
        (-low).max(0.0)
    };
    let depths = |insides: &Insides, pose: &Pose, places: &[Point]| {
        let mut depths = BTreeMap::new();
        insides.look(&pose.matrices, places, |[limb, other], depth, bone| {
            let deepest = depths
                .entry((limb.min(other), limb.max(other)))
                .or_insert((0.0_f64, bone));
            if depth > deepest.0 {
                *deepest = (depth, bone);
            }
        });
        depths
    };
    for (number, movement) in figure.movements.iter().enumerate() {
        for (moment, seconds) in movement.moments.iter().enumerate() {
            let when = (number, moment);
            let pose = figure.pose(number, moment);
            if !pose.is_sound() {
                return Err(too_far(&movement.name));
            }
            let here = places(figure, &pose);
            let there = original.and_then(|original| {
                let pose = original
                    .figure
                    .pose_at(original.movements[number]?, *seconds);
                let places = places(original.figure, &pose);
                Some((original, pose, places))
            });
            if let Some((original, pose, _)) = &there {
                if !pose.is_sound() {
                    return Err(format!("the original: {}", too_far(&movement.name)));
                }
                let meshes = &original.figure.meshes;
                for (point, near) in matches.iter().enumerate() {
                    let Some(near) = near else {
                        continue;
                    };
                    let far = near.off(meshes, pose, rests[point], here[point]);
                    let over = far - allowed(near);
                    if over > seen.off[point].over {
                        seen.off[point] = Off { far, over, when };
                    } else if over <= 0.0 {
                        seen.fine = seen.fine.max(far);
                    }
                }
            }
            let bones = there.as_ref().map(|(_, pose, _)| pose.matrices.as_slice());
            joints.look(when, &pose.matrices, bones);
            let other = there
                .as_ref()
                .map(|(original, pose, _)| (original.figure, pose));
            strain.look(when, &pose, &here, other)?;
            let other = there.as_ref().map(|(_, _, places)| lowest(places));
            seen.ground[number].meet(Depth {
                own: lowest(&here),
                original: other,
                bone: None,
                when,
            });
            let there = there.map(|(original, pose, places)| {
                let insides = &original.insides;
                (insides, depths(insides, &pose, &places))
            });
            for (pair, (depth, bone)) in depths(own, &pose, &here) {
                // Where the original could not be measured it says nothing.
                let other = there
                    .as_ref()
                    .filter(|(insides, _)| !insides.unmeasured.contains(&bone))
                    .map(|(_, there)| there.get(&pair).map_or(0.0, |found| found.0));
                let meeting = seen.inside.entry((pair, number)).or_default();
                meeting.meet(Depth {
                    own: depth,
                    original: other,
                    bone: Some(bone),
                    when,
                });
            }
        }
    }
    Ok(seen)
}

fn too_far(movement: &str) -> String {
    format!("clip \"{movement}\" moves a bone to a place that is too far away or no number")
}

/// The meshes of a figure with this name.
fn named<'a>(figure: &'a Figure, name: &str) -> Surface<'a> {
    let all = figure.meshes.iter().enumerate();
    Surface::new(all.filter(|(_, mesh)| mesh.name == name))
}

fn no_heap<'a>(searched: impl IntoIterator<Item = &'a Surface<'a>>) -> Result<()> {
    if searched.into_iter().any(Surface::is_a_heap) {
        return Err("too many triangles of the original lie at the same places".to_owned());
    }
    Ok(())
}

/// Finds the place on the original that each point belongs to.
fn matches(figure: &Figure, original: &Figure) -> Result<Vec<Option<Near>>> {
    let all = Surface::new(original.meshes.iter().enumerate());
    let mut found = Vec::new();
    for mesh in &figure.meshes {
        // Where a neck goes into a collar, two meshes have points at the same place.
        let own = named(original, &mesh.name);
        for point in 0..mesh.places.len() {
            let (place, facing) = mesh.at_rest(point);
            let near = own.find(place, facing);
            found.push(near.or_else(|| all.find(place, facing)));
        }
        no_heap([&own, &all])?;
    }
    if found.iter().all(Option::is_none) {
        return Err(
            "no point of the figure has a place on the original that is near and faces the same way"
                .to_owned(),
        );
    }
    Ok(found)
}

/// Runs all checks. An error is something that keeps them from running.
pub fn compare(
    rig: &Rig,
    figure: &Figure,
    original: Option<&Figure>,
    known: &[Known],
) -> Result<Vec<Line>> {
    if let Some(original) = original {
        figure.bounds_with(original)?;
    }
    let bones = Bones::new(rig, figure);
    let original = original.map(|original| Original::new(rig, original, figure, &bones));
    let original = original.transpose()?;
    let matches = match &original {
        Some(original) => matches(figure, original.figure)?,
        None => (0..figure.point_count()).map(|_| None).collect(),
    };
    let mut holders = holders(figure, &bones);
    for ((mesh, _), (holder, near)) in
        numbered(&figure.meshes).zip(holders.iter_mut().zip(&matches))
    {
        if let (None, Some(near), Some(original)) = (&figure.meshes[mesh].held, near, &original) {
            *holder = near.bone().and_then(|bone| original.bones.of_figure[bone]);
        }
    }
    let mut lines = vec![skeleton(rig, figure, &bones)];
    ties(
        rig,
        figure,
        &holders,
        original.as_ref(),
        &matches,
        &mut lines,
    )?;
    let own = insides(rig, figure, &bones, &holders);
    let other_bones = original.as_ref().map(|original| &original.bones);
    let mut joints = Joints::new(rig, &bones, other_bones)?;
    let mut strain = Strain::new(rig, figure, &bones, &holders, &matches)?;
    let seen = look(
        figure,
        &own,
        original.as_ref(),
        &matches,
        &mut joints,
        &mut strain,
    )?;
    if original.is_some() {
        like(rig, figure, &holders, &matches, &seen, &mut lines);
    }
    inside(rig, figure, &seen, known, &mut lines);
    let names = |bones: &[usize]| -> Vec<_> {
        let names = bones.iter().map(|bone| rig.bones[*bone].name.clone());
        names.collect()
    };
    lines.extend(reported(
        "inside",
        [("not_measured", names(&own.unmeasured))],
    ));
    ground(rig, figure, &seen, &mut lines);
    joints.report(figure, &mut lines);
    strain.report(original.is_some(), &mut lines);
    if let Some(original) = &original {
        let unmeasured = ("not_measured", names(&original.insides.unmeasured));
        let [without, lost, shorter] = original.other_movements(figure);
        let movements = [
            ("without_movements", without),
            ("lost_movements", lost),
            ("shorter_movements", shorter),
        ];
        lines.extend(reported(
            "original",
            movements.into_iter().chain([unmeasured]),
        ));
    }
    Ok(lines)
}

/// A line of lists, without those that are empty.
fn reported(
    check: &'static str,
    lists: impl IntoIterator<Item = (&'static str, Vec<String>)>,
) -> Option<Line> {
    let words = lists.into_iter().filter(|(_, list)| !list.is_empty());
    let words: Vec<_> = words.map(|(key, list)| (key, json!(list))).collect();
    (!words.is_empty()).then_some(Line {
        check,
        outcome: Outcome::Reported,
        words,
    })
}

/// Whether the figure has all bones.
fn skeleton(rig: &Rig, figure: &Figure, bones: &Bones) -> Line {
    let has_helpers = rig
        .helpers()
        .any(|[helper, ..]| bones.of_rig[helper].is_some());
    let gone = rig
        .bones
        .iter()
        .zip(&bones.of_rig)
        // The figures that a body is made from have no helpers.
        .filter(|(bone, found)| found.is_none() && (has_helpers || bone.halves.is_none()));
    let (folded, missing): (Vec<_>, Vec<_>) = gone.partition(|(bone, _)| bone.taker.is_some());
    let missing: Vec<_> = missing.iter().map(|(bone, _)| bone.name.as_str()).collect();
    let unknown = bones.of_figure.iter().filter(|bone| bone.is_none()).count();
    let mut words = vec![
        ("bones", json!(figure.bones.len())),
        ("folded", json!(folded.len())),
        ("unknown", json!(unknown)),
    ];
    if !missing.is_empty() {
        words.push(("missing", json!(missing)));
    }
    Line {
        check: "bones",
        outcome: if missing.is_empty() {
            Outcome::Ok
        } else {
            Outcome::Refused
        },
        words,
    }
}

/// Whether neighbours hang on bones that are far apart.
fn ties(
    rig: &Rig,
    figure: &Figure,
    holders: &[Option<usize>],
    original: Option<&Original>,
    matches: &[Option<Near>],
    lines: &mut Vec<Line>,
) -> Result<()> {
    let mut first = 0;
    let (mut all, mut few) = (0, 0);
    let everything = OnceCell::new();
    for mesh in &figure.meshes {
        let start = first;
        first += mesh.places.len();
        if mesh.held.is_none() {
            continue;
        }
        let edges = mesh
            .triangles
            .iter()
            .flat_map(|[a, b, c]| [(a, b), (b, c), (c, a)]);
        let edges: HashSet<_> = edges.map(|(a, b)| (*a.min(b), *a.max(b))).collect();
        let far = |a: Option<usize>, b: Option<usize>| {
            let two = (a?, b?);
            (rig.steps(two.0, two.1)? >= APART).then_some((two.0.min(two.1), two.0.max(two.1)))
        };
        let own = OnceCell::new();
        let in_original = |a: usize, b: usize| {
            let Some(original) = original else {
                return false;
            };
            let far = |a: usize, b: usize| {
                far(original.bones.of_figure[a], original.bones.of_figure[b]).is_some()
            };
            let places = |point: usize| matches[start + point].iter().flat_map(Near::most);
            // Of two bones that hold as much of one place, either may be the one that counts.
            let any_far = |one: &[usize], other: &[usize]| {
                one.iter().any(|a| other.iter().any(|b| far(*a, *b)))
            };
            let ways = places(a).flat_map(|a| places(b).map(move |b| any_far(&a, &b)));
            let ways: BTreeSet<_> = ways.collect();
            if ways.len() < 2 {
                return ways.contains(&true);
            }
            // An end is on layers that hang on different bones. Then the middle of the edge tells
            // whether one layer of the original goes across too.
            let own = own.get_or_init(|| named(original.figure, &mesh.name));
            let ((one, facing), (other, other_facing)) = (mesh.at_rest(a), mesh.at_rest(b));
            let half = |one: Point, other: Point| {
                std::array::from_fn(|axis| f64::midpoint(one[axis], other[axis]))
            };
            let (place, facing) = (half(one, other), half(facing, other_facing));
            let near = own.find(place, facing).or_else(|| {
                let meshes = original.figure.meshes.iter().enumerate();
                let all = everything.get_or_init(|| Surface::new(meshes));
                all.find(place, facing)
            });
            near.iter().flat_map(Near::held).any(|held| {
                let held = || held.iter().filter(|(_, share)| *share > REACHES);
                held().any(|(a, _)| held().any(|(b, _)| far(*a, *b)))
            })
        };
        let mut pairs = BTreeMap::new();
        for (a, b) in &edges {
            let Some(pair) = far(holders[start + a], holders[start + b]) else {
                continue;
            };
            if !in_original(*a, *b) {
                *pairs.entry(pair).or_insert(0_usize) += 1;
            }
        }
        no_heap(own.get().into_iter().chain(everything.get()))?;
        all += edges.len();
        let count: usize = pairs.values().sum();
        if count <= FEW_EDGES {
            few += count;
            continue;
        }
        let worst = pairs.iter().max_by_key(|(_, count)| **count);
        let between = worst.map(|((a, b), _)| [*a, *b].map(|bone| rig.bones[bone].name.as_str()));
        lines.push(Line {
            check: "ties",
            outcome: Outcome::Refused,
            words: vec![
                ("mesh", json!(mesh.name)),
                ("edges", json!(count)),
                ("most_between", json!(between)),
            ],
        });
    }
    lines.push(Line {
        check: "ties",
        outcome: Outcome::Ok,
        words: vec![("edges", json!(all)), ("apart", json!(few))],
    });
    Ok(())
}

pub fn when(figure: &Figure, (movement, moment): Moment) -> [(&'static str, Value); 3] {
    let movement = &figure.movements[movement];
    let seconds = (movement.moments[moment] * 1_000.0).round() / 1_000.0;
    [
        ("movement", json!(movement.name)),
        ("seconds", json!(seconds)),
        ("pose", json!(moment)),
    ]
}

/// The bones with the largest numbers.
pub fn worst_bones<T: Copy + Into<f64>>(
    rig: &Rig,
    bones: BTreeMap<usize, T>,
    shown: fn(T) -> Value,
) -> Value {
    let mut bones: Vec<_> = bones.into_iter().collect();
    // Those with the same number stay in the order of the rig.
    bones.sort_by(|a, b| b.1.into().total_cmp(&a.1.into()));
    let bones = bones.iter().take(WORST_BONES);
    let bones = bones.map(|(bone, number)| (rig.bones[*bone].name.clone(), shown(*number)));
    Value::Object(bones.collect())
}

/// Whether the points are where the original has them.
fn like(
    rig: &Rig,
    figure: &Figure,
    holders: &[Option<usize>],
    matches: &[Option<Near>],
    seen: &Seen,
    lines: &mut Vec<Line>,
) {
    let mut first = 0;
    for mesh in &figure.meshes {
        let points = first..first + mesh.places.len();
        first = points.end;
        let compared = matches[points.clone()].iter().flatten().count();
        let off = |point: &usize| seen.off[*point].over > 0.0;
        let over: Vec<_> = points.clone().filter(off).collect();
        let mut words = vec![
            ("mesh", json!(mesh.name)),
            ("points", json!(over.len())),
            ("compared", json!(compared)),
            ("of", json!(mesh.places.len())),
        ];
        let left_out = mesh.places.len() - compared;
        if left_out > FEW_LEFT_OUT || compared == 0 {
            let mut bones = BTreeMap::new();
            for point in points.clone().filter(|point| matches[*point].is_none()) {
                if let Some(bone) = holders[point] {
                    *bones.entry(bone).or_insert(0_u32) += 1;
                }
            }
            lines.push(Line {
                check: "like",
                outcome: Outcome::Reported,
                words: vec![
                    ("mesh", json!(mesh.name)),
                    ("not_compared", json!(left_out)),
                    ("of", json!(mesh.places.len())),
                    ("bones", worst_bones(rig, bones, |count| json!(count))),
                ],
            });
        }
        if over.len() <= FEW_POINTS {
            continue;
        }
        let worst = over
            .iter()
            .max_by(|a, b| seen.off[**a].far.total_cmp(&seen.off[**b].far));
        if let Some(point) = worst {
            words.push(("cm", cm(seen.off[*point].far)));
            words.extend(when(figure, seen.off[*point].when));
        }
        let mut bones = BTreeMap::new();
        for point in over {
            if let Some(bone) = holders[point] {
                let worst = bones.entry(bone).or_insert(0.0_f64);
                *worst = worst.max(seen.off[point].far);
            }
        }
        words.push(("bones", worst_bones(rig, bones, cm)));
        lines.push(Line {
            check: "like",
            outcome: Outcome::Refused,
            words,
        });
    }
    lines.push(Line {
        check: "like",
        outcome: Outcome::Ok,
        words: vec![
            ("compared", json!(matches.iter().flatten().count())),
            ("of", json!(matches.len())),
            ("cm", cm(seen.fine)),
        ],
    });
}

/// The worst of a fault that several points or moments have.
#[derive(Default)]
pub struct Worst<T> {
    /// How bad it is, only to find the worst.
    bad: f64,
    pub what: T,
    when: Moment,
    movements: BTreeSet<usize>,
    /// Which points have it, or other things with numbers.
    pub points: BTreeSet<usize>,
}

impl<T> Worst<T> {
    /// Of two that are as bad the first counts.
    pub fn meet(&mut self, bad: f64, point: usize, when: Moment, what: T) {
        self.movements.insert(when.0);
        self.points.insert(point);
        if bad > self.bad {
            (self.bad, self.what, self.when) = (bad, what, when);
        }
    }

    /// When it is worst, and in which movements it is at all.
    pub fn when(&self, figure: &Figure) -> impl Iterator<Item = (&'static str, Value)> {
        let names = self.movements.iter();
        let names = names.map(|movement| figure.movements[*movement].name.as_str());
        let movements = ("movements", json!(names.collect::<Vec<_>>()));
        when(figure, self.when).into_iter().chain([movements])
    }
}

/// One thing that is said about several movements.
#[derive(Default)]
struct Group {
    depth: Depth,
    movements: BTreeSet<usize>,
}

impl Group {
    fn add(&mut self, depth: Depth) {
        self.movements.insert(depth.when.0);
        if depth.own > self.depth.own {
            self.depth = depth;
        }
    }

    fn words(&self, rig: &Rig, figure: &Figure) -> Vec<(&'static str, Value)> {
        let depth = &self.depth;
        let mut words = vec![("cm", cm(depth.own))];
        words.extend(depth.bone.map(|bone| ("at", json!(rig.bones[bone].name))));
        words.extend(depth.original.map(|depth| ("original_cm", cm(depth))));
        words.extend(when(figure, depth.when));
        let names = self.movements.iter();
        let names = names.map(|movement| figure.movements[*movement].name.as_str());
        words.push(("movements", json!(names.collect::<Vec<_>>())));
        words
    }
}

/// Whether a limb is in the body.
fn inside(rig: &Rig, figure: &Figure, seen: &Seen, known: &[Known], lines: &mut Vec<Line>) {
    let mut refused: BTreeMap<_, Group> = BTreeMap::new();
    let mut listed: Vec<Group> = known.iter().map(|_| Group::default()).collect();
    // Which of them are there, however deep.
    let mut there = vec![false; known.len()];
    let mut rest: BTreeMap<_, f64> = BTreeMap::new();
    let names = |pair: &(usize, usize)| [pair.0, pair.1].map(|part| rig.chains[part].name.as_str());
    for ((pair, movement), Depths { deepest, worse }) in &seen.inside {
        let names = names(pair);
        let is_it = |fault: &Known| {
            let [a, b] = &fault.between;
            let movement = &figure.movements[*movement].name;
            (names == [a, b] || names == [b, a])
                && (fault.movements.is_empty() || fault.movements.contains(movement))
        };
        let mut entries: Vec<_> = (0..known.len()).filter(|at| is_it(&known[*at])).collect();
        let was_listed = !entries.is_empty();
        if deepest.own > DEEP {
            for entry in &entries {
                there[*entry] = true;
            }
        }
        entries.retain(|entry| deepest.own <= known[*entry].cm / 100.0 + LISTED);
        if worse.more() > SEEN {
            let group = refused.entry((*pair, "deeper than the original"));
            group.or_default().add(*worse);
        } else if deepest.own <= DEEP {
            let deep = rest.entry(*pair).or_default();
            *deep = deep.max(deepest.own);
        } else if let Some(entry) = entries.first() {
            listed[*entry].add(*deepest);
        } else {
            let why = if was_listed {
                "deeper than the list says"
            } else {
                "too deep"
            };
            refused.entry((*pair, why)).or_default().add(*deepest);
        }
    }
    for ((pair, why), group) in &refused {
        let mut words = vec![("between", json!(names(pair)))];
        words.extend(group.words(rig, figure));
        words.push(("why", json!(why)));
        lines.push(Line {
            check: "inside",
            outcome: Outcome::Refused,
            words,
        });
    }
    known_faults(rig, figure, known, listed.into_iter().zip(there), lines);
    let seen = rest.values().filter(|depth| **depth > SEEN);
    let deepest = rest.values().copied().fold(0.0, f64::max);
    lines.push(Line {
        check: "inside",
        outcome: Outcome::Ok,
        words: vec![("a_little", json!(seen.count())), ("cm", cm(deepest))],
    });
}

/// One line for all faults on the list, and one for those that are not there any more.
fn known_faults(
    rig: &Rig,
    figure: &Figure,
    known: &[Known],
    listed: impl Iterator<Item = (Group, bool)>,
    lines: &mut Vec<Line>,
) {
    let (mut there, mut repair, mut gone) = (Map::new(), Map::new(), Vec::new());
    let mut worst = Group::default();
    for (fault, (group, is_there)) in known.iter().zip(listed) {
        if !is_there {
            gone.push(fault.name.as_str());
        }
        if group.movements.is_empty() {
            continue;
        }
        there.insert(fault.name.clone(), cm(group.depth.own));
        repair.insert(fault.name.clone(), json!(fault.repair));
        worst.add(group.depth);
        worst.movements.extend(group.movements);
    }
    if !there.is_empty() {
        let mut words = vec![("faults", Value::Object(there))];
        words.extend(worst.words(rig, figure));
        words.push(("repair", Value::Object(repair)));
        lines.push(Line {
            check: "inside",
            outcome: Outcome::Known,
            words,
        });
    }
    if !gone.is_empty() {
        lines.push(Line {
            check: "inside",
            outcome: Outcome::Reported,
            words: vec![
                ("faults", json!(gone)),
                ("why", json!("not there any more; take them off the list")),
            ],
        });
    }
}

/// Whether anything is in the ground.
fn ground(rig: &Rig, figure: &Figure, seen: &Seen, lines: &mut Vec<Line>) {
    let (mut worse, mut same, mut rest) = (Group::default(), Group::default(), 0.0_f64);
    for depths in &seen.ground {
        if depths.worse.more() > SEEN {
            worse.add(depths.worse);
        } else if depths.deepest.own > SEEN {
            same.add(depths.deepest);
        } else {
            rest = rest.max(depths.deepest.own);
        }
    }
    for (group, outcome) in [(worse, Outcome::Refused), (same, Outcome::Reported)] {
        if !group.movements.is_empty() {
            let words = group.words(rig, figure);
            lines.push(Line {
                check: "ground",
                outcome,
                words,
            });
        }
    }
    lines.push(Line {
        check: "ground",
        outcome: Outcome::Ok,
        words: vec![("cm", cm(rest))],
    });
}

/// A word of a line as text. Names come from files, so nothing in them may look like
/// another line.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => {
            let plain = |letter: char| letter.is_alphanumeric() || "_-.:/".contains(letter);
            if !text.is_empty() && text.chars().all(plain) {
                text.clone()
            } else {
                format!("{text:?}")
            }
        }
        Value::Array(list) => list.iter().map(shown).collect::<Vec<_>>().join(","),
        Value::Object(object) => {
            let pairs = object.iter();
            let pairs =
                pairs.map(|(key, value)| format!("{}:{}", shown(&json!(key)), shown(value)));
            pairs.collect::<Vec<_>>().join(",")
        }
        other => other.to_string(),
    }
}

impl Line {
    pub fn text(&self) -> String {
        // When a fault will be repaired is only in the report: that may be a long text.
        let words = self.words.iter().filter(|(key, _)| *key != "repair");
        let words = words.map(|(key, value)| format!("{key}={} ", shown(value)));
        let words: String = words.collect();
        format!("check={} {words}result={}", self.check, self.outcome.name())
    }

    fn json(&self) -> Value {
        let mut object = Map::new();
        object.insert("check".to_owned(), json!(self.check));
        object.insert("result".to_owned(), json!(self.outcome.name()));
        for (key, value) in &self.words {
            object.insert((*key).to_owned(), value.clone());
        }
        Value::Object(object)
    }
}

/// What the command line asks for.
#[derive(Debug, Default)]
struct Wish {
    rig: String,
    figure: Vec<String>,
    meshes: Option<Vec<String>>,
    skin: Option<Vec<String>>,
    original: Option<String>,
    known: Option<String>,
    scale: Option<f64>,
    report: Option<String>,
}

impl Wish {
    fn read(arguments: impl IntoIterator<Item = String>) -> Option<Self> {
        let mut arguments = arguments.into_iter();
        let mut wish = Self {
            rig: arguments.next().filter(|rig| !rig.starts_with("--"))?,
            ..Self::default()
        };
        while let Some(argument) = arguments.next() {
            let slot = match argument.as_str() {
                "--meshes" | "--skin" => {
                    let names = arguments.next()?;
                    let names = names.split(',').map(str::to_owned).collect();
                    let slot = if argument == "--skin" {
                        &mut wish.skin
                    } else {
                        &mut wish.meshes
                    };
                    if slot.replace(names).is_some() {
                        return None;
                    }
                    continue;
                }
                "--scale" if wish.scale.is_none() => {
                    let scale = arguments.next()?.parse().ok();
                    wish.scale =
                        Some(scale.filter(|scale: &f64| scale.is_normal() && *scale > 0.0)?);
                    continue;
                }
                "--original" => &mut wish.original,
                "--known" => &mut wish.known,
                "--report" => &mut wish.report,
                option if option.starts_with("--") => return None,
                _ => {
                    wish.figure.push(argument);
                    continue;
                }
            };
            if slot.replace(arguments.next()?).is_some() {
                return None;
            }
        }
        (1..=MAXIMUM_FILES)
            .contains(&wish.figure.len())
            .then_some(wish)
    }
}

fn load_figure(wish: &Wish) -> Result<Figure> {
    let first = &wish.figure[0];
    let bytes = read_bounded(Path::new(first), MAXIMUM_GLB_BYTES)?;
    if bytes.starts_with(b"glTF") {
        if wish.figure.len() > 1 || wish.scale.is_some() {
            return Err(
                "compare one .glb at a time, and without --scale: its unit is a metre".to_owned(),
            );
        }
        return Figure::of_glb(&bytes, wish.meshes.as_deref())
            .map_err(|error| format!("{first}: {error}"));
    }
    if wish.original.is_some() || wish.meshes.is_some() || wish.skin.is_some() {
        return Err("--original, --meshes and --skin are only for a .glb".to_owned());
    }
    let scale = wish
        .scale
        .ok_or("a finished file needs --scale, the \"scale\" of its recipe")?;
    let models = wish.figure.iter().map(|path| {
        let bytes = read_bounded(Path::new(path), MAXIMUM_MODEL_BYTES as u64)?;
        let model = Model::read(&bytes).map_err(|error| format!("{path}: {error}"))?;
        Ok((path.clone(), model))
    });
    Figure::of_models(&models.collect::<Result<Vec<_>>>()?, scale)
}

/// Runs the command. None if its arguments are wrong.
pub fn run(arguments: impl IntoIterator<Item = String>) -> Option<Result<()>> {
    Wish::read(arguments).map(|wish| compare_files(&wish))
}

fn compare_files(wish: &Wish) -> Result<()> {
    let rig = Rig::load(Path::new(&wish.rig)).map_err(|error| format!("{}: {error}", wish.rig))?;
    let known = wish
        .known
        .as_ref()
        .map(|path| load_known(Path::new(path), &rig).map_err(|error| format!("{path}: {error}")));
    let known = known.transpose()?.unwrap_or_default();
    let mut figure = load_figure(wish)?;
    figure.mark_skin(wish.skin.as_deref().unwrap_or_default())?;
    let original = wish.original.as_ref().map(|path| {
        let bytes = read_bounded(Path::new(path), MAXIMUM_GLB_BYTES)?;
        Figure::of_glb(&bytes, None).map_err(|error| format!("{path}: {error}"))
    });
    let mut original = original.transpose()?;
    if let Some(original) = &mut original {
        original.add_helpers(&rig, &figure);
    }
    let lines = compare(&rig, &figure, original.as_ref(), &known)?;
    let refused = lines
        .iter()
        .filter(|line| line.outcome == Outcome::Refused)
        .count();
    let result = if refused == 0 {
        Outcome::Ok
    } else {
        Outcome::Refused
    };
    let (points, moments) = (figure.point_count(), figure.moment_count());
    let metres = (figure.height() * 100.0).round() / 100.0;
    if let Some(path) = &wish.report {
        let report = json!({
            "format": "tilewright.compare-report/1",
            "figure": wish.figure,
            "original": wish.original,
            "metres": metres,
            "points": points,
            "movements": figure.movements.len(),
            "moments": moments,
            "result": result.name(),
            "lines": lines.iter().map(Line::json).collect::<Vec<_>>(),
        });
        let mut text = serde_json::to_vec_pretty(&report)
            .map_err(|error| format!("cannot write the report: {error}"))?;
        text.push(b'\n');
        persist_new(Path::new(path), &[&text])?;
    }
    for line in &lines {
        println!("{}", line.text());
    }
    let name = &wish.figure[0];
    println!(
        "figure={} metres={metres} points={points} movements={} moments={moments} result={}",
        shown(&json!(name)),
        figure.movements.len(),
        result.name()
    );
    if refused > 0 {
        return Err(format!("{refused} of the checks on {name} failed"));
    }
    Ok(())
}
