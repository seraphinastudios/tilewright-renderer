// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Models made of small `.glb` files that are written here, right ones and
//! broken ones.

use crate::{
    glb::{BYTE, Glb, MAXIMUM_NUMBERS},
    model::make,
    view_file::hex,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tilewright_render_resources::{AgeGroup, Finish, Model, ModelKind, STRIDE_STEPS, UNTURNED};

/// A `.glb` in parts.
#[derive(Clone)]
pub(crate) struct File {
    pub(crate) json: Value,
    binary: Vec<u8>,
}

impl File {
    pub(crate) fn new() -> Self {
        Self {
            json: json!({
                "asset": {"version": "2.0"}, "buffers": [{"byteLength": 0}],
                "bufferViews": [], "accessors": [], "materials": [], "meshes": [], "nodes": [],
            }),
            binary: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, list: &str, value: Value) -> usize {
        let list = self.json[list].as_array_mut().expect("a list");
        list.push(value);
        list.len() - 1
    }

    pub(crate) fn numbers(
        &mut self,
        kind: &str,
        component: u32,
        normalized: bool,
        rows: &[impl AsRef<[f64]>],
    ) -> usize {
        let start = self.binary.len();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Small test numbers.
        for number in rows.iter().flat_map(AsRef::as_ref).copied() {
            match component {
                5_120 => self.binary.extend((number as i8).to_le_bytes()),
                5_121 => self.binary.push(number as u8),
                5_123 => self.binary.extend((number as u16).to_le_bytes()),
                5_125 => self.binary.extend((number as u32).to_le_bytes()),
                _ => self.binary.extend((number as f32).to_le_bytes()),
            }
        }
        let length = self.binary.len() - start;
        self.binary.resize(self.binary.len().next_multiple_of(4), 0);
        self.json["buffers"][0]["byteLength"] = json!(self.binary.len());
        let view = self.push(
            "bufferViews",
            json!({"buffer": 0, "byteOffset": start, "byteLength": length}),
        );
        self.push(
            "accessors",
            json!({"bufferView": view, "componentType": component, "normalized": normalized,
                "count": rows.len(), "type": kind}),
        )
    }

    pub(crate) fn floats(&mut self, kind: &str, rows: &[impl AsRef<[f64]>]) -> usize {
        self.numbers(kind, 5_126, false, rows)
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut json = serde_json::to_vec(&self.json).expect("JSON");
        json.resize(json.len().next_multiple_of(4), b' ');
        let word = |number: usize| u32::try_from(number).expect("a short file").to_le_bytes();
        let mut file = b"glTF".to_vec();
        file.extend(word(2));
        file.extend(word(28 + json.len() + self.binary.len()));
        for (kind, chunk) in [(b"JSON", &json), (b"BIN\0", &self.binary)] {
            file.extend(word(chunk.len()));
            file.extend(kind);
            file.extend(chunk);
        }
        file
    }
}

/// A square from the ground up that faces south, as an arm of two bones if
/// `bones`. Its last two points are the first two again.
fn square(bones: bool) -> File {
    let mut file = File::new();
    file.push("materials", json!({"name": "Oak"}));
    let places: [&[f64]; 6] = [
        &[0.0, 0.0, 0.0],
        &[1.0, 0.0, 0.0],
        &[1.0, 1.0, 0.0],
        &[0.0, 1.0, 0.0],
        &[0.0, 0.0, 0.0],
        &[1.0, 1.0, 0.0],
    ];
    let position = file.floats("VEC3", &places);
    let normal = file.floats("VEC3", &[&[0.0, 0.0, 2.0]; 6]);
    let texture = file.floats(
        "VEC2",
        &[
            &[0.0, 1.0],
            &[1.0, 1.0],
            &[1.0, 0.0],
            &[0.0, 0.0],
            &[0.0, 1.0],
            &[1.0, 0.0],
        ],
    );
    let color = file.numbers("VEC4", 5_121, true, &[&[200.0, 200.0, 200.0, 255.0]; 6]);
    // Two triangles, and three with one point twice.
    let indices = file.numbers(
        "SCALAR",
        5_123,
        false,
        &[
            &[0.0],
            &[1.0],
            &[2.0],
            &[4.0],
            &[5.0],
            &[3.0],
            &[0.0],
            &[4.0],
            &[1.0],
            &[1.0],
            &[0.0],
            &[4.0],
            &[0.0],
            &[1.0],
            &[4.0],
        ],
    );
    let mut attributes = json!({
        "POSITION": position, "NORMAL": normal, "TEXCOORD_0": texture, "COLOR_0": color,
    });
    if bones {
        let upper: &[f64] = &[0.0, 0.0, 0.0, 0.0];
        let lower: &[f64] = &[1.0, 0.0, 0.0, 0.0];
        let joints = [upper, lower, lower, upper, upper, lower];
        attributes["JOINTS_0"] = json!(file.numbers("VEC4", 5_121, false, &joints));
        let half: &[f64] = &[0.9, 0.1, 0.0, 0.0];
        let whole: &[f64] = &[1.0, 0.0, 0.0, 0.0];
        let weights = [whole, half, whole, whole, whole, whole];
        attributes["WEIGHTS_0"] = json!(file.floats("VEC4", &weights));
    }
    file.push(
        "meshes",
        json!({"primitives": [{"attributes": attributes, "indices": indices, "material": 0}]}),
    );
    file
}

fn still_file() -> File {
    let mut file = square(false);
    // The mesh stands one to the east on a base twice as large, turned by a
    // quarter so that its south shows east.
    let half = 0.5_f64.sqrt();
    file.push(
        "nodes",
        json!({"name": "Base", "scale": [2, 2, 2], "children": [1]}),
    );
    file.push(
        "nodes",
        json!({"name": "Chest", "mesh": 0, "translation": [1, 0, 0],
            "rotation": [0, half, 0, half]}),
    );
    file
}

fn still_recipe() -> Value {
    json!({
        "format": "tilewright.model-recipe/1", "kind": "still", "license": "MIT",
        "author": "Somebody", "source": "chest.blend", "scale": 0.5, "looks": "-z",
        "levels": [["Chest"]],
        "surfaces": [{"material": "Oak", "picture": "oak-wood", "color": "#c98f2B",
            "finish": "wood", "both_sides": true, "keeps_facing": true,
            "cut_out": true, "repeat": 2}],
        "named_points": [{"name": "lid", "place": [0, 2, 1]}],
    })
}

/// Two bones on a node that is moved and turned, one clip that turns the second
/// bone by a quarter while the first one rises, and one that keeps still.
fn arm_file() -> File {
    let mut file = square(true);
    let half = 0.5_f64.sqrt();
    file.push(
        "nodes",
        json!({"name": "Rig", "translation": [0, 0, 0], "children": [1]}),
    );
    file.push("nodes", json!({"name": "Upper.L", "children": [2]}));
    file.push(
        "nodes",
        json!({"name": "Lower L", "translation": [1, 0, 0]}),
    );
    file.push(
        "nodes",
        json!({"name": "Sleeve", "mesh": 0, "skin": 0, "translation": [9, 9, 9]}),
    );
    let mut upper = [0.0; 16];
    let mut lower = [0.0; 16];
    for at in [0, 5, 10, 15] {
        upper[at] = 1.0;
        lower[at] = 1.0;
    }
    lower[12] = -1.0;
    let matrices = file.floats("MAT4", &[&upper, &lower]);
    file.json["skins"] = json!([{"joints": [1, 2], "inverseBindMatrices": matrices}]);
    let times = file.floats("SCALAR", &[&[0.0], &[1.0]]);
    let turns = file.floats("VEC4", &[&[0.0, 0.0, 0.0, 1.0], &[0.0, 0.0, -half, -half]]);
    let rise = file.floats("VEC3", &[&[0.0, 0.0, 0.0], &[0.0, 1.0, 0.0]]);
    let once = file.floats("SCALAR", &[&[0.0]]);
    let still = file.floats("VEC3", &[&[1.0, 1.0, 1.0]]);
    file.json["animations"] = json!([
        {"name": "Bend", "samplers": [{"input": times, "output": turns},
            {"input": times, "output": rise, "interpolation": "LINEAR"}],
         "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}},
            {"sampler": 1, "target": {"node": 1, "path": "translation"}}]},
        {"name": "Still", "samplers": [{"input": once, "output": still}],
         "channels": [{"sampler": 0, "target": {"node": 1, "path": "scale"}}]},
    ]);
    file
}

fn arm_recipe() -> Value {
    json!({
        "format": "tilewright.model-recipe/1", "kind": "body", "license": "MIT",
        "author": "Somebody", "source": "arm.blend", "scale": 1, "looks": "+z",
        "poses_per_second": 4,
        "levels": [["Sleeve"]],
        "surfaces": [{"material": "Oak", "area": 2, "level": "#808182"}],
        "named_points": [{"name": "hand", "bone": "Lower L", "place": [1, 1, 0.5]}],
        "movements": [
            {"name": "bend", "clip": "Bend", "stride": 1.5},
            {"name": "bend-once", "clip": "Bend", "stops": true},
            {"name": "still", "clip": "Still"},
        ],
    })
}

fn piece_recipe() -> Value {
    let mut recipe = arm_recipe();
    recipe["kind"] = json!("piece");
    for key in ["movements", "poses_per_second"] {
        recipe.as_object_mut().expect("an object").remove(key);
    }
    recipe
}

pub(crate) fn made(recipe: &Value, file: &File, body: Option<&Model>) -> Result<Model, String> {
    make(recipe.to_string().as_bytes(), &file.bytes(), body)
}

fn arm() -> Model {
    made(&arm_recipe(), &arm_file(), None).expect("the arm")
}

#[test]
fn a_still_thing_is_made_as_the_recipe_says() {
    let chest = made(&still_recipe(), &still_file(), None).expect("the chest");
    assert_eq!(chest.kind(), ModelKind::Still);
    assert_eq!((chest.grid(), chest.license()), (12, "MIT"));
    assert_eq!(
        (chest.author(), chest.source()),
        ("Somebody", "chest.blend")
    );
    // Six points of the .glb are four, and the flat triangle is gone.
    assert_eq!(chest.point_count(), 4);
    assert_eq!(chest.corners().collect::<Vec<_>>(), [0, 1, 2, 0, 2, 3]);
    // One to the east, twice as large, halved by the recipe. The far end of the
    // square, one east at rest, is one north after the quarter turn.
    let places: Vec<_> = (0..4).filter_map(|at| chest.point(at)).collect();
    assert_eq!(places[0].place, [4_096, 0, 0]);
    assert_eq!(places[1].place, [4_096, 0, -4_096]);
    assert_eq!(places[2].place, [4_096, 4_096, -4_096]);
    assert_eq!(places[1].facing, [127, 0, 0]);
    assert_eq!(places[1].shade, 200);
    // Two pictures fit into the reach of the numbers.
    assert_eq!(places[1].texture, [32_768, 32_768]);
    let oak = &chest.surfaces()[0];
    assert_eq!(oak.picture.as_deref(), Some("oak-wood"));
    assert_eq!((oak.color, oak.level), ([0xc9, 0x8f, 0x2b], [255; 3]));
    assert_eq!((oak.area, oak.finish, oak.repeat), (0, Finish::Wood, 2));
    assert!(oak.both_sides && oak.keeps_facing && oak.cut_out);
    let mut recipe = still_recipe();
    recipe["surfaces"][0]["keeps_facing"] = json!(false);
    let plain = made(&recipe, &still_file(), None).expect("the chest");
    assert!(!plain.surfaces()[0].keeps_facing);
    assert_eq!(chest.named_place(&[], "lid"), Some([0.0, 1.0, 0.5]));

    // Turned round, and on a coarser grid.
    let mut recipe = still_recipe();
    recipe["looks"] = json!("+z");
    recipe["grid"] = json!(8);
    let chest = made(&recipe, &still_file(), None).expect("the chest");
    let point = chest.point(1).expect("a point");
    assert_eq!((point.place, point.facing), ([-256, 0, 256], [-127, 0, 0]));
}

#[test]
fn a_body_gets_its_bones_and_poses() {
    let arm = arm();
    let names: Vec<_> = arm.bones().iter().map(|bone| bone.name.as_str()).collect();
    assert_eq!(names, ["upper.l", "lower_l"]);
    // The .glb looks south, so its east is west here.
    assert_eq!(arm.bones()[1].place, [-4_096, 0, 0]);
    let [bend, once, still] = arm.movements() else {
        panic!("three movements");
    };
    assert_eq!((bend.millis, bend.poses, bend.stops), (1_000, 4, false));
    assert_eq!(bend.stride, STRIDE_STEPS / 2 * 3);
    assert_eq!((once.millis, once.poses, once.stops), (1_000, 4, true));
    // A clip of one moment is one pose and takes as long as one.
    assert_eq!((still.millis, still.poses, still.stride), (250, 1, 0));

    // The point at the second bone's place rises with the first one: after half
    // of the round by a half. The hand, 1 up and 0.5 south of it, turns to the
    // glb's west by 45 degrees.
    let half = 0.5_f64.sqrt();
    #[allow(clippy::cast_possible_truncation)] // Compared roughly.
    let near = |place: [f32; 3], wanted: [f64; 3]| {
        let close = |(a, b): (&f32, &f64)| (a - *b as f32).abs() < 0.000_5;
        place.iter().zip(&wanted).all(close)
    };
    let hand = |pose: usize| {
        let matrices = arm.matrices(pose).expect("a pose");
        arm.named_place(&matrices, "hand").expect("the hand")
    };
    assert!(near(hand(0), [-1.0, 1.0, -0.5]), "{:?}", hand(0));
    assert!(
        near(hand(2), [-1.0 + half, 0.5 + half, -0.5]),
        "{:?}",
        hand(2)
    );
    // An even speed: a third of the way is 30 degrees.
    let third = [-1.0 + 0.5, 1.0 / 3.0 + 0.75_f64.sqrt(), -0.5];
    assert!(near(hand(5), third), "{:?}", hand(5));
    // The movement that stops ends with its very end.
    assert!(near(hand(7), [0.0, 1.0, -0.5]), "{:?}", hand(7));
    // The file has the turn whose last number is not negative.
    assert!(
        (0..arm.pose_count()).all(|pose| arm.bone_pose(pose, 1).is_some_and(|p| p.turn[3] >= 0))
    );

    let held = arm.weights(1).expect("held by one bone twice");
    assert_eq!((held.bones, held.shares), ([1, 0, 0, 0], [229, 26, 0, 0]));
    assert_eq!(arm.surfaces()[0].level, [128, 129, 130]);
    assert_eq!(arm.surfaces()[0].picture, None);
    // Without a picture the places in it do not count.
    assert_eq!(arm.point(2).map(|point| point.texture), Some([0; 2]));
}

#[test]
fn stepped_keys_do_not_blend() {
    let mut file = arm_file();
    file.json["animations"][0]["samplers"][1]["interpolation"] = json!("STEP");
    let arm = made(&arm_recipe(), &file, None).expect("the arm");
    assert_eq!(arm.bone_pose(3, 0).map(|pose| pose.shift), Some([0; 3]));
    assert_eq!(
        arm.bone_pose(7, 0).map(|pose| pose.shift),
        Some([0, 4_096, 0])
    );
}

#[test]
fn a_piece_finds_its_bones_in_the_body() {
    let body = arm();
    // The bones of the piece come in another order.
    let mut file = arm_file();
    file.json["skins"][0]["joints"] = json!([2, 1]);
    let matrices = file.json["skins"][0]["inverseBindMatrices"]
        .as_u64()
        .expect("a number");
    let view = &file.json["bufferViews"][usize::try_from(matrices).expect("small")];
    let start = usize::try_from(view["byteOffset"].as_u64().expect("a number")).expect("small");
    let (first, second) = file.binary[start..start + 128].split_at_mut(64);
    first.swap_with_slice(second);
    let sleeve = made(&piece_recipe(), &file, Some(&body)).expect("the sleeve");
    assert_eq!(sleeve.fits(&body), Ok(()));
    assert_eq!(sleeve.weights(0).map(|held| held.bones), Some([1, 0, 0, 0]));
    assert_eq!(sleeve.named_points()[0].bone, 1);

    let refused = |file: &File, words: &str| {
        let error = made(&piece_recipe(), file, Some(&body)).expect_err(words);
        assert!(error.contains(words), "{error}");
    };
    let mut other = arm_file();
    other.json["nodes"][2]["name"] = json!("Elbow");
    refused(&other, "there is no bone \"Lower L\"");
    let mut recipe = piece_recipe();
    recipe["named_points"] = json!([]);
    let error = made(&recipe, &other, Some(&body)).expect_err("no elbow");
    assert!(
        error.contains("\"elbow\", which the body does not have"),
        "{error}"
    );
    let mut longer = arm_file();
    // One step of 1/4096 may be from rounding, two are not.
    let mut rests = |steps: f32| {
        let bytes = (-1.0 - steps / 4_096.0).to_le_bytes();
        longer.binary[start + 64 + 48..start + 64 + 52].copy_from_slice(&bytes);
        longer.clone()
    };
    assert!(made(&piece_recipe(), &rests(1.0), Some(&body)).is_ok());
    refused(&rests(2.0), "bone \"lower_l\" rests at another place");
    assert!(made(&piece_recipe(), &arm_file(), None).is_err());
    assert!(made(&arm_recipe(), &arm_file(), Some(&body)).is_err());
}

#[test]
fn a_model_can_have_simple_levels() {
    let mut file = still_file();
    file.push("nodes", json!({"name": "Far", "mesh": 0}));
    let mut recipe = still_recipe();
    recipe["levels"] = json!([["Chest", "Far"], ["Far"]]);
    let chest = made(&recipe, &file, None).expect("two levels");
    let points: Vec<_> = chest.levels().iter().map(|level| level.points).collect();
    assert_eq!(points, [8, 4]);
    assert_eq!(chest.levels()[1].corners, [6]);
}

#[test]
fn a_picture_may_lie_beyond_its_edges() {
    let mut file = still_file();
    let far: Vec<[f64; 2]> = vec![
        [-3.0, 5.0],
        [-2.0, 5.0],
        [-2.0, 4.0],
        [-3.0, 4.0],
        [-3.0, 5.0],
        [-2.0, 4.0],
    ];
    let far: Vec<&[f64]> = far.iter().map(|row| &row[..]).collect();
    let texture = file.floats("VEC2", &far);
    file.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(texture);
    let chest = made(&still_recipe(), &file, None).expect("moved by whole pictures");
    assert_eq!(
        chest.point(1).map(|point| point.texture),
        Some([32_768, 32_768])
    );
}

type Break = (&'static str, fn(&mut Value));

#[test]
fn a_recipe_is_strict() {
    let cases: [Break; 32] = [
        ("\"format\" must be", |r| {
            r["format"] = json!("tilewright.model-recipe/2");
        }),
        ("\"kind\" must be", |r| r["kind"] = json!("horse")),
        ("unknown key \"colour\"", |r| r["colour"] = json!(1)),
        ("unknown key \"grid\"", |r| r["grid"] = json!(12)),
        ("\"license\" must be a text", |r| r["license"] = json!("")),
        ("missing \"author\"", |r| {
            r.as_object_mut().expect("an object").remove("author");
        }),
        ("\"scale\" must be above 0", |r| r["scale"] = json!(0)),
        ("\"looks\" must be", |r| r["looks"] = json!("north")),
        ("\"poses_per_second\" must be", |r| {
            r["poses_per_second"] = json!(61);
        }),
        ("\"ignore_alpha\" must be", |r| {
            r["ignore_alpha"] = json!("yes");
        }),
        ("\"levels\" must be a list", |r| {
            r["levels"] = json!("Sleeve");
        }),
        ("each of \"levels\"", |r| r["levels"] = json!([[]])),
        ("no mesh \"Hat\"", |r| r["levels"] = json!([["Hat"]])),
        ("no surface \"Oak\"", |r| r["surfaces"] = json!([])),
        ("surface \"Elm\" is on no mesh", |r| {
            let list = r["surfaces"].as_array_mut().expect("a list");
            list.push(json!({"material": "Elm"}));
        }),
        ("is there twice", |r| {
            let list = r["surfaces"].as_array_mut().expect("a list");
            list.push(json!({"material": "Oak"}));
        }),
        ("go together", |r| {
            r["surfaces"] = json!([{"material": "Oak", "area": 1}]);
        }),
        ("\"area\" must be", |r| r["surfaces"][0]["area"] = json!(5)),
        ("cannot be 0", |r| {
            r["surfaces"][0]["level"] = json!("#ff00ff");
        }),
        ("must be a colour", |r| {
            r["surfaces"][0]["color"] = json!("#+12345");
        }),
        ("\"finish\" must be", |r| {
            r["surfaces"][0]["finish"] = json!("gold");
        }),
        ("needs \"both_sides\"", |r| {
            r["surfaces"][0]["keeps_facing"] = json!(true);
        }),
        ("needs a \"picture\"", |r| {
            r["surfaces"][0]["cut_out"] = json!(true);
        }),
        ("no name for a model file", |r| {
            r["surfaces"][0]["picture"] = json!("Oak");
        }),
        ("no name for a model file", |r| {
            r["movements"][0]["name"] = json!("-bend");
        }),
        ("\"stride\" must be", |r| {
            r["movements"][0]["stride"] = json!(256);
        }),
        ("no clip \"Run\"", |r| {
            r["movements"][0]["clip"] = json!("Run");
        }),
        ("\"clothes\" must be true or false", |r| {
            r["surfaces"][0]["clothes"] = json!("yes");
        }),
        ("\"age_group\" must be adult, teen or child", |r| {
            r["age_group"] = json!("baby");
        }),
        ("each of \"age_groups\" must be adult, teen", |r| {
            r["movements"][0]["age_groups"] = json!(["adult", "old"]);
        }),
        ("each of \"age_groups\" must be in a list", |r| {
            r["movements"][0]["age_groups"] = json!("adult");
        }),
        ("a body needs \"movements\"", |r| r["movements"] = json!([])),
    ];
    for (words, change) in cases {
        let mut recipe = arm_recipe();
        change(&mut recipe);
        let error = made(&recipe, &arm_file(), None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    }
    let twice = arm_recipe()
        .to_string()
        .replacen('{', "{\"kind\":\"body\",", 1);
    let error = make(twice.as_bytes(), &arm_file().bytes(), None).expect_err("a key twice");
    assert!(error.contains("duplicate key"), "{error}");
    let mut recipe = still_recipe();
    recipe["surfaces"][0]["repeat"] = json!(1);
    recipe["levels"] = json!([]);
    let error = made(&recipe, &still_file(), None).expect_err("no levels");
    assert!(error.contains("\"levels\" must name the meshes"), "{error}");
    let mut recipe = arm_recipe();
    recipe["movements"][1]["name"] = json!("bend");
    let error = made(&recipe, &arm_file(), None).expect_err("a movement twice");
    assert!(error.contains("\"bend\" is there twice"), "{error}");
}

/// Whoever uses none of the words that came later gets files that say nothing about them.
#[test]
fn without_new_words_a_file_stays_the_same() {
    let sleeve = made(&piece_recipe(), &arm_file(), Some(&arm())).expect("the sleeve");
    let chest = made(&still_recipe(), &still_file(), None).expect("the chest");
    for (model, digest) in [
        (
            chest,
            "b2e81d9286f96335356ee2b68b1927bae40697553321b47c41ad7f7bd28966d3",
        ),
        (
            arm(),
            "4faebbfe50b8fa5e46d681d004b09ca6b79838edcfdb464bafa450c25867cf91",
        ),
        (
            sleeve,
            "97914f122f4a8f01aebf4b288b0db65bc435bdf6ed02235a670e389a78144604",
        ),
    ] {
        assert_eq!(hex(&Sha256::digest(model.bytes())), digest);
        let again = Model::read(model.bytes()).expect("a file made before");
        assert_eq!(again.age_group(), AgeGroup::Adult);
        assert!(
            again
                .surfaces()
                .iter()
                .all(|surface| !surface.clothes && !surface.cover)
        );
        assert!(
            again
                .bones()
                .iter()
                .all(|bone| !bone.fine && !bone.cloth && !bone.upper_body)
        );
        assert!(
            again
                .named_points()
                .iter()
                .all(|point| point.turn == UNTURNED)
        );
        assert_eq!(again.bytes()[31], 0);
        assert!(again.blocks().is_empty());
        let again = Model::make(&again.parts()).expect("made again");
        assert_eq!(again.bytes(), model.bytes());
    }
}

#[test]
fn a_recipe_asks_for_no_more_than_a_file_holds() {
    let cases: [Break; 11] = [
        ("\"author\" must be one line", |r| {
            r["author"] = json!("a".repeat(256));
        }),
        ("\"levels\" must be a list of at most 3", |r| {
            r["levels"] = json!([["Sleeve"], ["Sleeve"], ["Sleeve"], ["Sleeve"]]);
        }),
        ("\"surfaces\" must be a list of at most 16", |r| {
            r["surfaces"] = json!(vec![r["surfaces"][0].clone(); 17]);
        }),
        ("\"named_points\" must be a list of at most 64", |r| {
            r["named_points"] = json!(vec![r["named_points"][0].clone(); 65]);
        }),
        ("\"movements\" must be a list of at most 64", |r| {
            r["movements"] = json!(vec![r["movements"][0].clone(); 65]);
        }),
        ("\"levels\": \"Sleeve\" is there twice", |r| {
            r["levels"] = json!([["Sleeve", "Sleeve"]]);
        }),
        ("\"levels\": \"Sleeve\" is there twice", |r| {
            r["levels"] = json!([["Sleeve"], ["Sleeve", "Sleeve"]]);
        }),
        ("\"named_points\": \"hand\" is there twice", |r| {
            r["named_points"] = json!(vec![r["named_points"][0].clone(); 2]);
        }),
        ("\"author\" must be one line", |r| {
            r["author"] = json!("A\nB");
        }),
        ("\"source\" must be one line", |r| {
            r["source"] = json!("\u{e9}".repeat(128));
        }),
        ("more than 2048 poses", |r| {
            r["poses_per_second"] = json!(60);
        }),
    ];
    // A clip of a minute, which is not too long.
    let half = 0.5_f64.sqrt();
    let turns = [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half, half]];
    let long = with_turns(&[[0.0], [60.0]], &turns);
    assert!(made(&arm_recipe(), &long, None).is_ok());
    let mut recipe = arm_recipe();
    recipe["author"] = json!("a".repeat(255));
    let arm = made(&recipe, &long, None).expect("a long name");
    assert_eq!(arm.author().len(), 255);
    for (words, change) in cases {
        let mut recipe = arm_recipe();
        change(&mut recipe);
        let error = made(&recipe, &long, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    }
}

#[test]
fn what_a_model_cannot_hold_is_refused() {
    let cases: [Break; 27] = [
        ("without extensions", |j| {
            j["extensionsRequired"] = json!(["X_squeezed"]);
        }),
        ("one buffer", |j| j["buffers"] = json!([])),
        ("hold its buffer itself", |j| {
            j["buffers"][0]["uri"] = json!("arm.bin");
        }),
        ("one skin", |j| j["skins"] = json!([])),
        ("unknown key \"targets\"", |j| {
            j["meshes"][0]["primitives"][0]["targets"] = json!([{}]);
        }),
        ("unknown key \"JOINTS_1\"", |j| {
            j["meshes"][0]["primitives"][0]["attributes"]["JOINTS_1"] = json!(0);
        }),
        ("not made of single triangles", |j| {
            j["meshes"][0]["primitives"][0]["mode"] = json!(5);
        }),
        ("materials 0 has no name", |j| j["materials"][0] = json!({})),
        ("does not hang on the skeleton", |j| {
            j["nodes"][3] = json!({"name": "Sleeve", "mesh": 0});
        }),
        ("more than one mesh", |j| {
            j["nodes"][0]["name"] = json!("Sleeve");
            j["nodes"][0]["mesh"] = json!(0);
        }),
        ("placed by a matrix", |j| {
            j["nodes"][0]["matrix"] = json!([]);
        }),
        ("is scaled", |j| j["nodes"][0]["scale"] = json!([2, 2, 2])),
        ("is scaled", |j| j["nodes"][0]["scale"] = json!([1, 2, 1])),
        ("is scaled", |j| j["nodes"][0]["scale"] = json!([1, 1, 2])),
        ("more than one clip \"Bend\"", |j| {
            j["animations"][1]["name"] = json!("Bend");
        }),
        ("hangs on itself", |j| {
            j["nodes"][2]["children"] = json!([0]);
        }),
        ("hangs on two others", |j| {
            j["nodes"][3]["children"] = json!([1]);
        }),
        ("there is no node 7", |j| {
            j["nodes"][3]["children"] = json!([7]);
        }),
        ("another bone is called", |j| {
            j["nodes"][2]["name"] = json!("UPPER.L");
        }),
        ("not one for each bone", |j| {
            j["skins"][0]["joints"] = json!([1]);
        }),
        ("bake the clip", |j| {
            j["animations"][0]["samplers"][0]["interpolation"] = json!("CUBICSPLINE");
        }),
        ("cannot be moved here", |j| {
            j["animations"][0]["channels"][0]["target"]["path"] = json!("weights");
        }),
        ("which holds no bone", |j| {
            j["animations"][0]["channels"][0]["target"]["node"] = json!(3);
        }),
        ("is broken", |j| {
            // The same node turned twice.
            j["animations"][0]["channels"][1] = j["animations"][0]["channels"][0].clone();
        }),
        ("sparse", |j| j["accessors"][0]["sparse"] = json!({})),
        ("reaches out of the file", |j| {
            j["accessors"][0]["count"] = json!(7);
        }),
        ("more than 33554432 numbers", |j| {
            j["accessors"][0]["count"] = json!(1_u64 << 40);
        }),
    ];
    for (words, change) in cases {
        let mut file = arm_file();
        change(&mut file.json);
        let error = made(&arm_recipe(), &file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    }
}

/// Puts other numbers behind an attribute of the square.
fn with(attribute: &str, kind: &str, rows: &[impl AsRef<[f64]>]) -> File {
    let mut file = arm_file();
    let index = file.floats(kind, rows);
    file.json["meshes"][0]["primitives"][0]["attributes"][attribute] = json!(index);
    file
}

#[test]
fn numbers_out_of_place_are_refused() {
    let red: &[f64] = &[1.0, 0.0, 0.0, 1.0];
    let thin: &[f64] = &[1.0, 1.0, 1.0, 0.9];
    let light: &[f64] = &[0.5, 0.0, 0.0, 0.0];
    let below: &[f64] = &[1.2, -0.2, 0.0, 0.0];
    let refused = |file: &File, words: &str| {
        let error = made(&arm_recipe(), file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    refused(&with("COLOR_0", "VEC4", &[red; 6]), "must be grey");
    let blue: &[f64] = &[0.5, 0.5, 0.9, 1.0];
    refused(&with("COLOR_0", "VEC4", &[blue; 6]), "must be grey");
    refused(&with("COLOR_0", "VEC4", &[thin; 6]), "has alpha");
    refused(&with("WEIGHTS_0", "VEC4", &[light; 6]), "make 0.500");
    refused(&with("WEIGHTS_0", "VEC4", &[below; 6]), "make 1.000");
    refused(&with("NORMAL", "VEC3", &[&[0.0; 3]; 6]), "faces nowhere");
    refused(
        &with("NORMAL", "VEC3", &[&[1.0; 3]; 5]),
        "same number of everything",
    );
    refused(
        &with("POSITION", "VEC3", &[&[9.0; 3]; 6]),
        "too large for the file",
    );
    refused(
        &with("POSITION", "VEC3", &[&[f64::NAN; 3]; 6]),
        "without a value",
    );
    refused(&with("NORMAL", "VEC2", &[&[1.0; 2]; 6]), "type \"VEC2\"");
    let mut joints = arm_file();
    let index = joints.numbers("VEC4", 5_121, false, &[&[2.0, 0.0, 0.0, 0.0]; 6]);
    joints.json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(index);
    refused(&joints, "there is no bone 2");
    let mut corners = arm_file();
    let index = corners.numbers("SCALAR", 5_125, false, &[&[0.0], &[1.0], &[6.0]]);
    corners.json["meshes"][0]["primitives"][0]["indices"] = json!(index);
    refused(&corners, "there is no point 6");
    corners.json["accessors"][index]["count"] = json!(2);
    refused(&corners, "ends within a triangle");
    let mut times = arm_file();
    let index = times.floats("SCALAR", &[&[1.0], &[1.0]]);
    times.json["animations"][0]["samplers"][0]["input"] = json!(index);
    refused(&times, "out of order");
    let index = times.floats("SCALAR", &[&[0.0], &[61.0]]);
    times.json["animations"][0]["samplers"][0]["input"] = json!(index);
    refused(&times, "longer than a minute");
    let mut scaled = arm_file();
    let index = scaled.floats("VEC3", &[&[1.0, 1.1, 1.0]]);
    scaled.json["animations"][1]["samplers"][0]["output"] = json!(index);
    refused(&scaled, "scales a bone");

    // The recipe may say that alpha means nothing.
    let mut recipe = arm_recipe();
    recipe["ignore_alpha"] = json!(true);
    let thin = with("COLOR_0", "VEC4", &[thin; 6]);
    assert!(made(&recipe, &thin, None).is_ok());
    // Colours without alpha are fine, and so are weights that miss 1 a little.
    assert!(
        made(
            &arm_recipe(),
            &with("COLOR_0", "VEC3", &[&[0.5; 3]; 6]),
            None
        )
        .is_ok()
    );
    let close: &[f64] = &[0.5, 0.495, 0.0, 0.0];
    let arm = made(&arm_recipe(), &with("WEIGHTS_0", "VEC4", &[close; 6]), None).expect("close");
    assert_eq!(
        arm.weights(0).map(|held| held.shares),
        Some([129, 126, 0, 0])
    );

    let error = made(&still_recipe(), &arm_file(), None).expect_err("no such mesh");
    assert!(error.contains("no mesh \"Chest\""), "{error}");
    let mut recipe = still_recipe();
    recipe["levels"] = json!([["Sleeve"]]);
    let error = made(&recipe, &arm_file(), None).expect_err("on bones");
    assert!(error.contains("no still thing"), "{error}");
    let mut wide = still_recipe();
    wide["surfaces"][0]["repeat"] = json!(1);
    let mut file = still_file();
    let rows: [&[f64]; 6] = [
        &[0.0, 0.0],
        &[1.5, 0.0],
        &[0.0, 0.0],
        &[0.0, 0.0],
        &[0.0, 0.0],
        &[0.0, 0.0],
    ];
    let index = file.floats("VEC2", &rows);
    file.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(index);
    let error = made(&wide, &file, None).expect_err("wide");
    assert!(error.contains("a \"repeat\" of 2"), "{error}");
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes
        .as_object_mut()
        .expect("an object")
        .remove("TEXCOORD_0");
    let error = made(&wide, &file, None).expect_err("no places");
    assert!(error.contains("(TEXCOORD_0)"), "{error}");
}

#[test]
fn broken_glb_files_are_refused() {
    let whole = arm_file().bytes();
    assert!(Glb::parse(&whole).is_ok());
    for length in 0..whole.len() {
        assert!(Glb::parse(&whole[..length]).is_err());
    }
    let mut longer = whole.clone();
    longer.extend([0; 8]);
    assert!(Glb::parse(&longer).is_err());
    let length = u32::try_from(longer.len()).expect("a short file");
    longer[8..12].copy_from_slice(&length.to_le_bytes());
    let error = Glb::parse(&longer).err().expect("something behind the end");
    assert!(error.contains("unknown parts"), "{error}");
    let mut old = whole;
    old[4] = 1;
    assert!(Glb::parse(&old).is_err());
}

/// Changes numbers and words of a file and its recipe without a plan. What comes
/// out is a model or a message, never a panic.
#[test]
fn damaged_input_never_panics() {
    let mut state = 0x2545_f491_u32;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        usize::try_from(state).expect("32 bits") % below
    };
    let body = arm();
    let mut usable = 0;
    for round in 0..4_000 {
        let (recipe, mut file) = match round % 3 {
            0 => (still_recipe(), still_file()),
            1 => (arm_recipe(), arm_file()),
            _ => (piece_recipe(), arm_file()),
        };
        let mut texts = [
            recipe.to_string().into_bytes(),
            file.json.to_string().into_bytes(),
        ];
        for _ in 0..=random(3) {
            if random(3) == 0 {
                let place = random(file.binary.len());
                file.binary[place] = u8::try_from(random(256)).expect("a byte");
                continue;
            }
            let text = &mut texts[random(2)];
            let digits: Vec<_> = (0..text.len())
                .filter(|at| text[*at].is_ascii_digit())
                .collect();
            let place = digits[random(digits.len())];
            match random(4) {
                0 => text[place] = b'-',
                1 => text.splice(place..place, *b"99999").for_each(drop),
                _ => text[place] = b'0' + u8::try_from(random(10)).expect("a digit"),
            }
        }
        let [recipe, json] = texts;
        let Ok(json) = serde_json::from_slice(&json) else {
            continue;
        };
        file.json = json;
        let body = (round % 3 == 2).then_some(&body);
        usable += usize::from(make(&recipe, &file.bytes(), body).is_ok());
    }
    assert!(usable > 200, "{usable} damaged files could still be used");
}

/// Puts other keys behind the turn of the second bone.
fn with_turns(times: &[[f64; 1]], turns: &[[f64; 4]]) -> File {
    let mut file = arm_file();
    let input = file.floats("SCALAR", times);
    let output = file.floats("VEC4", turns);
    file.json["animations"][0]["samplers"][0] = json!({"input": input, "output": output});
    file
}

#[test]
fn keys_are_checked() {
    let still = [0.0, 0.0, 0.0, 1.0];
    let refused = |file: &File, words: &str| {
        let error = made(&arm_recipe(), file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    refused(&with_turns(&[], &[]), "out of order");
    refused(&with_turns(&[[0.0], [1.0]], &[still]), "out of order");
    refused(&with_turns(&[[-1.0], [1.0]], &[still; 2]), "out of order");
    refused(&with_turns(&[[0.0]], &[[0.0; 4]]), "a turn is nothing");
    // The length of a quaternion means nothing.
    let half = 0.5_f64.sqrt();
    let keys = |long: f64| {
        let turns = [[0.0, 0.0, 0.0, long], [0.0, 0.0, -half, -half]];
        let file = with_turns(&[[0.0], [1.0]], &turns);
        made(&arm_recipe(), &file, None).expect("the arm")
    };
    assert_eq!(keys(1.0).bytes(), keys(3.0).bytes());
}

#[test]
fn a_short_movement_that_stops_shows_its_end() {
    let half = 0.5_f64.sqrt();
    let mut file = with_turns(
        &[[0.0], [0.1]],
        &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half, half]],
    );
    // Only the turn, so that the clip is as short as that.
    let channels = file.json["animations"][0]["channels"].as_array_mut();
    channels.expect("a list").truncate(1);
    let arm = made(&arm_recipe(), &file, None).expect("the arm");
    let poses: Vec<_> = arm
        .movements()
        .iter()
        .map(|movement| movement.poses)
        .collect();
    assert_eq!(poses, [1, 2, 1]);
    // The model is turned round, and with it the axis of the bend.
    assert_eq!(
        arm.bone_pose(2, 1).map(|pose| pose.turn),
        Some([0, 0, -23_170, 23_170])
    );
}

#[test]
fn a_bone_stretched_at_rest_is_refused() {
    let mut file = arm_file();
    let mut wide = [0.0; 16];
    for (at, size) in [(0, 2.0), (5, 1.0), (10, 1.0), (15, 1.0)] {
        wide[at] = size;
    }
    let index = file.floats("MAT4", &[wide; 2]);
    file.json["skins"][0]["inverseBindMatrices"] = json!(index);
    let error = made(&arm_recipe(), &file, None).expect_err("a wide bone");
    assert!(error.contains("stretched at rest"), "{error}");
    let index = file.floats("MAT4", &vec![wide; 129]);
    file.json["skins"] = json!([{"joints": vec![1; 129], "inverseBindMatrices": index}]);
    let error = made(&arm_recipe(), &file, None).expect_err("a bone too many");
    assert!(error.contains("more than 128 bones"), "{error}");
}

#[test]
fn numbers_may_lie_between_others() {
    // Places and directions in turn, as some programs write them.
    let mut file = still_file();
    let mut rows = Vec::new();
    for place in [
        [0.0, 0.0],
        [1.0, 0.0],
        [1.0, 1.0],
        [0.0, 1.0],
        [0.0, 0.0],
        [1.0, 1.0],
    ] {
        rows.push([place[0], place[1], 0.0]);
        rows.push([0.0, 0.0, 1.0]);
    }
    let position = file.floats("VEC3", &rows);
    file.json["accessors"][position]["count"] = json!(6);
    file.json["bufferViews"][position]["byteStride"] = json!(24);
    let mut normal = file.json["accessors"][position].clone();
    normal["byteOffset"] = json!(12);
    let normal = file.push("accessors", normal);
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes["POSITION"] = json!(position);
    attributes["NORMAL"] = json!(normal);
    let chest = made(&still_recipe(), &file, None).expect("the chest");
    let usual = made(&still_recipe(), &still_file(), None).expect("the chest");
    assert_eq!(chest.bytes(), usual.bytes());

    let refused = |change: fn(&mut Value), words: &str| {
        let mut file = still_file();
        change(&mut file.json);
        let error = made(&still_recipe(), &file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    refused(
        |j| j["bufferViews"][0]["byteStride"] = json!(8),
        "too small",
    );
    refused(
        |j| j["bufferViews"][0]["buffer"] = json!(1),
        "only buffer 0",
    );
    refused(
        |j| j["buffers"][0]["byteLength"] = json!(1 << 20),
        "hold its buffer itself",
    );
}

#[test]
fn a_stepped_key_shows_from_its_time_on() {
    // Times such as 1/12 lie a little beside the true ones in a .glb.
    for (keys, rate) in [(12_u16, 12_u16), (24, 12), (10, 10), (30, 15), (60, 12)] {
        let mut file = arm_file();
        let share = |key: u16| f64::from(key) / f64::from(keys);
        let times: Vec<_> = (0..=keys).map(|key| [share(key)]).collect();
        let rise: Vec<_> = (0..=keys).map(|key| [0.0, share(key), 0.0]).collect();
        let input = file.floats("SCALAR", &times);
        let output = file.floats("VEC3", &rise);
        file.json["animations"][0]["samplers"][1] =
            json!({"input": input, "output": output, "interpolation": "STEP"});
        let mut recipe = arm_recipe();
        recipe["poses_per_second"] = json!(rate);
        let arm = made(&recipe, &file, None).expect("the arm");
        for pose in 0..rate {
            let shown = arm.bone_pose(usize::from(pose), 0).map(|pose| pose.shift);
            let wanted = (4_096.0 * share(pose * keys / rate)).round();
            let height = shown.map(|shift| f64::from(shift[1]));
            assert_eq!(height, Some(wanted), "{keys} keys, {rate} poses, {pose}");
        }
    }
}

#[test]
fn a_clip_begins_at_its_first_key() {
    let half = 0.5_f64.sqrt();
    let mut file = with_turns(
        &[[1.0], [2.0]],
        &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half, half]],
    );
    // The rise waits for its own first key.
    let input = file.floats("SCALAR", &[[1.5], [2.0]]);
    let output = file.floats("VEC3", &[[0.0, 0.25, 0.0], [0.0, 1.25, 0.0]]);
    file.json["animations"][0]["samplers"][1] = json!({"input": input, "output": output});
    let once = file.floats("SCALAR", &[[1.0]]);
    file.json["animations"][1]["samplers"][0]["input"] = json!(once);
    let arm = made(&arm_recipe(), &file, None).expect("the arm");
    let lengths: Vec<_> = arm
        .movements()
        .iter()
        .map(|m| (m.millis, m.poses))
        .collect();
    assert_eq!(lengths, [(1_000, 4), (1_000, 4), (250, 1)]);
    let heights: Vec<_> = (0..4)
        .filter_map(|pose| arm.bone_pose(pose, 0))
        .map(|pose| pose.shift[1])
        .collect();
    assert_eq!(heights, [1_024, 1_024, 1_024, 3_072]);
    assert_eq!(arm.bone_pose(0, 1).map(|pose| pose.turn[2]), Some(0));
    // A clip that moves nothing has no first key.
    file.json["animations"][1]["channels"] = json!([]);
    let arm = made(&arm_recipe(), &file, None).expect("the arm");
    assert_eq!(arm.movements()[2].poses, 1);
}

/// Row by row, worked out here in another way than in the converter.
type Matrix = [[f64; 4]; 4];

fn matrix(turn: [f64; 4], shift: [f64; 3]) -> Matrix {
    let [x, y, z, w] = long_one(turn);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
            shift[0],
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
            shift[1],
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
            shift[2],
        ],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn long_one(turn: [f64; 4]) -> [f64; 4] {
    let length = turn.iter().map(|part| part * part).sum::<f64>().sqrt();
    turn.map(|part| part / length)
}

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..4).map(|at| a[row][at] * b[at][column]).sum())
    })
}

