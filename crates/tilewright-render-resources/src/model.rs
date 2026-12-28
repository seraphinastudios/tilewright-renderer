// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reads and makes model files, `tilewright.model/1`. `docs/MODELS.md` defines
//! them; the checks here run in the order that page gives.

use sha2::{Digest, Sha256};
use std::{collections::HashSet, fmt, ops::Range};

/// Most bytes a model file may have.
pub const MAXIMUM_MODEL_BYTES: usize = 4 * 1024 * 1024;
/// Most points of a model, all levels of detail together. Not one more:
/// WebGL 2 takes corner 65,535 for the end of a strip.
pub const MAXIMUM_MODEL_POINTS: usize = 65_535;
/// Most triangles of a model, all levels of detail together.
pub const MAXIMUM_MODEL_TRIANGLES: usize = 131_072;
/// Most levels of detail.
pub const MAXIMUM_MODEL_LEVELS: usize = 3;
/// Most surfaces of a model.
pub const MAXIMUM_MODEL_SURFACES: usize = 16;
/// Most bones of a skeleton.
pub const MAXIMUM_MODEL_BONES: usize = 128;
/// Most movements of a body.
pub const MAXIMUM_MODEL_MOVEMENTS: usize = 64;
/// Most poses of a body, all movements together.
pub const MAXIMUM_MODEL_POSES: usize = 2_048;
/// Most named points of a model.
pub const MAXIMUM_NAMED_POINTS: usize = 64;
/// Longest movement, in milliseconds.
pub const MAXIMUM_MOVEMENT_MILLIS: u16 = 60_000;
/// Most bytes of a name in a model file.
pub const MAXIMUM_MODEL_NAME_BYTES: usize = 40;
/// The `grid` of bodies and pieces, and the finest one of still things.
pub const FINEST_MODEL_GRID: u8 = 12;
/// The coarsest `grid` of still things.
pub const COARSEST_MODEL_GRID: u8 = 8;
/// Steps of [`Movement::stride`] in one tile side.
pub const STRIDE_STEPS: u16 = 256;

const MAGIC: [u8; 4] = *b"TWMD";
const VERSION: u16 = 1;
const HEADER: usize = 64;
const BONE: usize = 48;
const MOVEMENT: usize = 48;
const NAMED_POINT: usize = 48;
const SURFACE: usize = 52;
const POSE: usize = 16;
const POINT: usize = 16;
const WEIGHTS: usize = 8;
const BOTH_SIDES: u8 = 1;
const CUT_OUT: u8 = 2;
const KEEPS_FACING: u8 = 4;
const CLOTHES: u8 = 16;
/// The squared length of a turn that was rounded to whole numbers.
const TURN_SQUARED: std::ops::RangeInclusive<i64> = 32_766 * 32_766..=32_768 * 32_768;

/// What is wrong with a model file. The order is that of the checks: a reader
/// reports the first one.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ModelFault {
    TooLarge,
    NotAModel,
    UnknownVersion,
    BadHeader,
    TooMany,
    WrongLength,
    BadText,
    BadBone,
    BadSkeleton,
    BadMovement,
    BadNamedPoint,
    BadSurface,
    BadLevel,
    BadPose,
    BadPoint,
    BadWeight,
    BadCorner,
    /// Not a fault of the file: a piece does not fit a body.
    WrongSkeleton,
}

impl ModelFault {
    /// The fixed name of the fault, as `docs/MODELS.md` lists it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::TooLarge => "too-large",
            Self::NotAModel => "not-a-model",
            Self::UnknownVersion => "unknown-version",
            Self::BadHeader => "bad-header",
            Self::TooMany => "too-many",
            Self::WrongLength => "wrong-length",
            Self::BadText => "bad-text",
            Self::BadBone => "bad-bone",
            Self::BadSkeleton => "bad-skeleton",
            Self::BadMovement => "bad-movement",
            Self::BadNamedPoint => "bad-named-point",
            Self::BadSurface => "bad-surface",
            Self::BadLevel => "bad-level",
            Self::BadPose => "bad-pose",
            Self::BadPoint => "bad-point",
            Self::BadWeight => "bad-weight",
            Self::BadCorner => "bad-corner",
            Self::WrongSkeleton => "wrong-skeleton",
        }
    }
}

/// A [`ModelFault`] and where it is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModelError {
    pub fault: ModelFault,
    /// The byte of the file where the faulty record begins, or 0.
    pub at: usize,
}

impl fmt::Display for ModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "model file: {} at byte {}",
            self.fault.name(),
            self.at
        )
    }
}

impl std::error::Error for ModelError {}

const fn fault(fault: ModelFault, at: usize) -> ModelError {
    ModelError { fault, at }
}

/// How old the person is whom a body or a piece is made for.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum AgeGroup {
    /// Also whatever is no person.
    #[default]
    Adult,
    Teen,
    Child,
}

impl AgeGroup {
    /// In the order of the numbers in a file.
    pub const ALL: [Self; 3] = [Self::Adult, Self::Teen, Self::Child];

    /// The number it has in a file.
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::Adult => 0,
            Self::Teen => 1,
            Self::Child => 2,
        }
    }

    /// Its word in a recipe.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Adult => "adult",
            Self::Teen => "teen",
            Self::Child => "child",
        }
    }
}

