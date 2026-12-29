// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Model files: what is made is read again, each rule of `docs/MODELS.md` is
//! kept, and poses have the same bits everywhere. The places in the files are
//! worked out here from that page, not taken from the reader.

use crate::{
    Build, arm_model, blades_model, box_model, creature_model, glove_model, model_probe_digest,
    person_model, relief::digest_of, sleeve_model, stairs_model,
};
use std::ops::Range;
use tilewright_render_resources::{
    AgeGroup, BoneMatrix, BonePose, Cloth, ClothLink, Limb, MAXIMUM_MODEL_BLOCKS,
    MAXIMUM_MODEL_BYTES, Model, ModelBlock, ModelBone, ModelFault, ModelKind, ModelLevel,
    ModelParts, ModelPoint, Movement, NamedPoint, PointWeights, PoseMark, UNTURNED,
};

/// The digest of [`model_probe`](crate::model_probe). The browser test
/// (`packages/tilewright-render/test/smoke.test.mjs`) expects the same.
const PROBE: &str = "88aaf6816b6499524e8d33ad2f179cf36b328c6d0f61c8513638c7e355aba038";

fn figures() -> Vec<Model> {
    let mut figures = vec![creature_model().expect("the creature")];
    figures.extend(Build::ALL.map(|build| person_model(build).expect("a person")));
    figures
}

fn models() -> [Model; 5] {
    [
        box_model(),
        stairs_model(),
        arm_model(),
        sleeve_model(),
        blades_model(),
    ]
    .map(|model| model.expect("the model is right"))
}

/// `docs/MODELS.md`, which a published crate does not carry.
fn the_page() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/MODELS.md");
    std::fs::read_to_string(path).expect("the page")
}

fn fault_of(bytes: &[u8]) -> Option<ModelFault> {
    Model::read(bytes).err().map(|error| error.fault)
}

fn arm() -> Vec<u8> {
    arm_model().expect("arm").bytes().to_vec()
}

/// Where the blocks begin, from the header alone.
struct Places {
    bones: usize,
    movements: usize,
    named_points: usize,
    surfaces: usize,
    levels: usize,
    poses: usize,
    points: usize,
    weights: usize,
    corners: usize,
}

fn places(file: &[u8]) -> Places {
    let byte = |at: usize| usize::from(file[at]);
    let long = |at: usize| byte(at) + 256 * byte(at + 1) + 65_536 * byte(at + 2);
    let own = usize::from(file[6] == 1);
    let held = usize::from(file[6] != 0);
    let bones = 64 + (byte(27) + byte(28) + byte(29)).div_ceil(4) * 4;
    let movements = bones + 48 * byte(24) * own;
    let named_points = movements + 48 * byte(25);
    let surfaces = named_points + 56 * byte(26);
    let levels = surfaces + 52 * byte(23);
    let poses = levels + 4 * byte(22) * (1 + byte(23));
    let points = poses + 16 * long(20) % (16 * 65_536) * byte(24) * own;
    let weights = points + 16 * long(12);
    let corners = weights + 8 * long(12) * held;
    Places {
        bones,
        movements,
        named_points,
        surfaces,
        levels,
        poses,
        points,
        weights,
        corners,
    }
}

/// Puts the right checksum into a body whose bones were changed.
fn seal(file: &mut [u8]) {
    let at = places(file);
    let digest = skeleton(&file[at.bones..at.movements]);
    file[32..64].copy_from_slice(&digest);
}

/// The checksum of a block of bones, in which the last two bytes of each count as 0.
fn skeleton(bones: &[u8]) -> [u8; 32] {
    let mut bones = bones.to_vec();
    for bone in bones.chunks_exact_mut(48) {
        bone[46..].fill(0);
    }
    digest_of(&bones).0
}

#[test]
fn a_model_is_read_as_it_was_made() {
    for model in models().into_iter().chain(figures()) {
        let parts = model.parts();
        let again = Model::make(&parts).expect("the parts are right");
        assert_eq!(again.bytes(), model.bytes());
        assert_eq!(again.parts(), parts);
        assert_eq!(model.point_block().len(), 16 * model.point_count());
        assert_eq!(model.corner_block().len() % 4, 0);
        assert_eq!(model.corners().len(), parts.corners.len());
    }
    let arm = arm_model().expect("arm");
    assert_eq!(arm.kind(), ModelKind::Body);
    assert_eq!(arm.grid(), 12);
    assert_eq!(
        (arm.license(), arm.author(), arm.source()),
        (
            "MIT",
            "Seraphina Studios",
            "tilewright-render-testkit src/models.rs"
        )
    );
    assert_eq!(arm.bones()[1].name, "lower");
    assert_eq!(arm.pose_block().len(), 16 * 2 * arm.pose_count());
    assert_eq!(arm.weight_block().len(), 8 * arm.point_count());
    let (strike, first) = arm.movement("strike").expect("strike");
    assert_eq!((strike.poses, strike.stops, first), (5, true, 8));
    assert!(arm.movement("walk").is_none());
    assert_eq!(arm.point(arm.point_count()), None);
    assert_eq!(arm.weights(arm.point_count()), None);
    assert_eq!(arm.bone_pose(0, 2), None);
    assert_eq!(arm.bone_pose(arm.pose_count(), 0), None);
}

