// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Gives a figure the whole skeleton of its rig: the bones in the order of the rig, their
//! points without the bones that are left out, helpers half way between two bones, and at most
//! four bones for a point. "A whole skeleton" in `docs/FIGURE-CHECKS.md` describes it.

use crate::{
    clips::{Clip, Place},
    figure::{FILE_HOLDERS, Held, MOST_HALVED, Moments, Object, half_way, read_held},
    glb::{self, FLOAT, Glb, MAXIMUM_GLB_BYTES, Node},
    model::tidy,
    persist_new,
    rig::Rig,
    view_file::{Result, as_object, bounded, field, read_bounded},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use tilewright_render_resources::MAXIMUM_MODEL_BONES;

/// What the four weights of a point make in a finished file.
const WHOLE: u8 = 255;

/// The numbers for a point: four bones, and how much each of them holds.
type Four = [[u8; FILE_HOLDERS]; 2];

/// Reads a rig and a `.glb`, and writes another `.glb`.
pub fn write(rig: &Path, input: &Path, output: &Path) -> Result<()> {
    let rig = Rig::load(rig).map_err(|error| format!("{}: {error}", rig.display()))?;
    let bytes = read_bounded(input, MAXIMUM_GLB_BYTES)?;
    let made = make(&rig, &bytes).map_err(|error| format!("{}: {error}", input.display()))?;
    persist_new(output, &[&made.bytes])?;
    println!(
        "skeleton={} bytes={} bones={} left_out={} helpers={} points={} most_lost={:.3}",
        output.display(),
        made.bytes.len(),
        made.bones,
        made.left_out,
        made.helpers,
        made.points,
        made.lost
    );
    Ok(())
}

pub struct Made {
    pub bytes: Vec<u8>,
    pub bones: usize,
    /// Bones that others stand for now.
    pub left_out: usize,
    pub helpers: usize,
    pub points: usize,
    /// The largest share of a point that bones beyond the fourth held.
    pub lost: f64,
}

/// What is added to the numbers of a `.glb`.
struct Numbers {
    json: Value,
    binary: Vec<u8>,
}

impl Numbers {
    fn list(&mut self, key: &str) -> Result<&mut Vec<Value>> {
        let list = self.json[key].as_array_mut();
        list.ok_or_else(|| format!("the .glb: \"{key}\" is not a list"))
    }

    /// Adds an accessor and gives its number.
    fn add(
        &mut self,
        bytes: &[u8],
        kind: &str,
        component: u32,
        shares: bool,
        count: usize,
    ) -> Result<usize> {
        self.binary.resize(self.binary.len().next_multiple_of(4), 0);
        let start = self.binary.len();
        self.binary.extend(bytes);
        let views = self.list("bufferViews")?;
        views.push(json!({"buffer": 0, "byteOffset": start, "byteLength": bytes.len()}));
        let view = views.len() - 1;
        let mut accessor = json!({
            "bufferView": view, "componentType": component, "count": count, "type": kind,
        });
        if shares {
            accessor["normalized"] = json!(true);
        }
        let accessors = self.list("accessors")?;
        accessors.push(accessor);
        Ok(accessors.len() - 1)
    }

    fn floats(&mut self, kind: &str, rows: &[impl AsRef<[f64]>]) -> Result<usize> {
        let numbers = rows.iter().flat_map(AsRef::as_ref);
        let bytes: Vec<_> = numbers
            .flat_map(|part| single(*part).to_le_bytes())
            .collect();
        self.add(&bytes, kind, 5_126, false, rows.len())
    }
}

#[allow(clippy::cast_possible_truncation)] // The file holds no finer numbers.
fn single(number: f64) -> f32 {
    number as f32
}

/// A matrix column by column.
fn columns(place: Place) -> [f64; 16] {
    let mut matrix = [0.0; 16];
    for axis in 0..3 {
        let mut way = [0.0; 3];
        way[axis] = 1.0;
        let way = crate::clips::turned(place.turn, way);
        matrix[4 * axis..4 * axis + 3].copy_from_slice(&way);
    }
    matrix[12..15].copy_from_slice(&place.shift);
    matrix[15] = 1.0;
    matrix
}

/// The bones of the file and how those of the rig follow from them.
struct Skeleton<'a> {
    rig: &'a Rig,
    nodes: Vec<Node>,
    /// For each bone of the file its bone of the rig, or the one that takes its points.
    to_rig: Vec<usize>,
    /// For each bone of the rig its node and the way back from rest.
    joints: Vec<Option<(usize, Place)>>,
    /// The bones of the rig that the new file has, in their order.
    kept: Vec<usize>,
}

