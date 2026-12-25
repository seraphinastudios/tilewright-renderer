// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Textures put together from stored ones: figures from layers, with dyes.
//! `docs/WEB.md` documents the packed figure.

use crate::{
    errors::CodedError,
    textures::{StoredTexels, WebTextures},
    world::{OBJECT_FRAME_BYTES, Words, decode_frame},
};
use tilewright_render_resources::{
    DYE_AREAS, Dye, DyeMaterial, Figure, FigureError, FigureLayer, FigurePart,
    MAXIMUM_FIGURE_LAYERS, Outline, Texels, compose_figure,
};
use tilewright_scene::{Digest256, ResourceId};

/// Bytes before the first layer.
pub const FIGURE_HEAD_BYTES: usize = 5 * 4;
/// Bytes of a layer before its parts.
pub const FIGURE_LAYER_BYTES: usize = OBJECT_FRAME_BYTES * 2 + (3 + DYE_AREAS) * 4;
/// Bytes of a layer's part in one frame.
pub const FIGURE_PART_BYTES: usize = 6 * 4;

struct Layer {
    color: StoredTexels,
    guide: Option<StoredTexels>,
    lift: i16,
    dyes: [Option<Dye>; DYE_AREAS],
    parts: Vec<Option<FigurePart>>,
}

/// Puts a packed figure together and stores it as texture `id` at `revision`,
/// as [`WebTextures::insert`] does.
///
/// # Errors
/// Returns `invalid-figure` for a malformed or invalid figure,
/// `unknown-texture` for a sheet that is not stored, `limit-exceeded`, or
/// `invalid-texture` as an upload does.
pub fn compose_texture(
    textures: &WebTextures,
    id: ResourceId,
    revision: u64,
    figure: &[u8],
) -> Result<Digest256, CodedError> {
    let (head, layers) = split(figure, FIGURE_HEAD_BYTES)?;
    let head = Words(head);
    let [width, height, frames, count, outline] = [0, 1, 2, 3, 4].map(|index| head.word(index));
    let side = u64::from(textures.maximum_dimension());
    if u64::from(width) * u64::from(frames) > side || u64::from(height) > side {
        return Err(FigureError::TooLarge.into());
    }
    if count as usize > MAXIMUM_FIGURE_LAYERS {
        return Err(FigureError::TooManyLayers.into());
    }
    let mut rest = layers;
    let mut layers = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let (layer, after) = split(rest, FIGURE_LAYER_BYTES)?;
        let (parts, after) = split(after, frames as usize * FIGURE_PART_BYTES)?;
        layers.push(decode_layer(layer, parts, textures)?);
        rest = after;
    }
    if !rest.is_empty() {
        return Err(malformed("the figure holds more than its layers"));
    }
    let layers: Vec<_> = layers
        .iter()
        .map(|layer| FigureLayer {
            color: &layer.color,
            guide: layer.guide.as_ref().map(|guide| guide as &dyn Texels),
            lift: layer.lift,
            dyes: layer.dyes,
            parts: &layer.parts,
        })
        .collect();
    let composed = compose_figure(&Figure {
        frame: [width, height],
        frames,
        layers: &layers,
        outline: decode_outline(outline)?,
    })?;
    Ok(textures.insert(
        id,
        revision,
        composed.width(),
        composed.height(),
        composed.pixels(),
    )?)
}

fn malformed(detail: &str) -> CodedError {
    CodedError::new("invalid-figure", detail)
}

fn split(bytes: &[u8], at: usize) -> Result<(&[u8], &[u8]), CodedError> {
    bytes
        .split_at_checked(at)
        .ok_or_else(|| malformed("the figure ends early"))
}

/// 0 for none, `0x01RRGGBB` for one colour or `0x020000SS` for a shade of 1 to 255.
fn decode_outline(word: u32) -> Result<Option<Outline>, CodedError> {
    match word.to_be_bytes() {
        [0, 0, 0, 0] => Ok(None),
        [1, red, green, blue] => Ok(Some(Outline::Color([red, green, blue, 255]))),
        [2, 0, 0, share @ 1..=255] => Ok(Some(Outline::Shade(share))),
        _ => Err(malformed("the outline holds unknown values")),
    }
}

/// 0 for none, else `0xMMRRGGBB` with material 1 cloth, 2 leather or 3 metal.
/// The level is 0 exactly where there is no dye.
fn dye(word: u32, level: u8) -> Result<Option<Dye>, CodedError> {
    let [material, color @ ..] = word.to_be_bytes();
    let material = match material {
        0 if word == 0 && level == 0 => return Ok(None),
        _ if level == 0 => return Err(malformed("a dye has no level")),
        1 => DyeMaterial::Cloth,
        2 => DyeMaterial::Leather,
        3 => DyeMaterial::Metal,
        _ => return Err(malformed("a dye holds unknown values")),
    };
    Ok(Some(Dye {
        color,
        material,
        level,
    }))
}

