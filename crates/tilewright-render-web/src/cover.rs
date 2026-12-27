// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies on a world and where it can lie, as a page packs it: a few bytes
//! for how much lies and what it looks like, and 16 bytes for each tile of land.
//! The TypeScript `World` writes them; `docs/WEB.md` documents the layout.

use crate::{
    errors::CodedError,
    world::{byte_field, malformed, tile_coordinate, too_many},
};
use tilewright_render_world::{Cover, LandField, LandPart, LandTile, TileRect};
use tilewright_scene::{COVER_AREAS, CoverAmount, CoverJoints, CoverKind, CoverLook};

/// Bytes of the amounts: the least and the most of each area.
pub const COVER_AMOUNT_BYTES: usize = COVER_AREAS * 2;
/// Bytes of the look: red, green and blue of the rim, the body, the deep parts
/// and the trodden ones.
pub const COVER_LOOK_BYTES: usize = 12;
/// Bytes of a kind: what it holds, its joints (0 none, 1 dark, 2 rows), the
/// shares of its patches, joints and grain, how soft and how trodden it is.
pub const COVER_KIND_BYTES: usize = 7;
/// Bytes of a tile of land: how open it is, the same above, its two areas, and
/// for each corner the second one's part, its place and its place above.
pub const LAND_TILE_BYTES: usize = 16;
/// The first area of a tile that the viewer knows nothing of.
pub const UNKNOWN_LAND: u8 = 255;
/// Numbers of a part's head: the level, then x, y, width and height of all the
/// level's land and of the tiles that are new.
pub const LAND_PART_NUMBERS: usize = 9;

/// How much lies, on what and how it looks, from its amounts, its look and its
/// kinds one after another.
///
/// # Errors
/// Returns `invalid-world` for a wrong number of bytes, unknown joints and shares
/// of a kind that do not add up, whatever is in view.
pub fn decode_cover(bytes: &[u8]) -> Result<Cover, CodedError> {
    let (amounts, rest) = bytes
        .split_first_chunk::<COVER_AMOUNT_BYTES>()
        .ok_or_else(|| malformed("the cover ends inside its amounts"))?;
    let (look, rest) = rest
        .split_first_chunk::<COVER_LOOK_BYTES>()
        .ok_or_else(|| malformed("the cover ends inside its look"))?;
    let (kinds, rest) = rest.as_chunks::<COVER_KIND_BYTES>();
    if !rest.is_empty() {
        return Err(malformed("the cover ends inside a kind"));
    }
    let color = |first: usize| [look[first], look[first + 1], look[first + 2]];
    let kinds = kinds.iter().map(|kind| {
        let [
            holds,
            joints,
            patch_share,
            joint_share,
            grain_share,
            soft,
            trodden,
        ] = *kind;
        let kind = CoverKind {
            holds,
            joints: match joints {
                0 => CoverJoints::None,
                1 => CoverJoints::Dark,
                2 => CoverJoints::Rows,
                _ => return Err(malformed("unknown joints of a kind of cover")),
            },
            patch_share,
            joint_share,
            grain_share,
            soft,
            trodden,
        };
        if !kind.valid() {
            return Err(malformed(
                "the shares of a kind of cover do not fit its joints or do not add up",
            ));
        }
        Ok(kind)
    });
    Ok(Cover {
        amounts: std::array::from_fn(|area| CoverAmount {
            least: amounts[area * 2],
            most: amounts[area * 2 + 1],
        }),
        kinds: kinds.collect::<Result<_, _>>()?,
        look: CoverLook {
            rim: color(0),
            body: color(3),
            deep: color(6),
            pressed: color(9),
        },
    })
}

fn land_tile(tile: [u8; LAND_TILE_BYTES]) -> Option<LandTile> {
    let four = |first: usize| std::array::from_fn(|corner| tile[first + corner]);
    (tile[2] != UNKNOWN_LAND).then(|| LandTile {
        open: tile[0],
        open_above: tile[1],
        areas: [tile[2], tile[3]],
        second: four(4),
        place: four(8),
        place_above: four(12),
    })
}

