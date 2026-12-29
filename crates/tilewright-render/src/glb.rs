// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reads the part of a binary glTF 2.0 file (`.glb`) that a model is made
//! from. What would change the model and is not known here is an error.

use crate::view_file::{Result, as_object, bounded, field, number, optional, strict_json};
use serde_json::{Map, Value};
use std::cell::Cell;

/// Largest accepted file.
pub const MAXIMUM_GLB_BYTES: u64 = 256 * 1024 * 1024;
/// Most numbers that are read from one file. What is listed twice counts twice, so
/// a small file cannot ask for work without an end. A body with 128 bones and 2,048
/// poses, baked at 60 keys a second, takes little more than half of them.
pub const MAXIMUM_NUMBERS: usize = 1 << 25;

type Object = Map<String, Value>;

/// A file whose parts are read when they are asked for.
pub struct Glb {
    json: Value,
    binary: Vec<u8>,
    /// How many numbers may still be read.
    left: Cell<usize>,
}

/// A place in the tree of nodes.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub parent: Option<usize>,
    pub shift: [f64; 3],
    pub turn: [f64; 4],
    pub scale: [f64; 3],
}

impl Node {
    pub fn is_scaled(&self) -> bool {
        self.scale.iter().any(|part| (part - 1.0).abs() > 1e-4)
    }
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
    usize::try_from(u32::from_le_bytes(bytes)).ok()
}

fn chunk(bytes: &[u8], at: usize, kind: [u8; 4]) -> Option<(&[u8], usize)> {
    let start = at.checked_add(8)?;
    let end = start.checked_add(u32_at(bytes, at)?)?;
    (bytes.get(at + 4..start)? == kind).then_some((bytes.get(start..end)?, end))
}

/// The numbers of an optional array, or `usual`.
fn numbers<const N: usize>(
    object: &Object,
    key: &str,
    usual: [f64; N],
    context: &str,
) -> Result<[f64; N]> {
    let Some(value) = object.get(key) else {
        return Ok(usual);
    };
    let context = format!("{context}: \"{key}\"");
    let items = value
        .as_array()
        .filter(|items| items.len() == N)
        .ok_or_else(|| format!("{context}: expected {N} numbers"))?;
    let mut output = usual;
    for (slot, item) in output.iter_mut().zip(items) {
        *slot = number(item, &context)?;
    }
    Ok(output)
}

