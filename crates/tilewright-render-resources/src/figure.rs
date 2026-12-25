// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Puts a figure together from layers, with dyes, into one ordinary picture.
//! Whole numbers only, so every machine makes the same bytes. See
//! `docs/FIGURES.md`.

use crate::{DEFAULT_MAXIMUM_RESOURCE_BYTES, Texels};
use std::fmt;

/// Most layers one figure may have.
pub const MAXIMUM_FIGURE_LAYERS: usize = 32;
/// Dye areas one layer may mark.
pub const DYE_AREAS: usize = 4;
/// Furthest [`FigureLayer::lift`] may move a layer nearer or farther.
pub const MAXIMUM_LAYER_LIFT: i16 = 255;
/// The depth of a layer without a guide sheet, and of a figure's feet.
pub const FEET_DEPTH: u8 = 128;
/// [`ComposedFigure::winners`] where no layer shows.
pub const NO_LAYER: u8 = 255;
/// [`ComposedFigure::winners`] on the outline.
pub const OUTLINE_LAYER: u8 = 254;

/// Texels at least this solid make up the figure and get its line; the rest is
/// its soft edge.
const SOLID: u8 = 128;
/// More than depths and lifts differ, so that solidity ranks above both.
const RANK_STEP: i32 = 1_024;
/// The rank from which on a texel is solid.
const SOLID_RANK: i32 = SOLID as i32 * RANK_STEP - RANK_STEP / 2;
/// Dyes are kept between these, so that black still has shadows to show and
/// white still has lights.
const DARKEST_DYE: u8 = 36;
const LIGHTEST_DYE: u8 = 232;

/// What a dye area is made of: how deep its shadows and how strong its
/// lights are once dyed.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DyeMaterial {
    /// Soft shadows and lights.
    #[default]
    Cloth,
    /// Weak lights.
    Leather,
    /// Deep shadows and strong lights.
    Metal,
}

impl DyeMaterial {
    /// The share of the colour left in black shadow, and the share of white
    /// in full light, in 1/256.
    const fn shadow_and_light(self) -> (u32, u32) {
        match self {
            Self::Cloth => (48, 128),
            Self::Leather => (40, 72),
            Self::Metal => (16, 232),
        }
    }
}

/// The colour one area is dyed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Dye {
    pub color: [u8; 3],
    pub material: DyeMaterial,
    /// The lightness of the art where it is plainly lit, from 1 to 255. That
    /// art becomes the dye itself. [`Dye::LEVEL`] unless the art is drawn
    /// darker or lighter.
    pub level: u8,
}

impl Dye {
    /// The usual [`level`](Self::level).
    pub const LEVEL: u8 = 128;

    /// The dyed colour for every lightness of the art. Lightness `level` is the
    /// dye itself; darker art goes towards black, lighter towards white.
    #[must_use]
    pub fn ramp(self) -> [[u8; 3]; 256] {
        let (shadow, light) = self.material.shadow_and_light();
        let brightest = self.color.into_iter().max().unwrap_or(0);
        let darkest = self.color.into_iter().min().unwrap_or(0);
        let raise = DARKEST_DYE.saturating_sub(brightest);
        let lower = darkest.saturating_sub(LIGHTEST_DYE);
        let color = self.color.map(|channel| u32::from(channel + raise - lower));
        let mut ramp = [[0; 3]; 256];
        let level = u32::from(self.level.max(1));
        for (lightness, entry) in (0_u32..).zip(&mut ramp) {
            // As light as the same art would be at the usual level.
            let lightness = ((lightness * 128 + level / 2) / level).min(255);
            *entry = color.map(|channel| {
                let value = if lightness < 128 {
                    let share = shadow * 128 + lightness * (256 - shadow);
                    (channel * share + (1 << 14)) >> 15
                } else {
                    let share = light * (lightness - 128);
                    channel + ((255 - channel) * share + 128 * 127) / (256 * 127)
                };
                u8::try_from(value).unwrap_or(u8::MAX)
            });
        }
        ramp
    }
}

/// Where one layer's art for one frame lies in its sheet, and where it goes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FigurePart {
    /// Top left texel in the sheet.
    pub source: [u32; 2],
    pub size: [u32; 2],
    /// Top left pixel in the frame. The part must fit inside the frame.
    pub at: [u32; 2],
}

