// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The named blocks behind the corners of a model file: what a program that makes poses
//! or lets cloth swing has to know. `docs/MODELS.md` defines them; the checks here run in
//! the order that page gives.

use crate::model::{
    MAXIMUM_MODEL_BONES, MAXIMUM_MOVEMENT_MILLIS, ModelBone, ModelError, ModelFault, ModelKind,
    NamedPoint, array, fault, i16s_at, padded, u16_at, u32_at,
};
use std::ops::Range;

/// Most named blocks of a model file, those that nobody knows included.
pub const MAXIMUM_MODEL_BLOCKS: usize = 32;
/// Most legs of a body.
pub const MAXIMUM_MODEL_LEGS: usize = 8;
/// Most legs and arms of a body together.
pub const MAXIMUM_MODEL_LIMBS: usize = 16;
/// Most chains of cloth bones in a model.
pub const MAXIMUM_CLOTH_CHAINS: usize = 12;
/// Most links of one chain.
pub const MAXIMUM_CLOTH_LINKS: usize = 6;
/// The largest number of a [`ClothLink::spring`].
pub const MAXIMUM_SPRING: f32 = 256.0;

/// The name and the length of a block.
const FRAME: usize = 8;
const CHANGE: usize = 12;
const LIMB: usize = 24;
const MARK: usize = 4;
const CLOTH: usize = 8;
const CHAIN: usize = 12;
const LINK: usize = 28;
/// Steps of a [`ClothLink::spring`] after which a tenth may be left: two seconds.
const CALM_STEPS: usize = 120;
const _: () = assert!(MAXIMUM_MODEL_BONES <= 128, "`Bones::taken` has 128 bits");

/// A named block as it is in the file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelBlock {
    /// Four of `A` to `Z` and `0` to `9`.
    pub name: [u8; 4],
    /// Without the zeros that fill it up.
    pub data: Vec<u8>,
}

/// How a body goes over into a movement and out of it: a record of `MOVE`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // The flags of a record, each by itself.
pub struct MovementChange {
    /// The posture at the beginning: 0 for standing, and any other number for one seat or
    /// one way to lie. Two movements meet softly if their postures are the same.
    pub begins: u8,
    /// The posture at the end.
    pub ends: u8,
    /// How long the change into it takes, in 60ths of a second; 0 for a jump.
    pub into: u8,
    /// How long the change out of it takes, in 60ths of a second; 0 for a jump.
    pub out: u8,
    /// Its feet may be led to the ground.
    pub feet_reach: bool,
    /// Its upper body may lie over the legs of another movement.
    pub over_legs: bool,
    /// It may be played backwards.
    pub backwards: bool,
    /// Movements of the same gait keep their beat from one to the other; 0 for none.
    pub gait: u8,
    /// The shortest and the longest round in milliseconds, or 0 and 0 if it does not say.
    pub rounds: [u16; 2],
}

/// Which feet are on the ground in a pose: a record of `MARK`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PoseMark {
    /// For the first leg 1 for its heel and 2 for its ball, for the second 4 and 8, and
    /// so on.
    pub ground: u16,
    /// How much of the height of a heel the body rises, in 255ths.
    pub rise: u8,
    /// Where in its beat the pose is, in 256ths; 0 where the first leg lands.
    pub beat: u8,
}

impl PoseMark {
    /// Whether the heel and the ball of a leg are on the ground. Legs count from 0, in
    /// the order of the limbs and without the arms.
    #[must_use]
    pub const fn leg(self, number: usize) -> [bool; 2] {
        if number >= MAXIMUM_MODEL_LEGS {
            return [false; 2];
        }
        let bits = self.ground >> (2 * number);
        [bits & 1 != 0, bits & 2 != 0]
    }
}

