// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Models made by code: a box, stairs, an arm that bends with a sleeve on it,
//! and two crossed blades cut out by their picture.

use crate::{Build, creature_model, digest_of, person_model};
use tilewright_render_resources::{
    AgeGroup, BonePose, Finish, Model, ModelBone, ModelError, ModelKind, ModelLevel, ModelParts,
    ModelPoint, ModelSurface, Movement, NamedPoint, PointWeights, STRIDE_STEPS, UNTURNED,
};
use tilewright_scene::Digest256;

/// Steps of a tile side in the finest grid.
const TILE: i16 = 4_096;
/// All of a picture, but for its last step.
const WHOLE: u16 = u16::MAX;

/// Puts flat four-cornered sides together, one level of detail after another.
pub(crate) struct Shapes {
    points: Vec<ModelPoint>,
    /// For each level, for each surface.
    corners: Vec<Vec<Vec<u16>>>,
    ends: Vec<usize>,
    surfaces: usize,
}

impl Shapes {
    pub(crate) fn new(surfaces: usize) -> Self {
        Self {
            points: Vec::new(),
            corners: Vec::new(),
            ends: Vec::new(),
            surfaces,
        }
    }

    pub(crate) fn level(&mut self) {
        self.corners.push(vec![Vec::new(); self.surfaces]);
        self.ends.push(self.points.len());
    }

    /// A side whose corners run counterclockwise, seen from its front.
    pub(crate) fn side(&mut self, surface: u8, facing: [i8; 3], shade: u8, places: [[i16; 3]; 4]) {
        let first = u16::try_from(self.points.len()).unwrap_or(u16::MAX);
        let textures = [[0, WHOLE], [WHOLE, WHOLE], [WHOLE, 0], [0, 0]];
        for (place, texture) in places.into_iter().zip(textures) {
            self.points.push(ModelPoint {
                place,
                shade,
                facing,
                surface,
                texture,
            });
        }
        if let (Some(level), Some(end)) = (self.corners.last_mut(), self.ends.last_mut()) {
            level[usize::from(surface)].extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
            *end = self.points.len();
        }
    }

    /// All six sides of a block between two corners.
    pub(crate) fn block(&mut self, surface: u8, low: [i16; 3], high: [i16; 3]) {
        let ([west, down, north], [east, up, south]) = (low, high);
        let mut side = |facing, places| self.side(surface, facing, 255, places);
        side(
            [0, 0, 127],
            [
                [west, down, south],
                [east, down, south],
                [east, up, south],
                [west, up, south],
            ],
        );
        side(
            [0, 0, -127],
            [
                [east, down, north],
                [west, down, north],
                [west, up, north],
                [east, up, north],
            ],
        );
        side(
            [127, 0, 0],
            [
                [east, down, south],
                [east, down, north],
                [east, up, north],
                [east, up, south],
            ],
        );
        side(
            [-127, 0, 0],
            [
                [west, down, north],
                [west, down, south],
                [west, up, south],
                [west, up, north],
            ],
        );
        side(
            [0, 127, 0],
            [
                [west, up, south],
                [east, up, south],
                [east, up, north],
                [west, up, north],
            ],
        );
        side(
            [0, -127, 0],
            [
                [west, down, north],
                [east, down, north],
                [east, down, south],
                [west, down, south],
            ],
        );
    }

    pub(crate) fn into_parts(self, kind: ModelKind, surfaces: Vec<ModelSurface>) -> ModelParts {
        let mut first = 0;
        let mut levels = Vec::new();
        for (corners, end) in self.corners.iter().zip(self.ends) {
            let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
            levels.push(ModelLevel {
                points: count(end - first),
                corners: corners.iter().map(|corners| count(corners.len())).collect(),
            });
            first = end;
        }
        ModelParts {
            kind,
            age_group: AgeGroup::Adult,
            grid: 12,
            skeleton: [0; 32],
            skeleton_bones: 0,
            least_bones: 0,
            license: "MIT".to_owned(),
            author: "Seraphina Studios".to_owned(),
            source: "tilewright-render-testkit src/models.rs".to_owned(),
            bones: Vec::new(),
            movements: Vec::new(),
            named_points: Vec::new(),
            surfaces,
            levels,
            poses: Vec::new(),
            points: self.points,
            weights: Vec::new(),
            corners: self.corners.into_iter().flatten().flatten().collect(),
            blocks: Vec::new(),
        }
    }
}

