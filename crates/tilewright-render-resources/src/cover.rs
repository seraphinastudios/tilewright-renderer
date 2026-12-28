// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies on surfaces: the one rule that says which points it covers.
//!
//! Everything but the place on the tile is worked out in whole numbers, so that
//! every renderer decides the same.

use crate::{LIGHT_NUDGE, Texels, finished, nearest_texel};
use std::sync::OnceLock;
use tilewright_scene::{
    COVER_CELL_STEPS, CoverKind, CoverLook, CoverWay, Quad, QuadLight, SceneCover, TextureRect,
};

/// Texels along a side of the pattern of [`cover_pattern`].
pub const COVER_PATTERN_SIDE: u32 = 256;

/// Steps across a tile between which the numbers of its corners blend.
pub const COVER_TILE_STEPS: u32 = 64;

/// How far to either side [`cover_rows`] looks along a row, in texels.
pub const COVER_ROW_REACH: usize = 8;

/// The direction in which a level surface looks, for [`covered`].
pub const COVER_LEVEL: u8 = 255;

const SIDE: usize = COVER_PATTERN_SIDE as usize;

/// The pattern that says where cover lies first, row by row: for each texel the
/// patches and the grain. It repeats without a seam. Each of them has every value
/// from 0 to 255 equally often, so how much of a large surface is covered depends
/// on the amount and the kind, not on the place.
#[must_use]
pub fn cover_pattern() -> &'static [[u8; 2]] {
    static PATTERN: OnceLock<Vec<[u8; 2]>> = OnceLock::new();
    PATTERN.get_or_init(|| {
        let patches = ranked(&patches());
        let grain = ranked(&grain());
        patches
            .into_iter()
            .zip(grain)
            .map(<[u8; 2]>::from)
            .collect()
    })
}

/// A number that looks like chance, from the place and the layer of a noise.
fn mixed(x: usize, y: usize, layer: u32) -> u32 {
    #[allow(clippy::cast_possible_truncation)] // Both are below 256.
    let mut value = (y as u32) << 8 | x as u32 | layer << 16;
    for factor in [0x2c1b_3c6d, 0x297a_2d39] {
        value = value.wrapping_add(0x9e37_79b9);
        value ^= value >> 16;
        value = value.wrapping_mul(factor);
        value ^= value >> 15;
    }
    value
}

/// Soft patches: two smooth noises over each other, 16 and 8 texels wide.
fn patches() -> Vec<u32> {
    let noise = |x: usize, y: usize, size: usize, layer: u32| {
        let count = SIDE / size;
        // 0 to 256 along a smooth curve.
        let along = |at: usize| {
            let part = (at % size) * 256 / size;
            part * part * (768 - 2 * part) / 65_536
        };
        let corner = |across: usize, down: usize| {
            let [x, y] = [x / size + across, y / size + down].map(|at| at % count);
            (mixed(x, y, layer) >> 16) as usize
        };
        let (right, below) = (along(x), along(y));
        let row = |down| corner(0, down) * (256 - right) + corner(1, down) * right;
        (row(0) * (256 - below) + row(1) * below) >> 16
    };
    let mut values = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let value = noise(x, y, 16, 1) * 2 + noise(x, y, 8, 2);
            values.push(u32::try_from(value).unwrap_or(u32::MAX));
        }
    }
    values
}

/// A fine grain whose neighbours differ, so that few of them are covered
/// together while little lies.
fn grain() -> Vec<u32> {
    let mut values = Vec::with_capacity(SIDE * SIDE);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let around: u32 = [SIDE - 1, 0, 1]
                .into_iter()
                .flat_map(|down| [SIDE - 1, 0, 1].map(|across| [across, down]))
                .map(|[across, down]| mixed((x + across) % SIDE, (y + down) % SIDE, 3) >> 16)
                .sum();
            // 9 times itself less the sum, above 0, in steps of 8.
            values.push(((mixed(x, y, 3) >> 16) * 9 + (1 << 19) - around) / 8);
        }
    }
    values
}

/// Values of the noises stay below this.
const NOISE_END: usize = 1 << 18;

/// The rank of each value among all of them, as 256 steps of equal size. Of two
/// equal values the first is the lower one. It counts instead of sorting, which
/// takes far less code.
#[allow(clippy::cast_possible_truncation)] // A rank below 256.
fn ranked(values: &[u32]) -> Vec<u8> {
    let mut lower = vec![0_u32; NOISE_END + 1];
    for value in values {
        lower[*value as usize + 1] += 1;
    }
    let mut sum = 0;
    for count in &mut lower {
        sum += *count;
        *count = sum;
    }
    let ranked = values.iter().map(|value| {
        let rank = &mut lower[*value as usize];
        *rank += 1;
        ((*rank as usize - 1) * 256 / values.len()) as u8
    });
    ranked.collect()
}