/// A leg or an arm: a record of `LIMB`. Bones and named points go by their numbers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Limb {
    /// An arm, and otherwise a leg.
    pub arm: bool,
    /// The bone of the trunk that it hangs on, directly or not.
    pub trunk: u8,
    pub upper: u8,
    pub lower: u8,
    /// A third long bone between the lower one and the end, as many animals have it.
    pub third: Option<u8>,
    /// The foot, the paw, the hoof or the hand.
    pub end: u8,
    /// What bends at the end: the toes or the fingers.
    pub tip: Option<u8>,
    /// The axis around which it bends, with the model at rest. Only the direction counts.
    pub hinge: [i8; 3],
    /// The least and the most that the lower bone is bent against the upper one, in
    /// degrees; 0 is straight.
    pub bend: [u8; 2],
    /// The most that the end is turned against the bone above it, in degrees.
    pub end_turn: u8,
    /// The same for the tip; 0 without one.
    pub tip_turn: u8,
    /// Named points where the foot touches the ground. An arm has none.
    pub heel: Option<u8>,
    pub ball: Option<u8>,
    pub toe: Option<u8>,
    /// How far the end may be led up, in 4,096ths of the length of the limb.
    pub up: u16,
    /// How far down.
    pub down: u16,
}

/// How the cloth, the hair or the tail of a model hangs and swings: the block `CLTH`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cloth {
    /// How far its hem is above the ground, in steps of the grid.
    pub clearance: u16,
    pub chains: Vec<ClothChain>,
    /// How much it swings in each movement of the model, in 255ths.
    pub movements: Vec<u8>,
}

/// Cloth bones that hang on each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClothChain {
    /// The bone that the first link hangs on.
    pub bone: u8,
    /// It has to stay outside the legs.
    pub off_legs: bool,
    /// It has to stay outside the trunk and the arms.
    pub off_trunk: bool,
    /// It has to stay above the ground.
    pub above_ground: bool,
    /// The chain up to which the cloth goes on at its side. In a ring the last one names
    /// the first.
    pub next: Option<u8>,
    /// Where its top is at rest, in steps of the grid.
    pub place: [i16; 3],
    pub links: Vec<ClothLink>,
}

/// One cloth bone.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClothLink {
    pub bone: u8,
    /// Where its lower end is at rest, in steps of the grid.
    pub knot: [i16; 3],
    /// How far the knot may be shown from its place, in steps of the grid.
    pub most: u16,
    /// What becomes of the knot in a 60th of a second, two rows of two: how far it is off
    /// and how fast that changes, by how far it was off and how fast that changed.
    pub spring: [f32; 4],
    /// How much of a turn of the model drives it, in 255ths.
    pub turn_drive: u8,
    /// How much of a change of its way drives it, in 255ths.
    pub way_drive: u8,
}

impl ClothLink {
    /// The [`spring`](Self::spring) of a knot that swings `swings` times a second, above 0
    /// and up to 10, with a `damping` above 0 and up to 2, where 1 just does not swing over.
    /// Only sums and products, so every machine gets the same bits. `None` for other
    /// numbers.
    #[must_use]
    pub fn spring_of(swings: f64, damping: f64) -> Option<[f32; 4]> {
        // How often the time is halved first, so that the row below ends soon.
        const HALVES: i32 = 8;
        if !(swings > 0.0 && swings <= 10.0 && damping > 0.0 && damping <= 2.0) {
            return None;
        }
        let quick = std::f64::consts::TAU * swings;
        let part = quick / 60.0 / f64::from(1 << HALVES);
        // How the place and the speed change, the speed counted in `quick`.
        let change = [0.0, part, -part, -2.0 * damping * part];
        let times = |a: [f64; 4], b: [f64; 4]| {
            [
                a[0] * b[0] + a[1] * b[2],
                a[0] * b[1] + a[1] * b[3],
                a[2] * b[0] + a[3] * b[2],
                a[2] * b[1] + a[3] * b[3],
            ]
        };
        let mut step = [1.0, 0.0, 0.0, 1.0];
        let mut term = step;
        for number in 1..=12 {
            term = times(term, change).map(|part| part / f64::from(number));
            step = std::array::from_fn(|at| step[at] + term[at]);
        }
        for _ in 0..HALVES {
            step = times(step, step);
        }
        #[allow(clippy::cast_possible_truncation)] // Rounding to 32 bits is the rule.
        Some([step[0], step[1] / quick, step[2] * quick, step[3]].map(|part| part as f32))
    }
}

