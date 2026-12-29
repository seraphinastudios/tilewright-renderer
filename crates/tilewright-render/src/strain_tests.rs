// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Joints, tears, thin limbs and loose clothes: a figure made of tubes with one fault each,
//! and good ones on which nothing is said.

use crate::{
    compare::{Line, Outcome, compare},
    compare_tests::{Channel, Made, Point, assert_one, number, rig_file, turn},
    figure::Figure,
    model_tests::{File, made},
    rig::Rig,
};
use serde_json::{Value, json};

const CHEST: usize = 2;
const ARM: usize = 4;
const ELBOW: usize = 5;
const WRIST: usize = 6;
const KNEE: usize = 10;
const THING: usize = 15;
const SHOULDER_AT: Point = [0.2, 1.2, 0.0];
const ELBOW_AT: Point = [0.45, 1.2, 0.0];
const WRIST_AT: Point = [0.7, 1.2, 0.0];

/// Which bones hold a point, and how much.
type Held = Vec<(usize, f64)>;

/// How much of a point the elbow holds.
type Share = fn(Point) -> f64;

/// All of it from the elbow on.
const HARD: Share = |place| f64::from(u8::from(place[0] > ELBOW_AT[0]));
/// More and more of it from 10 cm before the elbow to 10 cm behind it.
const SOFT: Share = |place| ((place[0] - 0.35) / 0.2).clamp(0.0, 1.0);

/// Adds a mesh whose points several bones hold.
fn put(file: &mut File, name: &str, made: &Made, held: impl Fn(usize) -> Held) {
    let mut primitive = made.shape(file);
    for set in 0..2 {
        let rows: Vec<_> = (0..made.places.len()).map(&held).collect();
        let row = |held: &Held, part: fn(&(usize, f64)) -> f64| -> Vec<f64> {
            let part = |at: usize| held.get(set * 4 + at).map_or(0.0, part);
            (0..4).map(part).collect()
        };
        let bones: Vec<_> = rows
            .iter()
            .map(|held| row(held, |(bone, _)| number(*bone)))
            .collect();
        let shares: Vec<_> = rows
            .iter()
            .map(|held| row(held, |(_, share)| *share))
            .collect();
        let bones = file.numbers("VEC4", 5_121, false, &bones);
        let shares = file.floats("VEC4", &shares);
        primitive["attributes"][format!("JOINTS_{set}")] = json!(bones);
        primitive["attributes"][format!("WEIGHTS_{set}")] = json!(shares);
    }
    let mesh = file.push("meshes", json!({"primitives": [primitive]}));
    file.push("nodes", json!({"name": name, "mesh": mesh, "skin": 0}));
}

/// The body with one more movement.
fn body(name: &'static str, channels: Vec<Channel>) -> Made {
    let mut made = Made::new();
    made.clips.push((name, channels));
    made
}

/// The body with an arm of one piece, whose elbow does something.
fn with_arm(share: Share, way: Vec<f64>) -> File {
    with_thick_arm(0.04, share, way)
}

fn with_thick_arm(radius: f64, share: Share, way: Vec<f64>) -> File {
    let still = vec![0.0, 0.0, 0.0, 1.0];
    let mut body = body("Twist", vec![(ELBOW, "rotation", vec![still, way])]);
    let bones = body.bones.clone();
    body.triangles
        .retain(|corners| ![ARM, ELBOW].contains(&bones[corners[0]]));
    let mut arm = Made::bare();
    arm.set_rows(40);
    arm.tube(ARM, SHOULDER_AT, WRIST_AT, radius);
    let mut file = body.file(true);
    put(&mut file, "arm", &arm, |point| {
        let share = share(arm.places[point]);
        vec![(ELBOW, share), (ARM, 1.0 - share)]
    });
    file
}

fn figure(file: &File) -> Figure {
    Figure::of_glb(&file.bytes(), None).expect("a figure")
}

fn lines_with(rig: &Value, figure: &Figure, original: Option<&Figure>) -> Vec<Line> {
    let rig = Rig::read(rig.to_string().as_bytes()).expect("a rig");
    compare(&rig, figure, original, &[]).expect("a report")
}

/// The lines about what is not good.
fn faults(rig: &Value, figure: &Figure, original: Option<&Figure>) -> Vec<String> {
    let lines = lines_with(rig, figure, original);
    let faults = lines.iter().filter(|line| line.outcome != Outcome::Ok);
    faults.map(Line::text).collect()
}

fn good_line(rig: &Value, figure: &Figure, original: Option<&Figure>, check: &str) -> String {
    let lines = lines_with(rig, figure, original);
    let is_it = |line: &&Line| line.check == check && line.outcome == Outcome::Ok;
    lines.iter().find(is_it).expect("a good line").text()
}

