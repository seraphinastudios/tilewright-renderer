// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Puts a figure together from layers, with dyes, into one ordinary picture.
//! Whole numbers only, so every machine makes the same bytes. See
//! `docs/FIGURES.md`.

use crate::{DEFAULT_MAXIMUM_RESOURCE_BYTES, Texels};
use std::fmt;

/// Most layers one figure may have.
pub const MAXIMUM_FIGURE_LAYERS: usize = 24;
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

/// Added to the rank of a texel at least half solid, above every depth.
const SOLID: i16 = 1_024;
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
}

impl Dye {
    /// The dyed colour for every lightness of the art. Lightness 128 is the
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
        for (lightness, entry) in (0_u32..).zip(&mut ramp) {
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

/// A figure to put together: some frames that share one box.
#[derive(Clone, Copy)]
pub struct Figure<'a> {
    /// The width and height of every frame.
    pub frame: [u32; 2],
    pub frames: u32,
    /// Of layers equally near at a pixel, the last listed shows.
    pub layers: &'a [FigureLayer<'a>],
    /// The RGBA8 colour of a one-pixel outline around each frame's figure.
    pub outline: Option<[u8; 4]>,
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

/// Puts a figure together: at each pixel the nearest layer shows, dyed. A
/// texel less than half solid never covers one at least half solid, and a
/// pixel is as solid as the most solid texel there, so soft edges between
/// layers leave no holes.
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
    for (index, layer) in figure.layers.iter().enumerate() {
        if !fits(layer, figure) {
            return Err(FigureError::InvalidLayer(index));
        }
    }
    let mut canvas = Canvas {
        width: width as usize,
        frame_width: frame_width as usize,
        pixels: vec![0; count * 4],
        ranks: vec![i16::MIN; count],
        winners: vec![NO_LAYER; count],
    };
    for (index, layer) in (0_u8..).zip(figure.layers) {
        canvas.draw(index, layer)?;
    }
    if let Some(outline) = figure.outline {
        canvas.outline(outline);
    }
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
    /// How near the texel shown at each pixel is.
    ranks: Vec<i16>,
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
                    if alpha == 0 {
                        continue;
                    }
                    let (area, depth) = guide.map_or((0, FEET_DEPTH), |guide| {
                        (guide[column * 4], guide[column * 4 + 1])
                    });
                    if usize::from(area) > DYE_AREAS {
                        return Err(FigureError::UnknownArea {
                            layer: usize::from(index),
                            area,
                        });
                    }
                    out[3] = out[3].max(alpha);
                    let solid = if alpha >= 128 { SOLID } else { 0 };
                    let nearness = i16::from(depth) + layer.lift + solid;
                    if nearness < *rank {
                        continue;
                    }
                    *rank = nearness;
                    *winner = index;
                    let ramp = usize::from(area)
                        .checked_sub(1)
                        .and_then(|area| ramps[area].as_ref());
                    match ramp {
                        Some(ramp) => out[..3].copy_from_slice(&ramp[lightness(texel)]),
                        None => out[..3].copy_from_slice(&texel[..3]),
                    }
                }
            }
        }
        Ok(())
    }

    /// Colours every clear pixel beside, above or below one that shows, never
    /// across the edge of a frame.
    fn outline(&mut self, color: [u8; 4]) {
        let shows = |winner: Option<&u8>| winner.is_some_and(|winner| *winner < OUTLINE_LAYER);
        for index in 0..self.winners.len() {
            if self.winners[index] != NO_LAYER {
                continue;
            }
            let column = index % self.frame_width;
            let winners = &self.winners;
            if (column > 0 && shows(winners.get(index - 1)))
                || (column + 1 < self.frame_width && shows(winners.get(index + 1)))
                || (index >= self.width && shows(winners.get(index - self.width)))
                || shows(winners.get(index + self.width))
            {
                self.winners[index] = OUTLINE_LAYER;
                self.pixels[index * 4..index * 4 + 4].copy_from_slice(&color);
            }
        }
    }
}

/// How light a texel is, from 0 to 255.
fn lightness(texel: &[u8]) -> usize {
    (usize::from(texel[0]) * 77 + usize::from(texel[1]) * 150 + usize::from(texel[2]) * 29) >> 8
}
