// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Figures of plain boxes, made by code: people of several proportions, and a creature with
//! four legs, a tail and a mane. Their files say all that a model file can say about a
//! skeleton.

use crate::models::{Shapes, surface};
use tilewright_render_resources::{
    AgeGroup, BonePose, Cloth, ClothChain, ClothLink, Finish, Limb, Model, ModelBlock, ModelBone,
    ModelError, ModelKind, ModelParts, Movement, MovementChange, NamedPoint, PointWeights,
    PoseMark, UNTURNED,
};

/// Proportions that a skeleton has to fit.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Build {
    Adult,
    /// Everything 0.66 as large. Its age group is that of a child.
    Child,
    /// Short legs and broad shoulders.
    ShortBroad,
    /// Legs a little longer, and narrower.
    ShortSlim,
}

impl Build {
    pub const ALL: [Self; 4] = [Self::Adult, Self::Child, Self::ShortBroad, Self::ShortSlim];

    /// How large legs, trunk and breadth are against those of an adult.
    const fn sizes(self) -> [f64; 3] {
        match self {
            Self::Adult => [1.0; 3],
            Self::Child => [0.66; 3],
            Self::ShortBroad => [0.6, 0.95, 1.25],
            Self::ShortSlim => [0.65, 0.9, 1.1],
        }
    }
}

/// How high the hips of an adult are.
const HIPS: f64 = 2_250.0;
/// Poses of a round.
const ROUND: usize = 8;

/// A bone with its box.
struct Joint {
    bone: ModelBone,
    /// Where the box ends that begins at the joint.
    end: [i16; 3],
    thick: i16,
    /// How it swings in a walk: forward or back, by an angle whose half has the tangent
    /// `swing / 8` at the most.
    swing: i8,
}

#[derive(Default)]
struct Rig {
    joints: Vec<Joint>,
}

impl Rig {
    fn find(&self, name: &str) -> u8 {
        let found = self.joints.iter().position(|joint| joint.bone.name == name);
        found.and_then(|at| u8::try_from(at).ok()).unwrap_or(0)
    }

    fn add(&mut self, name: &str, parent: &str, place: [i16; 3], end: [i16; 3], thick: i16) {
        let bone = ModelBone {
            name: name.to_owned(),
            place,
            parent: (!parent.is_empty()).then(|| self.find(parent)),
            ..ModelBone::default()
        };
        self.joints.push(Joint {
            bone,
            end,
            thick,
            swing: 0,
        });
    }

    fn swing(&mut self, name: &str, swing: i8) {
        let at = usize::from(self.find(name));
        self.joints[at].swing = swing;
    }

    fn mark(&mut self, names: &[&str], change: fn(&mut ModelBone)) {
        for name in names {
            let at = usize::from(self.find(name));
            change(&mut self.joints[at].bone);
        }
    }

    /// The bones, a box around each, one pose of standing and a round of walking.
    fn parts(&self, clothes: bool) -> ModelParts {
        let mut shapes = Shapes::new(1);
        shapes.level();
        let mut weights = Vec::new();
        for (number, joint) in (0_u8..).zip(&self.joints) {
            let (from, to) = (joint.bone.place, joint.end);
            let low = std::array::from_fn(|axis| from[axis].min(to[axis]) - joint.thick);
            let high = std::array::from_fn(|axis| from[axis].max(to[axis]) + joint.thick);
            shapes.block(0, low, high);
            weights.extend(
                [PointWeights {
                    bones: [number, 0, 0, 0],
                    shares: [255, 0, 0, 0],
                }; 24],
            );
        }
        let mut cloth = surface(Finish::Cloth, [120, 130, 140]);
        cloth.clothes = clothes;
        let mut parts = shapes.into_parts(ModelKind::Body, vec![cloth]);
        parts.weights = weights;
        "tilewright-render-testkit src/rigs.rs".clone_into(&mut parts.source);
        parts.bones = self.joints.iter().map(|joint| joint.bone.clone()).collect();
        for (name, poses, millis, stride) in [("stand", 1, 1_000, 0), ("walk", ROUND, 900, 256)] {
            parts.movements.push(Movement {
                name: name.to_owned(),
                millis,
                poses: u16::try_from(poses).unwrap_or(0),
                stride,
                stops: false,
            });
        }
        parts.poses = self.pose([0, 1]);
        for beat in 0..ROUND {
            // There and back: 0, 1, 2, 1, 0, -1, -2, -1 halves.
            let halves = [0, 1, 2, 1, 0, -1, -2, -1][beat % 8];
            parts.poses.extend(self.pose([halves, 2]));
        }
        parts
    }

