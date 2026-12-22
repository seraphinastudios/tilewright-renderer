// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use std::{collections::HashMap, ops::Range, sync::Arc};

use sha2::{Digest, Sha256};
use swash::{
    FontRef,
    scale::{
        Render, Source,
        image::{Content, Image as SwashImage},
    },
    zeno::{Command, Format, PathData as _, Vector},
};
use tilewright_scene::{Digest256, Quad, ResourceId, SemanticId, TextureRect};

use super::{TextError, TextSystem, UnicodeLayout};
use crate::{
    UiDisplayList, UiError, UiLimits, UiPaint, UiPrimitive, UiRect, UiTexture, UiViewport, builtin,
    compile::clipped_quad,
};

/// Immutable ATX1 atlas bytes, ready for a bounded `ResourceProvider`.
#[derive(Clone, Debug)]
pub struct UnicodeTexture {
    pub identity: UiTexture,
    pub bytes: Arc<[u8]>,
}

#[derive(Clone, Debug, Default)]
pub struct CompiledUnicodeUi {
    pub quads: Vec<Quad>,
    pub layouts: Vec<(usize, UnicodeLayout)>,
    pub resources: Vec<UnicodeTexture>,
    pub unsupported: Vec<(usize, Range<usize>)>,
}

/// Exact raster identity: pack font, glyph, physical size, horizontal
/// quarter-pixel phase and variation coordinates.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct GlyphKey {
    font: u16,
    glyph: u16,
    size_bits: u32,
    x_phase: u8,
    coords: Arc<[i16]>,
}

/// Splits a physical coordinate into a whole pixel and a quarter-pixel phase,
/// rounding to the nearest quarter with halves away from zero.
#[allow(clippy::cast_possible_truncation)] // Callers bound positions to 2^24.
fn quarter_pixel(position: f32) -> (i32, u8) {
    let quarters = (position * 4.0).round() as i32;
    (quarters.div_euclid(4), quarters.rem_euclid(4) as u8)
}

#[allow(clippy::large_enum_variant)] // Few, and gone once the text is laid out.
enum PendingQuad {
    Solid(Quad),
    Image(ImageQuad),
}

struct ImageQuad {
    bounds: UiRect,
    clip: Option<UiRect>,
    paint: UiPaint,
    part: usize,
    frame: TextureRect,
}