/// A helper, by the nodes of the bone that it halves and of their parent.
struct Helper {
    three: [usize; 3],
    node: usize,
    lower: (usize, Place),
    upper: (usize, Place),
    /// Where it rests, and how it is turned there.
    rest: Place,
    /// The nodes from the one that it halves up to their parent, which is not among them.
    way: Vec<usize>,
}

impl<'a> Skeleton<'a> {
    fn read(rig: &'a Rig, glb: &Glb) -> Result<Self> {
        let nodes = glb.nodes()?;
        let (joints, matrices) = glb.skin()?;
        let mut of_rig = vec![None; rig.bones.len()];
        let (mut to_rig, mut unknown) = (Vec::new(), Vec::new());
        for (node, matrix) in joints.into_iter().zip(&matrices) {
            let raw = glb.name("nodes", node)?;
            let Some(bone) = rig.find(&tidy(raw)) else {
                unknown.push(raw);
                continue;
            };
            let named = &rig.bones[bone];
            if named.halves.is_some() {
                return Err(format!(
                    "bone \"{raw}\" is a helper, so the file has them already"
                ));
            }
            let back = Place::of_matrix(matrix)
                .ok_or_else(|| format!("bone \"{raw}\" is scaled or stretched at rest"))?;
            if of_rig[bone].replace((node, back)).is_some() {
                return Err(format!("two bones are called \"{}\"", named.name));
            }
            to_rig.push(named.taker.unwrap_or(bone));
        }
        if !unknown.is_empty() {
            return Err(format!(
                "the rig does not name these bones; put them into \"bones\", and into \"folds\" if \
                 another bone takes their points: {}",
                unknown.join(", ")
            ));
        }
        let bones = rig.bones.iter().enumerate();
        let missing = bones.filter(|(number, bone)| {
            of_rig[*number].is_none() && bone.taker.is_none() && bone.halves.is_none()
        });
        let missing: Vec<_> = missing.map(|(_, bone)| bone.name.as_str()).collect();
        if !missing.is_empty() {
            return Err(format!(
                "these bones of the rig are missing: {}; start with a file that has them all",
                missing.join(", ")
            ));
        }
        let kept: Vec<_> = (0..rig.bones.len())
            .filter(|bone| rig.bones[*bone].taker.is_none())
            .collect();
        if kept.len() > MAXIMUM_MODEL_BONES {
            return Err(format!("more than {MAXIMUM_MODEL_BONES} bones"));
        }
        Ok(Self {
            rig,
            nodes,
            to_rig,
            joints: of_rig,
            kept,
        })
    }