const FEET_REACH: u8 = 1;
const OVER_LEGS: u8 = 2;
const BACKWARDS: u8 = 4;
const OFF_LEGS: u8 = 1;
const OFF_TRUNK: u8 = 2;
const ABOVE_GROUND: u8 = 4;

const fn flags(flags: [(bool, u8); 3]) -> u8 {
    let mut sum = 0;
    let mut at = 0;
    while at < flags.len() {
        if flags[at].0 {
            sum |= flags[at].1;
        }
        at += 1;
    }
    sum
}

/// A number that may be missing, as the file has it: plus 1, and 0 for none. The largest
/// number cannot be written, but every count is far below it.
const fn plus_one(number: Option<u8>) -> u8 {
    match number {
        Some(number) => number.saturating_add(1),
        None => 0,
    }
}

impl ModelBlock {
    const fn new(name: [u8; 4], data: Vec<u8>) -> Self {
        Self { name, data }
    }

    /// `MOVE`, one record for each movement.
    #[must_use]
    pub fn of_changes(changes: &[MovementChange]) -> Self {
        let mut data = Vec::with_capacity(CHANGE * changes.len());
        for change in changes {
            let flags = flags([
                (change.feet_reach, FEET_REACH),
                (change.over_legs, OVER_LEGS),
                (change.backwards, BACKWARDS),
            ]);
            data.extend([change.begins, change.ends, change.into, change.out]);
            data.extend([flags, change.gait]);
            data.extend(change.rounds.iter().flat_map(|round| round.to_le_bytes()));
            data.extend([0; 2]);
        }
        Self::new(*b"MOVE", data)
    }

    /// `LIMB`, one record for each leg and arm.
    #[must_use]
    pub fn of_limbs(limbs: &[Limb]) -> Self {
        let mut data = Vec::with_capacity(LIMB * limbs.len());
        for limb in limbs {
            data.extend([u8::from(limb.arm), limb.trunk, limb.upper, limb.lower]);
            data.extend([plus_one(limb.third), limb.end, plus_one(limb.tip)]);
            data.extend(limb.hinge.iter().flat_map(|part| part.to_le_bytes()));
            data.extend(limb.bend);
            data.extend([limb.end_turn, limb.tip_turn]);
            data.extend([limb.heel, limb.ball, limb.toe].map(plus_one));
            data.push(0);
            data.extend(limb.up.to_le_bytes());
            data.extend(limb.down.to_le_bytes());
            data.extend([0; 2]);
        }
        Self::new(*b"LIMB", data)
    }

    /// `MARK`, one record for each pose.
    #[must_use]
    pub fn of_marks(marks: &[PoseMark]) -> Self {
        let mut data = Vec::with_capacity(MARK * marks.len());
        for mark in marks {
            data.extend(mark.ground.to_le_bytes());
            data.extend([mark.rise, mark.beat]);
        }
        Self::new(*b"MARK", data)
    }

    /// `HELP`: for each bone the one whose turn it halves, or none.
    #[must_use]
    pub fn of_helpers(helpers: &[Option<u8>]) -> Self {
        let data = helpers.iter().copied().map(plus_one).collect();
        Self::new(*b"HELP", data)
    }

    /// `FLSH`: for each bone how thick the body is around it, in steps of the grid.
    #[must_use]
    pub fn of_flesh(flesh: &[u16]) -> Self {
        let data = flesh.iter().flat_map(|part| part.to_le_bytes()).collect();
        Self::new(*b"FLSH", data)
    }

