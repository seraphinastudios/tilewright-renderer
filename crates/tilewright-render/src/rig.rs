// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reads what a kind of skeleton is like, `tilewright.rig/1`, and the faults of old art
//! that somebody knows about, `tilewright.known-faults/1`. `docs/FIGURE-CHECKS.md`
//! describes both.

use crate::{
    model::{text, tidy},
    view_file::{Result, as_object, field, number, read_bounded, reject_unknown, strict_json},
};
use serde_json::{Map, Value};
use std::path::Path;
use tilewright_render_resources::MAXIMUM_MODEL_BONES;

const RIG: &str = "tilewright.rig/1";
const KNOWN: &str = "tilewright.known-faults/1";
const MAXIMUM_BYTES: u64 = 1024 * 1024;
const MAXIMUM_LIMBS: usize = 16;
/// Most joints of the trunk or of a limb.
const MAXIMUM_JOINTS: usize = 16;
const MAXIMUM_KNOWN: usize = 64;
/// What a report calls the trunk.
pub const TRUNK: &str = "trunk";

type Object = Map<String, Value>;

pub struct RigBone {
    pub name: String,
    pub parent: Option<usize>,
    /// Whether it is a bone of a finger or of a held thing.
    pub fine: bool,
    /// Which bone takes its points in a file that leaves it out.
    pub taker: Option<usize>,
    /// How far it may go from where it rests, if the file says so.
    pub limits: Option<Limits>,
    /// If it is a helper, the bone whose turn it halves. Both have the same parent.
    pub halves: Option<usize>,
}

/// How far a bone may go from where it rests against the one that it hangs on, in degrees.
#[derive(Default)]
pub struct Limits {
    /// The way its far end goes when it bends, with the figure at rest. It is there if `bend`
    /// or `side` is.
    pub toward: Option<[f64; 3]>,
    /// The least and the most.
    pub bend: Option<[f64; 2]>,
    /// To either side.
    pub side: Option<f64>,
    /// Around itself, either way.
    pub turn: Option<f64>,
}

/// The joints of a part of the body from its beginning to its end.
pub struct Chain {
    pub name: String,
    pub bones: Vec<usize>,
}

pub struct Rig {
    /// Each after its parent.
    pub bones: Vec<RigBone>,
    /// The trunk first, if the file names one, and then the limbs.
    pub chains: Vec<Chain>,
    /// Whether the figures look towards positive z in a `.glb`, as glTF wants it. A finished
    /// file always looks the other way.
    pub looks_south: bool,
}

/// A fault that old art has and that somebody will repair.
pub struct Known {
    pub name: String,
    /// When and how it will be repaired, in the words of whoever wrote the list.
    pub repair: String,
    /// The two that are in each other.
    pub between: [String; 2],
    /// In which movements; in all if there is none.
    pub movements: Vec<String>,
    pub cm: f64,
}

fn format<'a>(value: &'a Value, format: &str, context: &str) -> Result<&'a Object> {
    let object = as_object(value, context)?;
    if object.get("format").and_then(Value::as_str) != Some(format) {
        return Err(format!("{context}: \"format\" must be \"{format}\""));
    }
    Ok(object)
}

fn list<'a>(object: &'a Object, key: &str, most: usize, context: &str) -> Result<&'a [Value]> {
    let list = object.get(key).map_or(Some(&[][..]), |value| {
        value
            .as_array()
            .map(Vec::as_slice)
            .filter(|list| list.len() <= most)
    });
    list.ok_or_else(|| format!("{context}: \"{key}\" must be a list of at most {most}"))
}

fn names(object: &Object, key: &str, most: usize, context: &str) -> Result<Vec<String>> {
    list(object, key, most, context)?
        .iter()
        .map(|name| name.as_str().map(tidy))
        .collect::<Option<_>>()
        .ok_or_else(|| format!("{context}: \"{key}\" must hold names"))
}

