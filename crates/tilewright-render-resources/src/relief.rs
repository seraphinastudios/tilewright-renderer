// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Relief maps: pictures that say which way each point of an art faces.

use crate::{DEFAULT_MAXIMUM_RESOURCE_BYTES, Error, Rgba8Image, sample_frame_rgba8, texel};
use tilewright_scene::{QuadRelief, Sampling, TextureRect};

/// The byte a relief map has for a point that leans neither way.
pub const RELIEF_LEVEL: u8 = 128;

/// Steps a relief map has for a lean of 1 to one side.
const LEAN_STEPS: f64 = 127.0;

/// How [`relief_from_heights`] reads heights.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightRelief {
    /// Whether the art repeats across and down, so that its edges take their
    /// slope from the other side as well.
    pub wrap: [bool; 2],
    /// Multiplies the heights. Below 0, hills become hollows.
    pub strength: f32,
    /// How long a pixel is on the surface, across and up the picture, in the
    /// unit of the heights. Level ground drawn as a diamond twice as wide as
    /// high has `[1.0, 2.0]`.
    pub rise: [f32; 2],
}

impl Default for HeightRelief {
    fn default() -> Self {
        Self {
            wrap: [false; 2],
            strength: 1.0,
            rise: [1.0; 2],
        }
    }
}

/// Makes a relief map from one height for each pixel, row by row from the top
/// left. A height of 1 stands out as far as a pixel is long.
///
/// It uses only arithmetic that is exact to the last bit everywhere, so the
/// same heights give the same bytes on every machine.
///
/// # Errors
/// Returns [`Error::InvalidFormat`] for an empty side, heights that are not
/// `width × height` finite numbers, a strength that is not finite or a rise
/// that is not above 0, and [`Error::LimitExceeded`] for a map above
/// [`DEFAULT_MAXIMUM_RESOURCE_BYTES`].
pub fn relief_from_heights(
    heights: &[f32],
    width: u32,
    height: u32,
    options: HeightRelief,
) -> Result<Rgba8Image, Error> {
    let [columns, rows] = sides(width, height)?;
    let rise_ok = |rise: f32| rise.is_finite() && rise > 0.0;
    if heights.len() != columns * rows
        || !heights.iter().all(|height| height.is_finite())
        || !options.strength.is_finite()
        || !options.rise.into_iter().all(rise_ok)
    {
        return Err(Error::InvalidFormat);
    }
    let strength = f64::from(options.strength);
    let [across, up] = options.rise.map(f64::from);
    let mut pixels = Vec::with_capacity(heights.len() * 4);
    for y in 0..rows {
        let (above, below, tall) = neighbours(y, rows, options.wrap[1]);
        for x in 0..columns {
            let (left, right, wide) = neighbours(x, columns, options.wrap[0]);
            let at = |x: usize, y: usize| f64::from(heights[y * columns + x]);
            let slope_right = (at(right, y) - at(left, y)) * strength / (wide * across);
            let slope_up = (at(x, above) - at(x, below)) * strength / (tall * up);
            // The way out of a slope leans away from where it climbs.
            let long = (slope_right * slope_right + slope_up * slope_up + 1.0).sqrt();
            pixels.extend_from_slice(&[lean(-slope_right / long), lean(-slope_up / long), 0, 255]);
        }
    }
    Ok(Rgba8Image {
        width,
        height,
        pixels,
    })
}

/// How far out of the art a normal of length 1 may point backwards and still
/// count as sideways. This is a trade-off. Round models with 8 or more
/// segments, shaded smooth, stay above it but for a few pixels. Black, greys
/// below 127 and very dark blue such as (0, 0, 60) lie below it; a lighter blue
/// does not, and leans. Boxes and closed cylinders shaded smooth over their
/// edges go further back and are level there.
const FACES_AWAY: f64 = -0.35;