    /// `CLTH`.
    #[must_use]
    pub fn of_cloth(cloth: &Cloth) -> Self {
        // What does not fit into a byte is above the limit, which the reader tests.
        let count = |count: usize| u8::try_from(count).unwrap_or(u8::MAX);
        let mut data = vec![count(cloth.chains.len()), 0];
        data.extend(cloth.clearance.to_le_bytes());
        data.extend([0; 4]);
        for chain in &cloth.chains {
            let flags = flags([
                (chain.off_legs, OFF_LEGS),
                (chain.off_trunk, OFF_TRUNK),
                (chain.above_ground, ABOVE_GROUND),
            ]);
            data.extend([chain.bone, count(chain.links.len()), flags]);
            data.push(plus_one(chain.next));
            data.extend(chain.place.iter().flat_map(|part| part.to_le_bytes()));
            data.extend([0; 2]);
        }
        for link in cloth.chains.iter().flat_map(|chain| &chain.links) {
            data.extend(link.knot.iter().flat_map(|part| part.to_le_bytes()));
            data.extend(link.most.to_le_bytes());
            data.extend(link.spring.iter().flat_map(|part| part.to_le_bytes()));
            data.extend([link.bone, link.turn_drive, link.way_drive, 0]);
        }
        data.extend(&cloth.movements);
        Self::new(*b"CLTH", data)
    }

    /// Adds the block to a file, filled up to a multiple of 4.
    pub(crate) fn write(&self, file: &mut Vec<u8>) -> Result<(), ModelError> {
        let length = u32::try_from(self.data.len()).map_err(|_| fault(ModelFault::TooLarge, 0))?;
        file.extend(self.name);
        file.extend(length.to_le_bytes());
        file.extend(&self.data);
        file.resize(padded(file.len()), 0);
        Ok(())
    }
}

/// A block of a file.
#[derive(Clone, Debug)]
pub(crate) struct Frame {
    pub name: [u8; 4],
    pub data: Range<usize>,
}

/// Finds the blocks from `at` to the end of the file, without looking into them.
pub(crate) fn read_frames(bytes: &[u8], mut at: usize) -> Result<Vec<Frame>, ModelError> {
    let mut frames: Vec<Frame> = Vec::new();
    while at < bytes.len() {
        let broken = fault(ModelFault::BadBlock, at);
        let left = bytes.len().checked_sub(at + FRAME).ok_or(broken)?;
        let name: [u8; 4] = array(bytes, at);
        let length = u32_at(bytes, at + 4);
        let known = name
            .iter()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit());
        if !known
            || length > left
            || padded(length) > left
            || frames.len() == MAXIMUM_MODEL_BLOCKS
            || frames.iter().any(|frame| frame.name == name)
        {
            return Err(broken);
        }
        let data = at + FRAME..at + FRAME + length;
        at += FRAME + padded(length);
        if bytes[data.end..at].iter().any(|byte| *byte != 0) {
            return Err(broken);
        }
        frames.push(Frame { name, data });
    }
    Ok(frames)
}

/// What the known blocks of a file say.
#[derive(Clone, Debug, Default)]
pub(crate) struct Known {
    pub changes: Vec<MovementChange>,
    pub limbs: Vec<Limb>,
    pub marks: Vec<PoseMark>,
    pub helpers: Vec<Option<u8>>,
    pub flesh: Vec<u16>,
    pub cloth: Option<Cloth>,
}

/// What the blocks are tested against.
pub(crate) struct Facts<'a> {
    pub kind: ModelKind,
    pub bones: &'a [ModelBone],
    pub named_points: &'a [NamedPoint],
    pub movements: usize,
    pub poses: usize,
}