/// The land of a rectangle of tiles, row by row.
///
/// # Errors
/// Returns `invalid-world` for an area that does not exist, or an origin or a
/// number of bytes that does not fit, and `limit-exceeded` for too many tiles.
pub fn decode_land(
    origin: [f64; 2],
    width: u32,
    height: u32,
    bytes: &[u8],
) -> Result<LandField, CodedError> {
    let (origin, tiles) = byte_field(origin, width, height, bytes)?;
    let area = TileRect {
        origin,
        width,
        height,
    };
    let tiles: Vec<_> = tiles.map(land_tile).collect();
    LandField::new(area, &tiles).map_err(|_| malformed("a tile of land names an unknown area"))
}

/// Parts of land from their heads and, one after another, their tiles.
///
/// # Errors
/// As [`decode_land`], and `invalid-world` for a head that is not whole.
pub fn decode_land_parts(heads: &[f64], mut bytes: &[u8]) -> Result<Vec<LandPart>, CodedError> {
    let (heads, rest) = heads.as_chunks::<LAND_PART_NUMBERS>();
    if !rest.is_empty() {
        return Err(malformed("the parts of land end inside a head"));
    }
    let side = |value: f64| {
        let side = tile_coordinate(value).and_then(|side| u32::try_from(side).ok());
        side.ok_or_else(|| malformed("the sides of a part of land must be whole"))
    };
    let mut parts = Vec::with_capacity(heads.len());
    for head in heads {
        let [
            level,
            x,
            y,
            width,
            height,
            part_x,
            part_y,
            part_width,
            part_height,
        ] = *head;
        let level = tile_coordinate(level).and_then(|level| i16::try_from(level).ok());
        let [Some(x), Some(y)] = [x, y].map(tile_coordinate) else {
            return Err(malformed("the land's origin must be whole and in range"));
        };
        let area = TileRect {
            origin: [x, y],
            width: side(width)?,
            height: side(height)?,
        };
        let [width, height] = [side(part_width)?, side(part_height)?];
        let count = usize::try_from(u64::from(width) * u64::from(height))
            .ok()
            .and_then(|tiles| tiles.checked_mul(LAND_TILE_BYTES))
            .ok_or_else(|| too_many("a part of land has too many tiles"))?;
        let (own, rest) = bytes
            .split_at_checked(count)
            .ok_or_else(|| malformed("the parts of land end inside a tile"))?;
        bytes = rest;
        parts.push(LandPart {
            level: level.ok_or_else(|| malformed("unknown level of a part of land"))?,
            area,
            tiles: decode_land([part_x, part_y], width, height, own)?,
        });
    }
    if !bytes.is_empty() {
        return Err(malformed("the parts of land have too many tiles"));
    }
    Ok(parts)
}

#[cfg(test)]
mod tests {
    use super::{UNKNOWN_LAND, decode_cover, decode_land, decode_land_parts};
    use tilewright_render_world::{LandTile, TileRect};
    use tilewright_scene::{CoverAmount, CoverJoints};

    fn numbers(from: u8, count: u8) -> Vec<u8> {
        (from..from + count).collect()
    }

