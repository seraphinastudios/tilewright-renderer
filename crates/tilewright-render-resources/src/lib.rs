// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

mod bloom;
mod cover;
mod figure;
#[cfg(test)]
mod figure_art;
#[cfg(test)]
mod figure_tests;
mod grade;
mod line;
mod model;
mod model_blocks;
mod model_pose;
mod particles;
mod relief;
mod smooth;
mod solid;
mod solid_color;
mod solid_fit;
mod solid_look;
#[cfg(test)]
mod solid_look_tests;
mod solid_picture;
mod solid_sprite;
#[cfg(test)]
mod solid_tests;
mod vignette;
mod water;

pub use bloom::{BLOOM_BLOCK, BloomKernel, MAXIMUM_BLOOM_REACH, bloom_rgba8};
pub use cover::{
    COVER_DEEP, COVER_LEVEL, COVER_PATTERN_SIDE, COVER_ROW_REACH, COVER_TILE_STEPS, cover_cell,
    cover_here, cover_joint, cover_pattern, cover_quad_rgba8, cover_row_index, cover_rows,
    cover_tones, covered,
};
pub use figure::{
    ComposedFigure, DYE_AREAS, Dye, DyeMaterial, FEET_DEPTH, Figure, FigureError, FigureLayer,
    FigurePart, MAXIMUM_FIGURE_LAYERS, MAXIMUM_LAYER_LIFT, NO_LAYER, OUTLINE_LAYER, Outline,
    compose_figure,
};
pub use grade::{GradeMatrix, grade_rgba8};
pub use line::line_rgba8;
pub use model::{
    AgeGroup, BonePose, COARSEST_MODEL_GRID, FINEST_MODEL_GRID, Finish, GridBox,
    MAXIMUM_MODEL_BONES, MAXIMUM_MODEL_BYTES, MAXIMUM_MODEL_LEVELS, MAXIMUM_MODEL_MOVEMENTS,
    MAXIMUM_MODEL_NAME_BYTES, MAXIMUM_MODEL_POINTS, MAXIMUM_MODEL_POSES, MAXIMUM_MODEL_SURFACES,
    MAXIMUM_MODEL_TRIANGLES, MAXIMUM_MOVEMENT_MILLIS, MAXIMUM_NAMED_POINTS, Model, ModelBone,
    ModelError, ModelFault, ModelKind, ModelLevel, ModelParts, ModelPoint, ModelSurface, Movement,
    NamedPoint, PointWeights, STRIDE_STEPS, UNTURNED,
};
pub use model_blocks::{
    Cloth, ClothChain, ClothLink, Limb, MAXIMUM_CLOTH_CHAINS, MAXIMUM_CLOTH_LINKS,
    MAXIMUM_MODEL_BLOCKS, MAXIMUM_MODEL_LEGS, MAXIMUM_MODEL_LIMBS, MAXIMUM_SPRING, ModelBlock,
    MovementChange, PoseMark,
};
pub use model_pose::{BoneMatrix, ModelBox};
pub use particles::{check_particle_frames, draw_particle_rgba8, particle_rgba8};
pub use relief::{
    HeightRelief, NormalRelief, PLACE_STEPS, RELIEF_LEVEL, SHARE_STEPS, SHORT_PLACE, packed_way,
    relief_bend, relief_from_heights, relief_from_normals, relief_lean, relief_part,
};
use sha2::{Digest, Sha256};
pub use smooth::{
    CoveredSamples, MAXIMUM_SAMPLES, SMOOTH_SAMPLES, for_each_smooth_pixel, holds_uvs, shade_bounds,
};
pub use solid::{
    CameraSteps, DEPTH_STEPS, MIDDLE_DEPTH, OutsidePicture, SolidCorner, SolidPart, SolidPixel,
    SolidPoint, SolidSteps, SolidTriangle, SolidView, level_points, level_triangles, picture_place,
    posed_point, shown_level, solid_parts, turn_steps,
};
pub use solid_color::{light_of, stored_light, surface_rgb, surface_tint};
pub use solid_fit::{SurfacePicture, check_surfaces, surface_picture, thing_pose};
pub use solid_look::{
    Light, LineRule, LineSample, SmallPicture, light_at_foot, light_at_height, light_at_place,
    lined_rgb, lit_rgb, side_share, spot_middle, spot_share, spotted_rgb,
};
pub use solid_picture::{SolidPicture, Spot};
pub use solid_sprite::{SolidBoard, place_on_sprite};
use std::fmt;
use tilewright_scene::{
    Digest256, Glow, LIGHT_STEPS, Layer, LightField, Quad, QuadLight, QuadRelief, ResourceId,
    Sampling, TextureRect,
};
pub use vignette::{VignetteKernel, vignette_rgba8};
pub use water::{water_surface, water_texel};

pub const DEFAULT_MAXIMUM_RESOURCE_BYTES: usize = 16 * 1024 * 1024;
pub const DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES: u64 = 256 * 1024 * 1024;
/// Most distinct texture identities one scene may name, on every renderer.
pub use tilewright_scene::MAXIMUM_SCENE_TEXTURES;

