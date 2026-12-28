// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Younger people made of boxes, dressed and not.

use crate::{
    dressed::{check, check_files},
    model_tests::{File, made},
};
use serde_json::{Value, json};
use tilewright_render_resources::{AgeGroup, Model, ModelKind, PointWeights};

const BONES: [(&str, [f64; 3]); 18] = [
    ("pelvis", [0.0, 0.8, 0.0]),
    ("spine_01", [0.0, 0.9, 0.0]),
    ("spine_02", [0.0, 1.0, 0.0]),
    ("spine_03", [0.0, 1.1, 0.0]),
    ("neck_01", [0.0, 1.25, 0.0]),
    ("head", [0.0, 1.3, 0.0]),
    ("upperarm_l", [0.15, 1.2, 0.0]),
    ("lowerarm_l", [0.35, 1.2, 0.0]),
    ("hand_l", [0.55, 1.2, 0.0]),
    ("upperarm_r", [-0.15, 1.2, 0.0]),
    ("lowerarm_r", [-0.35, 1.2, 0.0]),
    ("hand_r", [-0.55, 1.2, 0.0]),
    ("thigh_l", [0.1, 0.75, 0.0]),
    ("calf_l", [0.1, 0.4, 0.0]),
    ("foot_l", [0.1, 0.1, 0.0]),
    ("thigh_r", [-0.1, 0.75, 0.0]),
    ("calf_r", [-0.1, 0.4, 0.0]),
    ("foot_r", [-0.1, 0.1, 0.0]),
];