    #[test]
    fn cover_is_read_part_by_part() {
        let mut bytes = numbers(1, 28);
        bytes.extend([200, 1, 40, 122, 16, 24, 9, 255, 2, 24, 126, 28, 0, 0]);
        let cover = decode_cover(&bytes).unwrap();
        assert_eq!(cover.amounts[0], CoverAmount { least: 1, most: 2 });
        let last = CoverAmount {
            least: 15,
            most: 16,
        };
        assert_eq!(cover.amounts[7], last);
        let look = cover.look;
        assert_eq!((look.rim, look.body), ([17, 18, 19], [20, 21, 22]));
        assert_eq!((look.deep, look.pressed), ([23, 24, 25], [26, 27, 28]));
        let [stone, roof] = cover.kinds[..] else {
            panic!("{cover:?}");
        };
        assert_eq!((stone.holds, stone.joints), (200, CoverJoints::Dark));
        let shares = [stone.patch_share, stone.joint_share, stone.grain_share];
        assert_eq!((shares, stone.soft, stone.trodden), ([40, 122, 16], 24, 9));
        assert_eq!(roof.joints, CoverJoints::Rows);
        assert_eq!(decode_cover(&bytes[..28]).unwrap().kinds, []);
        for cut in [0, 15, 27, 34, 41] {
            assert!(decode_cover(&bytes[..cut]).is_err(), "{cut}");
        }
        // Joints there are none of, a share too much, and one of joints without any.
        for (at, wrong) in [(29, 3), (30, 41), (29, 0)] {
            let mut bytes = bytes.clone();
            bytes[at] = wrong;
            assert_eq!(decode_cover(&bytes).unwrap_err().code, "invalid-world");
        }
    }

    #[test]
    fn land_is_read_tile_by_tile() {
        let mut bytes = numbers(0, 16);
        bytes[2..4].copy_from_slice(&[7, 5]);
        bytes.extend([UNKNOWN_LAND; 16]);
        let land = decode_land([-3.0, 4.0], 2, 1, &bytes).unwrap();
        let known = LandTile {
            open: 0,
            open_above: 1,
            areas: [7, 5],
            second: [4, 5, 6, 7],
            place: [8, 9, 10, 11],
            place_above: [12, 13, 14, 15],
        };
        assert_eq!((land.get([-3, 4]), land.get([-2, 4])), (Some(known), None));
        assert!(decode_land([-3.0, 4.0], 2, 1, &bytes[1..]).is_err());
        assert!(decode_land([0.5, 4.0], 2, 1, &bytes).is_err());
        for at in [2, 3] {
            let mut wrong = bytes.clone();
            wrong[at] = 8;
            assert!(decode_land([0.0; 2], 2, 1, &wrong).is_err());
        }
    }

    #[test]
    fn parts_share_one_buffer() {
        let first = [-1.0, 0.0, 1.0, 8.0, 6.0, 2.0, 3.0, 2.0, 1.0];
        let second = [2.0, 0.0, 0.0, 4.0, 4.0, 1.0, 1.0, 1.0, 1.0];
        let empty = [0.0, 5.0, 5.0, 4.0, 4.0, 5.0, 5.0, 0.0, 0.0];
        let heads = [first, empty, second].concat();
        let mut bytes = vec![0; 48];
        for tile in 0..3 {
            bytes[tile * 16] = 10 + u8::try_from(tile).unwrap();
        }
        let parts = decode_land_parts(&heads, &bytes).unwrap();
        assert_eq!(
            parts.iter().map(|part| part.level).collect::<Vec<_>>(),
            [-1, 0, 2]
        );
        let area = TileRect {
            origin: [0, 1],
            width: 8,
            height: 6,
        };
        assert_eq!(parts[0].area, area);
        let open = |part: usize, tile| parts[part].tiles.get(tile).unwrap().open;
        assert_eq!(
            [open(0, [2, 3]), open(0, [3, 3]), open(2, [1, 1])],
            [10, 11, 12]
        );
        assert_eq!(decode_land_parts(&[], &[]), Ok(vec![]));
        for wrong in [&bytes[1..], &[&bytes[..], &[0]].concat()] {
            assert!(decode_land_parts(&heads, wrong).is_err());
        }
        assert!(decode_land_parts(&heads[1..], &bytes).is_err());
        for (at, value) in [(0, 40_000.0), (1, 0.5), (3, -1.0), (7, 1.5), (8, 1.0e12)] {
            let mut wrong = heads.clone();
            wrong[at] = value;
            assert!(decode_land_parts(&wrong, &bytes).is_err(), "{at}");
        }
    }
}
