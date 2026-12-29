// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Whole skeletons and helpers, on an arm that is a tube.

use crate::{
    compare::{Line, Outcome, compare},
    compare_tests::{Made, Point, number, rig_file, turn},
    figure::Figure,
    glb::{BYTE_SHARE, FLOAT, Glb},
    model_tests::{File, made},
    rig::Rig,
    skeleton::{self, make},
};
use serde_json::{Value, json};
use std::fs;
use tilewright_render_resources::Model;

const CHEST: usize = 2;
const ARM: usize = 4;
const ELBOW: usize = 5;
const WRIST: usize = 6;
const FINGER: usize = 7;
const FINGER_END: usize = 8;
const RADIUS: f64 = 0.04;
/// Rings of the arm along it, one each centimetre, and points of a ring.
const RINGS: usize = 50;
const AROUND: usize = 12;

/// The rig of the body, with an elbow and a wrist half way.
fn rig_with_helpers() -> Value {
    let mut rig = rig_file();
    let bones = rig["bones"].as_array_mut().expect("bones");
    // Before the fingers, as a rig for people has them.
    bones.insert(
        WRIST + 1,
        json!({"name": "Half.Elbow.L", "halves": "Elbow.L"}),
    );
    bones.insert(
        WRIST + 2,
        json!({"name": "Half.Wrist.L", "halves": "Wrist.L"}),
    );
    rig
}

fn read_rig(rig: &Value) -> Rig {
    Rig::read(rig.to_string().as_bytes()).expect("a rig")
}

/// How much of a point the lower bone holds, 8 cm to either side of a joint.
fn soft(x: f64, joint: f64) -> f64 {
    ((x - joint) / 0.16 + 0.5).clamp(0.0, 1.0)
}

/// The arm and the hand as one tube. The elbow and the wrist do something.
fn arm(elbow: Vec<Vec<f64>>, wrist: Vec<Vec<f64>>) -> File {
    let mut made = Made::bare();
    made.clips = vec![(
        "Twist",
        vec![
            (
                ARM,
                "rotation",
                vec![turn(2, -75.0), turn(2, 10.0), turn(2, 40.0)],
            ),
            (ELBOW, "rotation", elbow),
            (WRIST, "rotation", wrist),
        ],
    )];
    made.set_rows(RINGS);
    made.tube(ARM, [0.2, 1.2, 0.0], [0.7, 1.2, 0.0], RADIUS);
    let mut file = made.file(false);
    let mut primitive = made.shape(&mut file);
    let held = |place: &Point| {
        let (lower, hand) = (soft(place[0], 0.45), soft(place[0], 0.65));
        [1.0 - lower, lower * (1.0 - hand), lower * hand, 0.0]
    };
    let shares: Vec<_> = made.places.iter().map(held).collect();
    let bones = vec![[ARM, ELBOW, WRIST, 0].map(number); shares.len()];
    let bones = file.numbers("VEC4", 5_121, false, &bones);
    let shares = file.floats("VEC4", &shares);
    primitive["attributes"]["JOINTS_0"] = json!(bones);
    primitive["attributes"]["WEIGHTS_0"] = json!(shares);
    let mesh = file.push("meshes", json!({"primitives": [primitive]}));
    file.push("nodes", json!({"name": "arm", "mesh": mesh, "skin": 0}));
    file
}

fn recipe() -> String {
    json!({
        "format": "tilewright.model-recipe/1", "kind": "body", "license": "CC0-1.0",
        "author": "Somebody", "source": "tubes", "scale": 0.5, "looks": "+z",
        "levels": [["arm"]], "surfaces": [{"material": "Skin"}],
        "movements": [{"name": "twist", "clip": "Twist", "stops": true}],
    })
    .to_string()
}

fn turned_arm(axis: usize, degrees: f64) -> File {
    let elbow = [0.0, degrees / 2.0, degrees].map(|degrees| turn(axis, degrees));
    let wrist = [0.0, 20.0, 40.0].map(|degrees| turn(0, degrees));
    arm(elbow.to_vec(), wrist.to_vec())
}