/// The bytes of the page, one by one, so that a mistake which the reader and the
/// writer share is seen.
#[test]
fn the_bytes_lie_where_the_page_says() {
    let file = arm();
    let at = places(&file);
    assert_eq!(&file[..8], b"TWMD\x01\x00\x01\x0c");
    assert_eq!(
        file.len(),
        usize::from(file[8]) + 256 * usize::from(file[9])
    );
    // 6 blocks of 24 points and 36 corners; 13 poses of 2 bones.
    assert_eq!(file[12..22], [144, 0, 0, 0, 216, 0, 0, 0, 13, 0]);
    assert_eq!(file[22..32], [2, 1, 2, 2, 1, 3, 17, 39, 0, 0]);
    assert_eq!(file[32..64], digest_of(&file[at.bones..at.movements]).0);
    assert_eq!(&file[64..84], b"MITSeraphina Studios");
    assert_eq!(&file[at.bones + 48..at.bones + 54], b"lower\0");
    // Half a tile side east, one up.
    assert_eq!(
        file[at.bones + 88..at.bones + 96],
        [0, 8, 0, 16, 0, 0, 0, 0]
    );
    assert_eq!(&file[at.movements..at.movements + 5], b"bend\0");
    // 700 ms, 8 poses, a stride of 384 steps, begins again.
    let record = at.movements + 40;
    assert_eq!(file[record..record + 8], [188, 2, 8, 0, 128, 1, 0, 0]);
    assert_eq!(file[record + 54], 1, "the strike stops");
    assert_eq!(&file[at.named_points..at.named_points + 5], b"hand\0");
    let record = at.named_points + 40;
    assert_eq!(
        file[record..record + 16],
        [0, 16, 0, 16, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 255, 127]
    );
    let record = at.surfaces + 40;
    assert_eq!(
        file[record..record + 12],
        [220, 170, 140, 226, 210, 218, 1, 0, 0, 1, 0, 0]
    );
    assert_eq!(
        file[at.levels..at.levels + 16],
        [96, 0, 0, 0, 144, 0, 0, 0, 48, 0, 0, 0, 72, 0, 0, 0]
    );
    assert_eq!(
        file[at.poses..at.poses + 16],
        [0, 0, 0, 0, 0, 0, 255, 127, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    // West, down and south: 0, 3796, 300; full shade; faces south; surface 0; the
    // lower left corner of the picture.
    assert_eq!(
        file[at.points..at.points + 16],
        [0, 0, 212, 14, 44, 1, 255, 0, 0, 0, 127, 0, 0, 0, 255, 255]
    );
    assert_eq!(file[at.weights..at.weights + 8], [0, 1, 0, 0, 255, 0, 0, 0]);
    assert_eq!(
        file[at.corners..at.corners + 12],
        [0, 0, 1, 0, 2, 0, 0, 0, 2, 0, 3, 0]
    );
    assert_eq!(file.len(), at.corners + 2 * 216);

    let blades = blades_model().expect("blades");
    let at = places(blades.bytes()).surfaces;
    assert_eq!(&blades.bytes()[at..at + 12], b"grass_blade\0");
    assert_eq!(blades.bytes()[at + 47..at + 50], [0, 3, 1]);
    let sleeve = sleeve_model().expect("sleeve");
    let at = places(sleeve.bytes()).surfaces;
    assert_eq!(sleeve.bytes()[at + 46..at + 50], [2, 1, 1, 1]);
    assert_eq!(sleeve.bytes()[at + 52 + 47], 3);
}

type Change = (&'static str, ModelFault, fn(&mut Vec<u8>));

fn at(file: &[u8], block: fn(&Places) -> usize) -> usize {
    block(&places(file))
}

fn put(file: &mut [u8], place: usize, bytes: &[u8]) {
    file[place..place + bytes.len()].copy_from_slice(bytes);
}

/// Faults of the arm that leave its counts alone, so that two can be in one
/// file. In the order in which a reader looks.
#[allow(clippy::too_many_lines)] // A list.
fn faults() -> Vec<Change> {
    use ModelFault as F;
    vec![
        ("larger than 4 MiB", F::TooLarge, |file| {
            file.resize(MAXIMUM_MODEL_BYTES + 1, 0);
        }),
        ("63 bytes", F::NotAModel, |file| file.truncate(63)),
        ("other first bytes", F::NotAModel, |file| file[3] = b'E'),
        ("version 2", F::UnknownVersion, |file| file[4] = 2),
        ("version 257", F::UnknownVersion, |file| file[5] = 1),
        ("kind 3", F::BadHeader, |file| file[6] = 3),
        ("a coarse body", F::BadHeader, |file| file[7] = 11),
        ("a grid of 13", F::BadHeader, |file| file[7] = 13),
        ("an unknown age group", F::BadHeader, |file| file[30] = 3),
        ("three bones at least of two", F::BadHeader, |file| {
            file[31] = 3;
        }),
        ("no checksum", F::BadHeader, |file| file[32..64].fill(0)),
        ("a byte too many", F::WrongLength, |file| file.push(0)),
        ("another length", F::WrongLength, |file| file[8] ^= 4),
        ("a control character", F::BadText, |file| file[64] = 31),
        ("a delete character", F::BadText, |file| file[70] = 127),
        ("no UTF-8", F::BadText, |file| file[64] = 0xff),
        ("padding in the text", F::BadText, |file| {
            let end = at(file, |at| at.bones);
            file[end - 1] = 1;
        }),
        ("a bone in capitals", F::BadBone, |file| {
            let bone = at(file, |at| at.bones);
            file[bone] = b'U';
            seal(file);
        }),
        ("a bone twice", F::BadBone, |file| {
            let bone = at(file, |at| at.bones);
            file.copy_within(bone..bone + 40, bone + 48);
            seal(file);
        }),
        ("a bone that hangs on itself", F::BadBone, |file| {
            let bone = at(file, |at| at.bones);
            file[bone + 48 + 46] = 2;
        }),
        ("a first bone with a parent", F::BadBone, |file| {
            let bone = at(file, |at| at.bones);
            file[bone + 46] = 1;
        }),
        ("an unknown flag of a bone", F::BadBone, |file| {
            let bone = at(file, |at| at.bones);
            file[bone + 47] = 8;
        }),
        ("another place of a bone", F::BadSkeleton, |file| {
            let bone = at(file, |at| at.bones);
            file[bone + 40] ^= 1;
        }),
        ("another checksum", F::BadSkeleton, |file| file[63] ^= 1),
        ("a movement of nothing", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            file[movement] = 0;
        }),
        ("a movement twice", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            file.copy_within(movement..movement + 40, movement + 48);
        }),
        ("no time", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            put(file, movement + 40, &[0, 0]);
        }),
        ("60,001 ms", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            put(file, movement + 40, &60_001_u16.to_le_bytes());
        }),
        ("no poses", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            put(file, movement + 42, &[0, 0]);
            put(file, movement + 48 + 42, &[13, 0]);
        }),
        ("a pose too few", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            file[movement + 42] -= 1;
        }),
        ("another end", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            file[movement + 46] = 2;
        }),
        ("a spare byte of a movement", F::BadMovement, |file| {
            let movement = at(file, |at| at.movements);
            file[movement + 47] = 1;
        }),
        ("a named point with a space", F::BadNamedPoint, |file| {
            let point = at(file, |at| at.named_points);
            file[point + 1] = b' ';
        }),
        ("a point of bone 2", F::BadNamedPoint, |file| {
            let point = at(file, |at| at.named_points);
            file[point + 46] = 2;
        }),
        ("an unknown flag of a point", F::BadNamedPoint, |file| {
            let point = at(file, |at| at.named_points);
            file[point + 47] = 2;
        }),
        ("a point without a direction", F::BadNamedPoint, |file| {
            let point = at(file, |at| at.named_points);
            put(file, point + 48, &[0; 8]);
        }),
        ("a point turned by -32,768", F::BadNamedPoint, |file| {
            let point = at(file, |at| at.named_points);
            put(file, point + 48, &[0, 0, 0, 0, 0, 0, 0, 0x80]);
        }),
        ("a broken picture", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 5] = b'a';
        }),
        ("dye level 0 in red", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 43] = 0;
        }),
        ("dye level 0 in green", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 44] = 0;
        }),
        ("dye level 0 in blue", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 45] = 0;
        }),
        ("area 5", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 46] = 5;
        }),
        ("finish 6", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 47] = 6;
        }),
        ("an unknown flag", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 48] = 64;
        }),
        ("another unknown flag", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 48] = 32;
        }),
        (
            "directions from behind of one side",
            F::BadSurface,
            |file| {
                let surface = at(file, |at| at.surfaces);
                file[surface + 48] = 4;
            },
        ),
        ("cut out by nothing", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 48] = 2;
        }),
        ("repeat 0", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 49] = 0;
        }),
        ("a spare number of a surface", F::BadSurface, |file| {
            let surface = at(file, |at| at.surfaces);
            file[surface + 51] = 1;
        }),
        ("a level without points", F::BadLevel, |file| {
            let level = at(file, |at| at.levels);
            file[level] = 144;
            file[level + 8] = 0;
        }),
        ("a level without corners", F::BadLevel, |file| {
            let level = at(file, |at| at.levels);
            file[level + 4] = 216;
            file[level + 12] = 0;
        }),
        ("145 corners", F::BadLevel, |file| {
            let level = at(file, |at| at.levels);
            file[level + 4] = 145;
            file[level + 12] = 71;
        }),
        ("a point too many", F::BadLevel, |file| {
            let level = at(file, |at| at.levels);
            file[level] += 1;
        }),
        ("three corners too few", F::BadLevel, |file| {
            let level = at(file, |at| at.levels);
            file[level + 12] -= 3;
        }),
        ("more points than 32 bits", F::BadLevel, |file| {
            let level = at(file, |at| at.levels);
            // 96 + 48 again if the sum wrapped around.
            put(file, level, &[255, 255, 255, 255]);
            put(file, level + 8, &[145, 0, 0, 0]);
        }),
        ("a short turn", F::BadPose, |file| {
            let pose = at(file, |at| at.poses);
            put(file, pose + 6, &32_765_i16.to_le_bytes());
        }),
        ("a long turn", F::BadPose, |file| {
            let pose = at(file, |at| at.poses);
            // 32,767² + 256² is just above 32,768².
            put(file, pose, &256_i16.to_le_bytes());
        }),
        ("a turn of -32,768", F::BadPose, |file| {
            let pose = at(file, |at| at.poses);
            put(file, pose, &[0, 0, 0, 0x80, 0, 0, 0, 0]);
        }),
        ("a spare number of a pose", F::BadPose, |file| {
            let end = at(file, |at| at.points);
            file[end - 1] = 1;
        }),
        ("shade 256", F::BadPoint, |file| {
            let point = at(file, |at| at.points);
            put(file, point + 6, &[0, 1]);
        }),
        ("no direction", F::BadPoint, |file| {
            let point = at(file, |at| at.points);
            put(file, point + 8, &[0, 0, 0]);
        }),
        ("a point of surface 1", F::BadPoint, |file| {
            let point = at(file, |at| at.points);
            file[point + 11] = 1;
        }),
        ("bone 2 with no share", F::BadWeight, |file| {
            let weight = at(file, |at| at.weights);
            file[weight + 3] = 2;
        }),
        ("shares of 254", F::BadWeight, |file| {
            let weight = at(file, |at| at.weights);
            file[weight + 4] = 254;
        }),
        ("shares of 511", F::BadWeight, |file| {
            let weight = at(file, |at| at.weights);
            // 255 again if the sum wrapped around.
            put(file, weight + 4, &[255, 255, 1, 0]);
        }),
        ("a point of the next level", F::BadCorner, |file| {
            let corner = at(file, |at| at.corners);
            file[corner] = 96;
        }),
        ("a point of the level before", F::BadCorner, |file| {
            let corner = at(file, |at| at.corners);
            file[corner + 2 * 144] = 95;
        }),
        ("a point that is not there", F::BadCorner, |file| {
            let corner = at(file, |at| at.corners);
            put(file, corner, &[255, 255]);
        }),
    ]
}

#[test]
fn every_fault_has_its_name() {
    for (what, fault, change) in faults() {
        let mut file = arm();
        change(&mut file);
        assert_eq!(fault_of(&file), Some(fault), "{what}");
    }
}

#[test]
fn of_two_faults_the_first_is_reported() {
    let faults = faults();
    let mut pairs = 0;
    for (index, (what, first, change)) in faults.iter().enumerate() {
        for (other, second, later) in &faults[index + 1..] {
            if first == second {
                continue;
            }
            assert!(first < second, "{what} before {other}");
            let mut file = arm();
            // Blocks are found by the counts, which no fault changes. What makes
            // the file larger comes last.
            later(&mut file);
            change(&mut file);
            assert_eq!(fault_of(&file), Some(*first), "{what} and {other}");
            pairs += 1;
        }
    }
    assert!(pairs > 1_000);
}

#[test]
fn an_error_says_where_it_is() {
    let mut file = arm();
    let at = places(&file);
    file[at.weights + 8 * 5 + 4] ^= 1;
    file[at.weights + 8 * 9 + 4] ^= 1;
    let error = Model::read(&file).expect_err("two broken weights");
    assert_eq!(error.at, at.weights + 8 * 5);
    assert_eq!(
        error.to_string(),
        format!("model file: bad-weight at byte {}", error.at)
    );
}

#[test]
fn the_names_of_the_faults_are_those_of_the_page() {
    use ModelFault as F;
    let faults = [
        F::TooLarge,
        F::NotAModel,
        F::UnknownVersion,
        F::BadHeader,
        F::TooMany,
        F::WrongLength,
        F::BadText,
        F::BadBone,
        F::BadSkeleton,
        F::BadMovement,
        F::BadNamedPoint,
        F::BadSurface,
        F::BadLevel,
        F::BadPose,
        F::BadPoint,
        F::BadWeight,
        F::BadCorner,
        F::BadBlock,
        F::BadMoveBlock,
        F::BadLimbBlock,
        F::BadMarkBlock,
        F::BadHelpBlock,
        F::BadFleshBlock,
        F::BadClothBlock,
    ];
    let page = the_page();
    let table = page
        .split_once("| Error | When |")
        .and_then(|(_, rest)| rest.split_once("\n\n"))
        .expect("the table of errors")
        .0;
    let listed: Vec<&str> = table
        .lines()
        .filter_map(|line| line.strip_prefix("| `")?.split_once('`'))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(listed, faults.map(ModelFault::name));
    assert_eq!(F::WrongSkeleton.name(), "wrong-skeleton");
}

#[test]
fn each_kind_has_its_own_counts() {
    let [still, stairs, body, piece, _] = models();
    // Points, corners, poses, levels, surfaces, bones, movements.
    let set = |model: &Model, changes: &[(usize, u8)]| {
        let mut file = model.bytes().to_vec();
        for (place, byte) in changes {
            file[*place] = *byte;
        }
        fault_of(&file)
    };
    let bad = Some(ModelFault::BadHeader);
    for shaped in [&still, &body, &piece] {
        for (place, bytes) in [(12, 4), (16, 4), (22, 1), (23, 1)] {
            let none: Vec<_> = (place..place + bytes).map(|at| (at, 0)).collect();
            assert_eq!(set(shaped, &none), bad, "no count at {place}");
        }
    }
    for unmoved in [&still, &piece] {
        assert_eq!(set(unmoved, &[(20, 1)]), bad, "poses");
        assert_eq!(set(unmoved, &[(25, 1)]), bad, "movements");
    }
    assert_eq!(set(&still, &[(24, 1)]), bad, "bones of a still thing");
    assert_eq!(set(&still, &[(40, 1)]), bad, "checksum of a still thing");
    assert_eq!(set(&piece, &[(24, 0)]), bad, "a piece without bones");
    assert_eq!(set(&piece, &[(7, 11)]), bad, "a coarse piece");
    assert_eq!(set(&body, &[(24, 0)]), bad, "a body without bones");
    assert_eq!(set(&body, &[(20, 0)]), bad, "a body without poses");
    assert_eq!(set(&body, &[(25, 0)]), bad, "a body without movements");
    let none: Vec<_> = (32..64).map(|at| (at, 0)).collect();
    assert_eq!(set(&piece, &none), bad, "a piece that fits nothing");
    // A body can do without shapes of its own.
    let empty: Vec<_> = (12..20).chain(22..24).map(|at| (at, 0)).collect();
    // Then what is left of the file is too long to be right.
    assert!(set(&body, &empty).is_some_and(|fault| fault > ModelFault::WrongLength));
    assert_eq!(set(&still, &empty), bad);
    assert_eq!(set(&piece, &empty), bad);
    for grid in 0..=255 {
        let allowed = (8..=12).contains(&grid);
        assert_eq!(set(&stairs, &[(7, grid)]), if allowed { None } else { bad });
    }
}