/// One layer: a body, or something on it.
#[derive(Clone, Copy)]
pub struct FigureLayer<'a> {
    /// Unpremultiplied RGBA8 art.
    pub color: &'a dyn Texels,
    /// A sheet of the same size: red is the dye area (0 for none, 1 to 4),
    /// green the depth (larger is nearer). Without one the layer has no dye
    /// areas and lies at [`FEET_DEPTH`].
    pub guide: Option<&'a dyn Texels>,
    /// Added to the layer's depth, at most [`MAXIMUM_LAYER_LIFT`] either way.
    pub lift: i16,
    /// The dye of each area; `None` leaves the area as drawn.
    pub dyes: [Option<Dye>; DYE_AREAS],
    /// One entry a frame; `None` where the layer does not show.
    pub parts: &'a [Option<FigurePart>],
}

/// The line around a figure, one pixel wide.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outline {
    /// One RGBA8 colour.
    Color([u8; 4]),
    /// Solid, in a shade of what each pixel of the line touches: this many
    /// 256ths, from 1 to 255, of the mean of the pixels at least half solid
    /// beside, above and below. A small number gives a dark line.
    Shade(u8),
}

/// A figure to put together: some frames that share one box.
#[derive(Clone, Copy)]
pub struct Figure<'a> {
    /// The width and height of every frame.
    pub frame: [u32; 2],
    pub frames: u32,
    /// Of layers equally near at a pixel, the last listed shows.
    pub layers: &'a [FigureLayer<'a>],
    /// The RGBA8 colour of a one-pixel outline around what is at least half
    /// solid of each frame's figure. A soft edge lies over the line.
    pub outline: Option<Outline>,
}

/// The frames of a figure side by side, from left to right.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ComposedFigure {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    winners: Vec<u8>,
}

impl ComposedFigure {
    /// The index of the layer that shows at each pixel, [`OUTLINE_LAYER`] or
    /// [`NO_LAYER`].
    #[must_use]
    pub fn winners(&self) -> &[u8] {
        &self.winners
    }
}

impl Texels for ComposedFigure {
    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// Why a figure cannot be put together.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FigureError {
    /// A frame has no pixels, or there are no frames.
    Empty,
    /// More than [`MAXIMUM_FIGURE_LAYERS`] layers.
    TooManyLayers,
    /// The picture would not fit one resource.
    TooLarge,
    /// An [`Outline::Shade`] of 0.
    InvalidShade,
    /// This layer's parts do not match the frames or lie outside their sheet
    /// or frame, its guide differs in size, or its lift is out of range.
    InvalidLayer(usize),
    /// This layer's guide marks an area above [`DYE_AREAS`], as a sheet
    /// decoded with colour correction does.
    UnknownArea { layer: usize, area: u8 },
}

impl fmt::Display for FigureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => formatter.write_str("the figure has no pixels"),
            Self::TooManyLayers => {
                write!(
                    formatter,
                    "a figure has at most {MAXIMUM_FIGURE_LAYERS} layers"
                )
            }
            Self::TooLarge => formatter.write_str("the figure exceeds one texture"),
            Self::InvalidShade => formatter.write_str("an outline's shade is 1 to 255"),
            Self::InvalidLayer(layer) => write!(
                formatter,
                "layer {layer} does not fit its sheets, frames or lift"
            ),
            Self::UnknownArea { layer, area } => {
                write!(formatter, "the guide of layer {layer} marks area {area}")
            }
        }
    }
}

impl std::error::Error for FigureError {}

/// Puts a figure together: at each pixel the nearest layer at least half solid
/// shows, dyed. Without one the most solid texel shows, and the nearest of
/// equally solid ones. A pixel is as solid as the most solid texel there, so
/// soft edges between layers leave no holes. Clear pixels take the colour of
/// what shows beside them, for sampling between texels.
///
/// # Errors
/// Returns a [`FigureError`] for a figure that is empty, too large or holds
/// an invalid layer.
pub fn compose_figure(figure: &Figure<'_>) -> Result<ComposedFigure, FigureError> {
    let [frame_width, height] = figure.frame;
    if frame_width == 0 || height == 0 || figure.frames == 0 {
        return Err(FigureError::Empty);
    }
    if figure.layers.len() > MAXIMUM_FIGURE_LAYERS {
        return Err(FigureError::TooManyLayers);
    }
    let width = frame_width
        .checked_mul(figure.frames)
        .ok_or(FigureError::TooLarge)?;
    // The ATX1 envelope of a texture adds 12 bytes.
    let count = usize::try_from(u64::from(width) * u64::from(height))
        .ok()
        .filter(|count| *count <= (DEFAULT_MAXIMUM_RESOURCE_BYTES - 12) / 4)
        .ok_or(FigureError::TooLarge)?;
    if figure.outline == Some(Outline::Shade(0)) {
        return Err(FigureError::InvalidShade);
    }
    for (index, layer) in figure.layers.iter().enumerate() {
        if !fits(layer, figure) {
            return Err(FigureError::InvalidLayer(index));
        }
    }
    let mut canvas = Canvas {
        width: width as usize,
        frame_width: frame_width as usize,
        pixels: vec![0; count * 4],
        ranks: vec![i32::MIN; count],
        winners: vec![NO_LAYER; count],
    };
    for (index, layer) in (0_u8..).zip(figure.layers) {
        canvas.draw(index, layer)?;
    }
    if let Some(outline) = figure.outline {
        canvas.outline(outline);
    }
    canvas.surround();
    Ok(ComposedFigure {
        width,
        height,
        pixels: canvas.pixels,
        winners: canvas.winners,
    })
}