fn assert_silent(faults: &[String]) {
    assert!(faults.is_empty(), "{faults:#?}");
}

/// The knee bends to the back.
fn rig_with_limits() -> Value {
    let mut rig = rig_file();
    rig["looks"] = json!("+z");
    rig["limits"] = json!({
        "Knee.L": {"toward": [0, 0, -1], "bend": [-5, 150], "side": 10, "turn": 20},
        "Elbow.L": {"turn": 90},
    });
    rig
}

#[test]
fn an_arm_that_gets_thin_where_it_turns_is_found() {
    // Turned 118 degrees between two bones, it keeps 52 % in the middle.
    let thin = figure(&with_thick_arm(0.02, SOFT, turn(0, 118.0)));
    let round = figure(&with_thick_arm(0.02, HARD, turn(0, 118.0)));
    let parts = [
        "check=thin bone=elbow.l against=arm.l",
        "percent=52 original_percent=100 degrees=118",
        "movement=twist seconds=0.5",
        "movements=twist why=\"wrung",
        "result=reported",
    ];
    assert_one(&faults(&rig_file(), &thin, Some(&round)), &parts);
    // An original that is as thin does not say so, and neither does no original.
    assert_silent(&faults(&rig_file(), &thin, Some(&thin)));
    assert_silent(&faults(&rig_file(), &thin, None));
}

#[test]
fn an_arm_that_gets_thin_where_it_bends_is_found() {
    let thin = figure(&with_thick_arm(0.02, SOFT, turn(2, 95.0)));
    let round = figure(&with_thick_arm(0.02, HARD, turn(2, 95.0)));
    let parts = [
        "check=thin bone=elbow.l against=arm.l",
        "percent=68",
        "why=\"gets thin where it bends\"",
    ];
    assert_one(&faults(&rig_file(), &thin, Some(&round)), &parts);
}

#[test]
fn a_joint_that_turns_a_little_is_good() {
    for axis in [0, 2] {
        let soft = figure(&with_arm(SOFT, turn(axis, 40.0)));
        let hard = figure(&with_arm(HARD, turn(axis, 40.0)));
        assert_silent(&faults(&rig_file(), &soft, Some(&hard)));
    }
}

#[test]
fn a_torn_arm_is_found() {
    let torn = figure(&with_arm(HARD, turn(0, 50.0)));
    let whole = figure(&with_arm(SOFT, turn(0, 50.0)));
    let parts = [
        "check=torn mesh=arm edges=",
        "bones=arm.l,elbow.l",
        "movement=twist seconds=0.5",
        "result=reported",
    ];
    assert_one(&faults(&rig_file(), &torn, Some(&whole)), &parts);
    assert_silent(&faults(&rig_file(), &torn, Some(&torn)));
}

#[test]
fn a_seam_that_opens_is_found() {
    // The two tubes of the arm touch at the elbow, but no edge joins them.
    let ways = vec![turn(0, 0.0), turn(0, 50.0)];
    let file = body("Twist", vec![(ELBOW, "rotation", ways)]).file(true);
    let whole = figure(&with_arm(SOFT, turn(0, 50.0)));
    let parts = ["check=torn mesh=skin edges=", "bones=arm.l,elbow.l"];
    assert_one(&faults(&rig_file(), &figure(&file), Some(&whole)), &parts);
}

#[test]
fn a_limb_that_changes_its_length_is_refused() {
    let shifted = |x: f64| {
        let shifts = vec![vec![0.25, 0.0, 0.0], vec![x, 0.0, 0.0]];
        figure(&body("Reach", vec![(ELBOW, "translation", shifts)]).file(true))
    };
    let parts = [
        "check=length bone=elbow.l from=arm.l cm=30.0 rest_cm=25.0",
        "movement=reach seconds=0.5",
        "why=\"too long\" result=refused",
    ];
    assert_one(&faults(&rig_file(), &shifted(0.30), None), &parts);
    let parts = ["cm=20.0 rest_cm=25.0", "why=\"too short\" result=refused"];
    assert_one(&faults(&rig_file(), &shifted(0.20), None), &parts);
    assert_silent(&faults(&rig_file(), &shifted(0.255), None));
    // As in the original.
    assert_silent(&faults(&rig_file(), &shifted(0.30), Some(&shifted(0.30))));
}