#[test]
fn a_body_can_have_no_shapes() {
    let mut parts = arm_model().expect("arm").parts();
    parts.levels.clear();
    parts.surfaces.clear();
    parts.points.clear();
    parts.weights.clear();
    parts.corners.clear();
    let body = Model::make(&parts).expect("bones alone");
    let matrices = body.matrices(0).expect("a pose");
    assert_eq!(body.bounds(&matrices), None);
    assert_eq!(body.skeleton(), arm_model().expect("arm").skeleton());
    assert_eq!(sleeve_model().expect("sleeve").fits(&body), Ok(()));
}

/// A still thing with so many surfaces, levels, points and triangles.
fn heap(surfaces: usize, levels: usize, points: usize, triangles: usize) -> ModelParts {
    let mut parts = box_model().expect("box").parts();
    let count = |count: usize| u32::try_from(count).expect("a small count");
    parts.surfaces = vec![parts.surfaces[0].clone(); surfaces];
    let mut corners = vec![0; surfaces];
    corners[0] = 3;
    parts.levels = vec![
        ModelLevel {
            points: 1,
            corners: corners.clone(),
        };
        levels
    ];
    corners[0] = count(3 * (triangles - (levels - 1)));
    parts.levels[0] = ModelLevel {
        points: count(points - (levels - 1)),
        corners: corners.clone(),
    };
    parts.points = vec![parts.points[0]; points];
    let last = u16::try_from(points - levels).expect("a small number");
    parts.corners = vec![last; 3 * (triangles - (levels - 1))];
    for level in 1..levels {
        parts
            .corners
            .extend([last + u16::try_from(level).expect("a level"); 3]);
    }
    parts
}

#[test]
fn a_model_may_reach_its_limits_and_not_go_beyond() {
    let too_many = Some(ModelFault::TooMany);
    let named = |number: usize| NamedPoint {
        name: format!("p{number}"),
        place: [0; 3],
        bone: 0,
        mirrored: false,
        turn: UNTURNED,
    };
    let mut full = heap(16, 3, 65_535, 131_072);
    full.named_points = (0..64).map(named).collect();
    let full = Model::make(&full).expect("the limits are allowed");
    assert_eq!(full.corners().max(), Some(65_534));
    for (place, bytes) in [
        (12, 65_536_u32.to_le_bytes()),
        (16, 393_217_u32.to_le_bytes()),
    ] {
        let mut file = full.bytes().to_vec();
        put(&mut file, place, &bytes);
        assert_eq!(fault_of(&file), too_many, "the count at {place}");
        put(&mut file, place, &[255; 4]);
        assert_eq!(fault_of(&file), too_many, "the count at {place}");
    }
    for (place, count) in [(22, 4), (23, 17), (26, 65)] {
        let mut file = full.bytes().to_vec();
        file[place] = count;
        assert_eq!(fault_of(&file), too_many, "the count at {place}");
    }

    let mut parts = arm_model().expect("arm").parts();
    let bone = |number: usize| ModelBone {
        name: format!("b{number}"),
        ..ModelBone::default()
    };
    let still = parts.poses[0];
    parts.bones = (0..128).map(bone).collect();
    parts.movements.truncate(1);
    parts.movements[0].poses = 1;
    parts.poses = vec![still; 128];
    let many_bones = Model::make(&parts).expect("128 bones");
    parts.bones.truncate(2);
    let movement = parts.movements[0].clone();
    parts.movements = (0..64)
        .map(|number| Movement {
            name: format!("m{number}"),
            poses: 32,
            ..movement.clone()
        })
        .collect();
    parts.poses = vec![still; 2 * 2_048];
    let moving = Model::make(&parts).expect("64 movements and 2,048 poses");
    for (model, place, bytes) in [
        (&many_bones, 24, &[129][..]),
        (&moving, 25, &[65]),
        (&moving, 20, &2_049_u16.to_le_bytes()),
    ] {
        let mut file = model.bytes().to_vec();
        put(&mut file, place, bytes);
        assert_eq!(fault_of(&file), too_many, "the count at {place}");
    }
}

#[test]
fn a_file_of_exactly_4_mib_is_not_too_large() {
    let mut file = arm();
    file.resize(MAXIMUM_MODEL_BYTES, 0);
    assert_eq!(fault_of(&file), Some(ModelFault::WrongLength));
}

#[test]
fn surfaces_keep_their_flags() {
    let mut parts = blades_model().expect("blades").parts();
    let offset = Model::make(&parts)
        .expect("blades")
        .bytes()
        .windows(11)
        .position(|bytes| bytes == b"grass_blade")
        .map(|at| at + 48);
    for (flags, [both, cut, keeps, clothes]) in [
        (0, [false; 4]),
        (1, [true, false, false, false]),
        (2, [false, true, false, false]),
        (5, [true, false, true, false]),
        (16, [false, false, false, true]),
        (23, [true; 4]),
        // With cover, which is not among the four.
        (31, [true; 4]),
    ] {
        let surface = &mut parts.surfaces[0];
        (surface.cover, surface.glow) = (flags == 31, flags * 3);
        (surface.both_sides, surface.cut_out) = (both, cut);
        (surface.keeps_facing, surface.clothes) = (keeps, clothes);
        let model = Model::make(&parts).expect("a model");
        assert_eq!(model.surfaces(), parts.surfaces);
        assert_eq!(offset.map(|at| model.bytes()[at]), Some(flags));
        assert_eq!(offset.map(|at| model.bytes()[at + 2]), Some(flags * 3));
    }
    parts.surfaces[0].both_sides = false;
    let fault = Model::make(&parts).expect_err("one side").fault;
    assert_eq!(fault, ModelFault::BadSurface);
}

#[test]
fn names_have_the_letters_of_identifiers() {
    let named = |name: &str| {
        let mut parts = blades_model().expect("blades").parts();
        parts.surfaces[0].picture = Some(name.to_owned());
        // Cut out by no picture would be a fault of its own.
        parts.surfaces[0].cut_out = false;
        Model::make(&parts).map(|model| model.surfaces()[0].picture.clone())
    };
    let longest = "a".repeat(40);
    for name in ["bench-oak", "bench_oak.2", "9", "_old", "a..b", &longest] {
        assert_eq!(named(name), Ok(Some(name.to_owned())));
    }
    let long = "a".repeat(41);
    for name in [
        "", ".", "-a", "..", "Oak", "a b", "ä", "a/b", "a\0b", "a\0", "\0", &long,
    ] {
        let fault = named(name).expect_err(name).fault;
        assert_eq!(fault, ModelFault::BadSurface, "{name}");
    }
    let mut parts = box_model().expect("box").parts();
    parts.named_points.push(parts.named_points[0].clone());
    let fault = Model::make(&parts).expect_err("a point twice").fault;
    assert_eq!(fault, ModelFault::BadNamedPoint);
    parts.named_points.truncate(1);
    parts.named_points[0].bone = 1;
    let fault = Model::make(&parts).expect_err("a bone").fault;
    assert_eq!(fault, ModelFault::BadNamedPoint);
    parts.named_points[0].bone = 0;
    parts.named_points[0].name = "lid\0".to_owned();
    let fault = Model::make(&parts).expect_err("a zero").fault;
    assert_eq!(fault, ModelFault::BadNamedPoint);
}

#[test]
fn credits_are_checked() {
    let with = |change: fn(&mut ModelParts)| {
        let mut parts = box_model().expect("box").parts();
        change(&mut parts);
        Model::make(&parts).map_err(|error| error.fault)
    };
    let bad = Some(ModelFault::BadText);
    assert_eq!(with(|parts| parts.license.clear()).err(), bad);
    assert_eq!(with(|parts| parts.author.clear()).err(), bad);
    assert_eq!(with(|parts| parts.source.clear()).err(), bad);
    assert_eq!(with(|parts| parts.source.push('\n')).err(), bad);
    assert_eq!(with(|parts| parts.source = "a".repeat(256)).err(), bad);
    let model = with(|parts| parts.author = "é".repeat(127) + "!").expect("255 bytes");
    assert_eq!(model.author().len(), 255);
}

#[test]
fn a_corner_belongs_to_its_surface() {
    let stairs = stairs_model().expect("stairs");
    let at = places(stairs.bytes());
    let mut file = stairs.bytes().to_vec();
    // The first block of the second surface has the points from 24.
    file[at.corners] = 24;
    assert_eq!(fault_of(&file), Some(ModelFault::BadCorner));
    // An uneven number of triangles ends with padding.
    let mut parts = stairs.parts();
    parts.corners.truncate(parts.corners.len() - 3);
    parts.levels[1].corners[0] -= 3;
    let mut file = Model::make(&parts).expect("a side less").bytes().to_vec();
    assert_eq!(file.len(), at.corners + 2 * parts.corners.len() + 2);
    *file.last_mut().expect("padding") = 1;
    assert_eq!(fault_of(&file), Some(ModelFault::BadCorner));
}

#[test]
fn parts_that_do_not_fit_together_are_refused() {
    use ModelFault as F;
    let with = |change: fn(&mut ModelParts)| {
        let mut parts = arm_model().expect("arm").parts();
        change(&mut parts);
        Model::make(&parts).err().map(|error| error.fault)
    };
    assert_eq!(with(|parts| parts.poses.truncate(3)), Some(F::BadPose));
    assert_eq!(with(|parts| parts.weights.truncate(3)), Some(F::BadWeight));
    assert_eq!(
        with(|parts| parts.levels[1].corners.clear()),
        Some(F::BadLevel)
    );
    assert_eq!(
        with(|parts| parts.kind = ModelKind::Piece),
        Some(F::BadBone)
    );
    let mut parts = box_model().expect("box").parts();
    parts.named_points = vec![parts.named_points[0].clone(); 256];
    let fault = Model::make(&parts).expect_err("256 points").fault;
    assert_eq!(fault, F::TooMany);
}

