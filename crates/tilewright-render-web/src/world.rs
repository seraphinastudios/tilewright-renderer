// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The packed object records a page sends to change its tile world: one
//! fixed-size head per object, then one record per animation frame, then the
//! frames' pivots if any has one, all little-endian. The TypeScript `World`
//! writes them; `docs/WEB.md` documents the layout.

use crate::{errors::CodedError, shapes::decode_shapes, textures::WebTextures};
use tilewright_render_world::{
    AmbientField, Anchor, Animation, AnimationFrame, AnimationMode, CliffArt, ContactShadow,
    Cutaway, FogField, GlowEffect, GroundPicture, HeightField, HiddenLine,
    MAXIMUM_ANIMATION_FRAMES, MAXIMUM_HEIGHT_FIELD_CELLS, MAXIMUM_OBJECT_FACES,
    MAXIMUM_TILE_COORDINATE, ObjectFace, Shadow, Sky, SkyLight, TextureRef, Visibility, Wall,
    WallField, WallTop, Water, WorldObject,
};
use tilewright_scene::{Digest256, ResourceId, SceneLimits, SemanticId, TextureRect};

/// Bytes of one object's head: 53 words.
pub const OBJECT_HEAD_BYTES: usize = 212;
/// Bytes of one face: 38 words and a frame.
pub const OBJECT_FACE_BYTES: usize = 152 + OBJECT_FRAME_BYTES;
/// Bytes of one animation frame: 9 words and the texture's digest.
pub const OBJECT_FRAME_BYTES: usize = 68;
/// Bytes of one animation frame's pivot: 2 numbers.
pub const OBJECT_PIVOT_BYTES: usize = 8;
const FRAME_DIGEST_OFFSET: usize = 36;

/// The object is reported by picking.
pub const FLAG_PICKABLE: u32 = 1;
/// The object draws again after the next diagonal or row.
pub const FLAG_DOUBLE_DRAW: u32 = 1 << 1;
/// The object has a glow.
pub const FLAG_GLOW: u32 = 1 << 2;
/// The object stands on its tile; without it, it is ground.
pub const FLAG_STANDING: u32 = 1 << 3;
/// Bits 4–5 hold the animation mode: 0 loop, 1 ping-pong, 2 once.
pub const MODE_SHIFT: u32 = 4;
/// The object covers its own level, as a roof does.
pub const FLAG_OVERHEAD: u32 = 1 << 6;
/// One more frame record follows the animation's: the art of the ground's
/// cliff faces, with no duration.
pub const FLAG_CLIFF: u32 = 1 << 7;
/// The object shines by itself and takes no light.
pub const FLAG_EMISSIVE: u32 = 1 << 8;
/// The object casts a shadow in the light of the sky.
pub const FLAG_SHADOW: u32 = 1 << 9;
/// The object darkens the ground under it.
pub const FLAG_CONTACT: u32 = 1 << 10;
/// The object has the water of words 33–38.
pub const FLAG_WATER: u32 = 1 << 11;
/// Two numbers for each animation frame follow the frame records: its pivot,
/// or twice NaN for a frame without one.
pub const FLAG_PIVOTS: u32 = 1 << 12;
/// Others stand on the standing object.
pub const FLAG_UNDERFOOT: u32 = 1 << 13;
/// The object has the hidden line of words 42–51.
pub const FLAG_HIDDEN_LINE: u32 = 1 << 14;
/// The object does not count as a cover for what is behind it.
pub const FLAG_HIDES_NOTHING: u32 = 1 << 15;
/// The object is ground that shows a ground picture: word 26 is the picture's
/// number instead of a count, and no frame records or pivots follow.
pub const FLAG_PICTURE: u32 = 1 << 16;
const KNOWN_FLAGS: u32 = FLAG_PICKABLE
    | FLAG_DOUBLE_DRAW
    | FLAG_GLOW
    | FLAG_STANDING
    | (3 << MODE_SHIFT)
    | FLAG_OVERHEAD
    | FLAG_CLIFF
    | FLAG_EMISSIVE
    | FLAG_SHADOW
    | FLAG_CONTACT
    | FLAG_WATER
    | FLAG_PIVOTS
    | FLAG_UNDERFOOT
    | FLAG_HIDDEN_LINE
    | FLAG_HIDES_NOTHING
    | FLAG_PICTURE;

pub(crate) fn malformed(detail: &str) -> CodedError {
    CodedError::new("invalid-world", detail)
}

pub(crate) fn too_many(detail: &str) -> CodedError {
    CodedError::new("limit-exceeded", detail)
}

/// Little-endian words of one record whose length is already checked.
pub(crate) struct Words<'a>(pub(crate) &'a [u8]);

impl Words<'_> {
    fn bytes<const N: usize>(&self, start: usize) -> [u8; N] {
        std::array::from_fn(|index| self.0[start + index])
    }

    pub(crate) fn word(&self, index: usize) -> u32 {
        u32::from_le_bytes(self.bytes(index * 4))
    }

    fn halves(&self, index: usize) -> [u16; 2] {
        let word = self.bytes::<4>(index * 4);
        [
            u16::from_le_bytes([word[0], word[1]]),
            u16::from_le_bytes([word[2], word[3]]),
        ]
    }

    pub(crate) fn float(&self, index: usize) -> f32 {
        f32::from_bits(self.word(index))
    }

    pub(crate) fn floats<const N: usize>(&self, start: usize) -> [f32; N] {
        std::array::from_fn(|index| self.float(start + index))
    }

    fn long(&self, index: usize) -> u64 {
        u64::from_le_bytes(self.bytes(index * 4))
    }
}

/// A JavaScript number holding a tile coordinate in the compiler's range.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::float_cmp
)]
pub(crate) fn tile_coordinate(value: f64) -> Option<i64> {
    let bound = MAXIMUM_TILE_COORDINATE as f64;
    (value.trunc() == value && value.abs() <= bound).then_some(value as i64)
}

