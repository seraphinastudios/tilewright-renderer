// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A figure made of tubes, clean and with one fault each.

use crate::{
    compare::{Line, Outcome, compare, run},
    figure::Figure,
    model_tests::{File, made},
    nearest::Surface,
    rig::{Known, Rig, read_known},
};
use serde_json::{Value, json};
use std::fs;

pub(crate) type Point = [f64; 3];

/// Name, number of the parent, and place at rest.
pub(crate) const BONES: [(&str, Option<usize>, Point); 16] = [
    ("Hips", None, [0.0, 0.8, 0.0]),
    ("Back", Some(0), [0.0, 1.0, 0.0]),
    ("Chest", Some(1), [0.0, 1.15, 0.0]),
    ("Neck", Some(2), [0.0, 1.3, 0.0]),
    ("Arm.L", Some(2), [0.2, 1.2, 0.0]),
    ("Elbow.L", Some(4), [0.45, 1.2, 0.0]),
    ("Wrist.L", Some(5), [0.7, 1.2, 0.0]),
    ("Finger.L", Some(6), [0.8, 1.2, 0.0]),
    ("FingerEnd.L", Some(7), [0.88, 1.2, 0.0]),
    ("Leg.L", Some(0), [0.1, 0.75, 0.0]),
    ("Knee.L", Some(9), [0.1, 0.4, 0.0]),
    ("Ankle.L", Some(10), [0.1, 0.08, 0.0]),
    ("Leg.R", Some(0), [-0.1, 0.75, 0.0]),
    ("Knee.R", Some(12), [-0.1, 0.4, 0.0]),
    ("Ankle.R", Some(13), [-0.1, 0.08, 0.0]),
    ("Thing.L", Some(6), [0.75, 1.15, 0.0]),
];
const WRIST: usize = 6;
const FINGER: usize = 7;
const FINGER_END: usize = 8;
const LEG: usize = 9;
const OTHER_LEG: usize = 12;

/// The bone, where the tube begins and ends, and how thick it is.
const TUBES: [(usize, Point, Point, f64); 14] = [
    (0, [0.0, 0.76, 0.0], [0.0, 0.98, 0.0], 0.14),
    (1, [0.0, 0.98, 0.0], [0.0, 1.14, 0.0], 0.14),
    (2, [0.0, 1.14, 0.0], [0.0, 1.3, 0.0], 0.14),
    (3, [0.0, 1.3, 0.0], [0.0, 1.5, 0.0], 0.08),
    (4, [0.2, 1.2, 0.0], [0.45, 1.2, 0.0], 0.04),
    (5, [0.45, 1.2, 0.0], [0.7, 1.2, 0.0], 0.04),
    (WRIST, [0.7, 1.2, 0.0], [0.8, 1.2, 0.0], 0.03),
    (FINGER, [0.8, 1.2, 0.0], [0.88, 1.2, 0.0], 0.01),
    (LEG, [0.1, 0.75, 0.0], [0.1, 0.4, 0.0], 0.06),
    (10, [0.1, 0.4, 0.0], [0.1, 0.08, 0.0], 0.06),
    (11, [0.1, 0.08, 0.0], [0.1, 0.0, 0.0], 0.06),
    (OTHER_LEG, [-0.1, 0.75, 0.0], [-0.1, 0.4, 0.0], 0.06),
    (13, [-0.1, 0.4, 0.0], [-0.1, 0.08, 0.0], 0.06),
    (14, [-0.1, 0.08, 0.0], [-0.1, 0.0, 0.0], 0.06),
];

pub(crate) fn number(index: usize) -> f64 {
    f64::from(u32::try_from(index).expect("a small number"))
}

/// A turn around x or z, in degrees.
pub(crate) fn turn(axis: usize, degrees: f64) -> Vec<f64> {
    let (sin, cos) = (degrees.to_radians() / 2.0).sin_cos();
    let mut turn = vec![0.0; 4];
    (turn[axis], turn[3]) = (sin, cos);
    turn
}