/// Reads everything there is and makes the file again.
fn use_up(model: &Model) {
    assert_eq!(
        Model::make(&model.parts()).expect("it was read").bytes(),
        model.bytes(),
        "a file can be written in one way only"
    );
    let bones = usize::from(model.skeleton_bones());
    let still = vec![[[1.0, 0.0, 0.0, 0.0]; 3]; bones];
    let own = |pose| model.matrices(pose).unwrap_or_else(|| still.clone());
    for matrices in [own(0), own(model.pose_count().saturating_sub(1))] {
        assert!(
            matrices
                .as_flattened()
                .as_flattened()
                .iter()
                .all(|v| v.is_finite())
        );
        for point in 0..model.point_count() {
            assert!(model.place(&matrices, point).is_some());
            assert!(model.facing(&matrices, point).is_some());
        }
        let _ = model.bounds(&matrices);
        for point in model.named_points() {
            let matrix = model.named_matrix(&matrices, &point.name).expect("a point");
            let place = matrix.map(|[_, _, _, place]| place);
            assert_eq!(model.named_place(&matrices, &point.name), Some(place));
        }
    }
    for movement in model.movements() {
        assert!(movement.pose_at(u64::MAX) < movement.poses);
        assert!(
            movement
                .pose_after(i64::MIN)
                .is_none_or(|pose| pose < movement.poses)
        );
    }
}

#[test]
fn damaged_files_never_panic() {
    let mut state = 0x9e37_79b9_u32;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        usize::try_from(state).expect("32 bits") % below
    };
    let mut read = 0;
    for model in models().into_iter().chain(figures()) {
        use_up(&model);
        for length in 0..model.bytes().len() {
            assert!(Model::read(&model.bytes()[..length]).is_err());
        }
        let front = places(model.bytes()).points;
        let blocks = blocks_at(model.bytes());
        // Figures are large, and a file without blocks has only its few records to break.
        let rounds = if blocks < model.bytes().len() {
            1_500
        } else {
            6_000
        };
        for round in 0..rounds {
            let mut file = model.bytes().to_vec();
            // Mostly where counts, names and records are.
            let reach = if round % 3 == 0 { file.len() } else { front };
            for _ in 0..=random(3) {
                let place = if round % 3 == 1 && blocks < file.len() {
                    blocks + random(file.len() - blocks)
                } else {
                    random(reach)
                };
                file[place] = match random(4) {
                    0 => 0,
                    1 => 255,
                    2 => file[place] ^ 1 << random(8),
                    _ => u8::try_from(random(256)).expect("a byte"),
                };
            }
            if file[6] == 1 && random(2) == 0 && places(&file).movements <= file.len() {
                seal(&mut file);
            }
            if let Ok(model) = Model::read(&file) {
                use_up(&model);
                read += 1;
            }
        }
    }
    assert!(read > 1_000, "{read} damaged files could still be read");
}

#[test]
fn a_piece_fits_the_skeleton_it_was_made_for() {
    let [still, _, arm, sleeve, _] = models();
    assert_eq!(sleeve.fits(&arm), Ok(()));
    let mut parts = arm.parts();
    // One bone a 4,096th of a tile side farther along is another skeleton.
    parts.bones[1].place[0] += 1;
    let other = Model::make(&parts).expect("another arm");
    // New movements and shapes are not.
    let mut parts = arm.parts();
    parts.movements[0].millis = 900;
    parts.surfaces[0].color = [1, 2, 3];
    let changed = Model::make(&parts).expect("the arm, changed");
    assert_eq!(sleeve.fits(&changed), Ok(()));
    let mut parts = sleeve.parts();
    parts.skeleton_bones = 3;
    let more = Model::make(&parts).expect("a sleeve for three bones");
    for (piece, body) in [
        (&sleeve, &other),
        (&more, &arm),
        (&arm, &arm),
        (&sleeve, &sleeve),
        (&still, &arm),
        (&still, &still),
    ] {
        let error = piece.fits(body).expect_err("it does not fit");
        assert_eq!(error.fault, ModelFault::WrongSkeleton);
    }
}

#[test]
fn a_person_has_an_age_group() {
    let [still, _, arm, sleeve, _] = models();
    for group in AgeGroup::ALL {
        let made = |model: &Model| {
            let mut parts = model.parts();
            parts.age_group = group;
            Model::make(&parts)
        };
        let (body, piece) = (made(&arm).expect("a body"), made(&sleeve).expect("a piece"));
        for (model, before) in [(&body, &arm), (&piece, &sleeve)] {
            let mut bytes = before.bytes().to_vec();
            bytes[30] = group.number();
            assert_eq!(model.bytes(), bytes);
            assert_eq!((model.age_group(), model.parts().age_group), (group, group));
        }
        assert_eq!(piece.fits(&body), Ok(()));
        if group == AgeGroup::Adult {
            assert_eq!(made(&still).map(|model| model.age_group()), Ok(group));
            continue;
        }
        let refused = [
            (piece.fits(&arm), ModelFault::WrongSkeleton),
            (sleeve.fits(&body), ModelFault::WrongSkeleton),
            (made(&still).map(|_| ()), ModelFault::BadHeader),
        ];
        for (result, fault) in refused {
            assert_eq!(result.expect_err("another age").fault, fault);
        }
    }
}

fn movement(millis: u16, poses: u16, stride: u16, stops: bool) -> Movement {
    Movement {
        name: "walk".to_owned(),
        millis,
        poses,
        stride,
        stops,
    }
}

#[test]
fn time_and_way_choose_the_pose() {
    let round = movement(1_333, 16, 300, false);
    for (millis, pose) in [
        (0, 0),
        (83, 0),
        (84, 1),
        (1_249, 14),
        (1_250, 15),
        (1_332, 15),
        (1_333, 0),
        (1_333 * 7 + 84, 1),
        (u64::MAX, 8),
    ] {
        assert_eq!(round.pose_at(millis), pose, "after {millis} ms");
    }
    for (way, pose) in [
        (0, Some(0)),
        (18, Some(0)),
        (19, Some(1)),
        (299, Some(15)),
        (300, Some(0)),
        (-1, Some(15)),
        (-300, Some(0)),
        (-301, Some(15)),
        (i64::MAX, Some(0)),
        (i64::MIN, Some(15)),
    ] {
        assert_eq!(round.pose_after(way), pose, "after {way} steps");
    }
    let once = movement(1_000, 5, 0, true);
    for (millis, pose) in [
        (0, 0),
        (199, 0),
        (200, 1),
        (999, 4),
        (1_000, 4),
        (u64::MAX, 4),
    ] {
        assert_eq!(once.pose_at(millis), pose, "after {millis} ms");
    }
    assert_eq!(once.pose_after(5), None);
    let leap = movement(1_000, 5, 100, true);
    assert_eq!(leap.pose_after(99), Some(4));
    assert_eq!(leap.pose_after(100), Some(4));
    assert_eq!(leap.pose_after(-50), Some(0));
    assert_eq!(
        movement(60_000, 2_048, 65_535, false).pose_at(59_999),
        2_047
    );
}

fn bits<const N: usize>(row: [f32; N]) -> [u32; N] {
    row.map(f32::to_bits)
}

/// The arm in the one pose of the page's example, its first point held as there.
fn example() -> ModelParts {
    let mut parts = arm_model().expect("arm").parts();
    parts.movements.truncate(1);
    parts.movements[0].poses = 1;
    parts.poses = vec![
        BonePose {
            turn: [9_000, -12_000, 15_000, 24_974],
            shift: [1_024, -512, 300],
        },
        BonePose {
            turn: [0, 23_170, 0, 23_170],
            shift: [0; 3],
        },
    ];
    parts.points[0] = ModelPoint {
        place: [1_000, 2_000, -300],
        facing: [100, 0, -50],
        ..parts.points[0]
    };
    parts.weights[0] = PointWeights {
        bones: [0, 1, 0, 0],
        shares: [200, 55, 0, 0],
    };
    parts
}

#[test]
fn the_example_of_the_page_has_its_bits() {
    let model = Model::make(&example()).expect("the example");
    let matrices = model.matrices(0).expect("the pose");
    assert_eq!(
        matrices[0].map(bits),
        [
            [0x3ea0_14a8, 0xbf66_229c, 0xbe9d_1092, 0x3e80_0000],
            [0x3efe_44d4, 0x3edc_2a1b, 0xbf41_03ce, 0xbe00_0000],
            [0x3f4f_4889, 0x3daa_c679, 0x3f14_b521, 0x3d96_0000],
        ]
    );
    let (none, one) = (0, 0x3f80_0000);
    assert_eq!(
        matrices[1].map(bits),
        [
            [none, none, one, none],
            [none, one, none, none],
            [0xbf80_0000, none, none, none],
        ]
    );
    let place = model.place(&matrices, 0).expect("the point");
    assert_eq!(bits(place), [0xbdb1_2781, 0x3e9e_e78c, 0x3e22_3288]);
    let page = the_page();
    for bits in [bits(place)[0], bits(place)[2], 0x3f4f_4889] {
        assert!(
            page.contains(&format!("{bits:08x}")),
            "{bits:08x} is not on the page"
        );
    }
    // A direction turns and does not move.
    let facing = model.facing(&matrices, 0).expect("the direction");
    let wanted = [
        (200.0 * (31.265_759 + 15.338_353) - 55.0 * 50.0) / 255.0,
        200.0 * (49.661_89 + 37.698_215) / 255.0,
        (200.0 * (80.970_055 - 29.044_44) - 55.0 * 100.0) / 255.0,
    ];
    for (part, wanted) in facing.into_iter().zip(wanted) {
        assert!((part - wanted).abs() < 1e-4, "{part} is not {wanted}");
    }
}

/// Two points whose last bit shows a sum that a compiler joined with its product
/// (the first) or bones taken in another order (the second). The bits were worked
/// out from the page by another program.
#[test]
fn sums_are_neither_joined_nor_reordered() {
    let last = [0, 0, 0, 32_767];
    for (turns, shift, place, wanted) in [
        (
            [[9, -39, -32, 32_767], [39, 9, 32_767, 32], last],
            [22_321, -16_924, -29_983],
            [-22_321, 16_924, 29_983],
            [0, 0, 0x40e8_fb6f],
        ),
        (
            [
                [20, -26, 15, 32_767],
                [26, 20, 32_767, -15],
                [-17, 14, -32, 32_767],
            ],
            [22_214, 0, 0],
            [-22_238, 4_764, 17_125],
            [0x3189_42d6, 0x3b97_60e2, 0x4085_8f4a],
        ),
    ] {
        let mut parts = example();
        parts.bones.push(ModelBone {
            name: "third".to_owned(),
            ..ModelBone::default()
        });
        parts.poses = turns
            .into_iter()
            .zip([[0; 3], [0; 3], shift])
            .map(|(turn, shift)| BonePose { turn, shift })
            .collect();
        parts.points[0].place = place;
        parts.weights[0] = PointWeights {
            bones: [0, 1, 2, 0],
            shares: [127, 127, 1, 0],
        };
        let model = Model::make(&parts).expect("three bones");
        let matrices = model.matrices(0).expect("the pose");
        assert_eq!(model.place(&matrices, 0).map(bits), Some(wanted));
    }
}