/// The numbers of a list that has so many of them.
fn numbers<const N: usize>(object: &Object, key: &str, context: &str) -> Result<Option<[f64; N]>> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    let wrong = || format!("{context}: \"{key}\" must be a list of {N} numbers");
    let list = value.as_array().ok_or_else(wrong)?;
    let list: Vec<_> = (list.iter())
        .map(|part| number(part, context))
        .collect::<Result<_>>()?;
    list.try_into().map(Some).map_err(|_| wrong())
}

fn read_limit(value: &Value, context: &str) -> Result<Limits> {
    let object = as_object(value, context)?;
    reject_unknown(object, &["toward", "bend", "side", "turn"], context)?;
    let either_way = |key: &str, most: f64| -> Result<Option<f64>> {
        let degrees = object.get(key).map(|value| number(value, context));
        let degrees = degrees.transpose()?;
        if degrees.is_some_and(|degrees| !(0.0..=most).contains(&degrees)) {
            return Err(format!("{context}: \"{key}\" must be from 0 to {most}"));
        }
        Ok(degrees)
    };
    let limits = Limits {
        toward: numbers(object, "toward", context)?,
        bend: numbers(object, "bend", context)?,
        side: either_way("side", 90.0)?,
        turn: either_way("turn", 180.0)?,
    };
    if let Some([low, high]) = limits.bend
        && !(-180.0 <= low && low <= high && high <= 180.0)
    {
        return Err(format!(
            "{context}: \"bend\" must be the least and the most, from -180 to 180"
        ));
    }
    let bends = limits.bend.is_some() || limits.side.is_some();
    if bends != limits.toward.is_some() {
        return Err(format!(
            "{context}: \"toward\" goes together with \"bend\" or \"side\""
        ));
    }
    if !bends && limits.turn.is_none() {
        return Err(format!("{context} says nothing"));
    }
    Ok(limits)
}

impl Rig {
    pub fn load(path: &Path) -> Result<Self> {
        Self::read(&read_bounded(path, MAXIMUM_BYTES)?)
    }

    pub fn read(bytes: &[u8]) -> Result<Self> {
        let value = strict_json(bytes, "the rig")?;
        let file = format(&value, RIG, "rig")?;
        let keys = [
            "format", "bones", "folds", "fine", "trunk", "limbs", "limits", "looks",
        ];
        reject_unknown(file, &keys, "rig")?;
        let mut rig = Self {
            bones: Vec::new(),
            chains: Vec::new(),
            looks_south: false,
        };
        rig.read_bones(file)?;
        for name in names(file, "fine", MAXIMUM_MODEL_BONES, "rig")? {
            let bone = rig.named(&name, "rig: \"fine\"")?;
            rig.bones[bone].fine = true;
        }
        rig.read_folds(file)?;
        rig.read_limits(file)?;
        rig.looks_south = match file.get("looks").map(Value::as_str) {
            Some(Some("+z")) => true,
            Some(Some("-z")) => false,
            Some(_) => return Err("rig: \"looks\" must be \"+z\" or \"-z\"".to_owned()),
            None => {
                let limits = |bone: &RigBone| bone.limits.as_ref()?.toward;
                if rig.bones.iter().any(|bone| limits(bone).is_some()) {
                    return Err("rig: \"toward\" needs \"looks\", \"+z\" or \"-z\"".to_owned());
                }
                false
            }
        };
        if file.contains_key("trunk") {
            let joints = names(file, "trunk", MAXIMUM_JOINTS, "rig")?;
            rig.add_chain(TRUNK, &joints)?;
        }
        if let Some(limbs) = file.get("limbs") {
            let context = "rig: \"limbs\"";
            let limbs = as_object(limbs, context)?;
            if limbs.len() > MAXIMUM_LIMBS {
                return Err(format!("{context}: more than {MAXIMUM_LIMBS}"));
            }
            for name in limbs.keys() {
                if name == TRUNK || name.is_empty() || *name != tidy(name) {
                    return Err(format!("{context}: \"{name}\" is no name for a limb"));
                }
                rig.add_chain(name, &names(limbs, name, MAXIMUM_JOINTS, context)?)?;
            }
        }
        Ok(rig)
    }