fn fits(layer: &FigureLayer<'_>, figure: &Figure<'_>) -> bool {
    let sheet = [layer.color.width(), layer.color.height()];
    let whole = |sheet: &dyn Texels| {
        u64::try_from(sheet.pixels().len()).ok()
            == (u64::from(sheet.width()) * u64::from(sheet.height())).checked_mul(4)
    };
    let inside = |start: [u32; 2], size: [u32; 2], bounds: [u32; 2]| {
        (0..2).all(|axis| {
            start[axis]
                .checked_add(size[axis])
                .is_some_and(|end| end <= bounds[axis])
        })
    };
    whole(layer.color)
        && layer
            .guide
            .is_none_or(|guide| [guide.width(), guide.height()] == sheet && whole(guide))
        && (-MAXIMUM_LAYER_LIFT..=MAXIMUM_LAYER_LIFT).contains(&layer.lift)
        && u32::try_from(layer.parts.len()) == Ok(figure.frames)
        && layer.parts.iter().flatten().all(|part| {
            inside(part.source, part.size, sheet) && inside(part.at, part.size, figure.frame)
        })
}

struct Canvas {
    width: usize,
    frame_width: usize,
    pixels: Vec<u8>,
    /// How solid the texel shown at each pixel is, then how near.
    ranks: Vec<i32>,
    winners: Vec<u8>,
}

impl Canvas {
    fn draw(&mut self, index: u8, layer: &FigureLayer<'_>) -> Result<(), FigureError> {
        let ramps = layer.dyes.map(|dye| dye.map(Dye::ramp));
        let sheet_width = layer.color.width() as usize;
        for (frame, part) in layer.parts.iter().enumerate() {
            let Some(part) = part else { continue };
            let [left, top] = part.source.map(|value| value as usize);
            let [columns, rows] = part.size.map(|value| value as usize);
            let [x, y] = part.at.map(|value| value as usize);
            for row in 0..rows {
                let from = (top + row) * sheet_width + left;
                let to = (y + row) * self.width + frame * self.frame_width + x;
                let color = &layer.color.pixels()[from * 4..(from + columns) * 4];
                let guide = layer
                    .guide
                    .map(|guide| &guide.pixels()[from * 4..(from + columns) * 4]);
                let out = self.pixels[to * 4..(to + columns) * 4].chunks_exact_mut(4);
                let near = self.ranks[to..to + columns]
                    .iter_mut()
                    .zip(&mut self.winners[to..to + columns]);
                for (column, ((texel, out), (rank, winner))) in
                    color.chunks_exact(4).zip(out).zip(near).enumerate()
                {
                    let alpha = texel[3];
                    if texel == [0; 4] {
                        continue;
                    }
                    let (area, depth) = guide.map_or((0, FEET_DEPTH), |guide| {
                        (guide[column * 4], guide[column * 4 + 1])
                    });
                    if usize::from(area) > DYE_AREAS && alpha > 0 {
                        return Err(FigureError::UnknownArea {
                            layer: usize::from(index),
                            area,
                        });
                    }
                    out[3] = out[3].max(alpha);
                    let solidity = i32::from(alpha.min(SOLID)) * RANK_STEP;
                    let nearness = solidity + i32::from(depth) + i32::from(layer.lift);
                    if nearness < *rank {
                        continue;
                    }
                    *rank = nearness;
                    if alpha > 0 {
                        *winner = index;
                    }
                    let ramp = usize::from(area)
                        .checked_sub(1)
                        .and_then(|area| ramps.get(area)?.as_ref());
                    match ramp {
                        Some(ramp) => out[..3].copy_from_slice(&ramp[lightness(texel)]),
                        None => out[..3].copy_from_slice(&texel[..3]),
                    }
                }
            }
        }
        Ok(())
    }