/// The numbers of a turn at which a matrix comes nearest to the end of 32 bits.
#[test]
fn the_largest_turns_fit_into_32_bits() {
    let mut parts = example();
    for turn in [
        [0, 32_767, 255, 0],
        [32_767, 0, 0, -255],
        [-32_767, -255, 0, 0],
        [23_170, 0, 0, 23_170],
    ] {
        parts.poses[0].turn = turn;
        let model = Model::make(&parts).expect("a turn of the right length");
        let matrices = model.matrices(0).expect("the pose");
        for row in matrices[0] {
            let length: f32 = row[..3].iter().map(|part| part * part).sum();
            assert!((length - 1.0).abs() < 1e-6);
        }
    }
    for turn in [[i16::MIN, 0, 0, 0], [0, 0, i16::MIN, 0], [0; 4]] {
        parts.poses[0].turn = turn;
        let fault = Model::make(&parts).expect_err("no such turn").fault;
        assert_eq!(fault, ModelFault::BadPose, "{turn:?}");
    }
    // The first length allowed and the last, and those beside them.
    for (turn, allowed) in [
        ([0, 0, 0, 32_766], true),
        ([0, 0, 0, 32_765], false),
        ([0, 0, 255, 32_767], true),
        ([0, 22, 255, 32_767], true),
        ([0, 23, 255, 32_767], false),
    ] {
        parts.poses[0].turn = turn;
        assert_eq!(Model::make(&parts).is_ok(), allowed, "{turn:?}");
    }
}

fn near(left: [f32; 3], right: [f32; 3]) -> bool {
    left.into_iter()
        .zip(right)
        .all(|(left, right)| (left - right).abs() < 0.001)
}

#[test]
fn the_arm_bends_at_its_elbow() {
    let (arm, sleeve) = (arm_model().expect("arm"), sleeve_model().expect("sleeve"));
    // The fifth pose turns by twice the angle whose tangent is a half.
    let matrices = arm.matrices(4).expect("a pose");
    let hand = arm.named_place(&matrices, "hand").expect("hand");
    assert!(
        near(hand, [0.5 + 0.5 * 0.6, 1.0 + 0.5 * 0.8, 0.0]),
        "{hand:?}"
    );
    let along = (3_500.0 - 2_048.0) / 4_096.0;
    let cuff = sleeve.named_place(&matrices, "cuff").expect("cuff");
    assert!(
        near(cuff, [0.5 + along * 0.6, 1.0 + along * 0.8, 0.0]),
        "{cuff:?}"
    );
    // Points at the elbow stay between both bones, those above it do not move.
    let shoulder = arm.place(&matrices, 0).expect("a point");
    assert!(near(shoulder, [0.0, 3_796.0 / 4_096.0, 300.0 / 4_096.0]));
    assert_eq!(arm.place(&[], 0), None);
    assert_eq!(arm.place(&matrices[..1], arm.point_count() - 1), None);
    assert_eq!(arm.named_place(&matrices, "foot"), None);
    assert_eq!(arm.named_place(&matrices[..1], "hand"), None);
    assert_eq!(arm.facing(&[], 0), None);
    assert_eq!(arm.bounds(&matrices[..1]), None);
    assert_eq!(arm.matrices(arm.pose_count()), None);
}

#[test]
fn a_still_thing_stands_where_its_numbers_say() {
    let stairs = stairs_model().expect("stairs");
    assert_eq!(stairs.place(&[], 0), Some([-0.5, 0.0, 0.5]));
    assert_eq!(stairs.facing(&[], 0), Some([0.0, 0.0, 127.0]));
    let around = stairs.bounds(&[]).expect("a box");
    assert_eq!(
        (around.low, around.high),
        ([-0.5, 0.0, -0.5], [0.5, 0.75, 0.5])
    );
    assert!(stairs.matrices(0).is_none());
    let lid = box_model().expect("box").named_place(&[], "lid");
    assert_eq!(lid, Some([0.0, 0.5, 0.0]));
}

#[test]
fn the_box_holds_the_model_in_every_pose() {
    let (arm, sleeve) = (arm_model().expect("arm"), sleeve_model().expect("sleeve"));
    for matrices in (0..arm.pose_count()).filter_map(|pose| arm.matrices(pose)) {
        for model in [&arm, &sleeve] {
            let around = model.bounds(&matrices).expect("a box");
            let mut reached = [false; 2];
            for place in (0..model.point_count()).filter_map(|at| model.place(&matrices, at)) {
                for (axis, part) in place.into_iter().enumerate() {
                    assert!(part >= around.low[axis] - 1e-6 && part <= around.high[axis] + 1e-6);
                }
                reached[0] |= (place[1] - around.low[1]).abs() < 0.01;
                reached[1] |= (place[2] - around.high[2]).abs() < 0.01;
            }
            assert_eq!(reached, [true; 2], "the box is much too large");
        }
    }
    // A bone that only shares a point counts as well.
    let mut parts = arm.parts();
    for held in &mut parts.weights {
        held.shares = [254, 1, 0, 0];
    }
    let shared = Model::make(&parts).expect("a shared arm");
    assert_eq!(shared.boxes()[0], shared.boxes()[1]);
}

#[test]
fn fronts_run_counterclockwise() {
    for model in models().into_iter().chain(figures()) {
        let corners: Vec<u16> = model.corners().collect();
        for triangle in corners.chunks_exact(3) {
            let place = |corner: usize| {
                let point = model.point(usize::from(triangle[corner]));
                point.expect("a point").place.map(f64::from)
            };
            let edge = |to: usize| -> [f64; 3] {
                std::array::from_fn(|axis| place(to)[axis] - place(0)[axis])
            };
            let (first, second) = (edge(1), edge(2));
            let front = [
                first[1] * second[2] - first[2] * second[1],
                first[2] * second[0] - first[0] * second[2],
                first[0] * second[1] - first[1] * second[0],
            ];
            let facing = model
                .point(usize::from(triangle[0]))
                .expect("a point")
                .facing;
            let along: f64 = front
                .into_iter()
                .zip(facing)
                .map(|(part, facing)| part * f64::from(facing))
                .sum();
            assert!(along > 0.0);
        }
    }
}

#[test]
fn poses_have_the_same_bits_everywhere() {
    let digest = model_probe_digest()
        .0
        .iter()
        .fold(String::new(), |mut text, byte| {
            use std::fmt::Write as _;
            let _ = write!(text, "{byte:02x}");
            text
        });
    assert_eq!(digest, PROBE);
}

#[test]
fn levels_and_surfaces_lie_one_after_another() {
    let stairs = stairs_model().expect("stairs");
    let corners: Vec<usize> = stairs.corners().map(usize::from).collect();
    let mut start = 0;
    let mut points: Range<usize> = 0..0;
    for level in stairs.levels() {
        points = points.end..points.end + usize::try_from(level.points).expect("a count");
        for (surface, count) in level.corners.iter().enumerate() {
            let end = start + usize::try_from(*count).expect("a count");
            for corner in &corners[start..end] {
                assert!(points.contains(corner));
                let point = stairs.point(*corner).expect("a point");
                assert_eq!(usize::from(point.surface), surface);
            }
            start = end;
        }
    }
    assert_eq!((start, points.end), (corners.len(), stairs.point_count()));
    assert_eq!(stairs.levels()[1].corners, [36, 0]);
}

/// Where the named blocks begin.
fn blocks_at(file: &[u8]) -> usize {
    let corners = usize::from(file[16]) + 256 * usize::from(file[17]);
    (places(file).corners + 2 * corners).next_multiple_of(4)
}

/// Where the data of a named block begins, and how long it is.
fn block(file: &[u8], name: &[u8]) -> Range<usize> {
    let mut at = blocks_at(file);
    loop {
        let length = usize::from(file[at + 4]) + 256 * usize::from(file[at + 5]);
        if file[at..at + 4] == *name {
            return at + 8..at + 8 + length;
        }
        at += 8 + length.next_multiple_of(4);
    }
}

fn set(file: &mut [u8], name: &[u8], place: usize, bytes: &[u8]) {
    let start = block(file, name).start;
    put(file, start + place, bytes);
}

/// Bones and named points of the creature by their names.
fn bone(name: &str) -> u8 {
    let creature = creature_model().expect("the creature");
    let found = creature.bones().iter().position(|bone| bone.name == name);
    u8::try_from(found.expect(name)).expect("a small number")
}

