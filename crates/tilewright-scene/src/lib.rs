// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

//! Renderer-neutral, bounded, ordered scene contracts.
//!
//! A [`SceneBundle`] is an immutable, validated list of textured [`Quad`]s in
//! logical pixel space. [`Sprite`] is a convenience for axis-aligned quads.
//! A quad may draw one [`TextureRect`] frame of an atlas or sprite sheet;
//! [`SpriteSheet`] numbers the frames of a regular grid.

mod bloom;
mod cover;
mod grade;
mod light;
mod overlay;
mod particles;
mod relief;
mod reveal;
mod solid;
mod solid_look;
mod vignette;
mod water;

pub use bloom::{Bloom, MAXIMUM_BLOOM_RADIUS};
pub use cover::{
    COVER_AREAS, COVER_CELL_STEPS, COVER_CLOSED, CoverAmount, CoverJoints, CoverKind, CoverLand,
    CoverLook, CoverSquare, CoverTile, CoverWay, MAXIMUM_COVER_CELL, MAXIMUM_COVER_CORNER,
    MAXIMUM_COVER_KINDS, MAXIMUM_COVER_LAYERS, MAXIMUM_COVER_TILES, QuadCover, SceneCover,
};
pub use grade::Grade;
pub use light::{
    LIGHT_SQUARE, LIGHT_STEPS, LightField, LightSquare, MAXIMUM_LIGHT_LEVELS,
    MAXIMUM_LIGHT_SAMPLES, MAXIMUM_LIGHT_SIDE, QuadLight,
};
use particles::Particles;
pub use particles::{
    MAXIMUM_PARTICLE_HALF, MAXIMUM_SCENE_PARTICLES, PARTICLE_STEPS, PARTICLE_TURN_ONE, Particle,
    ParticleRun, ParticleShape, ParticleTexture,
};
pub use relief::{
    MAXIMUM_RELIEF_PLACE, MAXIMUM_RELIEF_SHARE, QuadRelief, SceneTables, TextureIdentity,
};
pub use reveal::{EdgeLine, LinePlace, MAXIMUM_SCENE_LINES, Reveal};
pub use solid::{
    MAXIMUM_RANK, MAXIMUM_SCALE, MAXIMUM_SOLID_FRAME_TEXELS, MAXIMUM_SOLID_MODELS,
    MAXIMUM_SOLID_SPRITES, MAXIMUM_SOLID_TEXTURES, MAXIMUM_SOLID_THINGS, MAXIMUM_SOLID_TRIANGLES,
    MAXIMUM_SPRITE_SIDE, MAXIMUM_TILT, PLACE_STEPS_PER_TILE, READING_STEPS, SCALE_STEPS,
    STEP_BACK_END, SolidArt, SolidCamera, SolidModel, SolidReading, SolidScene, SolidSprite,
    SolidThing, Stands,
};
pub use solid_look::{
    LOOK_STEPS, MAXIMUM_LIGHT_OUT, MAXIMUM_PIXEL_STEP, MAXIMUM_SOLID_SAMPLES, MAXIMUM_SOLID_SPOTS,
    MAXIMUM_SPOT_RADIUS, SolidLight, SolidLine, SolidLook, SolidMarks, SolidSides, SolidSpot,
};
use std::{collections::HashSet, fmt, sync::Arc};
pub use vignette::{MAXIMUM_VIGNETTE_CENTER, MAXIMUM_VIGNETTE_RADIUS, Vignette};
pub use water::{MAXIMUM_WATER_POINT, QuadWater, WATER_REPEAT};

/// Version of the logical scene contract. Version 2 replaced sprites with
/// arbitrary textured quads carrying effect parameters. Version 3 added
/// optional texture frames: a quad can draw one rectangle of an atlas or
/// sprite sheet, with its texture coordinates relative to that rectangle.
/// Version 4 added an optional [`LightField`] that quads can take light from.
/// Version 5 added spots, version 6 an optional [`Bloom`], version 7 water,
/// version 8 an optional [`Grade`], version 9 [`Reveal`], version 10 an
/// optional [`Vignette`], version 11 [`Particle`]s, version 12
/// [`QuadRelief`], version 13 [`EdgeLine`] and [`Reveal::Aside`], version 14 an
/// optional [`SolidScene`], version 15 its [`SolidSprite`]s, version 16 an
/// optional [`SceneCover`], and version 17 [`SolidLook`] and [`SolidMarks`].
pub const SCENE_BUNDLE_VERSION: u32 = 17;

/// Largest accepted texture-coordinate magnitude. Coordinates outside 0–1
/// are allowed so geometry can extend past an image (glow halos, bilinear
/// ground meshes); those samples are transparent.
pub const MAXIMUM_UV_MAGNITUDE: f32 = 16.0;

/// Most distinct texture identities (ID, revision and digest) one scene may
/// name. Every renderer can hold this many at once.
pub const MAXIMUM_SCENE_TEXTURES: usize = 4_096;

/// Texture samples a glow quad with a nonzero radius takes per covered
/// pixel: its centre plus 16 directions at full and half radius. Other quads,
/// including zero-radius glows, take one.
pub const GLOW_SAMPLES_PER_PIXEL: u64 = 33;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Digest256(pub [u8; 32]);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SemanticId(pub u32);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Sampling {
    Nearest,
    Linear,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum Layer {
    World,
    Effect,
    Interface,
}

/// A rectangle of texels inside a texture: one frame of an atlas or sprite
/// sheet. `x` and `y` are the top-left texel; the width and height are
/// positive. Renderers reject a frame that does not lie inside its decoded
/// texture.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TextureRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl TextureRect {
    /// The rectangle covering a whole `width` × `height` texture.
    #[must_use]
    pub const fn whole(width: u32, height: u32) -> Self {
        Self {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    /// Whether the rectangle is nonempty and lies inside a `width` ×
    /// `height` texture.
    #[must_use]
    pub fn fits(self, width: u32, height: u32) -> bool {
        self.width > 0
            && self.height > 0
            && u64::from(self.x) + u64::from(self.width) <= u64::from(width)
            && u64::from(self.y) + u64::from(self.height) <= u64::from(height)
    }
}

/// A regular grid of equally sized frames in one texture, such as a
/// character sheet. Frames are numbered row by row from the top-left frame,
/// starting at 0.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SpriteSheet {
    /// Top-left texel of frame 0.
    pub origin: [u32; 2],
    /// Width and height of every frame in texels.
    pub frame_size: [u32; 2],
    /// Texels between neighbouring frames along each axis.
    pub spacing: [u32; 2],
    pub columns: u32,
    pub rows: u32,
}

impl SpriteSheet {
    /// A gapless grid of `columns` × `rows` frames starting at the texture's
    /// top-left texel.
    #[must_use]
    pub const fn grid(frame_width: u32, frame_height: u32, columns: u32, rows: u32) -> Self {
        Self {
            origin: [0, 0],
            frame_size: [frame_width, frame_height],
            spacing: [0, 0],
            columns,
            rows,
        }
    }

    /// The number of frames, or `None` if it does not fit in `u32`.
    #[must_use]
    pub const fn frame_count(&self) -> Option<u32> {
        self.columns.checked_mul(self.rows)
    }

    /// The frame at a column and row, or `None` outside the grid, for an
    /// empty frame size, or when a coordinate does not fit in `u32`.
    #[must_use]
    pub fn frame_at(&self, column: u32, row: u32) -> Option<TextureRect> {
        if column >= self.columns
            || row >= self.rows
            || self.frame_size[0] == 0
            || self.frame_size[1] == 0
        {
            return None;
        }
        // Spacing lies only between frames, so frame 0 starts at the origin
        // whatever the spacing.
        let offset = |origin: u32, size: u32, spacing: u32, index: u32| {
            size.checked_mul(index)?
                .checked_add(spacing.checked_mul(index)?)?
                .checked_add(origin)
                .filter(|start| start.checked_add(size).is_some())
        };
        Some(TextureRect {
            x: offset(self.origin[0], self.frame_size[0], self.spacing[0], column)?,
            y: offset(self.origin[1], self.frame_size[1], self.spacing[1], row)?,
            width: self.frame_size[0],
            height: self.frame_size[1],
        })
    }

    /// Frame `index`, counting row by row; `None` past the last frame.
    /// Grids with more frames than `u32` counts still resolve every index
    /// that `u32` holds.
    #[must_use]
    pub fn frame(&self, index: u32) -> Option<TextureRect> {
        if self.columns == 0 {
            return None;
        }
        // `frame_at` rejects a row past the grid.
        self.frame_at(index % self.columns, index / self.columns)
    }
}

/// An axis-aligned textured rectangle with a positive width and height.
/// Converted into a [`Quad`] whose corners run top-left, top-right,
/// bottom-right, bottom-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub semantic_id: SemanticId,
    pub resource_id: ResourceId,
    pub resource_revision: u64,
    pub resource_digest: Digest256,
    /// The atlas frame the sprite shows; `None` shows the whole texture.
    pub frame: Option<TextureRect>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub depth: i16,
    pub painter_order: u32,
    pub color: [f32; 4],
    pub sampling: Sampling,
    pub layer: Layer,
}