impl TextSystem {
    /// Compiles the shared UI display list using advanced Unicode shaping.
    /// `builtin::FONT_ID` selects the explicitly supplied pack's primary role.
    /// All other font IDs are rejected. Text is not pickable.
    ///
    /// `first_resource` reserves one atlas ID, distinct from `solid` and World
    /// resources. A text engine owns that resource's monotonically increasing
    /// revisions for its lifetime. Caller must retire it before reusing the ID
    /// with another engine. Unchanged atlas bytes reuse their exact identity:
    /// an atlas whose bytes equal the last atlas this engine returned for the same
    /// ID keeps that revision, whatever other IDs were compiled in between.
    /// The engine remembers a small fixed number of recently used IDs; a
    /// forgotten ID, or any ID after `clear_cache`, gets a new revision.
    ///
    /// # Errors
    /// Returns no partial frame on invalid input, missing role, exceeded budgets,
    /// atlas overflow or raster failure. Missing glyph coverage is diagnostic.
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    pub fn compile(
        &mut self,
        viewport: UiViewport,
        list: UiDisplayList<'_>,
        solid: UiTexture,
        first_resource: u64,
        limits: UiLimits,
    ) -> Result<CompiledUnicodeUi, TextError> {
        validate(viewport, list, solid, first_resource, limits)?;
        let scale = [
            viewport.physical_size[0] as f32 / viewport.logical_size[0] as f32,
            viewport.physical_size[1] as f32 / viewport.logical_size[1] as f32,
        ];
        // A single isotropic raster scale with a final viewport transform keeps
        // logical geometry invariant under nonuniform target scaling.
        let raster_scale = scale[0].max(scale[1]);
        let target = UiRect {
            x: 0.0,
            y: 0.0,
            width: viewport.logical_size[0] as f32,
            height: viewport.logical_size[1] as f32,
        };
        let mut output = CompiledUnicodeUi::default();
        let mut parts = HashMap::<SemanticId, usize>::new();
        let mut pending = Vec::<PendingQuad>::new();
        let mut has_images = false;
        let mut atlas = Atlas::new(self.limits.maximum_raster_pixels.min(16 * 1024 * 1024));
        let mut placed = HashMap::<GlyphKey, TextureRect>::new();
        let mut glyph_count = 0_usize;
        for (index, primitive) in list.primitives.iter().enumerate() {
            match *primitive {
                UiPrimitive::Solid {
                    bounds,
                    clip,
                    paint,
                    pickable,
                } => {
                    let part = claim(&mut parts, paint.semantic_id, 1)?;
                    if let Some(quad) = clipped_quad(
                        bounds,
                        clip.intersect(target),
                        scale,
                        paint,
                        part,
                        solid,
                        None,
                        pickable,
                    )? {
                        pending.push(PendingQuad::Solid(quad));
                    }
                }
                UiPrimitive::Text {
                    origin,
                    clip,
                    paint,
                    size,
                    text,
                    ..
                } => {
                    if size * raster_scale > 1024.0 {
                        return Err(TextError::LimitExceeded);
                    }
                    let layout = self.layout(text, size, None)?;
                    if layout.0.lines > limits.maximum_lines.min(4096) {
                        return Err(TextError::LimitExceeded);
                    }
                    glyph_count = glyph_count
                        .checked_add(layout.clusters().len())
                        .ok_or(TextError::LimitExceeded)?;
                    if glyph_count > limits.maximum_glyphs.min(262_144) {
                        return Err(TextError::LimitExceeded);
                    }
                    let first_part = claim(&mut parts, paint.semantic_id, layout.clusters().len())?;
                    output.unsupported.extend(
                        layout
                            .missing_glyphs()
                            .iter()
                            .cloned()
                            .map(|range| (index, range)),
                    );
                    let pixel_size = (size * raster_scale).to_bits();
                    for (ordinal, glyph) in layout.0.glyphs.iter().enumerate() {
                        if !glyph.ink {
                            continue;
                        }
                        // Horizontal positions keep a quarter-pixel phase;
                        // vertical positions snap to whole pixels.
                        let raster_position = [
                            glyph.x.mul_add(raster_scale, origin[0] * raster_scale),
                            glyph
                                .y_offset
                                .mul_add(raster_scale, (origin[1] + glyph.baseline) * raster_scale)
                                .trunc(),
                        ];
                        if raster_position
                            .iter()
                            .any(|value| !value.is_finite() || value.abs() > 16_777_216.0)
                        {
                            return Err(TextError::InvalidValue);
                        }
                        let (x, x_phase) = quarter_pixel(raster_position[0]);
                        #[allow(clippy::cast_possible_truncation)] // Bounded above.
                        let y = raster_position[1] as i32;
                        let key = GlyphKey {
                            font: glyph.font,
                            glyph: glyph.glyph,
                            size_bits: pixel_size,
                            x_phase,
                            coords: glyph.coords.clone(),
                        };
                        let Some(image) = self.raster_image(&key)? else {
                            continue;
                        };
                        let placement = image.placement;
                        let bounds = UiRect {
                            x: (x as f32 + placement.left as f32) / raster_scale,
                            y: (y as f32 - placement.top as f32) / raster_scale,
                            width: placement.width as f32 / raster_scale,
                            height: placement.height as f32 / raster_scale,
                        };
                        let visible = clip.intersect(target);
                        if visible.and_then(|c| bounds.intersect(c)).is_some() {
                            let frame = if let Some(frame) = placed.get(&key) {
                                *frame
                            } else {
                                let frame = atlas.insert(&image)?;
                                placed.insert(key, frame);
                                frame
                            };
                            has_images = true;
                            pending.push(PendingQuad::Image(ImageQuad {
                                bounds,
                                clip: visible,
                                paint,
                                part: first_part + ordinal,
                                frame,
                            }));
                        }
                    }
                    output.layouts.push((index, layout));
                }
            }
            if pending.len() > limits.maximum_quads.min(262_144) {
                return Err(TextError::LimitExceeded);
            }
        }
        if has_images {
            let bytes = atlas.finish()?;
            let digest = Digest256(Sha256::digest(&bytes).into());
            let id = ResourceId(first_resource);
            let identity = self.atlas_identity(id, digest)?;
            let texture = UnicodeTexture {
                identity,
                bytes: bytes.into(),
            };
            for item in pending {
                let PendingQuad::Image(image) = item else {
                    if let PendingQuad::Solid(quad) = item {
                        output.quads.push(quad);
                    }
                    continue;
                };
                if let Some(quad) = clipped_quad(
                    image.bounds,
                    image.clip,
                    scale,
                    image.paint,
                    image.part,
                    texture.identity,
                    Some(image.frame),
                    false,
                )? {
                    output.quads.push(quad);
                }
            }
            self.remember_atlas(texture.identity);
            output.resources.push(texture);
        } else {
            output
                .quads
                .extend(pending.into_iter().filter_map(|item| match item {
                    PendingQuad::Solid(quad) => Some(quad),
                    PendingQuad::Image(_) => None,
                }));
        }
        Ok(output)
    }