/// What a model file is for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModelKind {
    /// Shapes only.
    Still,
    /// Bones and movements, and shapes if it has any of its own.
    Body,
    /// Shapes that hang on the bones of a body.
    Piece,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelBone {
    pub name: String,
    /// Where its joint is at rest, in steps of the model's grid.
    pub place: [i16; 3],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Movement {
    pub name: String,
    /// How long it takes.
    pub millis: u16,
    /// How many poses it has.
    pub poses: u16,
    /// How far the model goes in one round, in steps of [`STRIDE_STEPS`] to a
    /// tile side; 0 if it stays where it is.
    pub stride: u16,
    /// It stops at its last pose and does not begin again.
    pub stops: bool,
}

impl Movement {
    /// The pose, from 0, that shows `millis` after the movement began.
    #[must_use]
    pub fn pose_at(&self, millis: u64) -> u16 {
        self.pose_of(millis, self.millis)
    }

    /// The pose, from 0, that shows once the model has gone `way`, in the steps
    /// of [`stride`](Self::stride). A way back is below 0: a movement that begins
    /// again runs backwards then, and one that stops stays at its first pose.
    /// `None` for a movement on the spot.
    #[must_use]
    pub fn pose_after(&self, way: i64) -> Option<u16> {
        if self.stride == 0 {
            return None;
        }
        let way = if self.stops {
            way.max(0)
        } else {
            way.rem_euclid(i64::from(self.stride))
        };
        Some(self.pose_of(way.unsigned_abs(), self.stride))
    }

    fn pose_of(&self, passed: u64, length: u16) -> u16 {
        let length = u64::from(length.max(1));
        let last = self.poses.saturating_sub(1);
        if self.stops && passed >= length {
            return last;
        }
        let pose = passed % length * u64::from(self.poses) / length;
        u16::try_from(pose).unwrap_or(last).min(last)
    }
}

/// A place for an effect, a name or a hand.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamedPoint {
    pub name: String,
    /// In steps of the model's grid, with the model at rest.
    pub place: [i16; 3],
    /// 0 for a still thing.
    pub bone: u8,
}

/// How a surface shines.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Finish {
    #[default]
    Plain,
    Cloth,
    Trim,
    Metal,
    Leather,
    Wood,
}

impl Finish {
    const ALL: [Self; 6] = [
        Self::Plain,
        Self::Cloth,
        Self::Trim,
        Self::Metal,
        Self::Leather,
        Self::Wood,
    ];

    /// The number it has in a file.
    #[must_use]
    pub fn number(self) -> u8 {
        match self {
            Self::Plain => 0,
            Self::Cloth => 1,
            Self::Trim => 2,
            Self::Metal => 3,
            Self::Leather => 4,
            Self::Wood => 5,
        }
    }
}

/// A part of a model with one look.
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // The flags of a record, each by itself.
pub struct ModelSurface {
    pub picture: Option<String>,
    /// What the art is multiplied by while it is not dyed.
    pub color: [u8; 3],
    /// Art as light as this gets exactly the colour of a dye. No channel is 0.
    pub level: [u8; 3],
    /// The dye area, 1 to 4, or 0.
    pub area: u8,
    pub finish: Finish,
    pub both_sides: bool,
    /// Its directions count from behind as well, as leaves want it whose directions
    /// point out of the crown. Otherwise the back faces the other way. Only with
    /// `both_sides`.
    pub keeps_facing: bool,
    /// Nothing shows where the picture covers less than half.
    pub cut_out: bool,
    /// These are clothes. All else counts as skin where a person has to be
    /// dressed; see [`Model::age_group`].
    pub clothes: bool,
    /// How many times the picture fits into the reach of
    /// [`ModelPoint::texture`]. Not 0.
    pub repeat: u8,
}

/// How much of the points and corners one level of detail has.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelLevel {
    pub points: u32,
    /// For each surface.
    pub corners: Vec<u32>,
}

/// Where a bone is in a pose: from the model at rest to the model in the pose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BonePose {
    /// A quaternion x, y, z, w, times 32,767.
    pub turn: [i16; 4],
    /// In steps of the model's grid.
    pub shift: [i16; 3],
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ModelPoint {
    /// In steps of the model's grid, with the model at rest.
    pub place: [i16; 3],
    /// How much of the light the art keeps here, 255 for all.
    pub shade: u8,
    /// Which way the surface faces. Only the direction counts.
    pub facing: [i8; 3],
    pub surface: u8,
    /// The place in the picture is this times the surface's `repeat` / 65,536.
    pub texture: [u16; 2],
}

/// The bones that hold a point, and how much each counts, together 255.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PointWeights {
    pub bones: [u8; 4],
    pub shares: [u8; 4],
}

/// A model in parts, to make a file from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelParts {
    pub kind: ModelKind,
    /// [`AgeGroup::Adult`] for a still thing.
    pub age_group: AgeGroup,
    pub grid: u8,
    /// For a piece, the checksum of the skeleton it fits. A body's is worked
    /// out and a still thing has none, so there it does not count.
    pub skeleton: [u8; 32],
    /// For a piece, how many bones that skeleton has. A body's are counted and a
    /// still thing has none.
    pub skeleton_bones: u8,
    pub license: String,
    pub author: String,
    pub source: String,
    pub bones: Vec<ModelBone>,
    pub movements: Vec<Movement>,
    pub named_points: Vec<NamedPoint>,
    pub surfaces: Vec<ModelSurface>,
    pub levels: Vec<ModelLevel>,
    /// Pose by pose, and in each bone by bone.
    pub poses: Vec<BonePose>,
    pub points: Vec<ModelPoint>,
    /// One for each point, or none for a still thing.
    pub weights: Vec<PointWeights>,
    /// Level by level, and in each surface by surface.
    pub corners: Vec<u16>,
}