#[test]
fn a_joint_beyond_its_limits_is_reported() {
    let bent = |axis: usize, degrees: f64| {
        let ways = vec![turn(axis, 0.0), turn(axis, degrees), turn(axis, 0.0)];
        figure(&body("Kneel", vec![(KNEE, "rotation", ways)]).file(true))
    };
    for (axis, degrees, parts) in [
        (0, 160.0, ["degrees=160 limit=150", "why=\"bends too far\""]),
        (
            0,
            -30.0,
            ["degrees=-30 limit=-5", "why=\"bends the wrong way\""],
        ),
        (
            2,
            -25.0,
            ["degrees=25 limit=10", "why=\"goes too far to the side\""],
        ),
        (
            1,
            40.0,
            ["degrees=40 limit=20", "why=\"turns too far around itself\""],
        ),
    ] {
        let bad = bent(axis, degrees);
        let faults = |original| faults(&rig_with_limits(), &bad, original);
        let all = [
            "check=joints bone=knee.l",
            "movement=kneel seconds=0.5",
            "result=reported",
        ];
        assert_one(&faults(None), &all);
        assert_one(&faults(None), &parts);
        assert_silent(&faults(Some(&bad)));
        let line = good_line(&rig_with_limits(), &bad, Some(&bad), "joints");
        assert!(line.contains("beyond_as_in_original=knee.l"), "{line}");
        // Nobody asked for it.
        assert_silent(&self::faults(&rig_file(), &bad, None));
    }
    for (axis, degrees) in [(0, 140.0), (0, -4.0), (2, 9.0), (1, -19.0)] {
        assert_silent(&faults(&rig_with_limits(), &bent(axis, degrees), None));
    }
}

#[test]
fn a_turn_is_measured_while_the_joint_bends() {
    let both = |around: f64| {
        // First around the shin, then to the back.
        let [x, y] = [90.0_f64, around].map(|angle| (angle.to_radians() / 2.0).sin_cos());
        let way = vec![x.0 * y.1, x.1 * y.0, x.0 * y.0, x.1 * y.1];
        figure(&body("Kneel", vec![(KNEE, "rotation", vec![way])]).file(true))
    };
    assert_silent(&faults(&rig_with_limits(), &both(15.0), None));
    let parts = ["bone=knee.l degrees=35 limit=20", "turns too far"];
    assert_one(&faults(&rig_with_limits(), &both(35.0), None), &parts);
}

#[test]
fn a_finished_file_is_tested_for_joints_and_lengths() {
    let recipe = json!({
        "format": "tilewright.model-recipe/1", "kind": "body", "license": "CC0-1.0",
        "author": "Somebody", "source": "tubes", "scale": 0.5, "looks": "+z",
        "levels": [["skin"]], "surfaces": [{"material": "Skin"}],
        "movements": [{"name": "kneel", "clip": "Kneel", "stops": true}],
    });
    let finished = |channel: Channel| {
        let file = body("Kneel", vec![channel]).file(true);
        let model = made(&recipe, &file, None).expect("a model");
        Figure::of_models(&[("tubes".to_owned(), model)], 0.5).expect("a figure")
    };
    // The model looks the other way than the .glb, and the rig is for both.
    let rig = rig_with_limits();
    let bent = |degrees| finished((KNEE, "rotation", vec![turn(0, 0.0), turn(0, degrees)]));
    assert_silent(&faults(&rig, &bent(90.0), None));
    assert_one(
        &faults(&rig, &bent(-30.0), None),
        &["degrees=-30", "the wrong way"],
    );
    let long = vec![vec![0.25, 0.0, 0.0], vec![0.30, 0.0, 0.0]];
    let long = finished((ELBOW, "translation", long));
    assert_one(
        &faults(&rig, &long, None),
        &["check=length", "cm=30.0", "refused"],
    );
}

/// The body with bent arm and a sleeve around the forearm that one bone holds.
fn with_sleeve(bone: usize, moved: Option<Channel>) -> Figure {
    let mut channels = vec![(ELBOW, "rotation", vec![turn(2, 0.0), turn(2, 90.0)])];
    channels.extend(moved);
    let mut file = body("Greet", channels).file(true);
    let mut sleeve = Made::bare();
    sleeve.tube(bone, [0.5, 1.2, 0.0], [0.65, 1.2, 0.0], 0.045);
    put(&mut file, "sleeve", &sleeve, |_| vec![(bone, 1.0)]);
    let mut figure = figure(&file);
    figure.mark_skin(&["skin".to_owned()]).expect("skin");
    figure
}

#[test]
fn clothes_that_do_not_follow_the_skin_are_found() {
    let good = with_sleeve(ELBOW, None);
    let bad = with_sleeve(ARM, None);
    assert_silent(&faults(&rig_file(), &good, None));
    assert_silent(&faults(&rig_file(), &good, Some(&good)));
    let line = good_line(&rig_file(), &good, None, "clothes");
    assert!(line.contains("points=84 loose=0"), "{line}");
    let parts = [
        "check=clothes mesh=sleeve points=78 bone=arm.l cm=",
        "movement=greet seconds=0.5",
        "why=\"so much farther from the skin than at rest\"",
        "result=reported",
    ];
    assert_one(&faults(&rig_file(), &bad, None), &parts);
    // As in the original.
    assert_silent(&faults(&rig_file(), &bad, Some(&bad)));
    let line = good_line(&rig_file(), &bad, Some(&bad), "clothes");
    assert!(line.contains("loose_as_in_original=78"), "{line}");
}

