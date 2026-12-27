// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

//! Compiles a game-neutral tile-world view into an ordered [`SceneBundle`].
//!
//! The compiler is pure and deterministic: it owns projection (isometric or
//! top-down), terrain stretching, draw order, animation frame selection and
//! object effects, and produces textured quads for any renderer backend.

mod differences;
mod effects;
mod effects_placed;
mod effects_way;
mod faces;
mod kept;
mod land;
mod large;
mod levels;
mod light;
mod pictures;
mod repair;
mod retained;
mod round_fog;
mod shapes;
mod sky;
mod storeys;
mod surfaces;
mod terrain;

pub use effects::{
    Aim, Births, EFFECT_LIFE_MILLIS, Effect, EffectError, EffectMoment, EffectParticle,
    EffectPlace, EffectPoint, EffectProblem, EffectSource, EffectSpec, EmitterShape, EmitterSpec,
    Landing, MAXIMUM_EFFECT_EMITTERS, MAXIMUM_EFFECT_POINTS, MAXIMUM_EFFECT_RADIUS,
    MAXIMUM_EMITTER_PARTICLES, MAXIMUM_PARTICLE_CLIMB, MAXIMUM_PARTICLE_DRAG,
    MAXIMUM_PARTICLE_FRAMES, MAXIMUM_PARTICLE_SIZE, MAXIMUM_PARTICLE_SPEED, MAXIMUM_PARTICLE_TURNS,
    ParticleLook, Sway,
};
pub use effects_placed::{EffectArt, EffectStyle, MAXIMUM_WORLD_EFFECTS, PlacedEffect};
use effects_placed::{Particles, effects_ok};
pub use effects_way::{EffectMove, EffectWay};
pub use faces::{MAXIMUM_LIGHT_TILE_DISTANCE, MAXIMUM_OBJECT_FACES, ObjectFace, WallTop};
use faces::{faces_ok, faces_reach};
pub use levels::{
    Cutaway, FogField, FogStyle, Level, MAXIMUM_CUTAWAY_TILES, MAXIMUM_LEVELS, Visibility,
};
pub use light::{
    AmbientField, Flicker, Light, Lighting, MAXIMUM_LIGHT_HEIGHT, MAXIMUM_LIGHT_RADIUS,
    MAXIMUM_LIGHTS, MAXIMUM_LIT_SAMPLES, Wall, WallField,
};
use pictures::pictures_ok;
pub use pictures::{GroundPicture, GroundPictureError};
pub use retained::{GroundTile, RetainedWorld, UpdateError, WorldUpdate};
pub use round_fog::{MAXIMUM_ROUND_FOG_REACH, RoundFog};
pub use shapes::{
    BlockShape, EaveShape, Frame, MAXIMUM_MOUND_STEPS, MAXIMUM_PANES, Material, MoundShape,
    Opening, Pane, Shape, ShapeArt, ShapePlace, Side, WallShape, WallSide, shape_faces,
};
pub use sky::{MAXIMUM_SHADOW_TILES, MAXIMUM_SKY_LIGHTS, Sky, SkyLight};
pub use surfaces::MAXIMUM_SURFACES;
pub use terrain::{CliffArt, SlopeLight};

use kept::{Kept, Name, Wanted};
pub use land::{Cover, LandField, LandPart, LandTile, TileRect};
use land::{LandCache, LandLayer, kinds_ok, land_ok};
use large::{AllStrips, Part};
use levels::{cut_away, levels_ok, sight_ok};
use light::{LightCache, TILE_OFFSET, level_name, light_ok, light_quads};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    sync::Arc,
};
use storeys::{Charges, Cut, Cuts, Cutter, Floors};
use surfaces::{SurfaceKey, Terrain};
use terrain::{FacePiece, MAXIMUM_FACE_PARTS};
use tilewright_scene::{
    Bloom, CoverWay, Digest256, EdgeLine, GLOW_SAMPLES_PER_PIXEL, Glow, Grade, Layer, LinePlace,
    MAXIMUM_BLOOM_RADIUS, MAXIMUM_COVER_KINDS, MAXIMUM_SCENE_LINES, MAXIMUM_SCENE_TEXTURES,
    MAXIMUM_SHADE, Quad, QuadCover, QuadLight, QuadWater, ResourceId, Reveal, Sampling,
    SceneBundle, SceneLimits, SceneTables, SemanticId, TextureRect, Viewport, WATER_REPEAT,
};

/// Most frames one animation may list.
pub const MAXIMUM_ANIMATION_FRAMES: usize = 1_024;

/// Most cells a view's height field may hold (2,048 × 2,048).
pub const MAXIMUM_HEIGHT_FIELD_CELLS: usize = 1 << 22;

/// Art pixels by which bent isometric ground overlaps its neighbours.
pub const SEAM_BLEED_PX: f64 = 1.0;

/// How tiles project to the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Projection {
    /// A 2:1 diamond projection. `tile_width` × `tile_height` is the diamond
    /// size in pixels; tiles step by half of each per tile axis.
    Isometric { tile_width: u32, tile_height: u32 },
    /// Square tiles, `tile_size` pixels on each side.
    TopDown { tile_size: u32 },
}

/// The view's camera. `center` is in plane tile coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub projection: Projection,
    pub center: [f64; 2],
    /// Screen pixels per art pixel; integers keep pixel art crisp.
    pub zoom: f32,
    pub width: u32,
    pub height: u32,
    pub sampling: Sampling,
}

/// A texture the consumer has already resolved into a resource identity.
///
/// The ID, revision and digest are nonzero, and each side is between 1 and
/// [`SceneLimits::maximum_dimension`] pixels. [`compile`] checks every
/// animation frame, whether or not the clock selects it.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TextureRef {
    pub id: ResourceId,
    pub revision: u64,
    pub digest: Digest256,
    pub width: u32,
    pub height: u32,
}

/// How an object's art sits on its tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Anchor {
    /// Ground art covering the tile: a diamond in isometric projection, the
    /// tile square in top-down. Isometric ground bends with terrain heights;
    /// top-down ground shifts up by its tile's height without bending.
    ///
    /// Ground keeps the neutral offset, `z`, scale and rotation and has no
    /// glow; isometric ground covers exactly one tile, and no ground footprint
    /// covers a tile the height field marks as having none. [`compile`] rejects
    /// other values rather than ignoring them.
    Ground,
    /// Art standing on the tile: its bottom centre, or the frame's
    /// [`pivot`](AnimationFrame::pivot), sits at the front of the object's
    /// footprint, raised by the tile's height and the object's `z`. With
    /// [`Stretch::linked_corners`], isometric art without faces is raised by the
    /// height of the bent ground there instead.
    Standing,
}

/// How far a [pivot](AnimationFrame::pivot) may lie from the top left of its
/// frame along each axis, in the frame's pixels.
pub const MAXIMUM_PIVOT: f32 = 16_384.0;

/// Longest pass through an animation's frames, in milliseconds: the sum of
/// its frame durations (about 49.7 days).
pub const MAXIMUM_ANIMATION_PERIOD_MILLIS: u64 = u32::MAX as u64;

/// One frame of an [`Animation`]: a texture, or one rectangle of it such as
/// a sprite-sheet or atlas frame, shown for `millis` milliseconds.
///
/// The frame's size is the rectangle's when it has one, and the texture's
/// otherwise; anchoring, scale, glow and picking all use that size. A
/// rectangle must be nonempty and lie inside the texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationFrame {
    pub texture: TextureRef,
    /// The part of the texture the frame shows; `None` shows all of it.
    pub rect: Option<TextureRect>,
    /// How long the frame shows. Frames of a multi-frame animation last at
    /// least 1 ms each, unless every frame lasts 0 ms, which shows the first
    /// frame only.
    pub millis: u32,
    /// The point of the frame that lies where its object is anchored, in the
    /// frame's own pixels to the right of and down from its top left corner.
    /// `None` is the middle of the bottom edge, wherever that is for the
    /// frame's size. Frames of different sizes, or trimmed ones, hold still
    /// if each names the same point of what it shows.
    ///
    /// It may lie outside the frame, up to [`MAXIMUM_PIVOT`] away, and scales
    /// with the object. It moves the picture with its glow, and so what is
    /// picked, but not the object's shadows or place in the order. The
    /// picture takes the light where it then lies, as with
    /// [`offset_px`](WorldObject::offset_px). Rotation still turns the placed
    /// picture around its own centre.
    ///
    /// Where an art pixel covers a whole number of screen pixels, the art's
    /// edges lie on whole pixels as without a pivot. At other scales and zooms
    /// the pivot does, so that frames still hold still. Renderers round each
    /// edge to 1/256 px, so at a zoom with many decimals, as in a pinch, frames
    /// of other sizes may still differ in one row or column of pixels.
    ///
    /// So a pivot in the middle of the bottom edge is not quite the same as
    /// `None`: at those scales and zooms the two shift against each other by a
    /// pixel as the camera moves. Pictures that must stay together, such as the
    /// layers of a figure or its animations, all name a pivot or none.
    ///
    /// Standing art and isometric ground take one. [`compile`] rejects it on
    /// top-down ground, which is stretched over its footprint, and on an
    /// object with [`faces`](WorldObject::faces).
    pub pivot: Option<[f32; 2]>,
}

impl TextureRef {
    fn valid(&self, limits: SceneLimits) -> bool {
        self.id.0 != 0
            && self.revision != 0
            && self.digest.0.iter().any(|byte| *byte != 0)
            && (1..=limits.maximum_dimension).contains(&self.width)
            && (1..=limits.maximum_dimension).contains(&self.height)
    }
}

impl AnimationFrame {
    fn rect_fits(&self) -> bool {
        self.rect
            .is_none_or(|rect| rect.fits(self.texture.width, self.texture.height))
    }

    /// A frame showing the whole texture.
    #[must_use]
    pub const fn whole(texture: TextureRef, millis: u32) -> Self {
        Self {
            texture,
            rect: None,
            millis,
            pivot: None,
        }
    }

    /// A frame showing one rectangle of the texture.
    #[must_use]
    pub const fn part(texture: TextureRef, rect: TextureRect, millis: u32) -> Self {
        Self {
            texture,
            rect: Some(rect),
            millis,
            pivot: None,
        }
    }

    /// The frame's width and height in texels.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        match self.rect {
            Some(rect) => (rect.width, rect.height),
            None => (self.texture.width, self.texture.height),
        }
    }

    /// The pivot, or the middle of the bottom edge without one.
    fn pivot_point(&self) -> [f64; 2] {
        let (width, height) = self.size();
        self.pivot
            .map_or([f64::from(width) / 2.0, f64::from(height)], |pivot| {
                pivot.map(f64::from)
            })
    }
}

/// How an animation runs through its frames as the clock advances.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum AnimationMode {
    /// First to last, then from the first again.
    #[default]
    Loop,
    /// First to last and back again, without showing either end frame twice
    /// in a row: frames 0, 1, 2, 1, 0, 1, … for three frames.
    PingPong,
    /// First to last once, from clock 0, then the last frame for good. The
    /// object's phase is ignored, so every such object starts together.
    Once,
}

/// Animation frames chosen by the view clock.
///
/// The animation's time is the view clock plus `phase_millis` (except in
/// [`AnimationMode::Once`], which ignores the phase). Frame `i` shows from
/// the sum of the durations before it until that sum plus its own duration,
/// so every backend shows the same frame at the same clock. A pass through
/// the frames lasts at most [`MAXIMUM_ANIMATION_PERIOD_MILLIS`].
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    pub frames: Vec<AnimationFrame>,
    pub mode: AnimationMode,
    pub phase_millis: u32,
}

impl Animation {
    /// One whole texture that never changes.
    #[must_use]
    pub fn still(texture: TextureRef) -> Self {
        Self {
            frames: vec![AnimationFrame::whole(texture, 0)],
            mode: AnimationMode::Loop,
            phase_millis: 0,
        }
    }

    /// A loop of whole textures, each shown for `frame_millis`; 0 shows the
    /// first texture only. This is the 0.9 animation.
    #[must_use]
    pub fn uniform(
        textures: impl IntoIterator<Item = TextureRef>,
        frame_millis: u32,
        phase_millis: u32,
    ) -> Self {
        Self {
            frames: textures
                .into_iter()
                .map(|texture| AnimationFrame::whole(texture, frame_millis))
                .collect(),
            mode: AnimationMode::Loop,
            phase_millis,
        }
    }

    /// A loop of rectangles of one texture, such as frames of a
    /// [`tilewright_scene::SpriteSheet`], each shown for `frame_millis`.
    #[must_use]
    pub fn sheet(
        texture: TextureRef,
        rects: impl IntoIterator<Item = TextureRect>,
        frame_millis: u32,
        phase_millis: u32,
    ) -> Self {
        Self {
            frames: rects
                .into_iter()
                .map(|rect| AnimationFrame::part(texture, rect, frame_millis))
                .collect(),
            mode: AnimationMode::Loop,
            phase_millis,
        }
    }

    /// The index of the frame [`compile`] shows at `clock_millis`.
    ///
    /// For a valid animation (see [`Self::validate`]) this is the frame
    /// drawn; for any other it is still an index below the frame count, or
    /// 0 with no frames. It costs O(n) for n frames and allocates their
    /// running sums; [`compile`] shares the same choice without allocating
    /// per object.
    #[must_use]
    pub fn frame_index_at(&self, clock_millis: u64) -> usize {
        self.locate(&self.ends(), clock_millis).0
    }

    /// The first clock after `clock_millis` at which [`Self::frame_index_at`]
    /// changes, for driving a timed redraw or single-stepping.
    ///
    /// `None` when the frame never changes again: a still or single frame,
    /// frames that all last 0 ms, a [`AnimationMode::Once`] animation on
    /// its last frame, or a change that would fall past `u64::MAX`.
    ///
    /// This covers frame choice only. A [`GlowEffect`] pulse, and any other
    /// effect the view clock drives, changes on its own schedule, so a
    /// redraw timer must also wake for those and never sleep past them on
    /// this value alone.
    #[must_use]
    pub fn next_change_after(&self, clock_millis: u64) -> Option<u64> {
        let (_, remaining) = self.locate(&self.ends(), clock_millis);
        clock_millis.checked_add(remaining?)
    }

    /// How long the animation's clock-to-frame mapping takes to repeat: the
    /// total duration T for [`AnimationMode::Loop`], T plus the inner
    /// frames' durations for a [`AnimationMode::PingPong`] turn, and T, after
    /// which it holds its last frame, for [`AnimationMode::Once`]. `None`
    /// when the frame never changes: one frame, or frames that all last 0 ms.
    #[must_use]
    pub fn period_millis(&self) -> Option<u64> {
        let ends = self.ends();
        let count = ends.len();
        let total = ends.last().copied().unwrap_or(0);
        if count <= 1 || total == 0 {
            return None;
        }
        Some(match self.mode {
            AnimationMode::PingPong => total + (ends[count - 2] - ends[0]),
            AnimationMode::Loop | AnimationMode::Once => total,
        })
    }

    /// Whether any frame names its pivot.
    fn has_pivots(&self) -> bool {
        self.frames.iter().any(|frame| frame.pivot.is_some())
    }

    /// Checks the animation on its own as [`compile`] does, with the
    /// scene's dimension limit, and says what is wrong.
    ///
    /// Passing is necessary but not sufficient for a view to compile.
    /// [`compile`] also makes object-level checks that depend on the
    /// frames: a glow radius at most the smallest side of every frame, the
    /// span and raster-sample limits for each frame size with the object's
    /// zoom, scale, rotation and glow, and the frame and texture budgets
    /// across the whole view.
    ///
    /// # Errors
    /// Returns the first problem found, checking in turn the frame count,
    /// each frame's texture, rectangle and pivot, the period bound, and then 0 ms
    /// frames among timed ones.
    pub fn validate(&self, limits: SceneLimits) -> Result<(), AnimationError> {
        let frames = &self.frames;
        if frames.is_empty() {
            return Err(AnimationError::NoFrames);
        }
        if frames.len() > MAXIMUM_ANIMATION_FRAMES {
            return Err(AnimationError::TooManyFrames);
        }
        for (index, frame) in frames.iter().enumerate() {
            if !frame.texture.valid(limits) {
                return Err(AnimationError::InvalidTexture { frame: index });
            }
            if !frame.rect_fits() {
                return Err(AnimationError::RectOutsideTexture { frame: index });
            }
            let within = |value: &f32| value.abs() <= MAXIMUM_PIVOT;
            if !frame.pivot.is_none_or(|pivot| pivot.iter().all(within)) {
                return Err(AnimationError::InvalidPivot { frame: index });
            }
        }
        // At most `MAXIMUM_ANIMATION_FRAMES` durations of `u32`, so `u64`
        // holds the sum.
        let total: u64 = frames.iter().map(|frame| u64::from(frame.millis)).sum();
        if total > MAXIMUM_ANIMATION_PERIOD_MILLIS {
            return Err(AnimationError::PeriodTooLong);
        }
        if frames.len() > 1
            && total > 0
            && let Some(index) = frames.iter().position(|frame| frame.millis == 0)
        {
            return Err(AnimationError::ZeroDuration { frame: index });
        }
        Ok(())
    }

    /// The running sums of the frame durations.
    fn ends(&self) -> Vec<u64> {
        let mut ends = Vec::with_capacity(self.frames.len());
        self.ends_into(&mut ends);
        ends
    }

    /// Replaces `ends` with the running sums of the frame durations:
    /// `ends[i]` is the sum up to and including frame `i`, saturating.
    fn ends_into(&self, ends: &mut Vec<u64>) {
        ends.clear();
        ends.extend(self.frames.iter().scan(0_u64, |sum, frame| {
            *sum = sum.saturating_add(u64::from(frame.millis));
            Some(*sum)
        }));
    }

    /// The frame shown at `clock_millis`, given `ends` from
    /// [`Self::ends_into`], and how many milliseconds later the choice
    /// changes (`None`: never). It is one binary search: O(log n) for n
    /// frames. Every public query and [`compile`] go through it.
    ///
    /// Valid animations have at least one frame, sums within
    /// [`MAXIMUM_ANIMATION_PERIOD_MILLIS`] and, when they move, at least
    /// 1 ms per frame. Other inputs still give an index below the frame
    /// count: the sums never decrease, so no subtraction underflows.
    fn locate(&self, ends: &[u64], clock_millis: u64) -> (usize, Option<u64>) {
        let count = ends.len();
        let total = ends.last().copied().unwrap_or(0);
        if count <= 1 || total == 0 {
            return (0, None);
        }
        // The frame whose span holds animation time `time` (< total), and
        // the time left until its span ends.
        let forward = |time: u64| {
            let index = ends.partition_point(|end| *end <= time);
            (index, ends[index] - time)
        };
        // Widened so a clock near `u64::MAX` keeps its phase.
        let shifted = u128::from(clock_millis) + u128::from(self.phase_millis);
        #[allow(clippy::cast_possible_truncation)]
        match self.mode {
            AnimationMode::Loop => {
                let (index, left) = forward((shifted % u128::from(total)) as u64);
                (index, Some(left))
            }
            AnimationMode::Once if clock_millis >= total => (count - 1, None),
            AnimationMode::Once => {
                let (index, left) = forward(clock_millis);
                // The last frame holds once reached.
                (index, (index + 1 < count).then_some(left))
            }
            AnimationMode::PingPong => {
                // Forward through every frame, then back through the inner
                // ones (none with two frames), so the end frames show once
                // per turn.
                let inner_end = ends[count - 2];
                let period = total + (inner_end - ends[0]);
                let time = (shifted % u128::from(period)) as u64;
                if time < total {
                    let (index, left) = forward(time);
                    (index, Some(left))
                } else {
                    // Time on the way back, mirrored onto the way forward:
                    // the last millisecond of the inner frames first. The
                    // frame is left once the mirror passes its start.
                    let mirrored = inner_end - 1 - (time - total);
                    let (index, _) = forward(mirrored);
                    let start = ends[index - 1];
                    (index, Some(mirrored - start + 1))
                }
            }
        }
    }
}