/// How bright a texel is, from 0 to 255.
fn brightness([red, green, blue, _]: [u8; 4]) -> u8 {
    let [red, green, blue] = [red, green, blue].map(u32::from);
    // The factors add up to 256.
    u8::try_from((red * 77 + green * 150 + blue * 29) >> 8).unwrap_or(u8::MAX)
}

/// For each texel of a frame, row by row, how late cover fills it if its kind has
/// [`tilewright_scene::CoverJoints::Rows`]: 0 in the darkest rows, 255 on the
/// brightest.
///
/// The middle brightness of the 17 texels around it in its row takes away lines
/// that cross the rows. The share of the frame's texels that are darker takes the
/// place of that brightness, so that dark and pale art are covered alike. Texels
/// with an alpha below 128 do not count and are 255.
///
/// Rows must run along the frame's width. The frame must lie in the image, and what
/// else the image holds makes no difference.
#[must_use]
pub fn cover_rows(image: &impl Texels, frame: TextureRect) -> Vec<u8> {
    let [left, top, width, height] =
        [frame.x, frame.y, frame.width, frame.height].map(|side| side as usize);
    let rows = image.pixels().chunks_exact(image.width() as usize * 4);
    let mut middles = Vec::new();
    // The brightness of the texels around one, from the darkest.
    let mut near: Vec<u8> = Vec::with_capacity(2 * COVER_ROW_REACH + 2);
    for row in rows.skip(top).take(height) {
        let texels = row.chunks_exact(4).skip(left).take(width);
        let row: Vec<Option<u8>> = texels
            .map(|texel| {
                let texel = [texel[0], texel[1], texel[2], texel[3]];
                (texel[3] >= 128).then(|| brightness(texel))
            })
            .collect();
        near.clear();
        let mut ahead = row.iter();
        // Inserted one by one, as a general sort takes much more code.
        let mut take_in = |near: &mut Vec<u8>| {
            if let Some(Some(value)) = ahead.next() {
                near.insert(near.partition_point(|other| other < value), *value);
            }
        };
        for _ in 0..COVER_ROW_REACH {
            take_in(&mut near);
        }
        for (x, own) in row.iter().enumerate() {
            take_in(&mut near);
            if let Some(gone) = x.checked_sub(COVER_ROW_REACH + 1)
                && let Some(value) = row[gone]
            {
                near.remove(near.partition_point(|other| *other < value));
            }
            middles.push(own.map(|_| near[(near.len() - 1) / 2]));
        }
    }
    let mut counts = [0_u64; 256];
    for value in middles.iter().flatten() {
        counts[usize::from(*value)] += 1;
    }
    let all: u64 = counts.iter().sum();
    let mut darker = 0;
    let ranks = counts.map(|count| {
        // The middle of all texels that are as bright.
        let rank = (darker * 2 + count) * 255 / (all * 2).max(1);
        darker += count;
        u8::try_from(rank).unwrap_or(u8::MAX)
    });
    middles
        .into_iter()
        .map(|value| value.map_or(u8::MAX, |value| ranks[usize::from(value)]))
        .collect()
}

/// How much lies at a point of a quad, from 0 to 255: what its place takes of the
/// amounts of its two areas, times how open it is. `at` is the blend of
/// [`QuadLight::at`]. 0 for a quad on which nothing can lie.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn cover_here(cover: &SceneCover, light: &QuadLight, at: [f32; 3]) -> u8 {
    if light.cover.kind().is_none() {
        return 0;
    }
    let steps = COVER_TILE_STEPS as f32;
    let back = light.cover.back();
    // Its own tile, and the place on it.
    let [(column, right), (row, below)] = [0, 1].map(|axis| {
        let [first, end] = [light.tiles[axis], light.tiles[axis + 2]]
            .map(|tile| f32::from(tile.saturating_sub(back[axis])));
        let point = at[axis] + LIGHT_NUDGE;
        let tile = point.floor().min(end - 1.0).max(first);
        let part = ((point - tile) * steps).floor().max(0.0).min(steps);
        (tile as u32, part as u32)
    });
    let tile = cover.land.tile(light.cover.layer().into(), [column, row]);
    let blend = |corners: [u8; 4]| {
        let [first, across, both, down] = corners.map(u32::from);
        let left = COVER_TILE_STEPS - right;
        let above = COVER_TILE_STEPS - below;
        ((first * left + across * right) * above
            + (down * left + both * right) * below
            + COVER_TILE_STEPS * COVER_TILE_STEPS / 2)
            / (COVER_TILE_STEPS * COVER_TILE_STEPS)
    };
    let [one, other] = tile
        .areas
        .map(|area| cover.amounts[usize::from(area)])
        .map(|amount| [amount.least, amount.most].map(u32::from));
    let mix = |from: u32, to: u32, part: u32| share(from * (255 - part) + to * part);
    let second = blend(tile.second);
    let [least, most] = [0, 1].map(|end| mix(one[end], other[end], second));
    let here = share(mix(least, most, blend(tile.place)) * blend(tile.open));
    u8::try_from(here).unwrap_or(u8::MAX)
}