/// How much of its thickness each ring keeps at the end of the movement.
fn rings(bytes: &[u8]) -> Vec<f64> {
    let figure = Figure::of_glb(bytes, None).expect("a figure");
    let last = figure.movements[0].moments.len() - 1;
    let pose = figure.pose(0, last);
    let ring = |ring: usize| {
        let points = ring * AROUND..(ring + 1) * AROUND;
        let places: Vec<_> = points
            .map(|point| pose.place(&figure.meshes, 0, point))
            .collect();
        let middle: Point = std::array::from_fn(|axis| {
            places.iter().map(|place| place[axis]).sum::<f64>() / number(AROUND)
        });
        let far = |place: &Point| {
            let parts = place.iter().zip(middle).map(|(a, b)| (a - b).powi(2));
            parts.sum::<f64>().sqrt()
        };
        places.iter().map(far).fold(f64::INFINITY, f64::min) / RADIUS
    };
    (0..=RINGS).map(ring).collect()
}

fn least(rings: &[f64]) -> f64 {
    rings.iter().copied().fold(f64::INFINITY, f64::min)
}

fn whole(file: &File) -> skeleton::Made {
    make(&read_rig(&rig_with_helpers()), &file.bytes()).expect("a skeleton")
}

fn error(rig: &Value, file: &File) -> String {
    make(&read_rig(rig), &file.bytes()).err().expect("an error")
}

/// Which bones hold each point, by their names, and how much of 255.
fn weights(bytes: &[u8]) -> Vec<Vec<(String, u8)>> {
    let glb = Glb::parse(bytes).expect("a file");
    let (joints, _) = glb.skin().expect("a skin");
    let names: Vec<_> = joints
        .iter()
        .map(|node| glb.name("nodes", *node).expect("a name"))
        .collect();
    let attributes = &glb.list("meshes").expect("meshes")[0]["primitives"][0]["attributes"];
    let accessor = |key: &str| {
        let number = attributes[key].as_u64().expect("a number");
        usize::try_from(number).expect("a small number")
    };
    assert!(attributes.get("JOINTS_1").is_none());
    let bones = glb.accessor::<4>(accessor("JOINTS_0"), &["VEC4"], &[crate::glb::BYTE]);
    let shares = glb.accessor::<4>(accessor("WEIGHTS_0"), &["VEC4"], &[BYTE_SHARE]);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Whole and small.
    let small = |number: f64| number.round() as u8;
    let row = |(bones, shares): (&[f64; 4], &[f64; 4])| {
        let called = |bone: f64| names[usize::from(small(bone))].to_owned();
        let all = bones
            .iter()
            .zip(shares)
            .map(|(bone, share)| (called(*bone), small(share * 255.0)));
        all.filter(|(_, share)| *share > 0).collect()
    };
    let (bones, shares) = (bones.expect("bones"), shares.expect("shares"));
    bones.iter().zip(&shares).map(row).collect()
}

#[test]
fn a_turned_tube_keeps_its_thickness() {
    // Around itself and bent. The limits are the cosines of half the turn and of a quarter.
    for axis in [0, 2] {
        let file = turned_arm(axis, 118.0);
        let (before, after) = (rings(&file.bytes()), rings(&whole(&file).bytes));
        assert!((least(&before) - 0.515).abs() < 0.01, "{}", least(&before));
        assert!(least(&after) > 0.86, "{} {after:?}", least(&after));
    }
    // Nothing changes at rest.
    let still = whole(&turned_arm(0, 0.0));
    let places = |bytes: &[u8]| {
        let figure = Figure::of_glb(bytes, None).expect("a figure");
        let pose = figure.pose(0, 0);
        let count = figure.point_count();
        (0..count)
            .map(|point| pose.place(&figure.meshes, 0, point))
            .collect::<Vec<_>>()
    };
    let (one, other) = (places(&still.bytes), places(&turned_arm(0, 0.0).bytes()));
    let mut parts = one.iter().flatten().zip(other.iter().flatten());
    assert!(parts.all(|(a, b)| (a - b).abs() < 1e-4));
}

#[test]
fn a_helper_takes_what_two_bones_share() {
    let made = whole(&turned_arm(0, 90.0));
    let all = weights(&made.bytes);
    assert_eq!(all.len(), made.points);
    for (point, held) in all.iter().enumerate() {
        let sum: u32 = held.iter().map(|(_, share)| u32::from(*share)).sum();
        assert_eq!(sum, 255, "{held:?}");
        assert!(held.len() <= 4, "{held:?}");
        let much = |name: &str| {
            held.iter()
                .find(|(bone, _)| bone == name)
                .map_or(0, |held| held.1)
        };
        // One centimetre from the shoulder for each ring.
        let lower = soft(0.2 + number(point / AROUND) * 0.01, 0.45);
        if point / AROUND < 36 {
            let half = f64::from(much("half.elbow.l"));
            assert!(
                (half - 510.0 * lower.min(1.0 - lower)).abs() <= 1.0,
                "{point} {held:?}"
            );
            // Of the two bones only one still holds it.
            assert!(much("Arm.L") == 0 || much("Elbow.L") == 0, "{held:?}");
        }
    }
}

