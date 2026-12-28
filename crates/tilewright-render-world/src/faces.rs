// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Objects made of flat faces in the world, such as walls, roofs and rock,
//! instead of one upright picture.

use crate::{
    Anchor, AnimationFrame, Cutter, Error, GROUND_UV_MARGIN, Projection, Projector, SEAM_BLEED_PX,
    Sight, SlopeLight, TextureRef, WorldObject, WorldView, finite,
    light::{Part, TILE_OFFSET, within_storey},
    span_of,
};
use tilewright_scene::{
    CoverWay, MAXIMUM_SHADE, MAXIMUM_UV_MAGNITUDE, Quad, QuadCover, QuadLight, SceneLimits,
    TextureRect,
};

/// Most faces one object may have.
pub const MAXIMUM_OBJECT_FACES: usize = 1_024;

/// How far a face's corners may lie from its object's head tile, in tiles.
const MAXIMUM_REACH: f32 = 64.0;

/// How far a face's corners may lie above or below its object, in art pixels.
pub(crate) const MAXIMUM_FACE_HEIGHT: f32 = 8_192.0;

/// How far the tile whose light a face shows may lie from its object's head
/// tile, so that one face cannot stretch a view's light over far tiles.
pub const MAXIMUM_LIGHT_TILE_DISTANCE: i8 = 8;

/// How far all faces move left and up, in pixels.
///
/// At common sizes, such as art drawn at half its width, pixel centres land
/// exactly on texel boundaries and on the edges where faces meet. There the
/// margin of [`inside`] would pick another texel in one half of a face than in
/// the other, and backends would round differently. This takes them off. It is
/// uneven so that it slides along no common edge: not one at 45°, nor one of a
/// 2:1 tile. Renderers round corners to 1/256 px, so these are whole steps of
/// that. Within upright faces over 256 px tall (128 px on the south side of a
/// 2:1 tile) or 768 px wide on screen, the margin outgrows them near the edges.
const FACE_TIE_OFFSET_PX: [f64; 2] = [3.0 / 256.0, 1.0 / 256.0];

/// How much further up they move with [`WorldView::smooth_edges`], in pixels.
const SMOOTH_RISE_PX: f64 = 0.25;

/// Something can lie on a face that rises less than about 73°: that looks up by
/// more than this share of how far it looks aside.
const UPRIGHT: f64 = 0.3;

/// It lies there as on ground if the face looks aside by less than this share of
/// how far it looks up, and in lines down the slope otherwise.
const LEVEL: f64 = 0.05;

/// One flat face of an object, drawn from either side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectFace {
    pub texture: TextureRef,
    /// The part of the texture to use; `None` uses all of it.
    pub rect: Option<TextureRect>,
    /// Corners in order around the face: x and y in tiles from the first corner
    /// of the object's head tile, each at most 64, and art pixels above its
    /// base, at most 8,192. A triangle repeats a corner.
    pub corners: [[f32; 3]; 4],
    /// Texture coordinates of the corners, 0–1 across the art. Outside that
    /// the face is transparent; art does not repeat.
    pub uvs: [[f32; 2]; 4],
    /// The way the surface looks at each corner, along tile x, tile y and up,
    /// which the view's [`SlopeLight`] shades it by. Faces that share a corner
    /// and its normal look round. All zeros leaves it unshaded.
    pub normals: [[f32; 3]; 4],
    /// Brightness at each corner, on top of that, from 0 to
    /// [`MAXIMUM_SHADE`], which also bounds the two together.
    pub shade: [f32; 4],
    /// Opacity, times the object's own.
    pub alpha: f32,
    /// The tile whose light the face shows in a lit view, from the head tile,
    /// at most [`MAXIMUM_LIGHT_TILE_DISTANCE`] away along each axis. A wall on
    /// the line between two tiles shows the light of the one it faces.
    ///
    /// That light carries the tile's fog, which fades at its edges towards
    /// tiles less known, as it does on the ground there. The object as a whole
    /// is still hidden while its own front tile is unseen.
    pub light_tile: [i8; 2],
    /// It is the top of a wall, on this side of the tile whose light it shows. The
    /// higher it lies in its storey, the less the walls of its own level shade it
    /// from the sky: at the storey's top, not at all. Shapes mark the tops of
    /// their walls.
    pub wall_top: Option<WallTop>,
}

