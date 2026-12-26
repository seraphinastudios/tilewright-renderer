// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Puts a figure together from layers, with dyes, into one ordinary picture.
//! Whole numbers only, so every machine makes the same bytes. See
//! `docs/FIGURES.md`.

use crate::{DEFAULT_MAXIMUM_RESOURCE_BYTES, Texels};
use std::{fmt, ops::Range};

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

/// More than depths, lifts and layers make together, so that an opaque texel
/// ranks above every clear one.
const OPAQUE: i32 = 1 << 20;
/// How many layers may be equally near: [`MAXIMUM_FIGURE_LAYERS`].
const NEARNESS_STEP: i32 = 32;
/// Widest picture, all frames together: more than devices accept, and little
/// enough that the texels of one row need little memory.
const MAXIMUM_WIDTH: u32 = 32_768;
/// The whole of a pixel, which layers share by weight.
const WHOLE: u32 = 1 << 16;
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
    /// A shade of what each pixel of the line touches: this many 256ths, from 1
    /// to 255, of the mean colour of the figure beside, above and below. A small
    /// number gives a dark line.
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
    /// A line around each frame's figure. It lies under a soft edge, and is as
    /// solid as the most solid pixel it touches.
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
    /// The index of the layer that gives most to each pixel, [`OUTLINE_LAYER`]
    /// where the line gives more than all layers together, or [`NO_LAYER`] where
    /// nothing shows.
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
    /// The picture would not fit one resource, or is wider than 32,768 pixels.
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

/// Puts a figure together: at each pixel the layers, dyed, lie over each other
/// from the farthest to the nearest. Clear pixels take the colour of what shows
/// beside them, for sampling between texels.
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
        .filter(|width| *width <= MAXIMUM_WIDTH)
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
        winners: vec![NO_LAYER; count],
    };
    canvas.draw(figure.layers)?;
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

/// A layer's sheets as pixels, and the ramp of each dye area that is dyed.
struct Sheets<'a> {
    color: &'a [[u8; 4]],
    guide: Option<&'a [[u8; 4]]>,
    ramps: [Option<[[u8; 3]; 256]>; DYE_AREAS],
}

impl<'a> Sheets<'a> {
    fn new(layer: &FigureLayer<'a>) -> Self {
        Self {
            color: layer.color.pixels().as_chunks().0,
            guide: layer.guide.map(|guide| guide.pixels().as_chunks().0),
            ramps: layer.dyes.map(|dye| dye.map(Dye::ramp)),
        }
    }

    /// A texel, dyed.
    fn texel(&self, at: usize) -> [u8; 4] {
        let texel = self.color[at];
        let [red, green, blue] = self
            .guide
            .and_then(|guide| usize::from(guide[at][0]).checked_sub(1))
            .and_then(|area| self.ramps.get(area)?.as_ref())
            .map_or([texel[0], texel[1], texel[2]], |ramp| {
                ramp[lightness(texel)]
            });
        [red, green, blue, texel[3]]
    }
}

/// A texel neither clear nor opaque: its place in the row, then how near it is,
/// the nearest first. One number, because that sorts faster than two.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct Soft(u64);

impl Soft {
    /// No two texels in one place are equally near.
    fn new(column: usize, nearness: i32) -> Self {
        Self((column as u64) << 32 | u64::from((OPAQUE - nearness).cast_unsigned()))
    }

    fn column(self) -> usize {
        (self.0 >> 32) as usize
    }

    #[allow(clippy::cast_possible_truncation)]
    fn nearness(self) -> i32 {
        OPAQUE - (self.0 as u32).cast_signed()
    }
}

/// The layer that a nearness names: its place in the list is the last thing
/// that orders texels.
fn layer_of(nearness: i32) -> u8 {
    byte(nearness.rem_euclid(NEARNESS_STEP).cast_unsigned())
}

struct Canvas {
    width: usize,
    frame_width: usize,
    pixels: Vec<u8>,
    winners: Vec<u8>,
}