/// Adds one distinct decoded texture to the default scene working-set budget.
///
/// # Errors
/// Returns [`Error::LimitExceeded`] on arithmetic overflow or above 256 MiB.
pub fn add_working_set_bytes(total: u64, additional: u64) -> Result<u64, Error> {
    let updated = total.checked_add(additional).ok_or(Error::LimitExceeded)?;
    if updated > DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES {
        return Err(Error::LimitExceeded);
    }
    Ok(updated)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceRequest {
    pub id: ResourceId,
    pub revision: u64,
    pub digest: Digest256,
    pub maximum_bytes: usize,
}

impl ResourceRequest {
    /// Checks identity and allocation bounds.
    ///
    /// # Errors
    /// Returns [`Error::InvalidRequest`] for an empty identity or unsafe bound.
    pub fn validate(self) -> Result<Self, Error> {
        if self.id.0 == 0
            || self.revision == 0
            || self.digest.0.iter().all(|byte| *byte == 0)
            || self.maximum_bytes == 0
            || self.maximum_bytes > DEFAULT_MAXIMUM_RESOURCE_BYTES
        {
            return Err(Error::InvalidRequest);
        }
        Ok(self)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceBlob {
    bytes: Vec<u8>,
}

impl ResourceBlob {
    /// Verifies and constructs a blob for the exact request identity.
    ///
    /// # Errors
    /// Returns [`Error::LimitExceeded`] when the byte count is zero or too large.
    pub fn for_request(request: ResourceRequest, bytes: Vec<u8>) -> Result<Self, Error> {
        let request = request.validate()?;
        if bytes.is_empty() || bytes.len() > request.maximum_bytes {
            return Err(Error::LimitExceeded);
        }
        if Sha256::digest(&bytes).as_slice() != request.digest.0 {
            return Err(Error::DigestMismatch);
        }
        Ok(Self { bytes })
    }

    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rgba8Image {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Rgba8Image {
    /// Decodes the bounded `ATX1` texture envelope.
    ///
    /// The encoding is `ATX1`, little-endian `u32` width and height, followed
    /// by tightly packed row-major RGBA8 pixels.
    ///
    /// # Errors
    /// Returns a format or limit error for malformed dimensions or byte counts.
    pub fn decode(
        blob: &ResourceBlob,
        maximum_dimension: u32,
        maximum_pixels: u64,
    ) -> Result<Self, Error> {
        let (width, height) = Self::envelope_dimensions(blob, maximum_dimension, maximum_pixels)?;
        Ok(Self {
            width,
            height,
            pixels: blob.bytes()[12..].to_vec(),
        })
    }

    /// The width and height of an `ATX1` envelope, checked exactly as
    /// [`Rgba8Image::decode`] checks them but without copying any pixels.
    ///
    /// # Errors
    /// Returns a format or limit error for malformed dimensions or byte counts.
    pub fn envelope_dimensions(
        blob: &ResourceBlob,
        maximum_dimension: u32,
        maximum_pixels: u64,
    ) -> Result<(u32, u32), Error> {
        let bytes = blob.bytes();
        if bytes.len() < 12 || &bytes[..4] != b"ATX1" {
            return Err(Error::InvalidFormat);
        }
        let width = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let height = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(Error::LimitExceeded)?;
        let byte_count = pixels.checked_mul(4).ok_or(Error::LimitExceeded)?;
        if width == 0
            || height == 0
            || width > maximum_dimension
            || height > maximum_dimension
            || pixels > maximum_pixels
            || usize::try_from(byte_count)
                .ok()
                .and_then(|count| count.checked_add(12))
                != Some(bytes.len())
        {
            return Err(Error::InvalidFormat);
        }
        Ok((width, height))
    }

    /// The `ATX1` envelope [`Rgba8Image::decode`] reads.
    #[must_use]
    pub fn envelope(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(12 + self.pixels.len());
        bytes.extend_from_slice(b"ATX1");
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        bytes.extend_from_slice(&self.pixels);
        bytes
    }

    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// Row-major RGBA8 pixels that can be sampled, whoever owns them.
pub trait Texels {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    /// `width × height × 4` bytes.
    fn pixels(&self) -> &[u8];
}

impl Texels for Rgba8Image {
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PixelBounds {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

/// Fixed-point subpixel resolution used for general quads: positions snap
/// to 1/256 px so every renderer path makes identical coverage decisions.
pub const SUBPIXEL_STEPS: i64 = 256;
const SUBPIXEL_SCALE: f64 = 256.0;

/// The quad with every corner on the shared subpixel grid. Every renderer
/// path rasterises this geometry.
fn snapped(quad: &Quad) -> Quad {
    Quad {
        positions: quad.positions.map(|point| point.map(subpixel_position)),
        ..*quad
    }
}

/// Pixel bounds of a quad on the shared subpixel grid, clipped to the target.
#[must_use]
pub fn quad_pixel_bounds(quad: &Quad, width: u32, height: u32) -> PixelBounds {
    snapped_bounds(&snapped(quad), width, height)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn snapped_bounds(quad: &Quad, width: u32, height: u32) -> PixelBounds {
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
    PixelBounds {
        left: ((min_x - 0.5).ceil().max(0.0) as u32).min(width),
        top: ((min_y - 0.5).ceil().max(0.0) as u32).min(height),
        right: ((max_x - 0.5).ceil().max(0.0) as u32).min(width),
        bottom: ((max_y - 0.5).ceil().max(0.0) as u32).min(height),
    }
}

/// Visits each covered pixel centre of a quad with its interpolated texture
/// coordinates. Corners are first snapped to [`SUBPIXEL_STEPS`], exactly as
/// GPU backends submit them. Axis-aligned quads then use half-open rectangle
/// coverage. Other quads are split into the triangles (0, 1, 2) and
/// (0, 2, 3) and filled with an exact integer edge test. Pixel centres on an
/// edge follow the GPU's top-left rule: they belong to top and left edges
/// only, so every pixel on a shared edge goes to exactly one triangle and
/// matches what the hardware colours. The reference renderer and the GPU
/// picking planes both use this function.
pub fn for_each_quad_pixel(
    quad: &Quad,
    width: u32,
    height: u32,
    visit: impl FnMut(u32, u32, usize, f32, f32, Surface),
) {
    for_each_relief_pixel(quad, None, width, height, visit);
}

/// [`for_each_quad_pixel`] with the relief of the quad, if it has one, for
/// [`Surface::ways`].
pub fn for_each_relief_pixel(
    quad: &Quad,
    relief: Option<&QuadRelief>,
    width: u32,
    height: u32,
    visit: impl FnMut(u32, u32, usize, f32, f32, Surface),
) {
    let target = PixelBounds {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    rasterize(quad, relief, target, width, visit);
}

/// [`for_each_relief_pixel`] for the pixels of `clip` alone.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::float_cmp,
    clippy::too_many_lines
)]
fn rasterize(
    quad: &Quad,
    relief: Option<&QuadRelief>,
    clip: PixelBounds,
    width: u32,
    mut visit: impl FnMut(u32, u32, usize, f32, f32, Surface),
) {
    let quad = &snapped(quad);
    let shades = quad
        .shade
        .map(|shade| f32::from(packed_shade(shade)) / SHADE_STEPS);
    let lights = quad.light.map(|light| light.at);
    let waters = quad.water.map(|water| water.at);
    let reliefs = relief.map(|relief| relief.ways.map(|ways| ways.map(relief::stored_way)));
    let even = shades.iter().all(|shade| *shade == shades[0]);
    if let Some(rect) = quad.aligned_rect() {
        let rect_width = rect.right - rect.left;
        let rect_height = rect.bottom - rect.top;
        let bounds = snapped_bounds(quad, clip.right, clip.bottom);
        for y in bounds.top.max(clip.top)..bounds.bottom {
            for x in bounds.left.max(clip.left)..bounds.right {
                let index = y as usize * width as usize + x as usize;
                let horizontal = (x as f32 + 0.5 - rect.left) / rect_width;
                let vertical = (y as f32 + 0.5 - rect.top) / rect_height;
                let u = rect.uv_min[0] + horizontal * (rect.uv_max[0] - rect.uv_min[0]);
                let v = rect.uv_min[1] + vertical * (rect.uv_max[1] - rect.uv_min[1]);
                let point = [x as f32 + 0.5, y as f32 + 0.5];
                let shade = if even {
                    shades[0]
                } else {
                    rect_blend(quad, shades, point)
                };
                let light = lights.map_or([0.0; 3], |at| {
                    std::array::from_fn(|axis| rect_blend(quad, at.map(|at| at[axis]), point))
                });
                let water = waters.map_or([0.0; 2], |at| {
                    std::array::from_fn(|axis| rect_blend(quad, at.map(|at| at[axis]), point))
                });
                let ways = reliefs.map_or([[0.0; 4]; 3], |at| {
                    blend_ways(|colour, part| {
                        rect_blend(quad, at.map(|ways| ways[colour][part]), point)
                    })
                });
                let surface = Surface {
                    shade,
                    light,
                    water,
                    ways,
                };
                visit(x, y, index, u, v, surface);
            }
        }
        return;
    }
    for triangle in [[0_usize, 1, 2], [0, 2, 3]] {
        let mut points = triangle.map(|corner| {
            let [x, y] = quad.positions[corner];
            (snap(x), snap(y))
        });
        let mut uvs = triangle.map(|corner| {
            let [u, v] = quad.uvs[corner];
            let [x, y, lift] = lights.map_or([0.0; 3], |lights| lights[corner]);
            let [across, along] = waters.map_or([0.0; 2], |waters| waters[corner]);
            [u, v, shades[corner], x, y, lift, across, along]
        });
        let mut ways = reliefs.map(|ways| triangle.map(|corner| ways[corner]));
        let mut area = edge(points[0], points[1], points[2]);
        if area == 0 {
            continue;
        }
        if area < 0 {
            points.swap(1, 2);
            uvs.swap(1, 2);
            if let Some(ways) = &mut ways {
                ways.swap(1, 2);
            }
            area = -area;
        }
        let min_x = points.iter().map(|point| point.0).min().unwrap_or(0);
        let max_x = points.iter().map(|point| point.0).max().unwrap_or(0);
        let min_y = points.iter().map(|point| point.1).min().unwrap_or(0);
        let max_y = points.iter().map(|point| point.1).max().unwrap_or(0);
        // Only pixels whose centres fall inside the triangle's box can be
        // covered; a triangle wholly outside the target scans nothing.
        let (Some((first_x, last_x)), Some((first_y, last_y))) = (
            centre_range(min_x, max_x, clip.left, clip.right),
            centre_range(min_y, max_y, clip.top, clip.bottom),
        ) else {
            continue;
        };
        let half = SUBPIXEL_STEPS / 2;
        let area_f = area as f64;
        for y in first_y..=last_y {
            let center_y = y * SUBPIXEL_STEPS + half;
            for x in first_x..=last_x {
                let center = (x * SUBPIXEL_STEPS + half, center_y);
                let w0 = edge(points[1], points[2], center);
                let w1 = edge(points[2], points[0], center);
                let w2 = edge(points[0], points[1], center);
                if covers(w0, points[1], points[2])
                    && covers(w1, points[2], points[0])
                    && covers(w2, points[0], points[1])
                {
                    let (w0, w1, w2) = (w0 as f64, w1 as f64, w2 as f64);
                    let blend = |corners: [f32; 3]| {
                        ((w0 * f64::from(corners[0])
                            + w1 * f64::from(corners[1])
                            + w2 * f64::from(corners[2]))
                            / area_f) as f32
                    };
                    let interpolate = |channel: usize| blend(uvs.map(|corner| corner[channel]));
                    let index = y as usize * width as usize + x as usize;
                    let shade = if even { shades[0] } else { interpolate(2) };
                    let (u, v) = (interpolate(0), interpolate(1));
                    let light = if lights.is_some() {
                        [interpolate(3), interpolate(4), interpolate(5)]
                    } else {
                        [0.0; 3]
                    };
                    let water = if waters.is_some() {
                        [interpolate(6), interpolate(7)]
                    } else {
                        [0.0; 2]
                    };
                    let ways = ways.map_or([[0.0; 4]; 3], |ways| {
                        blend_ways(|colour, part| blend(ways.map(|corner| corner[colour][part])))
                    });
                    let surface = Surface {
                        shade,
                        light,
                        water,
                        ways,
                    };
                    visit(x as u32, y as u32, index, u, v, surface);
                }
            }
        }
    }
}

/// Steps a corner's shade is stored in per unit of brightness.
pub const SHADE_STEPS: f32 = 32_767.0;

/// A corner's shade as GPU backends store it, in [`SHADE_STEPS`], so they
/// blend exactly the corner values the reference does. 1 stays exactly 1.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn packed_shade(shade: f32) -> u16 {
    (shade * SHADE_STEPS).round() as u16
}

/// What a quad's corners give at one pixel, besides texture coordinates.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    /// The blend of [`Quad::shade`].
    pub shade: f32,
    /// The blend of [`QuadLight::at`]; zeros for a quad without light.
    pub light: [f32; 3],
    /// Where the pixel lies in the pattern of the quad's water.
    pub water: [f32; 2],
    /// The blend of [`QuadRelief::ways`]; zeros without a relief.
    pub ways: [[f32; 4]; 3],
}

/// The ways of a pixel, from the blend of each number of each colour.
fn blend_ways(blend: impl Fn(usize, usize) -> f32) -> [[f32; 4]; 3] {
    std::array::from_fn(|colour| std::array::from_fn(|part| blend(colour, part)))
}

/// A corner value at a point of an axis-aligned rectangle: linear across the
/// two triangles GPUs draw it as.
fn rect_blend(quad: &Quad, corners: [f32; 4], point: [f32; 2]) -> f32 {
    let [origin, across, _, down] = quad.positions;
    let along = |corner: [f32; 2]| {
        let side = [corner[0] - origin[0], corner[1] - origin[1]];
        ((point[0] - origin[0]) * side[0] + (point[1] - origin[1]) * side[1])
            / (side[0] * side[0] + side[1] * side[1])
    };
    let (a, b) = (along(across), along(down));
    if a >= b {
        corners[0] + a * (corners[1] - corners[0]) + b * (corners[2] - corners[1])
    } else {
        corners[0] + b * (corners[3] - corners[0]) + a * (corners[2] - corners[3])
    }
}

/// The pixels from `start` up to `end` whose centres lie in the fixed-point
/// interval `[low, high]`.
fn centre_range(low: i64, high: i64, start: u32, end: u32) -> Option<(i64, i64)> {
    let half = SUBPIXEL_STEPS / 2;
    // The first centre at or after `low` and the last at or before `high`.
    let first = (low - half + SUBPIXEL_STEPS - 1)
        .div_euclid(SUBPIXEL_STEPS)
        .max(i64::from(start));
    let last = (high - half)
        .div_euclid(SUBPIXEL_STEPS)
        .min(i64::from(end) - 1);
    (first <= last).then_some((first, last))
}

#[allow(clippy::cast_possible_truncation)]
fn snap(value: f32) -> i64 {
    (f64::from(value) * SUBPIXEL_SCALE).round() as i64
}

/// A position rounded to the shared subpixel grid. GPU backends submit these
/// so the hardware's own snapping starts from the exact fixed-point corners
/// the reference rasteriser uses, whatever its rounding mode.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
pub fn subpixel_position(value: f32) -> f32 {
    (snap(value) as f64 / SUBPIXEL_SCALE) as f32
}

/// The coverage a quad draws at one pixel, exactly as the reference renderer
/// has it: 0 where the quad misses the pixel or shows nothing there. A
/// pickable quad is what picking reports at a pixel where this is not 0 and
/// no pickable quad drawn later has any. Glow halos count as 0.
///
/// `texels` is asked for the quad's texture only if the quad covers the
/// pixel, so testing every quad of a scene reads few textures.
///
/// # Errors
/// Returns what `texels` returns, or [`Error::FrameOutOfBounds`] when the
/// quad's frame does not lie inside its texture.
pub fn quad_coverage_at<T: Texels>(
    quad: &Quad,
    [x, y]: [u32; 2],
    clock_millis: u64,
    texels: impl FnOnce() -> Result<T, Error>,
) -> Result<u8, Error> {
    let (Some(right), Some(bottom)) = (x.checked_add(1), y.checked_add(1)) else {
        return Ok(0);
    };
    if quad.glow.is_some() {
        return Ok(0);
    }
    let clip = PixelBounds {
        left: x,
        top: y,
        right,
        bottom,
    };
    // A self-crossing quad can cover a pixel twice.
    let mut points = [None; 2];
    // Neither shade, light, water nor relief changes coverage.
    rasterize(quad, None, clip, 0, |_, _, _, u, v, _| {
        points[usize::from(points[0].is_some())] = Some((u, v));
    });
    if points[0].is_none() {
        return Ok(0);
    }
    let texels = texels()?;
    let frame = frame_in_image(quad.frame, texels.width(), texels.height())?;
    let mut coverage = 0;
    for (u, v) in points.into_iter().flatten() {
        let texel = quad_texel(&texels, frame, u, v, quad, &Surface::default());
        let alpha = shade_quad_rgba8(texel, quad, 1.0, clock_millis)[3];
        if alpha != 0 {
            coverage = alpha;
        }
    }
    Ok(coverage)
}

/// The edge function in `i128`: fixed-point coordinate differences can
/// exceed 2³² under permissive scene limits, so their products need more
/// than 64 bits.
fn edge(a: (i64, i64), b: (i64, i64), point: (i64, i64)) -> i128 {
    let difference = |to: i64, from: i64| i128::from(to) - i128::from(from);
    difference(b.0, a.0) * difference(point.1, a.1)
        - difference(b.1, a.1) * difference(point.0, a.0)
}

/// Whether a pixel centre with this edge weight is inside. Triangles are
/// wound so inside weights are positive in y-down screen space; there a top
/// edge runs rightward and a left edge runs upward, and only those edges keep
/// the centres lying exactly on them.
const fn covers(weight: i128, a: (i64, i64), b: (i64, i64)) -> bool {
    weight > 0 || (weight == 0 && (b.1 < a.1 || (b.1 == a.1 && b.0 > a.0)))
}

/// Samples a whole image at a texture coordinate, clamped to its edges.
#[must_use]
pub fn sample_rgba8(image: &Rgba8Image, u: f32, v: f32, sampling: Sampling) -> [u8; 4] {
    sample_frame_rgba8(
        image,
        TextureRect::whole(image.width(), image.height()),
        u,
        v,
        sampling,
    )
}

/// The texel of a frame, from its first one, that nearest sampling reads.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub(crate) fn nearest_texel(frame: TextureRect, u: f32, v: f32) -> [u32; 2] {
    let x = (u.clamp(0.0, 1.0 - f32::EPSILON) * frame.width as f32).floor() as u32;
    let y = (v.clamp(0.0, 1.0 - f32::EPSILON) * frame.height as f32).floor() as u32;
    [x.min(frame.width - 1), y.min(frame.height - 1)]
}

/// Samples one frame of an image at a texture coordinate relative to the
/// frame, clamped to the frame's edges: linear filtering never blends in a
/// texel outside the frame. Texels outside the image read as transparent.
///
/// Nearest sampling reads texel `floor(clamp(u, 0, 1 − ε) × width)` of the
/// frame. Linear sampling blends the two nearest texel columns at
/// `u × width − 0.5`, then the two rows likewise, rounding each blend to
/// 8 bits.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn sample_frame_rgba8(
    image: &impl Texels,
    frame: TextureRect,
    u: f32,
    v: f32,
    sampling: Sampling,
) -> [u8; 4] {
    if frame.width == 0 || frame.height == 0 {
        return [0; 4];
    }
    let at = |x: u32, y: u32| match (frame.x.checked_add(x), frame.y.checked_add(y)) {
        (Some(x), Some(y)) => texel(image, x, y),
        _ => [0; 4],
    };
    match sampling {
        Sampling::Nearest => {
            let [x, y] = nearest_texel(frame, u, v);
            at(x, y)
        }
        Sampling::Linear => {
            let x = u.mul_add(frame.width as f32, -0.5);
            let y = v.mul_add(frame.height as f32, -0.5);
            let x0 = (x.floor().max(0.0) as u32).min(frame.width - 1);
            let y0 = (y.floor().max(0.0) as u32).min(frame.height - 1);
            let x1 = x0.saturating_add(1).min(frame.width - 1);
            let y1 = y0.saturating_add(1).min(frame.height - 1);
            let fx = x.fract().max(0.0);
            let fy = y.fract().max(0.0);
            let top = mix(at(x0, y0), at(x1, y0), fx);
            let bottom = mix(at(x0, y1), at(x1, y1), fx);
            mix(top, bottom, fy)
        }
    }
}

/// The texels a quad samples from its decoded texture: its frame, or the
/// whole image when it has none.
///
/// # Errors
/// Returns [`Error::FrameOutOfBounds`] when the frame does not lie inside
/// the image.
pub fn quad_frame(quad: &Quad, image: &Rgba8Image) -> Result<TextureRect, Error> {
    frame_in_image(quad.frame, image.width(), image.height())
}

/// Resolves an optional frame against a `width` × `height` texture.
///
/// # Errors
/// Returns [`Error::FrameOutOfBounds`] when the frame does not lie inside
/// the texture.
pub fn frame_in_image(
    frame: Option<TextureRect>,
    width: u32,
    height: u32,
) -> Result<TextureRect, Error> {
    let frame = frame.unwrap_or(TextureRect::whole(width, height));
    if frame.fits(width, height) {
        Ok(frame)
    } else {
        Err(Error::FrameOutOfBounds)
    }
}

#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn shade_rgba8(texel: [u8; 4], color: [f32; 4], layer: Layer, clock_millis: u64) -> [u8; 4] {
    let mut output =
        std::array::from_fn(|channel| (f32::from(texel[channel]) * color[channel]).round() as u8);
    if layer == Layer::Effect {
        let amount = (clock_millis % 1_000) as f32 / 1_000.0 * 0.15;
        let original = output;
        for channel in 0..3 {
            output[channel] = f32::from(original[channel])
                .mul_add(1.0 - amount, f32::from(original[2 - channel]) * amount)
                .round() as u8;
        }
    }
    output
}

/// Samples a quad's frame; coordinates outside 0–1 of the frame are
/// transparent.
#[must_use]
pub fn sample_quad_rgba8(
    image: &impl Texels,
    frame: TextureRect,
    u: f32,
    v: f32,
    sampling: Sampling,
) -> [u8; 4] {
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return [0; 4];
    }
    sample_frame_rgba8(image, frame, u, v, sampling)
}

/// The colour a quad takes before its own, at a texture coordinate and point
/// of its [`Surface`], in steps of 1/255: its texture's, with its water, or
/// that of its spot.
#[must_use]
pub fn quad_texel(
    image: &impl Texels,
    frame: TextureRect,
    u: f32,
    v: f32,
    quad: &Quad,
    surface: &Surface,
) -> [f32; 4] {
    let texel = if quad.spot {
        spot_rgba8(u, v)
    } else {
        sample_quad_rgba8(image, frame, u, v, quad.sampling)
    }
    .map(f32::from);
    quad.water
        .map_or(texel, |water| water_texel(texel, &water, surface.water))
}

/// White, fading from the middle of 0–1 to nothing 0.5 away from it.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn spot_rgba8(u: f32, v: f32) -> [u8; 4] {
    let (x, y) = (u * 2.0 - 1.0, v * 2.0 - 1.0);
    let left = (1.0 - (x * x + y * y)).max(0.0);
    [255, 255, 255, (left * left * 255.0).round() as u8]
}

/// Luma weights used for greyscale.
pub const GRAYSCALE_WEIGHTS: [f32; 3] = [0.299, 0.587, 0.114];

/// Applies a quad's colour, the shade at a point of it, greyscale and layer
/// effect to a texel.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]
pub fn shade_quad_rgba8(texel: [f32; 4], quad: &Quad, shade: f32, clock_millis: u64) -> [u8; 4] {
    let mut channels: [f32; 4] =
        std::array::from_fn(|channel| texel[channel] * quad.color[channel]);
    for channel in channels.iter_mut().take(3) {
        *channel *= shade;
    }
    finished(channels, quad.grayscale, quad.layer, clock_millis)
}

/// Greyscale, whole numbers and the layer's effect.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn finished(mut channels: [f32; 4], grayscale: f32, layer: Layer, clock_millis: u64) -> [u8; 4] {
    let gray = channels[0] * GRAYSCALE_WEIGHTS[0]
        + channels[1] * GRAYSCALE_WEIGHTS[1]
        + channels[2] * GRAYSCALE_WEIGHTS[2];
    for channel in channels.iter_mut().take(3) {
        *channel += (gray - *channel) * grayscale;
    }
    let shaded = channels.map(|channel| channel.round().clamp(0.0, 255.0) as u8);
    shade_rgba8(shaded, [1.0; 4], layer, clock_millis)
}