impl Known {
    pub fn read(bytes: &[u8], frames: &[Frame], facts: &Facts) -> Result<Self, ModelError> {
        let find = |name: &[u8; 4]| {
            let frame = frames.iter().find(|frame| frame.name == *name);
            frame.map(|frame| frame.data.clone())
        };
        // One record for each of something that only a body has. The length is compared
        // before anything is taken for the records.
        let each = |name: &[u8; 4], broken: ModelFault, size: usize, count: usize| {
            find(name).map_or(Ok(0..0), |data| {
                if facts.kind == ModelKind::Body && data.len() == size * count {
                    Ok(data)
                } else {
                    Err(fault(broken, data.start))
                }
            })
        };
        let bones = facts.bones.len();
        let mut known = Self::default();

        let data = each(b"MOVE", ModelFault::BadMoveBlock, CHANGE, facts.movements)?;
        for at in data.step_by(CHANGE) {
            let change = change_at(bytes, at).ok_or(fault(ModelFault::BadMoveBlock, at))?;
            known.changes.push(change);
        }
        if let Some(data) = find(b"LIMB") {
            known.limbs = read_limbs(bytes, data, facts)?;
        }
        let legs = known.limbs.iter().filter(|limb| !limb.arm).count();
        let data = each(b"MARK", ModelFault::BadMarkBlock, MARK, facts.poses)?;
        for at in data.step_by(MARK) {
            let mark = PoseMark {
                ground: u16_at(bytes, at),
                rise: bytes[at + 2],
                beat: bytes[at + 3],
            };
            // At most eight legs, so 32 bits are enough.
            if u32::from(mark.ground) >> (2 * legs) != 0 {
                return Err(fault(ModelFault::BadMarkBlock, at));
            }
            known.marks.push(mark);
        }
        let data = each(b"HELP", ModelFault::BadHelpBlock, 1, bones)?;
        let start = data.start;
        known.helpers = data.map(|at| bytes[at].checked_sub(1)).collect();
        if let Some(bone) =
            (0..known.helpers.len()).find(|bone| !helps(facts.bones, &known.helpers, *bone))
        {
            return Err(fault(ModelFault::BadHelpBlock, start + bone));
        }
        let data = each(b"FLSH", ModelFault::BadFleshBlock, 2, bones)?;
        known.flesh = data.step_by(2).map(|at| u16_at(bytes, at)).collect();
        if let Some(data) = find(b"CLTH") {
            known.cloth = Some(read_cloth(bytes, data, facts)?);
        }
        Ok(known)
    }
}

fn change_at(bytes: &[u8], at: usize) -> Option<MovementChange> {
    let [begins, ends, into, out, flags, gait] = array(bytes, at);
    let rounds = [u16_at(bytes, at + 6), u16_at(bytes, at + 8)];
    let [shortest, longest] = rounds;
    let said = shortest > 0 && shortest <= longest && longest <= MAXIMUM_MOVEMENT_MILLIS;
    (flags & !(FEET_REACH | OVER_LEGS | BACKWARDS) == 0
        && (said || rounds == [0; 2])
        && u16_at(bytes, at + 10) == 0)
        .then_some(MovementChange {
            begins,
            ends,
            into,
            out,
            feet_reach: flags & FEET_REACH != 0,
            over_legs: flags & OVER_LEGS != 0,
            backwards: flags & BACKWARDS != 0,
            gait,
            rounds,
        })
}

/// The bones of a body, and which of them a block has already used.
struct Bones<'a> {
    bones: &'a [ModelBone],
    taken: u128,
}

impl Bones<'_> {
    fn parent(&self, bone: u8) -> Option<u8> {
        self.bones.get(usize::from(bone))?.parent
    }

    /// Whether `bone` hangs on `above`, directly or not. A parent comes before its bone,
    /// so this ends.
    fn hangs(&self, bone: u8, above: u8) -> bool {
        std::iter::successors(self.parent(bone), |bone| self.parent(*bone)).any(|b| b == above)
    }

    /// Uses a bone; `false` if it was used before or is not there.
    fn take(&mut self, bone: u8) -> bool {
        let there = usize::from(bone) < self.bones.len();
        let bit = 1_u128.checked_shl(bone.into()).unwrap_or(0);
        let free = there && self.taken & bit == 0;
        self.taken |= bit;
        free
    }
}

