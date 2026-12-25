// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Made-up figure art for the tests: ellipsoids seen by a camera 30° above
//! the ground, drawn with their true depth.

use crate::Texels;

pub const FRAME: [u32; 2] = [56, 64];
/// Where the ground under the figure lies in a frame.
const FEET: [f64; 2] = [28.0, 54.0];

/// An RGBA8 sheet in memory.
#[derive(Clone)]
pub struct Sheet {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Texels for Sheet {
    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn pixels(&self) -> &[u8] {
        &self.rgba
    }
}

/// An ellipsoid: its middle and radii towards the figure's right, forwards
/// and up, its plain colour, and its dye area.
type Blob = ([f64; 3], [f64; 3], [u8; 3], u8);

const GREY: [u8; 3] = [128; 3];
const SKIN: [u8; 3] = [196, 150, 118];

pub const BODY: &[Blob] = &[
    ([0.0, 0.0, 34.0], [4.6, 4.6, 5.2], SKIN, 0),
    ([0.0, 0.0, 22.0], [5.0, 3.4, 8.0], SKIN, 0),
    ([7.4, 2.0, 16.0], [1.9, 1.9, 2.2], SKIN, 0),
    ([-7.4, 2.0, 16.0], [1.9, 1.9, 2.2], SKIN, 0),
    ([2.6, 0.0, 8.0], [2.2, 2.2, 8.0], SKIN, 0),
    ([-2.6, 0.0, 8.0], [2.2, 2.2, 8.0], SKIN, 0),
];
/// Reaches past the helmet, which is why a figure wearing one leaves it out.
pub const HAIR: &[Blob] = &[
    ([0.0, -1.2, 36.0], [5.4, 5.2, 4.8], [122, 78, 40], 0),
    ([0.0, -4.4, 30.0], [5.8, 2.6, 7.0], [122, 78, 40], 0),
];
/// One piece with two dye areas: the cloth, and its hem and cuffs.
pub const TUNIC: &[Blob] = &[
    ([0.0, 0.0, 21.0], [6.4, 4.6, 8.6], GREY, 1),
    ([7.0, 0.8, 21.0], [2.4, 2.6, 6.0], GREY, 1),
    ([-7.0, 0.8, 21.0], [2.4, 2.6, 6.0], GREY, 1),
    ([0.0, 0.0, 12.6], [7.0, 5.2, 2.4], GREY, 2),
    ([7.4, 1.6, 17.6], [2.7, 2.8, 1.3], GREY, 2),
    ([-7.4, 1.6, 17.6], [2.7, 2.8, 1.3], GREY, 2),
];
pub const BOOTS: &[Blob] = &[
    ([2.6, 0.8, 3.0], [2.8, 3.6, 4.4], [96, 66, 44], 0),
    ([-2.6, 0.8, 3.0], [2.8, 3.6, 4.4], [96, 66, 44], 0),
];
/// Hangs down the back and closes in front of the neck.
pub const CLOAK: &[Blob] = &[
    ([0.0, -6.0, 17.0], [10.0, 2.2, 14.0], GREY, 1),
    ([0.0, 0.0, 28.4], [7.2, 6.0, 2.4], GREY, 1),
    ([0.0, 5.6, 28.0], [1.6, 1.4, 1.6], [226, 190, 80], 0),
];
pub const HELMET: &[Blob] = &[
    ([0.0, -0.4, 36.4], [5.6, 5.8, 5.0], GREY, 1),
    ([0.0, -1.4, 42.6], [1.4, 5.0, 2.8], GREY, 2),
];
pub const SWORD: &[Blob] = &[
    ([8.6, 7.0, 21.0], [0.9, 6.0, 5.0], [176, 184, 196], 0),
    ([8.0, 2.6, 16.6], [2.4, 1.2, 1.4], [150, 112, 48], 0),
];
pub const SHIELD: &[Blob] = &[
    ([-10.4, 2.0, 18.0], [1.5, 6.6, 7.6], GREY, 1),
    ([-11.6, 2.0, 18.0], [1.3, 2.4, 2.6], GREY, 2),
];

/// Draws a layer facing all eight ways, side by side: facing 1 is up and to
/// the right on screen, and the others follow clockwise, so 4 faces the
/// viewer. Returns the colour sheet and the guide sheet, `detail` times as large
/// as a frame.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn draw_large(blobs: &[Blob], detail: u32) -> [Sheet; 2] {
    let [width, height] = [FRAME[0] * 8 * detail, FRAME[1] * detail];
    let mut color = Vec::new();
    let mut guide = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let facing = x / (FRAME[0] * detail);
            let turn = f64::from(3 - facing.cast_signed()) * std::f64::consts::FRAC_PI_4;
            let [across, down] = [x % (FRAME[0] * detail), y]
                .map(|side| (f64::from(side) + 0.5) / f64::from(detail));
            let point = [across - FEET[0], FEET[1] - down];
            let nearest = blobs
                .iter()
                .filter_map(|blob| hit(blob, turn, point).map(|(near, light)| (near, light, blob)))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((near, light, blob)) = nearest {
                color.extend(
                    blob.2
                        .map(|channel| (f64::from(channel) * light).clamp(0.0, 255.0) as u8),
                );
                color.push(255);
                guide.extend([blob.3, (128.0 + near * 2.0).clamp(0.0, 255.0) as u8, 0, 255]);
            } else {
                color.extend([0; 4]);
                guide.extend([0, 0, 0, 255]);
            }
        }
    }
    [color, guide].map(|rgba| Sheet {
        width,
        height,
        rgba,
    })
}