/// Why [`Animation::validate`] refuses an animation. Frame indices count
/// from 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum AnimationError {
    /// The animation lists no frames.
    NoFrames,
    /// It lists more than [`MAXIMUM_ANIMATION_FRAMES`] frames.
    TooManyFrames,
    /// A frame's texture has a zero ID, revision or digest, or a side
    /// outside 1 to the scene's dimension limit.
    InvalidTexture { frame: usize },
    /// A frame's rectangle is empty or does not lie inside its texture.
    RectOutsideTexture { frame: usize },
    /// A frame's pivot is not finite or lies more than [`MAXIMUM_PIVOT`]
    /// from the frame's top left corner.
    InvalidPivot { frame: usize },
    /// A frame lasts 0 ms while other frames last longer.
    ZeroDuration { frame: usize },
    /// The frame durations sum past [`MAXIMUM_ANIMATION_PERIOD_MILLIS`].
    PeriodTooLong,
}

impl fmt::Display for AnimationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFrames => write!(formatter, "lists no frames"),
            Self::TooManyFrames => write!(
                formatter,
                "lists more than {MAXIMUM_ANIMATION_FRAMES} frames"
            ),
            Self::InvalidTexture { frame } => {
                write!(
                    formatter,
                    "frames[{frame}]: invalid texture identity or size"
                )
            }
            Self::RectOutsideTexture { frame } => write!(
                formatter,
                "frames[{frame}]: rect is empty or does not lie inside its texture"
            ),
            Self::InvalidPivot { frame } => write!(
                formatter,
                "frames[{frame}]: pivot is not two numbers from -{MAXIMUM_PIVOT} to {MAXIMUM_PIVOT}"
            ),
            Self::ZeroDuration { frame } => write!(
                formatter,
                "frames[{frame}]: lasts 0 ms while other frames last longer"
            ),
            Self::PeriodTooLong => write!(
                formatter,
                "frame durations sum past {MAXIMUM_ANIMATION_PERIOD_MILLIS} ms"
            ),
        }
    }
}

impl std::error::Error for AnimationError {}

/// A coloured halo around an object's silhouette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlowEffect {
    /// Halo colour; alpha is the peak strength.
    pub color: [f32; 4],
    /// Radius in art pixels, at most the width and height of every
    /// animation frame (its rectangle's, for a sheet frame).
    pub radius_px: f32,
    /// Pulse period in milliseconds; 0 is steady.
    pub pulse_millis: u32,
}

/// One object to draw.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, PartialEq)]
pub struct WorldObject {
    /// Picking identity: nonzero and unique within a view.
    pub semantic_id: SemanticId,
    /// Head tile in plane coordinates.
    pub tile: [i64; 2],
    /// Tiles covered along x and y; at least 1 × 1, and exactly 1 × 1 for
    /// isometric ground: cut a picture over several tiles into one-tile
    /// pictures. Of standing art, the tiles it fills from the ground up: what stands on one spot and only
    /// spreads above, such as a tree, covers the tile of its foot. Under
    /// [`WorldView::cut_at_floors`] a floor over some of the tiles ends the art
    /// above those only, and one beside a foot leaves the art whole.
    pub footprint: [u16; 2],
    /// Position in the profile's render-layer order.
    pub layer_rank: u16,
    pub sub_layer: i16,
    pub anchor: Anchor,
    pub animation: Animation,
    /// Extra screen offset in art pixels.
    pub offset_px: [f32; 2],
    /// Extra elevation in height units.
    pub z: i32,
    pub scale: [f32; 2],
    /// Clockwise rotation around the art's centre.
    pub rotation_degrees: f32,
    pub alpha: f32,
    pub tint: [f32; 3],
    pub grayscale: f32,
    pub glow: Option<GlowEffect>,
    /// Draw the object a second time after the standing art of the next
    /// diagonal (isometric) or after the next row (top-down), so tall art
    /// is not cut by later neighbours.
    ///
    /// Isometric views draw flat ground before the standing art behind it,
    /// so there the repeat only matters for raised ground or standing art
    /// on the next diagonal. There, objects under any higher level of the
    /// view, or higher surface of their level, draw once: the repeat would
    /// cover its floors.
    ///
    /// Double draw is for opaque art. The repeat composites over the first
    /// copy, so [`compile`] rejects it together with `alpha < 1` or a glow.
    /// Translucent texels inside double-drawn art still composite twice by
    /// design.
    pub double_draw: bool,
    pub pickable: bool,
    /// The level the object is on: 0, or a key of [`WorldView::levels`].
    pub level: i16,
    /// The surface of its level the object is on: 0, the level's own ground, or
    /// one of [`WorldView::surfaces`]. Its ground, height, contact shadow and
    /// cliffs are that surface's.
    pub surface: u16,
    /// Covers its own level, as a roof does, so a [`Cutaway`] on that level
    /// can open it.
    pub overhead: bool,
    /// Standing art that others stand on, such as a bed: in isometric views
    /// it draws before whoever stands on its tiles, not only before those on its
    /// front one. Meant for low art of 1 × 2 or 2 × 1 tiles on level ground:
    /// whoever stands behind it, right beside its front tile, may show in front
    /// of its edge, and art of 2 × 2 still covers who stands on its rear tile.
    /// Larger floors are ground.
    pub underfoot: bool,
    /// Art for the cliff faces under the tile, for ground of one tile. A
    /// face shows wherever the terrain drops at a hard edge in front of it.
    pub cliff: Option<CliffArt>,
    /// Shines by itself, as a flame does: it takes no light, so it shows at
    /// full brightness in the dark. It lights nothing around it; a [`Light`]
    /// does.
    pub emissive: bool,
    /// Casts a shadow in the light of the [`Sky`], for art that has none
    /// painted in.
    pub shadow: Option<Shadow>,
    /// Darkens the ground right under standing art, whatever the light, so
    /// that it does not seem to float.
    pub contact: Option<ContactShadow>,
    /// Moves ripples and glints over the art of ground, in its light.
    pub water: Option<Water>,
    /// The kind of surface this is for what lies on it, by its place in
    /// [`Cover::kinds`]; `None`, the default, for one that stays bare. Only for
    /// ground without water and for objects with [`Self::faces`], if they take
    /// light. Of those faces, upright ones and those that look down stay bare.
    ///
    /// Objects of the level's own ground lie as open as [`LandTile::open`] says,
    /// and [`Self::overhead`] ones and those of further surfaces as
    /// [`LandTile::open_above`] does. The top of a wall lies as the less open one
    /// of the two tiles beside it, so it is bare if one of them is a room.
    pub cover: Option<u8>,
    /// How strongly standing art shows where other art covers it, from 0, not
    /// at all, to 1. The parts in sight stay as they are. The object's glow
    /// and contact shadow do not show through, and neither do objects that
    /// the [`Cutaway`] opens or the fog hides. Where several such objects are
    /// covered, only the front one shows, and none shows through another in
    /// sight. Clicks still pick what covers it. Art whose `alpha`, times the
    /// opacity of its cutaway, is below 0.5 does not count as a cover, and
    /// neither does art that does not [`hide`](Self::hides), but the
    /// translucent parts of a texture do.
    pub show_through: f32,
    /// Shows lines along the edge of standing art where other art covers it, in
    /// place of the art itself. All that `show_through` says holds for them too,
    /// and an object has only one of the two.
    pub hidden_line: Option<HiddenLine>,
    /// Whether standing art counts as a cover for `show_through` and
    /// `hidden_line`. Small things such as grass and lamp posts are better
    /// without: they hide nobody, and would show specks of who stands behind.
    /// They still draw over what is behind them.
    pub hides: bool,
    /// Draws these flat faces, in this order, instead of the animation's art,
    /// for things with a shape such as walls and roofs. At most
    /// [`MAXIMUM_OBJECT_FACES`], and only for standing objects with a still
    /// animation, which is not drawn, and without a pivot, scale, rotation,
    /// glow, contact shadow, `show_through`, `hidden_line` or `double_draw`.
    ///
    /// Within a strip of a tile they keep this order. An object of several
    /// tiles draws strip by strip, as pictures do, so a long wall is best one
    /// object a tile.
    pub faces: Vec<ObjectFace>,
    /// Shows a part of this one of [`WorldView::ground_pictures`] on each tile,
    /// for ground, instead of art of its own: the animation then lists no
    /// frames. In isometric views the ground is cut exactly to its tile, on
    /// slopes and bent ground too. In top-down views a footprint takes one quad
    /// for each repeat of the picture under it, at most 28,672: beyond that the
    /// view exceeds the limits, so use a picture over more tiles or several
    /// objects.
    pub picture: Option<u16>,
}

/// Most art pixels a [`HiddenLine`] can be thick.
pub const MAXIMUM_LINE_WIDTH: f32 = 16.0;

/// The lines that [`WorldObject::hidden_line`] shows. They lie on the art, along
/// its edge, and not around it. Gaps in the art of at most two widths are taken
/// for flaws and get no line. The object's `alpha` fades them; its `tint` and
/// `grayscale` do not change them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HiddenLine {
    /// Colour of the line at the edge.
    pub color: [f32; 4],
    /// Colour of a second line right inside the first, such as a dark one that
    /// sets off a pale one; without alpha there is none.
    pub inner: [f32; 4],
    /// How thick each line is, from 0 to [`MAXIMUM_LINE_WIDTH`], in art pixels
    /// of the world, whatever the object's `scale`. It is rounded to whole
    /// pixels of the screen and is at least one.
    pub width: f32,
    /// How much of the light on the object and of the fog's tint the lines take,
    /// from 0, where they shine, to 1. The fog's greyscale does not change them.
    pub light: f32,
}

impl Default for HiddenLine {
    /// One white line, an art pixel thick, that shines.
    fn default() -> Self {
        Self {
            color: [1.0; 4],
            inner: [0.0; 4],
            width: 1.0,
            light: 0.0,
        }
    }
}

impl HiddenLine {
    /// Most samples a pixel of the copy takes that draws it.
    fn samples_per_pixel(self) -> u64 {
        let line = EdgeLine {
            color: self.color,
            inner: self.inner,
            step_uv: [1.0; 2],
            light: self.light,
        };
        line.samples_per_pixel()
    }

    fn valid(&self) -> bool {
        unit(&self.color)
            && unit(&self.inner)
            && (0.0..=MAXIMUM_LINE_WIDTH).contains(&self.width)
            && unit(&[self.light])
    }
}

/// Water on ground. Its pattern lies over the tiles and runs on from one to
/// the next where all of this is the same. The art keeps its outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    /// About how long its waves are, in tiles: from 0.25 to 64.
    pub size: f32,
    /// How fast they move, from 0 to 8. At 1, waves pass about every 3
    /// seconds.
    pub speed: f32,
    /// Where the whole pattern drifts, in tiles a second along x and y, each
    /// from -16 to 16.
    pub flow: [f32; 2],
    /// How much ripples brighten and darken the art, from 0 to 1.
    pub ripple: f32,
    /// How bright the thin glints are, from 0 to 1.
    pub glint: f32,
}

impl Default for Water {
    fn default() -> Self {
        Self {
            size: 1.0,
            speed: 1.0,
            flow: [0.0; 2],
            ripple: 0.5,
            glint: 0.5,
        }
    }
}

/// A soft dark round spot on the ground, around the middle of an object's
/// footprint and moved by its `offset_px`. It stays on the ground whatever
/// the object's `z`, fades with the object and cannot be picked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContactShadow {
    /// Where it fades out, in tiles: above 0, and at most half the
    /// footprint's shorter side, so that it lies on the object's own ground.
    pub radius: f32,
    /// How dark its middle is, from 0 to 1.
    pub strength: f32,
}

/// The shape an object casts a shadow with: an upright column around the
/// middle of its footprint. The shadow falls away from every
/// [`SkyLight`] and turns with it, but not onto the object itself, nor onto the
/// ground of its own level that it covers. A view's shadows count up to
/// [`MAXIMUM_SHADOW_TILES`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// In art pixels, from 0 to [`MAXIMUM_LIGHT_HEIGHT`].
    pub height: f32,
    /// In tiles, above 0 and at most 8.
    pub radius: f32,
    /// How much of the light it stops, from 0 to 1.
    pub strength: f32,
}

impl WorldObject {
    /// An object with neutral effects.
    #[must_use]
    pub fn new(
        semantic_id: SemanticId,
        tile: [i64; 2],
        layer_rank: u16,
        anchor: Anchor,
        texture: TextureRef,
    ) -> Self {
        Self {
            semantic_id,
            tile,
            footprint: [1, 1],
            layer_rank,
            sub_layer: 0,
            anchor,
            animation: Animation::still(texture),
            offset_px: [0.0, 0.0],
            z: 0,
            scale: [1.0, 1.0],
            rotation_degrees: 0.0,
            alpha: 1.0,
            tint: [1.0, 1.0, 1.0],
            grayscale: 0.0,
            glow: None,
            double_draw: false,
            pickable: true,
            level: 0,
            surface: 0,
            overhead: false,
            underfoot: false,
            cliff: None,
            emissive: false,
            shadow: None,
            contact: None,
            water: None,
            cover: None,
            show_through: 0.0,
            hidden_line: None,
            hides: true,
            faces: Vec::new(),
            picture: None,
        }
    }

    /// Ground on one tile that shows its part of this one of
    /// [`WorldView::ground_pictures`], with neutral effects.
    #[must_use]
    pub fn pictured(
        semantic_id: SemanticId,
        tile: [i64; 2],
        layer_rank: u16,
        picture: u16,
    ) -> Self {
        let nothing = TextureRef {
            id: ResourceId(0),
            revision: 0,
            digest: Digest256([0; 32]),
            width: 0,
            height: 0,
        };
        let mut object = Self::new(semantic_id, tile, layer_rank, Anchor::Ground, nothing);
        object.animation.frames.clear();
        object.picture = Some(picture);
        object
    }

    /// Whether anything of it shows where other art covers it.
    fn shows_covered(&self) -> bool {
        self.show_through > 0.0 || self.hidden_line.is_some()
    }
}

/// Terrain height per tile for the area in view.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HeightField {
    pub origin: [i64; 2],
    pub width: u32,
    pub height: u32,
    /// Row-major; `None` means no ground on that tile, so no ground
    /// footprint may cover it. Tiles outside the field count as height 0.
    pub heights: Vec<Option<i32>>,
}

impl HeightField {
    /// A field with no heights; every tile counts as height 0.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            origin: [0, 0],
            width: 0,
            height: 0,
            heights: Vec::new(),
        }
    }

    /// The height of a tile, if the field has ground there.
    #[must_use]
    pub fn get(&self, x: i64, y: i64) -> Option<i32> {
        self.index(x, y)
            .and_then(|index| self.heights.get(index).copied().flatten())
    }

    fn index(&self, x: i64, y: i64) -> Option<usize> {
        let column = u32::try_from(x.checked_sub(self.origin[0])?).ok()?;
        let row = u32::try_from(y.checked_sub(self.origin[1])?).ok()?;
        if column >= self.width || row >= self.height {
            return None;
        }
        // Neither can overflow, as all three are far smaller.
        usize::try_from(u64::from(row) * u64::from(self.width) + u64::from(column)).ok()
    }

    /// Whether the tiles around one that have ground are all as high as it is.
    fn level_around(&self, [x, y]: [i64; 2], own: i32) -> bool {
        let same = |height: &Option<i32>| height.is_none_or(|height| height == own);
        let row = |y: i64| {
            // Three tiles in a row, if the field has them all.
            let first = self.index(x - 1, y)?;
            self.index(x + 1, y)?;
            self.heights.get(first..=first + 2)
        };
        (y - 1..=y + 1).all(|y| match row(y) {
            Some(heights) => heights.iter().all(same),
            None => (x - 1..=x + 1).all(|x| same(&self.get(x, y))),
        })
    }
}

/// Prefix sums of a height field's holes, so whether a rectangle of tiles
/// covers one is answered in constant time.
struct Holes {
    /// Whether tiles outside the field have ground, as a level's do.
    open: bool,
    origin: [i64; 2],
    width: usize,
    height: usize,
    /// `(width + 1) × (height + 1)` running counts; empty when the field has
    /// no holes. Fields hold at most [`MAXIMUM_HEIGHT_FIELD_CELLS`] cells, so
    /// the counts fit `u32`.
    sums: Vec<u32>,
}

impl Holes {
    /// Counts the holes of a field whose cell count is already validated.
    fn new(field: &HeightField, open: bool) -> Option<Self> {
        let width = usize::try_from(field.width).ok()?;
        let height = usize::try_from(field.height).ok()?;
        let mut holes = Self {
            open,
            origin: field.origin,
            width,
            height,
            sums: Vec::new(),
        };
        if !field.heights.iter().any(Option::is_none) {
            return Some(holes);
        }
        let stride = width.checked_add(1)?;
        holes.sums = vec![0; stride.checked_mul(height.checked_add(1)?)?];
        for (row, cells) in field.heights.chunks_exact(width).enumerate() {
            let mut line = 0;
            for (column, cell) in cells.iter().enumerate() {
                line += u32::from(cell.is_none());
                holes.sums[(row + 1) * stride + column + 1] =
                    holes.sums[row * stride + column + 1] + line;
            }
        }
        Some(holes)
    }

    /// Whether any tile of the footprint starting at `tile` has no ground.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn cover(&self, tile: [i64; 2], footprint: [u16; 2]) -> bool {
        if self.open && self.sums.is_empty() {
            return false;
        }
        // Tile coordinates are bounded to ±2⁴⁰, so this cannot overflow.
        let clip = |start: i64, extent: u16, origin: i64, size: usize| {
            let size = i64::try_from(size).unwrap_or(i64::MAX);
            let low = (start - origin).clamp(0, size);
            let high = (start - origin + i64::from(extent)).clamp(0, size);
            (low as usize, high as usize)
        };
        let (left, right) = clip(tile[0], footprint[0], self.origin[0], self.width);
        let (top, bottom) = clip(tile[1], footprint[1], self.origin[1], self.height);
        let inside = [right - left, bottom - top] == footprint.map(usize::from);
        if !self.open && !inside {
            return true;
        }
        if self.sums.is_empty() || left >= right || top >= bottom {
            return false;
        }
        let stride = self.width + 1;
        let at = |x: usize, y: usize| self.sums[y * stride + x];
        at(right, bottom) + at(left, top) > at(left, bottom) + at(right, top)
    }
}

/// How shared tile corners take their height.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CornerRule {
    Mean,
    Max,
    Min,
}

/// Terrain stretching settings from the game profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub enabled: bool,
    pub rule: CornerRule,
    /// Neighbours whose height differs from a tile's by more than this do
    /// not blend into its corners, leaving a hard edge.
    ///
    /// Each tile compares the others at a corner with itself, so on ground that
    /// rises along both axes two neighbours can leave out different ones and no
    /// longer meet; [`Self::linked_corners`] prevents that.
    pub cliff_threshold: Option<i32>,
    /// Makes tiles that meet at an edge always meet along all of it. At each
    /// corner, tiles that share a side and differ by at most
    /// `cliff_threshold` are linked, and all tiles linked to each other, even
    /// through others, give it one height. Off by default.
    ///
    /// A tile marked as having no ground links to nothing. One outside the
    /// height field links as height 0, but adds no height of its own. Two
    /// tiles further apart than the threshold still meet at a corner that the
    /// other tiles around it link them through, so a cliff runs out where a
    /// slope leads around its end.
    ///
    /// Isometric standing art without faces then stands on the bent ground at
    /// the front corner of its footprint, not at its tile's own height.
    pub linked_corners: bool,
    /// Screen pixels per height unit at zoom 1.
    pub pixels_per_unit: f32,
}

