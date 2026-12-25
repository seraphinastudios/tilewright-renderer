// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Objects made of flat faces in the world, such as walls, roofs and rock,
//! instead of one upright picture.

use crate::{
    Anchor, AnimationFrame, Error, GROUND_UV_MARGIN, Projection, Projector, SEAM_BLEED_PX, Side,
    Sight, SlopeLight, TextureRef, WorldObject, WorldView, finite,
    light::{Part, TILE_OFFSET},
    span_of,
};
use tilewright_scene::{
    MAXIMUM_SHADE, MAXIMUM_UV_MAGNITUDE, Quad, QuadLight, SceneLimits, TextureRect,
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
    /// It is the top of a wall. The higher it lies in its storey, the less the
    /// walls of its own level shade it from the sky: at the storey's top, not at
    /// all. Shapes mark the tops of their walls.
    pub wall_top: bool,
    /// The lamps' light fades over it from corner to corner of its tile, so that
    /// tops that meet agree there. Only for a `wall_top`; rock marks its tops.
    pub corner_light: bool,
    /// Colour that multiplies the art as it is stored, each channel from 0 to
    /// [`MAXIMUM_SHADE`], on top of the object's own. White leaves it alone.
    pub tint: [f32; 3],
    /// The brightest that `shade` and the slope light together make a corner,
    /// up to [`MAXIMUM_SHADE`], before `tint` counts.
    pub limit: f32,
    /// The side of its object the face belongs to, [`Side::South`] or
    /// [`Side::East`], whatever its normals and wherever it lies: rough, set
    /// back or sticking out. It shows the light at the near edge of its
    /// `light_tile`, and under [`crate::Lighting::facing`] only that in front of
    /// that side, unless it is level: ground that shows below a wall that stands
    /// back is lit as that in front of it, and lies on the same pixels as level
    /// ground art of that size on the object's head tile. `None` tells it from
    /// the geometry, as there. Not together with `wall_top`.
    pub side: Option<Side>,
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

    /// Whether it looks straight up.
    #[allow(clippy::float_cmp)]
    fn level(&self) -> bool {
        self.normals
            .iter()
            .all(|[x, y, up]| *up > 0.0 && *x == 0.0 && *y == 0.0)
    }

    /// Says which of its tile's light it shows, and where along an edge if it
    /// is on a side.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn show(&self, light: &mut QuadLight, facing: bool) {
        if self.wall_top {
            light.level += Part::Tops as u16;
            if self.corner_light {
                light.level += Part::Rough as u16 - Part::Tops as u16;
                // Rock moves points a little way into the tiles around it.
                light.tiles[0] = light.tiles[0].saturating_sub(1);
                light.tiles[1] = light.tiles[1].saturating_sub(1);
                light.tiles[2] = light.tiles[2].saturating_add(1);
                light.tiles[3] = light.tiles[3].saturating_add(1);
            }
            return;
        }
        let facing = facing && !self.level();
        let axis = match self.side {
            None if facing => self.outward(),
            side => side.map(|side| usize::from(side == Side::South)),
        };
        let Some(axis) = axis else {
            return;
        };
        if facing {
            light.level += Part::Faced as u16;
        }
        let first = [0, 1].map(|axis| f32::from(light.tiles[axis]) - TILE_OFFSET as f32);
        for at in &mut light.at {
            *at = match (facing, axis) {
                // Off the edge that `edge_samples` keeps this light at.
                (true, 1) => [at[0], first[1] - 0.5, at[2]],
                (true, _) => [first[0] + at[1] - first[1], first[1] + 1.5, at[2]],
                // On the edge, however far the face is from it.
                (false, 1) => [at[0], first[1], at[2]],
                (false, _) => [first[0], at[1], at[2]],
            };
        }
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
                .tint
                .iter()
                .chain([&self.limit])
                .all(|value| (0.0..=MAXIMUM_SHADE).contains(value))
            // Those of the other sides are not seen, and a top is on no side.
            && match self.side {
                None => true,
                Some(side) => matches!(side, Side::South | Side::East) && !self.wall_top,
            }
            && (self.wall_top || !self.corner_light)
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
    /// Emits an object's faces in the order it lists them. As
    /// [`Self::emit`] otherwise.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(crate) fn emit_object_faces(
        &self,
        view: &WorldView,
        object: &WorldObject,
        painter_order: u32,
        repeat: bool,
        sight: Sight,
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
            let base = self.base_quad(object, face.frame(), painter_order, repeat, sight);
            let points = face.corners.map(|corner| corner.map(f64::from));
            // Ground that shows below a wall lies on the pixels its tile's own
            // ground art does.
            let shift = if whole && face.side.is_some() && face.level() {
                let edge = self.ground_edge(object.tile, face.frame().size());
                let rise = ground * f64::from(self.stretch.pixels_per_unit) + points[0][2];
                std::array::from_fn(|axis| {
                    self.ground_shift(axis, edge[axis], rise) - FACE_TIE_OFFSET_PX[axis]
                })
            } else {
                shift
            };
            let corners = points.map(|[x, y, z]| {
                let [across, down] = self.world(head[0] + x, head[1] + y, ground);
                let [across, down] = self.screen([across, down - z]);
                [across + shift[0] + offset[0], down + shift[1] + offset[1]]
            });
            // From their own geometry, so that it does not depend on the place.
            let local = points.map(|[x, y, z]| {
                let [across, down] = self.world(x, y, 0.0);
                [across * self.zoom, (down - z) * self.zoom]
            });
            let shades = face
                .normals
                .map(|normal| view.slope_light.face_shade(normal));
            let [east, south] = face.light_tile.map(i64::from);
            let mut light = self.light_at(
                [object.tile[0] + east, object.tile[1] + south],
                [1, 1],
                object.level,
                object.emissive,
                points.map(|[x, y, z]| {
                    [
                        x + moved[0] - east as f64,
                        y + moved[1] - south as f64,
                        z + lift,
                    ]
                }),
            );
            if let Some(light) = &mut light {
                face.show(light, self.lighting.is_some_and(|lighting| lighting.facing));
            }
            // A quad's colour only darkens, so its shade takes what brightens.
            let brightest = face.tint.into_iter().fold(1.0, f32::max);
            let quad = Quad {
                part: base.part + part,
                uvs: face.uvs.map(|uv| uv.map(inside)),
                color: [
                    base.color[0] * (face.tint[0] / brightest),
                    base.color[1] * (face.tint[1] / brightest),
                    base.color[2] * (face.tint[2] / brightest),
                    base.color[3] * face.alpha,
                ],
                shade: std::array::from_fn(|corner| {
                    let shade = (f64::from(face.shade[corner]) * shades[corner])
                        .max(0.0)
                        .min(f64::from(face.limit));
                    (shade * f64::from(brightest)).min(f64::from(MAXIMUM_SHADE)) as f32
                }),
                light,
                ..base
            };
            samples = samples.saturating_add(self.push(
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