/// Faults of the creature's blocks, in the order in which a reader looks.
#[allow(clippy::too_many_lines)] // A list.
fn block_faults() -> Vec<Change> {
    use ModelFault as F;
    // The second chain of three and the first link of all.
    const CHAIN: usize = 8 + 12;
    const LINK: usize = 8 + 3 * 12;
    vec![
        ("small letters", F::BadBlock, |file| {
            let at = blocks_at(file);
            file[at] = b'm';
        }),
        ("a length beyond the file", F::BadBlock, |file| {
            let at = blocks_at(file);
            put(file, at + 4, &[255; 4]);
        }),
        ("a block twice", F::BadBlock, |file| {
            let at = block(file, b"FLSH").start - 8;
            put(file, at, b"HELP");
        }),
        ("padding of a block", F::BadBlock, |file| {
            // 27 bones, so one byte is left.
            let end = block(file, b"HELP").end;
            file[end] = 1;
        }),
        ("a record of MOVE too few", F::BadMoveBlock, |file| {
            let at = block(file, b"MOVE").start;
            // The other record becomes a block that nobody knows.
            put(file, at - 4, &[12, 0, 0, 0]);
            put(file, at + 12, b"XXXX\x04\0\0\0");
        }),
        ("an unknown flag of a movement", F::BadMoveBlock, |file| {
            set(file, b"MOVE", 4, &[8]);
        }),
        ("a shortest round above the longest", F::BadMoveBlock, |f| {
            set(f, b"MOVE", 12 + 6, &[2, 0, 1, 0]);
        }),
        ("a longest round alone", F::BadMoveBlock, |file| {
            set(file, b"MOVE", 12 + 6, &[0, 0, 1, 0]);
        }),
        ("a round above a minute", F::BadMoveBlock, |file| {
            set(file, b"MOVE", 12 + 8, &60_001_u16.to_le_bytes());
        }),
        ("a spare number of a movement", F::BadMoveBlock, |file| {
            set(file, b"MOVE", 11, &[1]);
        }),
        ("an unknown kind of limb", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 0, &[2]);
        }),
        (
            "a trunk that it does not hang on",
            F::BadLimbBlock,
            |file| {
                set(file, b"LIMB", 1, &[bone("neck")]);
            },
        ),
        ("an upper bone below the lower", F::BadLimbBlock, |file| {
            let (upper, lower) = (bone("fore_upper_l"), bone("fore_lower_l"));
            set(file, b"LIMB", 2, &[lower, upper]);
        }),
        ("a bone of two limbs", F::BadLimbBlock, |file| {
            let end = bone("fore_hoof_l");
            set(file, b"LIMB", 24 + 5, &[end]);
        }),
        ("a limb on a limb", F::BadLimbBlock, |file| {
            let bones = ["fore_upper_l", "fore_knee_l"].map(bone);
            set(file, b"LIMB", 24 + 1, &bones);
        }),
        ("a third bone on another leg", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 4, &[bone("hind_hock_l") + 1]);
        }),
        ("an end that is not there", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 5, &[200]);
        }),
        ("a tip that is not there", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 6, &[255]);
        }),
        ("no hinge", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 7, &[0; 3]);
        }),
        ("a least bend above the most", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 10, &[121]);
        }),
        ("a bend of 181 degrees", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 11, &[181]);
        }),
        ("an end turned by 181 degrees", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 12, &[181]);
        }),
        ("a turn of a tip that is not there", F::BadLimbBlock, |f| {
            set(f, b"LIMB", 13, &[1]);
        }),
        ("a heel of another leg", F::BadLimbBlock, |file| {
            // The saddle is point 0, and the second foreleg has point 2.
            set(file, b"LIMB", 14, &[3]);
        }),
        ("a ball that is not there", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 15, &[60]);
        }),
        ("a toe at the chest", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 16, &[1]);
        }),
        ("an arm with a sole", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 0, &[1]);
        }),
        ("a spare byte of a limb", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 17, &[1]);
        }),
        ("led up by more than itself", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 18, &4_097_u16.to_le_bytes());
        }),
        ("led down by more than itself", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 20, &4_097_u16.to_le_bytes());
        }),
        ("a spare number of a limb", F::BadLimbBlock, |file| {
            set(file, b"LIMB", 23, &[1]);
        }),
        ("a fifth leg on the ground", F::BadMarkBlock, |file| {
            set(file, b"MARK", 1, &[1]);
        }),
        ("a helper of itself", F::BadHelpBlock, |file| {
            let knee = bone("fore_knee_l");
            set(file, b"HELP", knee.into(), &[knee + 1]);
        }),
        ("a helper beside its place", F::BadHelpBlock, |file| {
            let knee = bone("fore_knee_l");
            set(file, b"HELP", knee.into(), &[bone("fore_lower_r") + 1]);
        }),
        ("a helper of a helper", F::BadHelpBlock, |file| {
            let (knee, lower) = (bone("fore_knee_l"), bone("fore_lower_l"));
            set(file, b"HELP", lower.into(), &[knee + 1]);
        }),
        ("a helper of nobody", F::BadHelpBlock, |file| {
            set(file, b"HELP", 0, &[255]);
        }),
        ("a spare byte of the cloth", F::BadClothBlock, |file| {
            set(file, b"CLTH", 1, &[1]);
        }),
        ("a spare number of the cloth", F::BadClothBlock, |file| {
            set(file, b"CLTH", 7, &[1]);
        }),
        ("a chain too few", F::BadClothBlock, |file| {
            set(file, b"CLTH", 0, &[2]);
        }),
        ("255 chains", F::BadClothBlock, |file| {
            set(file, b"CLTH", 0, &[255]);
        }),
        ("a chain on a bone of cloth", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN, &[bone("tail_1")]);
        }),
        ("a chain on another bone", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN, &[bone("head")]);
        }),
        ("a chain without links", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN + 1, &[0, 0]);
            set(file, b"CLTH", CHAIN + 12 + 1, &[4]);
        }),
        ("a chain of seven links", F::BadClothBlock, |file| {
            set(file, b"CLTH", 8 + 1, &[7]);
        }),
        ("an unknown flag of a chain", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN + 2, &[8]);
        }),
        ("a chain beside itself", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN + 3, &[2]);
        }),
        ("a chain beside none", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN + 3, &[4]);
        }),
        ("a spare number of a chain", F::BadClothBlock, |file| {
            set(file, b"CLTH", CHAIN + 10, &[1]);
        }),
        ("a link without length", F::BadClothBlock, |file| {
            let start = block(file, b"CLTH").start;
            file.copy_within(start + 8 + 4..start + 8 + 10, start + LINK);
        }),
        ("a knot far from its place", F::BadClothBlock, |file| {
            set(file, b"CLTH", LINK + 6, &4_000_u16.to_le_bytes());
        }),
        ("a spring without a number", F::BadClothBlock, |file| {
            set(file, b"CLTH", LINK + 8, &f32::NAN.to_le_bytes());
        }),
        ("a spring without an end", F::BadClothBlock, |file| {
            set(file, b"CLTH", LINK + 12, &f32::INFINITY.to_le_bytes());
        }),
        ("a spring that does not calm down", F::BadClothBlock, |f| {
            // Of 0.99 a step 0.3 are left after two seconds.
            for (place, part) in [0.99_f32, 0.0, 0.0, 0.99].into_iter().enumerate() {
                set(f, b"CLTH", LINK + 8 + 4 * place, &part.to_le_bytes());
            }
        }),
        ("a link of another chain", F::BadClothBlock, |file| {
            set(file, b"CLTH", LINK + 24, &[bone("mane_l_1")]);
        }),
        ("a link that is no cloth", F::BadClothBlock, |file| {
            let at = places(file).bones + 48 * usize::from(bone("tail_1"));
            file[at + 47] = 0;
        }),
        ("a spare byte of a link", F::BadClothBlock, |file| {
            set(file, b"CLTH", LINK + 27, &[1]);
        }),
    ]
}

#[test]
fn every_fault_of_a_block_has_its_name() {
    let creature = creature_model().expect("the creature");
    let faults = block_faults();
    let mut pairs = 0;
    for (index, (what, first, change)) in faults.iter().enumerate() {
        let mut file = creature.bytes().to_vec();
        change(&mut file);
        assert_eq!(fault_of(&file), Some(*first), "{what}");
        for (other, second, later) in &faults[index + 1..] {
            // What is wrong with the frames hides where the blocks are.
            if first == second || *first == ModelFault::BadBlock {
                continue;
            }
            assert!(first < second, "{what} before {other}");
            let mut file = creature.bytes().to_vec();
            later(&mut file);
            change(&mut file);
            assert_eq!(fault_of(&file), Some(*first), "{what} and {other}");
            pairs += 1;
        }
        // What comes before the blocks is reported before them.
        let corners = places(&file).corners;
        put(&mut file, corners, &[255, 255]);
        assert_eq!(fault_of(&file), Some(ModelFault::BadCorner), "{what}");
    }
    assert!(pairs > 500, "{pairs}");
}

/// A block of the wrong length for each name, and each on a kind that cannot have it.
#[test]
fn blocks_have_as_many_records_as_the_file_has_things() {
    use ModelFault as F;
    let creature = creature_model().expect("the creature");
    let with = |model: &Model, name: &[u8; 4], data: Vec<u8>| {
        let block = ModelBlock { name: *name, data };
        model.with_blocks(&[block]).err().map(|error| error.fault)
    };
    let [still, _, arm, sleeve, _] = models();
    for (name, fault) in [
        (b"MOVE", F::BadMoveBlock),
        (b"LIMB", F::BadLimbBlock),
        (b"MARK", F::BadMarkBlock),
        (b"HELP", F::BadHelpBlock),
        (b"FLSH", F::BadFleshBlock),
        (b"CLTH", F::BadClothBlock),
    ] {
        let blocks = creature.blocks();
        let right = blocks.into_iter().find(|block| block.name == *name);
        let right = right.expect("the creature has every block").data;
        assert_eq!(with(&creature, name, right.clone()), None);
        for length in [0, 1, right.len() - 1, right.len() + 1, right.len() + 4_096] {
            let mut data = right.clone();
            data.resize(length, 0);
            assert_eq!(with(&creature, name, data), Some(fault), "{length}");
        }
        for model in [&still, &sleeve] {
            assert_eq!(with(model, name, right.clone()), Some(fault));
        }
    }
    // Without bones and movements of its own, a piece can still name its hem.
    let hem = ModelBlock::of_cloth(&Cloth {
        clearance: 205,
        ..Cloth::default()
    });
    let skirt = sleeve
        .with_blocks(std::slice::from_ref(&hem))
        .expect("a hem");
    assert_eq!(skirt.cloth().map(|cloth| cloth.clearance), Some(205));
    assert_eq!(skirt.fits(&arm), Ok(()));
    let fault = still.with_blocks(&[hem]).expect_err("a still thing").fault;
    assert_eq!(fault, F::BadClothBlock);
    // Feet on the ground need legs, which need to know what hangs on what.
    assert_eq!(with(&arm, b"MARK", vec![0; 4 * 13]), None);
    let mut marks = vec![0; 4 * 13];
    marks[4] = 1;
    assert_eq!(with(&arm, b"MARK", marks), Some(F::BadMarkBlock));
    let mut parts = creature.parts();
    for bone in &mut parts.bones {
        bone.parent = None;
    }
    for (name, fault) in [
        (b"LIMB", F::BadLimbBlock),
        (b"HELP", F::BadHelpBlock),
        (b"CLTH", F::BadClothBlock),
    ] {
        parts.blocks = creature.blocks();
        parts.blocks.retain(|block| block.name == *name);
        let error = Model::make(&parts).expect_err("no parents");
        assert_eq!(error.fault, fault);
    }
}