/// [`shade_quad_rgba8`] with the scene's light, as [`sample_light`] gives it,
/// between the shade and the greyscale.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn light_quad_rgba8(
    texel: [f32; 4],
    quad: &Quad,
    shade: f32,
    light: [f32; 4],
    clock_millis: u64,
) -> [u8; 4] {
    let mut channels: [f32; 4] =
        std::array::from_fn(|channel| texel[channel] * quad.color[channel]);
    for (channel, light) in channels.iter_mut().zip(&light[..3]) {
        *channel = *channel * shade * light;
    }
    let grayscale = quad.grayscale.max(light[3]);
    finished(channels, grayscale, quad.layer, clock_millis)
}

/// A point this close below a tile's edge already shows the tile past it, so
/// edges that fall on pixel centres go the same way on every machine. One
/// part of an odd number: half a pixel is one part of an even one, so in tiles
/// of whole pixels no centre lies just this far from an edge.
pub const LIGHT_NUDGE: f32 = 1.0 / 1_023.0;

/// The light a quad shows where its [`QuadLight::at`] blends to `at`: red,
/// green and blue brightness and greyscale. The four samples around the point
/// blend, all from one tile, on each plane.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn sample_light(field: &LightField, light: &QuadLight, at: [f32; 3]) -> [f32; 4] {
    let steps = field.steps();
    let [first_x, first_y, end_x, end_y] = light.tiles.map(f32::from);
    // The first of the two samples along an axis, and the way to the second.
    let along = |value: f32, first: f32, end: f32| {
        // `clamp` would bring in the code that prints its bounds.
        let tile = (value + LIGHT_NUDGE).floor().min(end - 1.0).max(first);
        let point = (value - tile).clamp(0.0, 1.0) * (steps - 1) as f32;
        let low = point.floor().min((steps - 2) as f32);
        (tile as u32 * steps + low as u32, point - low)
    };
    let (column, right) = along(at[0], first_x, end_x);
    let (row, below) = along(at[1], first_y, end_y);
    let plane = |raised: u32| -> [f32; 4] {
        let plane = u32::from(light.level) * 2 + raised;
        let sample = |x, y| field.sample(plane, [column + x, row + y]).map(f32::from);
        let [top, bottom] = [0, 1].map(|y| [0, 1].map(|x| sample(x, y)));
        std::array::from_fn(|channel| {
            let across = |pair: [[f32; 4]; 2]| {
                pair[0][channel] + (pair[1][channel] - pair[0][channel]) * right
            };
            let (top, bottom) = (across(top), across(bottom));
            (top + (bottom - top) * below) / LIGHT_STEPS
        })
    };
    let (ground, raised) = (plane(0), plane(1));
    let lift = at[2].clamp(0.0, 1.0);
    let mut output: [f32; 4] =
        std::array::from_fn(|index| ground[index] + (raised[index] - ground[index]) * lift);
    output[3] = output[3].min(1.0);
    output
}