impl Glb {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let wrong = "the input is not a whole glTF 2.0 file (.glb)";
        if bytes.get(..4) != Some(b"glTF")
            || u32_at(bytes, 4) != Some(2)
            || u32_at(bytes, 8) != Some(bytes.len())
        {
            return Err(wrong.to_owned());
        }
        let (json, end) = chunk(bytes, 12, *b"JSON").ok_or(wrong)?;
        let (binary, end) = chunk(bytes, end, *b"BIN\0").ok_or(wrong)?;
        if end != bytes.len() {
            return Err("the .glb has unknown parts at its end".to_owned());
        }
        let json = strict_json(json, "the .glb")?;
        let root = as_object(&json, "the .glb")?;
        if let Some(required) = root.get("extensionsRequired") {
            return Err(format!(
                "the .glb cannot be read without extensions: {required}"
            ));
        }
        let glb = Self {
            json,
            binary: binary.to_vec(),
            left: Cell::new(MAXIMUM_NUMBERS),
        };
        let buffers = glb.list("buffers")?;
        let [buffer] = buffers else {
            return Err("the .glb must have one buffer".to_owned());
        };
        let length: usize = bounded(
            field(as_object(buffer, "buffer")?, "byteLength", "buffer")?,
            "buffer: \"byteLength\"",
        )?;
        if buffer.get("uri").is_some() || length > glb.binary.len() {
            return Err("the .glb must hold its buffer itself".to_owned());
        }
        Ok(glb)
    }

    /// A top-level list, empty if it is missing.
    pub fn list(&self, key: &str) -> Result<&[Value]> {
        match self.json.get(key) {
            None => Ok(&[]),
            Some(value) => value
                .as_array()
                .map(Vec::as_slice)
                .ok_or_else(|| format!("the .glb: \"{key}\" is not a list")),
        }
    }

    /// The description and the numbers, to make another file of them.
    pub fn into_parts(self) -> (Value, Vec<u8>) {
        (self.json, self.binary)
    }

    /// What the maker of the file noted about all of it.
    pub fn note(&self, key: &str) -> Option<&Value> {
        self.json.get("asset")?.get("extras")?.get(key)
    }

    fn item(&self, key: &str, index: usize) -> Result<&Object> {
        let value = self
            .list(key)?
            .get(index)
            .ok_or_else(|| format!("the .glb has no {key} {index}"))?;
        as_object(value, &format!("{key} {index}"))
    }

    /// The name of a material, a node and so on.
    pub fn name(&self, key: &str, index: usize) -> Result<&str> {
        self.item(key, index)?
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{key} {index} has no name"))
    }

    /// All nodes, checked to be trees.
    pub fn nodes(&self) -> Result<Vec<Node>> {
        let list = self.list("nodes")?;
        let mut nodes = Vec::with_capacity(list.len());
        for index in 0..list.len() {
            let node = self.item("nodes", index)?;
            let context = format!("nodes {index}");
            if node.contains_key("matrix") {
                return Err(format!(
                    "{context} is placed by a matrix; export move, turn and scale"
                ));
            }
            let turn = numbers(node, "rotation", [0.0, 0.0, 0.0, 1.0], &context)?;
            nodes.push(Node {
                parent: None,
                shift: numbers(node, "translation", [0.0; 3], &context)?,
                turn: unit(turn).ok_or_else(|| format!("{context} has no turn"))?,
                scale: numbers(node, "scale", [1.0; 3], &context)?,
            });
        }
        for (index, value) in list.iter().enumerate() {
            let context = format!("nodes {index}: \"children\"");
            for child in indices(value.get("children"), &context)? {
                let node = nodes
                    .get_mut(child)
                    .ok_or_else(|| format!("{context}: there is no node {child}"))?;
                if node.parent.replace(index).is_some() {
                    return Err(format!("node {child} hangs on two others"));
                }
            }
        }
        // With one parent each, a node is in a circle if its way up never ends.
        let mut known = vec![false; nodes.len()];
        for start in 0..nodes.len() {
            let mut way = Vec::new();
            let mut next = Some(start);
            while let Some(index) = next.filter(|index| !known[*index]) {
                known[index] = true;
                way.push(index);
                next = nodes[index].parent;
            }
            if next.is_some_and(|index| way.contains(&index)) {
                return Err(format!("node {start} hangs on itself"));
            }
        }
        Ok(nodes)
    }

    /// The only skin: its bones as nodes, and for each the matrix that takes it
    /// back from rest, column by column.
    pub fn skin(&self) -> Result<(Vec<usize>, Vec<[f64; 16]>)> {
        if self.list("skins")?.len() != 1 {
            return Err("the .glb must have one skin, the skeleton".to_owned());
        }
        let skin = self.item("skins", 0)?;
        let joints = indices(skin.get("joints"), "skin: \"joints\"")?;
        let context = "skin: \"inverseBindMatrices\"";
        let matrices = self.accessor::<16>(
            bounded(field(skin, "inverseBindMatrices", "skin")?, context)?,
            &["MAT4"],
            &[FLOAT],
        )?;
        if joints.len() != matrices.len() {
            return Err(format!("{context}: not one for each bone"));
        }
        Ok((joints, matrices))
    }

    /// The numbers of an accessor in rows of `N`. A shorter type than `N` is
    /// filled up with ones, as a colour without alpha is.
    pub fn accessor<const N: usize>(
        &self,
        index: usize,
        types: &[&str],
        components: &[Component],
    ) -> Result<Vec<[f64; N]>> {
        let context = format!("accessors {index}");
        let accessor = self.item("accessors", index)?;
        let refused = |what: &str| format!("{context}: {what} cannot be read here");
        if accessor.contains_key("sparse") {
            return Err(refused("sparse numbers"));
        }
        let kind = field(accessor, "type", &context)?.as_str().unwrap_or("");
        let width = match kind {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => 0,
        };
        if !types.contains(&kind) || width > N {
            return Err(refused(&format!("type \"{kind}\"")));
        }
        let code: u32 = bounded(field(accessor, "componentType", &context)?, &context)?;
        let normalized = optional(accessor, "normalized").and_then(Value::as_bool) == Some(true);
        let component = Component { code, normalized };
        let size = component.size().filter(|_| components.contains(&component));
        let Some(size) = size else {
            let shares = if normalized { ", normalized," } else { "" };
            return Err(refused(&format!("number format {code}{shares}")));
        };
        let whole = |object: &Object, key: &str| match object.get(key) {
            None => Ok(0_usize),
            Some(value) => bounded(value, &format!("{context}: \"{key}\"")),
        };
        let count = whole(accessor, "count")?;
        let view = bounded(field(accessor, "bufferView", &context)?, &context)?;
        let view = self.item("bufferViews", view)?;
        if whole(view, "buffer")? != 0 {
            return Err(format!("{context}: there is only buffer 0"));
        }
        let row = width * size;
        let stride = match whole(view, "byteStride")? {
            0 => row,
            stride if stride >= row => stride,
            _ => return Err(format!("{context}: \"byteStride\" is too small")),
        };
        let left = count
            .checked_mul(width)
            .and_then(|numbers| self.left.get().checked_sub(numbers))
            .ok_or_else(|| {
                format!(
                    "what is used of the .glb has more than {MAXIMUM_NUMBERS} numbers; what is \
                     used twice counts twice"
                )
            })?;
        self.left.set(left);
        let outside = || format!("{context} reaches out of the file");
        let start = whole(view, "byteOffset")?;
        let bytes = start
            .checked_add(whole(view, "byteLength")?)
            .and_then(|end| self.binary.get(start..end))
            .ok_or_else(outside)?;
        let first = whole(accessor, "byteOffset")?;
        let mut rows = Vec::new();
        for index in 0..count {
            let bytes = index
                .checked_mul(stride)
                .and_then(|at| at.checked_add(first))
                .and_then(|at| bytes.get(at..at.checked_add(row)?))
                .ok_or_else(outside)?;
            let mut output = [1.0; N];
            for (slot, bytes) in output.iter_mut().zip(bytes.chunks_exact(size)) {
                *slot = component
                    .number(bytes)
                    .ok_or_else(|| format!("{context} holds a number without a value"))?;
            }
            rows.push(output);
        }
        Ok(rows)
    }
}