fn inverse(m: &Matrix) -> Matrix {
    let mut back = [[0.0, 0.0, 0.0, 0.0]; 4];
    back[3][3] = 1.0;
    for row in 0..3 {
        for column in 0..3 {
            back[row][column] = m[column][row];
        }
        back[row][3] = -(0..3).map(|at| m[at][row] * m[at][3]).sum::<f64>();
    }
    back
}

fn applied(m: &Matrix, [x, y, z]: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|row| m[row][0] * x + m[row][1] * y + m[row][2] * z + m[row][3])
}

/// At an even speed from one turn to another, the short way.
fn part_way(from: [f64; 4], to: [f64; 4], share: f64) -> [f64; 4] {
    let (from, mut to) = (long_one(from), long_one(to));
    let mut along: f64 = from.iter().zip(to).map(|(a, b)| a * b).sum();
    if along < 0.0 {
        to = to.map(|part| -part);
        along = -along;
    }
    let angle = along.acos();
    let (a, b) = (((1.0 - share) * angle).sin(), (share * angle).sin());
    std::array::from_fn(|at| (a * from[at] + b * to[at]) / angle.sin())
}

/// Where a node is at rest, and where its two keys take it in one second.
type Way = [([f64; 4], [f64; 3]); 3];

/// A node above the skeleton, turned from z-up to y-up and moved, and three bones
/// in a row that rest turned by almost a half around x, y and z.
const CHAIN: [Way; 4] = [
    [
        ([-1.0, 0.0, 0.0, 1.0], [0.5, 0.25, -0.5]),
        ([-1.0, 0.0, 0.0, 1.0], [0.5, 0.25, -0.5]),
        ([-1.0, 0.2, 0.1, 1.0], [0.5, 1.25, 0.0]),
    ],
    [
        ([1.0, 0.2, 0.1, 0.15], [0.1, 0.2, 0.5]),
        ([1.0, 0.2, 0.1, 0.15], [0.1, 0.2, 0.5]),
        ([1.0, 0.5, -0.3, 0.6], [0.4, 0.2, 0.5]),
    ],
    [
        ([0.1, 0.1, 1.0, 0.1], [0.0, 0.7, 0.1]),
        ([0.3, 0.1, 1.0, 0.1], [0.0, 0.7, 0.3]),
        ([-0.3, 0.6, 1.0, 0.4], [0.2, 0.7, 0.1]),
    ],
    [
        ([1.0, 0.1, -0.1, 0.1], [0.2, 0.5, 0.0]),
        ([1.0, 0.1, 0.4, 0.1], [0.2, 0.5, 0.0]),
        ([0.2, 1.0, 0.4, -0.7], [0.2, 0.5, 0.2]),
    ],
];