/// The sixteen unit directions a glow halo samples, at 22.5° steps.
pub const GLOW_DIRECTIONS: [[f32; 2]; 16] = [
    [1.0, 0.0],
    [0.923_879_5, 0.382_683_43],
    [0.707_106_77, 0.707_106_77],
    [0.382_683_43, 0.923_879_5],
    [0.0, 1.0],
    [-0.382_683_43, 0.923_879_5],
    [-0.707_106_77, 0.707_106_77],
    [-0.923_879_5, 0.382_683_43],
    [-1.0, 0.0],
    [-0.923_879_5, -0.382_683_43],
    [-0.707_106_77, -0.707_106_77],
    [-0.382_683_43, -0.923_879_5],
    [0.0, -1.0],
    [0.382_683_43, -0.923_879_5],
    [0.707_106_77, -0.707_106_77],
    [0.923_879_5, -0.382_683_43],
];

/// The halo colour at a texture coordinate: the glow colour with alpha set
/// by the strongest alpha of the frame at the centre and at full and half
/// radius along [`GLOW_DIRECTIONS`]. A zero radius samples only the centre.
/// Samples outside the frame are transparent.
#[must_use]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn glow_rgba8(
    image: &Rgba8Image,
    frame: TextureRect,
    u: f32,
    v: f32,
    glow: &Glow,
    sampling: Sampling,
) -> [u8; 4] {
    let mut alpha = sample_quad_rgba8(image, frame, u, v, sampling)[3];
    // A zero radius would sample the centre 32 more times for the same alpha.
    if glow.radius_uv.iter().any(|radius| *radius > 0.0) {
        for direction in GLOW_DIRECTIONS {
            for scale in [1.0_f32, 0.5] {
                let sample_u = u + direction[0] * glow.radius_uv[0] * scale;
                let sample_v = v + direction[1] * glow.radius_uv[1] * scale;
                alpha = alpha.max(sample_quad_rgba8(image, frame, sample_u, sample_v, sampling)[3]);
            }
        }
    }
    let channel = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
    [
        channel(glow.color[0]),
        channel(glow.color[1]),
        channel(glow.color[2]),
        (f32::from(alpha) * glow.color[3]).round().clamp(0.0, 255.0) as u8,
    ]
}