/// A layer with hard edges.
pub fn draw(blobs: &[Blob]) -> [Sheet; 2] {
    draw_large(blobs, 1)
}

/// Samples along each side of a pixel of soft art.
pub const DETAIL: u32 = 4;

/// A layer with soft edges, made as `docs/FIGURES.md` tells the makers of art:
/// each pixel shows the one dye area that covers most of it.
pub fn draw_soft(blobs: &[Blob]) -> [Sheet; 2] {
    let [color, guide] = draw_large(blobs, DETAIL);
    let covers = |at: &usize| color.rgba[at + 3] > 0;
    let most = |samples: &[usize]| {
        (0..=4).max_by_key(|area| {
            let of_area = |at: &&usize| covers(at) && guide.rgba[**at] == *area;
            samples.iter().filter(of_area).count()
        })
    };
    let numbers = shrink(&color, |samples| {
        let area = most(samples);
        samples
            .iter()
            .filter(|at| covers(at) && Some(guide.rgba[**at]) == area)
            .max_by_key(|at| guide.rgba[**at + 1])
            .map_or([0, 0, 0, 255], |at| {
                std::array::from_fn(|channel| guide.rgba[at + channel])
            })
    });
    let art = shrink(&color, |samples| {
        let area = most(samples);
        let shown: Vec<_> = samples
            .iter()
            .copied()
            .filter(|at| Some(guide.rgba[*at]) == area)
            .collect();
        let [red, green, blue, _] = mean(&color, &shown);
        [red, green, blue, mean(&color, samples)[3]]
    });
    [art, numbers]
}

/// Shrinks art `DETAIL` times: the mean colour of what covers a pixel, and how
/// much of the pixel that is.
pub fn soften(color: &Sheet) -> Sheet {
    shrink(color, |samples| mean(color, samples))
}

/// The mean colour of samples by alpha, and their mean alpha.
#[allow(clippy::cast_possible_truncation)]
fn mean(color: &Sheet, samples: &[usize]) -> [u8; 4] {
    let mut sums = [0_u32; 4];
    for at in samples {
        let alpha = u32::from(color.rgba[at + 3]);
        for (sum, channel) in sums.iter_mut().zip(&color.rgba[*at..at + 3]) {
            *sum += u32::from(*channel) * alpha;
        }
        sums[3] += alpha;
    }
    let (alpha, count) = (sums[3].max(1), samples.len().max(1) as u32);
    let [red, green, blue, _] = sums.map(|sum| ((sum + alpha / 2) / alpha) as u8);
    [red, green, blue, ((sums[3] + count / 2) / count) as u8]
}

/// A sheet `DETAIL` times smaller, each texel made of the places of its samples.
fn shrink(sheet: &Sheet, texel: impl Fn(&[usize]) -> [u8; 4]) -> Sheet {
    let [width, height] = [sheet.width, sheet.height].map(|side| side / DETAIL);
    let rgba = (0..width * height)
        .flat_map(|index| {
            let [left, top] = [index % width, index / width].map(|side| side * DETAIL);
            let samples: Vec<_> = (0..DETAIL * DETAIL)
                .map(|sample| {
                    let [x, y] = [left + sample % DETAIL, top + sample / DETAIL];
                    (y * sheet.width + x) as usize * 4
                })
                .collect();
            texel(&samples)
        })
        .collect();
    Sheet {
        width,
        height,
        rgba,
    }
}

/// How near an ellipsoid is at a point of the screen, and how lit.
fn hit((middle, radii, _, _): &Blob, turn: f64, [across, up]: [f64; 2]) -> Option<(f64, f64)> {
    let (sin, cos) = turn.sin_cos();
    let (rise, level) = (0.5, 0.75_f64.sqrt());
    // From the screen's right, towards the viewer and up, to the figure's own
    // right, forwards and up.
    let own =
        |[right, near, up]: [f64; 3]| [near * sin - right * cos, right * sin + near * cos, up];
    let start = own([across, -up * rise, up * level]);
    let ray = own([0.0, level, rise]);
    let from: [f64; 3] = std::array::from_fn(|axis| (start[axis] - middle[axis]) / radii[axis]);
    let along: [f64; 3] = std::array::from_fn(|axis| ray[axis] / radii[axis]);
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (a, b, c) = (dot(along, along), dot(from, along), dot(from, from) - 1.0);
    let root = b * b - a * c;
    if root < 0.0 {
        return None;
    }
    let near = (root.sqrt() - b) / a;
    let normal: [f64; 3] =
        std::array::from_fn(|axis| (from[axis] + near * along[axis]) / radii[axis]);
    let lamp = own([-0.55, 0.45, 0.7]);
    let lit = dot(normal, lamp) / dot(normal, normal).sqrt();
    Some((near, 0.95 + 0.75 * (lit - 0.4)))
}