/// The smallest and largest places of something, in steps of the grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GridBox {
    pub low: [i16; 3],
    pub high: [i16; 3],
}

impl GridBox {
    fn around(kept: Option<Self>, place: [i16; 3]) -> Self {
        let kept = kept.unwrap_or(Self {
            low: place,
            high: place,
        });
        Self {
            low: std::array::from_fn(|axis| kept.low[axis].min(place[axis])),
            high: std::array::from_fn(|axis| kept.high[axis].max(place[axis])),
        }
    }
}

/// Where each block of a file lies.
#[derive(Clone, Debug, Default)]
struct Blocks {
    credits: Range<usize>,
    bones: Range<usize>,
    movements: Range<usize>,
    named_points: Range<usize>,
    surfaces: Range<usize>,
    levels: Range<usize>,
    poses: Range<usize>,
    points: Range<usize>,
    weights: Range<usize>,
    corners: Range<usize>,
}

/// The header's counts.
#[derive(Clone, Copy, Debug)]
struct Counts {
    points: usize,
    corners: usize,
    poses: usize,
    levels: usize,
    surfaces: usize,
    bones: usize,
    movements: usize,
    named_points: usize,
    credits: [usize; 3],
}

/// A checked model file.
#[derive(Clone, Debug)]
pub struct Model {
    bytes: Vec<u8>,
    blocks: Blocks,
    kind: ModelKind,
    age_group: AgeGroup,
    grid: u8,
    skeleton: [u8; 32],
    skeleton_bones: u8,
    credits: [String; 3],
    bones: Vec<ModelBone>,
    movements: Vec<Movement>,
    named_points: Vec<NamedPoint>,
    surfaces: Vec<ModelSurface>,
    levels: Vec<ModelLevel>,
    /// One for each bone of the skeleton, `None` if it holds no point, or one for
    /// a still thing.
    boxes: Vec<Option<GridBox>>,
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    std::array::from_fn(|index| bytes.get(at + index).copied().unwrap_or(0))
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(array(bytes, at))
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    // Every supported target has at least 32-bit addresses.
    usize::try_from(u32::from_le_bytes(array(bytes, at))).unwrap_or(usize::MAX)
}

fn i16s_at<const N: usize>(bytes: &[u8], at: usize) -> [i16; N] {
    std::array::from_fn(|index| i16::from_le_bytes(array(bytes, at + 2 * index)))
}

const fn padded(length: usize) -> usize {
    length.next_multiple_of(4)
}

/// A name's field: the name, then zeros. `None` if it is no name.
fn name_at(bytes: &[u8], at: usize) -> Option<String> {
    let field: [u8; MAXIMUM_MODEL_NAME_BYTES] = array(bytes, at);
    let length = field.iter().position(|byte| *byte == 0);
    let (name, rest) = field.split_at(length.unwrap_or(field.len()));
    let first = *name.first()?;
    let word = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_';
    let fits = word(first)
        && name
            .iter()
            .all(|byte| word(*byte) || matches!(byte, b'.' | b'-'));
    (fits && rest.iter().all(|byte| *byte == 0))
        .then(|| name.iter().copied().map(char::from).collect())
}

/// Reads the records of one block. `record` gives `None` for a broken one.
fn records<T>(
    block: &Range<usize>,
    size: usize,
    broken: ModelFault,
    mut record: impl FnMut(usize) -> Option<T>,
) -> Result<Vec<T>, ModelError> {
    block
        .clone()
        .step_by(size)
        .map(|at| record(at).ok_or(fault(broken, at)))
        .collect()
}

impl Counts {
    fn read(bytes: &[u8]) -> Self {
        let one = |at: usize| usize::from(bytes[at]);
        Self {
            points: u32_at(bytes, 12),
            corners: u32_at(bytes, 16),
            poses: usize::from(u16_at(bytes, 20)),
            levels: one(22),
            surfaces: one(23),
            bones: one(24),
            movements: one(25),
            named_points: one(26),
            credits: [one(27), one(28), one(29)],
        }
    }

    /// Whether the kind allows these counts at all.
    fn suit(&self, kind: ModelKind) -> bool {
        let parts = [self.points, self.corners, self.surfaces];
        let shaped = self.levels > 0 && parts.iter().all(|count| *count > 0);
        let empty = self.levels == 0 && parts.iter().all(|count| *count == 0);
        let moving = self.movements > 0 && self.poses > 0;
        let unmoved = self.movements == 0 && self.poses == 0;
        match kind {
            ModelKind::Still => shaped && unmoved && self.bones == 0,
            ModelKind::Body => (shaped || empty) && moving && self.bones > 0,
            ModelKind::Piece => shaped && unmoved && self.bones > 0,
        }
    }

    const fn within_limits(&self) -> bool {
        self.points <= MAXIMUM_MODEL_POINTS
            && self.corners <= 3 * MAXIMUM_MODEL_TRIANGLES
            && self.poses <= MAXIMUM_MODEL_POSES
            && self.levels <= MAXIMUM_MODEL_LEVELS
            && self.surfaces <= MAXIMUM_MODEL_SURFACES
            && self.bones <= MAXIMUM_MODEL_BONES
            && self.movements <= MAXIMUM_MODEL_MOVEMENTS
            && self.named_points <= MAXIMUM_NAMED_POINTS
    }