impl Default for Stretch {
    fn default() -> Self {
        Self {
            enabled: true,
            rule: CornerRule::Mean,
            cliff_threshold: None,
            linked_corners: false,
            pixels_per_unit: 1.0,
        }
    }
}

/// Everything needed to draw one frame of a world.
#[derive(Clone, Debug, PartialEq)]
pub struct WorldView {
    pub revision: u64,
    pub clock_millis: u64,
    pub camera: Camera,
    pub clear_color: [f32; 4],
    pub heights: HeightField,
    pub stretch: Stretch,
    /// Render-layer ranks below this are ground layers. Top-down projection
    /// draws them before every other layer. Isometric projection orders by
    /// anchor instead: ground-anchored art that does not rise above the
    /// standing art behind it draws before that art.
    pub ground_layer_ranks: u16,
    /// The levels above and below the base level 0, by number.
    pub levels: BTreeMap<i16, Arc<Level>>,
    /// More ground on the same tiles of a level, such as a bridge over water,
    /// by level and by number from 1 up. Heights are relative to the level's
    /// elevation, like its own. A surface lies only where it has a height: no
    /// ground may lie on its other tiles, inside the field or out.
    ///
    /// Surfaces join only with themselves. A higher number draws later, so it
    /// should lie higher. Fog, light, walls and cutaways stay the level's. A
    /// level the view does not have makes its surfaces unused, not invalid. At
    /// most [`MAXIMUM_SURFACES`], whose cells count with the levels'.
    pub surfaces: BTreeMap<(i16, u16), Arc<HeightField>>,
    /// Cuts standing art off at the floor above its tile, so that nothing
    /// reaches through it; off by default. A floor is ground or
    /// [`WorldObject::overhead`] art of a higher level, or of a higher surface
    /// of the same level, that lies above the art's foot. Of art on several
    /// tiles, each part is cut by the floor over the tile in front of it.
    ///
    /// The art ends along the edge the floor turns to the viewer, whatever its
    /// parts: glow and contact shadow, faces, turned art. What is cut away
    /// cannot be picked and does not show through. A floor that is not drawn
    /// cuts nothing: one the [`Cutaway`] opens, the fog hides or whose `alpha`,
    /// times its opacity, is below 0.5.
    ///
    /// A wall that goes on past a floor over its own tile must be split by
    /// storey, each part on its own level. Faces beyond the object's footprint
    /// are cut as if the outer floor went on in steps, so a long wall must be
    /// one object a tile.
    ///
    /// Only for isometric views; seen from above, each level covers the ones
    /// below it.
    pub cut_at_floors: bool,
    pub cutaway: Option<Cutaway>,
    /// Per level, what the viewer knows of it; all of it if absent.
    pub fog: BTreeMap<i16, Arc<FogField>>,
    pub fog_style: FogStyle,
    /// Shades terrain by its slope; off by default.
    pub slope_light: SlopeLight,
    /// Lights the view; `None`, the default, shows art as it was drawn.
    /// With light, fog fades smoothly from tile to tile.
    pub lighting: Option<Lighting>,
    /// The light that comes from the sky; it counts with `lighting`.
    pub sky: Option<Sky>,
    /// Lets the bright parts of the view spread over what is around them. The
    /// radius is in art pixels: it grows and shrinks with the zoom, up to
    /// [`MAXIMUM_BLOOM_RADIUS`] pixels of the view.
    pub bloom: Option<Bloom>,
    /// Changes the colours of the finished view, after its bloom.
    pub grade: Option<Grade>,
    /// Fog around a clearing, over the finished view with its bloom, before
    /// its grade.
    pub round_fog: Option<RoundFog>,
    /// Draws [`WorldObject::faces`] in isometric views a quarter pixel higher,
    /// and below zoom 1 bent ground a little larger, for a renderer whose
    /// option for smooth edges is on. Its four samples a pixel lie in pairs
    /// along edges that fall one pixel for every two to the right, and from
    /// whole pixels such an edge would never cover a quarter of one.
    pub smooth_edges: bool,
    /// The lights, by an identity of their own.
    pub lights: BTreeMap<u32, Light>,
    /// Per level, what stops light.
    pub walls: BTreeMap<i16, Arc<WallField>>,
    /// Per level, how much ambient light reaches its tiles.
    pub ambient: BTreeMap<i16, Arc<AmbientField>>,
    /// What lies on the ground, such as snow; `None`, the default, for nothing.
    /// It takes the light of its ground. In a view without `lighting` that is
    /// plain light, and everything looks as it does without cover.
    pub cover: Option<Cover>,
    /// Per level, where that can lie. Nothing lies on tiles that the fog calls
    /// unseen, and those beside them look as if they were not there.
    pub land: BTreeMap<i16, Arc<LandField>>,
    /// Particle effects, by an identity of their own: at most
    /// [`MAXIMUM_WORLD_EFFECTS`]. They change neither the draw order nor what
    /// is found under a pixel, and too many particles never make a view fail.
    pub effects: BTreeMap<u32, Arc<PlacedEffect>>,
    pub effect_style: EffectStyle,
    /// Pictures of ground that lie over many tiles, by the numbers that
    /// [`WorldObject::picture`] names. One replaced by the same in another
    /// detail or colour changes all ground that shows it.
    pub ground_pictures: BTreeMap<u16, GroundPicture>,
    pub objects: Vec<WorldObject>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidValue,
    /// What is wrong with this one of [`WorldView::ground_pictures`].
    GroundPicture(u16, GroundPictureError),
    Scene(tilewright_scene::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidValue => write!(formatter, "invalid world view"),
            Self::GroundPicture(number, error) => {
                write!(formatter, "ground picture {number}: {error}")
            }
            Self::Scene(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for Error {}

/// Compiles a view into an ordered scene.
///
/// Every object is validated, including objects the camera culls and
/// animation frames the clock does not select, so whether a view compiles
/// never depends on what is in view. Every quad an object produces must span
/// at most [`SceneLimits::maximum_dimension`] less one pixel on each axis,
/// measured from its own geometry before culling.
///
/// # Errors
/// Returns [`Error::InvalidValue`] for an invalid view,
/// [`Error::GroundPicture`] for one of its pictures and [`Error::Scene`] for a
/// repeated semantic ID or when the view or the produced scene exceeds its
/// limits, or its height field holds more than [`MAXIMUM_HEIGHT_FIELD_CELLS`]
/// cells. Every quad the view's objects and double-draw repeats would emit,
/// counted before culling (a bent or unevenly shaded isometric tile emits 16 and
/// 4 more where the edge of its [`GroundPicture`] runs through it, a level one 1
/// and 1 more there, as an evenly sloping one with such a picture does, a top-down
/// footprint 1 for each repeat of its picture, a glowing object 2, a contact
/// shadow one more, a cliff face up to 65 and each of [`WorldObject::faces`] one,
/// all of it once more with [`WorldObject::show_through`] or
/// [`WorldObject::hidden_line`], and on top of that the most pieces that isometric
/// standing art over several tiles takes, about 20 for 2 × 2 tiles, or art under a
/// floor with [`WorldView::cut_at_floors`]: 12 for a wall picture, 21 for an
/// unevenly shaded wall face), must fit
/// [`SceneLimits::maximum_quads`]. An animation lists at most
/// [`MAXIMUM_ANIMATION_FRAMES`] frames, and a view's animations at most twice
/// [`SceneLimits::maximum_quads`] together, faces included, naming at
/// most [`MAXIMUM_SCENE_TEXTURES`] distinct textures across every frame and
/// face; frames that are rectangles of one texture name it once. A frame
/// rectangle that is empty or leaves its texture, frame durations summing past
/// [`MAXIMUM_ANIMATION_PERIOD_MILLIS`], or a 0 ms frame in a multi-frame
/// animation whose durations are not all 0 is an invalid view.
///
/// Each object's frame is one binary search over its frames' running
/// durations, which one buffer reused for every object holds, so choosing
/// frames adds O(n) work for n frames, as validating them already costs,
/// and O(log n) per choice, with no allocation per object.
pub fn compile(view: &WorldView, limits: SceneLimits) -> Result<SceneBundle, Error> {
    let objects: Vec<&WorldObject> = view.objects.iter().collect();
    let order = draw_order(view, &objects, false, limits)?;
    let cut = cut_away(view, &objects)?;
    let mut light = LightCache::default();
    let mut land = LandCache::default();
    let mut charges = Charges::default();
    let check = Some(&mut charges);
    let caches = (&mut light, &mut land);
    emit_scene(view, &objects, &order, &cut, check, None, caches, limits)
}

/// One draw of an object, by its index in the view's object list.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Draw {
    object: u32,
    repeat: bool,
    part: Part,
}

/// A draw with its key. Last pixels under one floor follow each other by
/// the second one, that of the art right above them.
type Entry = (OrderKey, Option<OrderKey>, Draw);

/// The painter order of a view's draws; no two are equal.
fn by_place((key, own, draw): &Entry, (other, its, next): &Entry) -> std::cmp::Ordering {
    let last = |draw: &Draw| (draw.object, draw.repeat, draw.part.rank());
    key.cmp(other)
        .then_with(|| own.cmp(its))
        .then_with(|| last(draw).cmp(&last(next)))
}

/// A view's draws in painter order, what its floors may cut and which art
/// draws in strips, and what [`Self::repair`] needs besides.
#[derive(Clone, Debug, Default)]
struct Order {
    entries: Vec<Entry>,
    cuts: Cuts,
    /// What stands under floors that it is too short to reach.
    short: Cuts,
    strips: AllStrips,
    floors: Floors,
    /// Per object, what [`Projector::ground_after`] gives.
    after: Vec<Option<u16>>,
    /// See [`widest_ground`].
    ground_reach: Option<f64>,
    /// Per object, how many whole quads it takes at most.
    quads: Vec<usize>,
    /// Every texture that a frame may show. A repaired order may hold some that
    /// no longer do.
    textures: HashSet<TextureKey>,
}

impl Order {
    /// How many whole quads the view takes at most.
    fn whole_quads(&self) -> usize {
        self.quads.iter().copied().fold(0, usize::saturating_add)
    }
}

type TextureKey = (
    tilewright_scene::ResourceId,
    u64,
    tilewright_scene::Digest256,
);

/// Validates a view and returns its draws in painter order. They do
/// not depend on the camera centre, the clock or the viewport.
///
/// `objects` stands in for `view.objects`, which is not read, so a retained
/// world can lend its own objects without copying them.
fn draw_order(
    view: &WorldView,
    objects: &[&WorldObject],
    known: bool,
    limits: SceneLimits,
) -> Result<Order, Error> {
    // Bound ordering and frame work by the scene budget before allocating or
    // traversing anything.
    let draws =
        counted(objects, limits).ok_or(Error::Scene(tilewright_scene::Error::LimitExceeded))?;
    validate(view, objects, known, limits)?;
    effects_ok(view, limits)?;
    let projector = Projector::new(view, limits);
    let floors = projector.floors(view, objects)?;
    let [cuts, short] = projector.cuts(view, objects, &floors, limits.maximum_quads)?;
    let strips = projector.all_strips(view, objects);
    let (quads, textures) = check_emission(view, objects, &projector, limits)?;
    let ground_reach = widest_ground(objects, projector.half_width());
    let cut_at = large::places(objects.len(), &cuts, |cut| cut.object);
    let strips_at = large::places(objects.len(), &strips, |(object, _)| *object);
    let strips_of =
        |index: usize| large::find(&strips, &strips_at, index).map(|(_, strips)| *strips);
    let after = projector.ground_after(view, objects, &strips_of, ground_reach);
    let mut entries = Vec::with_capacity(draws);
    for index in 0..objects.len() {
        let sequence = u32::try_from(index).map_err(|_| Error::InvalidValue)?;
        let cut = large::find(&cuts, &cut_at, index);
        projector.entries(
            view,
            objects,
            sequence,
            strips_of(index),
            cut,
            &after,
            &mut entries,
        );
        let last = cut.map_or(0, Cut::last_draws);
        if entries.len() - last > limits.maximum_quads.saturating_mul(2) {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
    }
    entries.sort_unstable_by(by_place);
    Ok(Order {
        entries,
        cuts,
        short,
        strips,
        floors,
        after,
        ground_reach,
        quads,
        textures,
    })
}

/// The quads of an object in strips, each with the part it belongs to and,
/// if they are made around it, its corners.
type Pieces = (Vec<Part>, Vec<Quad>, Vec<kept::Corners>);

/// Projects a view's draws into a scene.
///
/// With `check`, every frame of every animation is checked and charged as if
/// it were in view, as [`compile`] promises, with what is kept there of the
/// charges for cut art. A retained world passes `None` when only the camera
/// centre or the clock has moved since a checked frame: neither changes what
/// those checks see.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn emit_scene(
    view: &WorldView,
    objects: &[&WorldObject],
    order: &Order,
    cut: &[bool],
    check: Option<&mut Charges>,
    mut kept: Option<&mut Kept>,
    (light, land): (&mut LightCache, &mut LandCache),
    limits: SceneLimits,
) -> Result<SceneBundle, Error> {
    let projector = Projector::new(view, limits);
    let whole = projector.whole_pixels(&view.camera);
    let mut around = whole.map(|_| projector.around_objects());
    if let (Some(kept), Some(_)) = (&mut kept, whole) {
        kept.begin(view, objects.len());
    }
    // Moving them to a larger place again and again takes long.
    let mut quads = Vec::with_capacity(kept.as_ref().map_or(0, |kept| {
        (kept.in_view + kept.in_view / 16).min(limits.maximum_quads)
    }));
    // Copies of art that shows through what covers it.
    let mut copies = Vec::new();
    // The lines that copies draw, and where those of each object are.
    let mut lines = Vec::new();
    let mut lines_at: HashMap<usize, LinePlace> = HashMap::new();
    // Running sums of one animation's frame durations, reused by every
    // object, so choosing a frame allocates nothing once it has grown.
    let mut ends: Vec<u64> = Vec::new();
    // Raster work is charged for every object as if it were in view, for its
    // costliest frame, so panning or the clock cannot push a view over the
    // scene's sample budget.
    let mut raster_samples = 0_u64;
    let Order {
        entries,
        cuts,
        strips,
        ..
    } = order;
    let edges = Projector::edges(view, objects, cut, cuts);
    let checks = check.is_some();
    if let Some(kept) = check {
        // So are the pieces of cut art, on top of every whole quad.
        let charge = projector.charges(view, objects, cuts, &edges, strips, kept)?;
        let quads = order.whole_quads().saturating_add(charge.quads);
        raster_samples = charge.samples;
        if raster_samples > limits.maximum_raster_samples || quads > limits.maximum_quads {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
    }
    let cut_at = large::places(objects.len(), cuts, |cut| cut.object);
    let strips_at = large::places(objects.len(), strips, |(object, _)| *object);
    // Per object in strips, the quads of all of them and of their repeats.
    let mut worked: Vec<[Option<Pieces>; 2]> = vec![[None, None]; strips.len()];
    for (order, (.., draw)) in entries.iter().enumerate() {
        let object = objects
            .get(draw.object as usize)
            .copied()
            .ok_or(Error::InvalidValue)?;
        let painter_order = u32::try_from(order).map_err(|_| Error::InvalidValue)?;
        let sight = Sight::of(view, object, cut.get(draw.object as usize) == Some(&true));
        let last_pixels = matches!(draw.part, Part::LastPixels(..));
        let index = draw.object as usize;
        let sides = cut_at.get(index).copied().flatten();
        let sides = sides.map(|place| edges.of(place as usize, &cuts[place as usize]));
        let place = strips_at.get(index).copied().flatten();
        let place = place.map(|place| place as usize);
        let strips = place.map(|place| strips[place].1);
        let split = place.filter(|_| !last_pixels);
        // Strips of one object are parts of the same quads: its first draw
        // works out all of them.
        let repeat = usize::from(draw.repeat);
        let first = quads.len();
        let shown = if object.animation.frames.len() > 1 {
            object.animation.ends_into(&mut ends);
            object.animation.locate(&ends, view.clock_millis).0
        } else {
            0
        };
        // What is in pieces is charged already.
        let in_pieces = strips.is_some()
            || sides
                .iter()
                .flatten()
                .copied()
                .flatten()
                .any(Option::is_some);
        let counts = checks && !draw.repeat && !last_pixels && !in_pieces;
        let making = Making {
            view,
            object,
            draw: *draw,
            shown,
            painter_order,
            sight,
            sides,
            strips,
            counts,
        };
        let mut make = |projector: &Projector, quads: &mut Vec<Quad>| {
            let Some(place) = split else {
                return making.quads(projector, quads).map(|(samples, _)| samples);
            };
            let corners = || projector.local.as_ref().map(|local| local.corners.take());
            let (parts, made, all) = if let Some(pieces) = &worked[place][repeat] {
                pieces
            } else {
                let mut made = Vec::new();
                let (_, parts) = making.quads(projector, &mut made)?;
                let corners = corners().unwrap_or_default();
                worked[place][repeat].insert((parts, made, corners))
            };
            let own = |index: &usize| parts.get(*index) == Some(&draw.part);
            for index in (0..made.len()).filter(own) {
                quads.push(Quad {
                    painter_order,
                    ..made[index]
                });
                if let Some(local) = &projector.local {
                    local.made(all[index]);
                }
            }
            Ok(None)
        };
        let samples = match (whole, &mut around) {
            (Some(corner), Some(around)) => {
                let floor = match draw.part {
                    Part::LastPixels(_, _, floor) => Some(objects[floor as usize].semantic_id),
                    _ => None,
                };
                let wanted = Wanted {
                    index,
                    object,
                    name: Name::new(draw, floor),
                    cause: kept::Cause::new(
                        objects,
                        shown,
                        sight,
                        kept::Storey::of(view, &projector, object.level),
                        sides.into_iter().flatten().flatten(),
                    ),
                    counts,
                    painter_order,
                };
                kept::show(
                    kept.as_deref_mut(),
                    &projector,
                    around,
                    corner,
                    wanted,
                    &mut quads,
                    make,
                )?
            }
            _ => make(&projector, &mut quads)?,
        };
        if counts {
            let samples = projector.all_samples(object, samples.unwrap_or(0));
            raster_samples = raster_samples.saturating_add(samples);
            if raster_samples > limits.maximum_raster_samples {
                return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            }
        }
        // Art the cutaway opens is itself in the way. Lines without alpha would
        // still mark their pixels, and so hide those of others.
        if object.shows_covered()
            && object.alpha > 0.0
            && !draw.repeat
            && !last_pixels
            && !sight.cut
        {
            let line = if let Some(line) = object.hidden_line
                && quads.len() > first
            {
                let place = if let Some(place) = lines_at.get(&index) {
                    *place
                } else {
                    let frame = object.animation.frames[shown];
                    let place = LinePlace::new(lines.len()).ok_or(TOO_MANY_LINES)?;
                    lines.push(projector.edge_line(object, line, frame, sight));
                    lines_at.insert(index, place);
                    place
                };
                Some((place, line.light))
            } else {
                None
            };
            copies.extend(
                quads[first..]
                    .iter()
                    .filter(|quad| quad.reveal == Reveal::Seen)
                    .map(|quad| shown_through(quad, object.show_through, line, entries.len())),
            );
        }
        if quads.len() + copies.len() > limits.maximum_quads {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
    }
    quads.append(&mut copies);
    if let Some(kept) = &mut kept {
        kept.in_view = quads.len();
    }
    let mut particles = Particles::new(view, objects, &projector, order, cut, &mut quads);
    let levels = land::name_layers(view, &mut quads);
    let light = light_quads(view, objects, projector.light_origin, &mut quads, light)?;
    let cover = land::scene_cover(view, &projector, levels, light.as_deref(), land)?;
    particles.light(&mut quads, light.as_deref());
    let scale_milli = (view.camera.zoom * 1000.0).round().clamp(1.0, 8000.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let viewport = Viewport {
        width: view.camera.width,
        height: view.camera.height,
        scale_milli: scale_milli as u32,
    };
    let bloom = view.bloom.map(|bloom| Bloom {
        radius: (bloom.radius * view.camera.zoom).min(MAXIMUM_BLOOM_RADIUS),
        ..bloom
    });
    let tables = SceneTables {
        light,
        lines,
        cover,
        ..SceneTables::default()
    };
    SceneBundle::from_tables(
        view.revision,
        view.clock_millis,
        viewport,
        view.clear_color,
        tables,
        quads,
        limits,
    )
    .and_then(|scene| scene.with_bloom(bloom))
    .and_then(|scene| scene.with_grade(view.grade))
    .and_then(|scene| scene.with_vignette(view.round_fog.map(|fog| fog.vignette(&projector))))
    .and_then(|scene| particles.add_to(scene, limits))
    .map_err(Error::Scene)
}

/// A draw whose quads are made.
struct Making<'a> {
    view: &'a WorldView,
    object: &'a WorldObject,
    draw: Draw,
    /// The frame of its animation.
    shown: usize,
    painter_order: u32,
    sight: Sight,
    sides: Option<storeys::Sides<'a>>,
    strips: Option<large::Strips>,
    /// Whether its samples are asked for.
    counts: bool,
}

impl Making<'_> {
    /// Adds the quads of the draw. Returns its samples, those of an animated
    /// object only if they are asked for, and which part each quad belongs to
    /// if the object draws in strips.
    fn quads(
        &self,
        projector: &Projector,
        quads: &mut Vec<Quad>,
    ) -> Result<(Option<u64>, Vec<Part>), Error> {
        let Self {
            view,
            object,
            draw: Draw { repeat, part, .. },
            painter_order,
            sight,
            ..
        } = *self;
        let frames = &object.animation.frames;
        let mut cutter = (self.sides.is_some() || self.strips.is_some())
            .then(|| projector.cutter(view, object, self.sides, self.strips, part))
            .flatten();
        if cutter.is_none() && matches!(part, Part::LastPixels(..)) {
            return Ok((None, Vec::new()));
        }
        // A faded object draws once: its repeat would composite over it.
        let visible = sight.opacity >= 1.0 || (sight.opacity > 0.0 && !repeat);
        // Faces do not change with the frame.
        let faces = projector.emit_faces(
            view,
            object,
            painter_order,
            repeat,
            sight,
            visible.then_some(&mut *quads),
        )?;
        let quads = visible.then_some(&mut *quads);
        let mut costliest = if let Some(picture) = object.picture_in(view) {
            projector.emit_picture(view, object, picture, painter_order, repeat, sight, quads)?
        } else {
            projector.emit(
                view,
                object,
                frames[self.shown],
                painter_order,
                repeat,
                sight,
                cutter.as_mut(),
                quads,
            )?
        };
        let animated = frames.len() > 1;
        if self.counts && animated {
            // Those of the frames checked here are no part of the draw.
            let waters = projector.local.as_ref().map(|local| local.waters.take());
            // Frames of other kinds give other quads at another clock, so
            // check those quads too, without drawing them.
            let mut kinds = HashSet::from([projector.kind(object, frames[self.shown], false)]);
            for frame in frames {
                if kinds.insert(projector.kind(object, *frame, false)) {
                    let samples = projector.emit(
                        view,
                        object,
                        *frame,
                        painter_order,
                        false,
                        sight,
                        None,
                        None,
                    )?;
                    costliest = costliest.max(samples);
                }
            }
            if let (Some(local), Some(waters)) = (&projector.local, waters) {
                local.waters.replace(waters);
            }
        }
        let samples = (self.counts || !animated).then(|| costliest.saturating_add(faces));
        let parts = cutter.map(|cutter| cutter.parts);
        Ok((samples, parts.unwrap_or_default()))
    }
}

/// The copy of a quad that shows where other art covers it, or the lines at this
/// place, which take this share of its light. Copies draw after
/// all of a view's `draws`, front ones first: the first one at a pixel keeps
/// the others out.
fn shown_through(quad: &Quad, strength: f32, line: Option<(LinePlace, f32)>, draws: usize) -> Quad {
    let [red, green, blue, alpha] = quad.color;
    // Draws count at most twice the quad limit, which fits.
    let last = u32::try_from(draws.saturating_mul(2)).unwrap_or(u32::MAX);
    let copy = Quad {
        part: quad.part | COPY_PARTS,
        painter_order: last - quad.painter_order,
        color: [red, green, blue, alpha * strength],
        reveal: Reveal::Copy,
        pickable: false,
        ..*quad
    };
    let Some((place, light)) = line else {
        return copy;
    };
    Quad {
        color: [1.0; 4],
        grayscale: 0.0,
        light: quad
            .light
            .filter(|_| light > 0.0)
            // Nothing lies on lines.
            .map(|light| QuadLight {
                cover: QuadCover::NONE,
                ..light
            }),
        line: Some(place),
        ..copy
    }
}

/// Every quad each draw will emit, but for the pieces of cut art, counted
/// before culling from the view's own geometry, so that the budget does not
/// depend on the camera.
fn whole_quads(view: &WorldView, objects: &[&WorldObject], projector: &Projector) -> Vec<usize> {
    let quads = objects
        .iter()
        .map(|object| projector.quads_per_draw(view, object) * projector.draws(object));
    quads.collect()
}

/// More objects have a hidden line than a scene has room for.
const TOO_MANY_LINES: Error = Error::Scene(tilewright_scene::Error::TooManyLines);

/// Whether a scene has room for the lines of all of them, in view or not. An
/// object takes one place, however many quads draw it.
fn lines_fit(objects: &[&WorldObject]) -> bool {
    let lined = objects.iter().filter(|object| object.hidden_line.is_some());
    lined.count() <= MAXIMUM_SCENE_LINES
}

/// Checks, before culling, that every quad the view's draws will emit fits
/// the quad budget, that a scene has room for the lines of every object, and
/// that all its frames name few enough textures.
fn check_emission(
    view: &WorldView,
    objects: &[&WorldObject],
    projector: &Projector,
    limits: SceneLimits,
) -> Result<(Vec<usize>, HashSet<TextureKey>), Error> {
    let quads = whole_quads(view, objects, projector);
    let all = quads.iter().copied().fold(0, usize::saturating_add);
    if all > limits.maximum_quads {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    if !lines_fit(objects) {
        return Err(TOO_MANY_LINES);
    }
    // Every texture any frame may show counts, so which ones survive culling
    // or the clock cannot change whether the scene fits every renderer.
    // A sheet is one texture however many of its rectangles are frames.
    let mut textures = HashSet::new();
    let mut last = None;
    for texture in objects.iter().flat_map(|object| textures_of(view, object)) {
        // Neighbours often share theirs.
        if last.replace(texture) == Some(texture) {
            continue;
        }
        textures.insert(texture);
        if textures.len() > MAXIMUM_SCENE_TEXTURES {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
    }
    Ok((quads, textures))
}

/// Every texture an object may show.
fn textures_of(view: &WorldView, object: &WorldObject) -> impl Iterator<Item = TextureKey> {
    let picture = object.picture_in(view).map(|picture| picture.texture);
    let frames = object.animation.frames.iter().map(|frame| frame.texture);
    let faces = object.faces.iter().map(|face| face.texture);
    let cliff = object.cliff.map(|cliff| cliff.texture);
    let all = frames.chain(picture).chain(cliff).chain(faces);
    all.map(|texture| (texture.id, texture.revision, texture.digest))
}

/// How many draws whole objects are at most, or `None` if they or their frames
/// are more than a view may have.
fn counted(objects: &[&WorldObject], limits: SceneLimits) -> Option<usize> {
    let counts = (0_usize, 0_usize);
    let (draws, _) = objects.iter().try_fold(counts, |(draws, frames), object| {
        let count = object.animation.frames.len();
        let faces = object.faces.len();
        let draws = draws
            .checked_add(1 + usize::from(object.double_draw))
            .filter(|draws| *draws <= limits.maximum_quads)?;
        let frames = frames
            .checked_add(count.checked_add(faces)?)
            .filter(|frames| *frames <= limits.maximum_quads.saturating_mul(2))?;
        (count <= MAXIMUM_ANIMATION_FRAMES).then_some((draws, frames))
    })?;
    Some(draws)
}

/// How far the widest of the ground reaches, or `None` without ground. `half` is
/// half the width of a tile.
fn widest_ground(objects: &[&WorldObject], half: f64) -> Option<f64> {
    let ground = objects.iter().filter(|o| o.anchor == Anchor::Ground);
    ground
        .map(|object| ground_reach(object, half))
        .reduce(f64::max)
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct OrderKey {
    /// The level, in top-down views, which draw level by level.
    storey: i16,
    /// In top-down views: per surface, what it is the lowest one to lie above,
    /// then its ground; and last everything else row by row.
    group: u32,
    primary: i64,
    /// The level, in isometric views, which draw a slot level by level.
    level: i16,
    /// In isometric views, the surface of the standing art this is or draws
    /// right after; 0 for ground that draws first.
    after: u16,
    /// Within a level's part of an isometric diagonal slot: ground that
    /// draws first (0), and per surface the standing art of the diagonal
    /// before (1), then ground in front of it (2).
    phase: u8,
    /// The object's own surface, for ground that draws at the same place.
    surface: u16,
    rank: u32,
    sub_layer: i16,
    row: i64,
    column: i64,
}

fn finite(values: &[f32]) -> bool {
    values.iter().all(|value| value.is_finite())
}

fn unit(values: &[f32]) -> bool {
    values
        .iter()
        .all(|value| value.is_finite() && (0.0..=1.0).contains(value))
}

/// Largest tile coordinate magnitude a view may use, for object tiles, the
/// height field origin and the camera centre. It keeps footprint and
/// diagonal arithmetic far from `i64` overflow and pixel positions exact in
/// `f64`.
pub const MAXIMUM_TILE_COORDINATE: i64 = 1 << 40;

/// Whether the camera, projection and stretch settings are within bounds.
fn camera_ok(view: &WorldView) -> bool {
    let camera = &view.camera;
    // Bent isometric tiles divide by half the tile width less the seam bleed,
    // so that must stay positive.
    let projection_ok = match camera.projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => {
            (2..=1024).contains(&tile_width)
                && f64::from(tile_width) / 2.0 > SEAM_BLEED_PX
                && (2..=1024).contains(&tile_height)
        }
        Projection::TopDown { tile_size } => (1..=1024).contains(&tile_size),
    };
    #[allow(clippy::cast_precision_loss)]
    let center_bound = MAXIMUM_TILE_COORDINATE as f64;
    projection_ok
        && camera
            .center
            .iter()
            .all(|value| value.is_finite() && value.abs() <= center_bound)
        && camera.zoom.is_finite()
        && camera.zoom > 0.0
        && camera.zoom <= 8.0
        && view.stretch.pixels_per_unit.is_finite()
        && view.stretch.pixels_per_unit >= 0.0
        && view.stretch.cliff_threshold.is_none_or(|value| value >= 0)
        && view.slope_light.valid()
        && view.bloom.is_none_or(|bloom| bloom.valid())
        && view.grade.is_none_or(|grade| grade.valid())
        && view.round_fog.is_none_or(|fog| fog.valid())
}

fn coordinate(value: i64) -> bool {
    (-MAXIMUM_TILE_COORDINATE..=MAXIMUM_TILE_COORDINATE).contains(&value)
}

/// Whether one object is valid on its own, in the given projection. Whether
/// its ground covers a hole depends on the height field, and is not checked.
#[allow(clippy::float_cmp)]
fn object_ok(object: &WorldObject, projection: Projection, limits: SceneLimits) -> bool {
    let isometric = matches!(projection, Projection::Isometric { .. });
    // Ground art ignores placement effects, so it must not request them.
    let ground_ok = object.anchor != Anchor::Ground
        || (object.offset_px == [0.0, 0.0]
            && object.z == 0
            && object.scale == [1.0, 1.0]
            && object.rotation_degrees == 0.0
            && object.glow.is_none()
            && (!isometric || object.footprint == [1, 1])
            && (isometric || !object.animation.has_pivots()));
    object.semantic_id.0 != 0
        && object.tile.iter().all(|value| coordinate(*value))
        && object.footprint[0] >= 1
        && object.footprint[1] >= 1
        && match object.picture {
            Some(_) => object.anchor == Anchor::Ground && object.animation.frames.is_empty(),
            None => object.animation.validate(limits).is_ok(),
        }
        && finite(&object.offset_px)
        && object
            .scale
            .iter()
            .all(|value| value.is_finite() && *value > 0.0 && *value <= 16.0)
        && object.rotation_degrees.is_finite()
        && unit(&[object.alpha, object.grayscale])
        && unit(&object.tint)
        && object.glow.is_none_or(|glow| {
            unit(&glow.color)
                && glow.radius_px.is_finite()
                && glow.radius_px >= 0.0
                && object.animation.frames.iter().all(|frame| {
                    let (width, height) = frame.size();
                    f64::from(glow.radius_px) <= f64::from(width.min(height))
                })
        })
        && ground_ok
        && object.shadow.is_none_or(|shadow| {
            (0.0..=MAXIMUM_LIGHT_HEIGHT).contains(&shadow.height)
                && shadow.radius > 0.0
                && shadow.radius <= 8.0
                && (0.0..=1.0).contains(&shadow.strength)
        })
        && object.contact.is_none_or(|contact| {
            let side = object.footprint[0].min(object.footprint[1]);
            object.anchor == Anchor::Standing
                && contact.radius > 0.0
                && contact.radius <= f32::from(side) / 2.0
                && (0.0..=1.0).contains(&contact.strength)
        })
        && (!object.underfoot || object.anchor == Anchor::Standing)
        && object.water.is_none_or(|water| {
            object.anchor == Anchor::Ground
                && (0.25..=64.0).contains(&water.size)
                && (0.0..=8.0).contains(&water.speed)
                && water.flow.iter().all(|flow| flow.abs() <= 16.0)
                && unit(&[water.ripple, water.glint])
        })
        && object.cover.is_none_or(|kind| {
            usize::from(kind) < MAXIMUM_COVER_KINDS
                && (object.anchor == Anchor::Ground || !object.faces.is_empty())
                && !object.emissive
                && object.water.is_none()
        })
        && unit(&[object.show_through])
        && faces_ok(object, limits)
        && (object.show_through == 0.0 || object.anchor == Anchor::Standing)
        && object.hidden_line.is_none_or(|line| {
            line.valid() && object.anchor == Anchor::Standing && object.show_through == 0.0
        })
        && (object.hides || object.anchor == Anchor::Standing)
        && object.cliff.is_none_or(|cliff| {
            object.anchor == Anchor::Ground
                && object.footprint == [1, 1]
                && cliff.texture.valid(limits)
                && cliff.frame().rect_fits()
        })
        // The repeat would composite translucency over the first copy.
        && (!object.double_draw || (object.alpha >= 1.0 && object.glow.is_none()))
}

/// Checks a view. If its objects are `known`, each was found valid on its own in
/// this projection and has an identity of its own, which is not checked again.
fn validate(
    view: &WorldView,
    objects: &[&WorldObject],
    known: bool,
    limits: SceneLimits,
) -> Result<(), Error> {
    // Every field is bounded before it is scanned for holes.
    levels_ok(view)?;
    sight_ok(view)?;
    light_ok(view)?;
    land_ok(view)?;
    pictures_ok(view, objects, limits)?;
    // Sorted by level and surface.
    let mut holes = Vec::with_capacity(1 + view.levels.len() + view.surfaces.len());
    for (key, heights) in surfaces::fields(view) {
        let field = Holes::new(heights, key.1 == 0).ok_or(Error::InvalidValue)?;
        holes.push((key, field));
    }
    let valid = camera_ok(view)
        && kinds_ok(view, objects)
        && objects.iter().all(|object| {
            (known || object_ok(object, view.camera.projection, limits))
                // No tile ground covers may be one its surface marks as having
                // no ground.
                && holes
                    .binary_search_by_key(&(object.level, object.surface), |(key, _)| *key)
                    .is_ok_and(|index| {
                        object.anchor != Anchor::Ground
                            || !holes[index].1.cover(object.tile, object.footprint)
                    })
        });
    if !valid {
        return Err(Error::InvalidValue);
    }
    if known {
        return Ok(());
    }
    let mut identities = HashSet::with_capacity(objects.len());
    if objects
        .iter()
        .all(|object| identities.insert(object.semantic_id))
    {
        Ok(())
    } else {
        Err(Error::Scene(tilewright_scene::Error::DuplicateSemanticId))
    }
}

#[derive(Clone)]
struct Projector {
    /// Set if quads are made around their objects, not for the camera.
    local: Option<kept::Local>,
    projection: Projection,
    camera_world: [f64; 2],
    zoom: f64,
    half_viewport: [f64; 2],
    viewport: [f64; 2],
    stretch: Stretch,
    clock_millis: u64,
    sampling: Sampling,
    smooth_edges: bool,
    /// Largest span a quad may have on either axis, checked before culling.
    maximum_span: f64,
    /// The highest level in the view.
    top_level: i16,
    /// The view's light, for [`Self::light`].
    lighting: Option<Lighting>,
    /// Whether anything can lie on ground.
    covers: bool,
    /// The tile lit quads count from, near the camera so they stay precise.
    light_origin: [i64; 2],
    /// All of the view's levels, ascending.
    levels: Vec<i16>,
    /// How high the walls of each of them reach, for the light on their tops.
    tall: Vec<f32>,
    /// All of the view's further surfaces, ascending.
    surfaces: Vec<SurfaceKey>,
}

/// Pixels a quad's span must stay below the scene's dimension limit, so the
/// `f32` rounding of its corners in view cannot push it over that limit.
const SPAN_MARGIN_PX: f64 = 1.0;

/// The bounding-box span of a `width` × `height` rectangle rotated by
/// `rotation` radians.
fn rotated_span(width: f64, height: f64, rotation: f64) -> [f64; 2] {
    if rotation == 0.0 {
        return [width, height];
    }
    let (sin, cos) = rotation.sin_cos();
    [
        (width * cos).abs() + (height * sin).abs(),
        (width * sin).abs() + (height * cos).abs(),
    ]
}

fn span_of(points: &[[f64; 2]]) -> [f64; 2] {
    let (min_x, max_x, min_y, max_y) = points.iter().fold(
        (f64::MAX, f64::MIN, f64::MAX, f64::MIN),
        |(min_x, max_x, min_y, max_y), point| {
            (
                min_x.min(point[0]),
                max_x.max(point[0]),
                min_y.min(point[1]),
                max_y.max(point[1]),
            )
        },
    );
    [max_x - min_x, max_y - min_y]
}

impl Projector {
    #[allow(clippy::cast_possible_truncation)]
    fn new(view: &WorldView, limits: SceneLimits) -> Self {
        let projection = view.camera.projection;
        let mut projector = Self {
            local: None,
            projection,
            camera_world: [0.0, 0.0],
            zoom: f64::from(view.camera.zoom),
            half_viewport: [
                f64::from(view.camera.width) / 2.0,
                f64::from(view.camera.height) / 2.0,
            ],
            viewport: [f64::from(view.camera.width), f64::from(view.camera.height)],
            stretch: view.stretch,
            clock_millis: view.clock_millis,
            sampling: view.camera.sampling,
            smooth_edges: view.smooth_edges,
            maximum_span: f64::from(limits.maximum_dimension) - SPAN_MARGIN_PX,
            top_level: view.levels.keys().copied().fold(0, i16::max),
            lighting: view.lighting,
            covers: view.cover.is_some(),
            light_origin: view.camera.center.map(|value| value.floor() as i64),
            levels: {
                let mut levels: Vec<i16> = view.levels.keys().copied().chain([0]).collect();
                levels.sort_unstable();
                levels
            },
            tall: light::tall(view),
            surfaces: surfaces::laid(view),
        };
        projector.camera_world = projector.world(view.camera.center[0], view.camera.center[1], 0.0);
        projector
    }

    /// Half the width of a tile, in art pixels.
    fn half_width(&self) -> f64 {
        match self.projection {
            Projection::Isometric { tile_width, .. } => f64::from(tile_width) / 2.0,
            Projection::TopDown { tile_size } => f64::from(tile_size) / 2.0,
        }
    }

    /// Unscaled world pixels of a plane point at a height.
    fn world(&self, u: f64, v: f64, height: f64) -> [f64; 2] {
        let lift = height * f64::from(self.stretch.pixels_per_unit);
        match self.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => [
                (u - v) * f64::from(tile_width) / 2.0,
                (u + v) * f64::from(tile_height) / 2.0 - lift,
            ],
            Projection::TopDown { tile_size } => {
                [u * f64::from(tile_size), v * f64::from(tile_size) - lift]
            }
        }
    }

    fn screen(&self, world: [f64; 2]) -> [f64; 2] {
        if let Some(local) = &self.local {
            return std::array::from_fn(|axis| local.at(axis, world[axis], self.zoom));
        }
        [
            (world[0] - self.camera_world[0]) * self.zoom + self.half_viewport[0],
            (world[1] - self.camera_world[1]) * self.zoom + self.half_viewport[1],
        ]
    }

    /// The tile of a ground object's footprint under a pixel's centre, or
    /// the nearest one. Only top-down ground covers more than one tile, and
    /// it is level across its footprint.
    #[allow(clippy::cast_possible_truncation)]
    fn tile_at(&self, view: &WorldView, object: &WorldObject, pixel: [u32; 2]) -> [i64; 2] {
        let Projection::TopDown { tile_size } = self.projection else {
            return object.tile;
        };
        let rise = Self::tile_height(view, object) * f64::from(self.stretch.pixels_per_unit);
        let origin = [0.0, -rise];
        std::array::from_fn(|axis| {
            // Undo what `ground_quad` does to the art; its edges all lie on
            // whole world pixels.
            let drawn = f64::from(pixel[axis]) + 0.5 - self.ground_shift(axis, 0.0, rise);
            let point = (drawn - self.half_viewport[axis]) / self.zoom + self.camera_world[axis]
                - origin[axis];
            let first = object.tile[axis];
            let last = first + i64::from(object.footprint[axis]) - 1;
            // The cast saturates, so any point ends up in the footprint.
            ((point / f64::from(tile_size)).floor() as i64).clamp(first, last)
        })
    }

    /// The corners and texture coordinates of ground art spanning
    /// `top_left` to `bottom_right` in world pixels before the tile's
    /// `rise`.
    ///
    /// Each edge is projected and snapped to the pixel grid on its own, and
    /// the quad covers exactly the pixels whose centres lie inside the art.
    /// Ground that meets its neighbour at a world edge computes that edge
    /// from the same value, so the two share one pixel edge at every zoom,
    /// view size and camera position: tiled ground leaves no gap and no
    /// overlap between quads. The texture coordinates keep every texel where
    /// the unsnapped art puts it, so art that interlocks inside its quads,
    /// such as isometric diamonds, interlocks the same way in every tile.
    ///
    /// At whole-number zooms the art first moves by at most half a pixel
    /// onto the pixel grid, rounding halves up as it always has, so pixel
    /// centres fall on texel centres and the art keeps its whole texture.
    /// The shift is taken from one reference point per edge class: art whose
    /// edges lie a whole number of art pixels apart at the same rise, which
    /// includes every neighbour sharing an edge, shares that point and so
    /// moves by exactly the same amount. No shift can put every texel
    /// boundary on a pixel edge at other zooms, so there all ground moves by
    /// the same [`GROUND_TIE_OFFSET_PX`] instead.
    fn ground_quad(
        &self,
        top_left: [f64; 2],
        bottom_right: [f64; 2],
        rise: f64,
    ) -> ([[f64; 2]; 4], [[f32; 2]; 4]) {
        self.ground_art(top_left, bottom_right, rise, 0.0)
    }

    /// As [`Self::ground_quad`], for art that lies `tie` pixels further up and to
    /// the left, whatever its detail. With a `tie` the art need not have a texel
    /// for each art pixel.
    fn ground_art(
        &self,
        top_left: [f64; 2],
        bottom_right: [f64; 2],
        rise: f64,
        tie: f64,
    ) -> ([[f64; 2]; 4], [[f32; 2]; 4]) {
        let lifted = |point: [f64; 2]| self.screen([point[0], point[1] - rise]);
        let (start, end) = (lifted(top_left), lifted(bottom_right));
        let whole = self.zoom.fract() == 0.0;
        let axis = |index: usize| {
            let shift = self.ground_shift(index, top_left[index], rise) - tie;
            let margin = if whole { 0.0 } else { GROUND_UV_MARGIN };
            let (start, end) = (start[index] + shift, end[index] + shift);
            let edges = [start, end].map(centre_edge);
            let extent = end - start;
            // Whole-zoom art spans whole pixels and keeps every pixel centre
            // half a pixel inside its edges. Art under a pixel across covers
            // at most one pixel centre. Use that centre's actual coordinate
            // at both edges to preserve its texel without unbounded UVs.
            let uvs = if whole && tie == 0.0 {
                [0.0, 1.0]
            } else if extent < 1.0 {
                let sample = if edges[0] < edges[1] {
                    margin + (edges[0] + 0.5 - start) / extent * (1.0 - 2.0 * margin)
                } else {
                    0.5
                };
                [sample, sample]
            } else {
                edges.map(|edge| margin + (edge - start) / extent * (1.0 - 2.0 * margin))
            };
            #[allow(clippy::cast_possible_truncation)]
            (edges, uvs.map(|uv| uv as f32))
        };
        let ([left, right], [u0, u1]) = axis(0);
        let ([top, bottom], [v0, v1]) = axis(1);
        (
            [[left, top], [right, top], [right, bottom], [left, bottom]],
            [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
        )
    }

    /// How far [`Self::ground_quad`] moves ground along an axis whose first
    /// edge there is `edge`, in world pixels before its `rise`. The class's
    /// point nearest the camera stands in for the edge, so the shift keeps
    /// its precision far from the world origin.
    fn ground_shift(&self, index: usize, edge: f64, rise: f64) -> f64 {
        if self.zoom.fract() != 0.0 {
            return -GROUND_TIE_OFFSET_PX;
        }
        if let Some(local) = &self.local {
            let point = edge.rem_euclid(1.0) - if index == 1 { rise } else { 0.0 };
            let reference = local.anywhere(index, point, self.zoom);
            return snap(reference) - reference;
        }
        let mut point = self.camera_world;
        point[index] = point[index].floor() + edge.rem_euclid(1.0);
        point[1] -= rise;
        let reference = self.screen(point)[index];
        snap(reference) - reference
    }

    /// Whether an object draws its second copy. Under another level or surface
    /// of an isometric view it does not: the copy would cover its floors.
    fn repeats(&self, object: &WorldObject) -> bool {
        let covered = matches!(self.projection, Projection::Isometric { .. })
            && (object.level < self.top_level || self.under_surface(object));
        object.double_draw && !covered
    }

    /// Adds the draws of one object: its parts, their repeats and its last
    /// pixels under each floor of `cut`. `places` are what
    /// [`Self::ground_after`] gives.
    #[allow(clippy::too_many_arguments)]
    fn entries(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        index: u32,
        strips: Option<large::Strips>,
        cut: Option<&Cut>,
        places: &[Option<u16>],
        entries: &mut Vec<Entry>,
    ) {
        let object = objects[index as usize];
        let after = places.get(index as usize).copied().flatten();
        let draw = |repeat, part| Draw {
            object: index,
            repeat,
            part,
        };
        for part in large::parts(strips) {
            let place = large::place(object, part, strips);
            for repeat in [false, true] {
                if repeat && !self.repeats(object) {
                    continue;
                }
                let mut key = self.order_key(view, object, place, repeat, after);
                if matches!(part, Part::Band(..)) && !repeat {
                    // After the ground there, before all that stands.
                    (key.phase, key.rank) = (0, u32::MAX);
                }
                entries.push((key, None, draw(repeat, part)));
            }
        }
        for (side, slot, floor) in cut.into_iter().flat_map(Cut::floors) {
            // Under one floor, objects follow each other as they do elsewhere.
            let strip = strips.map_or(Part::Whole, |strips| {
                Part::Strip(side, slot.min(strips.counts[side] - 1))
            });
            let own = large::place(object, strip, strips);
            let own = self.order_key(view, object, own, false, None);
            let key = self.under(view, objects, places, object, (side, slot, floor));
            let part = Part::LastPixels(side, slot, floor);
            entries.push((key, Some(own), draw(false, part)));
        }
    }

    /// The key of an object's last pixels under one floor: on which side of its
    /// front, how many tiles from the front one, and its index.
    fn under(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        places: &[Option<u16>],
        object: &WorldObject,
        (side, slot, floor): (usize, u16, u32),
    ) -> OrderKey {
        let mut tile = [0, 1].map(|axis| object.tile[axis] + i64::from(object.footprint[axis]) - 1);
        tile[side] -= i64::from(slot);
        let after = places.get(floor as usize).copied().flatten();
        self.last_pixels_key(view, object, tile, objects[floor as usize], after)
    }

    /// The painter-order key of one draw.
    ///
    /// Isometric scenes walk diagonal slots. Slot `k` draws, in order: the
    /// ground of diagonal `k` that goes first (see [`Self::ground_first`]),
    /// the standing art whose front tile is on diagonal `k - 1`, then the
    /// rest of the ground of diagonal `k`. Standing art therefore draws over
    /// flat ground on the next diagonal, which its lower corners overlap,
    /// and under ground there that rises above its base. A double-draw
    /// repeat draws at the end of the standing art of the next diagonal.
    ///
    /// Every level does so on its own within a slot. What stands there draws
    /// surface by surface, and ground right after the highest of them it is in
    /// front of, whichever surface it belongs to. A deck thus covers who is
    /// under it, and nobody on it or on the bank it starts from.
    ///
    /// Seen from above, ground never covers what stands on it: each surface's
    /// ground draws whole, and right before it the art that it is the lowest
    /// surface to lie above. All other art follows row by row.
    ///
    /// `place` is the front tile of what the draw shows, and how many
    /// diagonals behind it that sorts.
    fn order_key(
        &self,
        view: &WorldView,
        object: &WorldObject,
        ([front_x, front_y], further): ([i64; 2], i64),
        repeat: bool,
        after: Option<u16>,
    ) -> OrderKey {
        let bump = i64::from(repeat);
        let rank = if repeat {
            u32::from(u16::MAX) + 1
        } else {
            u32::from(object.layer_rank)
        };
        let ground = object.layer_rank < view.ground_layer_ranks && !repeat;
        match self.projection {
            Projection::Isometric { .. } => {
                let diagonal = front_x + front_y - further;
                let own = object.surface;
                let (primary, after, phase) = match (object.anchor, repeat) {
                    (_, true) => (diagonal + 2, own, 1),
                    (Anchor::Standing, false) => (diagonal + 1, own, 1),
                    (Anchor::Ground, false) => {
                        after.map_or((diagonal, 0, 0), |after| (diagonal, after, 2))
                    }
                };
                OrderKey {
                    storey: 0,
                    group: 1,
                    primary,
                    level: object.level,
                    after,
                    phase,
                    surface: own,
                    rank,
                    sub_layer: object.sub_layer,
                    row: 0,
                    column: front_x,
                }
            }
            Projection::TopDown { .. } if ground => OrderKey {
                storey: object.level,
                group: 2 * u32::from(object.surface),
                primary: i64::from(object.layer_rank),
                level: 0,
                after: 0,
                phase: 0,
                surface: 0,
                rank: 0,
                sub_layer: object.sub_layer,
                row: object.tile[1],
                column: object.tile[0],
            },
            Projection::TopDown { .. } => OrderKey {
                storey: object.level,
                group: surfaces::cover(view, object)
                    .map_or(u32::MAX, |above| 2 * u32::from(above) - 1),
                primary: front_y + bump,
                level: 0,
                after: 0,
                phase: 0,
                surface: 0,
                rank,
                sub_layer: object.sub_layer,
                row: 0,
                column: front_x,
            },
        }
    }

    /// Art pixels by which the art of bent ground reaches past its tile. With
    /// smooth edges, a sample between two tiles whose centres lie in neither's
    /// art would show what is behind them, so it is a pixel of the screen at
    /// least, but at most half the tile.
    fn seam_bleed(&self) -> f64 {
        let Projection::Isometric {
            tile_width,
            tile_height,
        } = self.projection
        else {
            return SEAM_BLEED_PX;
        };
        if !self.smooth_edges {
            return SEAM_BLEED_PX;
        }
        let most = (f64::from(tile_width) / 4.0).min(f64::from(tile_height) / 2.0);
        (SEAM_BLEED_PX / self.zoom).min(most).max(SEAM_BLEED_PX)
    }

    /// The painter-order key of the last pixels of standing art under a floor
    /// over `tile`: right before that floor, which draws
    /// after the surface `after` if it is ground. Overhead art stands, and so
    /// draws later than all of the object's level there, but not always than
    /// the ground of its own.
    fn last_pixels_key(
        &self,
        view: &WorldView,
        object: &WorldObject,
        tile: [i64; 2],
        floor: &WorldObject,
        after: Option<u16>,
    ) -> OrderKey {
        if floor.anchor == Anchor::Ground {
            return OrderKey {
                rank: 0,
                sub_layer: i16::MIN,
                column: i64::MIN,
                ..self.order_key(view, floor, (tile, 0), false, after)
            };
        }
        let (after, phase) = if floor.level > object.level {
            (0, 0)
        } else {
            (u16::MAX, 3)
        };
        OrderKey {
            storey: 0,
            group: 1,
            primary: tile[0] + tile[1],
            level: floor.level,
            after,
            phase,
            surface: 0,
            rank: 0,
            sub_layer: i16::MIN,
            row: 0,
            column: i64::MIN,
        }
    }

    /// The surface whose standing art each object draws right after if it is
    /// isometric ground, or `None` if it draws first; empty in top-down.
    ///
    /// Ground on diagonal `k` goes first unless some standing object whose
    /// front tile is on diagonal `k - 1`, and whose art can overlap the
    /// ground's art horizontally on screen, stands lower than the ground's
    /// highest corner (both in screen pixels of lift). Screen x does not
    /// depend on heights, so the overlap test uses each object's widest
    /// frame, pivots, scale, rotation, glow and offset, widened by two screen
    /// pixels for snapping. It is conservative: a pair it cannot rule out counts as
    /// overlapping, and ground then keeps its 0.8 place. An object with
    /// faces reaches as far as they do, and stands as low as their lowest
    /// corner; up to [`SEAM_BLEED_PX`] below its base still counts as on it.
    ///
    /// With linked corners, art stands on the drawn ground at the front corner
    /// of its tile (see [`Self::standing_height`]), and only the corner of the
    /// ground nearest to that one counts, not the highest. Ground that goes on
    /// from under the feet is thus floor, however it rises beyond, and ground
    /// behind a cliff's edge a wall.
    ///
    /// A double-draw repeat draws in the slot of diagonal `k + 2`, so a
    /// double-drawn standing object also holds back the ground it can reach
    /// there that rises above its base, and a double-drawn ground object
    /// holds back all the ground it can reach there, as 0.8 drew it.
    ///
    /// Each object marks the ground columns it can reach, at most
    /// [`MAXIMUM_MARKED_COLUMNS`] per diagonal it holds back; one that
    /// reaches more marks that whole diagonal instead. A range that lies
    /// wholly outside where ground tiles can lie is skipped before any
    /// integer arithmetic. The marks are sorted vectors of the keys ground
    /// occupies, so with `n` objects and `g` ground objects the cost is
    /// O(n log g) after one O(g log g) sort, whatever the coordinates, and
    /// the result has no hash or seed in it.
    ///
    /// Those rules hold within a level, for ground of any of its surfaces and
    /// art on any other. Ground held back draws after the art of the highest
    /// surface that holds it back. On one tile, what lies under ground that draws
    /// first draws first too, so what a deck covers never shows over it. Within a slot, a level draws after every
    /// level below it, so upper ground covers lower art on the diagonals behind
    /// it.
    ///
    /// Each strip of large art holds back ground in front of its own tile.
    ///
    /// `strips` are those of each object, and `ground_reach` that of the
    /// [`widest_ground`] of the view.
    #[allow(clippy::too_many_lines)]
    fn ground_after(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        strips: &dyn Fn(usize) -> Option<large::Strips>,
        ground_reach: Option<f64>,
    ) -> Vec<Option<u16>> {
        let Projection::Isometric { tile_width, .. } = self.projection else {
            return Vec::new();
        };
        let half = f64::from(tile_width) / 2.0;
        let ppu = f64::from(self.stretch.pixels_per_unit);
        // Bent ground maps its art onto a diamond one art pixel larger than
        // its cell, so it can reach this much further than flat ground.
        let bent = half / (half - self.seam_bleed());
        let Some(ground_reach) = ground_reach else {
            return vec![None; objects.len()];
        };
        let ground_reach = ground_reach * bent;
        let margin = 2.0 / self.zoom;
        // The lowest base, in pixels of lift, that holds back each ground
        // tile (by diagonal and column) and each diagonal holding ground.
        // They are sorted once and hold only keys that ground occupies, so
        // every mark is a binary search and every read a direct index: no
        // hashing, and no input can make them slow.
        let mut marks = GroundMarks::new(objects, |object| {
            self.ground_corners(view, object).map(|height| height * ppu)
        });
        // Ground tiles lie within this many half tiles of column 0.
        #[allow(clippy::cast_precision_loss)]
        let bound = (2 * MAXIMUM_TILE_COORDINATE + 2) as f64;
        let mut hold = |object: &WorldObject, held: Held, front: [i64; 2]| {
            let (targets, base, centre, reach) = held;
            let reach = reach + ground_reach + margin;
            // Columns are counted in `f64`. Skipping a range that lies
            // wholly outside where ground can lie is what keeps a huge offset
            // or tiny zoom from overflowing the integer casts below; the
            // clamp after it only guards them defensively.
            let (low, high) = (
                ((centre - reach) / half).ceil(),
                ((centre + reach) / half).floor(),
            );
            if high < low || high < -bound || low > bound {
                return;
            }
            let (low, high) = (low.max(-bound), high.min(bound));
            #[allow(clippy::cast_precision_loss)]
            let wide = (high - low) / 2.0 + 1.0 > MAXIMUM_MARKED_COLUMNS as f64;
            #[allow(clippy::cast_possible_truncation)]
            let (low, high) = (low as i64, high as i64);
            let columns = (!wide).then_some(low..=high);
            // Ground touches the feet with one corner, or lies to one side.
            let feet = (self.stretch.linked_corners && object.anchor == Anchor::Standing)
                .then_some((front[0] + front[1] + 1, front[0] - front[1]));
            for target in targets {
                let side = feet.and_then(|(near, column)| (near == target).then_some(column));
                let diagonal = (object.level, target);
                marks.hold(diagonal, columns.clone(), side, base, object.surface);
            }
        };
        for (index, object) in objects.iter().enumerate() {
            let repeats = self.repeats(object);
            let strips = strips(index);
            for part in large::parts(strips) {
                if matches!(part, Part::Band(..)) {
                    continue;
                }
                let (front, further) = large::place(object, part, strips);
                let reached = holds_back(self, view, object, front, repeats, half, ppu, bent);
                let Some((targets, base, centre, reach)) = reached else {
                    break;
                };
                let Part::Strip(side, slot) = part else {
                    hold(object, (targets, base, centre, reach), front);
                    continue;
                };
                // The ground before what others stand on is its own.
                if further > 0 {
                    continue;
                }
                // Ground that rises evenly under all of the art is no wall.
                let rise =
                    self.foot_height(view, object, front) - self.standing_height(view, object);
                let base = base + rise.max(0.0) * ppu;
                // Each strip holds back ground for the art above it, and the
                // outermost for what reaches past it. Without linked corners
                // the first one does so for all of the art.
                #[allow(clippy::cast_precision_loss)]
                let column = (front[0] - front[1]) as f64 * half;
                let counts = strips.map_or([1; 2], |strips| strips.counts);
                let every = slot == 0 && !self.stretch.linked_corners;
                let [left, right] = [0, 1].map(|end| {
                    if slot > 0 && end != side {
                        0.0
                    } else if every || counts[end] <= slot + 1 {
                        f64::INFINITY
                    } else {
                        half
                    }
                });
                let left = (centre - reach).max(column - left);
                let right = (centre + reach).min(column + right);
                if left < right {
                    let centre = f64::midpoint(left, right);
                    hold(object, (targets, base, centre, (right - left) / 2.0), front);
                }
            }
        }
        objects
            .iter()
            .enumerate()
            .map(|(index, _)| marks.after(index))
            .collect()
    }

    /// Which objects are ground that draws first.
    #[cfg(test)]
    fn ground_first(&self, view: &WorldView, objects: &[&WorldObject]) -> Vec<bool> {
        let after = self.ground_after(
            view,
            objects,
            &|_| None,
            widest_ground(objects, self.half_width()),
        );
        let ground = objects.iter().map(|object| object.anchor == Anchor::Ground);
        let pairs = ground.zip(after);
        pairs
            .map(|(ground, after)| ground && after.is_none())
            .collect()
    }

    /// The height at which an object stands, without its `z`. With linked
    /// corners that is the drawn ground under its feet, at the front of its
    /// footprint. Faces are measured from the tile itself.
    fn standing_height(&self, view: &WorldView, object: &WorldObject) -> f64 {
        let front = [0, 1].map(|axis| object.tile[axis] + i64::from(object.footprint[axis]) - 1);
        self.foot_height(view, object, front)
    }

    /// The same at the front of one tile of its footprint.
    fn foot_height(&self, view: &WorldView, object: &WorldObject, tile: [i64; 2]) -> f64 {
        let isometric = matches!(self.projection, Projection::Isometric { .. });
        if !isometric || !self.stretch.linked_corners || !object.faces.is_empty() {
            return Self::tile_height(view, object);
        }
        self.corner_at(view, object, tile.map(|at| at + 1), tile)
    }

    /// The height of the drawn ground of `tile` at one of its corners.
    fn corner_at(
        &self,
        view: &WorldView,
        object: &WorldObject,
        corner: [i64; 2],
        tile: [i64; 2],
    ) -> f64 {
        let terrain = Terrain::of(view, object);
        let own = terrain.heights.get(tile[0], tile[1]).unwrap_or(0);
        self.corner_height(terrain, corner, tile, own) + terrain.elevation
    }

    /// The height of the ground at an object's head tile, its level's
    /// elevation included.
    fn tile_height(view: &WorldView, object: &WorldObject) -> f64 {
        let terrain = Terrain::of(view, object);
        let own = terrain.heights.get(object.tile[0], object.tile[1]);
        f64::from(own.unwrap_or(0)) + terrain.elevation
    }

    /// The heights of a ground tile's four corners, from its surface alone.
    fn ground_corners(&self, view: &WorldView, object: &WorldObject) -> [f64; 4] {
        self.surface_corners(Terrain::of(view, object), object.tile)
    }

    /// As [`Self::ground_corners`], for ground on a tile of any surface.
    fn surface_corners(&self, terrain: Terrain<'_>, tile: [i64; 2]) -> [f64; 4] {
        let [x, y] = tile;
        let own = terrain.heights.get(x, y).unwrap_or(0);
        // Most ground is level.
        if terrain.heights.level_around(tile, own) {
            return [f64::from(own) + terrain.elevation; 4];
        }
        [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]]
            .map(|corner| self.corner_height(terrain, corner, tile, own) + terrain.elevation)
    }

    /// Quads one draw of an object emits before culling: a bent isometric
    /// tile and one shaded unevenly are meshes, a cliff face takes a quad a
    /// row, and a glow adds a halo.
    fn quads_per_draw(&self, view: &WorldView, object: &WorldObject) -> usize {
        if !object.faces.is_empty() {
            return object.faces.len();
        }
        if object.anchor == Anchor::Standing {
            return 1
                + usize::from(self.bends(object))
                + usize::from(object.glow.is_some())
                + usize::from(object.contact.is_some());
        }
        let mesh = || {
            matches!(self.projection, Projection::Isometric { .. })
                && (!flat(&self.ground_corners(view, object))
                    || self
                        .corner_shades(view, object)
                        .is_some_and(|shades| uneven(&shades)))
        };
        let ground = match object.picture_in(view) {
            Some(picture) => self.picture_quads(view, object, picture),
            None if mesh() => usize::from(MESH_STEPS * MESH_STEPS),
            None => 1,
        };
        let faces = self.faces(view, object).into_iter().flatten();
        ground + faces.map(|face| face.pieces().count()).sum::<usize>()
    }

    /// The height `tile`, which is `own` high, gives a corner of itself.
    fn corner_height(
        &self,
        terrain: Terrain<'_>,
        corner: [i64; 2],
        tile: [i64; 2],
        own: i32,
    ) -> f64 {
        if !self.stretch.enabled {
            return f64::from(own);
        }
        let mut samples = [0_i32; 4];
        let mut count = 0;
        for height in self
            .around(terrain, corner, tile, own)
            .into_iter()
            .flatten()
        {
            samples[count] = height;
            count += 1;
        }
        if count == 0 {
            return f64::from(own);
        }
        let samples = &samples[..count];
        match self.stretch.rule {
            CornerRule::Mean => {
                samples.iter().map(|value| f64::from(*value)).sum::<f64>()
                    / f64::from(u32::try_from(samples.len()).unwrap_or(1))
            }
            CornerRule::Max => f64::from(*samples.iter().max().unwrap_or(&own)),
            CornerRule::Min => f64::from(*samples.iter().min().unwrap_or(&own)),
        }
    }

    /// What every quad of one draw of an object's `frame` starts from.
    fn base_quad(
        &self,
        object: &WorldObject,
        frame: AnimationFrame,
        painter_order: u32,
        repeat: bool,
        sight: Sight,
    ) -> Quad {
        let texture = frame.texture;
        // Light carries the fog of what it falls on.
        let (tint, grayscale) = if self.lighting.is_some() && !object.emissive {
            ([1.0; 3], 0.0)
        } else {
            (sight.tint, sight.grayscale)
        };
        Quad {
            semantic_id: object.semantic_id,
            part: if repeat { 0x8000 } else { 0 },
            resource_id: texture.id,
            resource_revision: texture.revision,
            resource_digest: texture.digest,
            frame: frame.rect,
            positions: [[0.0; 2]; 4],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depth: 0,
            painter_order,
            color: [
                object.tint[0] * tint[0],
                object.tint[1] * tint[1],
                object.tint[2] * tint[2],
                object.alpha * sight.opacity,
            ],
            grayscale: object.grayscale.max(grayscale),
            glow: None,
            shade: [1.0; 4],
            light: None,
            spot: false,
            water: None,
            relief: None,
            reveal: if object.shows_covered() {
                Reveal::Seen
            } else if object.hides {
                Reveal::None
            } else {
                Reveal::Aside
            },
            line: None,
            pickable: object.pickable && !repeat && !sight.cut,
            sampling: self.sampling,
            layer: Layer::World,
        }
    }

    /// The lines of an object's art in this frame.
    #[allow(clippy::cast_possible_truncation)]
    fn edge_line(
        &self,
        object: &WorldObject,
        line: HiddenLine,
        frame: AnimationFrame,
        sight: Sight,
    ) -> EdgeLine {
        let (width, height) = frame.size();
        // Whole pixels of the screen, as parts of one would show in places only.
        let pixels = (f64::from(line.width) * self.zoom).round().max(1.0);
        let step = |axis: usize, side: u32| {
            let texels = pixels / self.zoom / f64::from(object.scale[axis]);
            (texels / f64::from(side)).min(1.0) as f32
        };
        // Light carries the fog of what it falls on.
        let tint = if self.lighting.is_some() && !object.emissive {
            [1.0; 3]
        } else {
            sight.tint
        };
        let shown = |[red, green, blue, alpha]: [f32; 4]| {
            let [r, g, b] = tint.map(|tint| 1.0 + (tint - 1.0) * line.light);
            let alpha = alpha * object.alpha * sight.opacity;
            [red * r, green * g, blue * b, alpha]
        };
        EdgeLine {
            color: shown(line.color),
            inner: shown(line.inner),
            step_uv: [step(0, width), step(1, height)],
            light: line.light,
        }
    }

    /// What the size and cost of a frame's quads depend on: the frame's size,
    /// and its pivot if they are cut or bent at the object's place. `cut` says
    /// whether a floor cuts the object.
    fn kind(
        &self,
        object: &WorldObject,
        frame: AnimationFrame,
        cut: bool,
    ) -> ((u32, u32), Option<[u32; 2]>) {
        let placed = object.anchor == Anchor::Ground || self.bends(object) || cut;
        let pivot = frame.pivot.filter(|_| placed);
        (frame.size(), pivot.map(|pivot| pivot.map(f32::to_bits)))
    }

    /// How often an object's quads count towards a view's limits: once for
    /// each draw, and once for a copy that shows through what covers it.
    fn draws(&self, object: &WorldObject) -> usize {
        1 + usize::from(self.repeats(object)) + usize::from(object.shows_covered())
    }

    /// The raster samples of all of an object's draws, from what [`Self::emit`]
    /// counts for the first. That has the lines of its copy in it, which a
    /// second draw does not have. Nothing drawn twice has a glow, whose samples
    /// would have to be told apart.
    fn all_samples(&self, object: &WorldObject, first: u64) -> u64 {
        let of_line = object.hidden_line.map_or(0, HiddenLine::samples_per_pixel);
        let second = u64::from(self.repeats(object)) * first.div_ceil(1 + of_line);
        let shown_through = u64::from(object.show_through > 0.0) * first;
        first.saturating_add(second).saturating_add(shown_through)
    }

    /// Whether standing art takes its light along two sides of its tiles,
    /// which takes two quads.
    fn bends(&self, object: &WorldObject) -> bool {
        self.lighting.is_some()
            && !object.emissive
            && object.footprint != [1, 1]
            && matches!(self.projection, Projection::Isometric { .. })
    }

    /// The light of an object's quad whose corners lie `at` these points,
    /// counted in tiles from its head tile, with their height in art pixels.
    /// The quad shows the light of the object's own tiles only.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn light(&self, object: &WorldObject, at: [[f64; 3]; 4]) -> Option<QuadLight> {
        self.light_at(
            object.tile,
            object.footprint,
            object.level,
            object.emissive,
            at,
        )
    }

    /// As [`Self::light`], for any tiles.
    fn light_at(
        &self,
        tile: [i64; 2],
        footprint: [u16; 2],
        level: i16,
        emissive: bool,
        at: [[f64; 3]; 4],
    ) -> Option<QuadLight> {
        let lit = self.lighting.is_some() && !emissive;
        lit.then(|| self.light_of(tile, footprint, level, at))
    }

    /// As [`Self::light_at`], also in a view without light.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn light_of(
        &self,
        tile: [i64; 2],
        footprint: [u16; 2],
        level: i16,
        at: [[f64; 3]; 4],
    ) -> QuadLight {
        let first = [0, 1].map(|axis| tile[axis] - self.light_origin[axis]);
        let edge = |axis: usize, across: i64| {
            (first[axis] + across + TILE_OFFSET).clamp(0, i64::from(u16::MAX)) as u16
        };
        let [across, down] = footprint.map(i64::from);
        let full = self.lighting.map_or(1.0, |lighting| lighting.fade_height);
        let full = f64::from(full).max(1.0);
        QuadLight {
            level: level_name(self.levels.binary_search(&level).unwrap_or(0)),
            tiles: [edge(0, 0), edge(1, 0), edge(0, across), edge(1, down)],
            at: at.map(|[x, y, height]| {
                [first[0] as f64 + x, first[1] as f64 + y, height / full]
                    .map(|value| value.clamp(-65_536.0, 65_536.0) as f32)
            }),
            cover: QuadCover::NONE,
        }
    }

    /// What can lie on an object's ground.
    fn ground_cover(&self, object: &WorldObject) -> QuadCover {
        let way = match self.projection {
            Projection::Isometric { .. } => CoverWay::Flat,
            Projection::TopDown { .. } => CoverWay::Round,
        };
        self.cover(object, None, way, [false; 2])
    }

    /// The light of a quad of ground whose corners lie at these points of its tiles,
    /// with what can lie there. That needs light, also in a view without any.
    fn ground_light(
        &self,
        object: &WorldObject,
        cover: QuadCover,
        at: [[f64; 2]; 4],
    ) -> Option<QuadLight> {
        let lit = cover.kind().is_some() || self.lighting.is_some() && !object.emissive;
        lit.then(|| QuadLight {
            cover,
            ..self.light_of(
                object.tile,
                object.footprint,
                object.level,
                at.map(|[x, y]| [x, y, 0.0]),
            )
        })
    }

    /// What can lie on a quad of an object, if it is of a kind: on the top of a
    /// wall, on a side of it, and on the tile before that whose light it shows if
    /// `back` says so. Its layer is a
    /// [`LandLayer`] until [`land::name_layers`] knows where each level's begin.
    fn cover(
        &self,
        object: &WorldObject,
        top: Option<WallTop>,
        way: CoverWay,
        back: [bool; 2],
    ) -> QuadCover {
        let layer = match top {
            _ if object.overhead || object.surface > 0 => LandLayer::Above,
            None => LandLayer::Ground,
            Some(WallTop::South) => LandLayer::SouthTop,
            Some(WallTop::East) => LandLayer::EastTop,
        };
        object
            .cover
            .filter(|_| self.covers)
            .and_then(|kind| QuadCover::new(kind, layer as u8, way))
            .map_or(QuadCover::NONE, |cover| cover.behind(back))
    }

    /// The `water` of an object's quad whose corners lie `at` these points,
    /// counted in tiles from its head tile.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn water(&self, object: &WorldObject, water: Water, at: [[f64; 2]; 4]) -> QuadWater {
        if let Some(local) = &self.local {
            local.made_water(at);
        }
        let seconds = self.clock_millis as f64 / 1_000.0;
        let size = f64::from(water.size);
        // From the nearest repeat, so that far tiles are as exact as near ones.
        let first = [0, 1].map(|axis| {
            let tile = object.tile[axis] as f64 - f64::from(water.flow[axis]) * seconds;
            (tile / size).rem_euclid(f64::from(WATER_REPEAT))
        });
        QuadWater {
            at: at.map(|point| [0, 1].map(|axis| (first[axis] + point[axis] / size) as f32)),
            time: (seconds * f64::from(water.speed) / WATER_SECONDS).fract() as f32,
            ripple: water.ripple,
            glint: water.glint,
        }
    }

    /// Checks a quad with these corners and adds it to `quads` if it is in
    /// view. Returns the raster samples it may cost wherever it lies.
    ///
    /// Every quad is checked before culling, so whether a view compiles
    /// never depends on what is in view. `span` is the quad's size from its
    /// local geometry, independent of where it lies; spans over the scene's
    /// dimension limit and corners that overflow to infinity are an invalid
    /// view, not quads to cull. A quad whose corners collapse onto a line
    /// covers no pixels and is dropped.
    #[allow(clippy::large_types_passed_by_value)]
    fn push(
        &self,
        quads: Option<&mut Vec<Quad>>,
        mut quad: Quad,
        corners: [[f64; 2]; 4],
        span: [f64; 2],
        skewed: bool,
    ) -> Result<u64, Error> {
        if !span.iter().all(|extent| *extent <= self.maximum_span) {
            return Err(Error::InvalidValue);
        }
        #[allow(clippy::cast_possible_truncation)]
        let positions = corners.map(|point| point.map(|value| value as f32));
        quad.positions = positions;
        if !quad
            .positions
            .iter()
            .flatten()
            .all(|value| value.is_finite())
        {
            return Err(Error::InvalidValue);
        }
        if let Some(local) = &self.local {
            // What is out of view is dropped once the quad is placed.
            if let Some(quads) = quads {
                quads.push(quad);
                local.made(corners);
            }
        } else if let Some(quads) = quads
            && self.visible(&quad)
            && !collapsed(&quad)
        {
            quads.push(quad);
        }
        Ok(self.raster_estimate(span, skewed, quad.glow))
    }

    /// Adds the part of a quad that `cutter` leaves of it, or all of it without
    /// one. As [`Self::push`] otherwise.
    #[allow(clippy::large_types_passed_by_value)]
    fn push_part(
        &self,
        cutter: Option<&mut Cutter<'_>>,
        quads: Option<&mut Vec<Quad>>,
        quad: Quad,
        corners: [[f64; 2]; 4],
        span: [f64; 2],
        skewed: bool,
    ) -> Result<u64, Error> {
        match cutter {
            Some(cutter) => self.push_cut(cutter, quads, quad, corners, span, skewed),
            None => self.push(quads, quad, corners, span, skewed),
        }
    }

    /// Emits one draw's cliff faces, which come before the ground above them
    /// because it covers their top edge. As [`Self::emit`] otherwise.
    fn emit_faces(
        &self,
        view: &WorldView,
        object: &WorldObject,
        painter_order: u32,
        repeat: bool,
        sight: Sight,
        mut quads: Option<&mut Vec<Quad>>,
    ) -> Result<u64, Error> {
        let Some(cliff) = object.cliff else {
            return Ok(0);
        };
        let base = self.base_quad(object, cliff.frame(), painter_order, repeat, sight);
        let mut samples = 0_u64;
        for (index, face) in (0_u16..).zip(self.faces(view, object)) {
            let Some(face) = face else { continue };
            // The sides take the pixel edges of the ground around them, so no
            // gap opens beside a face. Under a picture they reach out to its
            // edge too, whichever kind of ground is next to it.
            let exact =
                matches!(self.projection, Projection::Isometric { .. }) && object.picture.is_some();
            let side = |point: [f64; 2], outer: fn(f64, f64) -> f64| {
                let [x, y] = self.screen(point);
                let side = centre_edge(x + self.ground_shift(0, point[0], 0.0));
                let side = if exact {
                    outer(side, self.picture_edge(0, x))
                } else {
                    side
                };
                [side, y]
            };
            let top = [side(face.top[0], f64::min), side(face.top[1], f64::max)];
            let across =
                std::array::from_fn(|axis| (face.top[1][axis] - face.top[0][axis]) * self.zoom);
            // A point from the top left corner, given the way to the right.
            let place = |across: [f64; 2], [along, depth]: [f64; 2]| {
                [along * across[0], along * across[1] + depth * self.zoom]
            };
            for (piece, FacePiece { points, uvs }) in (0_u16..).zip(face.pieces()) {
                let corners = points.map(|point| {
                    let across = std::array::from_fn(|axis| top[1][axis] - top[0][axis]);
                    let [x, y] = place(across, point);
                    [top[0][0] + x, top[0][1] + y]
                });
                let quad = Quad {
                    part: base.part + index * MAXIMUM_FACE_PARTS + piece,
                    uvs,
                    shade: [face.shade; 4],
                    // The edge the face hangs from, which its tile lights.
                    light: self.light(
                        object,
                        points.map(|[along, _]| {
                            if index == 0 {
                                [along, 1.0, 0.0]
                            } else {
                                [1.0, 1.0 - along, 0.0]
                            }
                        }),
                    ),
                    ..base
                };
                samples = samples.saturating_add(self.push(
                    quads.as_deref_mut(),
                    quad,
                    corners,
                    span_of(&points.map(|point| place(across, point))),
                    true,
                )?);
            }
        }
        Ok(samples)
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    /// Emits the object's quads for one animation frame into `quads`, or
    /// only checks them when `quads` is `None`. Returns the raster samples
    /// those quads may cost wherever they lie in view.
    fn emit(
        &self,
        view: &WorldView,
        object: &WorldObject,
        frame: AnimationFrame,
        painter_order: u32,
        repeat: bool,
        sight: Sight,
        mut cutter: Option<&mut Cutter<'_>>,
        mut quads: Option<&mut Vec<Quad>>,
    ) -> Result<u64, Error> {
        if !object.faces.is_empty() {
            return self.emit_object_faces(
                view,
                object,
                painter_order,
                repeat,
                sight,
                cutter,
                quads,
            );
        }
        let tile_height = Self::tile_height(view, object);
        let base = self.base_quad(object, frame, painter_order, repeat, sight);
        let part_base = base.part;
        // A sheet frame is art of its rectangle's size; texture
        // coordinates are relative to the rectangle.
        let (frame_w, frame_h) = frame.size();
        let art_w = f64::from(frame_w);
        let art_h = f64::from(frame_h);
        let pivot = frame.pivot_point();
        let mut samples = 0_u64;
        // The art takes one a pixel, and a copy with its lines more.
        let of_line = object.hidden_line.map_or(0, HiddenLine::samples_per_pixel);
        let mut push = |quad: Quad, corners: [[f64; 2]; 4], span: [f64; 2], skewed: bool| {
            let copied = quad.reveal == Reveal::Seen;
            let own = self.push_part(
                cutter.as_deref_mut(),
                quads.as_deref_mut(),
                quad,
                corners,
                span,
                skewed,
            )?;
            let all = own.saturating_mul(if copied { 1 + of_line } else { 1 });
            samples = samples.saturating_add(all);
            Ok(())
        };
        if object.anchor == Anchor::Ground {
            let part_base = if object.cliff.is_some() {
                part_base + FACE_PARTS
            } else {
                part_base
            };
            let cover = self.ground_cover(object);
            // What lies needs light, which then has the fog, also in a view
            // without any. All else there keeps its own.
            let covered = cover.kind().is_some();
            let base = if covered {
                self.base_quad(object, frame, painter_order, repeat, sight.clear())
            } else {
                base
            };
            let base = Quad {
                part: part_base,
                ..base
            };
            let shades = self.corner_shades(view, object);
            match self.projection {
                Projection::Isometric {
                    tile_width,
                    tile_height: diamond_height,
                } => {
                    let [tile_x, tile_y] = object.tile;
                    let heights = self.ground_corners(view, object);
                    #[allow(clippy::cast_precision_loss)]
                    let lattice = [
                        (tile_x as f64, tile_y as f64),
                        ((tile_x + 1) as f64, tile_y as f64),
                        ((tile_x + 1) as f64, (tile_y + 1) as f64),
                        (tile_x as f64, (tile_y + 1) as f64),
                    ];
                    let corners: [[f64; 2]; 4] = std::array::from_fn(|index| {
                        let (u, v) = lattice[index];
                        self.screen(self.world(u, v, heights[index]))
                    });
                    // The same corners relative to the first, from the
                    // tile's own geometry, so spans do not depend on where
                    // the tile lies.
                    let ppu = f64::from(self.stretch.pixels_per_unit);
                    let local: [[f64; 2]; 4] = std::array::from_fn(|index| {
                        let (u, v) = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)][index];
                        [
                            (u - v) * f64::from(tile_width) / 2.0 * self.zoom,
                            ((u + v) * f64::from(diamond_height) / 2.0
                                - (heights[index] - heights[0]) * ppu)
                                * self.zoom,
                        ]
                    });
                    // The point of the art in the middle of the tile. The
                    // pivot lies on its front corner, as for standing art.
                    let center_x = pivot[0];
                    let center_y = pivot[1] - (f64::from(diamond_height) - 1.0) / 2.0;
                    // Bent tiles map their art onto a diamond one art pixel larger than the
                    // lattice cell, so neighbouring meshes overlap instead of leaving
                    // hairline gaps where the art's stepped edges no longer interlock.
                    // Level ones do not, so smooth edges change nothing about them.
                    let bleed = if flat(&heights) {
                        SEAM_BLEED_PX
                    } else {
                        self.seam_bleed()
                    };
                    let half_w = f64::from(tile_width) / 2.0 - bleed;
                    let half_h = f64::from(diamond_height) / 2.0 - bleed / 2.0;
                    let place = |image: [f64; 2], [half_w, half_h]: [f64; 2]| {
                        let across = (image[0] - center_x) / half_w;
                        let down = (image[1] - center_y) / half_h + 1.0;
                        [f64::midpoint(across, down), (down - across) / 2.0]
                    };
                    let inside = |image| place(image, [half_w, half_h]);
                    // Where art lands on the tile. Level tiles draw theirs
                    // unstretched, which light may ignore but not the sharp
                    // lines of water.
                    let lands = |image| {
                        if flat(&heights) {
                            let halves = [tile_width, diamond_height];
                            place(image, halves.map(|size| f64::from(size) / 2.0))
                        } else {
                            inside(image)
                        }
                    };
                    let weights = |[east, south]: [f64; 2]| {
                        [
                            (1.0 - east) * (1.0 - south),
                            east * (1.0 - south),
                            east * south,
                            (1.0 - east) * south,
                        ]
                    };
                    let map = |corners: [[f64; 2]; 4], image: [f64; 2]| {
                        let mut point = [0.0; 2];
                        for (weight, corner) in weights(inside(image)).iter().zip(corners) {
                            point[0] += weight * corner[0];
                            point[1] += weight * corner[1];
                        }
                        point
                    };
                    // Shade runs on a little past the diamond's edge, as far
                    // as its own art's corners lie, and then holds, so taller
                    // art keeps the brightness of the slope under it.
                    #[allow(clippy::cast_possible_truncation, clippy::manual_clamp)]
                    let shade = |image: [f64; 2]| {
                        shades.map_or(1.0, |shades| {
                            let held = inside(image)
                                .map(|value| value.max(-SHADE_REACH).min(1.0 + SHADE_REACH));
                            weights(held)
                                .iter()
                                .zip(shades)
                                .map(|(weight, shade)| weight * f64::from(shade))
                                .sum::<f64>()
                                .max(0.0)
                                .min(f64::from(MAXIMUM_SHADE)) as f32
                        })
                    };
                    // The quad of these texture coordinates, with its light
                    // and water. Bent ground has 16 of them a tile, so what
                    // it does without is not worked out.
                    let laid = |uvs: [[f64; 2]; 4]| {
                        let images = uvs.map(|[u, v]| [u * art_w, v * art_h]);
                        // What lies ends with its tile as sharply as water.
                        let at = |image| {
                            if covered { lands(image) } else { inside(image) }
                        };
                        Quad {
                            light: self.ground_light(object, cover, images.map(at)),
                            water: object
                                .water
                                .map(|water| self.water(object, water, images.map(lands))),
                            ..base
                        }
                    };
                    if flat(&heights) {
                        // The art's edges in world pixels before the tile's
                        // rise are multiples of half a pixel, so exact and
                        // equal wherever neighbouring art meets; each edge
                        // then subtracts the same rise once.
                        #[allow(clippy::cast_precision_loss)]
                        let (across, down) =
                            ((tile_x - tile_y) as f64, (tile_x + tile_y + 1) as f64);
                        let left = across * f64::from(tile_width) / 2.0 - center_x;
                        let top = down * f64::from(diamond_height) / 2.0 - center_y;
                        let rise = heights[0] * ppu;
                        let (corners, uvs) =
                            self.ground_quad([left, top], [left + art_w, top + art_h], rise);
                        let size = [art_w * self.zoom, art_h * self.zoom];
                        if !shades.as_ref().is_some_and(uneven) {
                            let shade = shades.map_or(1.0, |shades| shades[0]);
                            push(
                                Quad {
                                    uvs,
                                    shade: [shade; 4],
                                    ..laid(uvs.map(|uv| uv.map(f64::from)))
                                },
                                corners,
                                size,
                                false,
                            )?;
                            return Ok(samples);
                        }
                        // The same pixels and texels as one quad, cut along
                        // whole pixels so each part takes its own shade.
                        let cut = |axis: usize, step: u16| {
                            let (start, end) = (corners[0][axis], corners[2][axis]);
                            let (first, last) = (f64::from(uvs[0][axis]), f64::from(uvs[2][axis]));
                            let part = f64::from(step) / f64::from(MESH_STEPS);
                            let edge = snap(start + (end - start) * part);
                            let along = if end > start {
                                (edge - start) / (end - start)
                            } else {
                                0.0
                            };
                            (edge, first + (last - first) * along)
                        };
                        let span = size.map(|size| size / f64::from(MESH_STEPS) + 1.0);
                        for row in 0..MESH_STEPS {
                            for column in 0..MESH_STEPS {
                                let ((left, u0), (right, u1)) =
                                    (cut(0, column), cut(0, column + 1));
                                let ((top, v0), (bottom, v1)) = (cut(1, row), cut(1, row + 1));
                                let uvs = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
                                #[allow(clippy::cast_possible_truncation)]
                                push(
                                    Quad {
                                        part: part_base + row * MESH_STEPS + column,
                                        uvs: uvs.map(|uv| uv.map(|value| value as f32)),
                                        shade: uvs.map(|[u, v]| shade([u * art_w, v * art_h])),
                                        ..laid(uvs)
                                    },
                                    [[left, top], [right, top], [right, bottom], [left, bottom]],
                                    span,
                                    false,
                                )?;
                            }
                        }
                    } else {
                        let steps = MESH_STEPS;
                        for row in 0..steps {
                            for column in 0..steps {
                                let image = |c: u16, r: u16| {
                                    [
                                        art_w * f64::from(c) / f64::from(steps),
                                        art_h * f64::from(r) / f64::from(steps),
                                    ]
                                };
                                let cell = [
                                    image(column, row),
                                    image(column + 1, row),
                                    image(column + 1, row + 1),
                                    image(column, row + 1),
                                ];
                                #[allow(clippy::cast_possible_truncation)]
                                push(
                                    Quad {
                                        part: part_base + row * steps + column,
                                        uvs: cell.map(|point| {
                                            [(point[0] / art_w) as f32, (point[1] / art_h) as f32]
                                        }),
                                        shade: cell.map(shade),
                                        ..laid(
                                            cell.map(|point| [point[0] / art_w, point[1] / art_h]),
                                        )
                                    },
                                    cell.map(|point| map(corners, point)),
                                    span_of(&cell.map(|point| map(local, point))),
                                    true,
                                )?;
                            }
                        }
                    }
                }
                Projection::TopDown { tile_size } => {
                    #[allow(clippy::cast_precision_loss)]
                    let [x, y] = object.tile.map(|value| value as f64);
                    let [across, down] = object.footprint.map(f64::from);
                    let rise = tile_height * f64::from(self.stretch.pixels_per_unit);
                    let size = f64::from(tile_size) * self.zoom;
                    let (corners, uvs) = self.ground_quad(
                        self.world(x, y, 0.0),
                        self.world(x + across, y + down, 0.0),
                        rise,
                    );
                    let at = uvs.map(|[u, v]| [f64::from(u) * across, f64::from(v) * down]);
                    push(
                        Quad {
                            uvs,
                            shade: shades.unwrap_or([1.0; 4]),
                            light: self.ground_light(object, cover, at),
                            water: object.water.map(|water| self.water(object, water, at)),
                            ..base
                        },
                        corners,
                        [size * across, size * down],
                        false,
                    )?;
                }
            }
            return Ok(samples);
        }
        if let Some(contact) = object
            .contact
            .filter(|contact| !repeat && contact.strength > 0.0)
        {
            let (corners, span) = self.contact_corners(view, object, contact);
            push(
                Quad {
                    color: [
                        0.0,
                        0.0,
                        0.0,
                        contact.strength * object.alpha * sight.opacity,
                    ],
                    grayscale: 0.0,
                    spot: true,
                    reveal: Reveal::None,
                    pickable: false,
                    ..base
                },
                corners,
                span,
                true,
            )?;
        }
        // Standing art: its pivot at the front of the footprint.
        let footprint = [
            f64::from(object.footprint[0]),
            f64::from(object.footprint[1]),
        ];
        #[allow(clippy::cast_precision_loss)]
        let (head_x, head_y) = (object.tile[0] as f64, object.tile[1] as f64);
        let elevation = self.standing_height(view, object) + f64::from(object.z);
        let anchor = match self.projection {
            Projection::Isometric { .. } => {
                let front = self.screen(self.world(
                    head_x + footprint[0],
                    head_y + footprint[1],
                    elevation,
                ));
                [front[0], front[1] - 0.5 * self.zoom]
            }
            Projection::TopDown { .. } => self.screen(self.world(
                head_x + footprint[0] / 2.0,
                head_y + footprint[1],
                elevation,
            )),
        };
        let width = art_w * f64::from(object.scale[0]) * self.zoom;
        let height = art_h * f64::from(object.scale[1]) * self.zoom;
        // The art's left or top edge, and how far from it the pivot lies.
        let edge = |axis: usize| {
            let texel = f64::from(object.scale[axis]) * self.zoom;
            let into = pivot[axis] * texel;
            let offset = f64::from(object.offset_px[axis]) * self.zoom;
            if texel.fract() == 0.0 || !object.animation.has_pivots() {
                return (snap(anchor[axis] - into + offset), into);
            }
            // The edges of frames that name one point lie parts of a pixel
            // apart here. Snapping each would shift what they show against
            // each other, so the point they share is snapped instead. As for
            // ground, the small offset keeps texels' edges off pixel centres.
            let into = into + GROUND_TIE_OFFSET_PX;
            (snap(anchor[axis] + offset) - into, into)
        };
        let ((left, across), (top, _)) = (edge(0), edge(1));
        let rotation = f64::from(object.rotation_degrees).to_radians();
        let rotate = |corners: [[f64; 2]; 4]| -> [[f64; 2]; 4] {
            if rotation == 0.0 {
                return corners;
            }
            let center = [left + width / 2.0, top + height / 2.0];
            let (sin, cos) = rotation.sin_cos();
            // Rotate the corners as `f32` would hold them, about the exact
            // centre.
            #[allow(clippy::cast_possible_truncation)]
            corners.map(|point| {
                let dx = f64::from(point[0] as f32) - center[0];
                let dy = f64::from(point[1] as f32) - center[1];
                [
                    center[0] + dx * cos - dy * sin,
                    center[1] + dx * sin + dy * cos,
                ]
            })
        };
        if let Some(glow) = object.glow {
            let radius = f64::from(glow.radius_px);
            let pad_x = radius * f64::from(object.scale[0]) * self.zoom;
            let pad_y = radius * f64::from(object.scale[1]) * self.zoom;
            let extend_u = radius / art_w;
            let extend_v = radius / art_h;
            let (glow_width, glow_height) = (width + 2.0 * pad_x, height + 2.0 * pad_y);
            #[allow(clippy::cast_possible_truncation)]
            let glow_quad = Quad {
                part: part_base + 1,
                uvs: [
                    [-extend_u as f32, -extend_v as f32],
                    [(1.0 + extend_u) as f32, -extend_v as f32],
                    [(1.0 + extend_u) as f32, (1.0 + extend_v) as f32],
                    [-extend_u as f32, (1.0 + extend_v) as f32],
                ],
                color: [1.0; 4],
                grayscale: 0.0,
                glow: Some(Glow {
                    color: [
                        glow.color[0] * sight.tint[0],
                        glow.color[1] * sight.tint[1],
                        glow.color[2] * sight.tint[2],
                        self.glow_alpha(object, glow, sight),
                    ],
                    // Validation keeps the radius within the art, so this
                    // is the full radius.
                    radius_uv: [extend_u as f32, extend_v as f32],
                }),
                light: None,
                reveal: Reveal::None,
                pickable: false,
                ..base
            };
            push(
                glow_quad,
                rotate(rect(left - pad_x, top - pad_y, glow_width, glow_height)),
                rotated_span(glow_width, glow_height, rotation),
                rotation != 0.0,
            )?;
        }
        // Across the art, light changes along the tile's diagonal, or its row
        // from above; up the art it moves from the ground's light to that
        // above it. The diagonal of more tiles than one would lead through
        // the middle of them, which walls or fog may hide, so there light
        // follows the two sides towards the viewer instead.
        let foot =
            anchor[1] + f64::from(object.z) * f64::from(self.stretch.pixels_per_unit) * self.zoom;
        let bent = self.bends(object);
        let light = |corners: [[f64; 2]; 4]| {
            let at = corners.map(|[x, y]| {
                let aside = (x - anchor[0]) / self.zoom;
                let height = (foot - y) / self.zoom;
                let [front_x, front_y] = footprint.map(|side| side - 0.5);
                match self.projection {
                    Projection::Isometric { tile_width, .. } => {
                        let aside = aside / f64::from(tile_width);
                        if bent {
                            let (left, right) = (aside.min(0.0), aside.max(0.0));
                            [front_x + 2.0 * left, front_y - 2.0 * right, height]
                        } else {
                            [0.5 + aside, 0.5 - aside, height]
                        }
                    }
                    Projection::TopDown { tile_size } => [
                        footprint[0] / 2.0 + aside / f64::from(tile_size),
                        front_y,
                        height,
                    ],
                }
            });
            self.light(object, at)
        };
        if !bent {
            let corners = rotate(rect(left, top, width, height));
            push(
                Quad {
                    part: part_base + 2,
                    light: light(corners),
                    ..base
                },
                corners,
                rotated_span(width, height, rotation),
                rotation != 0.0,
            )?;
            return Ok(samples);
        }
        // One quad a side, cut along a whole pixel. The bend stays
        // upright, so in turned art it only roughly follows the sides.
        let cut = snap(anchor[0]).max(left).min(left + width);
        #[allow(clippy::cast_possible_truncation)]
        let along = ((cut - left) / width) as f32;
        // Its place in the art, which does not depend on the camera.
        let share = (across - f64::from(object.offset_px[0]) * self.zoom)
            .max(0.0)
            .min(width);
        for (part, [start, end], [from, to], share) in [
            (2, [left, cut], [0.0, along], share),
            (3, [cut, left + width], [along, 1.0], width - share),
        ] {
            let corners = rotate([
                [start, top],
                [end, top],
                [end, top + height],
                [start, top + height],
            ]);
            push(
                Quad {
                    part: part_base + part,
                    uvs: [[from, 0.0], [to, 0.0], [to, 1.0], [from, 1.0]],
                    light: light(corners),
                    ..base
                },
                corners,
                rotated_span((share + 1.0).min(width), height, rotation),
                rotation != 0.0,
            )?;
        }
        Ok(samples)
    }