    /// The helpers. Their nodes come after all others.
    fn helpers(&self) -> Result<Vec<Helper>> {
        let mut helpers = Vec::new();
        for three in self.rig.helpers() {
            let [name, lower_name, upper_name] =
                three.map(|bone| self.rig.bones[bone].name.as_str());
            let [_, lower, upper] = three.map(|bone| self.joints[bone]);
            let (Some(lower), Some(upper)) = (lower, upper) else {
                return Err(format!(
                    "helper \"{name}\": the file has to keep \"{lower_name}\" and \"{upper_name}\""
                ));
            };
            let mut way = Vec::new();
            let mut next = Some(lower.0);
            while let Some(node) = next.filter(|node| *node != upper.0) {
                if self.nodes[node].is_scaled() {
                    return Err(format!("node {node} at bone \"{lower_name}\" is scaled"));
                }
                way.push(node);
                next = self.nodes[node].parent;
            }
            if next.is_none() {
                return Err(format!(
                    "bone \"{lower_name}\" does not hang on \"{upper_name}\", as the rig says"
                ));
            }
            way.reverse();
            helpers.push(Helper {
                three,
                node: self.nodes.len() + helpers.len(),
                rest: Place {
                    turn: upper.1.back().turn,
                    shift: lower.1.back().shift,
                },
                lower,
                upper,
                way,
            });
        }
        Ok(helpers)
    }

    /// The nodes of bones that are left out and that nothing else needs: no bone that stays and
    /// no mesh hangs below.
    fn idle(&self, glb: &Glb) -> Result<BTreeSet<usize>> {
        let of_bones = self.kept.iter().filter_map(|bone| self.joints[*bone]);
        let mut starts: Vec<_> = of_bones.map(|(node, _)| node).collect();
        for (number, node) in glb.list("nodes")?.iter().enumerate() {
            // A mesh on bones goes where they go, whatever it hangs on.
            if node.get("mesh").is_some() && node.get("skin").is_none() {
                starts.push(number);
            }
        }
        let mut used = BTreeSet::new();
        for start in starts {
            let mut next = Some(start);
            while let Some(node) = next.filter(|node| used.insert(*node)) {
                next = self.nodes[node].parent;
            }
        }
        let bones = self.rig.bones.iter().zip(&self.joints);
        let left_out = bones.filter(|(bone, _)| bone.taker.is_some());
        let nodes = left_out.filter_map(|(_, joint)| joint.map(|(node, _)| node));
        Ok(nodes.filter(|node| !used.contains(node)).collect())
    }

    /// The four bones of the new file that hold a point, and the share that got lost.
    fn four(&self, held: &Held) -> (Four, f64) {
        let mut held = held.given(|bone| self.to_rig[bone]);
        for helper in self.rig.helpers() {
            held = held.help(helper);
        }
        let mut lost = 0.0;
        if let Some(fewer) = held.fewer() {
            let stays = |bone: usize| fewer.all().any(|(other, _)| other == bone);
            lost = held
                .all()
                .filter(|(bone, _)| !stays(*bone))
                .map(|(_, share)| share)
                .sum();
            held = fewer;
        }
        let mut four = [[0; FILE_HOLDERS]; 2];
        let mut left = WHOLE;
        for (slot, (bone, share)) in held.all().enumerate() {
            // Rounded down, so that they never make more than the whole.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let whole = (share * f64::from(WHOLE)).floor().min(f64::from(left)) as u8;
            let place = self.kept.iter().position(|kept| *kept == bone);
            four[0][slot] = place.and_then(|at| u8::try_from(at).ok()).unwrap_or(0);
            four[1][slot] = whole;
            left -= whole;
        }
        // Whoever was rounded down most gets the first of what is left.
        let shares: Vec<_> = held
            .all()
            .map(|(_, share)| share * f64::from(WHOLE))
            .collect();
        let mut order: Vec<_> = (0..shares.len()).collect();
        order.sort_by(|a, b| shares[*b].fract().total_cmp(&shares[*a].fract()));
        for slot in order.into_iter().cycle() {
            if left == 0 {
                break;
            }
            four[1][slot] += 1;
            left -= 1;
        }
        let [bones, shares] = &mut four;
        for (bone, share) in bones.iter_mut().zip(shares) {
            if *share == 0 {
                *bone = 0;
            }
        }
        (four, lost)
    }
}