    /// Only for counts within the limits: then nothing here overflows.
    fn blocks(&self, kind: ModelKind) -> Blocks {
        let mut end = HEADER;
        let mut next = |length: usize| {
            let start = end;
            end += padded(length);
            start..end
        };
        let own = usize::from(kind == ModelKind::Body);
        let held = usize::from(kind != ModelKind::Still);
        Blocks {
            credits: next(self.credits.iter().sum()),
            bones: next(BONE * self.bones * own),
            movements: next(MOVEMENT * self.movements),
            named_points: next(NAMED_POINT * self.named_points),
            surfaces: next(SURFACE * self.surfaces),
            levels: next(4 * self.levels * (1 + self.surfaces)),
            poses: next(POSE * self.poses * self.bones),
            points: next(POINT * self.points),
            weights: next(WEIGHTS * self.points * held),
            corners: next(2 * self.corners),
        }
    }
}

impl Model {
    /// Reads and checks a file. The checks need no more memory than a few
    /// times the length of the file.
    ///
    /// # Errors
    /// The first fault, in the order of [`ModelFault`].
    pub fn read(bytes: &[u8]) -> Result<Self, ModelError> {
        if bytes.len() > MAXIMUM_MODEL_BYTES {
            return Err(fault(ModelFault::TooLarge, 0));
        }
        if bytes.len() < HEADER || array(bytes, 0) != MAGIC {
            return Err(fault(ModelFault::NotAModel, 0));
        }
        if u16_at(bytes, 4) != VERSION {
            return Err(fault(ModelFault::UnknownVersion, 4));
        }
        let bad_header = fault(ModelFault::BadHeader, 0);
        let (kind, grids) = match bytes[6] {
            0 => (ModelKind::Still, COARSEST_MODEL_GRID..=FINEST_MODEL_GRID),
            1 => (ModelKind::Body, FINEST_MODEL_GRID..=FINEST_MODEL_GRID),
            2 => (ModelKind::Piece, FINEST_MODEL_GRID..=FINEST_MODEL_GRID),
            _ => return Err(bad_header),
        };
        let counts = Counts::read(bytes);
        let Some(age_group) = AgeGroup::ALL.get(usize::from(bytes[30])).copied() else {
            return Err(bad_header);
        };
        let skeleton: [u8; 32] = array(bytes, 32);
        if !grids.contains(&bytes[7])
            || !counts.suit(kind)
            || (kind == ModelKind::Still && age_group != AgeGroup::Adult)
            || bytes[31] != 0
            || (skeleton == [0; 32]) != (kind == ModelKind::Still)
        {
            return Err(bad_header);
        }
        if !counts.within_limits() {
            return Err(fault(ModelFault::TooMany, 0));
        }
        let blocks = counts.blocks(kind);
        if blocks.corners.end != bytes.len() || u32_at(bytes, 8) != bytes.len() {
            return Err(fault(ModelFault::WrongLength, 8));
        }

        let credits = read_credits(bytes, &blocks.credits, counts.credits)?;
        let bones = read_bones(bytes, &blocks.bones)?;
        if kind == ModelKind::Body && digest(&bytes[blocks.bones.clone()]) != skeleton {
            return Err(fault(ModelFault::BadSkeleton, 32));
        }
        let movements = read_movements(bytes, &blocks.movements, counts.poses)?;
        let named_points = read_named_points(bytes, &blocks.named_points, counts.bones)?;
        let surfaces = read_surfaces(bytes, &blocks.surfaces)?;
        let levels = read_levels(bytes, &blocks.levels, &counts)?;
        let mut model = Self {
            bytes: Vec::new(),
            blocks,
            kind,
            age_group,
            grid: bytes[7],
            skeleton,
            skeleton_bones: bytes[24],
            credits,
            bones,
            movements,
            named_points,
            surfaces,
            levels,
            boxes: vec![None; counts.bones.max(1)],
        };
        check_poses(bytes, &model.blocks.poses)?;
        model.check_points(bytes)?;
        model.check_weights(bytes)?;
        model.check_corners(bytes, counts.corners)?;
        model.bytes = bytes.to_vec();
        Ok(model)
    }

    fn check_points(&mut self, bytes: &[u8]) -> Result<(), ModelError> {
        for at in self.blocks.points.clone().step_by(POINT) {
            let facing: [u8; 3] = array(bytes, at + 8);
            if u16_at(bytes, at + 6) > 255
                || facing == [0; 3]
                || usize::from(bytes[at + 11]) >= self.surfaces.len()
            {
                return Err(fault(ModelFault::BadPoint, at));
            }
            if self.kind == ModelKind::Still {
                self.boxes[0] = Some(GridBox::around(self.boxes[0], i16s_at(bytes, at)));
            }
        }
        Ok(())
    }