/// Shapes are small and can build many faces, so a change's are bounded
/// together: about a million by default, or 260 MB.
const SHAPE_FACES_PER_OBJECT: usize = 8;

/// Decodes packed objects. Each frame names its texture's full identity,
/// digest included, and the store must hold that exact texture. The compiler
/// validates every other value when the change is applied.
///
/// # Errors
/// Returns `invalid-world` for malformed records, `unknown-texture`, or
/// `limit-exceeded` for more objects or frames than a world can hold,
/// checked before they are decoded, or for shapes that build more than
/// 8 faces for each object a change may hold.
pub fn decode_objects(
    mut records: &[u8],
    textures: &WebTextures,
    limits: SceneLimits,
) -> Result<Vec<WorldObject>, CodedError> {
    let mut objects = Vec::new();
    let mut built = 0;
    while !records.is_empty() {
        if objects.len() >= limits.maximum_quads {
            return Err(too_many("too many objects in one change"));
        }
        let (head, rest) = records
            .split_at_checked(OBJECT_HEAD_BYTES)
            .ok_or_else(|| malformed("buffer ends inside an object"))?;
        let head = Words(head);
        let count = if head.word(1) & FLAG_PICTURE == 0 {
            head.word(26) as usize
        } else {
            0
        };
        let cliff = head.word(1) & FLAG_CLIFF != 0;
        if count > MAXIMUM_ANIMATION_FRAMES {
            return Err(too_many("an animation lists too many frames"));
        }
        let (frames, rest) = rest
            .split_at_checked((count + usize::from(cliff)) * OBJECT_FRAME_BYTES)
            .ok_or_else(|| malformed("buffer ends inside an animation"))?;
        let pivots = if head.word(1) & FLAG_PIVOTS == 0 {
            0
        } else {
            count * OBJECT_PIVOT_BYTES
        };
        let (pivots, rest) = rest
            .split_at_checked(pivots)
            .ok_or_else(|| malformed("buffer ends inside the pivots"))?;
        let count = head.word(40) as usize;
        if count > MAXIMUM_OBJECT_FACES {
            return Err(too_many("an object lists too many faces"));
        }
        let (faces, rest) = rest
            .split_at_checked(count * OBJECT_FACE_BYTES)
            .ok_or_else(|| malformed("buffer ends inside a face"))?;
        let listed = faces
            .chunks_exact(OBJECT_FACE_BYTES)
            .map(|face| decode_face(face, textures))
            .collect::<Result<Vec<_>, _>>()?;
        let mut frames = frames
            .chunks_exact(OBJECT_FRAME_BYTES)
            .map(|frame| decode_frame(&Words(frame), textures))
            .collect::<Result<Vec<_>, _>>()?;
        let cliff = cliff.then(|| frames.pop()).flatten();
        if cliff.is_some_and(|art| art.millis != 0) {
            return Err(malformed("cliff art has no duration"));
        }
        for (frame, pivot) in frames
            .iter_mut()
            .zip(pivots.chunks_exact(OBJECT_PIVOT_BYTES))
        {
            let pivot = Words(pivot).floats::<2>(0);
            frame.pivot = (!pivot.iter().all(|value| value.is_nan())).then_some(pivot);
        }
        let object = decode_object(&head, frames)?;
        let (mut faces, rest) = decode_shapes(rest, head.word(41) as usize, object.tile, textures)?;
        records = rest;
        built += faces.len();
        if built > limits.maximum_quads.saturating_mul(SHAPE_FACES_PER_OBJECT) {
            return Err(too_many("a change builds too many faces from shapes"));
        }
        if faces.len() + listed.len() > MAXIMUM_OBJECT_FACES {
            return Err(too_many("an object has too many faces"));
        }
        faces.extend(listed);
        objects.push(WorldObject {
            cliff: cliff.map(|art| CliffArt {
                texture: art.texture,
                rect: art.rect,
            }),
            faces,
            ..object
        });
    }
    Ok(objects)
}