pub(crate) fn surface(finish: Finish, color: [u8; 3]) -> ModelSurface {
    ModelSurface {
        picture: None,
        color,
        level: [255; 3],
        area: 0,
        finish,
        both_sides: false,
        keeps_facing: false,
        cut_out: false,
        cover: false,
        glow: 0,
        clothes: false,
        repeat: 1,
    }
}

/// A still box, half a tile side long, without a picture.
///
/// # Errors
/// None, unless the format changed.
pub fn box_model() -> Result<Model, ModelError> {
    let mut shapes = Shapes::new(1);
    shapes.level();
    shapes.block(0, [-1_024, 0, -1_024], [1_024, 2_048, 1_024]);
    let mut parts = shapes.into_parts(ModelKind::Still, vec![surface(Finish::Wood, [140, 96, 60])]);
    parts.named_points.push(NamedPoint {
        name: "lid".to_owned(),
        place: [0, 2_048, 0],
        bone: 0,
        mirrored: false,
        turn: UNTURNED,
    });
    Model::make(&parts)
}

/// Four steps up to the north, on a coarser grid, and one block for them all as
/// the simple level of detail. The second surface is empty there.
///
/// # Errors
/// None, unless the format changed.
pub fn stairs_model() -> Result<Model, ModelError> {
    let mut shapes = Shapes::new(2);
    shapes.level();
    for step in 0..4_i16 {
        let (back, front) = (512 - 256 * (step + 1), 512 - 256 * step);
        shapes.block(0, [-512, 192 * step, back], [512, 192 * step + 160, front]);
        shapes.block(
            1,
            [-512, 192 * step + 160, back],
            [512, 192 * step + 192, front],
        );
    }
    shapes.level();
    shapes.block(0, [-512, 0, -512], [512, 768, 512]);
    let mut stone = surface(Finish::Plain, [255; 3]);
    stone.picture = Some("grey-stone".to_owned());
    stone.repeat = 3;
    let mut parts = shapes.into_parts(
        ModelKind::Still,
        vec![stone, surface(Finish::Trim, [200, 190, 170])],
    );
    parts.grid = 10;
    Model::make(&parts)
}

/// A turn by twice the angle whose tangent is `part / whole`, in the plane of
/// east and up, without sine or cosine.
fn turn(part: i32, whole: i32) -> [i16; 4] {
    let (part, whole) = (f64::from(part), f64::from(whole));
    let length = (part * part + whole * whole).sqrt();
    #[allow(clippy::cast_possible_truncation)] // Within 32,767 by its length.
    let step = |value: f64| (value / length * 32_767.0).round() as i16;
    [0, 0, step(part), step(whole)]
}

/// Where a bone is that turns around a point at rest.
fn around(turn: [i16; 4], joint: [i16; 3]) -> BonePose {
    let [_, _, z, w] = turn.map(f64::from);
    let whole = z * z + w * w;
    let (cosine, sine) = ((w * w - z * z) / whole, 2.0 * z * w / whole);
    let [x, y, _] = joint.map(f64::from);
    #[allow(clippy::cast_possible_truncation)] // Arms are shorter than a grid.
    let shift = [
        x - (cosine * x - sine * y),
        y - (sine * x + cosine * y),
        0.0,
    ]
    .map(|part| part.round() as i16);
    BonePose { turn, shift }
}

/// Holds points left of the elbow by the upper bone, those right of it by the
/// lower one, and those at it by both.
fn arm_weights(points: &[ModelPoint]) -> Vec<PointWeights> {
    let weights = |point: &ModelPoint| match point.place[0].cmp(&ELBOW[0]) {
        std::cmp::Ordering::Less => [255, 0],
        std::cmp::Ordering::Equal => [128, 127],
        std::cmp::Ordering::Greater => [0, 255],
    };
    points
        .iter()
        .map(|point| {
            let [upper, lower] = weights(point);
            PointWeights {
                bones: [0, 1, 0, 0],
                shares: [upper, lower, 0, 0],
            }
        })
        .collect()
}