/// A sum of parts of 255, rounded to whole steps.
const fn share(sum: u32) -> u32 {
    (sum + 127) / 255
}

/// The square of the pattern in which a pixel of the viewport lies. The same
/// point of the world has the same one wherever the viewport is.
#[must_use]
pub fn cover_cell(cover: &SceneCover, pixel: [u32; 2]) -> [i32; 2] {
    std::array::from_fn(|axis| {
        let place = i64::from(cover.corner[axis]) + i64::from(pixel[axis]);
        let cell = (place * i64::from(COVER_CELL_STEPS)).div_euclid(i64::from(cover.cell));
        i32::try_from(cell).unwrap_or_default()
    })
}

/// How late cover fills a texel if its kind has
/// [`tilewright_scene::CoverJoints::Dark`]: its brightness.
#[must_use]
pub fn cover_joint(texel: [u8; 4]) -> u8 {
    brightness(texel)
}

/// The place in [`cover_rows`] that belongs to a texture coordinate of its frame:
/// the texel that nearest sampling reads.
#[must_use]
pub fn cover_row_index(frame: TextureRect, u: f32, v: f32) -> usize {
    let [x, y] = nearest_texel(frame, u, v);
    y as usize * frame.width as usize + x as usize
}

/// The colour of a quad where something covers it, for a texel of its art. What
/// lies takes the place of the tinted texel but not of its alpha, before shade
/// and light. Where these would make a channel brighter than it is, all three get
/// less by the same factor, so that a lamp keeps its colour. Greyscale and the rest
/// apply as [`crate::light_quad_rgba8`] says.
#[must_use]
pub fn cover_quad_rgba8(
    color: [u8; 3],
    texel: [f32; 4],
    quad: &Quad,
    shade: f32,
    light: [f32; 4],
    clock_millis: u64,
) -> [u8; 4] {
    let bright = [0, 1, 2].map(|channel| shade * light[channel]);
    let most = bright[0].max(bright[1]).max(bright[2]).max(1.0);
    let [red, green, blue] =
        [0, 1, 2].map(|channel| f32::from(color[channel]) * (bright[channel] / most));
    finished(
        [red, green, blue, texel[3] * quad.color[3]],
        quad.grayscale.max(light[3]),
        quad.layer,
        clock_millis,
    )
}

/// The one rule: the colour of what covers a point of a surface, or `None` where
/// the surface shows.
///
/// - `joint` is how late the point fills as the kind's joints say: from
///   [`cover_joint`] or [`cover_rows`], and of no account without joints.
/// - `cell` is the point's square of the pattern: that of [`cover_cell`] in a
///   painted world.
/// - `up` is how much the surface looks up, from 0 for a wall to 255 for level
///   ground. From 128 on everything stays, and up to 64 nothing.
/// - `here` is how much lies there, as [`cover_here`] says.
#[must_use]
pub fn covered(
    joint: u8,
    cell: [i32; 2],
    way: CoverWay,
    up: u8,
    here: u8,
    kind: &CoverKind,
    look: &CoverLook,
) -> Option<[u8; 3]> {
    let stays = (u32::from(up).saturating_sub(64) * 4).min(255);
    let lies = share(share(u32::from(here) * u32::from(kind.holds)) * stays);
    if lies == 0 {
        return None;
    }
    let [x, y] = cell;
    let across = x >> 1;
    let down = match way {
        CoverWay::Round => y >> 1,
        CoverWay::Flat => y,
        CoverWay::Rising => y.wrapping_add(across),
        CoverWay::Falling => y.wrapping_sub(across),
    };
    let [patch, _] = pattern_at([across, down]);
    let [_, grain] = pattern_at(cell);
    let threshold = share(
        u32::from(patch) * u32::from(kind.patch_share)
            + u32::from(joint) * u32::from(kind.joint_share)
            + u32::from(grain) * u32::from(kind.grain_share),
    );
    let over = lies.checked_sub(threshold).filter(|over| *over > 0)?;
    let [rim, body, deep] = cover_tones(kind, look);
    Some(if over <= u32::from(kind.soft) {
        rim
    } else if over > COVER_DEEP {
        deep
    } else {
        body
    })
}