    /// The identity for an atlas with these bytes: the last one built for `id`
    /// when its digest matches, otherwise a new revision from the counter
    /// shared by all IDs.
    fn atlas_identity(
        &mut self,
        id: ResourceId,
        digest: Digest256,
    ) -> Result<UiTexture, TextError> {
        if let Some(known) = self
            .recent_atlases
            .iter()
            .find(|known| known.id == id && known.digest == digest)
        {
            return Ok(*known);
        }
        let revision = self.next_revision;
        self.next_revision = revision.checked_add(1).ok_or(TextError::LimitExceeded)?;
        Ok(UiTexture {
            id,
            revision,
            digest,
        })
    }

    /// Records the identity of a returned atlas as its ID's latest, making that
    /// ID the most recently used and evicting the least recently used ID.
    fn remember_atlas(&mut self, identity: UiTexture) {
        self.recent_atlases.retain(|known| known.id != identity.id);
        if self.recent_atlases.len() >= super::RECENT_ATLASES {
            self.recent_atlases.pop_front();
        }
        self.recent_atlases.push_back(identity);
    }

    fn raster_image(&mut self, key: &GlyphKey) -> Result<Option<Arc<SwashImage>>, TextError> {
        const CACHE_BYTES: usize = 16 * 1024 * 1024;
        if let Some(image) = self.raster.get(key) {
            return Ok(Some(image.clone()));
        }
        // Font size and glyph dimensions are constrained before retaining data.
        // Swash accepts only the verified application font pack, not arbitrary
        // network fonts. Raster scratch is reset with clear_cache.
        let size = f32::from_bits(key.size_bits);
        if size > 1024.0 {
            return Err(TextError::LimitExceeded);
        }
        let face = self
            .faces
            .get(usize::from(key.font))
            .ok_or(TextError::InvalidFont)?;
        let index = usize::try_from(face.index).map_err(|_| TextError::InvalidFont)?;
        let font = FontRef::from_index(&self.pack.fonts[usize::from(key.font)].bytes, index)
            .ok_or(TextError::InvalidFont)?;
        // This path deliberately supports monochrome outlines. Reject color
        // tables before Swash can decode an embedded bitmap of arbitrary size.
        for tag in [*b"CBDT", *b"CBLC", *b"sbix", *b"COLR", *b"SVG "] {
            if font.table(u32::from_be_bytes(tag)).is_some() {
                return Err(TextError::Rasterization);
            }
        }
        let mut scaler = self
            .scale
            .builder(font)
            .size(size)
            .hint(true)
            .normalized_coords(key.coords.iter())
            .build();
        let Some(outline) = scaler.scale_outline(key.glyph) else {
            return Ok(None);
        };
        let Some((low, high)) = outline_bounds(outline.path().commands())? else {
            return Ok(None);
        };
        let width = (high[0] - low[0] + 4.0).ceil();
        let height = (high[1] - low[1] + 4.0).ceil();
        #[allow(clippy::cast_precision_loss)]
        let budget = self.limits.maximum_raster_pixels.min(16 * 1024 * 1024) as f32;
        if width > 2048.0 || height > 8192.0 || width * height > budget {
            return Err(TextError::LimitExceeded);
        }
        let Some(image) = Render::new(&[Source::Outline])
            .format(Format::Alpha)
            .offset(Vector::new(f32::from(key.x_phase) * 0.25, 0.0))
            .render(&mut scaler, key.glyph)
        else {
            return Err(TextError::Rasterization);
        };
        let pixels = (image.placement.width as usize)
            .checked_mul(image.placement.height as usize)
            .ok_or(TextError::LimitExceeded)?;
        if image.placement.width > 8190
            || image.placement.height > 8190
            || pixels > self.limits.maximum_raster_pixels.min(16 * 1024 * 1024)
        {
            return Err(TextError::LimitExceeded);
        }
        if image.content != Content::Mask || image.data.len() != pixels {
            return Err(TextError::Rasterization);
        }
        if pixels == 0 {
            return Ok(None);
        }
        let image = Arc::new(image);
        if image.data.len() <= CACHE_BYTES {
            while self.raster.len() >= 4096
                || self.raster_bytes.saturating_add(image.data.len()) > CACHE_BYTES
            {
                let Some(old) = self.raster_order.pop_front() else {
                    break;
                };
                if let Some(old) = self.raster.remove(&old) {
                    self.raster_bytes -= old.data.len();
                }
            }
            self.raster_bytes += image.data.len();
            self.raster_order.push_back(key.clone());
            self.raster.insert(key.clone(), image.clone());
        }
        Ok(Some(image))
    }
}