    /// How opaque the glow of an object is at the view's clock.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn glow_alpha(&self, object: &WorldObject, glow: GlowEffect, sight: Sight) -> f32 {
        let strength = if glow.pulse_millis == 0 {
            1.0
        } else {
            let period = u64::from(glow.pulse_millis);
            let phase = (self.clock_millis % period) as f64 / period as f64;
            0.4 + 0.6 * (1.0 - (2.0 * phase - 1.0).abs())
        };
        (f64::from(glow.color[3]) * strength * f64::from(object.alpha) * f64::from(sight.opacity))
            as f32
    }

    /// The square around an object's contact shadow, laid on its ground, and
    /// its span on screen.
    fn contact_corners(
        &self,
        view: &WorldView,
        object: &WorldObject,
        contact: ContactShadow,
    ) -> ([[f64; 2]; 4], [f64; 2]) {
        #[allow(clippy::cast_precision_loss)]
        let head = object.tile.map(|value| value as f64);
        let middle = object.footprint.map(|side| f64::from(side) / 2.0);
        let radius = f64::from(contact.radius);
        // Only isometric ground of one tile follows its corners; any other
        // shadow is level, as high as the art stands.
        let ground = self.standing_height(view, object);
        let heights = match self.projection {
            Projection::Isometric { .. } if object.footprint == [1, 1] => {
                self.ground_corners(view, object)
            }
            _ => [ground; 4],
        };
        let ways = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        let points = ways.map(|way: [f64; 2]| {
            let [east, south] = [0, 1].map(|axis| middle[axis] + way[axis] * radius);
            let [a, b, c, d] = heights;
            // Taken from one corner, so level ground keeps its exact height.
            let rise = (b - a) * east + (d - a) * south + (a - b + c - d) * east * south;
            ([east, south], if flat(&heights) { 0.0 } else { rise })
        });
        let offset = object.offset_px.map(|value| f64::from(value) * self.zoom);
        let corners = points.map(|([east, south], rise)| {
            let [x, y] =
                self.screen(self.world(head[0] + east, head[1] + south, heights[0] + rise));
            [x + offset[0], y + offset[1]]
        });
        // From its own geometry, so that it does not depend on the place.
        let local = points.map(|([east, south], rise)| {
            self.world(east, south, rise).map(|value| value * self.zoom)
        });
        (corners, span_of(&local))
    }

    /// Raster samples a quad of this span may cost wherever it lies in view:
    /// its box widened by a pixel for sub-pixel placement and capped at the
    /// viewport, twice over for a skewed quad (one box per triangle), times
    /// its samples per pixel. It never undercounts the scene's own charge.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::manual_clamp
    )]
    fn raster_estimate(&self, span: [f64; 2], skewed: bool, glow: Option<Glow>) -> u64 {
        // Not `clamp`: its panic message formats floats, which adds 17 KB to
        // the browser bundle.
        let axis = |extent: f64, size: f64| (extent.ceil() + 1.0).max(0.0).min(size) as u64;
        let pixels = axis(span[0], self.viewport[0]) * axis(span[1], self.viewport[1]);
        let per_pixel = match glow {
            Some(glow) if glow.radius_uv.iter().any(|radius| *radius > 0.0) => {
                GLOW_SAMPLES_PER_PIXEL
            }
            _ => 1,
        };
        pixels
            .saturating_mul(1 + u64::from(skewed))
            .saturating_mul(per_pixel)
    }

    fn visible(&self, quad: &Quad) -> bool {
        let (min_x, max_x, min_y, max_y) = quad.positions.iter().fold(
            (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
            |(min_x, max_x, min_y, max_y), point| {
                (
                    min_x.min(point[0]),
                    max_x.max(point[0]),
                    min_y.min(point[1]),
                    max_y.max(point[1]),
                )
            },
        );
        f64::from(max_x) > 0.0
            && f64::from(max_y) > 0.0
            && f64::from(min_x) < self.viewport[0]
            && f64::from(min_y) < self.viewport[1]
    }
}