/// Bones in one line, each on the one before.
#[test]
fn a_limb_does_not_hang_on_another_limb() {
    let mut parts = arm_model().expect("arm").parts();
    let (bone, poses) = (parts.bones[0].clone(), parts.poses.len() / 2);
    parts.bones = (0..8_u8)
        .map(|number| ModelBone {
            name: format!("b{number}"),
            parent: number.checked_sub(1),
            ..bone.clone()
        })
        .collect();
    parts.poses = vec![parts.poses[0]; 8 * poses];
    let limb = |trunk: u8| Limb {
        trunk,
        upper: trunk + 1,
        lower: trunk + 2,
        end: trunk + 3,
        hinge: [1, 0, 0],
        ..Limb::default()
    };
    for (second, there) in [(4, true), (3, false)] {
        parts.blocks = vec![ModelBlock::of_limbs(&[limb(0), limb(second)])];
        let fault = Model::make(&parts).err().map(|error| error.fault);
        assert_eq!(fault.is_none(), there);
        assert_eq!(fault, (!there).then_some(ModelFault::BadLimbBlock));
    }
}

#[test]
fn a_knot_stays_within_nine_tenths_of_its_chain() {
    let creature = creature_model().expect("the creature");
    let mut cloth = creature.cloth().expect("a tail").clone();
    let chain = &mut cloth.chains[0];
    let mut from = chain.place.map(f64::from);
    let mut length = 0.0;
    for link in &chain.links {
        let to = link.knot.map(f64::from);
        let parts: [f64; 3] = std::array::from_fn(|axis| to[axis] - from[axis]);
        length += parts.iter().map(|part| part * part).sum::<f64>().sqrt();
        from = to;
    }
    let most = (1..u16::MAX).rfind(|most| f64::from(*most) <= 0.9 * length);
    let most = most.expect("a length");
    for (more, fault) in [(0, None), (1, Some(ModelFault::BadClothBlock))] {
        cloth.chains[0].links[2].most = most + more;
        let made = creature.with_blocks(&[ModelBlock::of_cloth(&cloth)]);
        assert_eq!(made.err().map(|error| error.fault), fault);
    }
}

/// The bytes of the page, one by one.
#[test]
fn the_blocks_lie_where_the_page_says() {
    let creature = creature_model().expect("the creature");
    let file = creature.bytes();
    let start = blocks_at(file);
    assert_eq!(&file[start..start + 8], b"MOVE\x18\0\0\0");
    let of = |name: &[u8; 4]| &file[block(file, name)];
    // Standing, and walking with the gait 1 in rounds of 500 to 1,500 ms.
    assert_eq!(of(b"MOVE")[..12], [0, 0, 15, 15, 1, 0, 0, 0, 0, 0, 0, 0]);
    let round = [0, 0, 15, 15, 1, 1, 244, 1, 220, 5, 0, 0];
    assert_eq!(of(b"MOVE")[12..], round);
    let limb = &of(b"LIMB")[2 * 24..3 * 24];
    let [hips, upper, lower, hock, hoof] = [
        "hips",
        "hind_upper_l",
        "hind_lower_l",
        "hind_hock_l",
        "hind_hoof_l",
    ]
    .map(bone);
    assert_eq!(
        limb,
        [
            0,
            hips,
            upper,
            lower,
            hock + 1,
            hoof,
            0,
            129,
            0,
            0,
            2,
            120,
            60,
            0,
            0,
            4,
            0,
            0,
            88,
            2,
            44,
            1,
            0,
            0
        ]
    );
    assert_eq!(
        of(b"MARK")[..12],
        [255, 0, 255, 0, 51, 0, 255, 0, 51, 0, 255, 32]
    );
    let knee = usize::from(bone("fore_knee_r"));
    assert_eq!(of(b"HELP")[knee], bone("fore_lower_r") + 1);
    assert_eq!(of(b"HELP")[0], 0);
    assert_eq!(of(b"FLSH")[..4], [164, 1, 174, 1]);
    let cloth = of(b"CLTH");
    assert_eq!(cloth[..8], [3, 0, 250, 0, 0, 0, 0, 0]);
    // Three links off the legs and above the ground, from 0, 2800, 1350.
    assert_eq!(cloth[8..20], [hips, 3, 5, 0, 0, 0, 240, 10, 70, 5, 0, 0]);
    assert_eq!(cloth[20..24], [bone("neck"), 2, 2, 3]);
    let link = &cloth[44..72];
    assert_eq!(link[..8], [0, 0, 252, 8, 64, 6, 80, 0]);
    assert_eq!(link[24..], [bone("tail_1"), 85, 60, 0]);
    assert_eq!(cloth.len(), 44 + 7 * 28 + 2);
    assert_eq!(cloth[44 + 7 * 28..], [255, 200]);
    // Flags and parents of the bones.
    let bones = places(file).bones;
    let tail = bones + 48 * usize::from(bone("tail_2"));
    assert_eq!(file[tail + 46..tail + 48], [bone("tail_1") + 1, 4]);
    let person = person_model(Build::Adult).expect("a person");
    let bones = places(person.bytes()).bones;
    // The finger of the left hand: fine, and of the upper body.
    assert_eq!(person.bones()[8].name, "index_01_l");
    assert_eq!(person.bytes()[bones + 8 * 48 + 46..][..2], [8, 3]);
    assert_eq!(person.bytes()[bones + 46..][..2], [0, 0]);
}

#[test]
fn the_blocks_are_read_as_they_were_made() {
    let creature = creature_model().expect("the creature");
    let cloth = creature.cloth().expect("a tail").clone();
    let again = [
        ModelBlock::of_changes(creature.changes()),
        ModelBlock::of_limbs(creature.limbs()),
        ModelBlock::of_marks(creature.marks()),
        ModelBlock::of_helpers(creature.helpers()),
        ModelBlock::of_flesh(creature.flesh()),
        ModelBlock::of_cloth(&cloth),
    ];
    assert_eq!(creature.blocks(), again);
    assert_eq!((creature.limbs().len(), creature.marks().len()), (4, 9));
    assert_eq!(creature.marks()[1].leg(0), [true; 2]);
    assert_eq!(creature.marks()[1].leg(1), [false; 2]);
    assert_eq!(creature.marks()[1].leg(8), [false; 2]);
    let one = PoseMark {
        ground: 0b1000,
        ..PoseMark::default()
    };
    assert_eq!((one.leg(0), one.leg(1)), ([false; 2], [false, true]));
    let arm = arm_model().expect("arm");
    assert!(arm.changes().is_empty() && arm.limbs().is_empty() && arm.marks().is_empty());
    assert!(arm.helpers().is_empty() && arm.flesh().is_empty());
    assert!(arm.cloth().is_none() && arm.blocks().is_empty());
}

#[test]
fn blocks_that_nobody_knows_are_skipped_and_kept() {
    for model in models().into_iter().chain(figures()) {
        let news = ModelBlock {
            name: *b"NEW1",
            data: vec![1, 2, 3, 4, 5],
        };
        let changed = model
            .with_blocks(std::slice::from_ref(&news))
            .expect("news");
        // Nets, poses and the blocks before are the same bytes; only the length changes.
        let length = model.bytes().len();
        assert_eq!(changed.bytes().len(), length + 16);
        assert_eq!(changed.bytes()[..8], model.bytes()[..8]);
        assert_eq!(changed.bytes()[12..length], model.bytes()[12..]);
        assert_eq!(
            &changed.bytes()[length..],
            b"NEW1\x05\0\0\0\x01\x02\x03\x04\x05\0\0\0"
        );
        assert_eq!(changed.blocks().last(), Some(&news));
        assert_eq!(changed.limbs(), model.limbs());
        assert_eq!(changed.skeleton(), model.skeleton());
        // The same name again takes its place.
        let other = ModelBlock {
            data: Vec::new(),
            ..news
        };
        let empty = changed.with_blocks(&[other]).expect("an empty block");
        assert_eq!(empty.bytes().len(), length + 8);
        use_up(&empty);
    }
}

#[test]
fn a_file_has_at_most_32_blocks() {
    let model = box_model().expect("box");
    let blocks: Vec<_> = (0..=MAXIMUM_MODEL_BLOCKS)
        .map(|number| ModelBlock {
            name: *format!("N{number:03}")
                .as_bytes()
                .first_chunk()
                .expect("four"),
            data: Vec::new(),
        })
        .collect();
    assert!(model.with_blocks(&blocks[1..]).is_ok());
    let error = model.with_blocks(&blocks).expect_err("one more");
    assert_eq!(error.fault, ModelFault::BadBlock);
    assert_eq!(error.at, model.bytes().len() + 8 * MAXIMUM_MODEL_BLOCKS);
    // A name or a length that is cut off.
    let mut file = model.bytes().to_vec();
    file.extend(b"NEW1");
    let length = u32::try_from(file.len()).expect("a small file");
    file[8..12].copy_from_slice(&length.to_le_bytes());
    assert_eq!(fault_of(&file), Some(ModelFault::BadBlock));
    // More than a file can hold.
    let large = ModelBlock {
        name: *b"LONG",
        data: vec![0; MAXIMUM_MODEL_BYTES],
    };
    let error = model.with_blocks(&[large]).expect_err("too much");
    assert_eq!(error.fault, ModelFault::TooLarge);
}

/// The person with one more bone at the end, which takes over a little of the hand if
/// `takes`. Then every piece has to know it.
fn with_bone(person: &Model, name: &str, takes: bool) -> Model {
    let mut parts = person.parts();
    let bones = parts.bones.len();
    let hand = parts.bones.iter().position(|bone| bone.name == "hand_r");
    let hand = hand.expect("a hand");
    parts.poses = parts
        .poses
        .chunks_exact(bones)
        .flat_map(|pose| pose.iter().copied().chain([pose[hand]]))
        .collect();
    let number = |count: usize| u8::try_from(count).expect("a small number");
    parts.bones.push(ModelBone {
        name: name.to_owned(),
        parent: Some(number(hand)),
        ..parts.bones[hand].clone()
    });
    parts.least_bones = number(bones + usize::from(takes));
    if takes {
        for held in &mut parts.weights {
            if held.bones[0] == number(hand) {
                *held = PointWeights {
                    bones: [number(hand), number(bones), 0, 0],
                    shares: [200, 55, 0, 0],
                };
            }
        }
    }
    parts.blocks.clear();
    Model::make(&parts).expect("one bone more")
}