fn read_limbs(bytes: &[u8], data: Range<usize>, facts: &Facts) -> Result<Vec<Limb>, ModelError> {
    let broken = |at: usize| fault(ModelFault::BadLimbBlock, at);
    let count = data.len() / LIMB;
    if facts.kind != ModelKind::Body
        || !data.len().is_multiple_of(LIMB)
        || !(1..=MAXIMUM_MODEL_LIMBS).contains(&count)
    {
        return Err(broken(data.start));
    }
    let mut bones = Bones {
        bones: facts.bones,
        taken: 0,
    };
    let mut limbs: Vec<Limb> = Vec::with_capacity(count);
    for at in data.clone().step_by(LIMB) {
        let limb = limb_at(bytes, at)
            .filter(|limb| limb_fits(limb, &mut bones, facts.named_points))
            .ok_or(broken(at))?;
        limbs.push(limb);
    }
    let legs = limbs.iter().filter(|limb| !limb.arm).count();
    let on_limb = |limb: &Limb| bones.taken >> limb.trunk & 1 != 0;
    if legs > MAXIMUM_MODEL_LEGS || limbs.iter().any(on_limb) {
        return Err(broken(data.start));
    }
    Ok(limbs)
}

fn limb_at(bytes: &[u8], at: usize) -> Option<Limb> {
    let one = |place: usize| bytes[at + place];
    let hinge: [u8; 3] = array(bytes, at + 7);
    let limb = Limb {
        arm: one(0) == 1,
        trunk: one(1),
        upper: one(2),
        lower: one(3),
        third: one(4).checked_sub(1),
        end: one(5),
        tip: one(6).checked_sub(1),
        hinge: hinge.map(|byte| i8::from_le_bytes([byte])),
        bend: array(bytes, at + 10),
        end_turn: one(12),
        tip_turn: one(13),
        heel: one(14).checked_sub(1),
        ball: one(15).checked_sub(1),
        toe: one(16).checked_sub(1),
        up: u16_at(bytes, at + 18),
        down: u16_at(bytes, at + 20),
    };
    let [least, most] = limb.bend;
    (one(0) <= 1
        && limb.hinge != [0; 3]
        && least <= most
        && [most, limb.end_turn, limb.tip_turn]
            .iter()
            .all(|angle| *angle <= 180)
        && (limb.tip.is_some() || limb.tip_turn == 0)
        && limb.up <= 4_096
        && limb.down <= 4_096
        && one(17) == 0
        && u16_at(bytes, at + 22) == 0)
        .then_some(limb)
}

/// Whether the bones of a limb hang on each other in their order, belong to no limb
/// before it, and hold its named points.
fn limb_fits(limb: &Limb, bones: &mut Bones, named_points: &[NamedPoint]) -> bool {
    let mut above = limb.trunk;
    for bone in [Some(limb.upper), Some(limb.lower), limb.third]
        .into_iter()
        .chain([Some(limb.end), limb.tip])
        .flatten()
    {
        if !bones.take(bone) || !bones.hangs(bone, above) {
            return false;
        }
        above = bone;
    }
    [limb.heel, limb.ball, limb.toe]
        .into_iter()
        .flatten()
        .all(|point| {
            let point = named_points.get(usize::from(point));
            !limb.arm
                && point.is_some_and(|point| point.bone == limb.end || Some(point.bone) == limb.tip)
        })
}

/// Whether a bone is no helper or a right one: it halves the turn of another bone that
/// hangs on the same bone as it does and is no helper.
fn helps(bones: &[ModelBone], helpers: &[Option<u8>], bone: usize) -> bool {
    let Some(halved) = helpers[bone] else {
        return true;
    };
    let halved = usize::from(halved);
    halved != bone
        && helpers.get(halved) == Some(&None)
        && bones[bone].parent.is_some()
        && bones[halved].parent == bones[bone].parent
}

