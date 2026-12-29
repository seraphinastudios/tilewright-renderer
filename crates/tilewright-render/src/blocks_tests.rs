// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Named blocks written into finished files, from what a person or a program writes.

use crate::{
    blocks::{load, write},
    dressed,
};
use serde_json::{Map, Value, json};
use tilewright_render_resources::{Limb, Model, ModelBlock};
use tilewright_render_testkit::{Build, arm_model, creature_model, person_model, sleeve_model};

fn creature() -> Model {
    creature_model().expect("the creature")
}

/// The same model without a block.
fn bare(model: &Model) -> Model {
    let mut parts = model.parts();
    parts.blocks.clear();
    Model::make(&parts).expect("no blocks")
}

fn sides(steps: impl Into<f64>) -> f64 {
    steps.into() / 4_096.0
}

fn limb(model: &Model, limb: &Limb, number: usize) -> Value {
    let bone = |bone: u8| model.bones()[usize::from(bone)].name.clone();
    let mut said = json!({
        "name": format!("limb{number}"), "kind": if limb.arm { "arm" } else { "leg" },
        "trunk": bone(limb.trunk), "upper": bone(limb.upper), "lower": bone(limb.lower),
        "end": bone(limb.end), "hinge": limb.hinge.map(|part| f64::from(part) / 127.0),
        "bend": limb.bend, "end_turn": limb.end_turn, "tip_turn": limb.tip_turn,
        "up": sides(limb.up), "down": sides(limb.down),
    });
    for (key, number) in [("third", limb.third), ("tip", limb.tip)] {
        if let Some(number) = number {
            said[key] = json!(bone(number));
        }
    }
    for (key, point) in [("heel", limb.heel), ("ball", limb.ball), ("toe", limb.toe)] {
        if let Some(point) = point {
            said[key] = json!(model.named_points()[usize::from(point)].name);
        }
    }
    said
}

/// What a person would write to get the blocks that a figure of the testkit has.
fn written(model: &Model) -> Value {
    let bone = |bone: u8| model.bones()[usize::from(bone)].name.clone();
    let mut movements = Map::new();
    let mut marks = Map::new();
    let mut poses = model.marks().iter();
    let limbs = model.limbs().iter();
    let legs: Vec<_> = limbs.enumerate().filter(|(_, limb)| !limb.arm).collect();
    for (movement, change) in model.movements().iter().zip(model.changes()) {
        let seconds = |time: u8| f64::from(time) / 60.0;
        let mut said = json!({
            "into": seconds(change.into), "out": seconds(change.out),
            "feet_reach": change.feet_reach, "gait": change.gait,
        });
        if change.rounds != [0; 2] {
            said["rounds"] = json!(change.rounds);
        }
        movements.insert(movement.name.clone(), said);
        let poses = poses.by_ref().take(movement.poses.into()).map(|mark| {
            let down = |part: usize| -> Vec<_> {
                let down = legs
                    .iter()
                    .enumerate()
                    .filter(|(leg, _)| mark.leg(*leg)[part]);
                down.map(|(_, (limb, _))| format!("limb{limb}")).collect()
            };
            json!({"heels": down(0), "balls": down(1), "rise": f64::from(mark.rise) / 255.0,
                "beat": f64::from(mark.beat) / 256.0})
        });
        marks.insert(movement.name.clone(), poses.collect());
    }
    let limbs = model.limbs().iter().enumerate();
    let mut helpers = Map::new();
    let mut flesh = Map::new();
    for (number, (helper, thick)) in (0_u8..).zip(model.helpers().iter().zip(model.flesh())) {
        if let Some(halved) = helper {
            helpers.insert(bone(number), json!(bone(*halved)));
        }
        flesh.insert(bone(number), json!(sides(*thick)));
    }
    let mut said = json!({
        "format": "tilewright.model-blocks/1", "movements": movements, "marks": marks,
        "limbs": limbs.map(|(number, one)| limb(model, one, number)).collect::<Vec<_>>(),
        "helpers": helpers, "flesh": flesh,
    });
    if let Some(cloth) = model.cloth() {
        let chains = cloth.chains.iter().enumerate().map(|(number, chain)| {
            let links = (1_u8..).zip(&chain.links).map(|(link, said)| {
                json!({"bone": bone(said.bone), "knot": said.knot.map(sides),
                    "most": sides(said.most), "swings": 2.2 - 0.4 * f64::from(link),
                    "damping": 0.45, "turn": f64::from(said.turn_drive) / 255.0,
                    "way": f64::from(said.way_drive) / 255.0})
            });
            let mut made = json!({
                "name": format!("chain{number}"), "bone": bone(chain.bone),
                "place": chain.place.map(sides), "off_legs": chain.off_legs,
                "off_trunk": chain.off_trunk, "above_ground": chain.above_ground,
                "links": links.collect::<Vec<_>>(),
            });
            if let Some(next) = chain.next {
                made["next"] = json!(format!("chain{next}"));
            }
            made
        });
        said["cloth"] = json!({
            "clearance": sides(cloth.clearance), "chains": chains.collect::<Vec<_>>(),
            "movements": {"stand": 1, "walk": 200.0 / 255.0},
        });
    }
    said
}