    fn check_weights(&mut self, bytes: &[u8]) -> Result<(), ModelError> {
        let points = self.blocks.points.clone().step_by(POINT);
        for (at, point) in self.blocks.weights.clone().step_by(WEIGHTS).zip(points) {
            let held = weights_at(bytes, at);
            let sum: u16 = held.shares.iter().copied().map(u16::from).sum();
            if held.bones.iter().any(|bone| *bone >= self.skeleton_bones) || sum != 255 {
                return Err(fault(ModelFault::BadWeight, at));
            }
            for (bone, share) in held.bones.into_iter().zip(held.shares) {
                if share > 0 {
                    let kept = &mut self.boxes[usize::from(bone)];
                    *kept = Some(GridBox::around(*kept, i16s_at(bytes, point)));
                }
            }
        }
        Ok(())
    }

    fn check_corners(&self, bytes: &[u8], corners: usize) -> Result<(), ModelError> {
        let mut at = self.blocks.corners.start;
        let mut first = 0;
        for level in &self.levels {
            let points = first..first + index(level.points);
            for (surface, count) in level.corners.iter().enumerate() {
                for _ in 0..*count {
                    let point = usize::from(u16_at(bytes, at));
                    let named = self.blocks.points.start + point * POINT + 11;
                    if !points.contains(&point) || usize::from(bytes[named]) != surface {
                        return Err(fault(ModelFault::BadCorner, at));
                    }
                    at += 2;
                }
            }
            first = points.end;
        }
        let end = self.blocks.corners.start + 2 * corners;
        if bytes[end..self.blocks.corners.end]
            .iter()
            .any(|byte| *byte != 0)
        {
            return Err(fault(ModelFault::BadCorner, end));
        }
        Ok(())
    }

    /// Makes a file of parts and checks it like any other.
    ///
    /// # Errors
    /// The first fault that the file would have.
    pub fn make(parts: &ModelParts) -> Result<Self, ModelError> {
        Self::read(&encode(parts)?)
    }

    /// The file.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[must_use]
    pub const fn kind(&self) -> ModelKind {
        self.kind
    }

    /// How old the person is whom this body or piece is made for. Nobody plays a
    /// younger one than an adult, and it is always dressed. A reader does not
    /// test that; `tilewright-render check` does.
    #[must_use]
    pub const fn age_group(&self) -> AgeGroup {
        self.age_group
    }

    /// Two to the power of this is how many steps a tile side has.
    #[must_use]
    pub const fn grid(&self) -> u8 {
        self.grid
    }

    /// The checksum of the skeleton, all 0 for a still thing.
    #[must_use]
    pub const fn skeleton(&self) -> [u8; 32] {
        self.skeleton
    }

    /// How many bones the skeleton has, a piece's too.
    #[must_use]
    pub const fn skeleton_bones(&self) -> u8 {
        self.skeleton_bones
    }

    /// Whether this piece was made for the skeleton and the age group of `body`.
    ///
    /// # Errors
    /// [`ModelFault::WrongSkeleton`] if not, or if the two are not a piece and a
    /// body.
    pub fn fits(&self, body: &Self) -> Result<(), ModelError> {
        if self.kind == ModelKind::Piece
            && body.kind == ModelKind::Body
            && self.skeleton == body.skeleton
            && self.skeleton_bones == body.skeleton_bones
            && self.age_group == body.age_group
        {
            Ok(())
        } else {
            Err(fault(ModelFault::WrongSkeleton, 32))
        }
    }

    #[must_use]
    pub fn license(&self) -> &str {
        &self.credits[0]
    }

    #[must_use]
    pub fn author(&self) -> &str {
        &self.credits[1]
    }

    #[must_use]
    pub fn source(&self) -> &str {
        &self.credits[2]
    }

    /// A body's bones; a piece has none of its own.
    #[must_use]
    pub fn bones(&self) -> &[ModelBone] {
        &self.bones
    }

    #[must_use]
    pub fn movements(&self) -> &[Movement] {
        &self.movements
    }

    /// A movement by its name, and the number of its first pose among all poses
    /// of the body.
    #[must_use]
    pub fn movement(&self, name: &str) -> Option<(&Movement, usize)> {
        let mut first = 0;
        for movement in &self.movements {
            if movement.name == name {
                return Some((movement, first));
            }
            first += usize::from(movement.poses);
        }
        None
    }

    #[must_use]
    pub fn named_points(&self) -> &[NamedPoint] {
        &self.named_points
    }

    #[must_use]
    pub fn surfaces(&self) -> &[ModelSurface] {
        &self.surfaces
    }

    #[must_use]
    pub fn levels(&self) -> &[ModelLevel] {
        &self.levels
    }

    /// For each bone of the skeleton the box around the points it holds, `None` if
    /// it holds none; or one box around a still thing.
    #[must_use]
    pub fn boxes(&self) -> &[Option<GridBox>] {
        &self.boxes
    }

    #[must_use]
    pub fn point_count(&self) -> usize {
        self.blocks.points.len() / POINT
    }

    #[must_use]
    pub fn point(&self, number: usize) -> Option<ModelPoint> {
        (number < self.point_count())
            .then(|| point_at(&self.bytes, self.blocks.points.start + number * POINT))
    }

    /// The bones that hold a point; `None` for a still thing, too.
    #[must_use]
    pub fn weights(&self, number: usize) -> Option<PointWeights> {
        (number < self.blocks.weights.len() / WEIGHTS)
            .then(|| weights_at(&self.bytes, self.blocks.weights.start + number * WEIGHTS))
    }

    /// How many poses a body has, all movements together.
    #[must_use]
    pub fn pose_count(&self) -> usize {
        self.blocks.poses.len() / POSE / usize::from(self.skeleton_bones.max(1))
    }