const CHAIN_PLACES: [[f64; 3]; 4] = [
    [0.1, 0.2, 0.3],
    [1.0, -0.2, 0.4],
    [0.9, 0.3, 1.5],
    [-0.4, 0.6, 1.2],
];

/// Where all nodes of the chain are: at rest, or at a share of the clip.
fn chain_nodes(share: Option<f64>) -> Vec<Matrix> {
    let mut nodes: Vec<Matrix> = Vec::new();
    for [rest, from, to] in CHAIN {
        let own = share.map_or(matrix(rest.0, rest.1), |share| {
            let shift = |at: usize| from.1[at] * (1.0 - share) + to.1[at] * share;
            matrix(part_way(from.0, to.0, share), std::array::from_fn(shift))
        });
        nodes.push(nodes.last().map_or(own, |above| product(above, &own)));
    }
    nodes
}

/// The chain. The rest matrices count from the node above the skeleton, or from
/// the scene if `scene`.
fn chain_file(scene: bool) -> File {
    let mut file = arm_file();
    let [a, b, c, d] = CHAIN_PLACES;
    let position = file.floats("VEC3", &[a, b, c, d, a, c]);
    let normal = file.floats("VEC3", &[[0.0, 0.0, 1.0]; 6]);
    let joints = file.numbers("VEC4", 5_123, false, &[[0.0, 1.0, 2.0, 0.0]; 6]);
    let weights = file.numbers("VEC4", 5_121, true, &[[100.0, 100.0, 55.0, 0.0]; 6]);
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes["POSITION"] = json!(position);
    attributes["NORMAL"] = json!(normal);
    attributes["JOINTS_0"] = json!(joints);
    attributes["WEIGHTS_0"] = json!(weights);
    let rest = chain_nodes(None);
    let backs: Vec<Vec<f64>> = rest[1..]
        .iter()
        .map(|bone| {
            let above = if scene {
                inverse(bone)
            } else {
                product(&inverse(bone), &rest[0])
            };
            (0..16).map(|at| above[at % 4][at / 4]).collect()
        })
        .collect();
    let matrices = file.floats("MAT4", &backs);
    file.json["skins"] = json!([{"joints": [1, 2, 3], "inverseBindMatrices": matrices}]);
    file.json["nodes"] = json!([{"name": "Sleeve", "mesh": 0, "skin": 0}]);
    let times = file.floats("SCALAR", &[[0.0], [1.0]]);
    let mut nodes = Vec::new();
    let (mut samplers, mut channels) = (Vec::new(), Vec::new());
    for (index, [rest, from, to]) in CHAIN.into_iter().enumerate() {
        nodes.push(
            json!({"name": format!("Bone {index}"), "rotation": long_one(rest.0),
            "translation": rest.1, "children": if index < 3 { vec![index + 1] } else { vec![] }}),
        );
        let turns = file.floats("VEC4", &[from.0, to.0]);
        let shifts = file.floats("VEC3", &[from.1, to.1]);
        for (path, output) in [("rotation", turns), ("translation", shifts)] {
            channels.push(json!({"sampler": samplers.len(),
                "target": {"node": index, "path": path}}));
            samplers.push(json!({"input": times, "output": output}));
        }
    }
    nodes.push(json!({"name": "Sleeve", "mesh": 0, "skin": 0}));
    file.json["nodes"] = json!(nodes);
    file.json["animations"] = json!([{"name": "Bend", "samplers": samplers, "channels": channels}]);
    file
}