fn read_cloth(bytes: &[u8], data: Range<usize>, facts: &Facts) -> Result<Cloth, ModelError> {
    let broken = |at: usize| fault(ModelFault::BadClothBlock, at);
    let start = data.start;
    if facts.kind == ModelKind::Still || data.len() < CLOTH {
        return Err(broken(start));
    }
    let chains = usize::from(bytes[start]);
    let first_link = start + CLOTH + CHAIN * chains;
    if chains > MAXIMUM_CLOTH_CHAINS
        || bytes[start + 1] != 0
        || array(bytes, start + 4) != [0; 4]
        || first_link > data.end
    {
        return Err(broken(start));
    }
    let records = (start + CLOTH..first_link).step_by(CHAIN);
    let links: usize = records.clone().map(|at| usize::from(bytes[at + 1])).sum();
    let shares = first_link + LINK * links;
    if shares + facts.movements != data.end {
        return Err(broken(start));
    }
    let mut bones = Bones {
        bones: facts.bones,
        taken: 0,
    };
    let mut link = first_link;
    let mut cloth = Cloth {
        clearance: u16_at(bytes, start + 2),
        chains: Vec::with_capacity(chains),
        movements: bytes[shares..data.end].to_vec(),
    };
    for (number, at) in records.enumerate() {
        let mut chain = chain_at(bytes, at)
            .filter(|chain| {
                let next = chain.next.map(usize::from);
                next.is_none_or(|next| next < chains && next != number)
                    && bones
                        .bones
                        .get(usize::from(chain.bone))
                        .is_some_and(|bone| !bone.cloth)
            })
            .ok_or(broken(at))?;
        let (mut above, mut from, mut length) = (chain.bone, chain.place, 0.0);
        for _ in 0..bytes[at + 1] {
            let made = link_at(bytes, link).filter(|link| {
                let bone = bones.bones.get(usize::from(link.bone));
                bone.is_some_and(|bone| bone.cloth && bone.parent == Some(above))
                    && bones.take(link.bone)
                    && link.knot != from
            });
            let made = made.ok_or(broken(link))?;
            length += distance(from, made.knot);
            (above, from) = (made.bone, made.knot);
            chain.links.push(made);
            link += LINK;
        }
        let swings = |link: &ClothLink| f64::from(link.most) <= 0.9 * length;
        if !chain.links.iter().all(swings) {
            return Err(broken(at));
        }
        cloth.chains.push(chain);
    }
    Ok(cloth)
}

fn distance(from: [i16; 3], to: [i16; 3]) -> f64 {
    let mut squared = 0.0;
    for (from, to) in from.into_iter().zip(to) {
        let part = f64::from(to) - f64::from(from);
        squared += part * part;
    }
    squared.sqrt()
}

/// A chain without its links.
fn chain_at(bytes: &[u8], at: usize) -> Option<ClothChain> {
    let [bone, links, flags, next] = array(bytes, at);
    ((1..=MAXIMUM_CLOTH_LINKS).contains(&usize::from(links))
        && flags & !(OFF_LEGS | OFF_TRUNK | ABOVE_GROUND) == 0
        && u16_at(bytes, at + 10) == 0)
        .then(|| ClothChain {
            bone,
            off_legs: flags & OFF_LEGS != 0,
            off_trunk: flags & OFF_TRUNK != 0,
            above_ground: flags & ABOVE_GROUND != 0,
            next: next.checked_sub(1),
            place: i16s_at(bytes, at + 4),
            links: Vec::with_capacity(links.into()),
        })
}

fn link_at(bytes: &[u8], at: usize) -> Option<ClothLink> {
    let spring = std::array::from_fn(|part| f32::from_le_bytes(array(bytes, at + 8 + 4 * part)));
    (calms_down(spring) && bytes[at + 27] == 0).then(|| ClothLink {
        knot: i16s_at(bytes, at),
        most: u16_at(bytes, at + 6),
        spring,
        bone: bytes[at + 24],
        turn_drive: bytes[at + 25],
        way_drive: bytes[at + 26],
    })
}

/// Whether at most a tenth of a swing is left after two seconds. The size of a swing goes
/// down in each step by the larger of the two eigenvalues of the matrix.
fn calms_down(spring: [f32; 4]) -> bool {
    // Not a number is in no range.
    if !spring
        .iter()
        .all(|part| (-MAXIMUM_SPRING..=MAXIMUM_SPRING).contains(part))
    {
        return false;
    }
    let [a, b, c, d] = spring.map(f64::from);
    let half = f64::midpoint(a, d);
    let whole = a * d - b * c;
    let apart = half * half - whole;
    let shrinks = if apart < 0.0 {
        whole.sqrt()
    } else {
        half.abs() + apart.sqrt()
    };
    let mut left = 1.0;
    for _ in 0..CALM_STEPS {
        left *= shrinks;
    }
    left <= 0.1
}