/// Parts of a pixel that [`snap`] tells apart. Rounding noise is far smaller:
/// about 1/65,536 px for an `f32` offset of a tile at zoom 8.
const SNAP_STEPS: f64 = 1_024.0;

/// Snaps an axis-aligned edge to the pixel grid, rounding halves up, so pixel
/// centres fall on texel centres and every backend samples the same texels.
///
/// An edge often lies exactly between two pixels, such as that of a figure the
/// camera follows in a window of odd size, and rounding noise puts it a little
/// to either side from frame to frame. It is therefore rounded to
/// [`SNAP_STEPS`] first, so that it always snaps the same way.
fn snap(value: f64) -> f64 {
    let steady = (value * SNAP_STEPS + 0.5).floor() / SNAP_STEPS;
    (steady + 0.5).floor()
}

/// The pixel edge before the first pixel whose centre lies at or after
/// `value`. Edges snapped this way cover the pixel centres from a start
/// (inclusive) to an end (exclusive), the same rule by which nearest sampling
/// gives a centre on a texel boundary to the later texel. An edge at zero is
/// positive zero, as `snap` gives, so quads keep the same bits.
///
/// It needs no rounding against noise as `snap` does: ground at whole zooms
/// already lies on whole pixels, and at others [`GROUND_TIE_OFFSET_PX`] keeps
/// the edges of round camera positions off the pixel centres.
fn centre_edge(value: f64) -> f64 {
    (value - 0.5).ceil() + 0.0
}