/// The two front sides of a tile, on which walls stand.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WallTop {
    /// Between the tile and the one at y + 1. A post at the tile's corner counts
    /// as this too.
    South,
    /// Between the tile and the one at x + 1.
    East,
}

impl ObjectFace {
    const fn frame(&self) -> AnimationFrame {
        AnimationFrame {
            texture: self.texture,
            rect: self.rect,
            millis: 0,
            pivot: None,
        }
    }

    /// The axis along which the face is upright right behind the tile whose
    /// light it shows, and beside no other: 0 if it faces higher x and 1 if it faces higher y.
    fn outward(&self) -> Option<usize> {
        (0..2).find(|axis| {
            let near = 1.0e-4;
            let tile = self.light_tile.map(f32::from);
            let across = self.corners.map(|corner| corner[1 - axis] - tile[1 - axis]);
            self.normals.iter().all(|normal| {
                normal[*axis] > normal[1 - axis].abs() && normal[*axis] > normal[2].abs()
            }) && self
                .corners
                .iter()
                .all(|corner| corner[*axis] <= tile[*axis] + near)
                && across.iter().any(|across| *across > near)
                && across.iter().any(|across| *across < 1.0 - near)
        })
    }

    fn valid(&self, limits: SceneLimits) -> bool {
        self.texture.valid(limits)
            && self.frame().rect_fits()
            && self.corners.iter().all(|[x, y, z]| {
                x.abs() <= MAXIMUM_REACH
                    && y.abs() <= MAXIMUM_REACH
                    && z.abs() <= MAXIMUM_FACE_HEIGHT
            })
            && self
                .uvs
                .iter()
                .flatten()
                .all(|value| value.abs() <= MAXIMUM_UV_MAGNITUDE)
            && self.normals.iter().all(|normal| finite(normal))
            && self
                .shade
                .iter()
                .all(|shade| (0.0..=MAXIMUM_SHADE).contains(shade))
            && (0.0..=1.0).contains(&self.alpha)
            && self
                .light_tile
                .iter()
                .all(|away| away.unsigned_abs() <= MAXIMUM_LIGHT_TILE_DISTANCE.unsigned_abs())
    }
}

/// Whether an object's faces are valid, and nothing is asked of the object
/// that faces do not do.
#[allow(clippy::float_cmp)]
pub(crate) fn faces_ok(object: &WorldObject, limits: SceneLimits) -> bool {
    object.faces.is_empty()
        || (object.faces.len() <= MAXIMUM_OBJECT_FACES
            && object.anchor == Anchor::Standing
            && object.animation.frames.len() == 1
            && !object.animation.has_pivots()
            && object.scale == [1.0, 1.0]
            && object.rotation_degrees == 0.0
            && object.glow.is_none()
            && object.contact.is_none()
            && object.show_through == 0.0
            && object.hidden_line.is_none()
            && !object.double_draw
            && object.faces.iter().all(|face| face.valid(limits)))
}

impl SlopeLight {
    /// The brightness of a face, from its normal; 1 for a level one. Unlike
    /// terrain, which turns black where it faces away, it falls evenly to 0
    /// right opposite the light, so that upright faces keep their texture.
    fn face_shade(&self, normal: [f32; 3]) -> f64 {
        let length = |way: [f64; 3]| way.iter().map(|value| value * value).sum::<f64>().sqrt();
        let (normal, toward) = (normal.map(f64::from), self.toward.map(f64::from));
        let size = length(normal);
        if self.strength <= 0.0 || size == 0.0 {
            return 1.0;
        }
        let way = length(toward);
        let facing: f64 = normal.iter().zip(toward).map(|(a, b)| a * b).sum::<f64>() / (size * way);
        let light = (1.0 + facing) / (1.0 + toward[2] / way);
        1.0 + f64::from(self.strength) * (light - 1.0)
    }
}

impl Projector {
    /// How far up a corner moves for smooth edges. Level edges of top-down
    /// views lie between pixels as they are, and below zoom 1 the foot of a
    /// side is too thin to give any of it up: a corner below height 0 and right
    /// below another. Tops and slopes there move like those they meet.
    #[allow(clippy::float_cmp)]
    fn smooth_rise(&self, points: &[[f64; 3]; 4], [x, y, z]: [f64; 3]) -> f64 {
        let isometric = matches!(self.projection, Projection::Isometric { .. });
        let above = |point: &[f64; 3]| point[..2] == [x, y] && point[2] > z;
        let foot = z < 0.0 && points.iter().any(above);
        if !self.smooth_edges || !isometric || (foot && self.zoom < 1.0) {
            0.0
        } else {
            SMOOTH_RISE_PX
        }
    }