#[test]
fn the_bones_come_in_the_order_of_the_rig() {
    let made = whole(&turned_arm(0, 90.0));
    let glb = Glb::parse(&made.bytes).expect("a file");
    let (joints, matrices) = glb.skin().expect("a skin");
    let names: Vec<_> = joints
        .iter()
        .map(|node| glb.name("nodes", *node).expect("a name"))
        .collect();
    let right = [
        "Hips",
        "Back",
        "Chest",
        "Neck",
        "Arm.L",
        "Elbow.L",
        "Wrist.L",
        "half.elbow.l",
        "half.wrist.l",
        "Finger.L",
        "Leg.L",
        "Knee.L",
        "Ankle.L",
        "Leg.R",
        "Knee.R",
        "Ankle.R",
        "Thing.L",
    ];
    // All fingers are there, and only the tip is left out.
    assert_eq!(names, right);
    assert_eq!((made.bones, made.helpers, made.left_out), (17, 2, 1));
    let nodes = glb.nodes().expect("nodes");
    // A helper hangs on the parent of the bone that it halves, and rests where that bone does.
    for (helper, bone) in [(7, ELBOW), (8, WRIST)] {
        assert_eq!(nodes[joints[helper]].parent, nodes[joints[bone]].parent);
        let rests = matrices[helper].iter().zip(matrices[bone]).skip(12);
        assert!(rests.into_iter().all(|(a, b)| (a - b).abs() < 1e-6));
    }
}

#[test]
fn points_of_a_bone_that_is_left_out_go_to_the_one_that_the_rig_names() {
    let body = Made::new();
    let mut figure = body.clone();
    let count =
        |made: &Made, bone: usize| made.bones.iter().filter(|other| **other == bone).count();
    let fingers = count(&body, FINGER);
    for bone in figure
        .bones
        .iter_mut()
        .filter(|bone| **bone == FINGER)
        .take(20)
    {
        *bone = FINGER_END;
    }
    let made = whole(&figure.file(true));
    let held = weights(&made.bytes);
    let on = |name: &str| {
        held.iter()
            .flatten()
            .filter(|(bone, _)| bone == name)
            .count()
    };
    assert_eq!((on("Finger.L"), on("FingerEnd.L")), (fingers, 0));
    // The hand did not get any of them.
    assert_eq!(on("Wrist.L"), count(&body, WRIST));
}

#[test]
fn a_bone_that_is_left_out_does_not_move_any_more() {
    let mut clean = turned_arm(0, 118.0);
    let sampler = clean.json["animations"][0]["channels"][0]["sampler"].clone();
    let target = json!({"node": FINGER_END, "path": "rotation"});
    let channels = |file: &mut File, more: Value| {
        let list = file.json["animations"][0]["channels"].as_array_mut();
        list.expect("channels").push(more);
    };
    channels(&mut clean, json!({"sampler": sampler, "target": target}));
    let moves = |bytes: &[u8]| {
        let glb = Glb::parse(bytes).expect("a file");
        let list = glb.list("animations").expect("clips")[0]["channels"].clone();
        let list = list.as_array().expect("channels").clone();
        list.iter()
            .any(|channel| channel["target"]["node"] == json!(FINGER_END))
    };
    assert!(moves(&clean.bytes()) && !moves(&whole(&clean).bytes));
    // A model file can be made of it. Otherwise the tip would be a node without a bone.
    assert!(crate::model::make(recipe().as_bytes(), &whole(&clean).bytes, None).is_ok());
    // The clip must not get shorter by it.
    let mut longer = clean.clone();
    let times = longer.floats("SCALAR", &[[0.0], [0.5], [1.5]]);
    let samplers = longer.json["animations"][0]["samplers"].as_array_mut();
    let samplers = samplers.expect("samplers");
    let mut late = samplers[0].clone();
    late["input"] = json!(times);
    samplers.push(late);
    let sampler = samplers.len() - 1;
    let list = longer.json["animations"][0]["channels"].as_array_mut();
    list.expect("channels").last_mut().expect("a channel")["sampler"] = json!(sampler);
    let shorter = error(&rig_with_helpers(), &longer);
    assert!(
        shorter.contains("clip \"Twist\": only bones that are left out"),
        "{shorter}"
    );
}