/// Makes a file of a description and its numbers.
pub fn write(json: &mut Value, mut binary: Vec<u8>) -> Result<Vec<u8>> {
    let word = |number: usize| {
        let word = u32::try_from(number).map_err(|_| "the .glb would be too large".to_owned());
        word.map(u32::to_le_bytes)
    };
    binary.resize(binary.len().next_multiple_of(4), 0);
    json["buffers"][0]["byteLength"] = binary.len().into();
    let mut text =
        serde_json::to_vec(json).map_err(|error| format!("cannot write the .glb: {error}"))?;
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut file = b"glTF".to_vec();
    file.extend(word(2)?);
    file.extend(word(28 + text.len() + binary.len())?);
    for (kind, chunk) in [(b"JSON", &text), (b"BIN\0", &binary)] {
        file.extend(word(chunk.len())?);
        file.extend(kind);
        file.extend(chunk);
    }
    Ok(file)
}

/// A list of whole numbers, empty if it is missing.
fn indices(value: Option<&Value>, context: &str) -> Result<Vec<usize>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    value
        .as_array()
        .ok_or_else(|| format!("{context} is not a list"))?
        .iter()
        .map(|item| bounded(item, context))
        .collect()
}

/// A quaternion made one long; `None` if it has no length.
pub fn unit(turn: [f64; 4]) -> Option<[f64; 4]> {
    let length = turn.iter().map(|part| part * part).sum::<f64>().sqrt();
    (length > 1e-6 && length.is_finite()).then(|| turn.map(|part| part / length))
}

/// How a number is stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Component {
    code: u32,
    normalized: bool,
}

const fn plain(code: u32) -> Component {
    Component {
        code,
        normalized: false,
    }
}

const fn share(code: u32) -> Component {
    Component {
        code,
        normalized: true,
    }
}

pub const FLOAT: Component = plain(5_126);
pub const BYTE: Component = plain(5_121);
pub const SHORT: Component = plain(5_123);
pub const LONG: Component = plain(5_125);
pub const BYTE_SHARE: Component = share(5_121);
pub const SHORT_SHARE: Component = share(5_123);
pub const SIGNED_BYTE_SHARE: Component = share(5_120);
pub const SIGNED_SHORT_SHARE: Component = share(5_122);

impl Component {
    const fn size(self) -> Option<usize> {
        match self.code {
            5_120 | 5_121 => Some(1),
            5_122 | 5_123 => Some(2),
            5_125 | 5_126 => Some(4),
            _ => None,
        }
    }

    fn number(self, bytes: &[u8]) -> Option<f64> {
        let (value, whole) = match (self.code, bytes) {
            (5_120, [a]) => (f64::from(i8::from_le_bytes([*a])), 127.0),
            (5_121, [a]) => (f64::from(*a), 255.0),
            (5_122, [a, b]) => (f64::from(i16::from_le_bytes([*a, *b])), 32_767.0),
            (5_123, [a, b]) => (f64::from(u16::from_le_bytes([*a, *b])), 65_535.0),
            (5_125, [a, b, c, d]) => (f64::from(u32::from_le_bytes([*a, *b, *c, *d])), 1.0),
            (5_126, [a, b, c, d]) => (f64::from(f32::from_le_bytes([*a, *b, *c, *d])), 1.0),
            _ => return None,
        };
        let value = if self.normalized {
            (value / whole).max(-1.0)
        } else {
            value
        };
        value.is_finite().then_some(value)
    }
}