    fn read_bones(&mut self, file: &Object) -> Result<()> {
        for value in list(file, "bones", MAXIMUM_MODEL_BONES, "rig")? {
            let bone = as_object(value, "rig: \"bones\"")?;
            let name = tidy(&text(bone, "name", "rig: \"bones\"")?);
            let context = format!("rig: bone \"{name}\"");
            reject_unknown(bone, &["name", "parent", "halves"], &context)?;
            if self.find(&name).is_some() {
                return Err(format!("{context} is there twice"));
            }
            let before = |key: &str| {
                let other = bone.contains_key(key).then(|| text(bone, key, &context));
                let Some(other) = other.transpose()?.map(|other| tidy(&other)) else {
                    return Ok(None);
                };
                let what = if key == "parent" {
                    "its parent"
                } else {
                    "the bone that it halves,"
                };
                let number = self.find(&other).ok_or_else(|| {
                    format!("{context}: {what} \"{other}\" is not among the bones before it")
                })?;
                if self.bones[number].halves.is_some() {
                    return Err(format!("{context}: {what} \"{other}\" is a helper"));
                }
                Ok(Some(number))
            };
            let (mut parent, halves) = (before("parent")?, before("halves")?);
            if let Some(halved) = halves {
                if parent.is_some() {
                    return Err(format!(
                        "{context}: a helper has the parent of the bone that it halves, so it \
                         names none"
                    ));
                }
                parent = self.bones[halved].parent;
                if parent.is_none() {
                    return Err(format!(
                        "{context}: the bone that it halves hangs on no bone"
                    ));
                }
            }
            self.bones.push(RigBone {
                name,
                parent,
                fine: false,
                taker: None,
                limits: None,
                halves,
            });
        }
        if self.bones.is_empty() {
            return Err("rig: \"bones\" must name the bones".to_owned());
        }
        Ok(())
    }

    fn read_folds(&mut self, file: &Object) -> Result<()> {
        let Some(folds) = file.get("folds") else {
            return Ok(());
        };
        let context = "rig: \"folds\"";
        for (bone, taker) in as_object(folds, context)? {
            let taker = taker
                .as_str()
                .ok_or_else(|| format!("{context}: \"{bone}\" needs the name of a bone"))?;
            let taker = self.named(taker, context)?;
            let bone = self.named(bone, context)?;
            self.bones[bone].taker = Some(taker);
        }
        let twice = |bone: &&RigBone| {
            let taker = bone.taker.map(|taker| &self.bones[taker]);
            taker.is_some_and(|taker| taker.taker.is_some())
        };
        match self.bones.iter().find(twice) {
            Some(bone) => Err(format!(
                "{context}: who takes the points of \"{}\" can be left out as well",
                bone.name
            )),
            None => Ok(()),
        }
    }

    fn read_limits(&mut self, file: &Object) -> Result<()> {
        let Some(limits) = file.get("limits") else {
            return Ok(());
        };
        let context = "rig: \"limits\"";
        for (name, value) in as_object(limits, context)? {
            let bone = self.named(name, context)?;
            let context = format!("{context}: \"{name}\"");
            if self.bones[bone].limits.is_some() {
                return Err(format!("{context} is there twice"));
            }
            if self.bones[bone].parent.is_none() {
                return Err(format!("{context} hangs on no bone, so it has no joint"));
            }
            self.bones[bone].limits = Some(read_limit(value, &context)?);
        }
        Ok(())
    }

    fn add_chain(&mut self, name: &str, joints: &[String]) -> Result<()> {
        let context = format!("rig: \"{name}\"");
        let bones = joints.iter().map(|joint| self.named(joint, &context));
        let bones = bones.collect::<Result<Vec<_>>>()?;
        if bones.len() < 2 || !bones.windows(2).all(|two| self.is_above(two[0], two[1])) {
            return Err(format!(
                "{context} must name two joints or more, each further from the root than the one \
                 before it"
            ));
        }
        self.chains.push(Chain {
            name: name.to_owned(),
            bones,
        });
        Ok(())
    }