impl Helper {
    /// Where its node is, seen from the node of the parent. `own` says where each node is from
    /// the one that it hangs on. If the two bones are too far apart, how far.
    fn place(&self, own: impl Fn(usize) -> Place) -> std::result::Result<Place, f64> {
        // Only what is between the two bones matters, so the parent stays where it rests.
        let rest = self.upper.1.back();
        let lower = self
            .way
            .iter()
            .fold(rest, |place, node| place.after(own(*node)));
        let lower = lower.after(self.lower.1);
        let still = rest.after(self.upper.1);
        let half = half_way(still, lower, self.rest.shift);
        let half = half.ok_or_else(|| {
            let turn = still.back().after(lower).turn;
            2.0 * turn[3].abs().min(1.0).acos().to_degrees()
        })?;
        Ok(self.upper.1.after(half.after(self.rest)))
    }

    fn too_far(&self, rig: &Rig, degrees: f64, when: &str) -> String {
        let [name, lower, upper] = self.three.map(|bone| rig.bones[bone].name.as_str());
        format!(
            "{when}: bone \"{lower}\" is turned {degrees:.0} degrees against \"{upper}\"; beyond \
             {MOST_HALVED} the helper \"{name}\" could jump to the other side"
        )
    }
}

/// Adds a node for each helper.
fn add_nodes(skeleton: &Skeleton, helpers: &[Helper], file: &mut Numbers) -> Result<()> {
    for helper in helpers {
        let nodes = &skeleton.nodes;
        let place = helper.place(|node| Place {
            turn: nodes[node].turn,
            shift: nodes[node].shift,
        });
        let place =
            place.map_err(|degrees| helper.too_far(skeleton.rig, degrees, "as the file stands"))?;
        let list = file.list("nodes")?;
        let name = &skeleton.rig.bones[helper.three[0]].name;
        list.push(json!({"name": name, "translation": place.shift, "rotation": place.turn}));
        let parent = &mut list[helper.upper.0];
        match parent.get_mut("children").and_then(Value::as_array_mut) {
            Some(children) => children.push(json!(helper.node)),
            None => parent["children"] = json!([helper.node]),
        }
    }
    Ok(())
}