#[test]
fn a_turned_skeleton_moves_as_in_the_glb() {
    #[allow(clippy::cast_possible_truncation)] // Compared roughly.
    let near = |place: [f32; 3], wanted: [f64; 3], what: &str| {
        let close = |(a, b): (&f32, &f64)| (a - *b as f32).abs() < 0.001;
        let all = place.iter().zip(&wanted).all(close);
        assert!(all, "{what}: {place:?} and not {wanted:?}");
    };
    let mut recipe = arm_recipe();
    recipe["looks"] = json!("-z");
    recipe["movements"] = json!([{"name": "bend", "clip": "Bend"}]);
    let hand = [0.3, 1.0, -0.4];
    recipe["named_points"] = json!([{"name": "hand", "bone": "Bone 3", "place": hand}]);
    let rest = chain_nodes(None);
    let bodies = [false, true].map(|scene| {
        recipe["rest_from"] = json!(if scene { "scene" } else { "Bone 0" });
        let model = made(&recipe, &chain_file(scene), None).expect("the chain");
        for (number, bone) in model.bones().iter().enumerate() {
            let place = bone.place.map(|part| f32::from(part) / 4_096.0);
            near(
                place,
                applied(&rest[number + 1], [0.0; 3]),
                "a bone at rest",
            );
        }
        // At rest a model is as the .glb shows it without a clip.
        for (index, place) in CHAIN_PLACES.into_iter().enumerate() {
            let point = model.point(index).expect("a point");
            let stands = if scene {
                place
            } else {
                applied(&rest[0], place)
            };
            near(
                point.place.map(|part| f32::from(part) / 4_096.0),
                stands,
                "a point at rest",
            );
            let up = if scene { [0, 0, 127] } else { [0, 127, 0] };
            assert_eq!(point.facing, up);
        }
        for pose in 0..4_u8 {
            let nodes = chain_nodes(Some(f64::from(pose) / 4.0));
            let matrices = model.matrices(usize::from(pose)).expect("a pose");
            let moves: Vec<_> = (1..4)
                .map(|bone| product(&nodes[bone], &inverse(&rest[bone])))
                .collect();
            let seen = model.named_place(&matrices, "hand").expect("the hand");
            near(seen, applied(&moves[2], hand), "the hand");
            for (index, place) in CHAIN_PLACES.into_iter().enumerate() {
                let stands = if scene {
                    place
                } else {
                    applied(&rest[0], place)
                };
                let mut wanted = [0.0; 3];
                for (bone, share) in moves.iter().zip([100.0, 100.0, 55.0]) {
                    for (sum, part) in wanted.iter_mut().zip(applied(bone, stands)) {
                        *sum += part * share / 255.0;
                    }
                }
                let seen = model.place(&matrices, index).expect("a point");
                near(seen, wanted, "a point in a pose");
            }
        }
        model
    });
    // So a piece of one fits a body of the other.
    let mut piece = piece_recipe();
    piece["looks"] = json!("-z");
    piece["named_points"] = json!([]);
    for (scene, body) in [true, false].into_iter().zip(&bodies) {
        piece["rest_from"] = json!(if scene { "scene" } else { "Bone 0" });
        made(&piece, &chain_file(scene), Some(body)).expect("a piece");
    }
}