    /// All bones, each swung by `share[0] / share[1]` of its swing against its parent.
    fn pose(&self, share: [i32; 2]) -> Vec<BonePose> {
        let mut turns: Vec<([f64; 4], [f64; 3])> = Vec::new();
        for joint in &self.joints {
            let part = f64::from(i32::from(joint.swing) * share[0]) / f64::from(8 * share[1]);
            let length = (1.0 + part * part).sqrt();
            // Around the axis from west to east, so x and w alone.
            let own = [part / length, 0.0, 0.0, 1.0 / length];
            let place = joint.bone.place.map(f64::from);
            let spun = spin(own, place);
            let shift: [f64; 3] = std::array::from_fn(|axis| place[axis] - spun[axis]);
            let above = joint.bone.parent.map(|parent| turns[usize::from(parent)]);
            turns.push(above.map_or((own, shift), |(turn, moved)| {
                let [x, _, _, w] = turn;
                let both = [w * own[0] + x * own[3], 0.0, 0.0, w * own[3] - x * own[0]];
                let spun = spin(turn, shift);
                (both, std::array::from_fn(|axis| spun[axis] + moved[axis]))
            }));
        }
        #[allow(clippy::cast_possible_truncation)] // Figures are smaller than the grid.
        let whole = |part: f64| part.round() as i16;
        turns
            .into_iter()
            .map(|(turn, shift)| BonePose {
                turn: turn.map(|part| whole(part * 32_767.0)),
                shift: shift.map(whole),
            })
            .collect()
    }
}

/// Turns a place around the axis from west to east.
fn spin([x, _, _, w]: [f64; 4], [east, up, south]: [f64; 3]) -> [f64; 3] {
    let (cosine, sine) = (w * w - x * x, 2.0 * x * w);
    [east, cosine * up - sine * south, sine * up + cosine * south]
}

fn point(rig: &Rig, name: &str, bone: &str, place: [i16; 3]) -> NamedPoint {
    NamedPoint {
        name: name.to_owned(),
        place,
        bone: rig.find(bone),
        mirrored: false,
        turn: UNTURNED,
    }
}

fn number_of(points: &[NamedPoint], name: &str) -> Option<u8> {
    let found = points.iter().position(|point| point.name == name)?;
    u8::try_from(found).ok()
}

/// Standing and walking, one gait.
fn changes() -> ModelBlock {
    let stand = MovementChange {
        into: 15,
        out: 15,
        feet_reach: true,
        ..MovementChange::default()
    };
    let walk = MovementChange {
        gait: 1,
        rounds: [500, 1_500],
        ..stand
    };
    ModelBlock::of_changes(&[stand, walk])
}

/// All feet down while standing; in the walk two halves of the legs take turns.
fn marks(legs: usize) -> ModelBlock {
    let all = PoseMark {
        ground: u16::MAX >> (16 - 2 * legs),
        rise: 255,
        beat: 0,
    };
    let mut marks = vec![all];
    marks.extend((0..ROUND).map(|beat| {
        let first = beat < ROUND / 2;
        let ground = (0..legs)
            .filter(|leg| (leg % 2 == 0) == first)
            .fold(0, |ground, leg| ground | 3 << (2 * leg));
        PoseMark {
            ground,
            beat: u8::try_from(beat * 256 / ROUND).unwrap_or(0),
            ..all
        }
    }));
    ModelBlock::of_marks(&marks)
}