const ELBOW: [i16; 3] = [TILE / 2, TILE, 0];

/// An arm of two bones that points east. It bends up and back while it goes
/// on, and strikes once.
///
/// # Errors
/// None, unless the format changed.
pub fn arm_model() -> Result<Model, ModelError> {
    let mut shapes = Shapes::new(1);
    for parts in [4, 2] {
        shapes.level();
        for part in 0..parts {
            let (from, to) = (part * (TILE / parts), (part + 1) * (TILE / parts));
            shapes.block(0, [from, TILE - 300, -300], [to, TILE + 300, 300]);
        }
    }
    let mut skin = surface(Finish::Plain, [220, 170, 140]);
    skin.area = 1;
    skin.level = [226, 210, 218];
    let mut parts = shapes.into_parts(ModelKind::Body, vec![skin]);
    parts.weights = arm_weights(&parts.points);
    for (name, place) in [("upper", [0, TILE, 0]), ("lower", ELBOW)] {
        parts.bones.push(ModelBone {
            name: name.to_owned(),
            place,
            ..ModelBone::default()
        });
    }
    let bend = [0, 1, 2, 3, 4, 3, 2, 1];
    let strike = [0, 5, 8, 2, 0];
    for (name, bends, millis, stride, stops) in [
        ("bend", &bend[..], 700, 3 * STRIDE_STEPS / 2, false),
        ("strike", &strike[..], 400, 0, true),
    ] {
        parts.movements.push(Movement {
            name: name.to_owned(),
            millis,
            poses: u16::try_from(bends.len()).unwrap_or(0),
            stride,
            stops,
        });
        for part in bends {
            parts.poses.push(around([0, 0, 0, 32_767], [0; 3]));
            parts.poses.push(around(turn(*part, 8), ELBOW));
        }
    }
    parts.named_points.push(NamedPoint {
        name: "hand".to_owned(),
        place: [TILE, TILE, 0],
        bone: 1,
        mirrored: false,
        turn: UNTURNED,
    });
    Model::make(&parts)
}

/// A sleeve for the arm: cloth that can be dyed, with a rim that cannot.
///
/// # Errors
/// None, unless the format changed.
pub fn sleeve_model() -> Result<Model, ModelError> {
    let arm = arm_model()?;
    let mut shapes = Shapes::new(2);
    shapes.level();
    let (low, high) = (TILE - 340, TILE + 340);
    shapes.block(0, [200, low, -340], [ELBOW[0], high, 340]);
    shapes.block(0, [ELBOW[0], low, -340], [3_400, high, 340]);
    shapes.block(1, [3_400, low - 20, -360], [3_500, high + 20, 360]);
    let mut cloth = surface(Finish::Cloth, [90, 110, 160]);
    cloth.area = 2;
    cloth.level = [180; 3];
    cloth.both_sides = true;
    let trim = surface(Finish::Metal, [210, 170, 70]);
    let mut parts = shapes.into_parts(ModelKind::Piece, vec![cloth, trim]);
    parts.skeleton = arm.skeleton();
    parts.skeleton_bones = arm.skeleton_bones();
    parts.weights = arm_weights(&parts.points);
    parts.named_points.push(NamedPoint {
        name: "cuff".to_owned(),
        place: [3_500, TILE, 0],
        bone: 1,
        mirrored: false,
        turn: UNTURNED,
    });
    Model::make(&parts)
}

/// Two crossed blades of grass, seen from both sides and cut out by their
/// picture.
///
/// # Errors
/// None, unless the format changed.
pub fn blades_model() -> Result<Model, ModelError> {
    let mut shapes = Shapes::new(1);
    shapes.level();
    let half = 1_400;
    for [x, z] in [[half, half], [half, -half]] {
        let facing = [if z > 0 { -90 } else { 90 }, 0, 90];
        shapes.side(
            0,
            facing,
            230,
            [[-x, 0, -z], [x, 0, z], [x, 2_600, z], [-x, 2_600, -z]],
        );
    }
    let mut grass = surface(Finish::Plain, [255; 3]);
    grass.picture = Some("grass_blade".to_owned());
    grass.both_sides = true;
    grass.cut_out = true;
    Model::make(&shapes.into_parts(ModelKind::Still, vec![grass]))
}