#[allow(clippy::too_many_lines)] // A list of fields.
fn decode_object(head: &Words<'_>, frames: Vec<AnimationFrame>) -> Result<WorldObject, CodedError> {
    let flags = head.word(1);
    if flags & !KNOWN_FLAGS != 0 {
        return Err(malformed("unknown object flag"));
    }
    let mode = match (flags >> MODE_SHIFT) & 3 {
        0 => AnimationMode::Loop,
        1 => AnimationMode::PingPong,
        2 => AnimationMode::Once,
        _ => return Err(malformed("unknown animation mode")),
    };
    let glow = if flags & FLAG_GLOW == 0 {
        if (20..26).any(|index| head.word(index) != 0) {
            return Err(malformed("glow values without the glow flag"));
        }
        None
    } else {
        Some(GlowEffect {
            color: head.floats(20),
            radius_px: head.float(24),
            pulse_millis: head.word(25),
        })
    };
    let shadow = if flags & FLAG_SHADOW == 0 {
        if (28..31).any(|index| head.word(index) != 0) {
            return Err(malformed("shadow values without the shadow flag"));
        }
        None
    } else {
        Some(Shadow {
            height: head.float(28),
            radius: head.float(29),
            strength: head.float(30),
        })
    };
    let contact = if flags & FLAG_CONTACT == 0 {
        if (31..33).any(|index| head.word(index) != 0) {
            return Err(malformed("contact values without the contact flag"));
        }
        None
    } else {
        Some(ContactShadow {
            radius: head.float(31),
            strength: head.float(32),
        })
    };
    let water = if flags & FLAG_WATER == 0 {
        if (33..39).any(|index| head.word(index) != 0) {
            return Err(malformed("water values without the water flag"));
        }
        None
    } else {
        Some(Water {
            size: head.float(33),
            speed: head.float(34),
            flow: [head.float(35), head.float(36)],
            ripple: head.float(37),
            glint: head.float(38),
        })
    };
    let hidden_line = if flags & FLAG_HIDDEN_LINE == 0 {
        if (42..52).any(|index| head.word(index) != 0) {
            return Err(malformed("line values without the hidden line flag"));
        }
        None
    } else {
        Some(HiddenLine {
            color: head.floats(42),
            inner: head.floats(46),
            width: head.float(50),
            light: head.float(51),
        })
    };
    let picture = (flags & FLAG_PICTURE != 0).then(|| u16::try_from(head.word(26)));
    let picture = picture
        .transpose()
        .map_err(|_| malformed("unknown number of a ground picture"))?;
    if picture.is_some() && flags & (FLAG_STANDING | FLAG_PIVOTS) != 0 {
        return Err(malformed(
            "only ground without pivots shows a ground picture",
        ));
    }
    let coordinate = |index| {
        tile_coordinate(f64::from_bits(head.long(index)))
            .ok_or_else(|| malformed("tile coordinates must be whole and in range"))
    };
    let cover = match head.word(52) {
        0 => None,
        kind => Some(u8::try_from(kind - 1).map_err(|_| malformed("unknown kind of cover"))?),
    };
    let [level, surface] = head.halves(27);
    let [rank, sub_layer] = head.halves(2);
    Ok(WorldObject {
        cover,
        semantic_id: SemanticId(head.word(0)),
        tile: [coordinate(6)?, coordinate(8)?],
        footprint: head.halves(3),
        layer_rank: rank,
        sub_layer: sub_layer.cast_signed(),
        anchor: if flags & FLAG_STANDING == 0 {
            Anchor::Ground
        } else {
            Anchor::Standing
        },
        animation: Animation {
            frames,
            mode,
            phase_millis: head.word(5),
        },
        offset_px: head.floats(10),
        z: head.word(4).cast_signed(),
        scale: head.floats(12),
        rotation_degrees: head.float(14),
        alpha: head.float(15),
        tint: head.floats(16),
        grayscale: head.float(19),
        glow,
        double_draw: flags & FLAG_DOUBLE_DRAW != 0,
        pickable: flags & FLAG_PICKABLE != 0,
        level: level.cast_signed(),
        surface,
        overhead: flags & FLAG_OVERHEAD != 0,
        underfoot: flags & FLAG_UNDERFOOT != 0,
        cliff: None,
        emissive: flags & FLAG_EMISSIVE != 0,
        shadow,
        contact,
        water,
        show_through: head.float(39),
        hidden_line,
        hides: flags & FLAG_HIDES_NOTHING == 0,
        faces: Vec::new(),
        picture,
    })
}

/// A face: 12 numbers of corners, 8 of texture coordinates, 12 of normals, 4
/// of shade, its alpha, the way to its light's tile, which wall it is the top of
/// (0 none, 1 south, 2 east), a 0, then its art as a frame.
fn decode_face(face: &[u8], textures: &WebTextures) -> Result<ObjectFace, CodedError> {
    let words = Words(face);
    let art = decode_frame(
        &Words(&face[OBJECT_FACE_BYTES - OBJECT_FRAME_BYTES..]),
        textures,
    )?;
    let [east, south, wall_top, rest] = words.bytes::<4>(37 * 4);
    let wall_top = match wall_top {
        0 => None,
        1 => Some(WallTop::South),
        2 => Some(WallTop::East),
        _ => return Err(malformed("a face holds unknown values")),
    };
    if rest != 0 || art.millis != 0 {
        return Err(malformed("a face holds unknown values"));
    }
    Ok(ObjectFace {
        texture: art.texture,
        rect: art.rect,
        corners: std::array::from_fn(|corner| words.floats(corner * 3)),
        uvs: std::array::from_fn(|corner| words.floats(12 + corner * 2)),
        normals: std::array::from_fn(|corner| words.floats(20 + corner * 3)),
        shade: words.floats(32),
        alpha: words.float(36),
        light_tile: [east, south].map(u8::cast_signed),
        wall_top,
    })
}

pub(crate) fn decode_frame(
    frame: &Words<'_>,
    textures: &WebTextures,
) -> Result<AnimationFrame, CodedError> {
    let id = ResourceId(frame.long(0));
    let revision = frame.long(2);
    let digest = Digest256(frame.bytes(FRAME_DIGEST_OFFSET));
    let (_, [width, height]) = textures
        .describe(id, revision)
        .filter(|(stored, _)| *stored == digest)
        .ok_or_else(|| {
            CodedError::new(
                "unknown-texture",
                format!("texture {} revision {revision} is not uploaded", id.0),
            )
        })?;
    let [x, y, frame_width, frame_height] = [4, 5, 6, 7].map(|index| frame.word(index));
    Ok(AnimationFrame {
        texture: TextureRef {
            id,
            revision,
            digest,
            width,
            height,
        },
        // An empty rectangle means the whole texture.
        rect: ([x, y, frame_width, frame_height] != [0; 4]).then_some(TextureRect {
            x,
            y,
            width: frame_width,
            height: frame_height,
        }),
        millis: frame.word(8),
        pivot: None,
    })
}

/// A ground picture: its art as a frame, the size of a tile in it, its tint and
/// whether it is mirrored. The frame checks its values.
///
/// # Errors
/// Returns `invalid-world` for a frame of another length or with a duration, and
/// `unknown-texture` for a texture that is not uploaded.
pub fn decode_ground_picture(
    frame: &[u8],
    tile: [u32; 2],
    tint: [f32; 3],
    mirrored: bool,
    textures: &WebTextures,
) -> Result<GroundPicture, CodedError> {
    if frame.len() != OBJECT_FRAME_BYTES {
        return Err(malformed("a ground picture has one frame"));
    }
    let art = decode_frame(&Words(frame), textures)?;
    if art.millis != 0 {
        return Err(malformed("a ground picture has no duration"));
    }
    Ok(GroundPicture {
        rect: art.rect,
        tint,
        mirrored,
        ..GroundPicture::new(art.texture, tile)
    })
}