    /// What can lie on a face, from the way its corners lie: its normals may only
    /// be there for its shade.
    #[allow(clippy::cast_possible_truncation)] // Held to its range.
    fn face_cover(&self, object: &WorldObject, face: &ObjectFace) -> QuadCover {
        let points = face.corners.map(|corner| corner.map(f64::from));
        let (side, isometric) = match self.projection {
            Projection::Isometric { tile_width, .. } => {
                let side = f64::from(tile_width) * std::f64::consts::FRAC_1_SQRT_2;
                (side, true)
            }
            Projection::TopDown { tile_size } => (f64::from(tile_size), false),
        };
        // Across its middle, which is right for a triangle too.
        let way = |from: usize, to: usize| {
            let [x, y, z] = [0, 1, 2].map(|axis| points[to][axis] - points[from][axis]);
            [x, y, z / side]
        };
        let ([ax, ay, az], [bx, by, bz]) = (way(0, 2), way(1, 3));
        let [east, south] = [ay * bz - az * by, az * bx - ax * bz].map(f64::abs);
        let up = (ax * by - ay * bx).abs();
        let down = face.normals.iter().any(|normal| normal[2] < 0.0);
        if down || up <= UPRIGHT * east.hypot(south) {
            return QuadCover::NONE;
        }
        let way = if !isometric {
            CoverWay::Round
        } else if east.max(south) < LEVEL * up {
            CoverWay::Flat
        } else if east > south {
            CoverWay::Rising
        } else {
            CoverWay::Falling
        };
        // A sill takes the light in front of its wall, but lies on its own tile.
        // Eaves past the object's tiles lie as the roof does whose light they show.
        let tile = [0, 1].map(|axis| {
            let middle = points.iter().map(|point| point[axis]).sum::<f64>() / 4.0;
            middle.floor()
        });
        let own = [0, 1].map(|axis| (0.0..f64::from(object.footprint[axis])).contains(&tile[axis]));
        let back = [0, 1]
            .map(|axis| own == [true; 2] && f64::from(face.light_tile[axis]) - tile[axis] >= 1.0);
        self.cover(object, face.wall_top, way, back)
    }