fn rect(left: f64, top: f64, width: f64, height: f64) -> [[f64; 2]; 4] {
    let right = left + width;
    let bottom = top + height;
    [[left, top], [right, top], [right, bottom], [left, bottom]]
}

/// How far inside the texture's edges ground art maps its own edges, in
/// texture coordinates, at zooms that are not whole numbers. Every pixel
/// centre a ground quad covers lies inside its unsnapped art, but `f32`
/// interpolation on any backend could carry a centre on the art's edge just
/// outside it, where texels read as transparent. The margin keeps such
/// centres inside. It grows the art by 1/65,536 of its size each way, so a
/// pixel centre lying on the boundary between neighbouring art, to within
/// that much, is drawn by both rather than by neither; painter order picks
/// the one that shows.
const GROUND_UV_MARGIN: f64 = 1.0 / 65_536.0;

/// How far all ground moves up and left, in pixels, at zooms that are not
/// whole numbers.
///
/// With the camera at a round position, such as on a tile corner at zoom
/// 0.5, 0.75, 1.25 or 1.5, texel boundaries land exactly on pixel centres.
/// Nearest sampling gives such a centre the later texel, as whole-zoom art
/// always does, but the [`GROUND_UV_MARGIN`] moves boundaries by up to
/// 1/65,536 of the art's size about its centre, which would give it the
/// earlier texel in the right or lower half of each tile and stripe periodic
/// art. Moving the art by 1/128 px puts those centres just inside the later
/// texel across the whole tile. Ties remain only for cameras exactly 1/128 px
/// off a round position, and within art more than 512 px across, where the
/// margin outgrows the offset near the art's edges. At such a camera a pixel
/// centre can lie exactly on the edge between neighbouring art, and the
/// margin keeps it inside both, so the ground still covers it.
/// A power of two, so the move is exact in `f64`.
const GROUND_TIE_OFFSET_PX: f64 = 1.0 / 128.0;

