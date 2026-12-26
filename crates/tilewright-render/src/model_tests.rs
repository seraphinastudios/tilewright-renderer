// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Models made of small `.glb` files that are written here, right ones and
//! broken ones.

use crate::{glb::Glb, model::make};
use serde_json::{Value, json};
use tilewright_render_resources::{Finish, Model, ModelKind, STRIDE_STEPS};

/// A `.glb` in parts.
#[derive(Clone)]
struct File {
    json: Value,
    binary: Vec<u8>,
}

impl File {
    fn new() -> Self {
        Self {
            json: json!({
                "asset": {"version": "2.0"}, "buffers": [{"byteLength": 0}],
                "bufferViews": [], "accessors": [], "materials": [], "meshes": [], "nodes": [],
            }),
            binary: Vec::new(),
        }
    }

    fn push(&mut self, list: &str, value: Value) -> usize {
        let list = self.json[list].as_array_mut().expect("a list");
        list.push(value);
        list.len() - 1
    }

    fn numbers(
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

    fn floats(&mut self, kind: &str, rows: &[impl AsRef<[f64]>]) -> usize {
        self.numbers(kind, 5_126, false, rows)
    }

    fn bytes(&self) -> Vec<u8> {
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
    // Two triangles, and one without an area.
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
            "finish": "wood", "both_sides": true, "cut_out": true, "repeat": 2}],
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

fn made(recipe: &Value, file: &File, body: Option<&Model>) -> Result<Model, String> {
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
    assert!(oak.both_sides && oak.cut_out);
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
    let bytes = (-1.001_f32).to_le_bytes();
    longer.binary[start + 64 + 48..start + 64 + 52].copy_from_slice(&bytes);
    refused(&longer, "bone \"lower_l\" rests at another place");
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
    let cases: [Break; 27] = [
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
    assert!(error.contains("\"bad-movement\""), "{error}");
}

#[test]
fn what_a_model_cannot_hold_is_refused() {
    let cases: [Break; 24] = [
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
        ("too many numbers", |j| {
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
    let thin: &[f64] = &[1.0, 1.0, 1.0, 0.5];
    let light: &[f64] = &[0.5, 0.0, 0.0, 0.0];
    let below: &[f64] = &[1.2, -0.2, 0.0, 0.0];
    let refused = |file: &File, words: &str| {
        let error = made(&arm_recipe(), file, None).expect_err(words);
        assert!(error.contains(words), "{words}: {error}");
    };
    refused(&with("COLOR_0", "VEC4", &[red; 6]), "must be grey");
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

    let mut stretched = still_file();
    stretched.json["nodes"][0]["scale"] = json!([2, 1, 2]);
    let error = made(&still_recipe(), &stretched, None).expect_err("stretched");
    assert!(error.contains("stretched or mirrored"), "{error}");
    let mut mirrored = still_file();
    mirrored.json["nodes"][0]["scale"] = json!([-1, -1, -1]);
    assert!(made(&still_recipe(), &mirrored, None).is_err());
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
    assert!(error.contains("more than 1 times"), "{error}");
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