    /// Where a bone is in a pose, counted among all poses.
    #[must_use]
    pub fn bone_pose(&self, pose: usize, bone: usize) -> Option<BonePose> {
        let bones = usize::from(self.skeleton_bones);
        (pose < self.pose_count() && bone < bones).then(|| {
            let at = self.blocks.poses.start + (pose * bones + bone) * POSE;
            BonePose {
                turn: i16s_at(&self.bytes, at),
                shift: i16s_at(&self.bytes, at + 8),
            }
        })
    }

    /// The numbers of the points at the corners of all triangles.
    #[must_use]
    pub fn corners(&self) -> impl ExactSizeIterator<Item = u16> + '_ {
        let count: u32 = self.levels.iter().flat_map(|level| &level.corners).sum();
        let start = self.blocks.corners.start;
        (0..index(count)).map(move |corner| u16_at(&self.bytes, start + 2 * corner))
    }

    /// The block of points as a graphics card takes it, 16 bytes a point.
    #[must_use]
    pub fn point_block(&self) -> &[u8] {
        &self.bytes[self.blocks.points.clone()]
    }

    /// The block of weights as a graphics card takes it, 8 bytes a point; empty
    /// for a still thing.
    #[must_use]
    pub fn weight_block(&self) -> &[u8] {
        &self.bytes[self.blocks.weights.clone()]
    }

    /// The block of corners as a graphics card takes it, 2 bytes each, filled up
    /// with zeros to a multiple of 4.
    #[must_use]
    pub fn corner_block(&self) -> &[u8] {
        &self.bytes[self.blocks.corners.clone()]
    }

    /// The block of poses as a graphics card takes it, 16 bytes a bone.
    #[must_use]
    pub fn pose_block(&self) -> &[u8] {
        &self.bytes[self.blocks.poses.clone()]
    }

    /// The model in parts, from which [`Model::make`] makes the same file.
    #[must_use]
    pub fn parts(&self) -> ModelParts {
        let bones = usize::from(self.skeleton_bones);
        ModelParts {
            kind: self.kind,
            age_group: self.age_group,
            grid: self.grid,
            skeleton: self.skeleton,
            skeleton_bones: self.skeleton_bones,
            license: self.credits[0].clone(),
            author: self.credits[1].clone(),
            source: self.credits[2].clone(),
            bones: self.bones.clone(),
            movements: self.movements.clone(),
            named_points: self.named_points.clone(),
            surfaces: self.surfaces.clone(),
            levels: self.levels.clone(),
            poses: (0..self.pose_count())
                .flat_map(|pose| (0..bones).filter_map(move |bone| self.bone_pose(pose, bone)))
                .collect(),
            points: (0..self.point_count())
                .filter_map(|number| self.point(number))
                .collect(),
            weights: (0..self.point_count())
                .filter_map(|number| self.weights(number))
                .collect(),
            corners: self.corners().collect(),
        }
    }
}