type Point = [f32; 2];

/// Bounds of an outline's control points, rejecting non-finite or oversized
/// coordinates and command counts before anything is rasterized.
fn outline_bounds(
    commands: impl Iterator<Item = Command>,
) -> Result<Option<(Point, Point)>, TextError> {
    let mut low = [f32::MAX; 2];
    let mut high = [f32::MIN; 2];
    for (index, command) in commands.enumerate() {
        if index >= 262_144 {
            return Err(TextError::LimitExceeded);
        }
        let points = match command {
            Command::MoveTo(a) | Command::LineTo(a) => [Some(a), None, None],
            Command::QuadTo(a, b) => [Some(a), Some(b), None],
            Command::CurveTo(a, b, c) => [Some(a), Some(b), Some(c)],
            Command::Close => [None, None, None],
        };
        for point in points.into_iter().flatten() {
            for (axis, value) in [point.x, point.y].into_iter().enumerate() {
                if !value.is_finite() || value.abs() > 8192.0 {
                    return Err(TextError::LimitExceeded);
                }
                low[axis] = low[axis].min(value);
                high[axis] = high[axis].max(value);
            }
        }
    }
    Ok((low[0] <= 8192.0).then_some((low, high)))
}

fn claim(
    parts: &mut HashMap<SemanticId, usize>,
    id: SemanticId,
    count: usize,
) -> Result<usize, TextError> {
    let entry = parts.entry(id).or_default();
    let start = *entry;
    *entry = start
        .checked_add(count)
        .ok_or(TextError::Ui(UiError::PartOverflow))?;
    if *entry > 65_536 {
        return Err(TextError::Ui(UiError::PartOverflow));
    }
    Ok(start)
}