/// Makes the new file.
pub fn make(rig: &Rig, bytes: &[u8]) -> Result<Made> {
    let glb = Glb::parse(bytes)?;
    let skeleton = Skeleton::read(rig, &glb)?;
    let helpers = skeleton.helpers()?;
    let weights = read_weights(&skeleton, &glb)?;
    let idle = skeleton.idle(&glb)?;
    let tracks = read_tracks(rig, &skeleton, &helpers, &idle, &glb)?;
    let (json, binary) = glb.into_parts();
    let mut file = Numbers { json, binary };

    add_nodes(&skeleton, &helpers, &mut file)?;
    let (mut joints, mut matrices) = (Vec::new(), Vec::new());
    for bone in &skeleton.kept {
        let helper = helpers.iter().find(|helper| helper.three[0] == *bone);
        let own = helper.map(|helper| (helper.node, helper.rest.back()));
        if let Some((node, back)) = own.or(skeleton.joints[*bone]) {
            joints.push(node);
            matrices.push(columns(back));
        }
    }
    let matrices = file.floats("MAT4", &matrices)?;
    file.json["skins"][0]["joints"] = json!(joints);
    file.json["skins"][0]["inverseBindMatrices"] = json!(matrices);

    let (mut points, mut most_lost) = (0, 0.0_f64);
    for ((mesh, primitive), rows) in weights {
        points += rows.len();
        let mut parts = [Vec::new(), Vec::new()];
        for (four, share) in &rows {
            most_lost = most_lost.max(*share);
            for (part, row) in parts.iter_mut().zip(four) {
                part.extend(row);
            }
        }
        let bones = file.add(&parts[0], "VEC4", 5_121, false, rows.len())?;
        let shares = file.add(&parts[1], "VEC4", 5_121, true, rows.len())?;
        let attributes = &mut file.json["meshes"][mesh]["primitives"][primitive]["attributes"];
        let attributes = attributes.as_object_mut().ok_or("a mesh has no points")?;
        attributes.retain(|key, _| !key.starts_with("JOINTS_") && !key.starts_with("WEIGHTS_"));
        attributes.insert("JOINTS_0".to_owned(), json!(bones));
        attributes.insert("WEIGHTS_0".to_owned(), json!(shares));
    }

    // Nobody reads how a bone moves that is not there any more.
    let animations = file
        .json
        .get_mut("animations")
        .and_then(Value::as_array_mut);
    for animation in animations.into_iter().flatten() {
        if let Some(channels) = animation["channels"].as_array_mut() {
            channels.retain(|channel| {
                let node = channel["target"]["node"].as_u64();
                let node = node.and_then(|node| usize::try_from(node).ok());
                node.is_none_or(|node| !idle.contains(&node))
            });
        }
    }
    for (animation, node, track) in tracks {
        let input = file.floats("SCALAR", &track.times)?;
        // glTF wants to know the first and the last time of a clip's keys.
        if let [Some(first), Some(last)] = [track.times.first(), track.times.last()] {
            let accessor = &mut file.list("accessors")?[input];
            accessor["min"] = json!([single(first[0])]);
            accessor["max"] = json!([single(last[0])]);
        }
        let shifts = file.floats("VEC3", &track.shifts)?;
        let turns = file.floats("VEC4", &track.turns)?;
        let steps = if track.steps { "STEP" } else { "LINEAR" };
        for (path, output) in [("translation", shifts), ("rotation", turns)] {
            let animation = &mut file.json["animations"][animation];
            let push = |value: &mut Value, more: Value| {
                let all = value.as_array_mut().ok_or("a clip is broken")?;
                all.push(more);
                Ok::<_, String>(all.len() - 1)
            };
            let sampler = json!({"input": input, "output": output, "interpolation": steps});
            let sampler = push(&mut animation["samplers"], sampler)?;
            let target = json!({"node": node, "path": path});
            push(
                &mut animation["channels"],
                json!({"sampler": sampler, "target": target}),
            )?;
        }
    }
    Ok(Made {
        bytes: glb::write(&mut file.json, file.binary)?,
        bones: skeleton.kept.len(),
        left_out: skeleton.to_rig.len() + helpers.len() - skeleton.kept.len(),
        helpers: helpers.len(),
        points,
        lost: most_lost,
    })
}

/// For each primitive on bones, by the numbers of its mesh and of itself, its points.
type Weights = BTreeMap<(usize, usize), Vec<(Four, f64)>>;

fn read_weights(skeleton: &Skeleton, glb: &Glb) -> Result<Weights> {
    let mut on_bones = BTreeSet::new();
    let mut without = BTreeSet::new();
    for node in glb.list("nodes")? {
        if let Some(mesh) = node.get("mesh") {
            let mesh: usize = bounded(mesh, "a node: \"mesh\"")?;
            let list = if node.get("skin").is_some() {
                &mut on_bones
            } else {
                &mut without
            };
            list.insert(mesh);
        }
    }
    if let Some(mesh) = on_bones.intersection(&without).next() {
        return Err(format!("mesh {mesh} is there on bones and without them"));
    }
    let mut weights = BTreeMap::new();
    for mesh in on_bones {
        let context = format!("mesh {mesh}");
        let value = glb.list("meshes")?.get(mesh);
        let primitives = value
            .and_then(|value| value.get("primitives"))
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{context} has no shapes"))?;
        for (number, primitive) in primitives.iter().enumerate() {
            let primitive: &Object = as_object(primitive, &context)?;
            let attributes = as_object(field(primitive, "attributes", &context)?, &context)?;
            let places: usize = bounded(field(attributes, "POSITION", &context)?, &context)?;
            let count = glb.accessor::<3>(places, &["VEC3"], &[FLOAT])?.len();
            let held = read_held(glb, attributes, count, skeleton.to_rig.len(), &context)?;
            let rows = held.iter().map(|held| skeleton.four(held)).collect();
            weights.insert((mesh, number), rows);
        }
    }
    Ok(weights)
}