fn index(count: u32) -> usize {
    usize::try_from(count).unwrap_or(usize::MAX)
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn point_at(bytes: &[u8], at: usize) -> ModelPoint {
    let facing: [u8; 3] = array(bytes, at + 8);
    ModelPoint {
        place: i16s_at(bytes, at),
        shade: bytes[at + 6],
        facing: facing.map(|byte| i8::from_le_bytes([byte])),
        surface: bytes[at + 11],
        texture: [u16_at(bytes, at + 12), u16_at(bytes, at + 14)],
    }
}

fn weights_at(bytes: &[u8], at: usize) -> PointWeights {
    PointWeights {
        bones: array(bytes, at),
        shares: array(bytes, at + 4),
    }
}

fn read_credits(
    bytes: &[u8],
    block: &Range<usize>,
    lengths: [usize; 3],
) -> Result<[String; 3], ModelError> {
    let mut at = block.start;
    let mut credits = [const { String::new() }; 3];
    for (credit, length) in credits.iter_mut().zip(lengths) {
        let text = std::str::from_utf8(&bytes[at..at + length])
            .ok()
            .filter(|text| !text.is_empty())
            .filter(|text| !text.bytes().any(|byte| byte.is_ascii_control()))
            .ok_or(fault(ModelFault::BadText, at))?;
        text.clone_into(credit);
        at += length;
    }
    if bytes[at..block.end].iter().any(|byte| *byte != 0) {
        return Err(fault(ModelFault::BadText, at));
    }
    Ok(credits)
}

fn read_bones(bytes: &[u8], block: &Range<usize>) -> Result<Vec<ModelBone>, ModelError> {
    let mut names = HashSet::new();
    records(block, BONE, ModelFault::BadBone, |at| {
        let name = name_at(bytes, at)?;
        (names.insert(name.clone()) && u16_at(bytes, at + 46) == 0).then(|| ModelBone {
            name,
            place: i16s_at(bytes, at + 40),
        })
    })
}

fn read_movements(
    bytes: &[u8],
    block: &Range<usize>,
    poses: usize,
) -> Result<Vec<Movement>, ModelError> {
    let mut names = HashSet::new();
    let mut sum = 0;
    let movements = records(block, MOVEMENT, ModelFault::BadMovement, |at| {
        let movement = Movement {
            name: name_at(bytes, at)?,
            millis: u16_at(bytes, at + 40),
            poses: u16_at(bytes, at + 42),
            stride: u16_at(bytes, at + 44),
            stops: match bytes[at + 46] {
                0 => false,
                1 => true,
                _ => return None,
            },
        };
        sum += usize::from(movement.poses);
        (names.insert(movement.name.clone())
            && (1..=MAXIMUM_MOVEMENT_MILLIS).contains(&movement.millis)
            && movement.poses > 0
            && bytes[at + 47] == 0)
            .then_some(movement)
    })?;
    if sum == poses {
        Ok(movements)
    } else {
        Err(fault(ModelFault::BadMovement, block.start))
    }
}

fn read_named_points(
    bytes: &[u8],
    block: &Range<usize>,
    bones: usize,
) -> Result<Vec<NamedPoint>, ModelError> {
    let mut names = HashSet::new();
    records(block, NAMED_POINT, ModelFault::BadNamedPoint, |at| {
        let point = NamedPoint {
            name: name_at(bytes, at)?,
            place: i16s_at(bytes, at + 40),
            bone: bytes[at + 46],
        };
        // A still thing has no bones, and all its points name bone 0.
        (names.insert(point.name.clone())
            && usize::from(point.bone) < bones.max(1)
            && bytes[at + 47] == 0)
            .then_some(point)
    })
}

fn read_surfaces(bytes: &[u8], block: &Range<usize>) -> Result<Vec<ModelSurface>, ModelError> {
    records(block, SURFACE, ModelFault::BadSurface, |at| {
        let unnamed = array::<MAXIMUM_MODEL_NAME_BYTES>(bytes, at)
            .iter()
            .all(|byte| *byte == 0);
        let picture = if unnamed {
            None
        } else {
            Some(name_at(bytes, at)?)
        };
        let flags = bytes[at + 48];
        let surface = ModelSurface {
            picture,
            color: array(bytes, at + 40),
            level: array(bytes, at + 43),
            area: bytes[at + 46],
            finish: *Finish::ALL.get(usize::from(bytes[at + 47]))?,
            both_sides: flags & BOTH_SIDES != 0,
            keeps_facing: flags & KEEPS_FACING != 0,
            cut_out: flags & CUT_OUT != 0,
            clothes: flags & CLOTHES != 0,
            repeat: bytes[at + 49],
        };
        (flags & !(BOTH_SIDES | CUT_OUT | KEEPS_FACING | CLOTHES) == 0
            && (surface.both_sides || !surface.keeps_facing)
            && usize::from(surface.area) <= crate::DYE_AREAS
            && !surface.level.contains(&0)
            && surface.repeat > 0
            && (surface.picture.is_some() || !surface.cut_out)
            && u16_at(bytes, at + 50) == 0)
            .then_some(surface)
    })
}

fn read_levels(
    bytes: &[u8],
    block: &Range<usize>,
    counts: &Counts,
) -> Result<Vec<ModelLevel>, ModelError> {
    let (mut points, mut corners) = (0_u64, 0_u64);
    let number = |at: usize| u32::from_le_bytes(array(bytes, at));
    let size = 4 * (1 + counts.surfaces);
    let levels = records(block, size, ModelFault::BadLevel, |at| {
        let level = ModelLevel {
            points: number(at),
            corners: (1..=counts.surfaces)
                .map(|surface| number(at + 4 * surface))
                .collect(),
        };
        points += u64::from(level.points);
        corners += level.corners.iter().copied().map(u64::from).sum::<u64>();
        (level.points > 0
            && level.corners.iter().any(|count| *count > 0)
            && level.corners.iter().all(|count| count.is_multiple_of(3)))
        .then_some(level)
    })?;
    if usize::try_from(points) == Ok(counts.points)
        && usize::try_from(corners) == Ok(counts.corners)
    {
        Ok(levels)
    } else {
        Err(fault(ModelFault::BadLevel, block.start))
    }
}

fn check_poses(bytes: &[u8], block: &Range<usize>) -> Result<(), ModelError> {
    for at in block.clone().step_by(POSE) {
        let turn: [i16; 4] = i16s_at(bytes, at);
        let squared: i64 = turn.iter().map(|part| i64::from(*part).pow(2)).sum();
        // Without i16::MIN every number of a matrix fits into 32 bits.
        if turn.contains(&i16::MIN)
            || !TURN_SQUARED.contains(&squared)
            || u16_at(bytes, at + 14) != 0
        {
            return Err(fault(ModelFault::BadPose, at));
        }
    }
    Ok(())
}

/// Writes the file without judging it, except for what it cannot hold at all.
fn encode(parts: &ModelParts) -> Result<Vec<u8>, ModelError> {
    let too_many = fault(ModelFault::TooMany, 0);
    let bones = match parts.kind {
        ModelKind::Still => 0,
        ModelKind::Body => parts.bones.len(),
        ModelKind::Piece => usize::from(parts.skeleton_bones),
    };
    let byte = |count: usize| u8::try_from(count).map_err(|_| too_many);
    let credits = [&parts.license, &parts.author, &parts.source];
    let mut credit_lengths = [0; 3];
    for (length, credit) in credit_lengths.iter_mut().zip(credits) {
        *length = u8::try_from(credit.len()).map_err(|_| fault(ModelFault::BadText, 0))?;
    }
    let poses = parts.poses.len() / bones.max(1);
    if poses * bones != parts.poses.len() {
        return Err(fault(ModelFault::BadPose, 0));
    }
    let held = if parts.kind == ModelKind::Still {
        0
    } else {
        parts.points.len()
    };
    if parts.weights.len() != held {
        return Err(fault(ModelFault::BadWeight, 0));
    }
    if parts.kind != ModelKind::Body && !parts.bones.is_empty() {
        return Err(fault(ModelFault::BadBone, 0));
    }
    let bone_block = bone_block(&parts.bones)?;

    let mut file = Vec::new();
    file.extend(MAGIC);
    file.extend(VERSION.to_le_bytes());
    file.push(match parts.kind {
        ModelKind::Still => 0,
        ModelKind::Body => 1,
        ModelKind::Piece => 2,
    });
    file.push(parts.grid);
    file.extend([0; 4]); // The length, once it is known.
    for count in [parts.points.len(), parts.corners.len()] {
        file.extend(u32::try_from(count).map_err(|_| too_many)?.to_le_bytes());
    }
    file.extend(u16::try_from(poses).map_err(|_| too_many)?.to_le_bytes());
    for count in [
        parts.levels.len(),
        parts.surfaces.len(),
        bones,
        parts.movements.len(),
        parts.named_points.len(),
    ] {
        file.push(byte(count)?);
    }
    file.extend(credit_lengths);
    file.extend([parts.age_group.number(), 0]);
    file.extend(match parts.kind {
        ModelKind::Still => [0; 32],
        ModelKind::Body => digest(&bone_block),
        ModelKind::Piece => parts.skeleton,
    });
    for credit in credits {
        file.extend(credit.bytes());
    }
    file.resize(padded(file.len()), 0);
    file.extend(bone_block);
    encode_records(parts, &mut file)?;
    file.resize(padded(file.len()), 0);
    let length = u32::try_from(file.len()).map_err(|_| fault(ModelFault::TooLarge, 0))?;
    file[8..12].copy_from_slice(&length.to_le_bytes());
    Ok(file)
}

fn encode_records(parts: &ModelParts, file: &mut Vec<u8>) -> Result<(), ModelError> {
    for movement in &parts.movements {
        file.extend(name_field(&movement.name, ModelFault::BadMovement)?);
        for number in [movement.millis, movement.poses, movement.stride] {
            file.extend(number.to_le_bytes());
        }
        file.extend([u8::from(movement.stops), 0]);
    }
    for point in &parts.named_points {
        file.extend(name_field(&point.name, ModelFault::BadNamedPoint)?);
        file.extend(point.place.iter().flat_map(|part| part.to_le_bytes()));
        file.extend([point.bone, 0]);
    }
    for surface in &parts.surfaces {
        file.extend(match &surface.picture {
            Some(name) => name_field(name, ModelFault::BadSurface)?,
            None => [0; MAXIMUM_MODEL_NAME_BYTES],
        });
        file.extend(surface.color);
        file.extend(surface.level);
        file.extend([surface.area, surface.finish.number()]);
        let both = if surface.both_sides { BOTH_SIDES } else { 0 };
        let cut = if surface.cut_out { CUT_OUT } else { 0 };
        let keeps = if surface.keeps_facing {
            KEEPS_FACING
        } else {
            0
        };
        let clothes = if surface.clothes { CLOTHES } else { 0 };
        file.extend([both | cut | keeps | clothes, surface.repeat, 0, 0]);
    }
    for level in &parts.levels {
        if level.corners.len() != parts.surfaces.len() {
            return Err(fault(ModelFault::BadLevel, 0));
        }
        file.extend(level.points.to_le_bytes());
        file.extend(level.corners.iter().flat_map(|count| count.to_le_bytes()));
    }
    for pose in &parts.poses {
        file.extend(pose.turn.iter().flat_map(|part| part.to_le_bytes()));
        file.extend(pose.shift.iter().flat_map(|part| part.to_le_bytes()));
        file.extend([0; 2]);
    }
    for point in &parts.points {
        file.extend(point.place.iter().flat_map(|part| part.to_le_bytes()));
        file.extend([point.shade, 0]);
        file.extend(point.facing.iter().flat_map(|part| part.to_le_bytes()));
        file.push(point.surface);
        file.extend(point.texture.iter().flat_map(|part| part.to_le_bytes()));
    }
    for held in &parts.weights {
        file.extend(held.bones);
        file.extend(held.shares);
    }
    file.extend(parts.corners.iter().flat_map(|corner| corner.to_le_bytes()));
    Ok(())
}

fn bone_block(bones: &[ModelBone]) -> Result<Vec<u8>, ModelError> {
    let mut block = Vec::with_capacity(bones.len() * BONE);
    for bone in bones {
        block.extend(name_field(&bone.name, ModelFault::BadBone)?);
        block.extend(bone.place.iter().flat_map(|part| part.to_le_bytes()));
        block.extend([0; 2]);
    }
    Ok(block)
}

/// The field of a name. Zeros at its end would be lost, and a name of nothing
/// else would read as no picture.
fn name_field(
    name: &str,
    broken: ModelFault,
) -> Result<[u8; MAXIMUM_MODEL_NAME_BYTES], ModelError> {
    if name.is_empty() || name.contains('\0') {
        return Err(fault(broken, 0));
    }
    let mut field = [0; MAXIMUM_MODEL_NAME_BYTES];
    field
        .get_mut(..name.len())
        .ok_or(fault(broken, 0))?
        .copy_from_slice(name.as_bytes());
    Ok(field)
}