/// How [`relief_from_normals`] reads a normal map.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NormalRelief {
    /// Whether green points down the picture in the map, and not up as in
    /// relief maps, Blender and glTF.
    pub flip: bool,
    /// Whether the picture is a relief map already, with shine in blue. Its
    /// red, green and blue are copied as they are.
    pub shine: bool,
}

/// Makes a relief map from the RGBA8 pixels of a normal map, row by row from
/// the top left. In red, green and blue, a byte of 0 is -1 and 255 is 1. The
/// map needs all three. Each normal is brought to a length of 1.
///
/// What clear pixels hold is not meant to be seen, but blends into their
/// neighbours when art is drawn larger. So a clear pixel that touches others,
/// at a side or a corner, gets the mean of what those have, and one that
/// touches none is level. A pixel that is only partly covered counts as any
/// other: its normal must be that of what covers it.
///
/// Normals that face clearly away from the viewer become level, such as a black
/// background. One that points only a little past sideways, as smooth shading
/// makes along the outline of a coarse model, counts as sideways. Level, too, are those without a direction, where red, green and blue
/// are each 127 or 128, such as a grey one.
///
/// # Errors
/// Returns [`Error::InvalidFormat`] for an empty side or bytes that are not
/// `width × height × 4`, and [`Error::LimitExceeded`] for a map above
/// [`DEFAULT_MAXIMUM_RESOURCE_BYTES`].
pub fn relief_from_normals(
    normals: &[u8],
    width: u32,
    height: u32,
    options: NormalRelief,
) -> Result<Rgba8Image, Error> {
    let [columns, rows] = sides(width, height)?;
    if normals.len() != columns * rows * 4 {
        return Err(Error::InvalidFormat);
    }
    let mut pixels = Vec::with_capacity(normals.len());
    for normal in normals.chunks_exact(4) {
        let [red, green, blue, alpha] = [normal[0], normal[1], normal[2], normal[3]];
        // No byte is exactly 0: 127 and 128 are as far from it, so turning a
        // normal around loses nothing. One of only these has no length but by
        // rounding, and no direction.
        let gray = [red, green, blue]
            .iter()
            .all(|byte| matches!(byte, 127 | 128));
        let [right, up, out] =
            [red, green, blue].map(|byte| (f64::from(byte) * 2.0 - 255.0) / 255.0);
        let away = out < FACES_AWAY * (right * right + up * up + out * out).sqrt();
        let [right, up, shine] = if alpha == 0 || (!options.shine && (gray || away)) {
            [RELIEF_LEVEL, RELIEF_LEVEL, 0]
        } else if options.shine {
            // 0 would lean a little further than 1 to a side.
            let up = green.max(1);
            let up = if options.flip { up.wrapping_neg() } else { up };
            [red.max(1), up, blue]
        } else {
            let out = out.max(0.0);
            let long = (right * right + up * up + out * out).sqrt();
            let up = if options.flip { -up } else { up };
            [lean(right / long), lean(up / long), 0]
        };
        pixels.extend_from_slice(&[right, up, shine, 255]);
    }
    pad(&mut pixels, normals, columns);
    Ok(Rgba8Image {
        width,
        height,
        pixels,
    })
}

/// Gives each pixel of a map that is clear in `normals` the mean of the up to
/// eight around it that are not.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn pad(pixels: &mut [u8], normals: &[u8], columns: usize) {
    const LEVEL: [u8; 3] = [RELIEF_LEVEL, RELIEF_LEVEL, 0];
    let clear = |at: usize| normals[at * 4 + 3] == 0;
    let rows = normals.len() / 4 / columns;
    for at in (0..columns * rows).filter(|at| clear(*at)) {
        let (x, y) = (at % columns, at / columns);
        let (mut sums, mut count) = ([0_i32; 3], 0_i32);
        for y in y.saturating_sub(1)..(y + 2).min(rows) {
            for x in x.saturating_sub(1)..(x + 2).min(columns) {
                let beside = y * columns + x;
                if !clear(beside) {
                    count += 1;
                    for ((sum, level), byte) in
                        sums.iter_mut().zip(LEVEL).zip(&pixels[beside * 4..])
                    {
                        *sum += i32::from(*byte) - i32::from(level);
                    }
                }
            }
        }
        if count > 0 {
            for ((sum, level), byte) in sums.iter().zip(LEVEL).zip(&mut pixels[at * 4..]) {
                let mean = (f64::from(*sum) / f64::from(count)).round();
                *byte = (mean + f64::from(level)) as u8;
            }
        }
    }
}