/// The brightest a corner of a quad can be shaded.
pub const MAXIMUM_SHADE: f32 = 2.0;

/// The most red, green and blue of [`Quad::color`] can be on a quad that takes light.
pub const MAXIMUM_LIT_COLOR: f32 = 2.0;

/// A coloured halo around the texture's silhouette. A quad with a glow draws
/// only the halo; its texture supplies the silhouette. Halos are never
/// pickable, so a glow quad must have `pickable: false`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glow {
    /// Halo colour; alpha is the halo strength.
    pub color: [f32; 4],
    /// Halo radius in texture coordinates, per axis.
    pub radius_uv: [f32; 2],
}

/// A textured quadrilateral split into the triangles (0, 1, 2) and (0, 2, 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// Picking identity. Several quads of one object share it.
    pub semantic_id: SemanticId,
    /// Distinguishes quads that share a semantic identity.
    pub part: u16,
    pub resource_id: ResourceId,
    pub resource_revision: u64,
    pub resource_digest: Digest256,
    /// The atlas or sprite-sheet frame the quad samples; `None` samples the
    /// whole texture. Texture coordinates are relative to the frame, and
    /// samples outside it are transparent: no texel of a neighbouring frame
    /// is ever read, with either sampling.
    pub frame: Option<TextureRect>,
    /// Corner positions in logical pixels.
    pub positions: [[f32; 2]; 4],
    /// Corner texture coordinates, relative to the frame (or the whole
    /// texture): 0–1 spans it, and samples outside 0–1 are transparent.
    pub uvs: [[f32; 2]; 4],
    pub depth: i16,
    pub painter_order: u32,
    /// Multiplied with the texture; alpha scales opacity. Each is from 0 to 1, but
    /// red, green and blue may be up to [`MAXIMUM_LIT_COLOR`] if the quad takes
    /// `light`: what lies on it takes its `shade`, but not this colour.
    pub color: [f32; 4],
    /// 0 keeps colour, 1 is fully grey.
    pub grayscale: f32,
    pub glow: Option<Glow>,
    /// Brightness at each corner, from 0 to [`MAXIMUM_SHADE`], blended
    /// linearly across the triangles (0, 1, 2) and (0, 2, 3) and multiplied
    /// with the colour. 1 leaves it as it is. Glow quads take no shade.
    pub shade: [f32; 4],
    /// Where the quad takes light from the scene's [`LightField`]; `None`
    /// leaves it as it is. Light multiplies the shaded colour, and its
    /// greyscale applies where it is above `grayscale`. Glow quads take none.
    pub light: Option<QuadLight>,
    /// Draws a soft round spot instead of the texture: white in the middle of
    /// texture coordinates 0–1, fading to nothing at 0.5 from there. `color`
    /// and the rest apply as they do to art. A spot still names a texture,
    /// which it does not sample. It cannot glow or be pickable.
    pub spot: bool,
    /// Moves ripples and glints over the texture, before `color` and the rest
    /// apply. Water cannot glow or be a spot.
    pub water: Option<QuadWater>,
    /// Bends the light over the texture by a relief map, after `light` and
    /// before greyscale: the place of a [`QuadRelief`] in the scene's
    /// [`SceneTables::reliefs`]. It means nothing without that list, so quads
    /// joined from two scenes need their lists joined too, and the second
    /// ones' numbers raised by the length of the first list. Glow quads,
    /// spots and water have none.
    pub relief: Option<u32>,
    /// Whether it shows through what is drawn over it. Only quads below
    /// [`Layer::Interface`] can, and neither glows nor spots.
    pub reveal: Reveal,
    /// Draws lines along the edge of the art instead of the art. Only a
    /// [`Reveal::Copy`] can, and only without water and relief. The lines have
    /// colours of their own, so its `color` and `shade` must be 1 and its
    /// `grayscale` 0. This is their place in [`SceneTables::lines`], which means
    /// nothing without that list, as for `relief`.
    pub line: Option<LinePlace>,
    /// Whether this quad writes the semantic, depth and coverage planes.
    /// Glow quads must not be pickable.
    pub pickable: bool,
    pub sampling: Sampling,
    pub layer: Layer,
}

impl From<Sprite> for Quad {
    fn from(sprite: Sprite) -> Self {
        let left = sprite.x;
        let top = sprite.y;
        let right = sprite.x + sprite.width;
        let bottom = sprite.y + sprite.height;
        Self {
            semantic_id: sprite.semantic_id,
            part: 0,
            resource_id: sprite.resource_id,
            resource_revision: sprite.resource_revision,
            resource_digest: sprite.resource_digest,
            frame: sprite.frame,
            positions: [[left, top], [right, top], [right, bottom], [left, bottom]],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depth: sprite.depth,
            painter_order: sprite.painter_order,
            color: sprite.color,
            grayscale: 0.0,
            glow: None,
            shade: [1.0; 4],
            light: None,
            spot: false,
            water: None,
            relief: None,
            reveal: Reveal::None,
            line: None,
            pickable: true,
            sampling: sprite.sampling,
            layer: sprite.layer,
        }
    }
}