fn made(said: &Value, model: &Model) -> Result<Model, String> {
    write(said.to_string().as_bytes(), model)
}

#[test]
fn what_is_written_down_becomes_the_blocks() {
    let mut figures = vec![creature()];
    figures.extend(Build::ALL.map(|build| person_model(build).expect("a person")));
    for figure in figures {
        let bare = bare(&figure);
        assert!(bare.blocks().is_empty());
        let made = made(&written(&figure), &bare).expect("the blocks");
        assert_eq!(made.bytes(), figure.bytes());
        // Nets and poses stay as they are; only the length in the header is another.
        let length = bare.bytes().len();
        assert_eq!(made.bytes()[..8], bare.bytes()[..8]);
        assert_eq!(made.bytes()[12..length], bare.bytes()[12..]);
        // The clothes of a child are still there.
        dressed::check(&made, made.bones(), |surface| surface.to_string()).expect("dressed");
    }
}

#[test]
fn only_the_named_blocks_are_replaced() {
    let creature = creature();
    let unknown = ModelBlock {
        name: *b"NEW1",
        data: vec![7; 9],
    };
    let creature = creature
        .with_blocks(&[unknown])
        .expect("a block of tomorrow");
    let said = json!({"format": "tilewright.model-blocks/1", "flesh": {"HEAD": 0.25}});
    let changed = made(&said, &creature).expect("other flesh");
    let head = creature.bones().iter().position(|bone| bone.name == "head");
    assert_eq!(changed.flesh()[head.expect("a head")], 1_024);
    assert_eq!(
        changed.flesh().iter().filter(|thick| **thick > 0).count(),
        1
    );
    for (before, after) in creature.blocks().iter().zip(changed.blocks()) {
        assert_eq!(before.name, after.name);
        assert_eq!(*before == after, before.name != *b"FLSH");
    }
}

#[test]
fn a_piece_can_say_how_far_its_hem_is_up() {
    let said = json!({"format": "tilewright.model-blocks/1", "cloth": {"clearance": 0.05}});
    let sleeve = made(&said, &sleeve_model().expect("a sleeve")).expect("a hem");
    assert_eq!(sleeve.cloth().map(|cloth| cloth.clearance), Some(205));
    let mut said = said;
    said["cloth"]["movements"] = json!({});
    let error = made(&said, &sleeve).expect_err("movements");
    assert!(error.contains("no movements of its own"), "{error}");
}