/// Steps a tile of a [`QuadRelief::ways`] place is stored in. The farthest
/// place just fits 16 bits.
pub const PLACE_STEPS: f32 = 4_095.0;

/// Steps a share of 1 of a [`QuadRelief::ways`] is stored in.
pub const SHARE_STEPS: f32 = 16_383.0;

/// The length up to which a place, in tiles, bends light less the shorter it
/// is. A light in the surface has no direction, and right beside it the
/// smallest rounding would turn the way around.
pub const SHORT_PLACE: f32 = 1.0 / 16.0;

/// A corner's way for one colour as GPU backends store it, in
/// [`PLACE_STEPS`] and [`SHARE_STEPS`], so that they blend exactly the corner
/// values the reference does. A share of 1 stays exactly 1.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn packed_way([right, up, out, share]: [f32; 4]) -> [i16; 4] {
    let [right, up, out] = [right, up, out].map(|place| (place * PLACE_STEPS).round() as i16);
    [right, up, out, (share * SHARE_STEPS).round() as i16]
}

/// The way [`packed_way`] stands for.
pub(crate) fn stored_way(way: [f32; 4]) -> [f32; 4] {
    let [right, up, out, share] = packed_way(way).map(f32::from);
    [
        right / PLACE_STEPS,
        up / PLACE_STEPS,
        out / PLACE_STEPS,
        share / SHARE_STEPS,
    ]
}

/// The part of a relief map that belongs to a quad's frame. Check it with
/// [`crate::frame_in_image`].
#[must_use]
pub const fn relief_part(relief: &QuadRelief, frame: TextureRect) -> TextureRect {
    let [x, y] = relief.origin;
    TextureRect { x, y, ..frame }
}

/// How far a point of a relief map leans right and up, in steps of 1/127,
/// read as [`crate::sample_frame_rgba8`] reads art. Linear sampling does not
/// round, as a step of the map can be more than one of the picture, and
/// between equal texels it gives exactly theirs.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn relief_lean(
    map: &Rgba8Image,
    part: TextureRect,
    u: f32,
    v: f32,
    sampling: Sampling,
) -> [f32; 2] {
    if part.width == 0 || part.height == 0 {
        return [0.0; 2];
    }
    let lean = |[right, up, _, _]: [u8; 4]| [right, up].map(|byte| f32::from(byte) - 128.0);
    if sampling == Sampling::Nearest {
        return lean(sample_frame_rgba8(map, part, u, v, sampling));
    }
    let axis = |at: f32, side: u32| {
        let point = at.mul_add(side as f32, -0.5).max(0.0);
        let low = (point.floor() as u32).min(side - 1);
        (low, (low + 1).min(side - 1), point.fract())
    };
    let (left, right, across) = axis(u, part.width);
    let (top, bottom, down) = axis(v, part.height);
    let at = |x: u32, y: u32| match (part.x.checked_add(x), part.y.checked_add(y)) {
        (Some(x), Some(y)) => lean(texel(map, x, y)),
        _ => [0.0; 2],
    };
    let blend = |from: [f32; 2], to: [f32; 2], amount: f32| {
        [0, 1].map(|index| from[index] + (to[index] - from[index]) * amount)
    };
    blend(
        blend(at(left, top), at(right, top), across),
        blend(at(left, bottom), at(right, bottom), across),
        down,
    )
}