/// How long [`QuadWater::time`] takes from 0 to 1 at a speed of 1.
const WATER_SECONDS: f64 = 32.0;

/// The widest and tallest frame of an object's animation.
fn widest(object: &WorldObject) -> (u32, u32) {
    object
        .animation
        .frames
        .iter()
        .fold((0_u32, 0_u32), |(width, height), frame| {
            let (frame_w, frame_h) = frame.size();
            (width.max(frame_w), height.max(frame_h))
        })
}

/// How far the art of ground reaches to either side of the middle of its tile,
/// in art pixels, in any frame. A picture is cut to its tile, which reaches
/// `half` its width.
fn ground_reach(object: &WorldObject, half: f64) -> f64 {
    if object.picture.is_some() {
        return half;
    }
    let frames = object.animation.frames.iter();
    frames.fold(0.0, |reach, frame| {
        let pivot = frame.pivot_point()[0];
        reach.max(pivot).max(f64::from(frame.size().0) - pivot)
    })
}

/// For [`Projector::ground_first`]: the diagonals whose ground an object's
/// draws precede, the base in pixels of lift that ground must not rise
/// above to draw first, and the centre and half width in art pixels of
/// what the object can cover on screen.
type Held = (std::ops::RangeInclusive<i64>, f64, f64, f64);