#[test]
fn an_old_glove_fits_a_body_with_a_jaw_and_not_one_with_a_new_hand() {
    let refused = Err(ModelFault::WrongSkeleton);
    let fits = |piece: &Model, body: &Model| piece.fits(body).map_err(|error| error.fault);
    for build in Build::ALL {
        let old = person_model(build).expect("a person");
        let glove = glove_model(&old).expect("a glove");
        assert_eq!(fits(&glove, &old), Ok(()));
        let count = old.skeleton_bones();
        assert_eq!(old.least_bones(), count);

        let jaw = with_bone(&old, "jaw", false);
        assert_eq!(
            (jaw.skeleton_bones(), jaw.least_bones()),
            (count + 1, count)
        );
        assert_eq!(fits(&glove, &jaw), Ok(()));
        // The glove hangs in a pose of the new body as in one of the old.
        let (before, after) = (old.matrices(3), jaw.matrices(3));
        let (before, after) = (before.expect("a pose"), after.expect("a pose"));
        for point in 0..glove.point_count() {
            assert_eq!(glove.place(&before, point), glove.place(&after, point));
        }
        // A piece that knows the jaw does not fit a body without one.
        let mask = glove_model(&jaw).expect("made for the jaw");
        assert_eq!(fits(&mask, &jaw), Ok(()));
        assert_eq!(fits(&mask, &old), refused);
        // One bone more after that, and both fit.
        let tongue = with_bone(&jaw, "tongue", false);
        assert_eq!(tongue.least_bones(), count + 1);
        assert_eq!(fits(&mask, &tongue), Ok(()));
        assert_eq!(fits(&glove, &tongue), refused);

        let thumb = with_bone(&old, "thumb", true);
        assert_eq!(thumb.least_bones(), count + 1);
        assert_eq!(fits(&glove, &thumb), refused);
        assert_eq!(
            fits(&glove_model(&thumb).expect("a new glove"), &thumb),
            Ok(())
        );
        // The number of bones alone does not make it fit.
        let mut parts = glove.parts();
        parts.skeleton_bones = count + 1;
        let liar = Model::make(&parts).expect("a glove that lies");
        assert_eq!(fits(&liar, &jaw), refused);
        parts.skeleton_bones = 10;
        parts.weights.fill(PointWeights {
            bones: [0; 4],
            shares: [255, 0, 0, 0],
        });
        let short = Model::make(&parts).expect("a glove that knows too little");
        assert_eq!(fits(&short, &jaw), refused);
        // Another build is another skeleton.
        for other in Build::ALL.into_iter().filter(|other| *other != build) {
            let other = person_model(other).expect("another person");
            assert_eq!(fits(&glove, &other), refused);
        }
        // Parents and flags do not count.
        let mut parts = old.parts();
        for bone in &mut parts.bones {
            (bone.parent, bone.fine) = (None, false);
        }
        parts.blocks.clear();
        let silent = Model::make(&parts).expect("no parents");
        assert_eq!(silent.skeleton(), old.skeleton());
        assert_eq!(fits(&glove, &silent), Ok(()));
    }
}

#[test]
fn one_description_of_the_limbs_suits_every_build() {
    let adult = person_model(Build::Adult).expect("an adult");
    for build in Build::ALL {
        let person = person_model(build).expect("a person");
        assert_eq!(person.limbs(), adult.limbs());
        assert_eq!(person.marks(), adult.marks());
        assert_eq!(person.helpers(), adult.helpers());
        let group = [AgeGroup::Adult, AgeGroup::Child][usize::from(build == Build::Child)];
        assert_eq!(person.age_group(), group);
    }
    // All lengths of a child are 0.66 of an adult's, but for rounding.
    let child = person_model(Build::Child).expect("a child");
    for (small, large) in child.bones().iter().zip(adult.bones()) {
        for (small, large) in small.place.iter().zip(large.place) {
            assert!((f64::from(*small) - 0.66 * f64::from(large)).abs() <= 0.5);
        }
    }
}

/// Around its hinge a knee bends back and an elbow forward, on both sides.
#[test]
fn hinges_bend_limbs_the_right_way() {
    let bends_back = |figure: &Model| {
        let of = |limb: &Limb| {
            let place = |bone: u8| figure.bones()[usize::from(bone)].place.map(f64::from);
            let (from, to) = (place(limb.lower), place(limb.third.unwrap_or(limb.end)));
            let along: [f64; 3] = std::array::from_fn(|axis| to[axis] - from[axis]);
            let hinge = limb.hinge.map(f64::from);
            // How far south the end goes when a small turn begins.
            hinge[0] * along[1] - hinge[1] * along[0] > 0.0
        };
        figure
            .limbs()
            .iter()
            .map(|limb| (limb.arm, of(limb)))
            .collect::<Vec<_>>()
    };
    let person = person_model(Build::Adult).expect("a person");
    let [leg, arm] = [(false, true), (true, false)];
    assert_eq!(bends_back(&person), [leg, arm, leg, arm]);
    assert_eq!(
        bends_back(&creature_model().expect("the creature")),
        [leg; 4]
    );
}

fn times(matrix: &BoneMatrix, [x, y, z]: [f32; 3]) -> [f32; 3] {
    matrix.map(|row| row[0] * x + row[1] * y + row[2] * z + row[3])
}

#[test]
fn a_named_point_turns_what_hangs_there() {
    let person = person_model(Build::Adult).expect("a person");
    let rest = person.matrices(0).expect("standing");
    let at =
        |matrices: &[BoneMatrix], name: &str| person.named_matrix(matrices, name).expect("a point");
    // At rest a sword that looks north points up, and its top looks south.
    let grip = at(&rest, "grip_r");
    let hand = person.named_place(&rest, "grip_r").expect("a point");
    assert!(near(times(&grip, [0.0; 3]), hand));
    assert!(near(
        times(&grip, [0.0, 0.0, -1.0]),
        [hand[0], hand[1] + 1.0, hand[2]]
    ));
    assert!(near(
        times(&grip, [0.0, 1.0, 0.0]),
        [hand[0], hand[1], hand[2] + 1.0]
    ));
    // The other hand is not turned but mirrored.
    let grip = at(&rest, "grip_l");
    let hand = person.named_place(&rest, "grip_l").expect("a point");
    let thumb = times(&grip, [0.25, 0.5, 0.0]);
    assert!(near(thumb, [hand[0] - 0.25, hand[1] + 0.5, hand[2]]));
    // In a pose it goes with its bone, like a point that hangs on the same bone.
    let walk = person.matrices(3).expect("a pose of the walk");
    let bone = person.bones().iter().position(|bone| bone.name == "hand_r");
    let bone = walk[bone.expect("a hand")];
    let before = times(&at(&rest, "grip_r"), [0.1, 0.2, -0.7]);
    assert!(near(
        times(&at(&walk, "grip_r"), [0.1, 0.2, -0.7]),
        times(&bone, before)
    ));
    assert_ne!(bone, rest[0]);
    assert_eq!(person.named_matrix(&walk, "nose"), None);
    assert_eq!(person.named_matrix(&walk[..1], "grip_r"), None);
    // A still thing has no bones.
    let mut parts = box_model().expect("box").parts();
    parts.named_points[0].turn = [0, 23_170, 0, 23_170];
    let chest = Model::make(&parts).expect("a turned lid");
    let lid = chest.named_matrix(&[], "lid").expect("the lid");
    assert!(near(times(&lid, [0.0, 0.0, 1.0]), [1.0, 0.5, 0.0]));
}

/// Two figures meet at a place: the seat of a person comes to lie on the saddle of a
/// creature in each of its poses, and both look the same way.
#[test]
fn a_person_and_a_creature_meet_at_the_saddle() {
    let (rider, mount) = (
        person_model(Build::ShortBroad).expect("a rider"),
        creature_model().expect("a mount"),
    );
    let sitting = rider.matrices(0).expect("a pose");
    let seat = rider.named_matrix(&sitting, "seat").expect("a seat");
    for pose in 0..mount.pose_count() {
        let matrices = mount.matrices(pose).expect("a pose");
        let saddle = mount.named_matrix(&matrices, "saddle").expect("a saddle");
        // Back from the seat, then on from the saddle. A turn is undone by its rows.
        let onto = |place: [f32; 3]| {
            let from: [f32; 3] = std::array::from_fn(|axis| place[axis] - seat[axis][3]);
            let own = std::array::from_fn(|axis| {
                seat[0][axis] * from[0] + seat[1][axis] * from[1] + seat[2][axis] * from[2]
            });
            times(&saddle, own)
        };
        let place = mount.named_place(&matrices, "saddle").expect("a saddle");
        let own = rider.named_place(&sitting, "seat").expect("a seat");
        assert!(near(onto(own), place));
        let north = onto([own[0], own[1], own[2] - 1.0]);
        assert!(near(north, times(&saddle, [0.0, 0.0, -1.0])));
    }
}

#[test]
fn a_spring_is_worked_out_and_calms_down() {
    // The closed form, with sine and cosine: 1.9 swings a second and a damping of 0.32.
    let [swings, damping]: [f64; 2] = [1.9, 0.32];
    let quick = std::f64::consts::TAU * swings;
    let slower = quick * (1.0 - damping * damping).sqrt();
    let time = 1.0 / 60.0;
    let fades = (-damping * quick * time).exp();
    let (sine, cosine) = (slower * time).sin_cos();
    let lean = damping * quick / slower;
    let wanted = [
        fades * (cosine + lean * sine),
        fades * sine / slower,
        -fades * quick * quick / slower * sine,
        fades * (cosine - lean * sine),
    ];
    let spring = ClothLink::spring_of(swings, damping).expect("a spring");
    for (part, wanted) in spring.into_iter().zip(wanted) {
        assert!(
            (f64::from(part) - wanted).abs() < 1e-5 * wanted.abs(),
            "{part} {wanted}"
        );
    }
    for (swings, damping) in [
        (0.0, 0.5),
        (10.1, 0.5),
        (f64::NAN, 0.5),
        (2.0, 0.0),
        (2.0, 2.1),
        (2.0, f64::NAN),
    ] {
        assert_eq!(ClothLink::spring_of(swings, damping), None);
    }
    // Whether a file may have a spring, by how much of a swing is left after two seconds.
    let creature = creature_model().expect("the creature");
    let allowed = |spring: [f32; 4]| {
        let mut cloth = creature.cloth().expect("a tail").clone();
        cloth.chains[0].links[0].spring = spring;
        creature
            .with_blocks(&[ModelBlock::of_cloth(&cloth)])
            .is_ok()
    };
    let made = |swings, damping| ClothLink::spring_of(swings, damping).expect("a spring");
    assert!(allowed(made(1.0, 0.32)), "a slow tail");
    assert!(allowed(made(10.0, 2.0)), "quick and stiff");
    // 0.1 is e to the power of -2.303: a damping of 0.183 at one swing a second.
    assert!(allowed(made(1.0, 0.184)));
    assert!(!allowed(made(1.0, 0.182)));
    // Too stiff also takes too long.
    assert!(!allowed(made(0.5, 2.0)));
    assert!(allowed([0.0; 4]));
    assert!(!allowed([1.0, 0.0, 0.0, 0.0]));
    assert!(!allowed([0.5, 257.0, 0.0, 0.5]));
    assert!(allowed([0.5, 256.0, 0.0, 0.5]));
}