fn validate(
    viewport: UiViewport,
    list: UiDisplayList<'_>,
    solid: UiTexture,
    first_resource: u64,
    limits: UiLimits,
) -> Result<(), TextError> {
    if !solid.valid()
        || first_resource == 0
        || first_resource == solid.id.0
        || viewport.logical_size.contains(&0)
        || viewport.physical_size.contains(&0)
    {
        return Err(TextError::InvalidValue);
    }
    if viewport
        .logical_size
        .iter()
        .chain(&viewport.physical_size)
        .any(|side| *side > limits.maximum_dimension.min(8192))
        || u64::from(viewport.physical_size[0]) * u64::from(viewport.physical_size[1])
            > limits.maximum_pixels.min(16_777_216)
        || list.primitives.len() > limits.maximum_primitives.min(4096)
    {
        return Err(TextError::LimitExceeded);
    }
    let mut bytes = 0_usize;
    for primitive in list.primitives {
        let (paint, clip) = match *primitive {
            UiPrimitive::Solid {
                bounds,
                clip,
                paint,
                ..
            } => {
                if !bounds.valid() {
                    return Err(TextError::InvalidValue);
                }
                (paint, clip)
            }
            UiPrimitive::Text {
                origin,
                clip,
                paint,
                font,
                size,
                text,
            } => {
                if font != builtin::FONT_ID {
                    return Err(TextError::Ui(UiError::UnknownFont));
                }
                if origin
                    .iter()
                    .any(|v| !v.is_finite() || v.abs() > 16_777_216.0)
                    || !size.is_finite()
                    || !(1.0..=256.0).contains(&size)
                {
                    return Err(TextError::InvalidValue);
                }
                bytes = bytes
                    .checked_add(text.len())
                    .ok_or(TextError::LimitExceeded)?;
                if bytes > limits.maximum_text_bytes.min(1_048_576) {
                    return Err(TextError::LimitExceeded);
                }
                (paint, clip)
            }
        };
        if paint.semantic_id.0 == 0
            || !clip.valid()
            || paint
                .color
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        {
            return Err(TextError::InvalidValue);
        }
    }
    Ok(())
}

struct Atlas {
    rows: Vec<u8>,
    x: u32,
    y: u32,
    row_height: u32,
    width: u32,
    budget: usize,
}
impl Atlas {
    fn new(budget: usize) -> Self {
        Self {
            rows: Vec::new(),
            x: 1,
            y: 1,
            row_height: 0,
            width: 2048,
            budget,
        }
    }
    fn insert(&mut self, image: &SwashImage) -> Result<TextureRect, TextError> {
        let w = image.placement.width;
        let h = image.placement.height;
        if w + 2 > self.width {
            return Err(TextError::LimitExceeded);
        }
        if self.x + w + 1 > self.width {
            self.x = 1;
            self.y += self.row_height + 2;
            self.row_height = 0;
        }
        let height = self.y.checked_add(h + 1).ok_or(TextError::LimitExceeded)?;
        let pixels = (self.width as usize)
            .checked_mul(height as usize)
            .ok_or(TextError::LimitExceeded)?;
        if height > 8192 || pixels > self.budget {
            return Err(TextError::LimitExceeded);
        }
        if self.rows.len() < pixels * 4 {
            self.rows.resize(pixels * 4, 0);
        }
        for y in 0..h {
            for x in 0..w {
                let src = (y * w + x) as usize;
                let dst = (((self.y + y) * self.width + self.x + x) * 4) as usize;
                self.rows[dst..dst + 4].copy_from_slice(&[255, 255, 255, image.data[src]]);
            }
        }
        let frame = TextureRect {
            x: self.x,
            y: self.y,
            width: w,
            height: h,
        };
        self.x += w + 2;
        self.row_height = self.row_height.max(h);
        Ok(frame)
    }
    fn finish(self) -> Result<Vec<u8>, TextError> {
        let height = u32::try_from(self.rows.len() / 4 / self.width as usize)
            .map_err(|_| TextError::LimitExceeded)?;
        let mut bytes = Vec::with_capacity(self.rows.len() + 12);
        bytes.extend_from_slice(b"ATX1");
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&self.rows);
        Ok(bytes)
    }
}