#[test]
fn at_most_four_bones_hold_a_point() {
    let mut file = Made::new().file(true);
    let count = Made::new().places.len();
    let more = file.numbers("VEC4", 5_121, false, &vec![[1.0, 2.0, 3.0, 9.0]; count]);
    let shares = file.floats("VEC4", &vec![[0.2, 0.15, 0.1, 0.05]; count]);
    let half = file.floats("VEC4", &vec![[0.5, 0.0, 0.0, 0.0]; count]);
    let bones = file.numbers("VEC4", 5_121, false, &vec![[12.0, 0.0, 0.0, 0.0]; count]);
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes["JOINTS_0"] = json!(bones);
    attributes["WEIGHTS_0"] = json!(half);
    attributes["JOINTS_1"] = json!(more);
    attributes["WEIGHTS_1"] = json!(shares);
    let made = whole(&file);
    assert!((made.lost - 0.05).abs() < 1e-6, "{}", made.lost);
    // 134.2, 53.7, 40.3 and 26.8 of 255: what is missing goes to those that lost most.
    let right = [("Leg.R", 134), ("Back", 54), ("Chest", 40), ("Neck", 27)];
    for held in weights(&made.bytes) {
        let held: Vec<_> = held
            .iter()
            .map(|(bone, share)| (bone.as_str(), *share))
            .collect();
        assert_eq!(held, right);
    }
}

#[test]
fn a_helper_follows_between_two_keys_too() {
    // Two keys in 118 degrees. Between them the helper still is half way.
    let file = arm(vec![turn(0, 0.0), turn(2, 118.0)], vec![turn(0, 0.0)]);
    let made = whole(&file);
    let figure = Figure::of_glb(&made.bytes, None).expect("a figure");
    let mut original = Figure::of_glb(&file.bytes(), None).expect("a figure");
    original.add_helpers(&read_rig(&rig_with_helpers()), &figure);
    for step in 0..20 {
        let seconds = f64::from(step) / 40.0;
        let (one, other) = (figure.pose_at(0, seconds), original.pose_at(0, seconds));
        for point in 0..figure.point_count() {
            let one = one.place(&figure.meshes, 0, point);
            let other = other.place(&original.meshes, 0, point);
            let far = one
                .iter()
                .zip(other)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(far < 0.001, "{seconds} {point}: {far}");
        }
    }
}

#[test]
fn a_figure_with_helpers_is_like_its_original() {
    let rig = read_rig(&rig_with_helpers());
    let file = turned_arm(0, 118.0);
    let figure = Figure::of_glb(&whole(&file).bytes, None).expect("a figure");
    let mut original = Figure::of_glb(&file.bytes(), None).expect("a figure");
    original.add_helpers(&rig, &figure);
    let lines = compare(&rig, &figure, Some(&original), &[]).expect("a report");
    let faults = lines.iter().filter(|line| line.outcome != Outcome::Ok);
    let faults: Vec<_> = faults.map(Line::text).collect();
    // There is nothing but an arm.
    assert!(
        faults.iter().all(|line| line.contains("not_measured")),
        "{faults:#?}"
    );
    // A figure without helpers does not miss them, one with a part of them does.
    let bones = |figure: &Figure| {
        let lines = compare(&rig, figure, None, &[]).expect("a report");
        lines[0].text()
    };
    assert!(bones(&Figure::of_glb(&file.bytes(), None).expect("a figure")).ends_with("result=ok"));
    assert!(bones(&figure).ends_with("result=ok"));
    let mut part = rig_with_helpers();
    part["bones"]
        .as_array_mut()
        .expect("bones")
        .remove(WRIST + 2);
    let part = make(&read_rig(&part), &file.bytes()).expect("a skeleton");
    let part = bones(&Figure::of_glb(&part.bytes, None).expect("a figure"));
    assert!(
        part.contains("missing=half.wrist.l result=refused"),
        "{part}"
    );
}

