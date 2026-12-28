// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Reads the files that the browser package's tests keep, made by code in
//! `packages/tilewright-render/test/webp-files.mjs`, with the other reader.

use crate::{
    view_file::{hex, image_to_atx1},
    webp::webp_to_atx1,
};
use serde_json::Value;
use sha2::{Digest, Sha256};

const KEPT: &str = include_str!("../../../packages/tilewright-render/test/webp-files.json");

struct Kept {
    name: String,
    size: Option<(u32, u32)>,
    /// The SHA-256 of the pixels in the browser package, or an error.
    result: String,
    file: Vec<u8>,
}

fn kept(kind: &str) -> Vec<Kept> {
    let all: Value = serde_json::from_str(KEPT).unwrap();
    let side = |file: &Value, name| Some(u32::try_from(file[name].as_u64()?).unwrap());
    let files = all[kind].as_array().unwrap().iter().map(|file| Kept {
        name: file["name"].as_str().unwrap().to_owned(),
        size: side(file, "width").zip(side(file, "height")),
        result: file["result"].as_str().unwrap().to_owned(),
        file: (file["file"].as_str().unwrap().as_bytes().chunks(2))
            .map(|digits| u8::from_str_radix(str::from_utf8(digits).unwrap(), 16).unwrap())
            .collect(),
    });
    files.collect()
}

#[test]
fn both_readers_give_the_same_texels() {
    let files = kept("good");
    assert!(files.len() > 20);
    for Kept {
        name,
        size,
        result,
        file,
    } in files
    {
        let (width, height, atx1) = image_to_atx1(&file, usize::MAX).unwrap();
        assert_eq!(Some((width, height)), size, "{name}");
        assert_eq!(hex(&Sha256::digest(&atx1[12..])), result, "{name}");
        assert_eq!(atx1[..4], *b"ATX1", "{name}");
        assert_eq!(
            atx1[4..12],
            [width.to_le_bytes(), height.to_le_bytes()].concat()
        );
    }
}

#[test]
fn a_bad_file_gives_an_error_or_a_picture() {
    for Kept {
        name, result, file, ..
    } in kept("bad")
    {
        let read = image_to_atx1(&file, 16 * 1024 * 1024);
        // Damage that both can read past gives both the same picture.
        if let (Ok((_, _, atx1)), 64) = (&read, result.len()) {
            assert_eq!(hex(&Sha256::digest(&atx1[12..])), result, "{name}");
        }
        // What is wrong with the file itself, and not with its codes, both refuse.
        if [
            "too ",
            "a picture with",
            "alpha beside",
            "an animation",
            "another ",
        ]
        .iter()
        .any(|start| name.starts_with(start))
        {
            assert!(read.is_err(), "{name}");
        }
    }
}

#[test]
fn errors_say_what_is_wrong() {
    let bad = kept("bad");
    for (name, error) in [
        ("a picture with loss", "without loss"),
        ("an animation", "animated"),
        ("an animation beside a picture", "animated"),
        ("too wide", "WebP dimensions out of range"),
        ("too large", "over the 16777216-byte limit"),
        ("a part longer than the file", "cut off"),
        ("no picture", "has no picture"),
    ] {
        let file = &bad.iter().find(|file| file.name == name).unwrap().file;
        let read = image_to_atx1(file, 16 * 1024 * 1024).unwrap_err();
        assert!(read.contains(error), "{name}: {read}");
    }
    let mut long = b"RIFF\0\0\0\0WEBP".to_vec();
    long.resize(16 * 1024 * 1024 + 1, 0);
    assert!(
        webp_to_atx1(&long, usize::MAX)
            .unwrap_err()
            .contains("at most")
    );
}