/// One texel, or transparent outside the image.
fn texel(image: &impl Texels, x: u32, y: u32) -> [u8; 4] {
    if x >= image.width() || y >= image.height() {
        return [0; 4];
    }
    let index = (y as usize * image.width() as usize + x as usize) * 4;
    image
        .pixels()
        .get(index..index + 4)
        .and_then(|pixel| pixel.try_into().ok())
        .unwrap_or([0; 4])
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn mix(left: [u8; 4], right: [u8; 4], amount: f32) -> [u8; 4] {
    std::array::from_fn(|channel| {
        f32::from(left[channel])
            .mul_add(1.0 - amount, f32::from(right[channel]) * amount)
            .round() as u8
    })
}

/// Supplies immutable, content-addressed bytes from a caller-owned cache.
/// Implementations must not perform filesystem, network, or executor-dependent
/// work; consumers acquire and verify external resources before frame
/// submission.
pub trait ResourceProvider: Send + Sync {
    /// Resolves one bounded identity from the ready cache.
    ///
    /// # Errors
    /// Returns a typed missing, unavailable, identity, or size error.
    fn load(&self, request: ResourceRequest) -> Result<ResourceBlob, Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidRequest,
    NotFound,
    DigestMismatch,
    LimitExceeded,
    InvalidFormat,
    Unavailable,
    /// A quad's frame does not lie inside its decoded texture.
    FrameOutOfBounds,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "renderer resource error: {self:?}")
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES, Error, ResourceBlob, ResourceRequest,
        Rgba8Image, add_working_set_bytes,
    };
    use sha2::{Digest, Sha256};
    use tilewright_scene::{
        Digest256, Glow, Layer, Quad, ResourceId, Sampling, SemanticId, TextureRect,
    };

    fn image(width: u32, height: u32, pixels: &[[u8; 4]]) -> Rgba8Image {
        let mut bytes = b"ATX1".to_vec();
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend(pixels.iter().flatten());
        let request = ResourceRequest {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256(Sha256::digest(&bytes).into()),
            maximum_bytes: bytes.len(),
        };
        Rgba8Image::decode(
            &ResourceBlob::for_request(request, bytes).unwrap(),
            64,
            4_096,
        )
        .unwrap()
    }

    /// A 3 × 2 grid of 4 × 4 frames. Each frame has its own colour, a
    /// distinct border, and a transparent texel in its top-left corner.
    fn atlas() -> (Rgba8Image, Vec<Rgba8Image>) {
        let colour = |frame: u32, x: u32, y: u32| -> [u8; 4] {
            let base = u8::try_from(frame * 40).unwrap();
            if x == 0 && y == 0 {
                [0; 4]
            } else if x == 3 || y == 3 {
                [255 - base, base, 17, 200]
            } else {
                [base, 255 - base, u8::try_from(x * 50 + y * 9).unwrap(), 255]
            }
        };
        let mut atlas = Vec::new();
        for y in 0..8 {
            for x in 0..12 {
                atlas.push(colour(y / 4 * 3 + x / 4, x % 4, y % 4));
            }
        }
        let frames = (0..6)
            .map(|frame| {
                let pixels: Vec<[u8; 4]> = (0..16).map(|i| colour(frame, i % 4, i / 4)).collect();
                image(4, 4, &pixels)
            })
            .collect();
        (image(12, 8, &atlas), frames)
    }

    fn atlas_frame(index: u32) -> TextureRect {
        tilewright_scene::SpriteSheet::grid(4, 4, 3, 2)
            .frame(index)
            .unwrap()
    }

    #[test]
    fn atlas_frames_sample_exactly_like_cropped_textures() {
        let (atlas, frames) = atlas();
        let glow = Glow {
            color: [0.9, 0.5, 0.1, 0.8],
            radius_uv: [0.4, 0.3],
        };
        for (index, cropped) in frames.iter().enumerate() {
            let frame = atlas_frame(u32::try_from(index).unwrap());
            let whole = TextureRect::whole(4, 4);
            // Coordinates span past both edges of the frame, so clamping,
            // transparency and halos are all compared.
            for step_v in -8_i16..=40 {
                for step_u in -8_i16..=40 {
                    let (u, v) = (f32::from(step_u) / 32.0, f32::from(step_v) / 32.0);
                    for sampling in [Sampling::Nearest, Sampling::Linear] {
                        assert_eq!(
                            super::sample_quad_rgba8(&atlas, frame, u, v, sampling),
                            super::sample_quad_rgba8(cropped, whole, u, v, sampling),
                            "frame {index} at ({u}, {v}) {sampling:?}"
                        );
                        assert_eq!(
                            super::sample_frame_rgba8(&atlas, frame, u, v, sampling),
                            super::sample_rgba8(cropped, u, v, sampling),
                        );
                        assert_eq!(
                            super::glow_rgba8(&atlas, frame, u, v, &glow, sampling),
                            super::glow_rgba8(cropped, whole, u, v, &glow, sampling),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn linear_sampling_never_blends_neighbouring_frames() {
        let (atlas, _) = atlas();
        let frame = atlas_frame(4);
        // At the frame's right and bottom edges the blend stays on the
        // frame's own border texels.
        let border = super::sample_frame_rgba8(&atlas, frame, 1.0, 0.5, Sampling::Linear);
        assert_eq!(border, super::texel(&atlas, 7, 6));
        let corner = super::sample_frame_rgba8(&atlas, frame, 1.0, 1.0, Sampling::Linear);
        assert_eq!(corner, super::texel(&atlas, 7, 7));
        // The whole-image sample at the same spot blends across frames.
        let u = 8.0 / 12.0;
        let across = super::sample_rgba8(&atlas, u, 6.5 / 8.0, Sampling::Linear);
        assert_ne!(across, border);
    }

    #[test]
    fn frames_must_lie_inside_their_texture() {
        let texture = image(4, 2, &[[1; 4]; 8]);
        let quad = |frame| Quad {
            frame,
            ..rect_quad(0.0, 1.0)
        };
        assert_eq!(
            super::quad_frame(&quad(None), &texture),
            Ok(TextureRect::whole(4, 2))
        );
        let inside = TextureRect {
            x: 3,
            y: 1,
            width: 1,
            height: 1,
        };
        assert_eq!(super::quad_frame(&quad(Some(inside)), &texture), Ok(inside));
        for outside in [
            TextureRect { x: 4, ..inside },
            TextureRect { y: 2, ..inside },
            TextureRect { width: 2, ..inside },
            TextureRect {
                height: 0,
                ..inside
            },
            TextureRect {
                x: u32::MAX,
                ..inside
            },
        ] {
            assert_eq!(
                super::quad_frame(&quad(Some(outside)), &texture),
                Err(Error::FrameOutOfBounds),
                "{outside:?}"
            );
        }
        // Sampling an unchecked frame never reads past the image.
        let wild = TextureRect {
            x: u32::MAX - 1,
            y: 7,
            width: 9,
            height: 9,
        };
        for sampling in [Sampling::Nearest, Sampling::Linear] {
            assert_eq!(
                super::sample_frame_rgba8(&texture, wild, 1.0, 1.0, sampling),
                [0; 4]
            );
            assert_eq!(
                super::sample_frame_rgba8(&texture, TextureRect::whole(0, 0), 0.5, 0.5, sampling),
                [0; 4]
            );
        }
    }

    fn rect_quad(left: f32, right: f32) -> Quad {
        Quad {
            semantic_id: SemanticId(1),
            part: 0,
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: Digest256([1; 32]),
            frame: None,
            positions: [[left, 0.0], [right, 0.0], [right, 1.0], [left, 1.0]],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depth: 0,
            painter_order: 0,
            color: [1.0; 4],
            grayscale: 0.0,
            glow: None,
            shade: [1.0; 4],
            light: None,
            spot: false,
            water: None,
            relief: None,
            reveal: tilewright_scene::Reveal::None,
            line: None,
            pickable: true,
            sampling: Sampling::Nearest,
            layer: Layer::World,
        }
    }

    /// Aligned and skewed quads blend shade across the same two triangles.
    #[test]
    fn shade_blends_linearly_across_each_triangle() {
        let shade = [0.0, 1.0, 0.5, 2.0];
        let rect = Quad {
            positions: [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0]],
            shade,
            ..rect_quad(0.0, 1.0)
        };
        // Swapped UVs keep the shape and take the triangle path.
        let turned = Quad {
            uvs: [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]],
            ..rect
        };
        assert!(rect.aligned_rect().is_some() && turned.aligned_rect().is_none());
        let shades = |quad: &Quad| {
            let mut found = vec![0.0; 64];
            super::for_each_quad_pixel(quad, 8, 8, |_, _, index, _, _, shade| {
                found[index] = shade.shade;
            });
            found
        };
        let (aligned, triangles) = (shades(&rect), shades(&turned));
        for y in 0..8_u8 {
            for x in 0..8_u8 {
                let (a, b) = ((f32::from(x) + 0.5) / 8.0, (f32::from(y) + 0.5) / 8.0);
                let expected = if x >= y {
                    a - 0.5 * b
                } else {
                    2.0 * b - 1.5 * a
                };
                let index = usize::from(y) * 8 + usize::from(x);
                assert!((aligned[index] - expected).abs() < 1.0e-4);
                assert!((triangles[index] - expected).abs() < 1.0e-4);
            }
        }
        let texel = [200.0, 100.0, 50.0, 255.0];
        let quad = rect_quad(0.0, 1.0);
        assert_eq!(
            super::shade_quad_rgba8(texel, &quad, 1.0, 0),
            [200, 100, 50, 255]
        );
        assert_eq!(
            super::shade_quad_rgba8(texel, &quad, 1.5, 0),
            [255, 150, 75, 255]
        );
    }

    #[test]
    fn aligned_quads_cover_their_snapped_geometry() {
        // 0.5 + 1/1024 rounds to the pixel centre 0.5 on the 1/256 grid, so
        // the snapped left edge covers pixel 0 exactly as the GPU does.
        let mut covered = Vec::new();
        super::for_each_quad_pixel(&rect_quad(0.500_976_56, 2.0), 4, 1, |x, _, _, _, _, _| {
            covered.push(x);
        });
        assert_eq!(covered, [0, 1]);
        let bounds = super::quad_pixel_bounds(&rect_quad(0.500_976_56, 2.0), 4, 1);
        assert_eq!((bounds.left, bounds.right), (0, 2));
    }

    #[test]
    fn skewed_quads_keep_top_and_left_edge_pixels_only() {
        // Pixel centres lie exactly on the vertical left (x = 0.5) and right
        // (x = 3.5) edges, and on the horizontal top (y = 0.5) and bottom
        // (y = 4.5) edges. The top-left rule keeps column 0 and row 0 and
        // drops column 3 and row 4, as GPUs do.
        let mut vertical = rect_quad(0.0, 1.0);
        vertical.positions = [[0.5, 0.0], [3.5, 1.0], [3.5, 6.0], [0.5, 5.0]];
        let mut horizontal = rect_quad(0.0, 1.0);
        horizontal.positions = [[4.0, 0.5], [7.0, 0.5], [8.0, 4.5], [5.0, 4.5]];
        let mut rows = [[b'.'; 8]; 6];
        for quad in [vertical, horizontal] {
            assert!(quad.aligned_rect().is_none());
            super::for_each_quad_pixel(&quad, 8, 6, |x, y, _, _, _, _| {
                rows[y as usize][x as usize] = b'#';
            });
        }
        let rows: Vec<&str> = rows
            .iter()
            .map(|row| std::str::from_utf8(row).unwrap())
            .collect();
        assert_eq!(
            rows,
            [
                "##..###.", "###.###.", "###.###.", "###..###", "###.....", "..#.....",
            ]
        );
    }

    #[test]
    fn triangles_scan_only_pixel_centres_inside_their_box() {
        let step = super::SUBPIXEL_STEPS;
        // A box at x ∈ [-1, 0] holds no pixel centre of the target.
        assert_eq!(super::centre_range(-step, 0, 0, 1), None);
        assert_eq!(super::centre_range(-step, 0, 0, 8_192), None);
        // Centres lying exactly on either end are included.
        assert_eq!(
            super::centre_range(step / 2, step * 3 + step / 2, 0, 8),
            Some((0, 3))
        );
        assert_eq!(
            super::centre_range(step / 2 + 1, step * 3, 0, 8),
            Some((1, 2))
        );
        // Ranges clip to the target.
        assert_eq!(
            super::centre_range(-step * 10, step * 100, 0, 4),
            Some((0, 3))
        );
        assert_eq!(super::centre_range(step * 9, step * 10, 0, 4), None);
    }

    #[test]
    fn huge_skewed_quads_rasterise_without_overflow() {
        // Corners billions of pixels apart, as permissive custom limits allow,
        // make 64-bit edge products overflow.
        let mut quad = rect_quad(0.0, 1.0);
        quad.positions = [
            [-4.0e9, -4.0e9],
            [4.0e9, -3.0e9],
            [4.0e9, 4.0e9],
            [-4.0e9, 4.0e9],
        ];
        let mut covered = 0;
        super::for_each_quad_pixel(&quad, 4, 4, |_, _, _, _, _, _| covered += 1);
        assert_eq!(covered, 16);
    }

    #[test]
    fn rejects_empty_and_oversized_blobs() {
        let bytes = vec![1, 2];
        let request = ResourceRequest {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256(Sha256::digest(&bytes).into()),
            maximum_bytes: 1,
        };
        assert_eq!(
            ResourceBlob::for_request(request, bytes),
            Err(Error::LimitExceeded)
        );
    }

    #[test]
    fn decodes_exact_texture_envelope() {
        let bytes = [
            b"ATX1".as_slice(),
            &1_u32.to_le_bytes(),
            &1_u32.to_le_bytes(),
            &[1, 2, 3, 4],
        ]
        .concat();
        let request = ResourceRequest {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256(Sha256::digest(&bytes).into()),
            maximum_bytes: bytes.len(),
        };
        let blob = ResourceBlob::for_request(request, bytes).unwrap();
        assert_eq!(Rgba8Image::envelope_dimensions(&blob, 16, 256), Ok((1, 1)));
        let image = Rgba8Image::decode(&blob, 16, 256).unwrap();
        assert_eq!(image.pixels(), [1, 2, 3, 4]);
        // The header alone enforces the same bounds as decoding.
        assert_eq!(
            Rgba8Image::envelope_dimensions(&blob, 0, 256),
            Err(Error::InvalidFormat)
        );
    }

    #[test]
    fn rejects_digest_valid_but_corrupt_texture() {
        let bytes = b"not-an-atx1-texture".to_vec();
        let request = ResourceRequest {
            id: ResourceId(1),
            revision: 1,
            digest: Digest256(Sha256::digest(&bytes).into()),
            maximum_bytes: bytes.len(),
        };
        let blob = ResourceBlob::for_request(request, bytes).unwrap();
        assert_eq!(
            Rgba8Image::decode(&blob, 16, 256),
            Err(Error::InvalidFormat)
        );
    }

    #[test]
    fn working_set_budget_is_checked_without_allocation() {
        assert_eq!(
            add_working_set_bytes(DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES - 1, 1),
            Ok(DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES)
        );
        assert_eq!(
            add_working_set_bytes(DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES, 1),
            Err(Error::LimitExceeded)
        );
        assert_eq!(
            add_working_set_bytes(u64::MAX, 1),
            Err(Error::LimitExceeded)
        );
    }
}