/// What an object holds back whose draw shows at this front tile. `None` for
/// ground that does not draw twice.
#[allow(clippy::too_many_arguments)]
fn holds_back(
    projector: &Projector,
    view: &WorldView,
    object: &WorldObject,
    [front_x, front_y]: [i64; 2],
    repeats: bool,
    half: f64,
    ppu: f64,
    bent: f64,
) -> Option<Held> {
    let diagonal = front_x + front_y;
    // All of the art lies beside the front of its whole footprint.
    let ends = [0, 1].map(|axis| object.tile[axis] + i64::from(object.footprint[axis]));
    #[allow(clippy::cast_precision_loss)]
    let column = (ends[0] - ends[1]) as f64 * half;
    // Which diagonals the object's draws precede, and the base
    // their ground must not rise above to draw before them.
    match object.anchor {
        Anchor::Standing => {
            let (width, height) = widest(object);
            let radius = object.glow.map_or(0.0, |glow| f64::from(glow.radius_px));
            let [scale_x, scale_y] = object.scale.map(f64::from);
            let span = rotated_span(
                (f64::from(width) + 2.0 * radius) * scale_x,
                (f64::from(height) + 2.0 * radius) * scale_y,
                f64::from(object.rotation_degrees).to_radians(),
            );
            // Pivots move the middle of the art aside.
            let (left, right) = object.animation.frames.iter().fold(
                (f64::INFINITY, f64::NEG_INFINITY),
                |(left, right), frame| {
                    let middle = f64::from(frame.size().0) / 2.0 - frame.pivot_point()[0];
                    let aside = middle * scale_x;
                    (left.min(aside), right.max(aside))
                },
            );
            let (mut left, mut right) = (left - span[0] / 2.0, right + span[0] / 2.0);
            if let Some(contact) = object.contact {
                // The shadow stays, and can be wider than thin art.
                let shadow = 2.0 * f64::from(contact.radius) * half;
                (left, right) = (left.min(-shadow), right.max(shadow));
            }
            // With linked corners, art sunk below the ground it stands on, such
            // as somebody walking down, still counts as standing on it.
            let sunk = if projector.stretch.linked_corners {
                0
            } else {
                i32::MIN
            };
            let foot = projector.standing_height(view, object) + f64::from(object.z.max(sunk));
            let base = foot * ppu;
            let (centre, reach, low) = faces_reach(object, half).map_or(
                (f64::midpoint(left, right), (right - left) / 2.0, 0.0),
                |(reach, low)| (0.0, reach, low),
            );
            // The first draw precedes diagonal + 1; a repeat also
            // precedes the ground of diagonal + 2.
            Some((
                diagonal + 1..=diagonal + 1 + i64::from(repeats),
                base + low,
                column + f64::from(object.offset_px[0]) + centre,
                reach,
            ))
        }
        // A ground repeat precedes the ground of diagonal + 2 it
        // can reach, as in 0.8, whatever that ground's height.
        Anchor::Ground if repeats => Some((
            diagonal + 2..=diagonal + 2,
            f64::NEG_INFINITY,
            column,
            ground_reach(object, half) * bent,
        )),
        Anchor::Ground => None,
    }
}

/// How a view's cutaway and fog change one object.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sight {
    cut: bool,
    opacity: f32,
    tint: [f32; 3],
    grayscale: f32,
}

impl Sight {
    /// That of what is drawn in full.
    fn plain() -> Self {
        Self {
            cut: false,
            opacity: 1.0,
            tint: [1.0; 3],
            grayscale: 0.0,
        }
    }

    /// The same without its fog, for what takes that with its light.
    fn clear(self) -> Self {
        Self {
            cut: self.cut,
            opacity: self.opacity,
            ..Self::plain()
        }
    }

    fn of(view: &WorldView, object: &WorldObject, cut: bool) -> Self {
        let mut sight = Self {
            cut,
            ..Self::plain()
        };
        if cut {
            sight.opacity = view.cutaway.map_or(1.0, |cutaway| cutaway.opacity);
        }
        let front = [0, 1].map(|axis| object.tile[axis] + i64::from(object.footprint[axis]) - 1);
        match view.fog.get(&object.level).map(|fog| fog.get(front)) {
            Some(Visibility::Unseen) => sight.opacity = 0.0,
            Some(Visibility::Remembered) => {
                sight.tint = view.fog_style.tint;
                sight.grayscale = view.fog_style.grayscale;
            }
            Some(Visibility::Visible) | None => {}
        }
        sight
    }
}

/// A level and one of its diagonals.
type DiagonalKey = (i16, i64);
/// A diagonal, a column on it and a surface there.
type GroundKey = (DiagonalKey, i64, u16);

/// The marks on each ground tile key and on each diagonal of a surface holding
/// ground, for [`Projector::ground_first`]. The
/// keys are sorted once, so marking is a binary search and reading an
/// object's mark an index, whatever the keys.
struct GroundMarks {
    /// Unique keys in order.
    columns: Vec<(GroundKey, Ground)>,
    /// Unique levels and diagonals in order, each with the lowest base per
    /// surface of art too wide to mark columns.
    diagonals: Vec<(DiagonalKey, Vec<(u16, f64)>)>,
    /// Per object, its column and diagonal slots if it is ground.
    slots: Vec<Option<(u32, u32)>>,
}

/// The ground of one tile and surface.
struct Ground {
    /// Pixels of lift of its left and right corners and of its highest, each
    /// the least of this ground and of all above it on the tile: lower ground
    /// never draws after higher ground that covers it.
    left: f64,
    right: f64,
    highest: f64,
    /// The highest surface it is in front of somebody on.
    after: Option<u16>,
}

impl GroundMarks {
    fn new(objects: &[&WorldObject], corners: impl Fn(&WorldObject) -> [f64; 4]) -> Self {
        let mut keys: Vec<(GroundKey, u32)> = objects
            .iter()
            .enumerate()
            .filter(|(_, object)| object.anchor == Anchor::Ground)
            .filter_map(|(index, object)| {
                let [x, y] = object.tile;
                let key = ((object.level, x + y), x - y, object.surface);
                Some((key, u32::try_from(index).ok()?))
            })
            .collect();
        keys.sort_unstable();
        let mut marks = Self {
            columns: Vec::new(),
            diagonals: Vec::new(),
            slots: vec![None; objects.len()],
        };
        for (key, index) in keys {
            if marks.columns.last().is_none_or(|last| last.0 != key) {
                let [back, right, front, left] = corners(objects[index as usize]);
                let ground = Ground {
                    left,
                    right,
                    highest: back.max(right).max(front).max(left),
                    after: None,
                };
                marks.columns.push((key, ground));
            }
            if marks.diagonals.last().is_none_or(|last| last.0 != key.0) {
                marks.diagonals.push((key.0, Vec::new()));
            }
            // Slots count fewer entries than objects, which fit `u32`.
            #[allow(clippy::cast_possible_truncation)]
            let slot = (
                marks.columns.len() as u32 - 1,
                marks.diagonals.len() as u32 - 1,
            );
            marks.slots[index as usize] = Some(slot);
        }
        // From the uppermost ground of each tile down.
        for index in (1..marks.columns.len()).rev() {
            let (lower, upper) = marks.columns.split_at_mut(index);
            let (Some((below, ground)), Some((key, above))) = (lower.last_mut(), upper.first())
            else {
                continue;
            };
            if (below.0, below.1) == (key.0, key.1) {
                ground.left = ground.left.min(above.left);
                ground.right = ground.right.min(above.right);
                ground.highest = ground.highest.min(above.highest);
            }
        }
        marks
    }

    /// Puts the ground of a level's `diagonal` in `columns`, or all of it,
    /// after what stands on `surface`, unless it stays at or below `base`:
    /// with its corner nearest the feet in column `side`, or else with all.
    fn hold(
        &mut self,
        diagonal: DiagonalKey,
        columns: Option<std::ops::RangeInclusive<i64>>,
        side: Option<i64>,
        base: f64,
        surface: u16,
    ) {
        let Some(columns) = columns else {
            if let Ok(slot) = self
                .diagonals
                .binary_search_by_key(&diagonal, |entry| entry.0)
            {
                let marks = &mut self.diagonals[slot].1;
                match marks.iter_mut().find(|mark| mark.0 == surface) {
                    Some(mark) => mark.1 = mark.1.min(base),
                    None => marks.push((surface, base)),
                }
            }
            return;
        };
        let low = (diagonal, *columns.start(), 0);
        let high = (diagonal, *columns.end(), u16::MAX);
        let start = self.columns.partition_point(|entry| entry.0 < low);
        for (key, ground) in &mut self.columns[start..] {
            if *key > high {
                break;
            }
            let height = match side {
                Some(feet) if key.1 > feet => ground.left,
                Some(_) => ground.right,
                None => ground.highest,
            };
            if height > base {
                ground.after = ground.after.max(Some(surface));
            }
        }
    }

    /// The highest surface an object draws after somebody on, if it is ground
    /// that does not draw first.
    fn after(&self, index: usize) -> Option<u16> {
        let (column, diagonal) = self.slots[index]?;
        let ground = &self.columns[column as usize].1;
        let wide = self.diagonals[diagonal as usize].1.iter();
        wide.filter(|(_, base)| ground.highest > *base)
            .map(|(surface, _)| *surface)
            .max()
            .max(ground.after)
    }
}

/// Most ground tiles one object marks on each diagonal it holds back when
/// deciding which isometric ground draws first; wider art marks that whole
/// diagonal.
const MAXIMUM_MARKED_COLUMNS: i64 = 16;

/// Tiles past a diamond's edges up to which its shade runs on: its own art's
/// corners lie a little over half a tile out.
const SHADE_REACH: f64 = 0.6;

/// Rows and columns of the mesh a bent isometric tile becomes.
const MESH_STEPS: u16 = 4;
/// Part numbers a tile's cliff faces take. An object's parts draw in order,
/// so its ground, which covers their edges, is numbered after them.
const FACE_PARTS: u16 = 2 * MAXIMUM_FACE_PARTS;

/// Marks the part numbers of copies that show through what covers them. Standing
/// art has only a few parts, and a repeat has 0x8000 and no copy.
const COPY_PARTS: u16 = 0x4000;

/// Whether a tile's corners differ in shade.
#[allow(clippy::float_cmp)]
fn uneven(shades: &[f32; 4]) -> bool {
    shades.iter().any(|shade| *shade != shades[0])
}

#[allow(clippy::float_cmp)]
fn flat(heights: &[f64; 4]) -> bool {
    heights.iter().all(|value| *value == heights[0])
}

/// Whether a quad's corners lie on one line, so it covers no pixels.
fn collapsed(quad: &Quad) -> bool {
    let (min_x, max_x, min_y, max_y) = quad.positions.iter().fold(
        (f32::MAX, f32::MIN, f32::MAX, f32::MIN),
        |(min_x, max_x, min_y, max_y), point| {
            (
                min_x.min(point[0]),
                max_x.max(point[0]),
                min_y.min(point[1]),
                max_y.max(point[1]),
            )
        },
    );
    max_x - min_x <= 0.0 || max_y - min_y <= 0.0
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod effects_parts_tests;
#[cfg(test)]
mod effects_placed_tests;
#[cfg(test)]
mod effects_tests;
#[cfg(test)]
mod effects_way_tests;
#[cfg(test)]
mod face_tests;
#[cfg(test)]
mod kept_tests;
#[cfg(test)]
mod land_tests;
#[cfg(test)]
mod large_tests;
#[cfg(test)]
mod light_tests;
#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod linked_tests;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod pivot_tests;
#[cfg(test)]
mod shape_tests;
#[cfg(test)]
mod sky_tests;
#[cfg(test)]
mod storey_tests;
#[cfg(test)]
mod surface_tests;
#[cfg(test)]
mod walk_tests;