impl Canvas {
    fn draw(&mut self, layers: &[FigureLayer<'_>]) -> Result<(), FigureError> {
        let sheets: Vec<_> = layers.iter().map(Sheets::new).collect();
        // For one row at a time: how near the texel kept for each pixel is, the
        // soft ones to lay over it, and for each frame and layer the texel that
        // would lie in the row's first pixel. That may be before the sheet.
        let mut nearest = vec![i32::MIN; self.width];
        let mut soft = Vec::new();
        let mut origins = vec![0_usize; self.width / self.frame_width * layers.len()];
        for (row, start) in (0..self.winners.len()).step_by(self.width).enumerate() {
            nearest.fill(i32::MIN);
            soft.clear();
            for (index, (layer, sheets)) in layers.iter().zip(&sheets).enumerate() {
                for (frame, part) in layer.parts.iter().enumerate() {
                    let Some(part) = part else { continue };
                    let [left, top] = part.source.map(|value| value as usize);
                    let [columns, rows] = part.size.map(|value| value as usize);
                    let [x, y] = part.at.map(|value| value as usize);
                    let Some(down) = row.checked_sub(y).filter(|down| *down < rows) else {
                        continue;
                    };
                    let from = (top + down) * layer.color.width() as usize + left;
                    let first = frame * self.frame_width + x;
                    origins[frame * layers.len() + index] = from.wrapping_sub(first);
                    let art = &sheets.color[from..from + columns];
                    let near = (first, &mut nearest[first..first + columns], &mut soft);
                    let ranked = match sheets.guide {
                        Some(guide) => {
                            rank(index, layer.lift, art, &guide[from..from + columns], near)
                        }
                        None => rank(index, layer.lift, art, &[[0, FEET_DEPTH, 0, 0]], near),
                    };
                    ranked.map_err(|area| FigureError::UnknownArea { layer: index, area })?;
                }
            }
            let texel = |origins: &[usize], column: usize, nearness: i32| {
                let layer = layer_of(nearness);
                let origin = origins[usize::from(layer)];
                let sheets = &sheets[usize::from(layer)];
                (layer, sheets.texel(origin.wrapping_add(column)))
            };
            let pixels = &mut self.pixels.as_chunks_mut().0[start..start + self.width];
            let winners = &mut self.winners[start..start + self.width];
            let shown = nearest.iter().zip(&mut *pixels).zip(&mut *winners);
            let mut shown = shown.enumerate();
            for origins in origins.chunks_exact(layers.len().max(1)) {
                for (column, ((nearness, pixel), winner)) in shown.by_ref().take(self.frame_width) {
                    if *nearness == i32::MIN {
                        continue;
                    }
                    let layer;
                    (layer, *pixel) = texel(origins, column, *nearness);
                    if pixel[3] > 0 {
                        *winner = layer;
                    }
                }
            }
            // Behind an opaque texel nothing shows.
            soft.retain(|texel| texel.nearness() + OPAQUE > nearest[texel.column()]);
            soft.sort_unstable();
            for texels in soft.chunk_by(|one, next| one.column() == next.column()) {
                let column = texels[0].column();
                let below = (winners[column], pixels[column]);
                let origins = &origins[column / self.frame_width * layers.len()..];
                let texels = texels
                    .iter()
                    .map(|soft| texel(origins, column, soft.nearness()));
                (winners[column], pixels[column]) = blend(texels.chain([below]));
            }
        }
        Ok(())
    }

    /// For every frame of every row, its first pixel and the columns that show
    /// something or lie beside, above or below. Past them there is nothing to
    /// draw around.
    fn around(&self) -> impl Iterator<Item = (usize, Range<usize>)> + use<> {
        let frames = self.width / self.frame_width;
        let shown: Vec<_> = self
            .winners
            .chunks_exact(self.frame_width)
            .map(|row| {
                let shows = |winner: &u8| *winner != NO_LAYER;
                let first = row.iter().position(shows)?;
                Some((first, row.iter().rposition(shows)? + 1))
            })
            .collect();
        let frame_width = self.frame_width;
        (0..shown.len()).filter_map(move |row| {
            // The same frame in the rows above and below.
            let near = [row.checked_sub(frames), Some(row), Some(row + frames)];
            let (first, end) = near
                .into_iter()
                .filter_map(|row| *shown.get(row?)?)
                .reduce(|one, other| (one.0.min(other.0), one.1.max(other.1)))?;
            let columns = first.saturating_sub(1)..frame_width.min(end + 1);
            Some((row * frame_width, columns))
        })
    }

    /// Draws the line, never across the edge of a frame: where a pixel touches a
    /// more solid one beside, above or below, the line fills it up to that one's
    /// alpha, under what shows there.
    fn outline(&mut self, outline: Outline) {
        // The line touches the figure, not itself.
        let figure = self.pixels.clone();
        let alpha = |index: usize| figure.get(index * 4 + 3).copied().unwrap_or(0);
        let pixels = self
            .around()
            .flat_map(|(start, columns)| columns.map(move |column| (start + column, column)));
        for (index, column) in pixels {
            let own = alpha(index);
            if own == u8::MAX {
                continue;
            }
            let near = [
                (column > 0).then(|| index - 1),
                (column + 1 < self.frame_width).then_some(index + 1),
                index.checked_sub(self.width),
                Some(index + self.width),
            ]
            .map(|near| near.filter(|near| alpha(*near) > 0));
            let solid = near.into_iter().flatten().map(alpha).max().unwrap_or(0);
            if solid <= own {
                continue;
            }
            let [red, green, blue, strength] = match outline {
                Outline::Color(color) => color,
                Outline::Shade(share) => {
                    let [red, green, blue] =
                        mean(&figure, near.into_iter().flatten(), share.into());
                    [red, green, blue, 255]
                }
            };
            let [own, solid] = [own, solid].map(u32::from);
            // In 255ths of a 255th.
            let line = (solid - own) * u32::from(strength);
            let both = own * 255 + line;
            // Too faint to show at all.
            if both < 128 {
                continue;
            }
            if line > own * 255 {
                self.winners[index] = OUTLINE_LAYER;
            }
            let pixel = &mut self.pixels[index * 4..index * 4 + 4];
            for (channel, line_channel) in pixel.iter_mut().zip([red, green, blue]) {
                *channel = byte(
                    (u32::from(*channel) * own * 255 + u32::from(line_channel) * line + both / 2)
                        / both,
                );
            }
            pixel[3] = byte((both + 127) / 255);
        }
    }

    /// Gives every clear pixel that touches the figure or its line, also at a
    /// corner, the mean colour of what it touches, the line alone if any, because
    /// smooth sampling mixes it into the edge.
    fn surround(&mut self) {
        for (start, columns) in self.around() {
            let end = start + self.frame_width;
            for index in start + columns.start..start + columns.end {
                if self.winners[index] != NO_LAYER {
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
                if beside.clone().next().is_none() {
                    continue;
                }
                let line = |near: &usize| self.winners[*near] == OUTLINE_LAYER;
                let color = if beside.clone().any(|near| line(&near)) {
                    mean(&self.pixels, beside.filter(line), 256)
                } else {
                    mean(&self.pixels, beside, 256)
                };
                self.pixels[index * 4..index * 4 + 3].copy_from_slice(&color);
            }
        }
    }
}

/// Ranks a row of one layer's texels: keeps how near the opaque ones and the
/// colours of clear ones are where they are the nearest, and gathers the soft
/// ones. `guide` is a row as long, or one texel for all. Fails with an unknown
/// dye area.
fn rank(
    index: usize,
    lift: i16,
    art: &[[u8; 4]],
    guide: &[[u8; 4]],
    (first, nearest, soft): (usize, &mut [i32], &mut Vec<Soft>),
) -> Result<(), u8> {
    let guide = guide.iter().cycle();
    for (column, ((texel, nearest), [area, depth, ..])) in
        (first..).zip(art.iter().zip(nearest).zip(guide))
    {
        if *texel == [0; 4] {
            continue;
        }
        let alpha = texel[3];
        if usize::from(*area) > DYE_AREAS && alpha > 0 {
            return Err(*area);
        }
        // Of equally near layers the last listed is nearer.
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let nearness = (i32::from(*depth) + i32::from(lift)) * NEARNESS_STEP + index as i32;
        match alpha {
            0 => *nearest = nearness.max(*nearest),
            u8::MAX => *nearest = (nearness + OPAQUE).max(*nearest),
            _ => soft.push(Soft::new(column, nearness)),
        }
    }
    Ok(())
}

/// Lays texels over each other, the nearest first and the last opaque or clear.
/// Returns the layer that gives most, and the pixel.
fn blend(texels: impl Iterator<Item = (u8, [u8; 4])>) -> (u8, [u8; 4]) {
    // How much of the pixel is still free, and the sums of what lies there.
    let mut free = WHOLE;
    let mut sums = [0_u32; 3];
    let mut most = (0, NO_LAYER);
    for (layer, color) in texels {
        if free == 0 {
            break;
        }
        let share = (free * u32::from(color[3]) + 127) / 255;
        free -= share;
        for (sum, channel) in sums.iter_mut().zip(color) {
            *sum += share * u32::from(channel);
        }
        if share > most.0 {
            most = (share, layer);
        }
    }
    let taken = WHOLE - free;
    let [red, green, blue] = sums.map(|sum| byte((sum + taken / 2) / taken));
    let alpha = byte((taken * 255 + WHOLE / 2) / WHOLE);
    (most.1, [red, green, blue, alpha])
}

/// `share`/256 of the mean colour of some pixels, each counted by its alpha.
fn mean(pixels: &[u8], near: impl Iterator<Item = usize>, share: u32) -> [u8; 3] {
    let mut weights = 0;
    let mut sums = [0_u32; 3];
    for index in near {
        let weight = u32::from(pixels[index * 4 + 3]);
        weights += weight;
        for (sum, channel) in sums.iter_mut().zip(&pixels[index * 4..]) {
            *sum += u32::from(*channel) * weight;
        }
    }
    let whole = (weights * 256).max(1);
    sums.map(|sum| byte((sum * share + whole / 2) / whole))
}

fn byte(value: u32) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// How light a texel is, from 0 to 255.
fn lightness(texel: [u8; 4]) -> usize {
    (usize::from(texel[0]) * 77 + usize::from(texel[1]) * 150 + usize::from(texel[2]) * 29) >> 8
}