type Break = (&'static str, fn(&mut Value));

#[test]
#[allow(clippy::too_many_lines)] // A list.
fn what_is_wrong_is_named() {
    let creature = creature();
    let right = written(&creature);
    let cases: Vec<Break> = vec![
        ("\"format\" must be", |said| said["format"] = json!("other")),
        ("unknown key \"tails\"", |said| said["tails"] = json!([])),
        ("missing \"walk\"", |said| {
            said["movements"]
                .as_object_mut()
                .expect("an object")
                .remove("walk");
        }),
        ("unknown key \"swim\"", |said| {
            said["movements"]["swim"] = json!({});
        }),
        ("movement \"walk\": unknown key", |said| {
            said["movements"]["walk"]["speed"] = json!(1);
        }),
        ("a time is too large", |said| {
            said["movements"]["walk"]["into"] = json!(5);
        }),
        ("\"gait\" must be a whole number", |said| {
            said["movements"]["walk"]["gait"] = json!(0.5);
        }),
        ("two times in milliseconds", |said| {
            said["movements"]["walk"]["rounds"] = json!([500]);
        }),
        ("the rule \"bad-move-block\"", |said| {
            said["movements"]["walk"]["rounds"] = json!([500, 400]);
        }),
        ("must be a list of 1 to 16", |said| {
            said["limbs"] = json!([]);
        }),
        ("limb \"limb0\" is there twice", |said| {
            said["limbs"][1]["name"] = json!("limb0");
        }),
        ("limb \"limb1\": there is no bone \"wing\"", |said| {
            said["limbs"][1]["upper"] = json!("wing");
        }),
        ("limb \"limb1\": there is no named point \"wing\"", |said| {
            said["limbs"][1]["toe"] = json!("wing");
        }),
        ("must be leg or arm", |said| {
            said["limbs"][1]["kind"] = json!("wing");
        }),
        ("has no direction", |said| {
            said["limbs"][1]["hinge"] = json!([0, 0, 0]);
        }),
        ("two whole angles", |said| {
            said["limbs"][1]["bend"] = json!([0, 300]);
        }),
        ("from 0 to 180", |said| {
            said["limbs"][1]["end_turn"] = json!(181);
        }),
        ("\"up\" must be from 0 to 1", |said| {
            said["limbs"][1]["up"] = json!(1.5);
        }),
        (
            "limb \"limb2\" breaks the rule \"bad-limb-block\"",
            |said| {
                said["limbs"][2]["trunk"] = json!("head");
            },
        ),
        ("\"limbs\" must be there too", |said| {
            said.as_object_mut().expect("an object").remove("limbs");
        }),
        ("7 poses, but the movement has 8", |said| {
            said["marks"]["walk"].as_array_mut().expect("a list").pop();
        }),
        ("has no leg \"tail\"", |said| {
            said["marks"]["walk"][3]["heels"] = json!(["tail"]);
        }),
        ("\"rise\" must be from 0 to 1", |said| {
            said["marks"]["walk"][3]["rise"] = json!(-0.1);
        }),
        (
            "helper \"head\" breaks the rule \"bad-help-block\"",
            |said| {
                said["helpers"]["head"] = json!("neck");
            },
        ),
        ("a length is too large", |said| {
            said["flesh"]["head"] = json!(-0.1);
        }),
        ("\"flesh\": there is no bone", |said| {
            said["flesh"]["wing"] = json!(0.1);
        }),
        ("must be a list of at most 12", |said| {
            said["cloth"]["chains"] = json!(vec![json!({}); 13]);
        }),
        ("chain \"chain0\" is there twice", |said| {
            said["cloth"]["chains"][2]["name"] = json!("chain0");
        }),
        ("there is no other chain \"chain1\"", |said| {
            said["cloth"]["chains"][1]["next"] = json!("chain1");
        }),
        (
            "chain \"chain1\" breaks the rule \"bad-cloth-block\"",
            |said| {
                said["cloth"]["chains"][1]["bone"] = json!("hips");
            },
        ),
        ("link \"tail_1\": \"swings\" must be above 0", |said| {
            said["cloth"]["chains"][0]["links"][0]["swings"] = json!(0);
        }),
        ("must be three numbers", |said| {
            said["cloth"]["chains"][0]["links"][0]["knot"] = json!([0, 1]);
        }),
        ("swings in \"walk\" must be from 0 to 1", |said| {
            said["cloth"]["movements"]["walk"] = json!(2);
        }),
        ("\"movements\" of the cloth: missing \"stand\"", |said| {
            said["cloth"]["movements"]
                .as_object_mut()
                .expect("an object")
                .remove("stand");
        }),
    ];
    for (words, change) in cases {
        let mut said = right.clone();
        change(&mut said);
        let error = made(&said, &creature).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    }
    let nothing = json!({"format": "tilewright.model-blocks/1"});
    let error = made(&nothing, &creature).expect_err("nothing");
    assert!(error.contains("none of movements"), "{error}");
    // A file whose bones do not say what they hang on.
    let mut arm = arm_model().expect("an arm").parts();
    arm.bones[1].parent = None;
    let arm = Model::make(&arm).expect("an arm");
    let said = json!({"format": "tilewright.model-blocks/1", "helpers": {"lower": "upper"}});
    let error = made(&said, &arm).expect_err("no parents");
    assert!(error.contains("bad-help-block"), "{error}");
}

#[test]
fn files_are_read_and_a_broken_one_is_named() {
    let folder = tempfile::tempdir().expect("a folder");
    let (said, model) = (
        folder.path().join("said.json"),
        folder.path().join("a.twmodel"),
    );
    let creature = creature();
    std::fs::write(&said, written(&creature).to_string()).expect("written");
    std::fs::write(&model, bare(&creature).bytes()).expect("written");
    assert_eq!(load(&said, &model).expect("made").bytes(), creature.bytes());
    let mut broken = creature.bytes().to_vec();
    broken.truncate(broken.len() - 4);
    std::fs::write(&model, broken).expect("written");
    let error = load(&said, &model).expect_err("cut off");
    assert!(
        error.contains("a.twmodel") && error.contains("wrong-length"),
        "{error}"
    );
}
