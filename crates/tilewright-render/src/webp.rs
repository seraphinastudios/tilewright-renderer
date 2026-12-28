// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reads WebP pictures saved without loss (RFC 9649) for the files that this tool
//! is given. The browser package has a reader of its own; the tests hold the two
//! together.

use crate::view_file::{MAXIMUM_TEXTURE_BYTES, Result, atx1};
use std::io::Cursor;

/// What comes before the picture in a file with nothing else.
const HEAD: usize = 20;

/// Whether a file says that it is a WebP.
pub fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    let bytes = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

fn length(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(number(bytes, at)?).ok()
}

/// Finds the picture without loss in a file, and refuses all others.
fn picture_of(bytes: &[u8]) -> Result<&[u8]> {
    let cut = || "the WebP is cut off".to_owned();
    let end = length(bytes, 4)
        .and_then(|length| length.checked_add(8))
        .ok_or_else(cut)?;
    let bytes = bytes.get(..end).ok_or_else(cut)?;
    let mut at = 12;
    while let (Some(name), Some(length)) = (bytes.get(at..at + 4), length(bytes, at + 4)) {
        let data = (at + 8)
            .checked_add(length)
            .and_then(|end| bytes.get(at + 8..end))
            .ok_or_else(cut)?;
        match name {
            b"VP8L" => return Ok(data),
            b"VP8 " | b"ALPH" => return Err("the WebP must be saved without loss".to_owned()),
            b"ANIM" | b"ANMF" => return Err("the WebP must not be animated".to_owned()),
            b"VP8X" if data.first().is_some_and(|flags| flags & 2 != 0) => {
                return Err("the WebP must not be animated".to_owned());
            }
            _ => at += 8 + length + length % 2,
        }
    }
    Err("the WebP has no picture".to_owned())
}

/// Decodes a WebP saved without loss into an `ATX1` texture envelope of at most
/// `maximum_bytes`. The sizes of the file and of the picture are checked before
/// the decoder sees them. How much room the decoder takes for a file's codes has no
/// limit of its own: hundreds of megabytes for one made to need them.
///
/// # Errors
/// Returns a message for malformed or oversized images, and for those with loss or
/// animation.
pub fn webp_to_atx1(bytes: &[u8], maximum_bytes: usize) -> Result<(u32, u32, Vec<u8>)> {
    if bytes.len() as u64 > MAXIMUM_TEXTURE_BYTES {
        return Err(format!(
            "a WebP holds at most {MAXIMUM_TEXTURE_BYTES} bytes"
        ));
    }
    let picture = picture_of(bytes)?;
    // A signature, then 14 bits each for width and height less one, one for whether
    // alpha is used, and three for the version.
    let head = match (picture.first(), number(picture, 1)) {
        (Some(0x2f), Some(head)) if head >> 29 == 0 => head,
        _ => return Err("the WebP is damaged".to_owned()),
    };
    let [width, height] = [head, head >> 14].map(|side| (side & 0x3fff) + 1);
    let mut output = atx1("WebP", width, height, maximum_bytes)?;
    // The decoder gets the picture alone and with the bit about alpha set. That is
    // only a hint, but the decoder drops the alpha of a picture without it.
    let length = u32::try_from(picture.len()).map_err(|_| "the WebP is too large")?;
    let mut file = Vec::with_capacity(HEAD + picture.len() + 1);
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&(length + length % 2 + 12).to_le_bytes());
    file.extend_from_slice(b"WEBPVP8L");
    file.extend_from_slice(&length.to_le_bytes());
    file.extend_from_slice(picture);
    file.resize(file.len() + picture.len() % 2, 0);
    file[HEAD + 4] |= 0x10;
    let failed = |error| format!("invalid WebP: {error}");
    let mut decoder = image_webp::WebPDecoder::new(Cursor::new(file.as_slice())).map_err(failed)?;
    let start = output.len();
    let pixels = width as usize * height as usize * 4;
    if decoder.dimensions() != (width, height) || decoder.output_buffer_size() != Some(pixels) {
        return Err("the WebP is not what its header says".to_owned());
    }
    output.resize(start + pixels, 0);
    decoder.read_image(&mut output[start..]).map_err(failed)?;
    Ok((width, height, output))
}