/// What a point of a relief map, as [`relief_lean`] gives it, does to red, green and blue light that comes
/// by `ways`, the blend of [`QuadRelief::ways`] there: a factor from 0 to 2,
/// which is exactly 1 for a level point.
#[must_use]
pub fn relief_bend(lean: [f32; 2], ways: [[f32; 4]; 3]) -> [f32; 3] {
    let [right, up] = lean.map(|steps| steps / 127.0);
    let out = (1.0 - (right * right + up * up)).max(0.0).sqrt() - 1.0;
    ways.map(|[x, y, z, share]| {
        let long = (x * x + y * y + z * z)
            .max(SHORT_PLACE * SHORT_PLACE)
            .sqrt();
        (1.0 + (right * x + up * y + out * z) / long * share).clamp(0.0, 2.0)
    })
}

/// The sides of a map, if it may be that large.
fn sides(width: u32, height: u32) -> Result<[usize; 2], Error> {
    if width == 0 || height == 0 {
        return Err(Error::InvalidFormat);
    }
    let bytes = (u64::from(width) * u64::from(height))
        .checked_mul(4)
        .and_then(|bytes| bytes.checked_add(12));
    if bytes.is_none_or(|bytes| bytes > DEFAULT_MAXIMUM_RESOURCE_BYTES as u64) {
        return Err(Error::LimitExceeded);
    }
    Ok([width as usize, height as usize])
}

/// The points before and after one of `count`, and how far apart they are. At
/// an edge that does not wrap, the point itself stands in for the missing one.
fn neighbours(at: usize, count: usize, wrap: bool) -> (usize, usize, f64) {
    if wrap {
        return ((at + count - 1) % count, (at + 1) % count, 2.0);
    }
    let (before, after) = (at.saturating_sub(1), (at + 1).min(count - 1));
    // A single point has no slope: any distance but 0 does.
    let apart = if after - before == 2 { 2.0 } else { 1.0 };
    (before, after, apart)
}

/// A lean from -1 to 1 as a relief map stores it, as far from
/// [`RELIEF_LEVEL`] to either side.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn lean(value: f64) -> u8 {
    ((value * LEAN_STEPS).round() + f64::from(RELIEF_LEVEL)) as u8
}

#[cfg(test)]
mod tests {
    use super::{
        HeightRelief, NormalRelief, packed_way, relief_bend, relief_from_heights,
        relief_from_normals, relief_lean, stored_way,
    };
    use crate::{Error, ResourceBlob, ResourceRequest, Rgba8Image};
    use sha2::{Digest, Sha256};
    use tilewright_scene::{Digest256, ResourceId};
    use tilewright_scene::{Sampling, TextureRect};

    fn leans(map: &Rgba8Image) -> Vec<[u8; 2]> {
        assert!(map.pixels().chunks(4).all(|pixel| pixel[2..] == [0, 255]));
        map.pixels()
            .chunks(4)
            .map(|pixel| [pixel[0], pixel[1]])
            .collect()
    }