fn decode_layer(layer: &[u8], parts: &[u8], textures: &WebTextures) -> Result<Layer, CodedError> {
    let sheet = |frame: &[u8]| {
        let frame = decode_frame(&Words(frame), textures)?;
        if frame.rect.is_some() || frame.millis != 0 {
            return Err(malformed("a sheet holds unknown values"));
        }
        let texture = frame.texture;
        textures
            .texels(texture.id, texture.revision, texture.digest)
            .map_err(|error| CodedError::from(&error))
    };
    let (color, rest) = split(layer, OBJECT_FRAME_BYTES)?;
    let (guide, rest) = split(rest, OBJECT_FRAME_BYTES)?;
    let words = Words(rest);
    let guide = match words.word(0) {
        0 => None,
        1 => Some(sheet(guide)?),
        _ => return Err(malformed("a layer holds unknown values")),
    };
    let mut dyes = [None; DYE_AREAS];
    let levels = words.word(2 + DYE_AREAS).to_le_bytes();
    for (area, (slot, level)) in dyes.iter_mut().zip(levels).enumerate() {
        *slot = dye(words.word(2 + area), level)?;
    }
    Ok(Layer {
        color: sheet(color)?,
        guide,
        lift: i16::try_from(words.word(1).cast_signed())
            .map_err(|_| malformed("a layer's lift is out of range"))?,
        dyes,
        parts: parts
            .chunks_exact(FIGURE_PART_BYTES)
            .map(|part| {
                let words = Words(part);
                let pair = |at| [words.word(at), words.word(at + 1)];
                let part = FigurePart {
                    source: pair(0),
                    size: pair(2),
                    at: pair(4),
                };
                // A part of no size shows nothing.
                (part.size != [0; 2]).then_some(part)
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::compose_texture;
    use crate::textures::WebTextures;
    use tilewright_scene::{Digest256, ResourceId};

    const GREY: [u8; 8] = [128, 128, 128, 255, 9, 8, 7, 255];
    const GUIDE: [u8; 8] = [1, 128, 0, 255, 0, 128, 0, 255];

    fn store() -> (WebTextures, [Digest256; 2]) {
        let textures = WebTextures::default().with_maximum_dimension(4);
        let digests = [(1, GREY), (2, GUIDE)]
            .map(|(id, rgba)| textures.insert(ResourceId(id), 1, 2, 1, &rgba).unwrap());
        (textures, digests)
    }

    fn sheet(id: u32, digest: Digest256) -> Vec<u32> {
        let mut words = vec![id, 0, 1, 0, 0, 0, 0, 0, 0];
        words.extend(
            digest
                .0
                .chunks_exact(4)
                .map(|word| u32::from_le_bytes(word.try_into().unwrap())),
        );
        words
    }

    /// One layer of the two sheets in one 2 × 1 frame, dyed red.
    fn figure([color, guide]: [Digest256; 2]) -> Vec<u32> {
        let mut words = vec![2, 1, 1, 1, 0];
        words.extend(sheet(1, color));
        words.extend(sheet(2, guide));
        words.extend([1, 0, 0x01c8_1020, 0, 0, 0, 128]);
        words.extend([0, 0, 2, 1, 0, 0]);
        words
    }

    fn compose(textures: &WebTextures, id: u64, words: &[u32]) -> Result<Digest256, &'static str> {
        let bytes: Vec<_> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        compose_texture(textures, ResourceId(id), 1, &bytes).map_err(|error| error.code)
    }

    #[test]
    fn a_dyed_layer_is_stored_like_an_upload() {
        let (textures, digests) = store();
        let digest = compose(&textures, 3, &figure(digests)).unwrap();
        let uploaded = textures
            .insert(ResourceId(4), 1, 2, 1, &[200, 16, 32, 255, 9, 8, 7, 255])
            .unwrap();
        assert_eq!(digest, uploaded);
        // Composing the same again is accepted, something else is not.
        let mut words = figure(digests);
        assert_eq!(compose(&textures, 3, &words), Ok(digest));
        words[41] = 0;
        words[45] = 0;
        assert_eq!(compose(&textures, 3, &words), Err("invalid-texture"));
        // At level 64 the same grey is twice as light, so the dye turns white.
        words = figure(digests);
        words[45] = 64;
        let light = compose(&textures, 5, &words).unwrap();
        words[45] = 1;
        assert_eq!(compose(&textures, 5, &words), Ok(light));
    }

    #[test]
    fn malformed_figures_are_refused() {
        let (textures, digests) = store();
        let good = figure(digests);
        let words = good.len();
        for (index, value, code) in [
            (0, 5, "limit-exceeded"),
            (0, 0, "invalid-figure"),
            (0, 1, "invalid-figure"),
            (2, u32::MAX, "limit-exceeded"),
            (2, 2, "invalid-figure"),
            (3, 0, "invalid-figure"),
            (3, 2, "invalid-figure"),
            (3, 33, "limit-exceeded"),
            (4, 0x0200_0000, "invalid-figure"),
            (4, 0x0200_0101, "invalid-figure"),
            (4, 0x0300_0001, "invalid-figure"),
            (4, 0x0000_0001, "invalid-figure"),
            (5, 9, "unknown-texture"),
            (9, 1, "invalid-figure"),
            (13, 1, "invalid-figure"),
            (14, 0, "unknown-texture"),
            (22, 9, "unknown-texture"),
            (39, 2, "invalid-figure"),
            (40, 256, "invalid-figure"),
            (40, 70_000, "invalid-figure"),
            (41, 0x0400_0000, "invalid-figure"),
            (41, 1, "invalid-figure"),
            (45, 0, "invalid-figure"),
            (45, 128 << 8 | 128, "invalid-figure"),
            (46, 1, "invalid-figure"),
        ] {
            let mut bad = good.clone();
            bad[index] = value;
            assert_eq!(compose(&textures, 3, &bad), Err(code), "{index} {value}");
        }
        assert_eq!(
            compose(&textures, 3, &good[..words - 1]),
            Err("invalid-figure")
        );
        assert_eq!(compose(&textures, 3, &good[..4]), Err("invalid-figure"));
        assert_eq!(compose(&textures, 0, &good), Err("invalid-texture"));
        // A colour sheet read as a guide marks areas that do not exist.
        let mut swapped = good.clone();
        let color = good[5..22].to_vec();
        swapped[22..39].copy_from_slice(&color);
        assert_eq!(compose(&textures, 3, &swapped), Err("invalid-figure"));
        assert!(compose(&textures, 3, &good).is_ok());
    }
}