    /// The bone of a name, which must be no helper.
    fn named(&self, name: &str, context: &str) -> Result<usize> {
        let bone = self.find(&tidy(name));
        let bone = bone.ok_or_else(|| format!("{context}: there is no bone \"{name}\""))?;
        if self.bones[bone].halves.is_some() {
            return Err(format!("{context}: \"{name}\" is a helper"));
        }
        Ok(bone)
    }

    /// Each helper, the bone that it halves and the parent of both.
    pub fn helpers(&self) -> impl Iterator<Item = [usize; 3]> + '_ {
        let bones = self.bones.iter().enumerate();
        bones.filter_map(|(helper, bone)| Some([helper, bone.halves?, bone.parent?]))
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|bone| bone.name == name)
    }

    /// Whether a part of the body is the trunk and no limb.
    pub fn is_trunk(&self, chain: usize) -> bool {
        self.chains[chain].name == TRUNK
    }

    /// A bone and all that it hangs on, the nearest first.
    pub fn way_up(&self, bone: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(bone), |bone| self.bones[*bone].parent)
    }

    fn is_above(&self, above: usize, bone: usize) -> bool {
        self.way_up(bone).skip(1).any(|other| other == above)
    }

    /// How many bones one passes on the way from one to the other. A helper is one step from
    /// both of the bones that it lies between.
    pub fn steps(&self, from: usize, to: usize) -> Option<usize> {
        if from == to {
            return Some(0);
        }
        let [helper, other] = if self.bones[from].halves.is_some() {
            [from, to]
        } else {
            [to, from]
        };
        if let RigBone {
            halves: Some(lower),
            parent: Some(upper),
            ..
        } = self.bones[helper]
        {
            let ways = [lower, upper].map(|bone| self.steps(bone, other));
            return ways.into_iter().flatten().min().map(|steps| steps + 1);
        }
        let ups: Vec<_> = self.way_up(from).collect();
        self.way_up(to)
            .enumerate()
            .find_map(|(down, bone)| Some(down + ups.iter().position(|up| *up == bone)?))
    }

    /// The part of the body that a bone belongs to: the nearest above it, itself included.
    pub fn chain_of(&self, bone: usize) -> Option<usize> {
        self.way_up(bone).find_map(|bone| {
            // Where a limb begins at the end of the trunk, the joint is the limb's.
            self.chains
                .iter()
                .rposition(|chain| chain.bones.contains(&bone))
        })
    }
}

/// Reads the list of known faults.
pub fn load_known(path: &Path, rig: &Rig) -> Result<Vec<Known>> {
    read_known(&read_bounded(path, MAXIMUM_BYTES)?, rig)
}

pub fn read_known(bytes: &[u8], rig: &Rig) -> Result<Vec<Known>> {
    let value = strict_json(bytes, "the known faults")?;
    let known = format(&value, KNOWN, "known faults")?;
    reject_unknown(known, &["format", "faults"], "known faults")?;
    let mut faults: Vec<Known> = Vec::new();
    for value in list(known, "faults", MAXIMUM_KNOWN, "known faults")? {
        let fault = as_object(value, "known faults")?;
        let name = text(fault, "name", "known faults")?;
        let context = format!("known fault \"{name}\"");
        reject_unknown(
            fault,
            &["name", "repair", "between", "movements", "cm"],
            &context,
        )?;
        if faults.iter().any(|other| other.name == name) {
            return Err(format!("{context} is there twice"));
        }
        let between = names(fault, "between", 2, &context)?;
        let part = |name: &String| rig.chains.iter().any(|chain| chain.name == *name);
        let [first, second] = between.as_slice() else {
            return Err(format!(
                "{context}: \"between\" must name two parts of the body"
            ));
        };
        if first == second || !part(first) || !part(second) {
            return Err(format!(
                "{context}: \"between\" must name two parts of the body that the rig has"
            ));
        }
        let cm = number(field(fault, "cm", &context)?, &context)?;
        if cm <= 0.0 {
            return Err(format!("{context}: \"cm\" must be above 0"));
        }
        faults.push(Known {
            repair: text(fault, "repair", &context)?,
            between: [first.clone(), second.clone()],
            movements: names(fault, "movements", 64, &context)?,
            name,
            cm,
        });
    }
    Ok(faults)
}