/// An axis-aligned rectangle with linearly mapped texture coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlignedRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub uv_min: [f32; 2],
    pub uv_max: [f32; 2],
}

impl Quad {
    /// What a scene sorts its quads by.
    fn order(&self) -> impl Ord + use<> {
        (
            self.layer,
            self.depth,
            self.painter_order,
            self.semantic_id,
            self.part,
        )
    }

    /// Returns the rectangle when the quad is axis aligned, in top-left,
    /// top-right, bottom-right, bottom-left order, with texture coordinates
    /// aligned the same way.
    #[must_use]
    #[allow(clippy::float_cmp)]
    pub fn aligned_rect(&self) -> Option<AlignedRect> {
        let [p0, p1, p2, p3] = self.positions;
        let [t0, t1, t2, t3] = self.uvs;
        let aligned = p0[1] == p1[1]
            && p1[0] == p2[0]
            && p2[1] == p3[1]
            && p3[0] == p0[0]
            && p0[0] < p1[0]
            && p0[1] < p3[1]
            && t0[1] == t1[1]
            && t1[0] == t2[0]
            && t2[1] == t3[1]
            && t3[0] == t0[0];
        aligned.then_some(AlignedRect {
            left: p0[0],
            top: p0[1],
            right: p2[0],
            bottom: p2[1],
            uv_min: t0,
            uv_max: t2,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
    pub scale_milli: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SceneLimits {
    pub maximum_quads: usize,
    pub maximum_dimension: u32,
    pub maximum_pixels: u64,
    /// Most texture samples drawing the scene may take: the sum over quads of
    /// the viewport-clipped pixels each scans (the bounding box of an
    /// axis-aligned quad, or of each of the other quads' two triangles),
    /// times [`GLOW_SAMPLES_PER_PIXEL`] for glow quads with a nonzero radius,
    /// [`EdgeLine::samples_per_pixel`] for quads with a line and 2 for quads
    /// with a relief map.
    /// It bounds overdraw and halo work on every backend.
    pub maximum_raster_samples: u64,
}

impl Default for SceneLimits {
    fn default() -> Self {
        Self {
            maximum_quads: 131_072,
            maximum_dimension: 8_192,
            maximum_pixels: 16_777_216,
            // Sixteen layers of the largest viewport.
            maximum_raster_samples: 268_435_456,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SceneBundle {
    version: u32,
    revision: u64,
    clock_millis: u64,
    viewport: Viewport,
    clear_color: [f32; 4],
    light: Option<Arc<LightField>>,
    reliefs: Vec<QuadRelief>,
    lines: Vec<EdgeLine>,
    cover: Option<Arc<SceneCover>>,
    bloom: Option<Bloom>,
    grade: Option<Grade>,
    vignette: Option<Vignette>,
    quads: Vec<Quad>,
    /// What the quads take of [`SceneLimits::maximum_raster_samples`].
    raster_samples: u64,
    particles: Particles,
    solid: Option<Arc<SolidScene>>,
}

impl SceneBundle {
    /// Builds a scene from axis-aligned sprites.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a sprite whose width or height is
    /// not positive, and otherwise a validation error as
    /// [`SceneBundle::from_quads`] does.
    pub fn new(
        revision: u64,
        clock_millis: u64,
        viewport: Viewport,
        clear_color: [f32; 4],
        sprites: impl IntoIterator<Item = Sprite>,
        limits: SceneLimits,
    ) -> Result<Self, Error> {
        // Sprites are rectangles with positive sides; a negative width or
        // height would otherwise become a valid mirrored quad.
        let mut invalid = false;
        let quads = sprites.into_iter().map_while(|sprite| {
            let sized = [sprite.width, sprite.height]
                .iter()
                .all(|side| side.is_finite() && *side > 0.0);
            invalid |= !sized;
            sized.then(|| Quad::from(sprite))
        });
        let scene = Self::from_quads(revision, clock_millis, viewport, clear_color, quads, limits);
        if invalid {
            return Err(Error::InvalidValue);
        }
        scene
    }

    /// Builds a scene from quads, validating every value and ordering them
    /// stably by layer, depth, painter order, semantic identity and part.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`], [`Error::LimitExceeded`] (also when
    /// the quads need more than [`SceneLimits::maximum_raster_samples`] or
    /// name more than [`MAXIMUM_SCENE_TEXTURES`] distinct textures) or
    /// [`Error::DuplicateSemanticId`] for a repeated identity and part.
    pub fn from_quads(
        revision: u64,
        clock_millis: u64,
        viewport: Viewport,
        clear_color: [f32; 4],
        quads: impl IntoIterator<Item = Quad>,
        limits: SceneLimits,
    ) -> Result<Self, Error> {
        Self::from_lit_quads(
            revision,
            clock_millis,
            viewport,
            clear_color,
            None,
            quads,
            limits,
        )
    }

    /// [`SceneBundle::from_quads`] with a light field its quads may use.
    ///
    /// # Errors
    /// As [`SceneBundle::from_quads`], and [`Error::InvalidValue`] for a quad
    /// that takes light the field does not have.
    pub fn from_lit_quads(
        revision: u64,
        clock_millis: u64,
        viewport: Viewport,
        clear_color: [f32; 4],
        light: Option<Arc<LightField>>,
        quads: impl IntoIterator<Item = Quad>,
        limits: SceneLimits,
    ) -> Result<Self, Error> {
        let tables = SceneTables {
            light,
            ..SceneTables::default()
        };
        Self::from_tables(
            revision,
            clock_millis,
            viewport,
            clear_color,
            tables,
            quads,
            limits,
        )
    }

    /// [`SceneBundle::from_quads`] with all its quads may use.
    ///
    /// # Errors
    /// As [`SceneBundle::from_lit_quads`], [`Error::InvalidValue`] for a
    /// relief, line or cover that is not valid, used or not, or a quad that names
    /// one the scene does not have, [`Error::LimitExceeded`] for more reliefs or
    /// lines than [`SceneLimits::maximum_quads`], and [`Error::TooManyLines`]
    /// for more than [`MAXIMUM_SCENE_LINES`] lines.
    pub fn from_tables(
        revision: u64,
        clock_millis: u64,
        viewport: Viewport,
        clear_color: [f32; 4],
        tables: SceneTables,
        quads: impl IntoIterator<Item = Quad>,
        limits: SceneLimits,
    ) -> Result<Self, Error> {
        let SceneTables {
            light,
            reliefs,
            lines,
            cover,
        } = tables;
        if revision == 0
            || viewport.width == 0
            || viewport.height == 0
            || viewport.width > limits.maximum_dimension
            || viewport.height > limits.maximum_dimension
            || u64::from(viewport.width) * u64::from(viewport.height) > limits.maximum_pixels
            || viewport.scale_milli == 0
            || viewport.scale_milli > 8000
            || !valid_color(clear_color)
        {
            return Err(Error::InvalidValue);
        }
        if lines.len() > MAXIMUM_SCENE_LINES {
            return Err(Error::TooManyLines);
        }
        if reliefs.len().max(lines.len()) > limits.maximum_quads {
            return Err(Error::LimitExceeded);
        }
        if !reliefs
            .iter()
            .all(|relief| relief.valid(limits.maximum_dimension))
            || !lines.iter().all(EdgeLine::valid)
            || cover
                .as_ref()
                .is_some_and(|cover| !cover.valid(light.as_deref()))
        {
            return Err(Error::InvalidValue);
        }
        let mut samples = 0_u64;
        // Distinct textures are counted as quads arrive, so an oversized
        // input stops at the first identity past the bound.
        let mut textures = HashSet::new();
        // Quads often share the texture of the one before.
        let mut last = None;
        let mut check = |index: usize, quad: &Quad| {
            if index >= limits.maximum_quads {
                return Err(Error::LimitExceeded);
            }
            let bent = relief::entry(&reliefs, quad);
            let line = reveal::line_entry(&lines, quad);
            if quad.relief.is_some() && bent.is_none() || quad.line.is_some() && line.is_none() {
                return Err(Error::InvalidValue);
            }
            validate_quad(
                quad,
                light.as_deref(),
                cover.as_deref(),
                limits.maximum_dimension,
            )?;
            samples = samples.saturating_add(raster_samples(quad, line, viewport));
            let texture = quad.texture();
            if last != Some(texture) {
                textures.insert(texture);
                last = Some(texture);
            }
            textures.extend(bent.map(QuadRelief::texture));
            if samples > limits.maximum_raster_samples || textures.len() > MAXIMUM_SCENE_TEXTURES {
                return Err(Error::LimitExceeded);
            }
            Ok(())
        };
        let quads = quads.into_iter();
        let most = quads.size_hint().1;
        let mut values: Vec<Quad>;
        if most.is_some_and(|most| most <= limits.maximum_quads) {
            // Quads are large and scenes have many, so a list that fits is
            // kept where it is rather than copied.
            values = quads.collect();
            for (index, quad) in values.iter().enumerate() {
                check(index, quad)?;
            }
        } else {
            values = Vec::new();
            for quad in quads {
                check(values.len(), &quad)?;
                values.push(quad);
            }
        }
        let mut identities = HashSet::with_capacity(values.len());
        if values
            .iter()
            .any(|quad| !identities.insert((quad.semantic_id, quad.part)))
        {
            return Err(Error::DuplicateSemanticId);
        }
        values.sort_by_key(Quad::order);
        Ok(Self {
            version: SCENE_BUNDLE_VERSION,
            revision,
            clock_millis,
            viewport,
            clear_color,
            light,
            reliefs,
            lines,
            cover,
            bloom: None,
            grade: None,
            vignette: None,
            quads: values,
            raster_samples: samples,
            particles: Particles::default(),
            solid: None,
        })
    }

    /// The scene with bloom, or without it for `None`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a value outside its range.
    pub fn with_bloom(self, bloom: Option<Bloom>) -> Result<Self, Error> {
        if bloom.is_some_and(|bloom| !bloom.valid()) {
            return Err(Error::InvalidValue);
        }
        Ok(Self { bloom, ..self })
    }

    /// The scene with its colours graded, or as drawn for `None`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a value outside its range.
    pub fn with_grade(self, grade: Option<Grade>) -> Result<Self, Error> {
        if grade.is_some_and(|grade| !grade.valid()) {
            return Err(Error::InvalidValue);
        }
        Ok(Self { grade, ..self })
    }

    /// The scene clear in an ellipse and fading around it, or clear all over
    /// for `None`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a value outside its range.
    pub fn with_vignette(self, vignette: Option<Vignette>) -> Result<Self, Error> {
        if vignette.is_some_and(|vignette| !vignette.valid()) {
            return Err(Error::InvalidValue);
        }
        Ok(Self { vignette, ..self })
    }

    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    #[must_use]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    #[must_use]
    pub const fn clock_millis(&self) -> u64 {
        self.clock_millis
    }

    #[must_use]
    pub const fn viewport(&self) -> Viewport {
        self.viewport
    }

    #[must_use]
    pub const fn clear_color(&self) -> [f32; 4] {
        self.clear_color
    }

    /// The light the scene's quads may use.
    #[must_use]
    pub const fn light(&self) -> Option<&Arc<LightField>> {
        self.light.as_ref()
    }

    /// What lies on the surfaces of the scene's world.
    #[must_use]
    pub const fn cover(&self) -> Option<&Arc<SceneCover>> {
        self.cover.as_ref()
    }

    /// The bloom over the scene's world.
    #[must_use]
    pub const fn bloom(&self) -> Option<Bloom> {
        self.bloom
    }

    /// The change of colour over the scene's world.
    #[must_use]
    pub const fn grade(&self) -> Option<Grade> {
        self.grade
    }

    /// The ellipse in which the scene's world is clear.
    #[must_use]
    pub const fn vignette(&self) -> Option<Vignette> {
        self.vignette
    }

    /// How many of the quads, from the first, bloom, the vignette and grading
    /// cover: all but the interface, which sorts last.
    #[must_use]
    pub fn world_quads(&self) -> usize {
        self.quads
            .partition_point(|quad| quad.layer != Layer::Interface)
    }

    /// Whether any quad is a [`Reveal::Copy`], so that marks matter.
    #[must_use]
    pub fn reveals(&self) -> bool {
        self.quads.iter().any(|quad| quad.reveal == Reveal::Copy)
    }

    /// How much of [`SceneLimits::maximum_raster_samples`] its quads take.
    /// Particles are not in it.
    #[must_use]
    pub const fn raster_samples(&self) -> u64 {
        self.raster_samples
    }

    #[must_use]
    pub fn quads(&self) -> &[Quad] {
        &self.quads
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidValue,
    LimitExceeded,
    /// A scene or a world has more than [`MAXIMUM_SCENE_LINES`] lines.
    TooManyLines,
    DuplicateSemanticId,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyLines => write!(
                formatter,
                "a scene holds at most {MAXIMUM_SCENE_LINES} hidden lines"
            ),
            _ => write!(formatter, "invalid renderer scene: {self:?}"),
        }
    }
}

impl std::error::Error for Error {}

#[allow(clippy::float_cmp)]
fn validate_quad(
    quad: &Quad,
    light: Option<&LightField>,
    cover: Option<&SceneCover>,
    maximum_dimension: u32,
) -> Result<(), Error> {
    let maximum = maximum_dimension as f32;
    let position_ok = |point: &[f32; 2]| {
        point
            .iter()
            .all(|value| value.is_finite() && value.abs() <= maximum * 2.0)
    };
    let uv_ok = |point: &[f32; 2]| {
        point
            .iter()
            .all(|value| value.is_finite() && value.abs() <= MAXIMUM_UV_MAGNITUDE)
    };
    let shaded = quad.shade.iter().any(|shade| *shade != 1.0);
    let glow_ok = quad.glow.is_none_or(|glow| {
        !quad.pickable
            && !shaded
            && quad.light.is_none()
            && valid_color(glow.color)
            && glow
                .radius_uv
                .iter()
                .all(|radius| radius.is_finite() && (0.0..=1.0).contains(radius))
    });
    let light_ok = quad
        .light
        .is_none_or(|quad| light.is_some_and(|field| quad.fits(field)) && quad.cover_fits(cover));
    let covered = quad.light.is_some_and(|light| light.cover.kind().is_some());
    let cover_ok = !covered
        || (quad.water.is_none()
            && !quad.spot
            && quad.line.is_none()
            && quad.layer != Layer::Interface);
    let [red, green, blue, alpha] = quad.color;
    let own_color = if quad.light.is_some() {
        let [red, green, blue] = [red, green, blue].map(|part| part / MAXIMUM_LIT_COLOR);
        [red, green, blue, alpha]
    } else {
        quad.color
    };
    // A frame must fit the largest texture any renderer accepts; renderers
    // check it against the decoded texture itself.
    let frame_ok = quad
        .frame
        .is_none_or(|frame| frame.fits(maximum_dimension, maximum_dimension));
    if quad.semantic_id.0 == 0
        || quad.resource_id.0 == 0
        || quad.resource_revision == 0
        || quad.resource_digest.0.iter().all(|byte| *byte == 0)
        || !quad.positions.iter().all(position_ok)
        || !quad.uvs.iter().all(uv_ok)
        || !valid_color(own_color)
        || !quad.grayscale.is_finite()
        || !(0.0..=1.0).contains(&quad.grayscale)
        || !quad
            .shade
            .iter()
            .all(|shade| (0.0..=MAXIMUM_SHADE).contains(shade))
        || !glow_ok
        || (quad.spot && (quad.pickable || quad.glow.is_some()))
        || quad
            .water
            .is_some_and(|water| quad.spot || quad.glow.is_some() || !water.valid())
        || (quad.relief.is_some() && (quad.glow.is_some() || quad.spot || quad.water.is_some()))
        || !reveal_ok(quad)
        || !line_ok(quad)
        || !light_ok
        || !cover_ok
        || !frame_ok
    {
        return Err(Error::InvalidValue);
    }
    let (min_x, max_x, min_y, max_y) = bounds(quad);
    if max_x - min_x <= 0.0
        || max_y - min_y <= 0.0
        || max_x - min_x > maximum
        || max_y - min_y > maximum
    {
        return Err(Error::InvalidValue);
    }
    Ok(())
}

fn reveal_ok(quad: &Quad) -> bool {
    quad.reveal == Reveal::None
        || (quad.glow.is_none()
            && !quad.spot
            && quad.layer != Layer::Interface
            && !(quad.pickable && quad.reveal == Reveal::Copy))
}

#[allow(clippy::float_cmp)]
fn line_ok(quad: &Quad) -> bool {
    quad.line.is_none()
        || (quad.reveal == Reveal::Copy
            && quad.water.is_none()
            && quad.relief.is_none()
            && quad.color == [1.0; 4]
            && quad.shade == [1.0; 4]
            && quad.grayscale == 0.0)
}

fn bounds(quad: &Quad) -> (f32, f32, f32, f32) {
    point_bounds(&quad.positions)
}

fn point_bounds(points: &[[f32; 2]]) -> (f32, f32, f32, f32) {
    points.iter().fold(
        (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
        |(min_x, max_x, min_y, max_y), point| {
            (
                min_x.min(point[0]),
                max_x.max(point[0]),
                min_y.min(point[1]),
                max_y.max(point[1]),
            )
        },
    )
}

/// Texture samples a validated quad can take, counted the way rasterisers
/// scan it: an axis-aligned quad as one rectangle, any other as the
/// triangles (0, 1, 2) and (0, 2, 3), each over its own bounding box, so a
/// concave or self-intersecting quad pays for both. Boxes are clipped to the
/// viewport in whole pixels and multiplied by the samples per pixel.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn raster_samples(quad: &Quad, line: Option<&EdgeLine>, viewport: Viewport) -> u64 {
    let span = |low: f32, high: f32, size: u32| {
        let low = f64::from(low).floor().max(0.0);
        let high = f64::from(high).ceil().min(f64::from(size));
        if high > low { (high - low) as u64 } else { 0 }
    };
    // Custom limits may admit viewports whose products overflow `u64`;
    // saturating keeps such a scene over any budget.
    let pixels = |points: &[[f32; 2]]| {
        let (min_x, max_x, min_y, max_y) = point_bounds(points);
        span(min_x, max_x, viewport.width).saturating_mul(span(min_y, max_y, viewport.height))
    };
    let [first, second, third, fourth] = quad.positions;
    let covered = if quad.aligned_rect().is_some() {
        pixels(&quad.positions)
    } else {
        pixels(&[first, second, third]).saturating_add(pixels(&[first, third, fourth]))
    };
    let per_pixel = match (quad.glow, line) {
        (Some(glow), _) if glow.radius_uv.iter().any(|radius| *radius > 0.0) => {
            GLOW_SAMPLES_PER_PIXEL
        }
        (_, Some(line)) => line.samples_per_pixel(),
        _ => 1 + u64::from(quad.relief.is_some()),
    };
    covered.saturating_mul(per_pixel)
}

fn valid_color(color: [f32; 4]) -> bool {
    color
        .iter()
        .all(|channel| channel.is_finite() && (0.0..=1.0).contains(channel))
}

#[cfg(test)]
mod tests {
    use super::{
        Bloom, Digest256, Glow, Grade, Layer, LinePlace, MAXIMUM_BLOOM_RADIUS, Quad, ResourceId,
        Reveal, Sampling, SceneBundle, SceneLimits, SceneTables, SemanticId, Sprite, SpriteSheet,
        TextureRect, Viewport,
    };

    fn sprite(order: u32, depth: i16) -> Sprite {
        Sprite {
            semantic_id: SemanticId(order + 1),
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: Digest256([1; 32]),
            frame: None,
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            depth,
            painter_order: order,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer: Layer::World,
        }
    }

    fn viewport() -> Viewport {
        Viewport {
            width: 64,
            height: 64,
            scale_milli: 1000,
        }
    }

    #[test]
    fn validates_bounds_and_orders_scene_deterministically() {
        let scene = SceneBundle::new(
            1,
            0,
            viewport(),
            [0.0, 0.0, 0.0, 1.0],
            [sprite(2, 1), sprite(1, 0)],
            SceneLimits::default(),
        )
        .unwrap();
        assert_eq!(scene.version(), 17);
        assert_eq!(scene.quads()[0].painter_order, 1);
        assert!(scene.quads()[0].aligned_rect().is_some());
    }

    #[test]
    fn bloom_is_checked_and_covers_all_but_the_interface() {
        let on = |layer, order| Sprite {
            layer,
            ..sprite(order, 0)
        };
        let scene = SceneBundle::new(
            1,
            0,
            viewport(),
            [0.0, 0.0, 0.0, 1.0],
            [
                on(Layer::Interface, 0),
                on(Layer::Effect, 1),
                on(Layer::World, 2),
            ],
            SceneLimits::default(),
        )
        .unwrap();
        assert_eq!(scene.world_quads(), 2);
        let most = Bloom {
            threshold: 1.0,
            strength: 2.0,
            radius: MAXIMUM_BLOOM_RADIUS,
        };
        let with = |bloom| {
            scene
                .clone()
                .with_bloom(Some(bloom))
                .map(|scene| scene.bloom())
        };
        assert_eq!(with(most), Ok(Some(most)));
        for bad in [
            Bloom {
                strength: 2.01,
                ..most
            },
            Bloom {
                threshold: f32::NAN,
                ..most
            },
            Bloom {
                radius: 129.0,
                ..most
            },
        ] {
            assert_eq!(with(bad), Err(super::Error::InvalidValue));
        }
    }

    #[test]
    fn grades_are_checked() {
        let scene = SceneBundle::new(
            1,
            0,
            viewport(),
            [0.0, 0.0, 0.0, 1.0],
            [sprite(0, 0)],
            SceneLimits::default(),
        )
        .unwrap();
        let with = |tint, contrast, saturation| {
            let grade = Grade {
                tint,
                contrast,
                saturation,
            };
            scene.clone().with_grade(Some(grade)).is_ok()
        };
        assert!(with([0.0, 1.0, 2.0], 2.0, 0.0));
        assert!(!with([0.0, 1.0, 2.01], 1.0, 1.0));
        assert!(!with([1.0; 3], -0.01, 1.0));
        assert!(!with([1.0; 3], 1.0, f32::NAN));
    }

    #[test]
    fn vignettes_are_checked() {
        let scene = SceneBundle::new(
            1,
            0,
            viewport(),
            [0.0, 0.0, 0.0, 1.0],
            [sprite(0, 0)],
            SceneLimits::default(),
        )
        .unwrap();
        let good = super::Vignette {
            center: [-3.0, 900.0],
            radius: [1.0, 262_144.0],
            clear: 1.0,
            tint: [0.0, 0.5, 1.0],
            grayscale: 0.0,
        };
        let with = |vignette| scene.clone().with_vignette(Some(vignette)).is_ok();
        assert!(with(good));
        for bad in [
            super::Vignette {
                center: [f32::NAN, 0.0],
                ..good
            },
            super::Vignette {
                center: [0.0, 1_048_577.0],
                ..good
            },
            super::Vignette {
                radius: [0.5, 9.0],
                ..good
            },
            super::Vignette {
                radius: [9.0, 262_145.0],
                ..good
            },
            super::Vignette {
                clear: 1.01,
                ..good
            },
            super::Vignette {
                tint: [1.0, 1.0, 1.5],
                ..good
            },
            super::Vignette {
                grayscale: -0.1,
                ..good
            },
        ] {
            assert!(!with(bad), "{bad:?}");
        }
    }

    #[test]
    fn rejects_duplicate_semantic_identity_and_part() {
        let value = sprite(0, 0);
        let error = SceneBundle::new(
            1,
            0,
            viewport(),
            [0.0, 0.0, 0.0, 1.0],
            [value, value],
            SceneLimits::default(),
        )
        .unwrap_err();
        assert_eq!(error, super::Error::DuplicateSemanticId);
        let first = Quad::from(value);
        let second = Quad { part: 1, ..first };
        assert!(
            SceneBundle::from_quads(
                1,
                0,
                viewport(),
                [0.0; 4],
                [first, second],
                SceneLimits::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn scenes_name_at_most_the_shared_texture_count() {
        let named = |count: u64| {
            (0..count).map(|index| {
                Quad::from(Sprite {
                    resource_id: ResourceId(index + 1),
                    ..sprite(u32::try_from(index).unwrap(), 0)
                })
            })
        };
        let limits = SceneLimits::default();
        let count = super::MAXIMUM_SCENE_TEXTURES as u64;
        assert!(SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], named(count), limits).is_ok());
        assert_eq!(
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], named(count + 1), limits),
            Err(super::Error::LimitExceeded)
        );
        // Revisions of one resource are textures of their own.
        let revisions = named(count + 1).map(|quad| Quad {
            resource_id: ResourceId(1),
            resource_revision: quad.resource_id.0,
            ..quad
        });
        assert_eq!(
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], revisions, limits),
            Err(super::Error::LimitExceeded)
        );
        // Collection stops at the first identity past the bound, even for an
        // unbounded input under permissive limits.
        let open = SceneLimits {
            maximum_quads: usize::MAX,
            maximum_raster_samples: u64::MAX,
            ..limits
        };
        let mut taken = 0_u64;
        let endless = (0_u64..).map(|index| {
            taken += 1;
            Quad::from(Sprite {
                resource_id: ResourceId(index + 1),
                ..sprite(u32::try_from(index % 1_000_000).unwrap(), 0)
            })
        });
        assert_eq!(
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], endless, open),
            Err(super::Error::LimitExceeded)
        );
        assert_eq!(taken, count + 1);
    }

    #[test]
    fn sprites_need_positive_sides() {
        for (width, height) in [(-1.0, 1.0), (1.0, -1.0), (0.0, 1.0), (f32::NAN, 1.0)] {
            let mirrored = Sprite {
                width,
                height,
                ..sprite(0, 0)
            };
            assert_eq!(
                SceneBundle::new(
                    1,
                    0,
                    viewport(),
                    [0.0; 4],
                    [sprite(1, 0), mirrored],
                    SceneLimits::default()
                ),
                Err(super::Error::InvalidValue),
                "{width} × {height}"
            );
        }
    }

    #[test]
    fn rejects_viewport_above_total_pixel_budget() {
        let error = SceneBundle::new(
            1,
            0,
            Viewport {
                width: 8_192,
                height: 8_192,
                scale_milli: 1000,
            },
            [0.0, 0.0, 0.0, 1.0],
            [],
            SceneLimits::default(),
        )
        .unwrap_err();
        assert_eq!(error, super::Error::InvalidValue);
    }

    #[test]
    fn rejects_invalid_quad_values() {
        let base = Quad::from(sprite(0, 0));
        let cases = [
            Quad {
                grayscale: 1.5,
                ..base
            },
            Quad {
                uvs: [[0.0, 0.0], [17.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                ..base
            },
            Quad {
                positions: [[0.0, 0.0]; 4],
                ..base
            },
            Quad {
                glow: Some(Glow {
                    color: [1.0; 4],
                    radius_uv: [2.0, 0.1],
                }),
                ..base
            },
            Quad {
                positions: [[f32::NAN, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                ..base
            },
            // Halos are never pickable on any backend.
            Quad {
                glow: Some(Glow {
                    color: [1.0; 4],
                    radius_uv: [0.1, 0.1],
                }),
                pickable: true,
                ..base
            },
        ];
        for quad in cases {
            assert_eq!(
                SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], [quad], SceneLimits::default()),
                Err(super::Error::InvalidValue)
            );
        }
        let halo = Quad {
            glow: Some(Glow {
                color: [1.0; 4],
                radius_uv: [0.1, 0.1],
            }),
            pickable: false,
            ..base
        };
        assert!(
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], [halo], SceneLimits::default())
                .is_ok()
        );
    }

    #[test]
    fn raster_samples_bound_clipped_overdraw_and_halos() {
        let limits = SceneLimits {
            maximum_raster_samples: 64 * 64 * 4,
            ..SceneLimits::default()
        };
        let full = |id: u32| {
            Quad::from(Sprite {
                x: -32.0,
                y: -32.0,
                width: 128.0,
                height: 128.0,
                ..sprite(id, 0)
            })
        };
        // Each quad counts only the 64 × 64 pixels inside the viewport.
        let layers: Vec<Quad> = (0..4).map(full).collect();
        assert!(
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], layers.clone(), limits).is_ok()
        );
        let mut more = layers;
        more.push(full(4));
        assert_eq!(
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], more, limits),
            Err(super::Error::LimitExceeded)
        );
        // A halo samples 33 times per pixel unless its radius is zero.
        let halo = |radius: f32| Quad {
            glow: Some(Glow {
                color: [1.0; 4],
                radius_uv: [radius, radius],
            }),
            pickable: false,
            positions: [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]],
            ..full(1)
        };
        let budget = |samples| SceneLimits {
            maximum_raster_samples: samples,
            ..SceneLimits::default()
        };
        let render = |quad, samples| {
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], [quad], budget(samples))
        };
        assert!(render(halo(0.1), 64 * 33).is_ok());
        assert_eq!(
            render(halo(0.1), 64 * 33 - 1),
            Err(super::Error::LimitExceeded)
        );
        assert!(render(halo(0.0), 64).is_ok());
        // A self-intersecting quad's triangles overlap; both are charged.
        let bow_tie = Quad {
            positions: [[0.0, 0.0], [64.0, 64.0], [64.0, 0.0], [0.0, 64.0]],
            ..full(1)
        };
        assert!(render(bow_tie, 2 * 64 * 64).is_ok());
        assert_eq!(
            render(bow_tie, 2 * 64 * 64 - 1),
            Err(super::Error::LimitExceeded)
        );
        // Permissive custom limits must not let the count overflow.
        let huge = Viewport {
            width: u32::MAX,
            height: u32::MAX,
            scale_milli: 1000,
        };
        let open = SceneLimits {
            maximum_quads: 4,
            maximum_dimension: u32::MAX,
            maximum_pixels: u64::MAX,
            maximum_raster_samples: u64::MAX - 1,
        };
        let cover = Quad {
            positions: [[0.0, 0.0], [4.0e9, 0.0], [4.0e9, 4.0e9], [0.0, 4.0e9]],
            ..halo(0.1)
        };
        assert_eq!(
            SceneBundle::from_quads(1, 0, huge, [0.0; 4], [cover], open),
            Err(super::Error::LimitExceeded)
        );
    }

    #[test]
    fn skewed_quads_are_not_aligned_rectangles() {
        let mut quad = Quad::from(sprite(0, 0));
        quad.positions[1][1] = 0.5;
        assert!(quad.aligned_rect().is_none());
    }

    #[test]
    fn frames_are_nonempty_and_fit_the_largest_texture() {
        let framed = |frame| Quad {
            frame: Some(frame),
            ..Quad::from(sprite(0, 0))
        };
        let scene = |quad| {
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], [quad], SceneLimits::default())
        };
        let rect = |x, y, width, height| TextureRect {
            x,
            y,
            width,
            height,
        };
        assert!(scene(framed(rect(8_191, 0, 1, 1))).is_ok());
        assert!(scene(framed(rect(0, 0, 8_192, 8_192))).is_ok());
        for invalid in [
            rect(0, 0, 0, 1),
            rect(0, 0, 1, 0),
            rect(8_192, 0, 1, 1),
            rect(0, 8_191, 1, 2),
            rect(u32::MAX, 0, 1, 1),
            rect(0, 1, 1, u32::MAX),
        ] {
            assert_eq!(
                scene(framed(invalid)),
                Err(super::Error::InvalidValue),
                "{invalid:?}"
            );
        }
        // Sprites carry their frame into the quad.
        let sprite = Sprite {
            frame: Some(rect(2, 3, 4, 5)),
            ..sprite(0, 0)
        };
        assert_eq!(Quad::from(sprite).frame, Some(rect(2, 3, 4, 5)));
    }

    #[test]
    fn texture_rects_fit_inside_their_texture() {
        let rect = TextureRect {
            x: 60,
            y: 0,
            width: 4,
            height: 64,
        };
        assert!(rect.fits(64, 64));
        assert!(!rect.fits(63, 64));
        assert!(!rect.fits(64, 63));
        assert!(TextureRect::whole(64, 64).fits(64, 64));
        assert!(!TextureRect::whole(0, 64).fits(64, 64));
        let huge = TextureRect {
            x: u32::MAX,
            y: 0,
            width: u32::MAX,
            height: 1,
        };
        assert!(!huge.fits(u32::MAX, u32::MAX));
    }

    #[test]
    fn sprite_sheets_number_frames_row_by_row() {
        let sheet = SpriteSheet::grid(64, 64, 13, 21);
        assert_eq!(sheet.frame_count(), Some(273));
        assert_eq!(
            sheet.frame(0),
            Some(TextureRect {
                x: 0,
                y: 0,
                width: 64,
                height: 64
            })
        );
        assert_eq!(
            sheet.frame(14),
            Some(TextureRect {
                x: 64,
                y: 64,
                width: 64,
                height: 64
            })
        );
        assert_eq!(sheet.frame(272), sheet.frame_at(12, 20));
        assert_eq!(sheet.frame(273), None);
        assert_eq!(sheet.frame_at(13, 0), None);
        assert_eq!(sheet.frame_at(0, 21), None);
        let spaced = SpriteSheet {
            origin: [2, 3],
            frame_size: [8, 10],
            spacing: [1, 2],
            columns: 4,
            rows: 2,
        };
        assert_eq!(
            spaced.frame(5),
            Some(TextureRect {
                x: 2 + 9,
                y: 3 + 12,
                width: 8,
                height: 10
            })
        );
        // Empty frames, empty grids and coordinates past u32 have no frames.
        assert_eq!(SpriteSheet::grid(0, 8, 2, 2).frame(0), None);
        assert_eq!(SpriteSheet::grid(8, 8, 0, 2).frame(0), None);
        assert_eq!(SpriteSheet::grid(8, 8, u32::MAX, 2).frame_count(), None);
        // Frames stay addressable when the count overflows.
        let wide = SpriteSheet::grid(1, 1, u32::MAX, 2);
        assert_eq!(
            wide.frame(0),
            Some(TextureRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1
            })
        );
        assert_eq!(
            wide.frame(u32::MAX).map(|frame| (frame.x, frame.y)),
            Some((0, 1))
        );
        assert_eq!(SpriteSheet::grid(u32::MAX, 8, 2, 1).frame(1), None);
        let edge = SpriteSheet {
            origin: [u32::MAX - 8, 0],
            ..SpriteSheet::grid(8, 8, 1, 1)
        };
        assert_eq!(edge.frame(0).map(|frame| frame.x), Some(u32::MAX - 8));
        let past = SpriteSheet {
            origin: [u32::MAX - 7, 0],
            ..SpriteSheet::grid(8, 8, 1, 1)
        };
        assert_eq!(past.frame(0), None);
        // Frame 0 ignores spacing, however large.
        let spaced_out = SpriteSheet {
            spacing: [u32::MAX, u32::MAX],
            ..SpriteSheet::grid(1, 1, 2, 2)
        };
        assert_eq!(
            spaced_out.frame(0),
            Some(TextureRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1
            })
        );
        assert_eq!(spaced_out.frame(1), None);
    }

    #[test]
    fn spots_neither_glow_nor_pick() {
        let compile = |quad| {
            SceneBundle::from_quads(
                1,
                0,
                Viewport {
                    width: 1,
                    height: 1,
                    scale_milli: 1_000,
                },
                [0.0; 4],
                vec![quad],
                SceneLimits::default(),
            )
            .is_ok()
        };
        let spot = Quad {
            spot: true,
            pickable: false,
            ..sprite(0, 0).into()
        };
        assert!(compile(spot));
        assert!(!compile(Quad {
            pickable: true,
            ..spot
        }));
        assert!(!compile(Quad {
            glow: Some(Glow {
                color: [1.0; 4],
                radius_uv: [0.0; 2],
            }),
            ..spot
        }));
    }

    #[test]
    fn shade_is_bounded_and_not_for_glows() {
        let render = |quad: Quad| {
            SceneBundle::from_quads(1, 0, viewport(), [0.0; 4], [quad], SceneLimits::default())
        };
        let shaded = |shade| Quad {
            shade: [1.0, shade, 1.0, 1.0],
            light: None,
            ..Quad::from(sprite(1, 1))
        };
        for shade in [0.0, 1.0, super::MAXIMUM_SHADE] {
            assert!(render(shaded(shade)).is_ok());
        }
        for shade in [-0.1, 2.1, f32::NAN, f32::INFINITY] {
            assert_eq!(render(shaded(shade)), Err(super::Error::InvalidValue));
        }
        let halo = |shade| Quad {
            glow: Some(Glow {
                color: [1.0; 4],
                radius_uv: [0.1; 2],
            }),
            pickable: false,
            ..shaded(shade)
        };
        assert!(render(halo(1.0)).is_ok());
        assert_eq!(render(halo(0.5)), Err(super::Error::InvalidValue));
    }

    #[test]
    fn only_plain_copies_have_lines() {
        let line = super::EdgeLine {
            color: [1.0; 4],
            inner: [0.0, 0.0, 0.0, 0.5],
            step_uv: [0.25, 1.0],
            light: 0.5,
        };
        let copy = Quad {
            pickable: false,
            reveal: Reveal::Copy,
            line: LinePlace::new(1),
            ..Quad::from(sprite(0, 0))
        };
        let relief = super::QuadRelief {
            resource_id: ResourceId(2),
            resource_revision: 1,
            resource_digest: Digest256([2; 32]),
            origin: [0; 2],
            ways: [[[0.0, 0.0, 8.0, 2.0]; 3]; 4],
        };
        let limited = |lines, quad, maximum_quads| {
            let tables = SceneTables {
                reliefs: vec![relief],
                lines,
                ..SceneTables::default()
            };
            let limits = SceneLimits {
                maximum_quads,
                ..SceneLimits::default()
            };
            SceneBundle::from_tables(1, 0, viewport(), [0.0; 4], tables, [quad], limits)
        };
        let scene = |lines, quad| limited(lines, quad, SceneLimits::default().maximum_quads);
        let one = super::EdgeLine {
            inner: [0.0; 4],
            ..line
        };
        let lines = || vec![one, line];
        let samples = |quad| scene(lines(), quad).unwrap().raster_samples();
        let plain = samples(Quad { line: None, ..copy });
        assert!(plain > 0);
        assert_eq!(samples(copy), 25 * plain);
        let first = LinePlace::new(0);
        assert_eq!(
            samples(Quad {
                line: first,
                ..copy
            }),
            9 * plain
        );
        let drawn = scene(lines(), copy).unwrap();
        assert_eq!(drawn.line_of(&drawn.quads()[0]), Some(&line));

        let mut bad = vec![
            // Not in the list.
            Quad {
                line: LinePlace::new(2),
                ..copy
            },
            Quad {
                shade: [0.5; 4],
                ..copy
            },
            Quad {
                color: [1.0, 1.0, 1.0, 0.5],
                ..copy
            },
            Quad {
                grayscale: 0.5,
                ..copy
            },
            Quad {
                water: Some(super::QuadWater {
                    at: [[0.0; 2]; 4],
                    time: 0.0,
                    ripple: 0.0,
                    glint: 0.0,
                }),
                ..copy
            },
            Quad {
                relief: Some(0),
                ..copy
            },
        ];
        bad.extend(
            [Reveal::None, Reveal::Seen, Reveal::Aside].map(|reveal| Quad { reveal, ..copy }),
        );
        let wrong = [f32::NAN, -0.1, 1.1];
        let steps = wrong.iter().chain(&[0.0]).map(|step| super::EdgeLine {
            step_uv: [0.5, *step],
            ..line
        });
        let lights = wrong.map(|light| super::EdgeLine { light, ..line });
        let colors = wrong.map(|red| super::EdgeLine {
            color: [red, 0.0, 0.0, 1.0],
            ..line
        });
        let inner = wrong.map(|red| super::EdgeLine {
            inner: [red, 0.0, 0.0, 1.0],
            ..line
        });
        for quad in bad {
            let refused = scene(lines(), quad);
            assert_eq!(refused, Err(super::Error::InvalidValue), "{quad:?}");
        }
        // Whether a quad uses them or not.
        for bad in steps.chain(lights).chain(colors).chain(inner) {
            let refused = scene(vec![one, line, bad], copy);
            assert_eq!(refused, Err(super::Error::InvalidValue), "{bad:?}");
        }
        let many = |count| scene(vec![line; count], copy).map(|scene| scene.lines().len());
        assert_eq!(many(65_535), Ok(65_535));
        let refused = many(65_536).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "a scene holds at most 65535 hidden lines"
        );
        // The list is bounded as quads are too.
        assert!(limited(lines(), copy, 2).is_ok());
        let refused = limited(vec![line; 3], copy, 2);
        assert_eq!(refused, Err(super::Error::LimitExceeded));
        let places = [0, 65_534].map(|index| LinePlace::new(index).map(LinePlace::index));
        assert_eq!(places, [Some(0), Some(65_534)]);
        assert_eq!(LinePlace::new(65_535), None);
        assert_eq!(LinePlace::new(usize::MAX), None);
    }

    #[test]
    fn only_art_below_the_interface_shows_through() {
        let art = Quad {
            pickable: false,
            reveal: Reveal::Copy,
            ..Quad::from(sprite(0, 0))
        };
        let scene = |quad| {
            SceneBundle::from_quads(
                1,
                0,
                Viewport {
                    width: 4,
                    height: 4,
                    scale_milli: 1_000,
                },
                [0.0; 4],
                [quad],
                SceneLimits::default(),
            )
        };
        assert!(scene(art).unwrap().reveals());
        let seen = Quad {
            pickable: true,
            reveal: Reveal::Seen,
            ..art
        };
        assert!(!scene(seen).unwrap().reveals());
        for bad in [
            Quad {
                pickable: true,
                ..art
            },
            Quad { spot: true, ..art },
            Quad {
                layer: Layer::Interface,
                ..art
            },
            Quad {
                glow: Some(Glow {
                    color: [1.0; 4],
                    radius_uv: [0.0; 2],
                }),
                ..art
            },
        ] {
            assert_eq!(scene(bad), Err(super::Error::InvalidValue));
        }
    }
}