/// A mesh with its material, the bone it hangs on, and its lowest and highest corner.
type Block = (&'static str, &'static str, &'static str, [[f64; 3]; 2]);

const SHIRT: Block = (
    "shirt",
    "Linen",
    "spine_02",
    [[-0.15, 0.78, -0.1], [0.15, 1.25, 0.1]],
);
const LEFT_SLEEVE: Block = (
    "sleeve_l",
    "Linen",
    "upperarm_l",
    [[0.15, 1.15, -0.05], [0.35, 1.25, 0.05]],
);
const LEFT_LEG: Block = (
    "leg_l",
    "Wool",
    "thigh_l",
    [[0.02, 0.0, -0.08], [0.18, 0.78, 0.08]],
);
const BLOCKS: [Block; 9] = [
    SHIRT,
    LEFT_SLEEVE,
    LEFT_LEG,
    (
        "sleeve_r",
        "Linen",
        "upperarm_r",
        [[-0.35, 1.15, -0.05], [-0.15, 1.25, 0.05]],
    ),
    (
        "leg_r",
        "Wool",
        "thigh_r",
        [[-0.18, 0.0, -0.08], [-0.02, 0.78, 0.08]],
    ),
    (
        "arm_l",
        "Skin",
        "lowerarm_l",
        [[0.35, 1.16, -0.04], [0.65, 1.24, 0.04]],
    ),
    (
        "arm_r",
        "Skin",
        "lowerarm_r",
        [[-0.65, 1.16, -0.04], [-0.35, 1.24, 0.04]],
    ),
    (
        "face",
        "Skin",
        "head",
        [[-0.1, 1.25, -0.1], [0.1, 1.5, 0.1]],
    ),
    (
        "hair",
        "Hair",
        "head",
        [[-0.12, 1.4, -0.12], [0.12, 1.55, 0.12]],
    ),
];

fn number(index: usize) -> f64 {
    f64::from(u32::try_from(index).expect("a small number"))
}

/// A closed box whose sides face outside, each of two triangles.
fn block(file: &mut File, (name, material, bone, ends): Block) {
    let corner =
        |number: usize| -> [f64; 3] { std::array::from_fn(|axis| ends[number >> axis & 1][axis]) };
    let corners: [[f64; 3]; 8] = std::array::from_fn(corner);
    let mut order = Vec::new();
    for axis in 0..3 {
        let [first, second] = [1 << ((axis + 1) % 3), 1 << ((axis + 2) % 3)];
        for (base, [u, v]) in [(1 << axis, [first, second]), (0, [second, first])] {
            order.extend([0, u, u + v, 0, u + v, v].map(|corner| [number(base + corner)]));
        }
    }
    let materials = file.json["materials"].as_array().expect("a list");
    let known = materials.iter().position(|m| m["name"] == material);
    let material = known.unwrap_or_else(|| file.push("materials", json!({"name": material})));
    let held = BONES.iter().position(|(name, _)| *name == bone);
    let held = number(held.expect("a bone"));
    let position = file.floats("VEC3", &corners);
    let normal = file.floats("VEC3", &[[0.0, 1.0, 0.0]; 8]);
    let joints = file.numbers("VEC4", 5_121, false, &[[held, 0.0, 0.0, 0.0]; 8]);
    let weights = file.floats("VEC4", &[[1.0, 0.0, 0.0, 0.0]; 8]);
    let indices = file.numbers("SCALAR", 5_123, false, &order);
    let mesh = file.push(
        "meshes",
        json!({"primitives": [{"indices": indices, "material": material, "attributes":
            {"POSITION": position, "NORMAL": normal, "JOINTS_0": joints, "WEIGHTS_0": weights}}]}),
    );
    file.push("nodes", json!({"name": name, "mesh": mesh, "skin": 0}));
}

fn person(blocks: &[Block]) -> File {
    let mut file = File::new();
    file.json["asset"]["extras"] = json!({"age_group": "child", "playable": false});
    let mut matrices = Vec::new();
    for (name, place) in BONES {
        file.push("nodes", json!({"name": name, "translation": place}));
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
    let once = file.floats("SCALAR", &[[0.0]]);
    let still = file.floats("VEC3", &[BONES[0].1]);
    file.json["animations"] = json!([{"name": "Idle",
        "samplers": [{"input": once, "output": still}],
        "channels": [{"sampler": 0, "target": {"node": 0, "path": "translation"}}]}]);
    for one in blocks {
        block(&mut file, *one);
    }
    file
}

/// A recipe for these blocks on one level, with all that is needed for a child.
fn recipe(blocks: &[Block]) -> Value {
    let meshes: Vec<_> = blocks.iter().map(|(name, ..)| name).collect();
    let mut surfaces = Vec::new();
    for (_, material, ..) in blocks {
        let surface = match *material {
            "Linen" | "Wool" => json!({"material": material, "clothes": true}),
            _ => json!({"material": material}),
        };
        if !surfaces.contains(&surface) {
            surfaces.push(surface);
        }
    }
    json!({
        "format": "tilewright.model-recipe/1", "kind": "body", "age_group": "child",
        "license": "MIT", "author": "Somebody", "source": "child.blend",
        "scale": 0.6, "looks": "+z", "levels": [meshes], "surfaces": surfaces,
        "movements": [{"name": "idle", "clip": "Idle", "age_groups": ["teen", "child"]}],
    })
}

fn child() -> Model {
    made(&recipe(&BLOCKS), &person(&BLOCKS), None).expect("a dressed child")
}

fn without(gone: &str) -> Vec<Block> {
    let left: Vec<_> = BLOCKS.into_iter().filter(|b| b.0 != gone).collect();
    assert_eq!(left.len(), BLOCKS.len() - 1);
    left
}

fn refused(result: Result<Model, String>, words: &[&str]) {
    let error = result.expect_err(words[0]);
    for words in words {
        assert!(error.contains(words), "{words}: {error}");
    }
}

/// The dressed child after a change of its parts, tested again.
fn changed(change: impl Fn(&mut tilewright_render_resources::ModelParts)) -> Result<(), String> {
    let mut parts = child().parts();
    change(&mut parts);
    let model = Model::make(&parts).expect("a model file");
    check(&model, model.bones(), |surface| surface.to_string())
}

#[test]
fn a_dressed_child_is_made() {
    let child = child();
    assert_eq!(child.age_group(), AgeGroup::Child);
    assert_eq!(child.bytes()[30], 2);
    let clothes: Vec<_> = child.surfaces().iter().map(|s| s.clothes).collect();
    assert_eq!(clothes, [true, true, false, false]);

    let (mut recipe, mut file) = (recipe(&BLOCKS), person(&BLOCKS));
    recipe["age_group"] = json!("teen");
    file.json["asset"]["extras"]["age_group"] = json!("teen");
    let teen = made(&recipe, &file, None).expect("a dressed teen");
    assert_eq!(teen.age_group(), AgeGroup::Teen);
    let mut parts = teen.parts();
    parts.surfaces[0].clothes = false;
    let bare = Model::make(&parts).expect("a model file");
    let error = check(&bare, bare.bones(), |surface| surface.to_string());
    assert!(error.is_err_and(|error| error.contains("a teen is always dressed")));
    file.json["asset"]["extras"] = json!({"age_group": "teen"});
    refused(made(&recipe, &file, None), &["nobody plays a teen"]);
}

#[test]
fn recipe_and_art_agree_about_the_age() {
    type Break = (&'static [&'static str], fn(&mut Value, &mut Value));
    let cases: [Break; 12] = [
        (
            &[
                "is for a child, but the recipe has no",
                "write \"age_group\": \"child\"",
            ],
            |recipe, _| {
                recipe
                    .as_object_mut()
                    .expect("an object")
                    .remove("age_group");
                recipe["movements"][0]["age_groups"] = json!(["adult"]);
            },
        ),
        (
            &["the .glb does not say so", "\"playable\": false"],
            |_, asset| *asset = json!({"version": "2.0"}),
        ),
        (&["the .glb does not say so"], |_, asset| {
            asset["extras"] = json!(["child"]);
        }),
        (
            &["the recipe says \"age_group\": \"child\" and the .glb \"teen\""],
            |_, asset| asset["extras"]["age_group"] = json!("teen"),
        ),
        (
            &["the recipe says \"age_group\": \"adult\" and the .glb \"child\""],
            |recipe, _| {
                recipe["age_group"] = json!("adult");
                recipe["movements"][0]["age_groups"] = json!(["adult"]);
            },
        ),
        (
            &["the .glb: \"age_group\"", "must be adult, teen or child"],
            |_, asset| asset["extras"]["age_group"] = json!("young"),
        ),
        (
            &["nobody plays a child", "write \"playable\": false"],
            |_, asset| asset["extras"]["playable"] = json!(true),
        ),
        (&["nobody plays a child"], |_, asset| {
            asset["extras"] = json!({"age_group": "child"});
        }),
        (&["nobody plays a child"], |_, asset| {
            asset["extras"]["playable"] = json!("false");
        }),
        (
            &["movement \"strike\" is not for the age group child"],
            |recipe, _| {
                let movements = recipe["movements"].as_array_mut().expect("a list");
                movements.push(json!({"name": "strike", "clip": "Idle"}));
            },
        ),
        (
            &[
                "movement \"idle\" is not for the age group child",
                "\"age_groups\": [\"child\"]",
            ],
            |recipe, _| recipe["movements"][0]["age_groups"] = json!(["adult", "teen"]),
        ),
        (
            &["movement \"idle\" is not for the age group child"],
            |recipe, _| {
                let movement = recipe["movements"][0].as_object_mut();
                movement.expect("an object").remove("age_groups");
            },
        ),
    ];
    for (words, change) in cases {
        let (mut recipe, mut file) = (recipe(&BLOCKS), person(&BLOCKS));
        change(&mut recipe, &mut file.json["asset"]);
        refused(made(&recipe, &file, None), words);
    }

    // What art says of an adult needs no word in the recipe.
    let (mut recipe, mut file) = (recipe(&BLOCKS), person(&BLOCKS));
    recipe
        .as_object_mut()
        .expect("an object")
        .remove("age_group");
    recipe["movements"][0]["age_groups"] = json!(["adult"]);
    file.json["asset"]["extras"] = json!({"age_group": "adult", "playable": false});
    let adult = made(&recipe, &file, None).expect("an adult");
    assert_eq!(adult.age_group(), AgeGroup::Adult);
    // But a movement for others only is not for one.
    recipe["movements"][0]["age_groups"] = json!(["child"]);
    refused(made(&recipe, &file, None), &["not for the age group adult"]);
}

/// It speaks of somebody younger, but not so that the tool can read it.
#[test]
fn art_that_nobody_plays_says_an_age() {
    for extras in [
        json!({"playable": false}),
        json!({"ageGroup": "child", "playable": false}),
    ] {
        let (mut recipe, mut file) = (recipe(&BLOCKS), person(&BLOCKS));
        recipe["movements"][0]["age_groups"] = json!(["adult"]);
        file.json["asset"]["extras"] = extras;
        let words = ["\"playable\": false, but no \"age_group\""];
        recipe["age_group"] = json!("adult");
        refused(made(&recipe, &file, None), &words);
        recipe
            .as_object_mut()
            .expect("an object")
            .remove("age_group");
        refused(made(&recipe, &file, None), &words);
        file.json["asset"]["extras"] = json!({"playable": true});
        assert!(made(&recipe, &file, None).is_ok());
    }
}

#[test]
fn a_still_thing_is_no_child() {
    let mut recipe = recipe(&BLOCKS);
    recipe["kind"] = json!("still");
    recipe
        .as_object_mut()
        .expect("an object")
        .remove("movements");
    let still = |recipe: &Value| made(recipe, &person(&BLOCKS), None);
    refused(still(&recipe), &["unknown key \"age_group\""]);
    recipe
        .as_object_mut()
        .expect("an object")
        .remove("age_group");
    refused(
        still(&recipe),
        &["for a child, so it can only be a body or a piece"],
    );
}

#[test]
fn what_is_not_marked_counts_as_skin() {
    for (surface, material) in [(0, "Linen"), (1, "Wool")] {
        let mut recipe = recipe(&BLOCKS);
        recipe["surfaces"][surface]["clothes"] = json!(false);
        refused(
            made(&recipe, &person(&BLOCKS), None),
            &[
                &format!("surface \"{material}\" with"),
                "level 1: a child is always dressed",
                "Mark the surfaces that are clothes with \"clothes\": true",
            ],
        );
    }
    // Skin below the clothes is refused too, though no look meets it.
    let mut blocks = BLOCKS.to_vec();
    let belly = [[-0.1, 0.8, -0.05], [0.1, 1.2, 0.05]];
    blocks.push(("belly", "Skin", "spine_01", belly));
    refused(
        made(&recipe(&blocks), &person(&blocks), None),
        &["surface \"Skin\" with 12 triangles, such as at \"spine_01\""],
    );
}

#[test]
fn clothes_that_are_missing_are_found() {
    for (gone, bones) in [
        (
            "shirt",
            &["\"pelvis\"", "\"spine_01\"", "\"spine_02\"", "\"spine_03\""][..],
        ),
        ("sleeve_l", &["\"upperarm_l\""]),
        ("sleeve_r", &["\"upperarm_r\""]),
        ("leg_l", &["\"thigh_l\"", "\"calf_l\""]),
        ("leg_r", &["\"thigh_r\"", "\"calf_r\""]),
    ] {
        let blocks = without(gone);
        let result = made(&recipe(&blocks), &person(&blocks), None);
        let mut words = vec!["looks from outside meet no clothes", "add the clothes"];
        words.extend(bones);
        refused(result, &words);
    }
}

/// Four thin walls instead of the shirt. Without one of them somebody looks past the
/// bone at the inside of another.
#[test]
fn each_side_is_covered() {
    let [[low_x, low, low_z], [high_x, high, high_z]] = SHIRT.3;
    let wall = |name, from: [f64; 2], to: [f64; 2]| {
        let ends = [[from[0], low, from[1]], [to[0], high, to[1]]];
        (name, "Linen", "spine_02", ends)
    };
    let walls = [
        wall("left", [high_x - 0.01, low_z], [high_x, high_z]),
        wall("right", [low_x, low_z], [low_x + 0.01, high_z]),
        wall("front", [low_x, high_z - 0.01], [high_x, high_z]),
        wall("back", [low_x, low_z], [high_x, low_z + 0.01]),
    ];
    let with = |gone: &str| {
        let mut blocks = without("shirt");
        blocks.extend(walls.iter().filter(|wall| wall.0 != gone));
        made(&recipe(&blocks), &person(&blocks), None)
    };
    assert!(with("none").is_ok());
    for (gone, ..) in walls {
        refused(with(gone), &["\"spine_01\" meet nothing (at most 2)"]);
    }
}

#[test]
fn a_collar_may_be_a_little_open() {
    // The uppermost bone of the spine has 12 places, and the shirt ends below the last one.
    let mut blocks = BLOCKS.to_vec();
    blocks[0].3[1][1] = 1.24;
    refused(
        made(&recipe(&blocks), &person(&blocks), None),
        &["\"spine_03\" meet nothing (at most 5)"],
    );
    // Hair behind it leaves half as many looks that meet nothing.
    let ends = [[-0.2, 1.2, -0.12], [0.2, 1.3, -0.11]];
    blocks.push(("long_hair", "Hair", "head", ends));
    assert!(made(&recipe(&blocks), &person(&blocks), None).is_ok());
}

#[test]
fn a_gap_as_wide_as_one_place_is_found() {
    // The lower end of the trousers, 0.1 above the ground at the ankle. A calf has 24
    // places, 0.0125 apart.
    let ends = |low: f64| {
        let mut blocks = BLOCKS;
        for block in &mut blocks {
            if block.0.starts_with("leg") {
                block.3[0][1] = low;
            }
        }
        made(&recipe(&blocks), &person(&blocks), None)
    };
    assert!(ends(0.105).is_ok());
    refused(
        ends(0.115),
        &["\"calf_l\" meet nothing (at most 2)", "\"calf_r\""],
    );
}

#[test]
fn clothes_cover_from_outside_and_without_holes() {
    let inside_out = |parts: &mut tilewright_render_resources::ModelParts| {
        for corners in parts.corners.chunks_exact_mut(3) {
            corners.swap(1, 2);
        }
    };
    let error = changed(inside_out).expect_err("inside out");
    assert!(error.contains("turn the triangles"), "{error}");
    let shown = changed(|parts| {
        inside_out(parts);
        for surface in &mut parts.surfaces {
            surface.both_sides = true;
        }
    });
    assert_eq!(shown, Ok(()));
    // A copy of each triangle for the inside, before or after the one for the outside.
    for inside_first in [false, true] {
        let lined = changed(|parts| {
            let triangles = parts.corners.chunks_exact(3);
            parts.corners = triangles
                .flat_map(|corners| {
                    let mut both = [[corners[0], corners[1], corners[2]]; 2];
                    both[usize::from(!inside_first)].swap(1, 2);
                    both.into_iter().flatten()
                })
                .collect();
            for count in &mut parts.levels[0].corners {
                *count *= 2;
            }
        });
        assert_eq!(lined, Ok(()));
    }
    let error = changed(|parts| {
        parts.surfaces[1].picture = Some("net".to_owned());
        parts.surfaces[1].cut_out = true;
    })
    .expect_err("full of holes");
    assert!(error.contains("\"thigh_l\""), "{error}");
    assert_eq!(changed(|_| ()), Ok(()));
}

#[test]
fn a_skirt_may_be_wide() {
    // From below, a look at an arm meets the skirt too.
    for wide in [0.2, 0.3, 0.5, 0.8] {
        let skirt = [[-wide, 0.0, -wide], [wide, 0.88, wide]];
        for mut blocks in [BLOCKS.to_vec(), BLOCKS[..2].to_vec()] {
            if blocks.len() == 2 {
                blocks.extend(&BLOCKS[3..4]);
            }
            blocks.push(("skirt", "Wool", "pelvis", skirt));
            let made = made(&recipe(&blocks), &person(&blocks), None);
            assert!(made.is_ok(), "{wide}: {made:?}");
        }
    }
}

#[test]
fn what_hangs_on_a_wrong_bone_covers_nobody() {
    let hung = |shares: [u8; 4], corners: usize| {
        changed(|parts| {
            let held = PointWeights {
                bones: [5, 1, 0, 0],
                shares,
            };
            for surface in &mut parts.surfaces {
                surface.clothes = false;
            }
            // Each triangle gets points of its own.
            let points = parts.corners.iter().map(|corner| usize::from(*corner));
            parts.points = points.map(|point| parts.points[point]).collect();
            parts.weights = vec![held; parts.points.len()];
            for weights in parts.weights.chunks_exact_mut(3) {
                for other in &mut weights[corners..] {
                    other.shares = [0, 255, 0, 0];
                }
            }
            parts.levels[0].points = u32::try_from(parts.points.len()).expect("a few");
            parts.corners = (0..).take(parts.points.len()).collect();
        })
        .expect_err("skin only")
    };
    // By just over half on the head, or by two corners of three.
    for error in [hung([128, 127, 0, 0], 3), hung([255, 0, 0, 0], 2)] {
        assert!(
            error.contains("\"pelvis\" meet only what may be bare (at most 30)"),
            "{error}"
        );
    }
    for error in [hung([127, 128, 0, 0], 3), hung([255, 0, 0, 0], 1)] {
        assert!(error.contains("something other than clothes"), "{error}");
    }
}

#[test]
fn each_level_is_dressed() {
    let blocks = without("shirt");
    let mut recipe = recipe(&BLOCKS);
    let all = recipe["levels"][0].clone();
    recipe["levels"] = json!([all, all]);
    assert!(made(&recipe, &person(&BLOCKS), None).is_ok());
    let fewer: Vec<_> = blocks.iter().map(|(name, ..)| name).collect();
    recipe["levels"] = json!([all, fewer]);
    refused(made(&recipe, &person(&BLOCKS), None), &["level 2: a child"]);
    // Bones alone show nobody dressed.
    recipe["levels"] = json!([]);
    recipe["surfaces"] = json!([]);
    refused(
        made(&recipe, &person(&BLOCKS), None),
        &["needs shapes of its own"],
    );
}

#[test]
fn a_child_has_the_bones_to_test_it_by() {
    for (number, (name, _)) in BONES.iter().enumerate() {
        let result = changed(|parts| parts.bones[number].name = "other".to_owned());
        // The spine may be shorter. What is held by an unknown bone is to be covered.
        let needed = !["spine_02", "spine_03", "head", "hand_l", "hand_r"].contains(name);
        assert_eq!(
            result.is_err_and(|error| error.contains(&format!("needs a bone \"{name}\""))),
            needed,
            "{name}"
        );
    }
    let flat = changed(|parts| parts.bones[1].place = parts.bones[0].place);
    assert!(flat.is_err_and(|error| error.contains("rest at one place")));
    let low = changed(|parts| parts.bones[4].place[1] = 0);
    assert!(low.is_err_and(|error| error.contains("stands upright")));
    let lying = changed(|parts| {
        for bone in &mut parts.bones {
            bone.place = [bone.place[0], bone.place[2], bone.place[1]];
        }
        parts.bones[4].place[1] = 1;
    });
    assert!(lying.is_err_and(|error| error.contains("stands upright")));
}

#[test]
fn only_some_bones_hold_skin() {
    // The boxes of the face hang on "head"; under another name they may not be bare.
    for (name, bare) in [
        ("head", true),
        ("head_end", true),
        ("neck_02", true),
        ("thumb_01_l", true),
        ("pinky1", true),
        ("ring", true),
        ("headdress", false),
        ("handle", false),
        ("chest", false),
        ("foot", false),
        ("toe_head", false),
    ] {
        let result = changed(|parts| parts.bones[5].name = name.to_owned());
        assert_eq!(result.is_ok(), bare, "{name}: {result:?}");
    }
}

#[test]
fn a_piece_has_the_age_of_its_body() {
    let long = [[-0.12, 0.9, 0.11], [0.12, 1.5, 0.15]];
    let hair = |bone| [("long_hair", "Hair", bone, long)];
    let piece = |bone, body: &Model| {
        let mut recipe = recipe(&hair(bone));
        recipe["kind"] = json!("piece");
        recipe
            .as_object_mut()
            .expect("an object")
            .remove("movements");
        made(&recipe, &person(&hair(bone)), Some(body))
    };
    let child = child();
    let made_piece = piece("head", &child).expect("long hair");
    assert_eq!(
        (made_piece.kind(), made_piece.age_group()),
        (ModelKind::Piece, AgeGroup::Child)
    );
    assert_eq!(made_piece.fits(&child), Ok(()));
    refused(
        piece("spine_03", &child),
        &[
            "surface \"Hair\" with 12 triangles, such as at \"spine_03\"",
            "hang hair on the head",
        ],
    );
    let (hair, mut file) = (hair("head"), person(&hair("head")));
    let mut recipe = recipe(&hair);
    recipe["kind"] = json!("piece");
    recipe
        .as_object_mut()
        .expect("an object")
        .remove("movements");
    file.json["asset"]["extras"] = json!({"age_group": "child"});
    refused(
        made(&recipe, &file, Some(&child)),
        &["nobody plays a child"],
    );
    let mut parts = child.parts();
    parts.age_group = AgeGroup::Teen;
    let teen = Model::make(&parts).expect("a teen");
    refused(
        piece("head", &teen),
        &["the piece is for the age group child and the body for teen"],
    );
}

#[test]
fn finished_files_are_tested_again() {
    let folder = tempfile::tempdir().expect("a folder");
    let written = |name: &str, model: &Model| {
        let path = folder.path().join(name);
        std::fs::write(&path, model.bytes()).expect("a file");
        path.to_str().expect("a path").to_owned()
    };
    let good = child();
    let mut parts = good.parts();
    parts.surfaces[0].clothes = false;
    let bare = Model::make(&parts).expect("a file");
    parts.age_group = AgeGroup::Adult;
    let adult = Model::make(&parts).expect("a file");
    // The same shapes as a piece: its hands and face may be bare, its clothes are clothes.
    let mut parts = good.parts();
    parts.kind = ModelKind::Piece;
    parts.bones.clear();
    parts.movements.clear();
    parts.poses.clear();
    let piece = Model::make(&parts).expect("a file");
    let (good, bare) = (written("good", &good), written("bare", &bare));
    let (adult, piece) = (written("adult", &adult), written("piece", &piece));
    let tested =
        |paths: &[&String]| check_files(&paths.iter().map(ToString::to_string).collect::<Vec<_>>());
    assert_eq!(tested(&[&good, &adult]), Ok(()));
    assert_eq!(tested(&[&piece, &good]), Ok(()));
    for refused in [&[&good, &bare][..], &[&piece, &adult]] {
        assert_eq!(tested(refused), Err("1 of 2 files refused".to_owned()));
    }
    std::fs::write(folder.path().join("none"), "none").expect("a file");
    let none = format!("{}/none", folder.path().display());
    let missing = format!("{}/missing", folder.path().display());
    assert_eq!(
        tested(&[&none, &good, &missing]),
        Err("2 of 3 files refused".to_owned())
    );
}
