// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Writes named blocks into a finished model file, as `tilewright.model-blocks/1` says.
//! `docs/MODELS.md` describes both.

use crate::{
    model::{flag, small, text, three, tidy, whole},
    rig::{Object, format, list, names},
    view_file::{
        Result, as_object, bounded, field, number, read_bounded, reject_unknown, strict_json,
    },
};
use serde_json::Value;
use std::path::Path;
use tilewright_render_resources::{
    Cloth, ClothChain, ClothLink, Limb, MAXIMUM_CLOTH_CHAINS, MAXIMUM_CLOTH_LINKS,
    MAXIMUM_MODEL_BYTES, MAXIMUM_MODEL_LIMBS, MAXIMUM_MODEL_POSES, Model, ModelBlock,
    MovementChange, PoseMark,
};

const FORMAT: &str = "tilewright.model-blocks/1";
const MAXIMUM_BYTES: u64 = 4 * 1024 * 1024;

/// Reads both files and makes the new one.
pub fn load(blocks: &Path, input: &Path) -> Result<Model> {
    let blocks = read_bounded(blocks, MAXIMUM_BYTES)?;
    let limit = u64::try_from(MAXIMUM_MODEL_BYTES).unwrap_or(u64::MAX);
    let bytes = read_bounded(input, limit)?;
    let model = Model::read(&bytes).map_err(|error| format!("{}: {error}", input.display()))?;
    write(&blocks, &model)
}

/// Writes the blocks that `bytes` describes into a model. All others stay.
pub fn write(bytes: &[u8], model: &Model) -> Result<Model> {
    let value = strict_json(bytes, "the blocks")?;
    let file = format(&value, FORMAT, "blocks")?;
    let keys = ["movements", "limbs", "marks", "helpers", "flesh", "cloth"];
    let mut known = keys.to_vec();
    known.push("format");
    reject_unknown(file, &known, "blocks")?;
    let maker = Maker { model };
    let mut blocks = Vec::new();
    if let Some(value) = file.get("movements") {
        blocks.push(maker.changes(value)?);
    }
    if let Some(value) = file.get("limbs") {
        blocks.push(maker.limbs(value)?);
    }
    if let Some(value) = file.get("marks") {
        blocks.push(maker.marks(value, file)?);
    }
    if let Some(value) = file.get("helpers") {
        blocks.push(maker.helpers(value)?);
    }
    if let Some(value) = file.get("flesh") {
        blocks.push(maker.flesh(value)?);
    }
    if let Some(value) = file.get("cloth") {
        blocks.push(maker.cloth(value)?);
    }
    if blocks.is_empty() {
        return Err(format!("blocks: none of {} is there", keys.join(", ")));
    }
    maker.model.with_blocks(&blocks).map_err(|error| {
        let name = error.fault.name();
        format!("the new file breaks the rule \"{name}\" of docs/MODELS.md")
    })
}

struct Maker<'a> {
    model: &'a Model,
}

/// The number of something with a name.
fn position<'a>(mut names: impl Iterator<Item = &'a String>, name: &str) -> Option<u8> {
    names
        .position(|known| known == name)
        .and_then(|at| u8::try_from(at).ok())
}

/// A share from 0 to 1 in so many steps.
fn share<T: TryFrom<i64>>(object: &Object, key: &str, steps: f64, context: &str) -> Result<T> {
    let Some(value) = object.get(key) else {
        return whole(0.0, context, key);
    };
    let share = number(value, &format!("{context}: \"{key}\""))?;
    if !(0.0..=1.0).contains(&share) {
        return Err(format!("{context}: \"{key}\" must be from 0 to 1"));
    }
    whole(share * steps, context, key)
}