/// How the node of a helper moves in a clip.
struct Track {
    times: Vec<[f64; 1]>,
    shifts: Vec<[f64; 3]>,
    turns: Vec<[f64; 4]>,
    steps: bool,
}

/// The numbers of the clip and of the node, and the track.
type Tracks = Vec<(usize, usize, Track)>;

/// The first key and the last of the nodes in a clip that are chosen.
fn range(clip: &Clip, chosen: impl Fn(&usize) -> bool) -> [f64; 2] {
    let nodes = clip.tracks.iter().filter(|(node, _)| chosen(node));
    let tracks = nodes.flat_map(|(_, tracks)| {
        let shapes = tracks.shapes.as_ref().map(|shapes| &shapes.times);
        let moves = [&tracks.shift, &tracks.turn].into_iter().flatten();
        moves.map(|track| &track.times).chain(shapes)
    });
    tracks
        .flatten()
        .fold([f64::INFINITY, 0.0], |[first, last], time| {
            [first.min(*time), last.max(*time)]
        })
}

fn read_tracks(
    rig: &Rig,
    skeleton: &Skeleton,
    helpers: &[Helper],
    idle: &BTreeSet<usize>,
    glb: &Glb,
) -> Result<Tracks> {
    let mut all = Vec::new();
    for (number, animation) in glb.list("animations")?.iter().enumerate() {
        let name = glb.name("animations", number)?;
        let context = format!("clip \"{name}\"");
        let clip = Clip::read(glb, as_object(animation, &context)?, name, None, &context)?;
        let [first, last] = range(&clip, |node| idle.contains(node));
        let [start, end] = range(&clip, |node| !idle.contains(node));
        if first < start || last > end {
            return Err(format!(
                "{context}: only bones that are left out have keys at its beginning or its end, so \
                 it would get shorter; give another bone keys there"
            ));
        }
        for helper in helpers {
            let mut moments = Moments::default();
            let (mut steps, mut straight) = (false, false);
            let tracks = helper.way.iter().filter_map(|node| clip.tracks.get(node));
            for track in tracks
                .flat_map(|tracks| [&tracks.shift, &tracks.turn])
                .flatten()
            {
                moments.add(&track.times, track.steps)?;
                // One key is neither.
                if track.times.len() > 1 {
                    steps |= track.steps;
                    straight |= !track.steps;
                }
            }
            if steps && straight {
                let bone = &rig.bones[helper.three[1]].name;
                return Err(format!(
                    "{context}: bone \"{bone}\" moves in steps and between them; bake the clip"
                ));
            }
            let mut track = Track {
                times: Vec::new(),
                shifts: Vec::new(),
                turns: Vec::new(),
                steps,
            };
            for time in moments.0.into_values() {
                // In the file two times that are very near to each other can be the same.
                let same = |last: &[f64; 1]| single(last[0]).to_bits() == single(time).to_bits();
                if track.times.last().is_some_and(same) {
                    continue;
                }
                let place = helper.place(|node| clip.place(node, skeleton.nodes[node], time));
                let mut place = place.map_err(|degrees| {
                    helper.too_far(rig, degrees, &format!("{context} at {time:.3} seconds"))
                })?;
                // A turn and its negative are the same, but between two keys the nearer one counts.
                if let Some(last) = track.turns.last() {
                    let along: f64 = last.iter().zip(place.turn).map(|(a, b)| a * b).sum();
                    if along < 0.0 {
                        place.turn = place.turn.map(|part| -part);
                    }
                }
                track.times.push([time]);
                track.shifts.push(place.shift);
                track.turns.push(place.turn);
            }
            if !track.times.is_empty() {
                all.push((number, helper.node, track));
            }
        }
    }
    Ok(all)
}