#[test]
fn the_work_for_a_file_has_an_end() {
    // One shape, listed again and again.
    let mut file = still_file();
    let corners = [[0.0], [1.0], [2.0]].repeat(20_000);
    let indices = file.numbers("SCALAR", 5_121, false, &corners);
    let primitives = &mut file.json["meshes"][0]["primitives"];
    primitives[0]["indices"] = json!(indices);
    *primitives = json!(vec![primitives[0].clone(); 7]);
    let error = made(&still_recipe(), &file, None).expect_err("140,000 triangles");
    assert!(error.contains("more than 131072 triangles"), "{error}");
    // All that is read counts together.
    let glb = Glb::parse(&file.bytes()).expect("a .glb");
    let read = || glb.accessor::<1>(indices, &["SCALAR"], &[BYTE]);
    let times = (0..1_000).take_while(|_| read().is_ok()).count();
    assert_eq!(times, MAXIMUM_NUMBERS / 60_000);
    let error = read().expect_err("too many");
    assert!(error.contains("more than 33554432 numbers"), "{error}");

    let mut file = still_file();
    let many = 65_535_u32;
    let places: Vec<_> = (0..=many)
        .map(|at| {
            [
                f64::from(at % 256) / 256.0,
                f64::from(at / 256) / 256.0,
                0.0,
            ]
        })
        .collect();
    let normals = vec![[0.0, 0.0, 1.0]; places.len()];
    let corners: Vec<_> = (0..many).map(|at| [f64::from(at)]).collect();
    let (position, normal) = (file.floats("VEC3", &places), file.floats("VEC3", &normals));
    let indices = file.numbers("SCALAR", 5_125, false, &corners);
    let primitive = &mut file.json["meshes"][0]["primitives"][0];
    primitive["attributes"] = json!({"POSITION": position, "NORMAL": normal});
    primitive["indices"] = json!(indices);
    let mut recipe = still_recipe();
    recipe["surfaces"] = json!([{"material": "Oak"}]);
    // 65,535 points are the most, and all of them are used.
    made(&recipe, &file, None).expect("as many points as there can be");
    let one_more: Vec<_> = (0..many + 3).map(|at| [f64::from(at.min(many))]).collect();
    let indices = file.numbers("SCALAR", 5_125, false, &one_more);
    file.json["meshes"][0]["primitives"][0]["indices"] = json!(indices);
    let error = made(&recipe, &file, None).expect_err("a point more");
    assert!(error.contains("more than 65535 points"), "{error}");
}