    /// Emits an object's faces in the order it lists them. As
    /// [`Self::emit`] otherwise.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::too_many_arguments,
        clippy::too_many_lines
    )]
    pub(crate) fn emit_object_faces(
        &self,
        view: &WorldView,
        object: &WorldObject,
        painter_order: u32,
        repeat: bool,
        sight: Sight,
        mut cutter: Option<&mut Cutter<'_>>,
        mut quads: Option<&mut Vec<Quad>>,
    ) -> Result<u64, Error> {
        let mut samples = 0_u64;
        let ground = Self::tile_height(view, object) + f64::from(object.z);
        // All faces move onto the pixel grid together, as ground does, so that
        // those of neighbouring objects meet.
        let whole = self.zoom.fract() == 0.0;
        let shift: [f64; 2] = std::array::from_fn(|axis| {
            let snapped = if whole {
                self.ground_shift(axis, 0.0, 0.0)
            } else {
                0.0
            };
            snapped - FACE_TIE_OFFSET_PX[axis]
        });
        let offset = object.offset_px.map(|value| f64::from(value) * self.zoom);
        let head = object.tile.map(|value| value as f64);
        // Light follows the object's offset and rise, as it does for sprites.
        let [aside, down] = object.offset_px.map(f64::from);
        let moved = match self.projection {
            Projection::Isometric { tile_width, .. } => {
                let aside = aside / f64::from(tile_width);
                [aside, -aside]
            }
            Projection::TopDown { tile_size } => [aside / f64::from(tile_size), 0.0],
        };
        let lift = f64::from(object.z) * f64::from(self.stretch.pixels_per_unit) - down;
        for (part, face) in (0_u16..).zip(&object.faces) {
            let cover = self.face_cover(object, face);
            // As on ground, what lies needs light, which then has the fog.
            let covered = cover.kind().is_some();
            let sight = if covered { sight.clear() } else { sight };
            let base = self.base_quad(object, face.frame(), painter_order, repeat, sight);
            let points = face.corners.map(|corner| corner.map(f64::from));
            let corners = points.map(|[x, y, z]| {
                let [across, down] = self.world(head[0] + x, head[1] + y, ground);
                let [across, down] = self.screen([across, down - z]);
                [
                    across + shift[0] + offset[0],
                    down + shift[1] + offset[1] - self.smooth_rise(&points, [x, y, z]),
                ]
            });
            // From their own geometry, so that it does not depend on the place.
            let local = points.map(|[x, y, z]| {
                let [across, down] = self.world(x, y, 0.0);
                let rise = self.smooth_rise(&points, [x, y, z]);
                [across * self.zoom, (down - z) * self.zoom - rise]
            });
            let shades = face
                .normals
                .map(|normal| view.slope_light.face_shade(normal));
            let [east, south] = face.light_tile.map(i64::from);
            let takes_light = covered || self.lighting.is_some() && !object.emissive;
            let mut light = takes_light.then(|| QuadLight {
                cover,
                ..self.light_of(
                    [object.tile[0] + east, object.tile[1] + south],
                    [1, 1],
                    object.level,
                    points.map(|[x, y, z]| {
                        [
                            x + moved[0] - east as f64,
                            y + moved[1] - south as f64,
                            z + lift,
                        ]
                    }),
                )
            });
            if face.wall_top.is_some() {
                // Without lighting there is no other light on tops.
                if let Some(light) = &mut light
                    && self.lighting.is_some()
                    && within_storey(light, &self.tall)
                {
                    light.level += Part::Tops as u16;
                }
            } else if let Some(light) = &mut light
                // What lies there needs the place on the tile.
                && !covered
                && self.lighting.is_some_and(|lighting| lighting.facing)
                && let Some(axis) = face.outward()
            {
                light.level += Part::Faced as u16;
                let first = [0, 1].map(|axis| f32::from(light.tiles[axis]) - TILE_OFFSET as f32);
                for at in &mut light.at {
                    // Off the edge that `edge_samples` keeps this light at.
                    *at = if axis == 1 {
                        [at[0], first[1] - 0.5, at[2]]
                    } else {
                        [first[0] + at[1] - first[1], first[1] + 1.5, at[2]]
                    };
                }
            }
            let quad = Quad {
                part: base.part + part,
                uvs: face.uvs.map(|uv| uv.map(inside)),
                color: [
                    base.color[0],
                    base.color[1],
                    base.color[2],
                    base.color[3] * face.alpha,
                ],
                shade: std::array::from_fn(|corner| {
                    (f64::from(face.shade[corner]) * shades[corner])
                        .max(0.0)
                        .min(f64::from(MAXIMUM_SHADE)) as f32
                }),
                light,
                ..base
            };
            samples = samples.saturating_add(self.push_part(
                cutter.as_deref_mut(),
                quads.as_deref_mut(),
                quad,
                corners,
                span_of(&local),
                true,
            )?);
        }
        Ok(samples)
    }
}

/// Moves a texture coordinate on or right beside the art's edge just inside
/// it, as [`GROUND_UV_MARGIN`] does for ground: a pixel centre on the line
/// where two faces meet must not fall outside both. One beyond the edge stays.
#[allow(clippy::cast_possible_truncation, clippy::manual_clamp)]
fn inside(value: f32) -> f32 {
    const MARGIN: f32 = GROUND_UV_MARGIN as f32;
    if (0.0..=1.0).contains(&value) {
        value.max(MARGIN).min(1.0 - MARGIN)
    } else {
        value
    }
}

/// For [`Projector::ground_first`]: how far an object's faces reach to either
/// side of the column of its front tile, `half` a tile width a column, and
/// how far their lowest corner lies above its base, both in art pixels. A
/// foot that only covers the seam at the edge of the ground stands on it.
/// `None` without faces.
pub(crate) fn faces_reach(object: &WorldObject, half: f64) -> Option<(f64, f64)> {
    let middle = f64::from(object.footprint[0]) - f64::from(object.footprint[1]);
    object
        .faces
        .iter()
        .flat_map(|face| face.corners)
        .map(|corner| {
            let [x, y, z] = corner.map(f64::from);
            let low = if z >= -SEAM_BLEED_PX { z.max(0.0) } else { z };
            ((x - y - middle).abs() * half, low)
        })
        .reduce(|(reach, low), (across, z)| (reach.max(across), low.min(z)))
}