#[test]
fn clothes_may_slide_along_the_skin() {
    // 4 cm towards the elbow.
    let shifts = vec![vec![0.05, -0.05, 0.0], vec![0.01, -0.05, 0.0]];
    let sliding = with_sleeve(THING, Some((THING, "translation", shifts)));
    assert_silent(&faults(&rig_file(), &sliding, None));
}

#[test]
fn skin_must_be_there() {
    let mut figure = figure(&Made::new().file(true));
    let error = figure.mark_skin(&["fur".to_owned()]).expect_err("no fur");
    assert!(error.contains("no mesh \"fur\""), "{error}");
}

#[test]
fn what_is_lost_with_the_fifth_bone_is_said() {
    let figure = |chest: f64| {
        let mut ring = Made::bare();
        ring.tube(WRIST, WRIST_AT, [0.8, 1.2, 0.0], 0.035);
        let mut file = Made::new().file(true);
        put(&mut file, "band", &ring, |_| {
            let own = 0.55 - chest;
            vec![
                (CHEST, chest),
                (WRIST, own),
                (ELBOW, 0.15),
                (ARM, 0.15),
                (7, 0.15),
            ]
        });
        figure(&file)
    };
    let parts = [
        "check=four_bones points=84 cm=",
        "bone=wrist.l movement=walk seconds=",
        "result=reported",
    ];
    assert_one(&faults(&rig_file(), &figure(0.1), None), &parts);
    assert_silent(&faults(&rig_file(), &figure(0.001), None));
}

#[test]
fn the_same_files_give_the_same_report() {
    let texts = || {
        let bad = figure(&with_thick_arm(0.02, SOFT, turn(0, 118.0)));
        let good = figure(&with_thick_arm(0.02, HARD, turn(0, 118.0)));
        let lines = lines_with(&rig_with_limits(), &bad, Some(&good));
        lines.iter().map(Line::text).collect::<Vec<_>>()
    };
    let first = texts();
    assert!(first.iter().any(|line| line.contains("result=reported")));
    assert_eq!(first, texts());
}

#[test]
fn broken_limits_are_refused() {
    for (bone, limits, part) in [
        ("Tail", json!({"turn": 5}), "there is no bone \"Tail\""),
        ("Hips", json!({"turn": 5}), "hangs on no bone"),
        ("Knee.L", json!({}), "says nothing"),
        ("Knee.L", json!({"twist": 5}), "twist"),
        (
            "Knee.L",
            json!({"turn": -5}),
            "\"turn\" must be from 0 to 180",
        ),
        (
            "Knee.L",
            json!({"side": 91, "toward": [1, 0, 0]}),
            "\"side\" must be from 0 to 90",
        ),
        (
            "Knee.L",
            json!({"bend": [0, 90]}),
            "\"toward\" goes together with",
        ),
        (
            "Knee.L",
            json!({"turn": 5, "toward": [1, 0, 0]}),
            "\"toward\" goes together with",
        ),
        (
            "Knee.L",
            json!({"bend": [90, 0], "toward": [1, 0, 0]}),
            "the least and the most",
        ),
        (
            "Knee.L",
            json!({"bend": [90], "toward": [1, 0, 0]}),
            "a list of 2 numbers",
        ),
    ] {
        let mut rig = rig_file();
        rig["limits"] = json!({ bone: limits });
        let error = Rig::read(rig.to_string().as_bytes())
            .err()
            .expect("an error");
        assert!(error.contains(part), "{part} is not in: {error}");
    }
    let mut rig = rig_with_limits();
    for (looks, part) in [
        (json!("north"), "must be \"+z\" or \"-z\""),
        (Value::Null, "must be \"+z\" or \"-z\""),
    ] {
        rig["looks"] = looks;
        let error = Rig::read(rig.to_string().as_bytes())
            .err()
            .expect("an error");
        assert!(error.contains(part), "{part} is not in: {error}");
    }
    rig.as_object_mut().expect("a rig").remove("looks");
    let error = Rig::read(rig.to_string().as_bytes())
        .err()
        .expect("an error");
    assert!(error.contains("\"toward\" needs \"looks\""), "{error}");
    // This shows only with a figure.
    let mut rig = rig_with_limits();
    rig["limits"] = json!({"Leg.L": {"toward": [0, -1, 0.01], "side": 5}});
    let rig = Rig::read(rig.to_string().as_bytes()).expect("a rig");
    let error = compare(&rig, &figure(&Made::new().file(true)), None, &[]).err();
    assert!(error.is_some_and(|error| error.contains("must point across the bone")));
}