impl Maker<'_> {
    fn bone(&self, name: &str, context: &str) -> Result<u8> {
        let bones = self.model.bones().iter().map(|bone| &bone.name);
        position(bones, &tidy(name))
            .ok_or_else(|| format!("{context}: there is no bone \"{name}\""))
    }

    fn bone_at(&self, object: &Object, key: &str, context: &str) -> Result<u8> {
        self.bone(&text(object, key, context)?, context)
    }

    /// What may be missing.
    fn maybe(
        object: &Object,
        key: &str,
        context: &str,
        find: impl Fn(&str) -> Result<u8>,
    ) -> Result<Option<u8>> {
        object
            .contains_key(key)
            .then(|| find(&text(object, key, context)?))
            .transpose()
    }

    /// A length in tile sides, in steps of the grid.
    fn length<T: TryFrom<i64>>(&self, value: &Value, context: &str) -> Result<T> {
        let length = number(value, context)?;
        whole(
            length * f64::from(1_u16 << self.model.grid()),
            context,
            "a length",
        )
    }

    fn place(&self, object: &Object, key: &str, context: &str) -> Result<[i16; 3]> {
        let mut place = [0; 3];
        for (slot, part) in place.iter_mut().zip(three(object, key, context)?) {
            *slot = self.length(&Value::from(part), context)?;
        }
        Ok(place)
    }

    /// An object with one entry for each movement of the model, in the order of the model.
    fn movements<'v>(&self, value: &'v Value, context: &str) -> Result<Vec<&'v Value>> {
        let object = as_object(value, context)?;
        let movements = self.model.movements().iter();
        let known: Vec<_> = movements.map(|movement| movement.name.as_str()).collect();
        reject_unknown(object, &known, context)?;
        known
            .iter()
            .map(|name| field(object, name, context))
            .collect()
    }

    fn changes(&self, value: &Value) -> Result<ModelBlock> {
        let mut changes = Vec::new();
        for (value, movement) in self
            .movements(value, "\"movements\"")?
            .into_iter()
            .zip(self.model.movements())
        {
            let context = format!("movement \"{}\"", movement.name);
            let object = as_object(value, &context)?;
            let keys = [
                "begins",
                "ends",
                "into",
                "out",
                "feet_reach",
                "over_legs",
                "backwards",
                "gait",
                "rounds",
            ];
            reject_unknown(object, &keys, &context)?;
            let posture = |key: &str| small(object, key, 0, 0, 255, &context);
            let time = |key: &str| -> Result<u8> {
                let Some(value) = object.get(key) else {
                    return Ok(0);
                };
                let seconds = number(value, &format!("{context}: \"{key}\""))?;
                whole(seconds * 60.0, &context, "a time")
            };
            let rounds = match object.get("rounds") {
                None => [0; 2],
                Some(value) => {
                    let wrong =
                        || format!("{context}: \"rounds\" must be two times in milliseconds");
                    let [shortest, longest] = value.as_array().map_or(&[][..], Vec::as_slice)
                    else {
                        return Err(wrong());
                    };
                    let one = |value| bounded::<u16>(value, "").map_err(|_| wrong());
                    [one(shortest)?, one(longest)?]
                }
            };
            changes.push(MovementChange {
                begins: posture("begins")?,
                ends: posture("ends")?,
                into: time("into")?,
                out: time("out")?,
                feet_reach: flag(object, "feet_reach", &context)?,
                over_legs: flag(object, "over_legs", &context)?,
                backwards: flag(object, "backwards", &context)?,
                gait: posture("gait")?,
                rounds,
            });
        }
        Ok(ModelBlock::of_changes(&changes))
    }

    fn limbs(&self, value: &Value) -> Result<ModelBlock> {
        let limbs = read_limbs(value)?;
        let mut made = Vec::new();
        for (name, object) in limbs {
            let context = format!("limb \"{name}\"");
            made.push(self.limb(object, &context)?);
            // One after the other, so that the wrong one can be named. Feet on the ground
            // are tested with all of them.
            self.fits(ModelBlock::of_limbs(&made), "bad-limb-block", &context)?;
        }
        Ok(ModelBlock::of_limbs(&made))
    }

    /// Refuses a block that the reader would refuse for itself.
    fn fits(&self, block: ModelBlock, rule: &str, context: &str) -> Result<()> {
        match self.model.with_blocks(&[block]) {
            Err(error) if error.fault.name() == rule => Err(format!(
                "{context} breaks the rule \"{rule}\" of docs/MODELS.md"
            )),
            _ => Ok(()),
        }
    }

    fn limb(&self, object: &Object, context: &str) -> Result<Limb> {
        let keys = [
            "name", "kind", "trunk", "upper", "lower", "third", "end", "tip", "hinge", "bend",
            "end_turn", "tip_turn", "heel", "ball", "toe", "up", "down",
        ];
        reject_unknown(object, &keys, context)?;
        let bone = |key: &str| self.bone_at(object, key, context);
        let maybe = |key: &str| Self::maybe(object, key, context, |name| self.bone(name, context));
        let point = |key: &str| {
            Self::maybe(object, key, context, |name| {
                let points = self.model.named_points().iter().map(|point| &point.name);
                position(points, name)
                    .ok_or_else(|| format!("{context}: there is no named point \"{name}\""))
            })
        };
        let hinge = three(object, "hinge", context)?;
        let longest = hinge
            .iter()
            .fold(0.0_f64, |most, part| most.max(part.abs()));
        if longest < 1e-6 {
            return Err(format!("{context}: \"hinge\" has no direction"));
        }
        let mut axis = [0; 3];
        for (slot, part) in axis.iter_mut().zip(hinge) {
            *slot = whole(part / longest * 127.0, context, "a direction")?;
        }
        let wrong = || format!("{context}: \"bend\" must be two whole angles from 0 to 180");
        let [least, most] = field(object, "bend", context)?
            .as_array()
            .map_or(&[][..], Vec::as_slice)
        else {
            return Err(wrong());
        };
        let one = |value| bounded::<u8>(value, "").map_err(|_| wrong());
        Ok(Limb {
            arm: match object.get("kind").and_then(Value::as_str) {
                Some("leg") => false,
                Some("arm") => true,
                _ => return Err(format!("{context}: \"kind\" must be leg or arm")),
            },
            trunk: bone("trunk")?,
            upper: bone("upper")?,
            lower: bone("lower")?,
            third: maybe("third")?,
            end: bone("end")?,
            tip: maybe("tip")?,
            hinge: axis,
            bend: [one(least)?, one(most)?],
            end_turn: small(object, "end_turn", 0, 0, 180, context)?,
            tip_turn: small(object, "tip_turn", 0, 0, 180, context)?,
            heel: point("heel")?,
            ball: point("ball")?,
            toe: point("toe")?,
            up: share(object, "up", 4_096.0, context)?,
            down: share(object, "down", 4_096.0, context)?,
        })
    }

    fn marks(&self, value: &Value, file: &Object) -> Result<ModelBlock> {
        // The legs have their names from the same file, for the model holds none.
        let limbs = file
            .get("limbs")
            .ok_or("\"marks\" names legs, so \"limbs\" must be there too")?;
        let legs: Vec<_> = read_limbs(limbs)?
            .into_iter()
            .filter(|(_, limb)| limb.get("kind").and_then(Value::as_str) == Some("leg"))
            .map(|(name, _)| name)
            .collect();
        let mut marks = Vec::new();
        for (value, movement) in self
            .movements(value, "\"marks\"")?
            .into_iter()
            .zip(self.model.movements())
        {
            let context = format!("\"marks\" of movement \"{}\"", movement.name);
            let poses = value
                .as_array()
                .ok_or_else(|| format!("{context} must be a list"))?;
            if poses.len() != usize::from(movement.poses) || poses.len() > MAXIMUM_MODEL_POSES {
                return Err(format!(
                    "{context}: {} poses, but the movement has {}",
                    poses.len(),
                    movement.poses
                ));
            }
            for pose in poses {
                let object = as_object(pose, &context)?;
                reject_unknown(object, &["heels", "balls", "rise", "beat"], &context)?;
                let mut mark = PoseMark {
                    rise: share(object, "rise", 255.0, &context)?,
                    // The whole round is its beginning again.
                    beat: (share::<u16>(object, "beat", 256.0, &context)? % 256)
                        .try_into()
                        .unwrap_or(0),
                    ..PoseMark::default()
                };
                for (key, bit) in [("heels", 1_u16), ("balls", 2)] {
                    for name in names(object, key, legs.len(), &context)? {
                        let leg = legs.iter().take(8).position(|leg| *leg == name);
                        let leg = leg
                            .ok_or_else(|| format!("{context}: \"limbs\" has no leg \"{name}\""))?;
                        mark.ground |= bit << (2 * leg);
                    }
                }
                marks.push(mark);
            }
        }
        Ok(ModelBlock::of_marks(&marks))
    }

    fn helpers(&self, value: &Value) -> Result<ModelBlock> {
        let context = "\"helpers\"";
        let object = as_object(value, context)?;
        let mut helpers = vec![None; self.model.bones().len()];
        for helper in object.keys() {
            let halved = self.bone_at(object, helper, context)?;
            let number = usize::from(self.bone(helper, context)?);
            helpers[number] = Some(halved);
            let context = format!("helper \"{helper}\"");
            self.fits(ModelBlock::of_helpers(&helpers), "bad-help-block", &context)?;
        }
        Ok(ModelBlock::of_helpers(&helpers))
    }

    fn flesh(&self, value: &Value) -> Result<ModelBlock> {
        let context = "\"flesh\"";
        let mut flesh = vec![0; self.model.bones().len()];
        for (name, thick) in as_object(value, context)? {
            let bone = usize::from(self.bone(name, context)?);
            flesh[bone] = self.length(thick, &format!("{context}: \"{name}\""))?;
        }
        Ok(ModelBlock::of_flesh(&flesh))
    }

    fn cloth(&self, value: &Value) -> Result<ModelBlock> {
        let context = "\"cloth\"";
        let object = as_object(value, context)?;
        reject_unknown(object, &["clearance", "chains", "movements"], context)?;
        let mut cloth = Cloth {
            clearance: match object.get("clearance") {
                None => 0,
                Some(value) => self.length(value, "\"clearance\"")?,
            },
            ..Cloth::default()
        };
        if !self.model.movements().is_empty() {
            let movements = field(object, "movements", context)?;
            for (value, movement) in self
                .movements(movements, "\"movements\" of the cloth")?
                .into_iter()
                .zip(self.model.movements())
            {
                let context = format!("how much the cloth swings in \"{}\"", movement.name);
                let share = number(value, &context)?;
                if !(0.0..=1.0).contains(&share) {
                    return Err(format!("{context} must be from 0 to 1"));
                }
                cloth
                    .movements
                    .push(whole(share * 255.0, &context, "a share")?);
            }
        } else if object.contains_key("movements") {
            return Err(format!("{context}: the model has no movements of its own"));
        }
        let mut chains = Vec::new();
        for value in list(object, "chains", MAXIMUM_CLOTH_CHAINS, context)? {
            let chain = as_object(value, "\"chains\"")?;
            let name = text(chain, "name", "\"chains\"")?;
            if chains.iter().any(|(known, _)| *known == name) {
                return Err(format!("chain \"{name}\" is there twice"));
            }
            chains.push((name, chain));
        }
        for (name, object) in &chains {
            let context = format!("chain \"{name}\"");
            cloth.chains.push(self.chain(object, &context)?);
            self.fits(ModelBlock::of_cloth(&cloth), "bad-cloth-block", &context)?;
        }
        // Who is beside whom, once all are there.
        for (at, (name, object)) in chains.iter().enumerate() {
            let context = format!("chain \"{name}\"");
            cloth.chains[at].next = Self::maybe(object, "next", &context, |next| {
                position(chains.iter().map(|(name, _)| name), next)
                    .filter(|next| usize::from(*next) != at)
                    .ok_or_else(|| format!("{context}: there is no other chain \"{next}\""))
            })?;
        }
        Ok(ModelBlock::of_cloth(&cloth))
    }

    fn chain(&self, object: &Object, context: &str) -> Result<ClothChain> {
        let keys = [
            "name",
            "bone",
            "place",
            "off_legs",
            "off_trunk",
            "above_ground",
            "next",
            "links",
        ];
        reject_unknown(object, &keys, context)?;
        let mut links = Vec::new();
        for value in list(object, "links", MAXIMUM_CLOTH_LINKS, context)? {
            let link = as_object(value, context)?;
            let keys = ["bone", "knot", "most", "swings", "damping", "turn", "way"];
            reject_unknown(link, &keys, context)?;
            let name = text(link, "bone", context)?;
            let context = format!("{context}: link \"{name}\"");
            let one = |key: &str| number(field(link, key, &context)?, &context);
            let spring = ClothLink::spring_of(one("swings")?, one("damping")?);
            links.push(ClothLink {
                bone: self.bone(&name, &context)?,
                knot: self.place(link, "knot", &context)?,
                most: self.length(field(link, "most", &context)?, &context)?,
                spring: spring.ok_or_else(|| {
                    format!(
                        "{context}: \"swings\" must be above 0 and at most 10, and \"damping\" \
                         above 0 and at most 2"
                    )
                })?,
                turn_drive: share(link, "turn", 255.0, &context)?,
                way_drive: share(link, "way", 255.0, &context)?,
            });
        }
        Ok(ClothChain {
            bone: self.bone_at(object, "bone", context)?,
            off_legs: flag(object, "off_legs", context)?,
            off_trunk: flag(object, "off_trunk", context)?,
            above_ground: flag(object, "above_ground", context)?,
            next: None,
            place: self.place(object, "place", context)?,
            links,
        })
    }
}

/// The limbs with their names, which nothing but this file has.
fn read_limbs(value: &Value) -> Result<Vec<(String, &Object)>> {
    let limbs = value
        .as_array()
        .filter(|limbs| (1..=MAXIMUM_MODEL_LIMBS).contains(&limbs.len()))
        .ok_or_else(|| format!("\"limbs\" must be a list of 1 to {MAXIMUM_MODEL_LIMBS}"))?;
    let mut read: Vec<(String, &Object)> = Vec::new();
    for value in limbs {
        let limb = as_object(value, "\"limbs\"")?;
        let name = text(limb, "name", "\"limbs\"")?;
        // Marks name it, and names are tidied there.
        if name != tidy(&name) || read.iter().any(|(known, _)| *known == name) {
            return Err(format!(
                "limb \"{name}\" is there twice, or its name has other letters than a-z, 0-9, _, . and -"
            ));
        }
        read.push((name, limb));
    }
    Ok(read)
}