/// A height field from row-major heights, `i32::MIN` marking tiles without
/// ground.
///
/// # Errors
/// Returns `invalid-world` for an origin or a number of heights that does
/// not fit, and `limit-exceeded` for too many.
pub fn decode_heights(
    origin: [f64; 2],
    width: u32,
    height: u32,
    heights: &[i32],
) -> Result<HeightField, CodedError> {
    if heights.len() > MAXIMUM_HEIGHT_FIELD_CELLS {
        return Err(too_many("the height field has too many tiles"));
    }
    if u64::from(width) * u64::from(height) != heights.len() as u64 {
        return Err(malformed("heights must be width × height numbers"));
    }
    let [Some(x), Some(y)] = origin.map(tile_coordinate) else {
        return Err(malformed(
            "the height field's origin must be whole and in range",
        ));
    };
    Ok(HeightField {
        origin: [x, y],
        width,
        height,
        heights: heights
            .iter()
            .map(|height| (*height != i32::MIN).then_some(*height))
            .collect(),
    })
}

/// A fog field from row-major tiles: 0 unseen, 1 remembered, 2 visible.
///
/// # Errors
/// Returns `invalid-world` for an unknown value, or an origin or a number of
/// tiles that does not fit, and `limit-exceeded` for too many.
pub fn decode_fog(
    origin: [f64; 2],
    width: u32,
    height: u32,
    tiles: &[u8],
) -> Result<FogField, CodedError> {
    if tiles.len() > MAXIMUM_HEIGHT_FIELD_CELLS {
        return Err(too_many("the fog has too many tiles"));
    }
    if u64::from(width) * u64::from(height) != tiles.len() as u64 {
        return Err(malformed("fog must be width × height tiles"));
    }
    let [Some(x), Some(y)] = origin.map(tile_coordinate) else {
        return Err(malformed("the fog's origin must be whole and in range"));
    };
    let tiles = tiles
        .iter()
        .map(|tile| match tile {
            0 => Ok(Visibility::Unseen),
            1 => Ok(Visibility::Remembered),
            2 => Ok(Visibility::Visible),
            _ => Err(malformed("unknown fog value")),
        })
        .collect::<Result<_, _>>()?;
    Ok(FogField {
        origin: [x, y],
        width,
        height,
        tiles,
    })
}

/// Numbers that make up one light of a sky.
pub const SKY_LIGHT_NUMBERS: usize = 12;

/// A sky from its open colour, the height of its walls and its lights: where
/// each stands, whether it has a next place, that place, how much of its
/// light comes from there, its colour and its softness.
///
/// # Errors
/// Returns `invalid-world` for a part of a light, and `limit-exceeded` for
/// too many.
pub fn decode_sky(open: [f32; 3], wall_height: f32, lights: &[f32]) -> Result<Sky, CodedError> {
    let (records, rest) = lights.as_chunks::<SKY_LIGHT_NUMBERS>();
    if !rest.is_empty() {
        return Err(malformed("the sky ends inside a light"));
    }
    let mut sky = Sky {
        open,
        wall_height,
        ..Sky::default()
    };
    if records.len() > sky.lights.len() {
        return Err(too_many("the sky has too many lights"));
    }
    for (slot, light) in sky.lights.iter_mut().zip(records) {
        let [
            x,
            y,
            up,
            moves,
            next_x,
            next_y,
            next_up,
            blend,
            red,
            green,
            blue,
            softness,
        ] = *light;
        *slot = Some(SkyLight {
            toward: [x, y, up],
            next: (moves != 0.0).then_some([next_x, next_y, next_up]),
            blend,
            color: [red, green, blue],
            softness,
        });
    }
    Ok(sky)
}

/// The origin of a field of `N` bytes a tile, checked against its size.
pub(crate) fn byte_field<const N: usize>(
    origin: [f64; 2],
    width: u32,
    height: u32,
    bytes: &[u8],
) -> Result<([i64; 2], impl Iterator<Item = [u8; N]>), CodedError> {
    if bytes.len() > MAXIMUM_HEIGHT_FIELD_CELLS * N {
        return Err(too_many("the field has too many tiles"));
    }
    if u128::from(width) * u128::from(height) * N as u128 != bytes.len() as u128 {
        return Err(malformed("the field must have width × height tiles"));
    }
    let [Some(x), Some(y)] = origin.map(tile_coordinate) else {
        return Err(malformed("the field's origin must be whole and in range"));
    };
    let tiles = bytes
        .chunks_exact(N)
        .map(|tile| std::array::from_fn(|index| tile[index]));
    Ok(([x, y], tiles))
}

/// A wall field from row-major tiles of 6 bytes: how opaque the body, the
/// sides towards lower y, higher x, higher y and lower x, and the floor are.
/// With 7 bytes a tile, the last is how far a round body reaches.
///
/// # Errors
/// Returns `invalid-world` for an origin or a number of bytes that does not
/// fit, and `limit-exceeded` for too many.
pub fn decode_walls(
    origin: [f64; 2],
    width: u32,
    height: u32,
    bytes: &[u8],
) -> Result<WallField, CodedError> {
    let wall = |[body, up, right, down, left, floor]: [u8; 6], round: u8| Wall {
        body,
        sides: [up, right, down, left],
        floor,
        round,
    };
    let count = u128::from(width) * u128::from(height);
    let (origin, tiles) = if count > 0 && count * 7 == bytes.len() as u128 {
        let (origin, tiles) = byte_field(origin, width, height, bytes)?;
        let tiles = tiles.map(|[body, up, right, down, left, floor, round]| {
            wall([body, up, right, down, left, floor], round)
        });
        (origin, tiles.collect())
    } else {
        let (origin, tiles) = byte_field(origin, width, height, bytes)?;
        (origin, tiles.map(|tile| wall(tile, 0)).collect())
    };
    Ok(WallField {
        origin,
        width,
        height,
        tiles,
    })
}