    /// Draws a line on every pixel beside, above or below a solid one, never
    /// across the edge of a frame. What shows there faintly lies over the line.
    fn outline(&mut self, outline: Outline) {
        let solid = |rank: Option<&i32>| rank.is_some_and(|rank| *rank >= SOLID_RANK);
        for index in 0..self.ranks.len() {
            if solid(self.ranks.get(index)) {
                continue;
            }
            let column = index % self.frame_width;
            let near = [
                (column > 0).then(|| index - 1),
                (column + 1 < self.frame_width).then_some(index + 1),
                index.checked_sub(self.width),
                Some(index + self.width),
            ]
            .map(|near| near.filter(|near| solid(self.ranks.get(*near))));
            if near == [None; 4] {
                continue;
            }
            let line = match outline {
                Outline::Color(color) => color,
                Outline::Shade(share) => {
                    let [red, green, blue] = self.mean(near.into_iter().flatten(), share.into());
                    [red, green, blue, 255]
                }
            };
            self.winners[index] = OUTLINE_LAYER;
            let pixel = &mut self.pixels[index * 4..index * 4 + 4];
            pixel.copy_from_slice(&over([pixel[0], pixel[1], pixel[2], pixel[3]], line));
        }
    }

    /// Gives every clear pixel that touches the figure or its line, also at a
    /// corner, the mean colour of what it touches, the line first, because
    /// smooth sampling mixes it into the edge.
    fn surround(&mut self) {
        // Whether anything shows in the three pixels of a column.
        let shows = |winners: &[u8], index: usize| {
            [
                index.checked_sub(self.width),
                Some(index),
                Some(index + self.width),
            ]
            .into_iter()
            .flatten()
            .any(|index| winners.get(index).is_some_and(|winner| *winner != NO_LAYER))
        };
        for start in (0..self.winners.len()).step_by(self.frame_width) {
            let end = start + self.frame_width;
            let mut columns = [false, false, shows(&self.winners, start)];
            for index in start..end {
                columns = [
                    columns[1],
                    columns[2],
                    index + 1 < end && shows(&self.winners, index + 1),
                ];
                if self.winners[index] != NO_LAYER || columns == [false; 3] {
                    continue;
                }
                let row = start.max(index.saturating_sub(1))..end.min(index + 2);
                let beside = [
                    row.start
                        .checked_sub(self.width)
                        .map(|start| start..row.end - self.width),
                    Some(row.clone()),
                    Some(row.start + self.width..row.end + self.width),
                ]
                .into_iter()
                .flatten()
                .flatten()
                .filter(|near| {
                    self.winners
                        .get(*near)
                        .is_some_and(|winner| *winner != NO_LAYER)
                });
                let line = |near: &usize| self.winners[*near] == OUTLINE_LAYER;
                let color = if beside.clone().any(|near| line(&near)) {
                    self.mean(beside.filter(line), 256)
                } else {
                    self.mean(beside, 256)
                };
                self.pixels[index * 4..index * 4 + 3].copy_from_slice(&color);
            }
        }
    }

    /// `share`/256 of the mean colour of some pixels.
    fn mean(&self, near: impl Iterator<Item = usize>, share: u32) -> [u8; 3] {
        let mut count = 0;
        let mut sums = [0_u32; 3];
        for index in near {
            count += 1;
            for (sum, channel) in sums.iter_mut().zip(&self.pixels[index * 4..]) {
                *sum += u32::from(*channel);
            }
        }
        let whole = (count * 256).max(1);
        sums.map(|sum| u8::try_from((sum * share + whole / 2) / whole).unwrap_or(u8::MAX))
    }
}

/// One unpremultiplied colour over another.
fn over(front: [u8; 4], back: [u8; 4]) -> [u8; 4] {
    if front[3] == 0 {
        return back;
    }
    let near = u32::from(front[3]) * 255;
    let far = u32::from(back[3]) * (255 - u32::from(front[3]));
    let both = near + far;
    let mix = |channel: usize| {
        (u32::from(front[channel]) * near + u32::from(back[channel]) * far + both / 2) / both
    };
    [mix(0), mix(1), mix(2), (both + 127) / 255].map(|value| u8::try_from(value).unwrap_or(u8::MAX))
}

/// How light a texel is, from 0 to 255.
fn lightness(texel: &[u8]) -> usize {
    (usize::from(texel[0]) * 77 + usize::from(texel[1]) * 150 + usize::from(texel[2]) * 29) >> 8
}