#[test]
fn small_numbers_are_shares() {
    // -128 is -1, as -127 is.
    let mut file = still_file();
    let normal = file.numbers("VEC3", 5_120, true, &[[-128.0, 64.0, 0.0]; 6]);
    let color = file.numbers(
        "VEC4",
        5_123,
        true,
        &[[51_529.0, 51_529.0, 51_529.0, 65_535.0]; 6],
    );
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes["NORMAL"] = json!(normal);
    attributes["COLOR_0"] = json!(color);
    file.json["nodes"][1]["rotation"] = json!([0, 0, 0, 1]);
    let chest = made(&still_recipe(), &file, None).expect("the chest");
    let point = chest.point(0).expect("a point");
    assert_eq!((point.facing, point.shade), ([-113, 57, 0], 201));
}

#[test]
fn a_mesh_lies_on_so_many_copies_of_its_picture() {
    let make_with = |low: f64, high: f64| {
        let mut file = still_file();
        let rows = [
            [low; 2], [high; 2], [high; 2], [low; 2], [low; 2], [high; 2],
        ];
        let texture = file.floats("VEC2", &rows);
        file.json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"] = json!(texture);
        let mut recipe = still_recipe();
        recipe["surfaces"][0]["repeat"] = json!(1);
        made(&recipe, &file, None)
    };
    // Rounding is allowed at every edge.
    for (low, high) in [(-0.000_01, 1.0), (0.999_999_9, 2.0), (-1.000_01, 0.0)] {
        let chest = make_with(low, high).expect("one picture");
        let places = [0, 1].map(|at| chest.point(at).map(|point| point.texture[0]));
        assert_eq!(places, [Some(0), Some(65_535)], "{low} to {high}");
    }
    // One that lies on the last edge of its picture does not jump to the first.
    let edge = make_with(1.0, 1.0).expect("one edge");
    assert_eq!(edge.point(0).map(|point| point.texture), Some([65_535; 2]));
    for (low, high, needed) in [(0.6, 1.5, 2), (-0.5, 0.4, 2), (0.0, 2.5, 3)] {
        let error = make_with(low, high).expect_err("an edge");
        let words = format!("a \"repeat\" of {needed}");
        assert!(error.contains(&words), "{low} to {high}: {error}");
    }
}

#[test]
fn a_stretched_still_thing_is_refused() {
    for scale in [[2, 1, 2], [2, 2, 1], [-1, -1, -1]] {
        let mut file = still_file();
        file.json["nodes"][0]["scale"] = json!(scale);
        let error = made(&still_recipe(), &file, None).expect_err("stretched");
        assert!(error.contains("stretched or mirrored"), "{error}");
    }
}

#[test]
fn a_bone_hangs_on_so_many_nodes() {
    // The arm has two bones and one node above them.
    for (above, fits) in [(1_021, true), (1_022, false)] {
        let mut file = arm_file();
        let nodes = file.json["nodes"].as_array_mut().expect("a list");
        let first = nodes.len();
        for number in 0..above {
            let next = if number + 1 < above {
                first + number + 1
            } else {
                0
            };
            nodes.push(json!({"children": [next]}));
        }
        let result = made(&arm_recipe(), &file, None);
        assert_eq!(result.is_ok(), fits, "{above} nodes");
        if let Err(error) = result {
            assert!(error.contains("more than 1024 nodes"), "{error}");
        }
    }
}

#[test]
fn a_node_above_a_little_off_changes_nothing() {
    // Scales and turns that are only rounding are neither refused nor applied.
    let mut file = arm_file();
    file.json["nodes"][0]["scale"] = json!([0.999_93, 1.000_07, 1.0]);
    let above = file.push(
        "nodes",
        json!({"children": [0], "rotation": [0, 0, 0.000_4, 1], "scale": [1.000_07, 0.999_93, 1]}),
    );
    let arm = made(&arm_recipe(), &file, None).expect("the arm");
    file.json["nodes"][above]["rotation"] = json!([0, 0, 0, 1]);
    let still = made(&arm_recipe(), &file, None).expect("the arm");
    let places = |model: &Model| model.bones().to_vec();
    assert_eq!(places(&arm), places(&still));
    assert_eq!(arm.point(0), still.point(0));
}

#[test]
fn a_minute_may_begin_later() {
    // In 32 bits the end is a little more than a minute after the start.
    let start = 1.0 / 24.0;
    let half = 0.5_f64.sqrt();
    let turns = [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, half, half]];
    let mut file = with_turns(&[[start], [60.0 + start]], &turns);
    let channels = file.json["animations"][0]["channels"].as_array_mut();
    channels.expect("a list").truncate(1);
    for stops in [false, true] {
        let mut recipe = arm_recipe();
        recipe["movements"] =
            json!([{"name": "bend", "clip": "Bend", "stops": stops, "stride": 2}]);
        let arm = made(&recipe, &file, None).expect("the arm");
        let movement = &arm.movements()[0];
        assert_eq!((movement.millis, movement.stride), (60_000, 512));
        let last = usize::from(movement.poses) - 1;
        let bend = |pose| arm.bone_pose(pose, 1).map(|pose| pose.turn[2].abs());
        assert_eq!(bend(0), Some(0));
        assert_eq!(bend(last) == Some(23_170), stops);
    }
}

/// A turn and a move.
type Stand = ([f64; 4], [f64; 3]);

/// A node "Rig" and three bones in a row, "Bone 1" to "Bone 3", as they rest.
const REST: [Stand; 4] = [
    ([-1.0, 0.0, 0.0, 1.0], [0.5, 0.25, -0.5]),
    ([0.0, 0.0, 0.3, 1.0], [0.1, 0.5, 0.0]),
    ([0.2, 0.0, 0.0, 1.0], [0.0, 0.7, 0.1]),
    ([0.0, 0.4, 0.0, 1.0], [0.2, 0.5, 0.0]),
];

fn stands(nodes: [Stand; 4]) -> Vec<Matrix> {
    let mut all: Vec<Matrix> = Vec::new();
    for (turn, shift) in nodes {
        let own = matrix(turn, shift);
        all.push(all.last().map_or(own, |above| product(above, &own)));
    }
    all
}

/// The Rig, saved as `saved`. The skin lists some of the nodes, and its matrices
/// count from a node or from the scene.
fn rig_file(rest: [Stand; 4], saved: [Stand; 4], bones: &[usize], from: Option<usize>) -> File {
    let from = from.map(|from| stands(rest)[from]);
    rig_file_from(rest, saved, bones, from)
}

/// The Rig with matrices that count from any place.
fn rig_file_from(
    rest: [Stand; 4],
    saved: [Stand; 4],
    bones: &[usize],
    from: Option<Matrix>,
) -> File {
    let mut file = arm_file();
    let joints = file.numbers("VEC4", 5_121, false, &[[0.0; 4]; 6]);
    let weights = file.numbers("VEC4", 5_121, true, &[[255.0, 0.0, 0.0, 0.0]; 6]);
    let attributes = &mut file.json["meshes"][0]["primitives"][0]["attributes"];
    attributes["JOINTS_0"] = json!(joints);
    attributes["WEIGHTS_0"] = json!(weights);
    let world = stands(rest);
    let backs: Vec<Vec<f64>> = bones
        .iter()
        .map(|bone| {
            let back = inverse(&world[*bone]);
            let back = from.map_or(back, |from| product(&back, &from));
            (0..16).map(|at| back[at % 4][at / 4]).collect()
        })
        .collect();
    let matrices = file.floats("MAT4", &backs);
    file.json["skins"] = json!([{"joints": bones, "inverseBindMatrices": matrices}]);
    let node = |(index, (turn, shift)): (usize, Stand)| {
        let name = ["Rig", "Bone 1", "Bone 2", "Bone 3"][index];
        let children = if index < 3 { vec![index + 1] } else { vec![] };
        json!({"name": name, "rotation": long_one(turn), "translation": shift, "children": children})
    };
    let mut nodes: Vec<_> = saved.into_iter().enumerate().map(node).collect();
    nodes.push(json!({"name": "Sleeve", "mesh": 0, "skin": 0}));
    file.json["nodes"] = json!(nodes);
    file.json["animations"][0]["channels"] =
        json!([{"sampler": 0, "target": {"node": 3, "path": "rotation"}}]);
    file
}

fn rig_recipe(kind: &str, rest_from: Option<&str>) -> Value {
    let mut recipe = if kind == "body" {
        arm_recipe()
    } else {
        piece_recipe()
    };
    recipe["looks"] = json!("-z");
    recipe["named_points"] = json!([]);
    if kind == "body" {
        recipe["movements"] = json!([{"name": "bend", "clip": "Bend"}]);
    }
    if let Some(from) = rest_from {
        recipe["rest_from"] = json!(from);
    }
    recipe
}

/// Whether the bones of a body rest where they do in `REST`-like nodes.
fn rests(body: &Model, rest: [Stand; 4], bones: &[usize]) -> bool {
    let world = stands(rest);
    body.bones().len() == bones.len()
        && body.bones().iter().zip(bones).all(|(bone, node)| {
            let wanted = applied(&world[*node], [0.0; 3]);
            let near = |(a, b): (&i16, f64)| (f64::from(*a) / 4_096.0 - b).abs() < 0.001;
            bone.place.iter().zip(wanted).all(near)
        })
}