/// A row of numbers without a pattern, the same everywhere.
struct Numbers(u32);

impl Numbers {
    /// The next number, from -16,384 to 16,383.
    fn next(&mut self) -> i16 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        i16::try_from(self.0 >> 17).unwrap_or(0) - 16_384
    }
}

/// Poses, points, directions, named points and boxes in many poses, as bytes:
/// everything in which two machines could differ. The poses are those of the arm,
/// of a body of 32 bones that turn every way, and of people and a creature, whose
/// files follow as well.
///
/// # Errors
/// None, unless the format changed.
pub fn model_probe() -> Result<Vec<u8>, ModelError> {
    let (arm, sleeve) = (arm_model()?, sleeve_model()?);
    let body = tumbling_model()?;
    let mut figures = vec![creature_model()?];
    for build in Build::ALL {
        figures.push(person_model(build)?);
    }
    let mut bytes = Vec::new();
    let mut put = |values: &[f32]| bytes.extend(values.iter().flat_map(|v| v.to_le_bytes()));
    let mut pairs = vec![(&arm, &arm), (&arm, &sleeve), (&body, &body)];
    pairs.extend(figures.iter().map(|figure| (figure, figure)));
    for (body, worn) in pairs {
        for matrices in (0..body.pose_count()).filter_map(|pose| body.matrices(pose)) {
            put(matrices.as_flattened().as_flattened());
            for point in 0..worn.point_count() {
                put(&worn.place(&matrices, point).unwrap_or_default());
                put(&worn.facing(&matrices, point).unwrap_or_default());
            }
            for point in worn.named_points() {
                let matrix = worn.named_matrix(&matrices, &point.name);
                put(matrix.unwrap_or_default().as_flattened());
            }
            if let Some(around) = worn.bounds(&matrices) {
                put(&around.low);
                put(&around.high);
            }
        }
    }
    for figure in &figures {
        // Read, written from what was read, and read again.
        bytes.extend(Model::make(&figure.parts())?.bytes());
    }
    Ok(bytes)
}

/// The SHA-256 of [`model_probe`], all 0 if it failed.
#[must_use]
pub fn model_probe_digest() -> Digest256 {
    model_probe().map_or(Digest256([0; 32]), |bytes| digest_of(&bytes))
}

fn tumbling_model() -> Result<Model, ModelError> {
    let mut parts = arm_model()?.parts();
    let mut numbers = Numbers(0x1234_5678);
    let bones = 32_u8;
    let poses = 16_u16;
    parts.bones = (0..bones)
        .map(|bone| ModelBone {
            name: format!("bone-{bone}"),
            place: [i16::from(bone); 3],
            ..ModelBone::default()
        })
        .collect();
    parts.movements.truncate(1);
    parts.movements[0].poses = poses;
    parts.poses.clear();
    while parts.poses.len() < usize::from(poses) * usize::from(bones) {
        let raw: [f64; 4] = std::array::from_fn(|_| f64::from(numbers.next()));
        let length = raw.iter().map(|part| part * part).sum::<f64>().sqrt();
        if length < 1.0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation)] // Within 32,767 by its length.
        let turn = raw.map(|part| (part / length * 32_767.0).round() as i16);
        parts.poses.push(BonePose {
            turn,
            shift: std::array::from_fn(|_| numbers.next()),
        });
    }
    for (point, held) in parts.points.iter_mut().zip(&mut parts.weights) {
        point.place = std::array::from_fn(|_| numbers.next());
        held.bones = std::array::from_fn(|_| {
            u8::try_from(numbers.next().rem_euclid(i16::from(bones))).unwrap_or(0)
        });
        let mut left = 255_i16;
        for share in &mut held.shares {
            let part = numbers.next().rem_euclid(left + 1);
            *share = u8::try_from(part).unwrap_or(0);
            left -= part;
        }
        held.shares[0] += u8::try_from(left).unwrap_or(0);
    }
    Model::make(&parts)
}