    #[test]
    fn slopes_lean_away_from_where_they_climb() {
        let made = |heights: &[f32], width, height, options| {
            leans(&relief_from_heights(heights, width, height, options).unwrap())
        };
        let plain = HeightRelief::default();
        assert_eq!(made(&[7.0; 6], 3, 2, plain), [[128; 2]; 6]);
        // An even climb to the right by 1 a pixel leans left by 45 degrees,
        // at both edges too: 128 - 127 / sqrt(2).
        assert_eq!(made(&[0.0, 1.0, 2.0], 3, 1, plain), [[38, 128]; 3]);
        // Rows run down, and up is green: this climbs down the picture.
        assert_eq!(made(&[0.0, 1.0, 2.0], 1, 3, plain), [[128, 218]; 3]);
        // Half as steep where a pixel is twice as long.
        let long = HeightRelief {
            rise: [1.0, 2.0],
            ..plain
        };
        assert_eq!(made(&[0.0, 2.0, 4.0], 1, 3, long), [[128, 218]; 3]);
        assert_eq!(made(&[0.0, 1.0, 2.0], 3, 1, long), [[38, 128]; 3]);
        let wide = HeightRelief {
            rise: [2.0, 1.0],
            ..plain
        };
        assert_eq!(made(&[0.0, 2.0, 4.0], 3, 1, wide), [[38, 128]; 3]);
        assert_eq!(made(&[0.0, 1.0, 2.0], 1, 3, wide), [[128, 218]; 3]);
        let hollow = HeightRelief {
            strength: -1.0,
            ..plain
        };
        assert_eq!(made(&[0.0, 1.0, 2.0], 3, 1, hollow), [[218, 128]; 3]);
        let wrap = HeightRelief {
            wrap: [true, false],
            ..plain
        };
        assert_eq!(
            made(&[0.0, 1.0, 2.0], 3, 1, wrap),
            [[185, 128], [38, 128], [185, 128]]
        );
        // The steepest cliffs stay in range.
        assert_eq!(
            made(&[f32::MIN, f32::MAX], 2, 1, plain),
            [[1, 128], [1, 128]]
        );
    }

    /// Repeating art has a map that repeats: cut elsewhere, it is the same.
    #[test]
    fn wrapped_maps_have_no_seam() {
        let height = |x: u16, y: u16| {
            let (x, y) = (x % 5, y % 4);
            f32::from(x * 3 + y * 7 + x * y) * 0.17
        };
        let heights = |shift: u16| -> Vec<f32> {
            (0..20)
                .map(|i| height(i % 5 + shift, i / 5 + shift))
                .collect()
        };
        let options = HeightRelief {
            wrap: [true; 2],
            ..HeightRelief::default()
        };
        let made = |shift| leans(&relief_from_heights(&heights(shift), 5, 4, options).unwrap());
        let (first, moved) = (made(0), made(1));
        for y in 0..4 {
            for x in 0..5 {
                assert_eq!(moved[y * 5 + x], first[(y + 1) % 4 * 5 + (x + 1) % 5]);
            }
        }
    }