/// `REST` with one bone turned and moved, as a file saved in a pose has it.
fn posed(rest: [Stand; 4], bone: usize) -> [Stand; 4] {
    let mut saved = rest;
    saved[bone] = ([0.5, 0.1, -0.4, 1.0], [0.3, 0.4, 0.2]);
    saved
}

const NAMED: &str = "write \"rest_from\": \"Rig\" in the recipe";
const ASKED: &str = "write \"rest_from\" in the recipe: \"scene\", which";

#[test]
fn the_rest_of_a_skeleton_is_not_guessed() {
    let still = [0.0, 0.0, 0.0, 1.0];
    let refused = |file: &File, words: &str| {
        let error = made(&rig_recipe("body", None), file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    // A node above that turns, one that moves, and one that does both.
    for rig in [(REST[0].0, [0.0; 3]), (still, REST[0].1), REST[0]] {
        let mut rest = REST;
        rest[0] = rig;
        // In any order, and also if the skin leaves out bones above or between. Each bone
        // hangs on the one before, so in the file they are in the order of their numbers.
        for bones in [
            &[1, 2, 3][..],
            &[3, 1, 2],
            &[2, 3, 1],
            &[3],
            &[2, 3],
            &[1, 3],
        ] {
            let mut sorted = bones.to_vec();
            sorted.sort_unstable();
            let from_rig = rig_file(rest, rest, bones, Some(0));
            refused(&from_rig, NAMED);
            let body = made(&rig_recipe("body", Some("Rig")), &from_rig, None).expect("named");
            assert!(rests(&body, rest, &sorted), "{bones:?} from the Rig");
            let from_scene = rig_file(rest, rest, bones, None);
            for word in [None, Some("scene")] {
                let body = made(&rig_recipe("body", word), &from_scene, None).expect("a scene");
                assert!(rests(&body, rest, &sorted), "{bones:?} from the scene");
            }
            // One bone alone that does not agree, whichever it is.
            for bone in bones.iter().copied().filter(|_| bones.len() > 1) {
                for from in [Some(0), None] {
                    let file = rig_file(rest, posed(rest, bone), bones, from);
                    refused(&file, ASKED);
                    let word = from.map_or("scene", |_| "Rig");
                    let body = made(&rig_recipe("body", Some(word)), &file, None).expect(word);
                    assert!(rests(&body, rest, &sorted), "{bones:?}, {bone} posed");
                }
            }
        }
    }
}

#[test]
fn a_node_above_that_does_nothing_leaves_the_scene() {
    // The usual file: whatever pose it is saved in, nothing has to be asked.
    let mut rest = REST;
    rest[0] = ([0.0, 0.0, 0.0, 1.0], [0.0; 3]);
    for bone in 1..4 {
        let file = rig_file(rest, posed(rest, bone), &[1, 2, 3], None);
        let body = made(&rig_recipe("body", None), &file, None);
        // Only if the uppermost bone takes all others along it may be no pose.
        if bone == 1 {
            assert!(body.expect_err("all alike").contains(ASKED));
            let body = made(&rig_recipe("body", Some("scene")), &file, None).expect("told");
            assert!(rests(&body, rest, &[1, 2, 3]));
        } else {
            assert!(rests(&body.expect("the usual file"), rest, &[1, 2, 3]));
        }
    }
    // Two nodes that undo each other do something to what counts from the first.
    let quarter = 0.5_f64.sqrt();
    rest[0].0 = [quarter, 0.0, 0.0, quarter];
    rest[1] = ([-quarter, 0.0, 0.0, quarter], [0.0; 3]);
    let file = rig_file(rest, rest, &[2, 3], Some(0));
    let error = made(&rig_recipe("body", None), &file, None).expect_err("undone");
    assert!(error.contains(NAMED), "{error}");
}

#[test]
fn the_rest_can_count_from_a_bone_or_a_mesh() {
    let refused = |file: &File, words: &str| {
        let error = made(&rig_recipe("body", None), file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    let bones: &[usize] = &[1, 2, 3];
    let mut rest = REST;
    rest[0] = ([0.0, 0.0, 0.0, 1.0], [0.0; 3]);
    // The uppermost bone.
    let file = rig_file(rest, rest, bones, Some(1));
    refused(&file, "write \"rest_from\": \"Bone 1\" in the recipe");
    let body = made(&rig_recipe("body", Some("Bone 1")), &file, None).expect("a bone");
    assert!(rests(&body, rest, bones));
    // The mesh, which stands beside the bones.
    let (turn, shift) = REST[0];
    let from = Some(matrix(turn, shift));
    let named = "write \"rest_from\": \"Sleeve\" in the recipe";
    for (saved, words) in [(rest, named), (posed(rest, 2), ASKED)] {
        let mut file = rig_file_from(rest, saved, bones, from);
        file.json["nodes"][4]["rotation"] = json!(long_one(turn));
        file.json["nodes"][4]["translation"] = json!(shift);
        refused(&file, words);
        let body = made(&rig_recipe("body", Some("Sleeve")), &file, None).expect("a mesh");
        assert!(rests(&body, rest, bones));
        // A place with a scale is none for the matrices, which have none.
        file.json["nodes"][4]["scale"] = json!([2, 2, 2]);
        let error = made(&rig_recipe("body", Some("Sleeve")), &file, None).expect_err("scaled");
        assert!(error.contains("node \"Sleeve\" is scaled, or"), "{error}");
    }
}

#[test]
fn the_named_node_counts_with_all_it_hangs_on() {
    // An axis node, then the armature, both turned and moved.
    let bones = [2, 3];
    for (from, name) in [(0, "Rig"), (1, "Bone 1")] {
        let file = rig_file(REST, REST, &bones, Some(from));
        let error = made(&rig_recipe("body", None), &file, None).expect_err(name);
        let named = format!("write \"rest_from\": \"{name}\" in the recipe");
        assert!(error.contains(&named), "{error}");
        let body = made(&rig_recipe("body", Some(name)), &file, None).expect(name);
        assert!(rests(&body, REST, &bones), "from {name}");
    }
}

#[test]
fn every_node_above_counts_by_its_size() {
    let still = [0.0, 0.0, 0.0, 1.0];
    let refused = |recipe: &Value, file: &File, words: &str| {
        let error = made(recipe, file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    let recipe = rig_recipe("body", None);
    // The uppermost node does nothing, but the next one does.
    let mut rest = REST;
    rest[0] = (still, [0.0; 3]);
    let named = "write \"rest_from\": \"Bone 1\" in the recipe";
    refused(&recipe, &rig_file(rest, rest, &[2, 3], Some(1)), named);
    let file = rig_file(rest, posed(rest, 3), &[2, 3], Some(1));
    refused(&recipe, &file, ASKED);
    // About a degree is more than rounding.
    rest[0] = ([0.0, 0.0, 0.01, 1.0], [0.0; 3]);
    refused(&recipe, &rig_file(rest, rest, &[1, 2, 3], Some(0)), NAMED);
    // A move counts along each axis.
    for axis in 0..3 {
        rest[0] = (still, [0.0; 3]);
        rest[0].1[axis] = 0.05;
        refused(&recipe, &rig_file(rest, rest, &[1, 2, 3], Some(0)), NAMED);
    }
    // It counts in tile sides, not in units of the .glb.
    rest[0] = (still, [0.05, 0.0, 0.0]);
    let file = rig_file(rest, rest, &[1, 2, 3], Some(0));
    refused(&recipe, &file, NAMED);
    let mut small = recipe;
    small["scale"] = json!(0.01);
    made(&small, &file, None).expect("a two-thousandth of a tile side");
}

#[test]
fn a_piece_fits_whatever_pose_it_was_saved_in() {
    let all: &[usize] = &[1, 2, 3];
    for (from, word) in [(Some(0), "Rig"), (None, "scene")] {
        let body_at = |saved| {
            let file = rig_file(REST, saved, all, from);
            made(&rig_recipe("body", Some(word)), &file, None).expect("a body")
        };
        let bodies = [body_at(REST), body_at(posed(REST, 1))];
        assert_eq!(bodies[0].bones(), bodies[1].bones());
        for bones in [all, &[3], &[2, 3]] {
            for (saved, clear) in [(REST, from.is_none()), (posed(REST, 1), false)] {
                let hat = rig_file(REST, saved, bones, from);
                for body in &bodies {
                    let piece = made(&rig_recipe("piece", Some(word)), &hat, Some(body));
                    piece.expect("a hat").fits(body).expect("fits");
                }
                let unsaid = made(&rig_recipe("piece", None), &hat, Some(&bodies[0]));
                assert_eq!(unsaid.is_ok(), clear, "{bones:?} from {word}: {unsaid:?}");
                // The wrong word is found out by the places.
                let other = if from.is_none() { "Rig" } else { "scene" };
                let wrong = made(&rig_recipe("piece", Some(other)), &hat, Some(&bodies[0]));
                let error = wrong.expect_err("another place");
                assert!(
                    error.contains("than in the body; see \"rest_from\""),
                    "{error}"
                );
            }
        }
    }
}

#[test]
fn rest_from_names_one_node() {
    let file = rig_file(REST, REST, &[1, 2, 3], Some(0));
    let refused = |file: &File, from: Value, words: &str| {
        let mut recipe = rig_recipe("body", None);
        recipe["rest_from"] = from;
        let error = made(&recipe, file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    refused(&file, json!("rig"), "node \"rig\" is not in the .glb");
    refused(&file, json!(""), "\"rest_from\" must be a text");
    let mut twice = file.clone();
    twice.json["nodes"][4]["name"] = json!("Rig");
    twice.json["nodes"][4]["mesh"] = Value::Null;
    twice.push("nodes", json!({"name": "Sleeve", "mesh": 0, "skin": 0}));
    refused(&twice, json!("Rig"), "is there more than once");
    let mut thrice = twice.clone();
    thrice.push("nodes", json!({"name": "Rig"}));
    refused(&thrice, json!("Rig"), "is there more than once");
    // What cannot be written is no advice.
    let unclear = |file: &File| {
        let error = made(&rig_recipe("body", None), file, None).expect_err("unclear");
        assert!(error.contains(ASKED), "{error}");
    };
    unclear(&twice);
    for name in [json!("scene"), json!(""), Value::Null] {
        let mut file = file.clone();
        file.json["nodes"][0]["name"] = name;
        unclear(&file);
    }
    // The advice can be copied into the recipe as it is.
    let name = "a \"b\" \\ c\nd";
    let mut odd = file;
    odd.json["nodes"][0]["name"] = json!(name);
    let written = format!("write \"rest_from\": {} in the recipe", json!(name));
    let error = made(&rig_recipe("body", None), &odd, None).expect_err("odd");
    assert!(error.contains(&written), "{error}");
    made(&rig_recipe("body", Some(name)), &odd, None).expect("an odd name");

    let mut recipe = still_recipe();
    recipe["rest_from"] = json!("scene");
    let error = made(&recipe, &still_file(), None).expect_err("a still thing");
    assert!(error.contains("rest_from"), "{error}");
}

#[test]
fn a_mesh_is_found_beside_another_node_of_its_name() {
    let mut file = still_file();
    file.push("nodes", json!({"name": "Chest"}));
    made(&still_recipe(), &file, None).expect("one mesh");
}

#[test]
fn many_names_are_found_at_once() {
    // Each name of a level is looked up, not searched for.
    let mut file = still_file();
    let first = file.json["nodes"].as_array().map_or(0, Vec::len);
    let mut names = vec!["Chest".to_owned()];
    for number in 0..40_000 {
        names.push(format!("Chest {number}"));
        file.push("nodes", json!({"name": names[number + 1], "mesh": 0}));
    }
    assert_eq!(
        file.json["nodes"].as_array().map(Vec::len),
        Some(first + 40_000)
    );
    let mut recipe = still_recipe();
    recipe["levels"] = json!([names]);
    let start = std::time::Instant::now();
    made(&recipe, &file, None).expect("many");
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// The order of the two bones in the skin, the second one first.
fn turned_round(mut file: File) -> File {
    file.json["skins"][0]["joints"] = json!([2, 1]);
    let matrices = file.json["skins"][0]["inverseBindMatrices"].as_u64();
    let matrices = usize::try_from(matrices.expect("a number")).expect("small");
    let start = file.json["bufferViews"][matrices]["byteOffset"].as_u64();
    let start = usize::try_from(start.expect("a number")).expect("small");
    let (first, second) = file.binary[start..start + 128].split_at_mut(64);
    first.swap_with_slice(second);
    let points = file.json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"].as_u64();
    let points = usize::try_from(points.expect("a number")).expect("small");
    let start = file.json["bufferViews"][points]["byteOffset"].as_u64();
    let start = usize::try_from(start.expect("a number")).expect("small");
    for bone in &mut file.binary[start..start + 24] {
        *bone = 1 - *bone;
    }
    file
}

#[test]
fn a_body_says_what_hangs_on_what() {
    let plain = arm();
    let parents = |arm: &Model| {
        arm.bones()
            .iter()
            .map(|bone| bone.parent)
            .collect::<Vec<_>>()
    };
    assert_eq!(parents(&plain), [None, Some(0)]);
    assert_eq!((plain.least_bones(), plain.bytes()[31]), (2, 0));
    // A node between two bones is no bone.
    let mut between = arm_file();
    between.json["nodes"][1]["children"] = json!([4]);
    between.push("nodes", json!({"name": "Between", "children": [2]}));
    let between = made(&arm_recipe(), &between, None).expect("a node between");
    assert_eq!(between.bytes(), plain.bytes());
    // Wherever the .glb has a bone, it comes after what it hangs on.
    let turned = made(&arm_recipe(), &turned_round(arm_file()), None).expect("turned round");
    let names: Vec<_> = turned.bones().iter().map(|bone| &bone.name).collect();
    assert_eq!(names, ["upper.l", "lower_l"]);
    assert_eq!(parents(&turned), [None, Some(0)]);
    assert_eq!(turned.pose_block(), plain.pose_block());
    assert_eq!(turned.skeleton(), plain.skeleton());
    assert_eq!(turned.weights(1), plain.weights(1));

    let mut recipe = arm_recipe();
    recipe["fine"] = json!(["Lower L"]);
    recipe["upper_body"] = json!("Upper.L");
    recipe["later_bones"] = json!(["Lower L"]);
    let marked = made(&recipe, &arm_file(), None).expect("marked bones");
    let [upper, lower] = marked.bones() else {
        panic!("two bones");
    };
    assert_eq!(
        [upper.fine, upper.upper_body, upper.cloth],
        [false, true, false]
    );
    assert_eq!(
        [lower.fine, lower.upper_body, lower.cloth],
        [true, true, false]
    );
    assert_eq!((marked.least_bones(), marked.bytes()[31]), (1, 1));
    assert_eq!(marked.skeleton(), plain.skeleton());
    recipe = arm_recipe();
    recipe["upper_body"] = json!("Lower L");
    recipe["cloth"] = json!(["Lower L"]);
    let waist = made(&recipe, &arm_file(), None).expect("a waist");
    let flags = |at: usize| (waist.bones()[at].upper_body, waist.bones()[at].cloth);
    assert_eq!([flags(0), flags(1)], [(false, false), (true, true)]);

    for (key, value, words) in [
        (
            "fine",
            json!(["Nose"]),
            "\"fine\": there is no bone \"nose\"",
        ),
        ("cloth", json!(["Nose"]), "\"cloth\": there is no bone"),
        ("cloth", json!("Lower L"), "must be a list"),
        (
            "upper_body",
            json!("Nose"),
            "\"upper_body\": there is no bone",
        ),
        (
            "later_bones",
            json!(["Nose"]),
            "\"later_bones\": there is no bone",
        ),
        (
            "later_bones",
            json!(["Upper.L"]),
            "another bone hangs on one of them",
        ),
        (
            "later_bones",
            json!(["Lower L", "Lower L"]),
            "is there twice",
        ),
        (
            "later_bones",
            json!(["Lower L", "Upper.L"]),
            "comes before the bone",
        ),
        (
            "later_bones",
            json!(["Upper.L", "Lower L"]),
            "no bone is left",
        ),
    ] {
        let mut recipe = arm_recipe();
        recipe[key] = value;
        let error = made(&recipe, &arm_file(), None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
        let mut recipe = piece_recipe();
        recipe[key] = json!([]);
        let error = made(&recipe, &arm_file(), Some(&plain)).expect_err("a piece");
        assert!(error.contains("unknown key"), "{error}");
    }
}

#[test]
fn a_glove_fits_a_body_whose_new_bone_came_later() {
    // Without the lower bone, then with it as a later one, and with it as any other.
    let mut old = arm_file();
    old.json["skins"][0]["joints"] = json!([1]);
    let matrices = old.json["skins"][0]["inverseBindMatrices"].as_u64();
    let matrices = usize::try_from(matrices.expect("a number")).expect("small");
    old.json["accessors"][matrices]["count"] = json!(1);
    let index = old.numbers("VEC4", 5_121, false, &[&[0.0; 4]; 6]);
    old.json["meshes"][0]["primitives"][0]["attributes"]["JOINTS_0"] = json!(index);
    for clip in 0..2 {
        old.json["animations"][clip]["channels"] =
            json!([old.json["animations"][clip]["channels"][1 - clip]]);
    }
    let mut recipe = arm_recipe();
    recipe["named_points"] = json!([]);
    let body = made(&recipe, &old, None).expect("one bone");
    let mut glove = piece_recipe();
    glove["named_points"] = json!([]);
    let glove = made(&glove, &old, Some(&body)).expect("a glove");
    assert_eq!(glove.fits(&body), Ok(()));
    assert!(glove.fits(&arm()).is_err());
    let mut recipe = arm_recipe();
    recipe["later_bones"] = json!(["Lower L"]);
    let new = made(&recipe, &arm_file(), None).expect("one more");
    assert_eq!(glove.fits(&new), Ok(()));
}

#[test]
fn a_named_point_can_be_an_empty_node() {
    let half = 0.5_f64.sqrt();
    let mut file = arm_file();
    file.json["nodes"][2]["children"] = json!([4]);
    file.push(
        "nodes",
        json!({"name": "Holder", "translation": [0, 1, 0], "children": [5]}),
    );
    file.push(
        "nodes",
        json!({"name": "Grip", "translation": [0, 0, 0.5], "rotation": [half, 0, 0, half]}),
    );
    let mut recipe = arm_recipe();
    recipe["named_points"] = json!([
        {"name": "hand", "bone": "Lower L", "place": [1, 1, 0.5]},
        {"name": "grip", "node": "Grip", "mirrored": true},
    ]);
    let arm = made(&recipe, &file, None).expect("the arm");
    let [hand, grip] = arm.named_points() else {
        panic!("two points");
    };
    assert_eq!((hand.turn, hand.mirrored), (UNTURNED, false));
    // The .glb looks south, so x and z change their signs, of places and of turns.
    assert_eq!((grip.place, grip.bone), (hand.place, hand.bone));
    assert_eq!(grip.place, [-4_096, 4_096, -2_048]);
    assert_eq!((grip.turn, grip.mirrored), ([-23_170, 0, 0, 23_170], true));
    // For a piece the same, and the bone is found in the body.
    let mut piece = piece_recipe();
    piece["named_points"] = recipe["named_points"].clone();
    let sleeve = made(&piece, &file, Some(&arm)).expect("the sleeve");
    assert_eq!(sleeve.named_points(), arm.named_points());
    // A still thing has its nodes in the scene, with their scales.
    let mut file = still_file();
    let mut recipe = still_recipe();
    recipe["named_points"] = json!([{"name": "side", "node": "Chest"}]);
    let chest = made(&recipe, &file, None).expect("the chest");
    let side = &chest.named_points()[0];
    assert_eq!(
        (side.place, side.turn),
        ([4_096, 0, 0], [0, 23_170, 0, 23_170])
    );

    file = arm_file();
    file.push("nodes", json!({"name": "Loose"}));
    file.push("nodes", json!({"name": "Large", "scale": [2, 2, 2]}));
    file.json["nodes"][1]["children"] = json!([2, 5]);
    file.push("nodes", json!({"name": "Twin"}));
    file.push("nodes", json!({"name": "Twin"}));
    for (point, words) in [
        (json!({"name": "a", "node": "Nose"}), "there is no node"),
        (json!({"name": "a", "node": "Twin"}), "is there twice"),
        (json!({"name": "a", "node": "Loose"}), "hangs on no bone"),
        (json!({"name": "a", "node": "Large"}), "is scaled"),
        (
            json!({"name": "a", "node": "Loose", "bone": "Upper.L"}),
            "unknown key",
        ),
        (
            json!({"name": "a", "node": "Loose", "place": [0, 0, 0]}),
            "unknown key",
        ),
        (json!({"name": "a", "bone": "Upper.L"}), "missing \"place\""),
        (
            json!({"name": "a", "bone": "Upper.L", "place": [0, 0]}),
            "three numbers",
        ),
        (
            json!({"name": "a", "node": "Upper.L", "mirrored": 1}),
            "true or false",
        ),
    ] {
        let mut recipe = arm_recipe();
        recipe["named_points"] = json!([point]);
        let error = made(&recipe, &file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    }
}

#[test]
fn a_surface_can_take_cover_and_glow() {
    let mut recipe = still_recipe();
    recipe["surfaces"][0] = json!({"material": "Oak", "cover": true, "glow": 40});
    let chest = made(&recipe, &still_file(), None).expect("the chest");
    assert!(chest.surfaces()[0].cover);
    assert_eq!(chest.surfaces()[0].glow, 40);
    // Cover lies on a place in a picture, so the points keep theirs.
    assert_eq!(chest.point(1).map(|point| point.texture), Some([65_535; 2]));
    let mut bare = still_file();
    let attributes = &mut bare.json["meshes"][0]["primitives"][0]["attributes"];
    attributes
        .as_object_mut()
        .expect("an object")
        .remove("TEXCOORD_0");
    let error = made(&recipe, &bare, None).expect_err("no places");
    assert!(
        error.contains("has \"cover\", but its points no place"),
        "{error}"
    );
    recipe["surfaces"][0]["glow"] = json!(256);
    let error = made(&recipe, &still_file(), None).expect_err("too bright");
    assert!(error.contains("from 0 to 255"), "{error}");
}