/// A person of boxes with arms held out to the sides. It has a helper at each elbow, one
/// finger a hand, and points at hands, soles and seat.
///
/// # Errors
/// None, unless the format changed.
#[allow(clippy::too_many_lines)] // Mostly a list of places.
pub fn person_model(build: Build) -> Result<Model, ModelError> {
    let [legs, trunk, breadth] = build.sizes();
    #[allow(clippy::cast_possible_truncation)] // Nobody is larger than the grid.
    let whole = |part: f64| part.round() as i16;
    let at = |[x, y, z]: [i16; 3]| {
        let (up, over) = (f64::from(y).min(HIPS), (f64::from(y) - HIPS).max(0.0));
        [
            whole(f64::from(x) * breadth),
            whole(up * legs + over * trunk),
            whole(f64::from(z) * breadth),
        ]
    };
    let mut rig = Rig::default();
    let mut add = |name: &str, parent: &str, from, to, thick: i16| {
        let thick = whole(f64::from(thick) * breadth);
        rig.add(name, parent, at(from), at(to), thick);
    };
    add("pelvis", "", [0, 2_300, 0], [0, 2_600, 0], 330);
    add("spine_01", "pelvis", [0, 2_700, 0], [0, 3_300, 0], 340);
    add("neck_01", "spine_01", [0, 3_500, 0], [0, 3_600, 0], 130);
    add("head", "neck_01", [0, 3_700, 0], [0, 3_950, 0], 220);
    for (side, east) in [("l", -1), ("r", 1)] {
        let name = |bone: &str| format!("{bone}_{side}");
        let bones = [
            (
                "upperarm",
                "spine_01",
                [450, 3_400, 0],
                [1_000, 3_400, 0],
                130,
            ),
            (
                "lowerarm",
                "upperarm",
                [1_000, 3_400, 0],
                [1_500, 3_400, 0],
                110,
            ),
            (
                "elbow",
                "upperarm",
                [1_000, 3_400, 0],
                [1_010, 3_400, 0],
                90,
            ),
            ("hand", "lowerarm", [1_500, 3_400, 0], [1_700, 3_400, 0], 80),
            ("index_01", "hand", [1_750, 3_400, 0], [1_900, 3_400, 0], 30),
            ("thigh", "pelvis", [230, 2_250, 0], [230, 1_250, 0], 170),
            ("calf", "thigh", [230, 1_250, 0], [230, 250, 0], 140),
            ("foot", "calf", [230, 200, 0], [230, 150, -200], 90),
            ("ball", "foot", [230, 60, -350], [230, 60, -450], 50),
        ];
        for (bone, parent, from, to, thick) in bones {
            let mirror = |[x, y, z]: [i16; 3]| [east * x, y, z];
            let parent = if parent == "spine_01" || parent == "pelvis" {
                parent.to_owned()
            } else {
                name(parent)
            };
            add(&name(bone), &parent, mirror(from), mirror(to), thick);
        }
    }
    for (bone, swing) in [
        ("thigh_l", 2),
        ("thigh_r", -2),
        ("upperarm_l", -2),
        ("upperarm_r", 2),
    ] {
        rig.swing(bone, swing);
    }
    rig.mark(&["index_01_l", "index_01_r"], |bone| bone.fine = true);
    let upper = |bone: &ModelBone| {
        let legs = ["pelvis", "thigh", "calf", "foot", "ball"];
        !legs.iter().any(|leg| bone.name.starts_with(leg))
    };
    for joint in &mut rig.joints {
        joint.bone.upper_body = upper(&joint.bone);
    }

    let mut parts = rig.parts(true);
    if build == Build::Child {
        parts.age_group = AgeGroup::Child;
    }
    let mut points = vec![point(&rig, "seat", "pelvis", at([0, 2_150, 0]))];
    for (side, east) in [("l", -1), ("r", 1)] {
        for (name, bone, [x, y, z]) in [
            ("heel", "foot", [230, 0, 100]),
            ("sole", "ball", [230, 0, -350]),
            ("toe", "ball", [230, 0, -500]),
            ("grip", "hand", [1_650, 3_350, 0]),
        ] {
            let (name, bone) = (format!("{name}_{side}"), format!("{bone}_{side}"));
            let mut made = point(&rig, &name, &bone, at([east * x, y, z]));
            if name == "grip_r" {
                // A quarter turn: what hangs here and looks north points up.
                made.turn = [23_170, 0, 0, 23_170];
            }
            made.mirrored = name == "grip_l";
            points.push(made);
        }
    }
    let mut limbs = Vec::new();
    for side in ["l", "r"] {
        let bone = |name: &str| rig.find(&format!("{name}_{side}"));
        let sole = |name: &str| number_of(&points, &format!("{name}_{side}"));
        limbs.push(Limb {
            trunk: 0,
            upper: bone("thigh"),
            lower: bone("calf"),
            end: bone("foot"),
            tip: Some(bone("ball")),
            // Around it the calf goes back, and the forearm forward.
            hinge: [-127, 0, 0],
            bend: [0, 150],
            end_turn: 55,
            tip_turn: 58,
            heel: sole("heel"),
            ball: sole("sole"),
            toe: sole("toe"),
            up: 778,
            down: 696,
            ..Limb::default()
        });
        limbs.push(Limb {
            arm: true,
            trunk: rig.find("spine_01"),
            upper: bone("upperarm"),
            lower: bone("lowerarm"),
            end: bone("hand"),
            tip: Some(bone("index_01")),
            hinge: [0, if side == "r" { 127 } else { -127 }, 0],
            bend: [0, 145],
            end_turn: 80,
            tip_turn: 90,
            ..Limb::default()
        });
    }
    let helpers = rig.joints.iter().map(|joint| {
        let side = joint.bone.name.strip_prefix("elbow_")?;
        Some(rig.find(&format!("lowerarm_{side}")))
    });
    parts.named_points = points;
    parts.blocks = vec![
        changes(),
        ModelBlock::of_limbs(&limbs),
        marks(2),
        ModelBlock::of_helpers(&helpers.collect::<Vec<_>>()),
        flesh(&rig),
    ];
    Model::make(&parts)
}