/// The tones of [`CoverLook::rim`], [`CoverLook::body`] and [`CoverLook::deep`] on
/// a kind of surface, as trodden as it is.
#[must_use]
pub fn cover_tones(kind: &CoverKind, look: &CoverLook) -> [[u8; 3]; 3] {
    [look.rim, look.body, look.deep].map(|tone| {
        std::array::from_fn(|channel| {
            let change = i32::from(look.pressed[channel]) - i32::from(look.body[channel]);
            // Rounded down, for below 0 as well.
            let change = (change * i32::from(kind.trodden) + 127).div_euclid(255);
            u8::try_from((i32::from(tone[channel]) + change).clamp(0, 255)).unwrap_or_default()
        })
    })
}

/// How much must lie over a point's threshold for the [`CoverLook::deep`] tone.
pub const COVER_DEEP: u32 = 128;

/// The pattern at a square, which may lie anywhere.
#[allow(clippy::cast_sign_loss)] // Cut to 8 bits.
fn pattern_at(cell: [i32; 2]) -> [u8; 2] {
    let [x, y] = cell.map(|at| (at & 255) as usize);
    cover_pattern()[y * SIDE + x]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rgba8Image;
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    use tilewright_scene::{
        COVER_CLOSED, CoverAmount, CoverJoints, CoverLand, CoverTile, MAXIMUM_COVER_CELL,
        MAXIMUM_COVER_CORNER, QuadCover,
    };

    const WAYS: [CoverWay; 4] = [
        CoverWay::Round,
        CoverWay::Flat,
        CoverWay::Rising,
        CoverWay::Falling,
    ];

    /// Numbers that look like chance, the same ones in every run.
    struct Chance(u64);

    impl Chance {
        fn below(&mut self, end: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            u32::try_from((self.0 >> 33) % u64::from(end)).unwrap()
        }

        fn byte(&mut self) -> u8 {
            u8::try_from(self.below(256)).unwrap()
        }
    }

    fn kind(joints: CoverJoints, [patch_share, joint_share, grain_share]: [u8; 3]) -> CoverKind {
        CoverKind {
            holds: 255,
            joints,
            patch_share,
            joint_share,
            grain_share,
            soft: 20,
            trodden: 0,
        }
    }

    fn hexadecimal(bytes: &[u8]) -> String {
        bytes.iter().fold(String::new(), |mut text, byte| {
            use std::fmt::Write as _;
            let _ = write!(text, "{byte:02x}");
            text
        })
    }

    /// The digest that every renderer's copy of the pattern must have.
    const PATTERN: &str = "82161a4dbe0ba60e7225974bf39b76f6976fb53057ada6283b2bc24e2884eebc";

    #[test]
    fn the_pattern_is_the_same_everywhere() {
        let bytes: Vec<u8> = cover_pattern().iter().flatten().copied().collect();
        assert_eq!(bytes.len(), 2 * 256 * 256);
        assert_eq!(hexadecimal(&Sha256::digest(&bytes)), PATTERN);
    }

    #[test]
    fn the_pattern_is_even_and_has_no_seam() {
        for part in 0..2 {
            let mut counts = [0; 256];
            for texel in cover_pattern() {
                counts[usize::from(texel[part])] += 1;
            }
            assert_eq!(counts, [256; 256]);
        }
        // Patches change as little from the last column or row to the first as
        // between any other two.
        let step = |from: [i32; 2], to: [i32; 2]| {
            let sum: i64 = (0..256)
                .map(|along| {
                    let at = |[x, y]: [i32; 2]| {
                        let place = if x < 0 { [along, y] } else { [x, along] };
                        i64::from(pattern_at(place)[0])
                    };
                    (at(from) - at(to)).abs()
                })
                .sum();
            sum / 256
        };
        for place in [-1, 63, 100] {
            assert!(step([place.max(0) + 256, 0], [place + 257, 0]) < 16);
        }
        assert!(step([255, 0], [256, 0]) < 16);
        assert!(step([-1, 255], [-1, 256]) < 16);
    }

    #[test]
    fn a_surface_fills_as_more_lies_and_closes_at_one_amount() {
        let look = CoverLook::default();
        let kinds = [
            kind(CoverJoints::None, [100, 0, 78]),
            kind(CoverJoints::Dark, [40, 122, 16]),
            kind(CoverJoints::Rows, [24, 126, 28]),
        ];
        for (kind, way) in kinds.iter().flat_map(|kind| WAYS.map(|way| (kind, way))) {
            let mut last = 0;
            for here in [0, 20, 40, 90, 140, 179, 255] {
                let mut count = 0;
                for index in 0..65_536 {
                    let cell = [index % 256 * 2 - 300, index / 256 * 2 - 77];
                    let joint = u8::try_from(index * 7 % 256).unwrap();
                    let now = covered(joint, cell, way, 255, here, kind, &look);
                    let more = covered(joint, cell, way, 255, here.saturating_add(9), kind, &look);
                    assert!(now.is_none() || more.is_some());
                    count += u32::from(now.is_some());
                }
                assert!(count >= last, "{kind:?} {here}");
                assert_eq!(here == 0, count == 0, "{kind:?} {here}");
                assert_eq!(here > COVER_CLOSED, count == 65_536, "{kind:?} {here}");
                last = count;
            }
        }
        // Half of what closes ground without joints covers half of it.
        let half = (0..131_072)
            .filter(|index| {
                let cell = [index % 512, index / 512];
                covered(0, cell, CoverWay::Flat, 255, 89, &kinds[0], &look).is_some()
            })
            .count();
        assert!(half.abs_diff(65_536) < 2_000, "{half}");
    }

    #[test]
    fn a_surface_closes_once_more_lies_than_its_highest_threshold() {
        // The greatest `joint` of a roof of one tone, and of one with a dark row
        // for each 8.
        let roof = |dark: u8| {
            let texels: Vec<_> = (0..48 * 32)
                .map(|index| if index / 48 % 8 == 7 { dark } else { 90 })
                .map(|value| [value, value, value, 255])
                .collect();
            whole_rows(&image(48, &texels)).into_iter().max().unwrap()
        };
        let sand = kind(CoverJoints::None, [100, 0, 78]);
        let stone = kind(CoverJoints::Dark, [40, 122, 16]);
        let rows = kind(CoverJoints::Rows, [24, 126, 28]);
        for (kind, joint, closed) in [
            (sand, 0, 179),
            (stone, cover_joint([160, 160, 160, 255]), 134),
            (stone, 255, 179),
            (rows, roof(90), 116),
            (rows, roof(40), 124),
            (rows, 255, 179),
        ] {
            for way in WAYS {
                let closes = |here, holds| {
                    let kind = CoverKind { holds, ..kind };
                    let look = CoverLook::default();
                    (0..512 * 512).all(|index| {
                        let cell = [index % 512, index / 512];
                        covered(joint, cell, way, COVER_LEVEL, here, &kind, &look).is_some()
                    })
                };
                // Whether little lies there or the kind holds little.
                for [here, holds] in [[closed, 255], [255, closed]] {
                    assert!(closes(here, holds), "{kind:?} {joint} {way:?}");
                }
                for [here, holds] in [[closed - 1, 255], [255, closed - 1]] {
                    assert!(!closes(here, holds), "{kind:?} {joint} {way:?}");
                }
            }
        }
    }

    /// The rule once more, with fractions and spelt out.
    #[allow(clippy::trivially_copy_pass_by_ref)] // As the rule takes it.
    fn expected(
        [joint, up, here]: [u8; 3],
        [x, y]: [i32; 2],
        way: CoverWay,
        kind: &CoverKind,
        look: &CoverLook,
    ) -> Option<[u8; 3]> {
        let round = |value: f64| (value + 0.499).floor();
        let stays = ((f64::from(up) - 64.0) * 4.0).clamp(0.0, 255.0) / 255.0;
        let lies = round(f64::from(here) * f64::from(kind.holds) / 255.0);
        let lies = round(lies * stays);
        let place = |value: f64| value.floor().rem_euclid(256.0);
        let across = (f64::from(x) / 2.0).floor();
        let down = match way {
            CoverWay::Round => f64::from(y) / 2.0,
            CoverWay::Flat => f64::from(y),
            CoverWay::Rising => f64::from(y) + across,
            CoverWay::Falling => f64::from(y) - across,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let read =
            |x: f64, y: f64| cover_pattern()[(place(y) * 256.0 + place(x)) as usize].map(f64::from);
        let threshold = round(
            (read(across, down)[0] * f64::from(kind.patch_share)
                + f64::from(joint) * f64::from(kind.joint_share)
                + read(x.into(), y.into())[1] * f64::from(kind.grain_share))
                / 255.0,
        );
        let over = lies - threshold;
        let tone = match over {
            _ if over <= 0.0 => return None,
            _ if over <= f64::from(kind.soft) => look.rim,
            _ if over > 128.0 => look.deep,
            _ => look.body,
        };
        Some(std::array::from_fn(|channel| {
            let change = f64::from(look.pressed[channel]) - f64::from(look.body[channel]);
            let value = f64::from(tone[channel]) + round(change * f64::from(kind.trodden) / 255.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let value = value.clamp(0.0, 255.0) as u8;
            value
        }))
    }

    #[test]
    fn the_rule_is_what_it_says_for_any_numbers() {
        let mut chance = Chance(1);
        let mut seen = [0; 2];
        for _ in 0..200_000 {
            let patch_share = u8::try_from(chance.below(179)).unwrap();
            let joint_share = u8::try_from(chance.below(179 - u32::from(patch_share))).unwrap();
            let shares = [patch_share, joint_share, 178 - patch_share - joint_share];
            let kind = CoverKind {
                holds: chance.byte() | 64,
                soft: chance.byte() & 63,
                trodden: chance.byte(),
                ..kind(CoverJoints::Dark, shares)
            };
            let mut color = || [chance.byte(), chance.byte(), chance.byte()];
            let look = CoverLook {
                rim: color(),
                body: color(),
                deep: color(),
                pressed: color(),
            };
            let [joint, up, here] = color();
            let cell = [0; 2].map(|_: i32| i32::try_from(chance.below(200_000)).unwrap() - 100_000);
            let way = WAYS[chance.below(4) as usize];
            let color = covered(joint, cell, way, up, here, &kind, &look);
            assert_eq!(color, expected([joint, up, here], cell, way, &kind, &look));
            seen[usize::from(color.is_some())] += 1;
        }
        assert!(seen.iter().all(|count| *count > 20_000), "{seen:?}");
    }

    #[test]
    fn steep_surfaces_keep_little_and_walls_nothing() {
        let sand = kind(CoverJoints::None, [100, 0, 78]);
        let look = CoverLook::default();
        let count = |up| {
            (0..4_096)
                .filter(|index| {
                    let cell = [index % 64, index / 64];
                    covered(0, cell, CoverWay::Round, up, 200, &sand, &look).is_some()
                })
                .count()
        };
        assert_eq!([0, 64, 128, COVER_LEVEL].map(count), [0, 0, 4_096, 4_096]);
        assert!((100..4_000).contains(&count(96)));
    }

    fn cover(tile: CoverTile, amounts: &[CoverAmount]) -> SceneCover {
        let mut all = [CoverAmount::default(); 8];
        all[..amounts.len()].copy_from_slice(amounts);
        let mut tiles = vec![CoverTile::default(); 2 * 3 * 2];
        // The tile (1, 2) of the second layer.
        tiles[6 + 5] = tile;
        SceneCover {
            land: Arc::new(CoverLand::new(2, 3, 2, &tiles).unwrap()),
            amounts: all,
            kinds: vec![kind(CoverJoints::None, [100, 0, 78])],
            look: CoverLook::default(),
            corner: [0; 2],
            cell: COVER_CELL_STEPS,
        }
    }

    fn light(cover: QuadCover, tiles: [u16; 4]) -> QuadLight {
        QuadLight {
            level: 0,
            tiles,
            at: [[0.0; 3]; 4],
            cover,
        }
    }

    #[test]
    fn what_lies_blends_between_the_corners_and_areas_of_a_tile() {
        let amount = |least, most| CoverAmount { least, most };
        let one = cover(
            CoverTile {
                areas: [2, 0],
                second: [0, 255, 255, 0],
                place: [0, 0, 255, 255],
                open: [255; 4],
            },
            &[amount(200, 220), amount(9, 9), amount(20, 100)],
        );
        let named = QuadCover::new(0, 1, CoverWay::Flat).unwrap();
        let quad = light(named, [1, 2, 2, 3]);
        let here = |x, y| cover_here(&one, &quad, [x, y, 0.3]);
        assert_eq!([here(1.0, 2.0), here(2.0, 2.0)], [20, 200]);
        assert_eq!([here(1.0, 3.0), here(2.0, 3.0)], [100, 220]);
        assert_eq!([here(1.5, 2.0), here(1.0, 2.5)], [110, 60]);
        // The nearest whole number, and the 64th that begins just after a point.
        assert_eq!(
            [here(1.0 + 1.0 / 64.0, 2.0), here(1.0, 2.0 + 3.0 / 64.0)],
            [23, 24]
        );
        assert_eq!(here(1.4999, 2.0), 110);
        // Its own tile alone counts, wherever the point is.
        assert_eq!([here(-5.0, 0.0), here(9.0, 9.0)], [20, 220]);
        // The same from the tile after it, and from other layers and quads.
        let behind = light(named.behind([true, true]), [2, 3, 3, 4]);
        assert_eq!(cover_here(&one, &behind, [2.0, 3.0, 0.0]), 220);
        assert_eq!(cover_here(&one, &behind, [1.5, 2.0, 0.0]), 110);
        let below = QuadCover::new(0, 0, CoverWay::Flat).unwrap();
        for bare in [below, QuadCover::NONE] {
            assert_eq!(
                cover_here(&one, &light(bare, quad.tiles), [1.9, 2.9, 0.0]),
                0
            );
        }
        // Nothing lies under a roof, and less at its edge.
        let tile = CoverTile {
            open: [255, 0, 0, 255],
            ..CoverTile::default()
        };
        let edge = cover(tile, &[amount(200, 200)]);
        let here = [1.0, 1.5, 2.0].map(|x| cover_here(&edge, &quad, [x, 2.5, 0.0]));
        assert_eq!(here, [200, 100, 0]);
    }

    #[test]
    fn how_much_lies_is_what_it_says_at_any_point() {
        // With fractions and spelt out.
        let expected = |cover: &SceneCover, at: [f32; 2]| {
            let tile = cover.land.tile(1, [1, 2]);
            let round = |value: f64| (value + 0.499).floor();
            let [right, below] = [f64::from(at[0]) - 1.0, f64::from(at[1]) - 2.0]
                .map(|part| ((part + 1.0 / 1_023.0) * 64.0).floor().clamp(0.0, 64.0) / 64.0);
            let blend = |corners: [u8; 4]| {
                let [first, across, both, down] = corners.map(f64::from);
                let upper = first + (across - first) * right;
                let lower = down + (both - down) * right;
                (upper + (lower - upper) * below + 0.5).floor()
            };
            let mix =
                |from: f64, to: f64, part: f64| round((from * (255.0 - part) + to * part) / 255.0);
            let [one, other] = tile.areas.map(|area| cover.amounts[usize::from(area)]);
            let second = blend(tile.second);
            let least = mix(one.least.into(), other.least.into(), second);
            let most = mix(one.most.into(), other.most.into(), second);
            round(mix(least, most, blend(tile.place)) * blend(tile.open) / 255.0)
        };
        let mut chance = Chance(5);
        for _ in 0..50_000 {
            let mut four = || [0; 4].map(|_: u8| chance.byte());
            let tile = CoverTile {
                areas: [0, 1],
                second: four(),
                place: four(),
                open: four().map(|open| open | 128),
            };
            let amounts = [four(), four()].map(|[least, most, ..]| CoverAmount { least, most });
            let cover = cover(tile, &amounts);
            let quad = light(QuadCover::new(0, 1, CoverWay::Flat).unwrap(), [1, 2, 2, 3]);
            // On a 64th, where centres of pixels often lie, or half a step on.
            let mut place =
                |first: f32| first + f32::from(u8::try_from(chance.below(129)).unwrap()) / 128.0;
            let at = [place(1.0), place(2.0)];
            let here = |[x, y]: [f32; 2]| cover_here(&cover, &quad, [x, y, 0.0]);
            assert!(
                (f64::from(here(at)) - expected(&cover, at)).abs() < 0.1,
                "{at:?} {tile:?}"
            );
            // Blends whose last bits differ give the same.
            assert_eq!(here(at.map(f32::next_down)), here(at), "{at:?}");
            assert_eq!(here(at.map(f32::next_up)), here(at), "{at:?}");
        }
    }

    #[test]
    fn a_point_of_the_world_keeps_its_square_when_the_view_moves() {
        let mut chance = Chance(2);
        let mut cover = cover(CoverTile::default(), &[]);
        for _ in 0..10_000 {
            cover.cell = COVER_CELL_STEPS + chance.below(MAXIMUM_COVER_CELL - COVER_CELL_STEPS + 1);
            let place =
                |chance: &mut Chance| i32::try_from(chance.below(4_000_000)).unwrap() - 2_000_000;
            cover.corner = [place(&mut chance), place(&mut chance)];
            let pixel = [chance.below(8_192), chance.below(8_192)];
            let cell = cover_cell(&cover, pixel);
            let moved = [chance.below(pixel[0] + 1), chance.below(pixel[1] + 1)];
            let mut other = cover.clone();
            for (corner, moved) in other.corner.iter_mut().zip(moved) {
                *corner += i32::try_from(moved).unwrap();
            }
            let there = [pixel[0] - moved[0], pixel[1] - moved[1]];
            assert_eq!(cover_cell(&other, there), cell);
            // The pattern repeats after twice as many pixels as a cell has steps.
            let mut far = cover.clone();
            far.corner = cover
                .corner
                .map(|at| at + i32::try_from(cover.cell * 2).unwrap());
            assert_eq!(cover_cell(&far, pixel), cell.map(|at| at + 512));
            for way in WAYS {
                let look = |cell| {
                    let kind = &cover.kinds[0];
                    covered(0, cell, way, 255, 80, kind, &cover.look)
                };
                assert_eq!(look(cell), look(cover_cell(&far, pixel)));
            }
        }
        cover.corner = [-1, -MAXIMUM_COVER_CORNER];
        cover.cell = 512;
        assert_eq!(cover_cell(&cover, [0, 0]), [-1, -MAXIMUM_COVER_CORNER / 2]);
        assert_eq!(cover_cell(&cover, [2, 1]), [0, -MAXIMUM_COVER_CORNER / 2]);
    }

    fn image(width: u32, texels: &[[u8; 4]]) -> Rgba8Image {
        let height = u32::try_from(texels.len()).unwrap() / width;
        Rgba8Image {
            width,
            height,
            pixels: texels.concat(),
        }
    }

    fn whole_rows(image: &Rgba8Image) -> Vec<u8> {
        cover_rows(image, TextureRect::whole(image.width, image.height))
    }

    #[test]
    fn rows_stay_and_the_lines_across_them_go() {
        // Tiles 6 wide and 8 high, whose lowest row and left column are dark.
        let tiles = |dark: u8, pale: u8| {
            let texels: Vec<_> = (0..32 * 48)
                .map(|index| {
                    let [x, y] = [index % 48, index / 48];
                    let line = y % 8 == 7 || (x + y / 8 * 3) % 6 == 0;
                    let value = if line { dark } else { pale };
                    [value, value, value, 255]
                })
                .collect();
            whole_rows(&image(48, &texels))
        };
        let own = tiles(60, 140);
        for (y, row) in own.chunks_exact(48).enumerate() {
            let expected = if y % 8 == 7 { 15 } else { 143 };
            assert_eq!(row, [expected; 48], "{y}");
        }
        // Dark and pale art are alike.
        assert_eq!(own, tiles(10, 40));
        assert_eq!(own, tiles(200, 255));
        // Art of one tone has no rows.
        assert_eq!(whole_rows(&image(2, &[[90, 80, 70, 255]; 6])), [127; 6]);
    }

    #[test]
    fn rows_are_what_they_say_for_any_art() {
        let mut chance = Chance(3);
        for width in [1, 2, 7, 16, 17, 40] {
            let texels: Vec<[u8; 4]> = (0..width * 5)
                .map(|_| {
                    let alpha = if chance.below(4) == 0 { 127 } else { 128 };
                    [chance.byte(), chance.byte(), chance.byte(), alpha]
                })
                .collect();
            let middles: Vec<Option<u8>> = texels
                .chunks_exact(width as usize)
                .flat_map(|row| {
                    (0..row.len()).map(|x| {
                        let near = &row[x.saturating_sub(8)..row.len().min(x + 9)];
                        let near = near.iter().filter(|texel| texel[3] == 128);
                        let mut near: Vec<u8> = near.map(|texel| brightness(*texel)).collect();
                        near.sort_unstable();
                        (row[x][3] == 128).then(|| near[(near.len() - 1) / 2])
                    })
                })
                .collect();
            let all: Vec<u8> = middles.iter().flatten().copied().collect();
            let expected: Vec<u8> = middles
                .iter()
                .map(|value| {
                    let Some(value) = value else { return 255 };
                    let darker = all.iter().filter(|other| *other < value).count();
                    let brighter = all.iter().filter(|other| *other > value).count();
                    let same = all.len() - darker - brighter;
                    u8::try_from((darker * 2 + same) * 255 / (all.len() * 2)).unwrap()
                })
                .collect();
            assert_eq!(whole_rows(&image(width, &texels)), expected);
        }
        assert_eq!(whole_rows(&image(1, &[[0; 4]])), [255]);
    }

    #[test]
    fn a_frame_of_an_atlas_has_the_rows_of_a_texture_of_its_own() {
        let mut chance = Chance(6);
        // Frames side by side, the second far brighter than the first.
        let texels: Vec<[u8; 4]> = (0..60 * 20)
            .map(|index| {
                let light = if index % 60 < 30 { 0 } else { 160 };
                let value = chance.byte() / 3 + light;
                [value, value, value, 255]
            })
            .collect();
        let atlas = image(60, &texels);
        for frame in [[0, 0, 30, 20], [30, 0, 30, 20], [25, 3, 11, 9]] {
            let [x, y, width, height] = frame;
            let frame = TextureRect {
                x,
                y,
                width,
                height,
            };
            let own: Vec<[u8; 4]> = (y..y + height)
                .flat_map(|y| (x..x + width).map(move |x| (y * 60 + x) as usize))
                .map(|index| texels[index])
                .collect();
            assert_eq!(cover_rows(&atlas, frame), whole_rows(&image(width, &own)));
        }
    }

    #[test]
    fn the_index_of_a_row_is_the_texel_that_is_drawn() {
        let texels: Vec<[u8; 4]> = (0..=239).map(|value| [value, 0, 0, 255]).collect();
        let art = image(20, &texels);
        let frame = TextureRect {
            x: 3,
            y: 2,
            width: 11,
            height: 7,
        };
        let mut chance = Chance(4);
        for _ in 0..2_000 {
            let [u, v] = [0; 2].map(|_: u8| f32::from(chance.byte()) / 255.0);
            let drawn =
                crate::sample_frame_rgba8(&art, frame, u, v, tilewright_scene::Sampling::Nearest);
            let index = usize::from(drawn[0] - 43);
            assert_eq!(cover_row_index(frame, u, v), index / 20 * 11 + index % 20);
        }
    }
}