/// An ambient field from row-major tiles of 3 bytes.
///
/// # Errors
/// As [`decode_walls`].
pub fn decode_ambient(
    origin: [f64; 2],
    width: u32,
    height: u32,
    bytes: &[u8],
) -> Result<AmbientField, CodedError> {
    let (origin, tiles) = byte_field(origin, width, height, bytes)?;
    Ok(AmbientField {
        origin,
        width,
        height,
        tiles: tiles.collect(),
    })
}

/// A cutaway over one tile.
///
/// # Errors
/// Returns `invalid-world` for a tile that is not whole or in range.
pub fn decode_cutaway(tile: [f64; 2], level: i16, opacity: f32) -> Result<Cutaway, CodedError> {
    let [Some(x), Some(y)] = tile.map(tile_coordinate) else {
        return Err(malformed("the cutaway's tile must be whole and in range"));
    };
    Ok(Cutaway {
        tile: [x, y],
        level,
        opacity,
    })
}

/// Packs one object. The TypeScript `World` writes the same bytes; Rust
/// callers and tests use this to build buffers. A pivot of twice NaN, which
/// `compile` refuses, is how the record says that a frame has none, so it is
/// packed as no pivot.
#[must_use]
#[allow(clippy::cast_precision_loss, clippy::too_many_lines)] // A list of fields.
pub fn encode_object(object: &WorldObject) -> Vec<u8> {
    let frames = &object.animation.frames;
    let mut bytes = Vec::with_capacity(
        OBJECT_HEAD_BYTES
            + (frames.len() + 1) * (OBJECT_FRAME_BYTES + OBJECT_PIVOT_BYTES)
            + object.faces.len() * OBJECT_FACE_BYTES,
    );
    let mode = match object.animation.mode {
        AnimationMode::Loop => 0,
        AnimationMode::PingPong => 1,
        AnimationMode::Once => 2,
    };
    let pivots = frames.iter().any(|frame| frame.pivot.is_some());
    let flag = |set: bool, flag: u32| if set { flag } else { 0 };
    let mut word = |value: u32| bytes.extend_from_slice(&value.to_le_bytes());
    let halves = |low: u16, high: u16| u32::from(low) | (u32::from(high) << 16);
    word(object.semantic_id.0);
    word(
        flag(object.pickable, FLAG_PICKABLE)
            | flag(object.double_draw, FLAG_DOUBLE_DRAW)
            | flag(object.glow.is_some(), FLAG_GLOW)
            | flag(object.anchor == Anchor::Standing, FLAG_STANDING)
            | (mode << MODE_SHIFT)
            | flag(object.overhead, FLAG_OVERHEAD)
            | flag(object.underfoot, FLAG_UNDERFOOT)
            | flag(object.cliff.is_some(), FLAG_CLIFF)
            | flag(object.emissive, FLAG_EMISSIVE)
            | flag(object.shadow.is_some(), FLAG_SHADOW)
            | flag(object.contact.is_some(), FLAG_CONTACT)
            | flag(object.water.is_some(), FLAG_WATER)
            | flag(pivots, FLAG_PIVOTS)
            | flag(object.hidden_line.is_some(), FLAG_HIDDEN_LINE)
            | flag(!object.hides, FLAG_HIDES_NOTHING)
            | flag(object.picture.is_some(), FLAG_PICTURE),
    );
    word(halves(object.layer_rank, object.sub_layer.cast_unsigned()));
    word(halves(object.footprint[0], object.footprint[1]));
    word(object.z.cast_unsigned());
    word(object.animation.phase_millis);
    for value in object.tile {
        for half in (value as f64).to_le_bytes().chunks_exact(4) {
            word(u32::from_le_bytes([half[0], half[1], half[2], half[3]]));
        }
    }
    for value in object
        .offset_px
        .iter()
        .chain(&object.scale)
        .chain([&object.rotation_degrees, &object.alpha])
        .chain(&object.tint)
        .chain([&object.grayscale])
    {
        word(value.to_bits());
    }
    let glow = object.glow.map_or([0; 6], |glow| {
        let [red, green, blue, alpha] = glow.color.map(f32::to_bits);
        [
            red,
            green,
            blue,
            alpha,
            glow.radius_px.to_bits(),
            glow.pulse_millis,
        ]
    });
    glow.into_iter().for_each(&mut word);
    let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
    word(object.picture.map_or(count, u32::from));
    word(u32::from(object.level.cast_unsigned()) | u32::from(object.surface) << 16);
    let shadow = object.shadow.map_or([0; 3], |shadow| {
        [shadow.height, shadow.radius, shadow.strength].map(f32::to_bits)
    });
    shadow.into_iter().for_each(&mut word);
    let contact = object.contact.map_or([0; 2], |contact| {
        [contact.radius, contact.strength].map(f32::to_bits)
    });
    contact.into_iter().for_each(&mut word);
    let water = object.water.map_or([0; 6], |water| {
        let [across, down] = water.flow;
        [
            water.size,
            water.speed,
            across,
            down,
            water.ripple,
            water.glint,
        ]
        .map(f32::to_bits)
    });
    water.into_iter().for_each(&mut word);
    word(object.show_through.to_bits());
    word(u32::try_from(object.faces.len()).unwrap_or(u32::MAX));
    // Shapes are faces by now.
    word(0);
    let line = object.hidden_line.map_or([0.0; 10], |line| {
        let ([r, g, b, a], [ir, ig, ib, ia]) = (line.color, line.inner);
        [r, g, b, a, ir, ig, ib, ia, line.width, line.light]
    });
    for value in line {
        word(value.to_bits());
    }
    word(object.cover.map_or(0, |kind| u32::from(kind) + 1));
    let cliff = object.cliff.map(|art| AnimationFrame {
        texture: art.texture,
        rect: art.rect,
        millis: 0,
        pivot: None,
    });
    for frame in frames.iter().chain(&cliff) {
        encode_frame(&mut bytes, *frame);
    }
    for frame in frames.iter().filter(|_| pivots) {
        for value in frame.pivot.unwrap_or([f32::NAN; 2]) {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    for face in &object.faces {
        encode_face(&mut bytes, face);
    }
    bytes
}

fn encode_face(bytes: &mut Vec<u8>, face: &ObjectFace) {
    let numbers = face
        .corners
        .as_flattened()
        .iter()
        .chain(face.uvs.as_flattened())
        .chain(face.normals.as_flattened())
        .chain(&face.shade)
        .chain([&face.alpha]);
    for value in numbers {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let [east, south] = face.light_tile.map(i8::cast_unsigned);
    let wall_top = match face.wall_top {
        None => 0,
        Some(WallTop::South) => 1,
        Some(WallTop::East) => 2,
    };
    bytes.extend_from_slice(&[east, south, wall_top, 0]);
    let art = AnimationFrame {
        texture: face.texture,
        rect: face.rect,
        millis: 0,
        pivot: None,
    };
    encode_frame(bytes, art);
}

fn encode_frame(bytes: &mut Vec<u8>, frame: AnimationFrame) {
    bytes.extend_from_slice(&frame.texture.id.0.to_le_bytes());
    bytes.extend_from_slice(&frame.texture.revision.to_le_bytes());
    let rect = frame
        .rect
        .map_or([0; 4], |rect| [rect.x, rect.y, rect.width, rect.height]);
    for value in rect.into_iter().chain([frame.millis]) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&frame.texture.digest.0);
}

#[cfg(test)]
mod tests {
    use super::{
        OBJECT_FACE_BYTES, OBJECT_FRAME_BYTES, OBJECT_HEAD_BYTES, OBJECT_PIVOT_BYTES,
        SKY_LIGHT_NUMBERS, decode_cutaway, decode_fog, decode_ground_picture, decode_heights,
        decode_objects, decode_sky, decode_walls, encode_frame, encode_object,
    };
    use crate::textures::WebTextures;
    use tilewright_render_world::{
        Anchor, Animation, AnimationFrame, AnimationMode, CliffArt, ContactShadow, GlowEffect,
        GroundPicture, HiddenLine, MAXIMUM_OBJECT_FACES, ObjectFace, Shadow, TextureRef,
        Visibility, Wall, WallTop, Water, WorldObject,
    };
    use tilewright_scene::{ResourceId, SceneLimits, SemanticId, TextureRect};

    fn store() -> (WebTextures, TextureRef) {
        let textures = WebTextures::default();
        let id = ResourceId((1 << 40) + 5);
        let digest = textures.insert(id, 1 << 33, 4, 2, &[255; 32]).unwrap();
        let texture = TextureRef {
            id,
            revision: 1 << 33,
            digest,
            width: 4,
            height: 2,
        };
        (textures, texture)
    }

    fn object(texture: TextureRef) -> WorldObject {
        let part = |x: u32, millis: u32| {
            let rect = TextureRect {
                x,
                y: 0,
                width: 2,
                height: 2,
            };
            AnimationFrame::part(texture, rect, millis)
        };
        WorldObject {
            cover: Some(14),
            semantic_id: SemanticId(9),
            tile: [-(1 << 40), 12],
            footprint: [2, 3],
            layer_rank: 60_000,
            sub_layer: -4,
            anchor: Anchor::Standing,
            animation: Animation {
                frames: vec![
                    part(0, 120),
                    AnimationFrame {
                        pivot: Some([-1.5, 40.25]),
                        ..part(2, 80)
                    },
                    AnimationFrame::whole(texture, 7),
                ],
                mode: AnimationMode::PingPong,
                phase_millis: 33,
            },
            offset_px: [1.5, -2.0],
            z: -17,
            scale: [2.0, 0.5],
            rotation_degrees: 45.0,
            alpha: 0.75,
            tint: [0.25, 0.5, 1.0],
            grayscale: 0.125,
            glow: Some(GlowEffect {
                color: [1.0, 0.5, 0.0, 0.5],
                radius_px: 1.5,
                pulse_millis: 900,
            }),
            double_draw: false,
            pickable: false,
            level: -3,
            surface: 0xfffe,
            overhead: true,
            underfoot: true,
            emissive: true,
            shadow: Some(Shadow {
                height: 48.0,
                radius: 0.5,
                strength: 0.75,
            }),
            contact: Some(ContactShadow {
                radius: 0.25,
                strength: 0.5,
            }),
            water: Some(Water {
                size: 2.0,
                speed: 0.5,
                flow: [0.25, -1.0],
                ripple: 0.75,
                glint: 1.0,
            }),
            show_through: 0.375,
            hidden_line: Some(HiddenLine {
                color: [1.0, 0.75, 0.5, 0.25],
                inner: [0.125, 0.25, 0.375, 0.5],
                width: 1.5,
                light: 0.625,
            }),
            hides: false,
            faces: Vec::new(),
            picture: None,
            cliff: Some(CliffArt {
                texture,
                rect: None,
            }),
        }
    }

    fn face(texture: TextureRef) -> ObjectFace {
        ObjectFace {
            texture,
            rect: Some(TextureRect {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            }),
            corners: [
                [0.0, 1.0, 0.0],
                [1.0, 1.5, 2.0],
                [-3.0, 4.0, 48.0],
                [5.0, 6.0, -7.0],
            ],
            uvs: [[0.0, 0.25], [0.5, 0.75], [1.0, 0.125], [0.375, 0.625]],
            normals: [
                [0.0, 1.0, 0.0],
                [1.0, 0.0, 0.5],
                [0.0, 0.0, 1.0],
                [-1.0, 2.0, 3.0],
            ],
            shade: [0.25, 0.5, 1.0, 2.0],
            alpha: 0.75,
            light_tile: [-128, 127],
            wall_top: Some(WallTop::East),
        }
    }

    fn decode(bytes: &[u8], textures: &WebTextures) -> Result<Vec<WorldObject>, String> {
        decode_objects(bytes, textures, SceneLimits::default()).map_err(|error| error.message())
    }

    #[test]
    fn walls_may_say_which_bodies_are_round() {
        let of = |bytes: &[u8]| decode_walls([3.0, -4.0], 2, 1, bytes);
        let plain = of(&[255, 1, 2, 3, 4, 5, 6, 0, 0, 0, 0, 7]).unwrap();
        let round = of(&[255, 1, 2, 3, 4, 5, 8, 6, 0, 0, 0, 0, 7, 0]).unwrap();
        assert_eq!(plain.tiles[0].sides, [1, 2, 3, 4]);
        assert_eq!(plain.tiles[1].floor, 7);
        assert!(plain.tiles.iter().all(|wall| wall.round == 0));
        assert_eq!(
            round.tiles[0],
            Wall {
                round: 8,
                ..plain.tiles[0]
            }
        );
        assert_eq!(round.tiles[1], plain.tiles[1]);
        assert!(of(&[0; 13]).is_err());
        assert!(decode_walls([0.0; 2], 0, 0, &[]).is_ok());
    }

    #[test]
    fn records_round_trip_every_object_field() {
        let (textures, texture) = store();
        let plain = WorldObject {
            double_draw: true,
            ..WorldObject::new(SemanticId(10), [3, -4], 1, Anchor::Ground, texture)
        };
        let faced = WorldObject {
            faces: vec![
                face(texture),
                ObjectFace {
                    rect: None,
                    wall_top: None,
                    ..face(texture)
                },
                ObjectFace {
                    wall_top: Some(WallTop::South),
                    ..face(texture)
                },
            ],
            ..WorldObject::new(SemanticId(11), [0, 0], 1, Anchor::Standing, texture)
        };
        let pictured = WorldObject {
            cliff: Some(CliffArt {
                texture,
                rect: None,
            }),
            ..WorldObject::pictured(SemanticId(12), [-7, 5], 0, u16::MAX)
        };
        let objects = vec![object(texture), faced, pictured, plain];
        let bytes: Vec<u8> = objects.iter().flat_map(encode_object).collect();
        assert_eq!(
            bytes.len(),
            4 * OBJECT_HEAD_BYTES
                + 7 * OBJECT_FRAME_BYTES
                + 3 * OBJECT_PIVOT_BYTES
                + 3 * OBJECT_FACE_BYTES
        );
        assert_eq!(decode(&bytes, &textures), Ok(objects));
        assert_eq!(decode(&[], &textures), Ok(vec![]));
    }

    #[test]
    fn a_sky_is_read_light_by_light() {
        let sun = [
            1.0, 2.0, 3.0, 1.0, 4.0, 5.0, 6.0, 0.5, 0.7, 0.8, 0.9, 0.1, //
        ];
        let moon = [
            1.0, 2.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.1, 0.1, 0.2, 0.0, //
        ];
        let sky = decode_sky([0.1, 0.2, 0.3], 48.0, &[sun, moon].concat()).unwrap();
        assert_eq!((sky.open, sky.wall_height), ([0.1, 0.2, 0.3], 48.0));
        let [Some(sun), Some(moon), None, None] = sky.lights else {
            panic!("{sky:?}");
        };
        assert_eq!(
            (sun.toward, sun.next),
            ([1.0, 2.0, 3.0], Some([4.0, 5.0, 6.0]))
        );
        assert_eq!(
            (sun.blend, sun.color, sun.softness),
            (0.5, [0.7, 0.8, 0.9], 0.1)
        );
        assert_eq!((moon.next, moon.color), (None, [0.1, 0.1, 0.2]));
        assert!(decode_sky([0.0; 3], 0.0, &[0.0; SKY_LIGHT_NUMBERS + 1]).is_err());
        assert!(decode_sky([0.0; 3], 0.0, &[0.0; SKY_LIGHT_NUMBERS * 5]).is_err());
    }

    #[test]
    fn malformed_faces_are_refused() {
        let (textures, texture) = store();
        let record = encode_object(&WorldObject {
            faces: vec![face(texture)],
            ..WorldObject::new(SemanticId(1), [0, 0], 1, Anchor::Standing, texture)
        });
        let start = OBJECT_HEAD_BYTES + OBJECT_FRAME_BYTES;
        let refused = |at: usize, value: u32| {
            let mut bytes = record.clone();
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            decode(&bytes, &textures).unwrap_err()
        };
        assert!(decode(&record, &textures).is_ok());
        assert!(refused(160, 2).contains("ends inside a face"));
        let many = u32::try_from(MAXIMUM_OBJECT_FACES).unwrap() + 1;
        assert!(refused(160, many).contains("too many faces"));
        // The mark of a wall's top, the byte after it, a duration, and another texture.
        assert!(refused(start + 37 * 4, 3 << 16).contains("unknown values"));
        assert!(refused(start + 37 * 4, 255 << 16).contains("unknown values"));
        assert!(refused(start + 37 * 4, 1 << 24).contains("unknown values"));
        assert!(refused(start + 46 * 4, 1).contains("unknown values"));
        assert!(refused(start + 38 * 4, 1).contains("is not uploaded"));
    }

    #[test]
    fn malformed_records_are_refused() {
        let (textures, texture) = store();
        let record = encode_object(&object(texture));
        let with_word = |index: usize, value: u32| {
            let mut bytes = record.clone();
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
            decode(&bytes, &textures).unwrap_err()
        };
        assert!(
            decode(&record[..OBJECT_HEAD_BYTES - 1], &textures)
                .unwrap_err()
                .contains("ends inside an object")
        );
        assert!(
            decode(&record[..record.len() - 1], &textures)
                .unwrap_err()
                .contains("ends inside the pivots")
        );
        let pivots = 3 * OBJECT_PIVOT_BYTES;
        assert!(
            decode(&record[..record.len() - pivots - 1], &textures)
                .unwrap_err()
                .contains("ends inside an animation")
        );
        assert!(with_word(1, 1 << 17).contains("unknown object flag"));
        assert!(with_word(1, 3 << 4).contains("unknown animation mode"));
        assert!(with_word(1, 8).contains("glow values without"));
        assert!(with_word(1, 4).contains("shadow values without"));
        assert!(with_word(1, 4 | 1 << 9).contains("contact values without"));
        assert!(with_word(1, 4 | 1 << 9 | 1 << 10).contains("water values without"));
        assert!(with_word(1, 4 | 7 << 9).contains("line values without"));
        let plain = WorldObject::new(SemanticId(1), [0, 0], 1, Anchor::Standing, texture);
        for word in 42..52 {
            let mut bytes = encode_object(&plain);
            bytes[word * 4] = 1;
            let refused = decode(&bytes, &textures).unwrap_err();
            assert!(refused.contains("line values without"), "{word}: {refused}");
        }
        assert!(with_word(52, 257).contains("unknown kind of cover"));
        // Only ground shows a picture, by a number of 16 bits, without pivots.
        let pictured = |index: usize, value: u32| {
            let ground = WorldObject::pictured(SemanticId(1), [0, 0], 1, 7);
            let mut bytes = encode_object(&ground);
            bytes[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
            decode(&bytes, &textures)
        };
        let flags = super::FLAG_PICKABLE | super::FLAG_PICTURE;
        assert_eq!(pictured(1, flags).unwrap()[0].picture, Some(7));
        assert!(
            pictured(26, 1 << 16)
                .unwrap_err()
                .contains("unknown number")
        );
        for flag in [super::FLAG_STANDING, super::FLAG_PIVOTS] {
            let refused = pictured(1, flags | flag).unwrap_err();
            assert!(refused.contains("only ground without pivots"), "{refused}");
        }
        // The count is checked before frames are read or allocated.
        assert!(with_word(26, u32::MAX).starts_with("limit-exceeded"));
        let tile = |value: f64| {
            let mut bytes = record.clone();
            bytes[24..32].copy_from_slice(&value.to_le_bytes());
            decode(&bytes, &textures)
        };
        for value in [0.5, f64::NAN, f64::INFINITY, 1.0e300] {
            assert!(tile(value).unwrap_err().contains("tile coordinates"));
        }
        assert_eq!(tile(-0.0).unwrap()[0].tile[0], 0);
        // A stale digest under a stored identity is refused.
        let mut stale = record.clone();
        stale[record.len() - pivots - 1] ^= 1;
        assert!(
            decode(&stale, &textures)
                .unwrap_err()
                .starts_with("unknown-texture")
        );
        let limits = SceneLimits {
            maximum_quads: 1,
            ..SceneLimits::default()
        };
        assert!(decode_objects(&[&record[..], &record].concat(), &textures, limits).is_err());
    }

    #[test]
    fn ground_pictures_are_read() {
        let (textures, texture) = store();
        let rect = TextureRect {
            x: 2,
            y: 0,
            width: 2,
            height: 2,
        };
        let frame = |millis| {
            let mut bytes = Vec::new();
            encode_frame(&mut bytes, AnimationFrame::part(texture, rect, millis));
            bytes
        };
        let read = |frame: &[u8]| {
            decode_ground_picture(frame, [2, 1], [0.5, 1.0, 2.0], true, &textures)
                .map_err(|error| error.message())
        };
        let picture = GroundPicture {
            texture,
            rect: Some(rect),
            tile: [2, 1],
            tint: [0.5, 1.0, 2.0],
            mirrored: true,
        };
        assert_eq!(read(&frame(0)), Ok(picture));
        assert!(read(&frame(5)).unwrap_err().contains("no duration"));
        assert!(read(&frame(0)[1..]).unwrap_err().contains("one frame"));
        let mut other = frame(0);
        other[0] ^= 1;
        assert!(read(&other).unwrap_err().starts_with("unknown-texture"));
    }

    #[test]
    fn fog_and_cutaways_are_checked() {
        let fog = decode_fog([-1.0, 2.0], 3, 1, &[0, 1, 2]).unwrap();
        assert_eq!(fog.get([-1, 2]), Visibility::Unseen);
        assert_eq!(fog.get([0, 2]), Visibility::Remembered);
        assert_eq!(fog.get([1, 2]), Visibility::Visible);
        assert_eq!(fog.get([2, 2]), Visibility::Visible);
        assert!(decode_fog([0.0, 0.0], 1, 1, &[3]).is_err());
        assert!(decode_fog([0.0, 0.0], 2, 1, &[0]).is_err());
        assert!(decode_fog([0.0, 0.5], 1, 1, &[0]).is_err());
        assert!(decode_cutaway([1.0, 2.0], -1, 0.5).is_ok());
        assert!(decode_cutaway([1.5, 2.0], 0, 0.5).is_err());
    }

    #[test]
    fn heights_keep_their_holes_and_shape() {
        let field = decode_heights([-2.0, 3.0], 3, 1, &[4, i32::MIN, -1]).unwrap();
        assert_eq!(field.get(-2, 3), Some(4));
        assert_eq!(field.get(-1, 3), None);
        assert_eq!(field.get(0, 3), Some(-1));
        assert!(decode_heights([0.0, 0.0], 2, 2, &[0; 3]).is_err());
        assert!(decode_heights([0.5, 0.0], 1, 1, &[0]).is_err());
        assert!(decode_heights([0.0, 0.0], u32::MAX, u32::MAX, &[]).is_err());
    }
}