fn flesh(rig: &Rig) -> ModelBlock {
    let thick = rig.joints.iter().map(|joint| joint.thick.unsigned_abs());
    ModelBlock::of_flesh(&thick.collect::<Vec<_>>())
}

/// A glove for the right hand of a person, for all bones of `body`.
///
/// # Errors
/// None, unless the format changed.
pub fn glove_model(body: &Model) -> Result<Model, ModelError> {
    let bone = |name: &str| {
        let found = body.bones().iter().position(|bone| bone.name == name);
        found.unwrap_or(0)
    };
    let mut shapes = Shapes::new(1);
    shapes.level();
    let mut weights = Vec::new();
    for (name, thick) in [("hand_r", 100), ("index_01_r", 45)] {
        let number = bone(name);
        let place = body.bones()[number].place;
        shapes.block(
            0,
            place.map(|part| part - thick),
            place.map(|part| part + thick),
        );
        weights.extend(
            [PointWeights {
                bones: [u8::try_from(number).unwrap_or(0), 0, 0, 0],
                shares: [255, 0, 0, 0],
            }; 24],
        );
    }
    let leather = surface(Finish::Leather, [110, 80, 50]);
    let mut parts = shapes.into_parts(ModelKind::Piece, vec![leather]);
    parts.age_group = body.age_group();
    parts.skeleton = body.skeleton();
    parts.skeleton_bones = body.skeleton_bones();
    parts.weights = weights;
    Model::make(&parts)
}