#[test]
fn a_model_is_made_of_the_whole_skeleton() {
    let bytes = whole(&turned_arm(0, 118.0)).bytes;
    let model = crate::model::make(recipe().as_bytes(), &bytes, None).expect("a model");
    assert_eq!(model.bones().len(), 17);
    let thin = |model: Model| {
        let figure = Figure::of_models(&[("arm".to_owned(), model)], 0.5).expect("a figure");
        let pose = figure.pose(0, figure.movements[0].moments.len() - 1);
        let places = (0..figure.point_count()).map(|point| pose.place(&figure.meshes, 0, point));
        let elbow = pose.matrices[ELBOW];
        let middle = crate::figure::apply(&elbow, figure.bones[ELBOW].place);
        let far = |place: Point| {
            place
                .iter()
                .zip(middle)
                .map(|(a, b)| (a - b).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        places.map(far).fold(f64::INFINITY, f64::min) / RADIUS
    };
    assert!(thin(model) > 0.85);
    let model = made(
        &serde_json::from_str(&recipe()).expect("JSON"),
        &turned_arm(0, 118.0),
        None,
    )
    .expect("a model");
    assert!(thin(model) < 0.53);
}

#[test]
fn a_sleeve_goes_with_the_helper_of_its_body() {
    let bytes = whole(&turned_arm(0, 118.0)).bytes;
    let body = crate::model::make(recipe().as_bytes(), &bytes, None).expect("a body");
    let mut sleeve: Value = serde_json::from_str(&recipe()).expect("JSON");
    sleeve["kind"] = json!("piece");
    sleeve
        .as_object_mut()
        .expect("an object")
        .remove("movements");
    let sleeve = sleeve.to_string();
    assert!(crate::model::make(sleeve.as_bytes(), &bytes, Some(&body)).is_ok());
    // On a body without the helper it does not fit.
    let old = turned_arm(0, 118.0).bytes();
    let old = crate::model::make(recipe().as_bytes(), &old, None).expect("a body");
    let error = crate::model::make(sleeve.as_bytes(), &bytes, Some(&old)).err();
    let error = error.expect("an error");
    assert!(error.contains("half.elbow.l"), "{error}");
}

#[test]
fn the_same_input_gives_the_same_file() {
    let file = turned_arm(2, 118.0);
    assert_eq!(whole(&file).bytes, whole(&file).bytes);
}

#[test]
fn what_a_skeleton_cannot_have_is_refused() {
    let rig = rig_with_helpers();
    let file = turned_arm(0, 118.0);
    // Near half a turn a helper could jump.
    let far = error(&rig, &turned_arm(0, 176.0));
    for part in [
        "clip \"Twist\" at 1.000 seconds",
        "\"elbow.l\" is turned 176 degrees",
        "\"half.elbow.l\"",
    ] {
        assert!(far.contains(part), "{part} is not in: {far}");
    }
    let renamed = |bone: usize, name: &str| {
        let mut file = file.clone();
        file.json["nodes"][bone]["name"] = json!(name);
        file
    };
    let unknown = error(&rig, &renamed(FINGER, "Claw.L"));
    assert!(
        unknown.contains("does not name these bones") && unknown.contains("Claw.L"),
        "{unknown}"
    );
    let mut short = file.clone();
    short.json["nodes"][FINGER]["name"] = json!("FingerEnd.L");
    short.json["nodes"][FINGER_END]["name"] = json!("Finger.L");
    assert!(make(&read_rig(&rig), &short.bytes()).is_ok());
    let mut more = rig.clone();
    let bones = more["bones"].as_array_mut().expect("bones");
    bones.push(json!({"name": "Ring.L", "parent": "Wrist.L"}));
    let missing = error(&more, &file);
    assert!(missing.contains("are missing: ring.l"), "{missing}");
    let twice = whole(&file).bytes;
    let twice = make(&read_rig(&rig), &twice).err().expect("an error");
    assert!(
        twice.contains("is a helper, so the file has them already"),
        "{twice}"
    );
    // The rig says that the elbow hangs on the chest.
    let mut other = rig_with_helpers();
    other["bones"][ELBOW]["parent"] = json!("Neck");
    other["limbs"]["arm_l"] = json!(["Elbow.L", "Wrist.L"]);
    let other = error(&other, &file);
    assert!(other.contains("does not hang on \"neck\""), "{other}");
    let mut steps = file.clone();
    steps.json["animations"][0]["samplers"][1]["interpolation"] = json!("STEP");
    assert!(make(&read_rig(&rig), &steps.bytes()).is_ok());
}

#[test]
fn broken_helpers_are_refused() {
    for (bone, part) in [
        (
            json!({"name": "a", "halves": "Tail"}),
            "the bone that it halves, \"tail\" is not among",
        ),
        (json!({"name": "a", "halves": "Hips"}), "hangs on no bone"),
        (
            json!({"name": "a", "halves": "Elbow.L", "parent": "Arm.L"}),
            "names none",
        ),
        (
            json!({"name": "a", "halves": "Half.Elbow.L"}),
            "is a helper",
        ),
        (
            json!({"name": "a", "parent": "Half.Elbow.L"}),
            "is a helper",
        ),
        (
            json!({"name": "Half.Elbow.L", "halves": "Elbow.L"}),
            "is there twice",
        ),
    ] {
        let mut rig = rig_with_helpers();
        rig["bones"].as_array_mut().expect("bones").push(bone);
        let error = Rig::read(rig.to_string().as_bytes())
            .err()
            .expect("an error");
        assert!(error.contains(part), "{part} is not in: {error}");
    }
    for change in [
        (|rig| rig["folds"]["Half.Elbow.L"] = json!("Arm.L")) as fn(&mut Value),
        |rig| rig["limits"] = json!({"Half.Elbow.L": {"turn": 5}}),
        |rig| rig["limbs"]["arm_l"] = json!(["Arm.L", "Half.Elbow.L"]),
    ] {
        let mut rig = rig_with_helpers();
        change(&mut rig);
        let error = Rig::read(rig.to_string().as_bytes())
            .err()
            .expect("an error");
        assert!(error.contains("is a helper"), "{error}");
    }
}

#[test]
fn a_helper_is_one_step_from_both_of_its_bones() {
    let rig = read_rig(&rig_with_helpers());
    let steps = |one: &str, other: &str| {
        let [one, other] = [one, other].map(|name| rig.find(name).expect("a bone"));
        assert_eq!(rig.steps(one, other), rig.steps(other, one));
        rig.steps(one, other)
    };
    assert_eq!(steps("half.elbow.l", "arm.l"), Some(1));
    assert_eq!(steps("half.elbow.l", "elbow.l"), Some(1));
    assert_eq!(steps("half.elbow.l", "half.wrist.l"), Some(2));
    assert_eq!(steps("half.elbow.l", "wrist.l"), Some(2));
    assert_eq!(steps("half.wrist.l", "chest"), Some(3));
    assert_eq!(steps("half.wrist.l", "half.wrist.l"), Some(0));
    assert_eq!(rig.find("chest"), Some(CHEST));
}

#[test]
fn damage_does_not_stop_the_program() {
    let rig = read_rig(&rig_with_helpers());
    let bytes = turned_arm(0, 118.0).bytes();
    let mut good = 0;
    for step in 0..600 {
        let mut damaged = bytes.clone();
        let at = step * 7_919 % damaged.len().min(24_000);
        damaged[at] = damaged[at].wrapping_add(u8::try_from(step % 251).expect("a byte") + 1);
        good += usize::from(make(&rig, &damaged).is_ok());
        assert!(make(&rig, &bytes[..at]).is_err());
    }
    assert!(good < 600);
}

#[test]
fn the_command_writes_a_file_once() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = |name: &str| folder.path().join(name);
    fs::write(path("rig.json"), rig_with_helpers().to_string()).expect("a file");
    fs::write(path("arm.glb"), turned_arm(0, 118.0).bytes()).expect("a file");
    let run = || skeleton::write(&path("rig.json"), &path("arm.glb"), &path("whole.glb"));
    assert_eq!(run(), Ok(()));
    let bytes = fs::read(path("whole.glb")).expect("a file");
    assert_eq!(bytes, whole(&turned_arm(0, 118.0)).bytes);
    // It never writes over a file.
    assert!(run().is_err());
    let glb = Glb::parse(&bytes).expect("a file");
    assert!(glb.accessor::<16>(0, &["MAT4"], &[FLOAT]).is_ok());
    // glTF asks for the range of the times of keys.
    let animation = &glb.list("animations").expect("clips")[0];
    let last = animation["samplers"]
        .as_array()
        .and_then(|all| all.last())
        .expect("a sampler");
    let input = usize::try_from(last["input"].as_u64().expect("a number")).expect("a number");
    let accessor = &glb.list("accessors").expect("accessors")[input];
    assert_eq!(
        (&accessor["min"], &accessor["max"]),
        (&json!([0.0]), &json!([1.0]))
    );
}