    /// The digest stands for "the same bytes on every machine".
    #[test]
    fn heights_give_the_same_bytes_everywhere() {
        let mut state = 7_u32;
        let heights: Vec<f32> = (0..64 * 48)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                f32::from(u16::try_from(state >> 16).unwrap()) / 9_000.0
            })
            .collect();
        let options = HeightRelief {
            wrap: [true, false],
            strength: 0.7,
            rise: [1.0, 1.3],
        };
        let map = relief_from_heights(&heights, 64, 48, options).unwrap();
        let digest = Sha256::digest(map.envelope())
            .iter()
            .fold(String::new(), |text, byte| format!("{text}{byte:02x}"));
        assert_eq!(
            digest,
            "433f15c367fff6dce036df68fbb32edfe4e2b5796c5411e8efaf31ad0a829c4c"
        );
    }

    #[test]
    fn normal_maps_keep_their_leans() {
        let normals = [
            // 45 degrees to the right, however long the normal is. No byte is
            // quite 0, which shows in the shorter one.
            [191, 128, 191, 255],
            [255, 128, 255, 9],
            // Level, as tools write it.
            [128, 128, 255, 255],
            [127, 127, 255, 255],
            [60, 200, 230, 255],
            [0, 0, 128, 255],
            // A black background, one that faces away, and a clear pixel
            // beside it.
            [0, 0, 0, 255],
            [191, 191, 0, 255],
            [3, 4, 250, 0],
        ];
        let made = |options| -> Vec<[u8; 4]> {
            relief_from_normals(&normals.concat(), 9, 1, options)
                .unwrap()
                .pixels()
                .chunks(4)
                .map(|pixel| pixel.try_into().unwrap())
                .collect()
        };
        let level = [128, 128, 0, 255];
        let plain = made(NormalRelief::default());
        assert_eq!(
            plain,
            [
                [218, 129, 0, 255],
                [218, 128, 0, 255],
                level,
                level,
                [68, 193, 0, 255],
                [38, 38, 0, 255],
                level,
                level,
                level
            ]
        );
        // Turning green around by hand gives what `flip` does.
        let flip = NormalRelief {
            flip: true,
            shine: false,
        };
        let turned = normals.map(|[right, up, out, alpha]| [right, 255 - up, out, alpha]);
        let turned = relief_from_normals(&turned.concat(), 9, 1, NormalRelief::default()).unwrap();
        assert_eq!(made(flip).concat(), turned.pixels());
        assert_eq!(made(flip)[4], [68, 63, 0, 255]);
    }

    #[test]
    fn grey_points_are_level() {
        for index in 0..8 {
            let [red, green, blue] = [1, 2, 4].map(|bit| 127 + u8::from(index & bit != 0));
            for flip in [false, true] {
                let options = NormalRelief { flip, shine: false };
                let map = relief_from_normals(&[red, green, blue, 255], 1, 1, options).unwrap();
                assert_eq!(map.pixels(), [128, 128, 0, 255], "{red} {green} {blue}");
            }
        }
        // The next step has a direction.
        let map = relief_from_normals(&[129, 128, 128, 255], 1, 1, NormalRelief::default());
        assert_eq!(map.unwrap().pixels(), [243, 166, 0, 255]);
    }

    #[test]
    fn clear_pixels_go_on_as_what_they_touch() {
        // Four clear columns after one that leans right, up and not at all.
        let row = |seen: [u8; 4]| [seen, [9, 9, 9, 0], [0; 4], [77, 1, 2, 0]].concat();
        let normals = [
            row([191, 128, 191, 255]),
            row([128, 191, 191, 1]),
            row([128, 128, 255, 255]),
        ]
        .concat();
        let made = |normals: &[u8], flip| {
            let options = NormalRelief { flip, shine: false };
            leans(&relief_from_normals(normals, 4, 3, options).unwrap())
        };
        let map = made(&normals, false);
        assert_eq!([map[0], map[4], map[8]], [[218, 129], [129, 218], [128; 2]]);
        // The mean of two, three and two, corners included. A pixel that is
        // hardly there counts in full.
        assert_eq!(
            [map[1], map[5], map[9]],
            [[174, 174], [158, 158], [129, 173]]
        );
        // Further away nothing blends with what is seen.
        for y in 0..3 {
            assert_eq!([map[y * 4 + 2], map[y * 4 + 3]], [[128; 2]; 2]);
        }
        let turned = normals
            .chunks(4)
            .flat_map(|p| [p[0], 255 - p[1], p[2], p[3]]);
        assert_eq!(made(&turned.collect::<Vec<_>>(), true), map);
    }

    #[test]
    fn outlines_may_point_sideways() {
        let lean = |[red, green, blue]: [u8; 3]| {
            let map = relief_from_normals(&[red, green, blue, 255], 1, 1, NormalRelief::default());
            leans(&map.unwrap())[0]
        };
        // Tools write a normal that points right with blue at 127 or 128, and
        // smooth shading of a coarse model goes further.
        for blue in [126, 127, 128] {
            assert_eq!(lean([255, 128, blue]), [255, 128], "{blue}");
        }
        assert_eq!(lean([254, 130, 110]), [255, 131]);
        assert_eq!(lean([249, 128, 89]), [255, 129]);
        // These face away: a normal, backgrounds, and a map of two channels.
        for away in [
            [230, 128, 60],
            [0, 0, 0],
            [126, 126, 126],
            [125, 125, 126],
            [20, 20, 40],
            [38, 38, 76],
            [255, 128, 0],
            [200, 60, 0],
        ] {
            assert_eq!(lean(away), [128; 2], "{away:?}");
        }
    }

    #[test]
    fn relief_maps_are_copied() {
        let made = relief_from_heights(
            &[0.0, 1.0, 0.5, 3.0, 2.0, 0.0],
            3,
            2,
            HeightRelief::default(),
        )
        .unwrap();
        let copy = |pixels: &[u8], flip| {
            relief_from_normals(pixels, 3, 2, NormalRelief { flip, shine: true }).unwrap()
        };
        assert_eq!(copy(made.pixels(), false), made);
        let turned = copy(made.pixels(), true);
        assert_ne!(turned, made);
        assert_eq!(copy(turned.pixels(), true), made);
        // Shine stays, and 0 is held at 1. The clear pixel gets the mean of the
        // five around it.
        let other = [
            [10, 20, 250, 255],
            [0, 0, 9, 9],
            [127, 128, 0, 255],
            [255, 1, 255, 255],
            [3, 4, 5, 0],
            [128; 4],
        ];
        assert_eq!(
            copy(&other.concat(), true).pixels(),
            [
                [10, 236, 250, 255],
                [1, 255, 9, 255],
                [127, 128, 0, 255],
                [255, 255, 255, 255],
                [104, 200, 128, 255],
                [128, 128, 128, 255],
            ]
            .concat()
        );
    }

    #[test]
    #[allow(clippy::float_cmp)] // Exact on purpose.
    fn points_that_face_the_light_are_brighter() {
        let from = |x, y, z, share| [[x, y, z, share]; 3];
        let bend = |right: f32, up: f32, ways| relief_bend([right - 128.0, up - 128.0], ways)[0];
        // Level points change nothing, wherever the light is.
        for ways in [from(-8.0, 0.0, 0.0, 2.0), from(0.0, 0.0, 0.0, 1.0)] {
            assert_eq!(relief_bend([0.0; 2], ways), [1.0; 3]);
        }
        let right = from(3.0, 0.0, 0.0, 1.0);
        assert!(bend(200.0, 128.0, right) > 1.5 && bend(56.0, 128.0, right) < 0.5);
        let up = from(0.0, 0.5, 0.0, 0.5);
        assert!(bend(128.0, 200.0, up) > 1.25 && bend(128.0, 56.0, up) < 0.75);
        // Out of the picture, every lean turns away.
        assert!(bend(200.0, 128.0, from(0.0, 0.0, 1.0, 1.0)) < 1.0);
        // The distance does not count, until the light is in the surface.
        assert_eq!(
            bend(200.0, 90.0, from(0.5, 0.25, 0.25, 1.0)),
            bend(200.0, 90.0, from(4.0, 2.0, 2.0, 1.0))
        );
        assert_eq!(bend(200.0, 90.0, from(0.0, 0.0, 0.0, 1.0)), 1.0);
        // Each colour has a way of its own, and factors stay in range.
        let ways = [
            [8.0, 0.0, 0.0, 2.0],
            [-8.0, 0.0, 0.0, 2.0],
            [8.0, 0.0, 0.0, 0.0],
        ];
        assert_eq!(relief_bend([127.0, 0.0], ways), [2.0, 0.0, 1.0]);
    }

    #[test]
    #[allow(clippy::float_cmp)] // Exact on purpose.
    fn maps_are_read_between_their_texels_without_rounding() {
        let pixels = [
            [128, 128, 0, 255],
            [129, 100, 9, 0],
            [128, 128, 0, 255],
            [129, 100, 0, 255],
        ];
        let map = Rgba8Image {
            width: 2,
            height: 2,
            pixels: pixels.concat(),
        };
        let read = |u, v, sampling| relief_lean(&map, TextureRect::whole(2, 2), u, v, sampling);
        assert_eq!(read(0.625, 0.4, Sampling::Nearest), [1.0, -28.0]);
        assert_eq!(read(0.375, 0.5, Sampling::Linear), [0.25, -7.0]);
        // The edges hold.
        assert_eq!(read(0.0, 1.0, Sampling::Linear), [0.0, 0.0]);
        assert_eq!(read(1.0, 0.0, Sampling::Linear), [1.0, -28.0]);
        // Equal texels give exactly their value at any point.
        let one = TextureRect {
            x: 1,
            y: 0,
            width: 1,
            height: 2,
        };
        for step in 0_u8..100 {
            let at = f32::from(step) / 99.0;
            assert_eq!(
                relief_lean(&map, one, at, at, Sampling::Linear),
                [1.0, -28.0]
            );
        }
    }

    #[test]
    #[allow(clippy::float_cmp)] // Exact on purpose.
    fn stored_ways_keep_their_ends() {
        assert_eq!(
            packed_way([8.0, -8.0, 0.0, 2.0]),
            [32_760, -32_760, 0, 32_766]
        );
        for way in [[1.0, -1.0, 8.0, 1.0], [0.0, 0.0, -8.0, 2.0]] {
            assert_eq!(stored_way(way), way);
        }
    }

    #[test]
    fn maps_load_as_any_texture_does() {
        let map = relief_from_heights(&[0.0, 1.0], 2, 1, HeightRelief::default()).unwrap();
        let bytes = map.envelope();
        let request = ResourceRequest {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256(Sha256::digest(&bytes).into()),
            maximum_bytes: bytes.len(),
        };
        let blob = ResourceBlob::for_request(request, bytes).unwrap();
        assert_eq!(Rgba8Image::decode(&blob, 2, 2), Ok(map));
    }

    #[test]
    fn unusable_input_is_refused() {
        let plain = HeightRelief::default();
        let heights = |heights: &[f32], width, height, options| {
            relief_from_heights(heights, width, height, options).map(|_| ())
        };
        let cases = [
            heights(&[], 0, 1, plain),
            heights(&[0.0; 3], 2, 2, plain),
            heights(&[0.0; 5], 2, 2, plain),
            heights(&[0.0, f32::NAN], 2, 1, plain),
            heights(&[0.0, f32::INFINITY], 2, 1, plain),
            relief_from_normals(&[0; 7], 2, 1, NormalRelief::default()).map(|_| ()),
            relief_from_normals(&[0; 12], 2, 1, NormalRelief::default()).map(|_| ()),
            relief_from_normals(&[], 1, 0, NormalRelief::default()).map(|_| ()),
        ];
        assert!(cases.iter().all(|case| *case == Err(Error::InvalidFormat)));
        for options in [
            HeightRelief {
                strength: f32::NAN,
                ..plain
            },
            HeightRelief {
                rise: [1.0, 0.0],
                ..plain
            },
            HeightRelief {
                rise: [-1.0, 1.0],
                ..plain
            },
            HeightRelief {
                rise: [f32::INFINITY, 1.0],
                ..plain
            },
        ] {
            assert_eq!(heights(&[0.0], 1, 1, options), Err(Error::InvalidFormat));
        }
        // 2,048 x 2,048 pixels are 16 MiB, and the header comes on top.
        assert_eq!(heights(&[], 2_048, 2_048, plain), Err(Error::LimitExceeded));
        assert_eq!(
            heights(&[], u32::MAX, u32::MAX, plain),
            Err(Error::LimitExceeded)
        );
    }

    #[test]
    fn the_largest_map_just_fits() {
        // With the header's 12 bytes, exactly 16 MiB.
        let pixels = 4_194_301;
        let clear = vec![0; pixels as usize * 4];
        let map = relief_from_normals(&clear, pixels, 1, NormalRelief::default()).unwrap();
        assert_eq!(map.envelope().len(), crate::DEFAULT_MAXIMUM_RESOURCE_BYTES);
        assert_eq!(
            relief_from_normals(&[], pixels + 1, 1, NormalRelief::default()),
            Err(Error::LimitExceeded)
        );
    }
}