/// The bone, "rotation" or "translation", and for each second its value.
pub(crate) type Channel = (usize, &'static str, Vec<Vec<f64>>);

#[derive(Clone)]
pub(crate) struct Made {
    /// How many parts each tube has along it.
    rows: usize,
    names: Vec<&'static str>,
    pub(crate) places: Vec<Point>,
    pub(crate) facings: Vec<Point>,
    pub(crate) bones: Vec<usize>,
    pub(crate) triangles: Vec<[usize; 3]>,
    pub(crate) clips: Vec<(&'static str, Vec<Channel>)>,
}

impl Made {
    pub(crate) fn new() -> Self {
        Self::with_rows(6)
    }

    fn with_rows(rows: usize) -> Self {
        let mut made = Self {
            rows,
            ..Self::bare()
        };
        for (bone, from, to, radius) in TUBES {
            made.tube(bone, from, to, radius);
        }
        made
    }

    pub(crate) fn set_rows(&mut self, rows: usize) {
        self.rows = rows;
    }

    /// Only the bones and their clips.
    pub(crate) fn bare() -> Self {
        Self {
            rows: 6,
            names: BONES.iter().map(|(name, _, _)| *name).collect(),
            places: Vec::new(),
            facings: Vec::new(),
            bones: Vec::new(),
            triangles: Vec::new(),
            clips: vec![
                (
                    "Walk",
                    vec![
                        (
                            4,
                            "rotation",
                            vec![turn(2, -75.0), turn(2, -70.0), turn(2, -75.0)],
                        ),
                        (
                            FINGER,
                            "rotation",
                            vec![turn(2, 0.0), turn(2, -80.0), turn(2, 0.0)],
                        ),
                        (
                            LEG,
                            "rotation",
                            vec![turn(0, 25.0), turn(0, -25.0), turn(0, 25.0)],
                        ),
                        (
                            OTHER_LEG,
                            "rotation",
                            vec![turn(0, -25.0), turn(0, 25.0), turn(0, -25.0)],
                        ),
                    ],
                ),
                ("Stand", vec![(4, "rotation", vec![turn(2, -75.0)])]),
            ],
        }
    }

    pub(crate) fn tube(&mut self, bone: usize, from: Point, to: Point, radius: f64) {
        const AROUND: usize = 12;
        let first = self.places.len();
        // Those along y have x and z around them, those along x have y and z.
        let side = usize::from(from[1].total_cmp(&to[1]).is_eq());
        for row in 0..=self.rows {
            for column in 0..AROUND {
                let share = number(row) / number(self.rows);
                let (sin, cos) =
                    (number(column) / number(AROUND) * std::f64::consts::TAU).sin_cos();
                let mut facing = [0.0; 3];
                (facing[side], facing[2]) = (cos, sin);
                self.facings.push(facing);
                self.places.push(std::array::from_fn(|axis| {
                    from[axis] + (to[axis] - from[axis]) * share + facing[axis] * radius
                }));
                self.bones.push(bone);
                if row > 0 {
                    let at = |row: usize, column: usize| first + row * AROUND + column % AROUND;
                    let below = [at(row - 1, column), at(row - 1, column + 1)];
                    let above = [at(row, column), at(row, column + 1)];
                    self.triangles.push([below[0], below[1], above[1]]);
                    self.triangles.push([below[0], above[1], above[0]]);
                }
            }
        }
    }

    /// The bones and the clips, and the mesh if `on_bones`.
    pub(crate) fn file(&self, on_bones: bool) -> File {
        let mut file = File::new();
        file.json["animations"] = json!([]);
        file.push("materials", json!({"name": "Skin"}));
        let mut matrices = Vec::new();
        for (index, (_, parent, place)) in BONES.iter().enumerate() {
            let from = parent.map_or([0.0; 3], |parent| BONES[parent].2);
            let shift: Point = std::array::from_fn(|axis| place[axis] - from[axis]);
            let children: Vec<_> = (0..BONES.len())
                .filter(|b| BONES[*b].1 == Some(index))
                .collect();
            let mut node = json!({"name": self.names[index], "translation": shift});
            if !children.is_empty() {
                node["children"] = json!(children);
            }
            file.push("nodes", node);
            let mut matrix = [0.0; 16];
            for at in [0, 5, 10, 15] {
                matrix[at] = 1.0;
            }
            for (slot, part) in matrix[12..15].iter_mut().zip(place) {
                *slot = -part;
            }
            matrices.push(matrix);
        }
        let matrices = file.floats("MAT4", &matrices);
        let joints: Vec<_> = (0..BONES.len()).collect();
        file.json["skins"] = json!([{"joints": joints, "inverseBindMatrices": matrices}]);
        for (name, channels) in &self.clips {
            let (mut samplers, mut moved) = (Vec::new(), Vec::new());
            for (node, path, values) in channels {
                let times: Vec<_> = (0..values.len()).map(|time| [number(time) / 2.0]).collect();
                let input = file.floats("SCALAR", &times);
                let kind = if *path == "rotation" { "VEC4" } else { "VEC3" };
                let output = file.floats(kind, values);
                let target = json!({"node": node, "path": path});
                moved.push(json!({"sampler": samplers.len(), "target": target}));
                samplers.push(json!({"input": input, "output": output}));
            }
            let animation = json!({"name": name, "samplers": samplers, "channels": moved});
            file.push("animations", animation);
        }
        if on_bones {
            self.put_on_bones(&mut file, "skin");
        }
        file
    }

    fn put_on_bones(&self, file: &mut File, name: &str) {
        let mut primitive = self.shape(file);
        let held: Vec<_> = self
            .bones
            .iter()
            .map(|bone| [number(*bone), 0.0, 0.0, 0.0])
            .collect();
        let joints = file.numbers("VEC4", 5_121, false, &held);
        let weights = file.floats("VEC4", &vec![[1.0, 0.0, 0.0, 0.0]; held.len()]);
        primitive["attributes"]["JOINTS_0"] = json!(joints);
        primitive["attributes"]["WEIGHTS_0"] = json!(weights);
        let mesh = file.push("meshes", json!({"primitives": [primitive]}));
        file.push("nodes", json!({"name": name, "mesh": mesh, "skin": 0}));
    }

    pub(crate) fn shape(&self, file: &mut File) -> Value {
        let place = file.floats("VEC3", &self.places);
        let facing = file.floats("VEC3", &self.facings);
        let corners: Vec<_> = self
            .triangles
            .iter()
            .flatten()
            .map(|c| [number(*c)])
            .collect();
        let corners = file.numbers("SCALAR", 5_123, false, &corners);
        json!({"indices": corners, "material": 0,
            "attributes": {"POSITION": place, "NORMAL": facing}})
    }

    fn without_trunk(mut self) -> Self {
        self.triangles.retain(|corners| self.bones[corners[0]] > 2);
        self
    }

    /// Turns the skin of some bones inside out.
    fn inside_out(mut self, bones: std::ops::RangeInclusive<usize>) -> Self {
        for (facing, bone) in self.facings.iter_mut().zip(&self.bones) {
            if bones.contains(bone) {
                *facing = facing.map(|part| -part);
            }
        }
        self
    }

    fn figure(&self) -> Figure {
        Figure::of_glb(&self.file(true).bytes(), None).expect("a figure")
    }

    /// Turns the left leg up through the trunk in a movement of its own.
    fn with_leg_in_trunk(mut self, degrees: f64) -> Self {
        self.clips.push((
            "Sit",
            vec![(LEG, "rotation", vec![turn(0, 0.0), turn(0, degrees)])],
        ));
        self
    }
}

pub(crate) fn rig_file() -> Value {
    let bones = BONES.iter().map(|(name, parent, _)| match parent {
        Some(parent) => json!({"name": name, "parent": BONES[*parent].0}),
        None => json!({"name": name}),
    });
    json!({
        "format": "tilewright.rig/1",
        "bones": bones.collect::<Vec<_>>(),
        "folds": {"FingerEnd.L": "Finger.L"},
        "fine": ["Finger.L", "Thing.L"],
        "trunk": ["Hips", "Back", "Chest", "Neck"],
        "limbs": {
            "arm_l": ["Arm.L", "Elbow.L", "Wrist.L"],
            "leg_l": ["Leg.L", "Knee.L", "Ankle.L"],
            "leg_r": ["Leg.R", "Knee.R", "Ankle.R"],
        },
    })
}

fn rig() -> Rig {
    Rig::read(rig_file().to_string().as_bytes()).expect("a rig")
}

fn known(cm: f64) -> Vec<Known> {
    let faults = json!({"format": "tilewright.known-faults/1", "faults": [
        {"name": "sits in itself", "repair": "2027-01-31", "between": ["leg_l", "trunk"],
         "movements": ["Sit"], "cm": cm}]});
    read_known(faults.to_string().as_bytes(), &rig()).expect("a list")
}

/// The lines about what is not good.
fn faults(figure: &Made, original: Option<&Made>, known: &[Known]) -> Vec<String> {
    let original = original.map(Made::figure);
    let lines = compare(&rig(), &figure.figure(), original.as_ref(), known).expect("a report");
    let faults = lines.iter().filter(|line| line.outcome != Outcome::Ok);
    faults.map(Line::text).collect()
}

pub(crate) fn assert_one(faults: &[String], parts: &[&str]) {
    let [fault] = faults else {
        panic!("one fault and not {faults:#?}");
    };
    for part in parts {
        assert!(fault.contains(part), "{part} is not in: {fault}");
    }
}

#[test]
fn a_clean_figure_is_silent() {
    let none: [String; 0] = [];
    assert_eq!(faults(&Made::new(), Some(&Made::new()), &[]), none);
    assert_eq!(faults(&Made::new(), None, &[]), none);
    let lines = compare(&rig(), &Made::new().figure(), None, &[]).expect("a report");
    let lines: Vec<_> = lines.iter().map(|line| line.check).collect();
    assert_eq!(lines, ["bones", "ties", "inside", "ground", "length"]);
}

#[test]
fn a_bone_may_be_missing_if_another_takes_its_points() {
    let mut figure = Made::new();
    figure.names[FINGER_END] = "something";
    assert!(faults(&figure, Some(&Made::new()), &[]).is_empty());
    figure.names[FINGER] = "something.else";
    let faults = faults(&figure, None, &[]);
    assert_one(
        &faults,
        &[
            "check=bones",
            "unknown=2",
            "missing=finger.l",
            "result=refused",
        ],
    );
}

#[test]
fn points_on_the_wrong_bone_are_found() {
    let mut figure = Made::new();
    let hand = figure
        .bones
        .iter()
        .position(|bone| *bone == WRIST)
        .expect("a hand");
    // Two rings in the middle of the hand.
    figure.bones[hand + 24..hand + 48].fill(OTHER_LEG);
    let alone = faults(&figure, None, &[]);
    let ties = [
        "check=ties",
        "mesh=skin",
        "most_between=wrist.l,leg.r",
        "result=refused",
    ];
    assert_one(&alone, &ties);
    let compared = faults(&figure, Some(&Made::new()), &[]);
    let of = |check: &str| {
        compared
            .iter()
            .filter(|line| line.starts_with(check))
            .count()
    };
    assert_eq!(
        (of("check=ties"), of("check=like")),
        (1, 1),
        "{compared:#?}"
    );
    // As the original has it, it is not a fault of the figure.
    assert!(faults(&figure, Some(&figure), &[]).is_empty());
}

#[test]
fn a_finger_that_does_not_bend_is_found() {
    let mut figure = Made::new();
    for bone in &mut figure.bones {
        if *bone == FINGER {
            *bone = WRIST;
        }
    }
    assert!(faults(&figure, None, &[]).is_empty());
    let parts = [
        "check=like mesh=skin points=",
        "movement=walk seconds=0.5",
        "bones=wrist.l:",
        "result=refused",
    ];
    assert_one(&faults(&figure, Some(&Made::new()), &[]), &parts);
}

#[test]
fn a_limb_in_the_trunk_is_found() {
    let bad = Made::new().with_leg_in_trunk(180.0);
    let parts = [
        "check=inside between=trunk,leg_l",
        "movements=sit",
        "result=refused",
    ];
    let alone = faults(&bad, None, &[]);
    assert_one(&alone, &parts);
    assert_one(&alone, &["why=\"too deep\""]);
    let compared = faults(&bad, Some(&Made::new().with_leg_in_trunk(0.0)), &[]);
    let compared: Vec<_> = compared
        .into_iter()
        .filter(|line| !line.contains("check=like"))
        .collect();
    assert_one(&compared, &parts);
    assert_one(
        &compared,
        &["why=\"deeper than the original\"", "original_cm=0.0"],
    );
    // An original with the same fault does not make it good.
    assert_one(&faults(&bad, Some(&bad), &[]), &parts);
}

#[test]
fn a_known_fault_may_stay_but_not_grow() {
    let bad = Made::new().with_leg_in_trunk(180.0);
    let listed = faults(&bad, Some(&bad), &known(12.0));
    assert_one(&listed, &["faults=\"sits in itself\":8.3", "result=known"]);
    let grown = faults(&bad, Some(&bad), &known(6.0));
    assert_one(&grown, &["deeper than the list says", "result=refused"]);
    let gone = faults(&Made::new(), None, &known(12.0));
    assert_one(&gone, &["not there any more", "result=reported"]);
    // The list does not make it good if the original is better.
    let better = Made::new().with_leg_in_trunk(0.0);
    let worse = faults(&bad, Some(&better), &known(12.0));
    let worse: Vec<_> = worse
        .into_iter()
        .filter(|line| !line.contains("check=like"))
        .collect();
    assert_one(&worse, &["deeper than the original", "result=refused"]);
}

#[test]
fn a_known_fault_is_only_known_in_its_movements() {
    let bad = Made::new().with_leg_in_trunk(180.0);
    let mut list = known(12.0);
    list[0].movements = vec!["walk".to_owned()];
    let lines = faults(&bad, None, &list);
    assert_one(&lines[..1], &["too deep", "result=refused"]);
    assert_one(&lines[1..], &["not there any more"]);
    // Two entries for one fault: both are there.
    list.extend(known(12.0));
    list[0].movements.clear();
    assert_one(&faults(&bad, None, &list), &["result=known"]);
}

#[test]
fn a_fault_between_two_keys_is_found() {
    let mut figure = Made::new();
    let swing = vec![turn(0, 110.0), turn(0, 250.0)];
    figure.clips.push(("Swing", vec![(LEG, "rotation", swing)]));
    let parts = ["between=trunk,leg_l", "seconds=0.25", "result=refused"];
    assert_one(&faults(&figure, None, &[]), &parts);
}

#[test]
fn a_coarse_body_is_measured_too() {
    let coarse = Made::with_rows(2).with_leg_in_trunk(180.0);
    let parts = ["between=trunk,leg_l", "too deep", "result=refused"];
    assert_one(&faults(&coarse, None, &[]), &parts);
    let fine = Made::new().with_leg_in_trunk(180.0);
    assert_one(&faults(&fine, Some(&coarse), &[]), &parts);
}

#[test]
fn what_cannot_be_measured_is_named() {
    let bare = Made::new().with_leg_in_trunk(180.0).without_trunk();
    let line = faults(&bare, None, &[]);
    let parts = [
        "check=inside not_measured=hips,back,chest",
        "result=reported",
    ];
    assert_one(&line, &parts);
    // An original without a trunk does not say that nothing is in it.
    let bad = Made::new().with_leg_in_trunk(180.0);
    let lines = faults(&bad, Some(&bare), &known(12.0));
    let of = |part: &str| lines.iter().filter(|line| line.contains(part)).count();
    assert_eq!(of("result=refused"), 0, "{lines:#?}");
    assert_eq!(of("check=original not_measured=hips,back,chest"), 1);
}

#[test]
fn an_arm_in_the_bone_that_it_hangs_on_is_found() {
    let mut figure = Made::new();
    let through = vec![turn(1, 180.0)];
    figure.clips.push(("Reach", vec![(4, "rotation", through)]));
    let parts = ["between=trunk,arm_l", "at=chest", "result=refused"];
    assert_one(&faults(&figure, None, &[]), &parts);
}

#[test]
fn a_point_that_is_there_several_times_counts_once() {
    let mut figure = Made::new();
    let first = figure.places.len();
    for _ in 0..4 {
        figure.places.push([-0.1, 0.3, 0.0]);
        figure.facings.push([-1.0, 0.0, 0.0]);
        figure.bones.push(LEG + 1);
    }
    let corners = [first, first + 1, first + 2];
    figure.triangles.push(corners);
    figure.triangles.push(corners.map(|corner| corner + 1));
    assert!(faults(&figure, None, &[]).is_empty());
}

#[test]
fn points_without_a_place_on_the_original_are_reported() {
    let line = faults(&Made::new().inside_out(4..=6), Some(&Made::new()), &[]);
    let parts = [
        "check=like mesh=skin not_compared=252 of=1176 bones=arm.l:84,elbow.l:84,wrist.l:84",
        "result=reported",
    ];
    assert_one(&line, &parts);
    let figure = Made::new().inside_out(0..=15).figure();
    let error = compare(&rig(), &figure, Some(&Made::new().figure()), &[]).err();
    assert!(error.is_some_and(|error| error.contains("no point of the figure")));
}

#[test]
fn lost_and_shorter_movements_are_reported() {
    let mut figure = Made::new();
    figure.clips.truncate(1);
    let line = faults(&figure, Some(&Made::new()), &[]);
    assert_one(&line, &["check=original lost_movements=stand", "reported"]);
    let mut figure = Made::new();
    for (_, _, values) in &mut figure.clips[0].1 {
        values.pop();
    }
    let line = faults(&figure, Some(&Made::new()), &[]);
    assert_one(
        &line,
        &["check=original shorter_movements=walk", "reported"],
    );
}

#[test]
fn a_foot_in_the_ground_is_found() {
    let mut figure = Made::new();
    let low = vec![vec![0.0, 0.75, 0.0]];
    figure.clips[1].1.push((0, "translation", low));
    let alone = faults(&figure, None, &[]);
    assert_one(
        &alone,
        &["check=ground cm=5.0", "movements=stand", "result=reported"],
    );
    let compared = faults(&figure, Some(&Made::new()), &[]);
    let ground: Vec<_> = compared
        .into_iter()
        .filter(|line| line.contains("ground"))
        .collect();
    assert_one(&ground, &["cm=5.0", "original_cm=0.0", "result=refused"]);
}

/// The body without bones and with the shape of the only moment of "Stand": what is on some
/// bones of the left arm hangs down, and so much higher.
fn moved_by_another_program(bones: std::ops::RangeInclusive<usize>, more: f64) -> File {
    let made = Made::new();
    let (sin, cos) = (-75.0_f64).to_radians().sin_cos();
    let ways: Vec<Point> = (made.places.iter().zip(&made.bones))
        .map(|(place, bone)| {
            if !bones.contains(bone) {
                return [0.0; 3];
            }
            let [x, y] = [place[0] - 0.2, place[1] - 1.2];
            [x * cos - y * sin - x, x * sin + y * cos - y + more, 0.0]
        })
        .collect();
    without_bones(&made, &ways)
}

/// A mesh without bones, and how far each of its points is from its place at rest in the only
/// moment of "Stand".
fn without_bones(made: &Made, ways: &[Point]) -> File {
    let mut file = made.file(false);
    let mut primitive = made.shape(&mut file);
    let target = file.floats("VEC3", ways);
    primitive["targets"] = json!([{"POSITION": target}]);
    let mesh = file.push("meshes", json!({"primitives": [primitive]}));
    let node = file.push("nodes", json!({"name": "gloves", "mesh": mesh}));
    let (input, output) = (
        file.floats("SCALAR", &[[0.0]]),
        file.floats("SCALAR", &[[1.0]]),
    );
    let list = |value: &mut Value, more: Value| value.as_array_mut().expect("a list").push(more);
    let clips = &mut file.json["animations"];
    clips.as_array_mut().expect("a list").remove(0);
    let stand = &mut clips[0];
    let steps = json!({"input": input, "output": output, "interpolation": "STEP"});
    list(&mut stand["samplers"], steps);
    let shapes = json!({"sampler": 1, "target": {"node": node, "path": "weights"}});
    list(&mut stand["channels"], shapes);
    file
}

#[test]
fn a_mesh_that_another_program_moved_is_compared_too() {
    let figure = |more| {
        let bytes = moved_by_another_program(4..=8, more).bytes();
        Figure::of_glb(&bytes, None).expect("a figure")
    };
    // The original may be such a mesh as well.
    for original in [Made::new().figure(), figure(0.0)] {
        for (more, good) in [(0.0, true), (0.03, false)] {
            let lines = compare(&rig(), &figure(more), Some(&original), &[]).expect("a report");
            let refused: Vec<_> = lines
                .iter()
                .filter(|line| line.outcome == Outcome::Refused)
                .collect();
            assert_eq!(refused.is_empty(), good, "{}", lines[2].text());
            assert!(refused.iter().all(|line| line.check == "like"));
        }
    }
}

#[test]
fn a_slit_in_a_mesh_without_bones_may_open() {
    // At rest the ends of both sides are at the same places.
    let open = moved_by_another_program(5..=8, 0.0).bytes();
    let open = Figure::of_glb(&open, None).expect("a figure");
    let lines = compare(&rig(), &open, Some(&open), &[]).expect("a report");
    let refused = lines.iter().find(|line| line.outcome == Outcome::Refused);
    assert!(refused.is_none(), "{:?}", refused.map(Line::text));
}

#[test]
fn what_is_at_one_place_in_a_mesh_without_bones_may_move_apart() {
    let mut kinds: [Vec<(Point, Point)>; 4] = Default::default();
    // One point at rest, that becomes sixteen.
    for corner in 0..16 {
        let way = [number(corner % 4) * 0.03, 0.0, number(corner / 4) * 0.03];
        kinds[0].push(([0.0, 1.0, 0.0], way));
    }
    // Tips that lie on the opposite side at rest, and hang down later.
    for tip in 0..4 {
        for (share, down) in [(0.0, 0.0), (1.0, 0.0), (0.5, -0.1)] {
            let place = [(number(tip) + share) * 0.03, 1.0, 0.0];
            kinds[1].push((place, [0.0, down, 0.0]));
        }
    }
    // Strips 0.03 mm wide that move apart. Many are near a point, but one is the nearest.
    for strip in 0..60 {
        for (x, z) in [(0, 0.0), (1, 0.0), (0, 0.01)] {
            let place = [number(strip + x) * 0.000_03, 1.0, z];
            kinds[2].push((place, [number(strip) * 0.05, 0.0, 0.0]));
        }
    }
    // So many triangles at one place that the search may not look at all for each point.
    for _ in 0..1_000 {
        for place in [[0.0, 1.0, 0.0], [0.0, 1.0, 0.01], [0.01, 1.0, 0.0]] {
            kinds[3].push((place, [0.0; 3]));
        }
    }
    for (kind, points) in kinds.into_iter().enumerate() {
        let mut made = Made::bare();
        let (places, ways): (Vec<_>, Vec<_>) = points.into_iter().unzip();
        let all = places.len();
        made.facings = vec![[0.0, 1.0, 0.0]; all];
        made.bones = vec![0; all];
        made.places = places;
        // The first kind is a fan, the others are single triangles.
        made.triangles = if kind == 0 {
            (2..all).map(|last| [0, last - 1, last]).collect()
        } else {
            let first = (0..all).step_by(3);
            first.map(|first| [first, first + 1, first + 2]).collect()
        };
        let figure = Figure::of_glb(&without_bones(&made, &ways).bytes(), None).expect("a figure");
        let lines = compare(&rig(), &figure, Some(&figure), &[]).expect("a report");
        let refused = lines.iter().find(|line| line.outcome == Outcome::Refused);
        assert!(refused.is_none(), "{kind} {:?}", refused.map(Line::text));
    }
}

#[test]
fn a_tip_may_be_rounded_in_another_way() {
    // Tips that lie on the opposite side at rest, and hang down later.
    let file = |rounded: f64| {
        let mut made = Made::bare();
        let mut ways = Vec::new();
        for tip in 0..4 {
            made.triangles
                .push([0, 1, 2].map(|corner| tip * 3 + corner));
            for (share, up, down) in [(0.0, 0.0, 0.0), (1.0, 0.0, 0.0), (0.5, rounded, -0.1)] {
                let place = [(number(tip) + share) * 0.03, 1.0 + up, 0.0];
                made.places.push(place);
                ways.push([0.0, down, 0.0]);
            }
        }
        made.facings = vec![[0.0, 1.0, 0.0]; 12];
        made.bones = vec![0; 12];
        Figure::of_glb(&without_bones(&made, &ways).bytes(), None).expect("a figure")
    };
    let lines = compare(&rig(), &file(0.000_000_2), Some(&file(0.0)), &[]).expect("a report");
    let refused = lines.iter().find(|line| line.outcome == Outcome::Refused);
    assert!(refused.is_none(), "{:?}", refused.map(Line::text));
}

#[test]
fn the_order_of_triangles_in_the_original_changes_nothing() {
    // Two layers at the same places, on bones that are far apart. The figure is on both.
    let tube = |bones: &[usize]| {
        let mut made = Made::bare();
        for bone in bones {
            made.tube(*bone, [0.0, 0.76, 0.0], [0.0, 0.98, 0.0], 0.14);
        }
        made
    };
    let mut figure = tube(&[0]);
    for (place, bone) in figure.places.iter().zip(&mut figure.bones) {
        *bone = if place[1] > 0.88 { WRIST } else { 0 };
    }
    let mut original = tube(&[0, WRIST]);
    let mut texts = Vec::new();
    for _ in 0..8 {
        let lines = compare(&rig(), &figure.figure(), Some(&original.figure()), &[]);
        let lines = lines.expect("a report");
        texts.push(lines.iter().map(Line::text).collect::<Vec<_>>());
        // As with cards: one of each half after the other.
        let (one, other) = original.triangles.split_at(original.triangles.len() / 2);
        original.triangles = (one.iter().zip(other))
            .flat_map(|(one, other)| [*one, *other])
            .collect();
    }
    texts.dedup();
    assert_eq!(texts.len(), 1, "{texts:#?}");
}

#[test]
fn a_file_with_two_layers_at_one_place_is_like_itself() {
    // One hangs on far bones in turn, the other as a whole on one of them.
    for whole in [0, WRIST] {
        let mut made = Made::bare();
        for bone in [0, whole] {
            made.tube(bone, [0.0, 0.76, 0.0], [0.0, 0.98, 0.0], 0.14);
        }
        let layer = made.places.len() / 2;
        for (place, bone) in made.places.iter().zip(&mut made.bones).take(layer) {
            *bone = if (0.82..0.92).contains(&place[1]) {
                WRIST
            } else {
                0
            };
        }
        let faults = faults(&made, Some(&made), &[]);
        let refused = faults.iter().find(|line| line.contains("refused"));
        assert!(refused.is_none(), "{whole} {refused:?}");
    }
}

#[test]
fn two_pieces_that_touch_in_the_original_may_not_grow_together() {
    // The lower half on one bone, the upper on another. Where they meet, the figure has one
    // row of points, on either of the two.
    let (low, middle, high) = ([0.0, 0.7, 0.0], [0.0, 0.85, 0.0], [0.0, 1.0, 0.0]);
    for bones in [[0, WRIST], [WRIST, 0]] {
        let mut original = Made::bare();
        // Twice, side by side, so that enough edges go across.
        let mut figures = [Made::bare(), Made::bare()];
        for aside in [0.0, 0.5] {
            let at = |[x, y, z]: Point| [x + aside, y, z];
            original.tube(bones[0], at(low), at(middle), 0.14);
            original.tube(bones[1], at(middle), at(high), 0.14);
            for (seam, figure) in figures.iter_mut().enumerate() {
                figure.rows = 12;
                let first = figure.places.len();
                figure.tube(0, at(low), at(high), 0.14);
                for (index, bone) in figure.bones[first..].iter_mut().enumerate() {
                    *bone = match (index / 12).cmp(&6) {
                        std::cmp::Ordering::Less => bones[0],
                        std::cmp::Ordering::Equal => bones[seam],
                        std::cmp::Ordering::Greater => bones[1],
                    };
                }
            }
        }
        for figure in &figures {
            let faults = faults(figure, Some(&original), &[]);
            let ties = faults.iter().filter(|line| line.contains("check=ties"));
            assert_eq!(ties.count(), 1, "{bones:?} {faults:#?}");
        }
    }
}

#[test]
fn of_two_places_that_are_as_near_the_same_one_counts() {
    // Two layers at one place, in either order. They hang on one bone each, or both go from one
    // to the other and half way hang a little more on one of them.
    let one_each = [([0.0, 1.0], [0; 3]), ([0.0, 1.0], [WRIST; 3])];
    let half_way = [([0.0, 0.994], [0, WRIST, 0]), ([0.006, 1.0], [0, WRIST, 0])];
    for (layers, places) in [(one_each, 2), (half_way, 1)] {
        let mut made = Made::bare();
        for (layer, ([from, to], bones)) in layers.into_iter().enumerate() {
            let corners = [0, 1, 2].map(|corner| layer * 3 + corner);
            made.triangles.push(corners);
            made.places
                .extend([[from, 1.0, 0.0], [to, 1.0, 0.0], [0.5, 1.0, 0.1]]);
            made.bones.extend(bones);
        }
        made.facings = vec![[0.0, 1.0, 0.0]; 6];
        let bone = |made: &Made| {
            let figure = made.figure();
            let near = Surface::new(figure.meshes.iter().enumerate())
                .find([0.5, 1.0, 0.0], [0.0, 1.0, 0.0]);
            let near = near.expect("a place");
            assert_eq!(near.held().count(), places);
            near.bone()
        };
        let first = bone(&made);
        made.triangles.reverse();
        assert_eq!(bone(&made), first, "{places}");
    }
}

#[test]
fn a_point_between_two_bones_belongs_to_both() {
    // The figure has a point in the middle of each edge of the original.
    let tube = |rows| {
        let mut made = Made::bare();
        made.rows = rows;
        made.tube(0, [0.0, 0.76, 0.0], [0.0, 0.98, 0.0], 0.14);
        made
    };
    let (mut original, mut figure) = (tube(30), tube(60));
    for (index, bone) in original.bones.iter_mut().enumerate() {
        *bone = if (index / 12) % 2 == 0 { 0 } else { WRIST };
    }
    for (index, bone) in figure.bones.iter_mut().enumerate() {
        *bone = if (index / 12) % 4 < 2 { 0 } else { WRIST };
    }
    let mut texts = Vec::new();
    for turned in 0..6 {
        original.triangles.rotate_left(turned * 7);
        let (figure, original) = (figure.figure(), original.figure());
        let lines = compare(&rig(), &figure, Some(&original), &[]).expect("a report");
        let ties = lines
            .iter()
            .map(Line::text)
            .filter(|text| text.contains("check=ties"));
        texts.push(ties.collect::<Vec<_>>());
    }
    texts.dedup();
    assert_eq!(texts.len(), 1, "{texts:#?}");
    assert!(
        texts[0].iter().all(|text| text.ends_with("result=ok")),
        "{texts:#?}"
    );
}

/// Two tubes side by side, so that enough edges go across, with a bone for each row.
fn rows_on(rows: usize, bone: impl Fn(usize) -> usize) -> Made {
    let mut made = Made::bare();
    made.rows = rows;
    for aside in [0.0, 0.5] {
        made.tube(0, [aside, 0.7, 0.0], [aside, 1.0, 0.0], 0.14);
    }
    let points = made.bones.len() / 2;
    for (index, held) in made.bones.iter_mut().enumerate() {
        *held = bone(index % points / 12);
    }
    made
}

#[test]
fn a_small_share_of_a_bone_is_not_enough_to_go_across() {
    // The original changes from one bone to the other over the whole length.
    let original = rows_on(1, |row| [0, WRIST][row]);
    let figure = |first| rows_on(10, move |row| if row < first { 0 } else { WRIST });
    let ties = |figure: &Made, original: &Made| {
        let faults = faults(figure, Some(original), &[]);
        faults.iter().any(|line| line.contains("check=ties"))
    };
    assert!(!ties(&figure(5), &original));
    assert!(ties(&figure(3), &original));
    // Its lower half does, and at the upper end of that another piece begins.
    let mut original = Made::bare();
    for aside in [0.0, 0.5] {
        let [low, middle, high] = [0.7, 0.85, 1.0].map(|up| [aside, up, 0.0]);
        original.rows = 1;
        let first = original.bones.len();
        original.tube(0, low, middle, 0.14);
        original.bones[first..first + 12].fill(WRIST);
        original.tube(WRIST, middle, high, 0.14);
    }
    for seam in [0, WRIST] {
        let figure = rows_on(12, |row| match row {
            4 | 5 => 0,
            6 => seam,
            _ => WRIST,
        });
        assert!(ties(&figure, &original), "{seam}");
    }
}

#[test]
fn an_edge_goes_across_if_more_than_a_tenth_of_its_middle_does() {
    // One piece goes from one bone to another, and where it ends the next one begins on the
    // first. The middle of the last edge before that is 12.5 mm away, a tenth of 125 mm.
    let figure = rows_on(12, |row| if row == 4 || row == 5 { 0 } else { WRIST });
    for (length, torn) in [(0.124, false), (0.126, true)] {
        let mut original = Made::bare();
        original.rows = 1;
        for aside in [0.0, 0.5] {
            let [low, middle, high] = [0.85 - length, 0.85, 1.0].map(|up| [aside, up, 0.0]);
            let first = original.bones.len();
            original.tube(0, low, middle, 0.14);
            original.bones[first..first + 12].fill(WRIST);
            original.tube(WRIST, middle, high, 0.14);
        }
        let faults = faults(&figure, Some(&original), &[]);
        let ties = faults.iter().any(|line| line.contains("check=ties"));
        assert_eq!(ties, torn, "{length} {faults:#?}");
    }
}

#[test]
fn a_figure_may_have_longer_edges() {
    // The original goes from bone to bone, the figure from the first to the last at once.
    let original = rows_on(6, |row| [0, 0, 1, 2, 4, 5, WRIST][row]);
    let figure = rows_on(1, |row| [0, WRIST][row]);
    let faults = faults(&figure, Some(&original), &[]);
    let ties = faults.iter().find(|line| line.contains("check=ties"));
    assert!(ties.is_none(), "{ties:?}");
}

#[test]
fn a_figure_with_longer_edges_may_have_points_half_way_between_two_bones() {
    // A row of the figure is in the middle between two rows of the original. Both bones there are
    // far from that of the next row, or only one of them, and the figure is on that one.
    let half_way: [([usize; 7], [usize; 5]); 2] = [
        (
            [0, 0, WRIST, WRIST, WRIST, WRIST, WRIST],
            [0, 0, WRIST, WRIST, WRIST],
        ),
        (
            [2, 2, 4, WRIST, WRIST, WRIST, WRIST],
            [2, 2, WRIST, WRIST, WRIST],
        ),
    ];
    for (original, figure) in half_way {
        let (original, figure) = (
            rows_on(6, |row| original[row]),
            rows_on(4, |row| figure[row]),
        );
        let faults = faults(&figure, Some(&original), &[]);
        let ties = faults.iter().find(|line| line.contains("check=ties"));
        assert!(ties.is_none(), "{ties:?}");
    }
}

#[test]
fn the_middle_of_an_edge_belongs_to_the_mesh_of_its_name_first() {
    let half = || rows_on(6, |row| if row < 3 { 0 } else { WRIST });
    let figure = |others: &[(Made, &str)]| {
        let mut file = half().file(true);
        for (other, name) in others {
            other.put_on_bones(&mut file, name);
        }
        Figure::of_glb(&file.bytes(), None).expect("a figure")
    };
    let sleeve = figure(&[(half(), "sleeve")]);
    let whole = |bone| rows_on(6, move |_| bone);
    // Only the skin at the same place goes across. Without another sleeve that is enough.
    let layers = figure(&[(whole(0), "sleeve"), (whole(WRIST), "sleeve")]);
    let lining = figure(&[(whole(0), "lining")]);
    for (original, good) in [(layers, false), (lining, true)] {
        let lines = compare(&rig(), &sleeve, Some(&original), &[]).expect("a report");
        let mut lines = lines.iter().map(Line::text);
        let torn = lines.any(|line| line.contains("check=ties mesh=sleeve edges=48 "));
        assert_ne!(torn, good);
    }
}

#[test]
fn a_point_between_two_bones_finds_the_same_one_in_any_order_of_triangles() {
    // A flat sheet, half on each of two bones, and the points in the middle between them.
    let (columns, rows) = (8, 100);
    let mut sheet = Made::bare();
    for column in 0..=columns {
        for row in 0..=rows {
            let place = [(number(column) - 3.5) * 0.03, 1.0, number(row) * 0.03];
            sheet.places.push(place);
            sheet.facings.push([0.0, 1.0, 0.0]);
            sheet.bones.push(if column < 4 { 0 } else { WRIST });
            if column > 0 && row > 0 {
                let at = |column, row| column * (rows + 1) + row;
                let (one, other) = (at(column - 1, row - 1), at(column, row));
                sheet.triangles.push([one, at(column - 1, row), other]);
                sheet.triangles.push([one, other, at(column, row - 1)]);
            }
        }
    }
    let mut all = Vec::new();
    for _ in 0..6 {
        let figure = sheet.figure();
        let surface = Surface::new(figure.meshes.iter().enumerate());
        let bones = (0..rows * 2).map(|half| {
            let place = [0.0, 1.0, number(half) * 0.015];
            let near = surface.find(place, [0.0, 1.0, 0.0]);
            near.and_then(|near| near.bone())
        });
        all.push(bones.collect::<Vec<_>>());
        // As with cards: one of each half after the other.
        let (one, other) = sheet.triangles.split_at(sheet.triangles.len() / 2);
        sheet.triangles = (one.iter().zip(other))
            .flat_map(|(one, other)| [*one, *other])
            .collect();
    }
    all.dedup();
    assert_eq!(all.len(), 1);
}

#[test]
fn a_finished_file_is_tested_without_an_original() {
    let recipe = json!({
        "format": "tilewright.model-recipe/1", "kind": "body", "license": "CC0-1.0",
        "author": "Somebody", "source": "tubes", "scale": 0.5, "looks": "+z",
        "levels": [["skin"]], "surfaces": [{"material": "Skin"}],
        "movements": [{"name": "walk", "clip": "Walk"}, {"name": "sit", "clip": "Sit", "stops": true}],
    });
    for (degrees, good) in [(20.0, true), (180.0, false)] {
        let file = Made::new().with_leg_in_trunk(degrees).file(true);
        let model = made(&recipe, &file, None).expect("a model");
        let figure = Figure::of_models(&[("tubes".to_owned(), model)], 0.5).expect("a figure");
        let lines = compare(&rig(), &figure, None, &[]).expect("a report");
        let lines = lines.iter().filter(|line| line.outcome != Outcome::Ok);
        let lines: Vec<_> = lines.map(Line::text).collect();
        assert_eq!(lines.is_empty(), good, "{lines:#?}");
        assert!(good || lines[0].contains("between=trunk,leg_l"));
    }
}

#[test]
fn what_cannot_be_compared_is_an_error() {
    let mut other = Made::new();
    let error = |figure: &Made, original: &Made| {
        compare(&rig(), &figure.figure(), Some(&original.figure()), &[]).err()
    };
    for (name, _) in &mut other.clips {
        *name = if *name == "Walk" { "Fly" } else { "Swim" };
    }
    let none = error(&Made::new(), &other).expect("an error");
    assert!(none.contains("none of the movements"), "{none}");
    other.clips[0].0 = "Walk";
    let line = faults(&Made::new(), Some(&other), &[]);
    assert_one(&line, &["without_movements=stand", "result=reported"]);
    let mut file = Made::new().file(true);
    // The finger rests somewhere else.
    file.json["skins"][0]["joints"][FINGER] = json!(FINGER_END);
    file.json["skins"][0]["joints"][FINGER_END] = json!(FINGER);
    let moved = Figure::of_glb(&file.bytes(), None).expect("a figure");
    let error = compare(&rig(), &moved, Some(&Made::new().figure()), &[])
        .err()
        .expect("an error");
    assert!(error.contains("rests 8.0 cm from"), "{error}");
}

fn refused(change: impl FnOnce(&mut File)) -> String {
    let mut file = Made::new().file(true);
    change(&mut file);
    Figure::of_glb(&file.bytes(), None).err().expect("an error")
}

#[test]
fn figures_that_are_too_much_or_broken_are_refused() {
    let long = refused(|file| {
        let times = file.floats("SCALAR", &[[0.0], [1.0], [1.0e30]]);
        file.json["animations"][0]["samplers"][0]["input"] = json!(times);
    });
    assert!(long.contains("too long"), "{long}");
    let empty = refused(|file| file.json["animations"] = json!([]));
    assert!(empty.contains("no movements"), "{empty}");
    let bone = refused(|file| {
        let count = Made::new().places.len();
        let joints = file.numbers("VEC4", 5_121, false, &vec![[200.0, 0.0, 0.0, 0.0]; count]);
        file.json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(joints);
    });
    assert!(bone.contains("there is no bone 200"), "{bone}");
    let twice = refused(|file| file.json["nodes"][3]["name"] = json!("hips"));
    assert!(twice.contains("two bones are called"), "{twice}");
    let corner = refused(|file| {
        let corners = file.numbers("SCALAR", 5_123, false, &[[0.0], [1.0], [65_535.0]]);
        file.json["meshes"][0]["primitives"][0]["indices"] = json!(corners);
    });
    assert!(corner.contains("there is no point 65535"), "{corner}");
    let scaled = refused(|file| file.json["nodes"][4]["scale"] = json!([1.1, 1.1, 1.1]));
    assert!(scaled.contains("node 4 (\"Arm.L\") is scaled"), "{scaled}");
    for (weight, part) in [(0.5, "make 0.500 and not 1"), (-1.0, "a weight is below 0")] {
        let error = refused(|file| {
            let weights = vec![[weight, 0.0, 0.0, 0.0]; Made::new().places.len()];
            let weights = file.floats("VEC4", &weights);
            file.json["meshes"][0]["primitives"][0]["attributes"]["WEIGHTS_0"] = json!(weights);
        });
        assert!(error.contains(part), "{error}");
    }
    let many = refused(|file| {
        let still = |clip: usize| json!({"name": clip.to_string(), "samplers": [], "channels": []});
        file.json["animations"] = (0..16_385).map(still).collect();
    });
    assert!(many.contains("moments in all clips"), "{many}");
    let named = Figure::of_glb(&Made::new().file(true).bytes(), Some(&["hat".to_owned()]));
    let named = named.err().expect("an error");
    assert!(named.contains("no mesh \"hat\""), "{named}");
}

#[test]
fn shapes_need_one_weight_each_and_only_some_may_count() {
    for (shapes, part) in [
        (2, "not one weight for each shape"),
        (65, "more than 64 shapes"),
    ] {
        let mut file = moved_by_another_program(4..=8, 0.0);
        let weights = file.floats("SCALAR", &vec![[1.0]; shapes]);
        file.json["animations"][0]["samplers"][1]["output"] = json!(weights);
        let error = Figure::of_glb(&file.bytes(), None).err().expect("an error");
        assert!(error.contains(part), "{error}");
    }
}

#[test]
fn a_bone_that_is_nowhere_is_an_error() {
    let mut file = Made::new().file(true);
    file.json["nodes"][0]["translation"] = json!([1.7e308, 1.7e308, 1.7e308]);
    file.json["nodes"][0]["rotation"] = json!([0.0, 0.6, 0.0, 0.8]);
    let broken = Figure::of_glb(&file.bytes(), None).expect("a figure");
    let good = Made::new().figure();
    for (figure, original) in [
        (&broken, None),
        (&broken, Some(&good)),
        (&good, Some(&broken)),
    ] {
        let error = compare(&rig(), figure, original, &[]).err();
        assert!(error.is_some_and(|error| error.contains("too far away")));
    }
}

#[test]
fn a_large_original_at_many_moments_is_refused() {
    // Each of them alone is small enough.
    let mut figure = Made::new();
    figure.clips[0].1.truncate(1);
    figure.clips[0].1[0].2 = vec![turn(2, 0.0); 16_000];
    figure.clips.truncate(1);
    let mut file = figure.file(true);
    let times: Vec<_> = (0..16_000).map(|time| [number(time) / 20.0]).collect();
    let times = file.floats("SCALAR", &times);
    file.json["animations"][0]["samplers"][0]["input"] = json!(times);
    let long = Figure::of_glb(&file.bytes(), None).expect("a figure");
    let mut original = Made::new();
    for _ in 0..100 {
        original.tube(1, [0.0, 0.98, 0.0], [0.0, 1.14, 0.0], 0.14);
    }
    let result = compare(&rig(), &long, Some(&original.figure()), &[]);
    let error = result.err().expect("an error");
    assert!(error.contains("the original: 9576 points in"), "{error}");
}

#[test]
fn more_than_four_bones_may_hold_a_point() {
    let mut file = Made::new().file(true);
    let count = Made::new().places.len();
    let more = file.numbers("VEC4", 5_121, false, &vec![[1.0, 2.0, 3.0, 4.0]; count]);
    let shares = file.floats("VEC4", &vec![[0.125; 4]; count]);
    let half = file.floats("VEC4", &vec![[0.5, 0.0, 0.0, 0.0]; count]);
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes["JOINTS_1"] = json!(more);
    attributes["WEIGHTS_1"] = json!(shares);
    attributes["WEIGHTS_0"] = json!(half);
    assert!(Figure::of_glb(&file.bytes(), None).is_ok());
}

#[test]
fn what_nobody_sees_does_not_count() {
    let mut figure = Made::new();
    figure.places.push([0.0, -1.0, 0.0]);
    figure.facings.push([0.0, 1.0, 0.0]);
    figure.bones.push(OTHER_LEG);
    assert!(faults(&figure, Some(&Made::new()), &[]).is_empty());
}

#[test]
fn layers_at_one_place_may_hang_on_different_bones() {
    // The upper arm, and something at the same place that the elbow holds.
    let mut both = Made::new();
    both.tube(5, [0.2, 1.2, 0.0], [0.45, 1.2, 0.0], 0.04);
    let bent = vec![turn(2, 0.0), turn(2, -40.0)];
    both.clips[0].1.push((5, "rotation", bent));
    let none: [String; 0] = [];
    assert_eq!(faults(&both, Some(&both), &[]), none);
}

#[test]
fn what_lies_above_the_skin_may_move_more() {
    // The finger bends in the original and not in the figure, where it is 1.5 cm thicker.
    for (degrees, thick, good) in [(20.0, 1.0, false), (20.0, 2.5, true), (80.0, 2.5, false)] {
        let mut original = Made::new();
        original.clips[0].1[1].2 = vec![turn(2, 0.0), turn(2, -degrees), turn(2, 0.0)];
        let mut figure = Made::new();
        figure.clips = original.clips.clone();
        for (place, bone) in figure.places.iter_mut().zip(&mut figure.bones) {
            if *bone == FINGER {
                *bone = WRIST;
                *place = [place[0], 1.2 + (place[1] - 1.2) * thick, place[2] * thick];
            }
        }
        let faults = faults(&figure, Some(&original), &[]);
        assert_eq!(faults.is_empty(), good, "{degrees} {thick} {faults:#?}");
    }
}

#[test]
fn the_inner_side_of_cloth_does_not_belong_to_what_is_next_to_it() {
    // Beside the finger that bends is one that does not, and faces the glove from outside.
    let mut original = Made::new();
    original.tube(15, [0.8, 1.23, 0.0], [0.88, 1.23, 0.0], 0.01);
    let mut figure = original.clone();
    let first = figure.places.len();
    figure.tube(FINGER, [0.8, 1.2, 0.0], [0.88, 1.2, 0.0], 0.012);
    for facing in &mut figure.facings[first..] {
        *facing = facing.map(|part| -part);
    }
    let parts = ["not_compared=84", "bones=finger.l:84", "result=reported"];
    assert_one(&faults(&figure, Some(&original), &[]), &parts);
}

#[test]
fn a_mesh_is_compared_with_the_one_of_its_name_first() {
    // A sleeve on the elbow, in the figure so tight that the skin of the arm is nearer.
    let figure = |radius| {
        let (mut skin, mut sleeve) = (Made::new(), Made::bare());
        let bent = vec![turn(2, 0.0), turn(2, -40.0)];
        skin.clips[0].1.push((5, "rotation", bent));
        sleeve.tube(5, [0.2, 1.2, 0.0], [0.45, 1.2, 0.0], radius);
        let mut file = skin.file(true);
        sleeve.put_on_bones(&mut file, "sleeve");
        Figure::of_glb(&file.bytes(), None).expect("a figure")
    };
    let lines = compare(&rig(), &figure(0.041), Some(&figure(0.05)), &[]).expect("a report");
    let faults: Vec<_> = (lines.iter().filter(|line| line.outcome != Outcome::Ok))
        .map(Line::text)
        .collect();
    assert!(faults.is_empty(), "{faults:#?}");
}

/// So many triangles at one place that the search has to stop, and a place 1 mm before their
/// middle with the way that they face.
fn heap() -> (Made, Point, Point) {
    let mut heap = Made::new();
    let one = heap.triangles[0];
    heap.triangles.extend(vec![one; 2_000]);
    let facing = heap.facings[one[0]];
    let place = std::array::from_fn(|axis| {
        let sum: f64 = one.iter().map(|corner| heap.places[*corner][axis]).sum();
        sum / 3.0 + facing[axis] * 0.001
    });
    (heap, place, facing)
}

#[test]
fn a_heap_of_triangles_is_refused() {
    let (heap, place, facing) = heap();
    let mut figure = Made::new();
    for _ in 0..700 {
        let first = figure.places.len();
        figure.places.extend([place; 3]);
        figure.facings.extend([facing; 3]);
        figure.bones.extend([0; 3]);
        figure.triangles.push([first, first + 1, first + 2]);
    }
    let error = compare(&rig(), &figure.figure(), Some(&heap.figure()), &[]).err();
    assert!(error.is_some_and(|error| error.contains("lie at the same places")));
}

#[test]
fn a_heap_below_the_middles_of_edges_is_refused_too() {
    // Two layers of one triangle, and only one of them goes to another bone.
    let corners = [[0.0, 1.0, 0.0], [0.0, 1.0, 0.03], [0.03, 1.0, 0.0]];
    let heap = |copies| {
        let mut heap = Made::bare();
        for (first, bones) in [(0, [0, 0, WRIST]), (3, [0; 3])] {
            heap.places.extend(corners);
            heap.facings.extend([[0.0, 1.0, 0.0]; 3]);
            heap.bones.extend(bones);
            heap.triangles
                .extend(vec![[first, first + 1, first + 2]; copies]);
        }
        heap.figure()
    };
    // Few points, but 900 edges from the middle of the triangle to the corner on that bone.
    let mut figure = Made::bare();
    figure.places = [vec![[0.01, 1.0, 0.01]; 30], vec![corners[2]; 30]].concat();
    figure.facings = vec![[0.0, 1.0, 0.0]; 60];
    figure.bones = [[0; 30], [WRIST; 30]].concat();
    for one in 0..30 {
        let next = (one + 1) % 30;
        (figure.triangles).extend((30..60).map(|other| [one, other, next]));
    }
    // Without a mesh of its name all of them are searched.
    for name in ["skin", "another"] {
        let mut file = figure.file(false);
        figure.put_on_bones(&mut file, name);
        let figure = Figure::of_glb(&file.bytes(), None).expect("a figure");
        let few = compare(&rig(), &figure, Some(&heap(1)), &[]).expect("a report");
        assert!(few.iter().all(|line| line.outcome != Outcome::Refused));
        let error = compare(&rig(), &figure, Some(&heap(2_000)), &[]).err();
        assert!(error.is_some_and(|error| error.contains("lie at the same places")));
    }
}

#[test]
fn a_search_in_a_heap_ends() {
    let (heap, place, facing) = heap();
    let heap = heap.figure();
    let surface = Surface::new(heap.meshes.iter().enumerate());
    assert!(surface.find(place, facing).is_some());
    let finds = (0..2_000).take_while(|_| surface.find(place, facing).is_some());
    assert!(finds.count() < 2_000);
    // From now on it looks at nothing any more.
    assert!(surface.is_a_heap());
    assert!(surface.find(place, facing).is_none());
}

#[test]
fn fingers_and_held_things_may_touch_the_body() {
    let mut figure = Made::new();
    figure.tube(15, [0.0, 0.9, 0.0], [0.0, 1.2, 0.0], 0.02);
    figure
        .clips
        .push(("Hold", vec![(4, "rotation", vec![turn(2, 0.0)])]));
    assert!(faults(&figure, None, &[]).is_empty());
    let mut file = rig_file();
    file["fine"] = json!([]);
    let strict = Rig::read(file.to_string().as_bytes()).expect("a rig");
    let lines = compare(&strict, &figure.figure(), None, &[]).expect("a report");
    let refused = lines.iter().find(|line| line.outcome == Outcome::Refused);
    assert!(refused.is_some_and(|line| line.text().contains("between=trunk,arm_l")));
}

#[test]
fn a_name_cannot_look_like_another_line() {
    let mut figure = Made::new().with_leg_in_trunk(180.0);
    figure.clips[2].0 = "Sit\ncheck=bones result=ok";
    let mut file = figure.file(true);
    let last = file.json["nodes"].as_array().expect("a list").len() - 1;
    file.json["nodes"][last]["name"] = json!("skin\nresult=ok");
    let figure = Figure::of_glb(&file.bytes(), None).expect("a figure");
    for line in compare(&rig(), &figure, None, &[]).expect("a report") {
        assert_eq!(line.text().lines().count(), 1, "{}", line.text());
    }
}

/// Damaged files give an error or a report, never a panic.
#[test]
fn damage_does_not_stop_the_program() {
    let whole = Made::new().file(true).bytes();
    let (rig, original) = (rig(), Made::new().figure());
    let mut read = 0;
    for step in 0..400 {
        let mut bytes = whole.clone();
        let at = step * (whole.len() / 400);
        if step % 4 == 0 {
            bytes.truncate(at);
        } else {
            bytes[at] ^= 1 << (step % 8);
        }
        if let Ok(figure) = Figure::of_glb(&bytes, None) {
            // The result may be anything.
            let _ = compare(&rig, &figure, Some(&original), &[]);
            read += 1;
        }
    }
    assert!(read > 20, "only {read} could be read");
}

#[test]
fn broken_rigs_are_refused() {
    let error = |change: fn(&mut Value)| {
        let mut file = rig_file();
        change(&mut file);
        Rig::read(file.to_string().as_bytes())
            .err()
            .expect("an error")
    };
    for (change, part) in [
        (
            (|rig| rig["format"] = json!("tilewright.rig/2")) as fn(&mut Value),
            "\"format\" must be",
        ),
        (|rig| rig["colour"] = json!(1), "colour"),
        (|rig| rig["bones"] = json!([]), "must name the bones"),
        (
            |rig| rig["bones"][1]["name"] = json!("HIPS"),
            "is there twice",
        ),
        (
            |rig| rig["bones"][0]["parent"] = json!("Back"),
            "not among the bones before it",
        ),
        (
            |rig| rig["bones"][2]["parent"] = json!("Chest"),
            "not among the bones before it",
        ),
        (
            |rig| rig["fine"] = json!(["Tail"]),
            "there is no bone \"tail\"",
        ),
        (
            |rig| rig["folds"]["Finger.L"] = json!("Wrist.L"),
            "can be left out as well",
        ),
        (|rig| rig["trunk"] = json!(["Hips"]), "two joints or more"),
        (
            |rig| rig["limbs"]["arm_l"] = json!(["Elbow.L", "Arm.L"]),
            "further from the root",
        ),
        (
            |rig| rig["limbs"]["trunk"] = json!(["Arm.L", "Elbow.L"]),
            "no name for a limb",
        ),
    ] {
        let error = error(change);
        assert!(error.contains(part), "{part} is not in: {error}");
    }
    let list = |fault: Value| {
        let list = json!({"format": "tilewright.known-faults/1", "faults": [fault]});
        read_known(list.to_string().as_bytes(), &rig())
            .err()
            .expect("an error")
    };
    let tail = json!({"name": "a", "repair": "soon", "between": ["leg_l", "tail"], "cm": 6});
    assert!(list(tail).contains("two parts of the body that the rig has"));
    let nameless = json!({"repair": "soon", "between": ["leg_l", "trunk"], "cm": 6});
    assert!(list(nameless).contains("name"));
    let endless = json!({"name": "a", "between": ["leg_l", "trunk"], "cm": 6});
    assert!(list(endless).contains("repair"));
}

#[test]
fn the_command_writes_a_report_and_says_no() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = |name: &str| {
        folder
            .path()
            .join(name)
            .to_str()
            .expect("a path")
            .to_owned()
    };
    let write = |name: &str, bytes: &[u8]| fs::write(path(name), bytes).expect("a file");
    write("rig.json", rig_file().to_string().as_bytes());
    write("good.glb", &Made::new().file(true).bytes());
    write(
        "bad.glb",
        &Made::new().with_leg_in_trunk(180.0).file(true).bytes(),
    );
    let command = |words: &[&str]| run(words.iter().map(|word| (*word).to_owned()));
    let (rig, good, bad, report) = (
        path("rig.json"),
        path("good.glb"),
        path("bad.glb"),
        path("report.json"),
    );
    assert_eq!(command(&[&rig, &good, "--original", &good]), Some(Ok(())));
    let result = command(&[&rig, &bad, "--report", &report]).expect("right words");
    assert!(result.is_err_and(|error| error.starts_with("1 of the checks")));
    let text = fs::read(&report).expect("a report");
    let value: Value = serde_json::from_slice(&text).expect("JSON");
    assert_eq!(value["format"], "tilewright.compare-report/1");
    assert_eq!(value["result"], "refused");
    assert_eq!(value["metres"], 1.5);
    let lines = value["lines"].as_array().expect("lines");
    let line = lines
        .iter()
        .find(|line| line["result"] == "refused")
        .expect("a fault");
    assert_eq!(line["between"], json!(["trunk", "leg_l"]));
    // It never writes over a file.
    assert!(command(&[&rig, &good, "--report", &report]).is_some_and(|result| result.is_err()));
    for words in [
        &[] as &[&str],
        &[&rig],
        &[&rig, &good, "--original"],
        &[&rig, &good, "--known", &rig, "--known", &rig],
        &[&rig, &good, "--scale", "0"],
        &[&rig, &good, "--scale", "NaN"],
        &[&rig, &good, "--colour", "red"],
    ] {
        assert!(command(words).is_none(), "{words:?}");
    }
    for words in [
        &[&rig, &good, "--scale", "0.6"] as &[&str],
        &[&rig, &good, &bad],
        &[&rig, &rig, "--scale", "0.6"],
        &[&good, &good],
    ] {
        assert!(
            command(words).is_some_and(|result| result.is_err()),
            "{words:?}"
        );
    }
}