/// A creature of boxes: forelegs of two long bones and a helper at the knee, hind legs of three, hooves without
/// toes, a tail of three cloth bones, a mane of two chains side by side, and a place for a
/// rider.
///
/// # Errors
/// None, unless the format changed.
#[allow(clippy::too_many_lines)] // Mostly a list of places.
pub fn creature_model() -> Result<Model, ModelError> {
    let mut rig = Rig::default();
    rig.add("hips", "", [0, 2_600, 900], [0, 2_600, 200], 420);
    rig.add("chest", "hips", [0, 2_600, 0], [0, 2_600, -900], 430);
    rig.add("neck", "chest", [0, 2_900, -1_100], [0, 3_700, -1_500], 200);
    rig.add("head", "neck", [0, 3_800, -1_600], [0, 3_700, -2_200], 190);
    // The bone, what it hangs on, how high and how far south it begins and ends.
    let fore = [
        ("upper", "chest", [2_300, -900], [1_400, -900], 170),
        ("lower", "upper", [1_300, -900], [300, -900], 110),
        ("knee", "upper", [1_300, -900], [1_290, -900], 120),
        ("hoof", "lower", [200, -900], [120, -950], 110),
    ];
    let hind = [
        ("upper", "hips", [2_300, 900], [1_700, 700], 210),
        ("lower", "upper", [1_600, 700], [1_100, 1_100], 130),
        ("hock", "lower", [1_000, 1_150], [300, 1_050], 90),
        ("hoof", "hock", [200, 1_000], [120, 950], 110),
    ];
    for (pair, bones, way) in [("fore", fore, 1), ("hind", hind, -1)] {
        for (side, east, way) in [("l", -300, way), ("r", 300, -way)] {
            let name = |bone: &str| format!("{pair}_{bone}_{side}");
            for (bone, parent, from, to, thick) in bones {
                let parent = match parent {
                    "chest" | "hips" => parent.to_owned(),
                    _ => name(parent),
                };
                let [from, to] = [from, to].map(|[up, south]| [east, up, south]);
                rig.add(&name(bone), &parent, from, to, thick);
            }
            rig.swing(&name("upper"), way);
        }
    }
    let mut cloth = Cloth {
        clearance: 250,
        movements: vec![255, 200],
        ..Cloth::default()
    };
    let mut hang = |bone: &str, name: &str, places: &[[i16; 3]], next, legs| {
        let mut chain = ClothChain {
            bone: rig.find(bone),
            off_legs: legs,
            off_trunk: !legs,
            above_ground: legs,
            next,
            place: places[0],
            links: Vec::new(),
        };
        let mut above = bone.to_owned();
        for (number, ends) in (1_u8..).zip(places.windows(2)) {
            let own = format!("{name}_{number}");
            rig.add(&own, &above, ends[0], ends[1], 60);
            rig.mark(&[&own], |bone| bone.cloth = true);
            let swings = 2.2 - 0.4 * f64::from(number);
            chain.links.push(ClothLink {
                bone: rig.find(&own),
                knot: ends[1],
                most: 80 * u16::from(number),
                spring: ClothLink::spring_of(swings, 0.45).unwrap_or_default(),
                turn_drive: 85 * number,
                way_drive: 60 * number,
            });
            above = own;
        }
        cloth.chains.push(chain);
    };
    let tail = [[0, 2_800, 1_350], [0, 2_300, 1_600], [0, 1_700, 1_700]];
    hang(
        "hips",
        "tail",
        &[&tail[..], &[[0, 1_100, 1_750]]].concat(),
        None,
        true,
    );
    for (name, east, next) in [("mane_l", -150, 2), ("mane_r", 150, 1)] {
        let places = [
            [east, 3_700, -1_400],
            [2 * east, 3_300, -1_300],
            [2 * east, 2_900, -1_100],
        ];
        hang("neck", name, &places, Some(next), false);
    }

    let mut parts = rig.parts(false);
    let mut points = vec![point(&rig, "saddle", "chest", [0, 3_060, -100])];
    let mut limbs = Vec::new();
    for (pair, trunk) in [("fore", "chest"), ("hind", "hips")] {
        for side in ["l", "r"] {
            let bone = |name: &str| rig.find(&format!("{pair}_{name}_{side}"));
            let hoof = rig.joints[usize::from(bone("hoof"))].bone.place;
            let name = format!("{pair}_{side}");
            let under = format!("{pair}_hoof_{side}");
            points.push(point(&rig, &name, &under, [hoof[0], 0, hoof[2]]));
            let hind = pair == "hind";
            limbs.push(Limb {
                trunk: rig.find(trunk),
                upper: bone("upper"),
                lower: bone("lower"),
                third: hind.then(|| bone("hock")),
                end: bone("hoof"),
                // The lower bone of each leg goes back.
                hinge: [-127, 0, 0],
                bend: [2, 120],
                end_turn: 60,
                ball: number_of(&points, &name),
                up: 600,
                down: 300,
                ..Limb::default()
            });
        }
    }
    let helpers = rig.joints.iter().map(|joint| {
        let side = joint.bone.name.strip_prefix("fore_knee_")?;
        Some(rig.find(&format!("fore_lower_{side}")))
    });
    parts.named_points = points;
    parts.blocks = vec![
        changes(),
        ModelBlock::of_limbs(&limbs),
        marks(4),
        ModelBlock::of_helpers(&helpers.collect::<Vec<_>>()),
        flesh(&rig),
        ModelBlock::of_cloth(&cloth),
    ];
    Model::make(&parts)
}
