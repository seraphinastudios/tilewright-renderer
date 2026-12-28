// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ground that shows its own part of one large picture, which lies over many
//! tiles.

use crate::{
    AnimationFrame, Error, FACE_PARTS, MESH_STEPS, Projection, Projector, Sight, TextureRef,
    WorldObject, WorldView, span_of, uneven,
};
use std::{cmp::Ordering, fmt};
use tilewright_scene::{MAXIMUM_SHADE, Quad, QuadCover, SceneLimits, TextureRect};

/// A picture of ground that lies over many tiles, such as grass or paving, and
/// repeats in both directions. [`WorldObject::picture`] names it, and each tile
/// shows its own part by its place in the world, so that the pattern runs on
/// without a border between tiles.
///
/// It is drawn as it is seen on screen. In isometric views its top left texel
/// is the back corner of tile (0, 0), which is a diamond of [`Self::tile`]
/// texels: tile (x, y) has its back corner half that width times x − y to the
/// right, and half that height times x + y down. In top-down views tile (0, 0)
/// is the rectangle of that size in the top left corner.
///
/// It may have any detail: with tiles of 48 × 24 art pixels, one of 768 × 384
/// texels whose tiles take 96 × 48 lies over 8 × 8 tiles in double detail, and
/// one of 384 × 192 with tiles of 48 × 24 over as many in single detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundPicture {
    pub texture: TextureRef,
    /// The part of the texture to use; `None` uses all of it.
    pub rect: Option<TextureRect>,
    /// How wide and high one tile is in it, in texels. Its own width and height
    /// must be whole numbers of them.
    pub tile: [u32; 2],
    /// Multiplies its colours, each from 0 to 2. What goes beyond white is cut
    /// off after all light and shade, so that shaded ground keeps it.
    pub tint: [f32; 3],
    /// Turns it left to right, for lines that run the other way. The back corner
    /// of tile (0, 0) is then its top right one.
    pub mirrored: bool,
}

impl GroundPicture {
    /// All of a texture as it is, in which a tile takes this many texels.
    #[must_use]
    pub const fn new(texture: TextureRef, tile: [u32; 2]) -> Self {
        Self {
            texture,
            rect: None,
            tile,
            tint: [1.0; 3],
            mirrored: false,
        }
    }

    const fn frame(&self) -> AnimationFrame {
        AnimationFrame {
            texture: self.texture,
            rect: self.rect,
            millis: 0,
            pivot: None,
        }
    }

    /// Over how many tiles it lies before it repeats, across and down.
    fn tiles(&self) -> [i64; 2] {
        let (width, height) = self.frame().size();
        [width / self.tile[0].max(1), height / self.tile[1].max(1)].map(|tiles| tiles.max(1).into())
    }

    /// Checks the picture on its own, as [`compile`](crate::compile) does.
    ///
    /// # Errors
    /// Returns the first problem found: in its texture, its size or its tint.
    pub fn validate(&self, limits: SceneLimits) -> Result<(), GroundPictureError> {
        if !self.texture.valid(limits) || !self.frame().rect_fits() {
            return Err(GroundPictureError::Texture);
        }
        let (width, height) = self.frame().size();
        let size = [width, height];
        if (0..2).any(|axis| self.tile[axis] == 0 || !size[axis].is_multiple_of(self.tile[axis])) {
            let tile = self.tile;
            return Err(GroundPictureError::Size { size, tile });
        }
        if !self.tint.iter().all(|tint| (0.0..=2.0).contains(tint)) {
            return Err(GroundPictureError::Tint);
        }
        Ok(())
    }
}

/// What is wrong with a [`GroundPicture`] of a view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum GroundPictureError {
    /// Its texture has a zero ID, revision or digest, or a side outside 1 to
    /// the scene's dimension limit, or its rectangle is empty or does not lie
    /// inside the texture.
    Texture,
    /// Its width or height is no whole number of tiles.
    Size { size: [u32; 2], tile: [u32; 2] },
    /// A factor of its tint is not from 0 to 2.
    Tint,
    /// An object shows it, but the view does not have it.
    Missing,
}

impl fmt::Display for GroundPictureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Texture => write!(
                formatter,
                "invalid texture identity or size, or a rect that is empty or outside it"
            ),
            Self::Size {
                size: [width, height],
                tile: [across, down],
            } => write!(
                formatter,
                "{width} × {height} texels are no whole number of tiles of {across} × {down}"
            ),
            Self::Tint => write!(formatter, "its tint is not three numbers from 0 to 2"),
            Self::Missing => write!(formatter, "an object shows it, but the world has none"),
        }
    }
}

impl std::error::Error for GroundPictureError {}

/// Whether a view has every picture its objects name, and all of them are
/// valid, shown or not.
pub(crate) fn pictures_ok(
    view: &WorldView,
    objects: &[&WorldObject],
    limits: SceneLimits,
) -> Result<(), Error> {
    for (number, picture) in &view.ground_pictures {
        let refused = |error| Error::GroundPicture(*number, error);
        picture.validate(limits).map_err(refused)?;
    }
    let mut named = objects.iter().filter_map(|object| object.picture);
    match named.find(|number| !view.ground_pictures.contains_key(number)) {
        Some(number) => Err(Error::GroundPicture(number, GroundPictureError::Missing)),
        None => Ok(()),
    }
}

/// How far pictures lie up and to the left of where they belong, in pixels of
/// the screen, together with their tiles.
///
/// With two texels to a pixel, the centre of every pixel lies on the border of
/// two texels, and rounding would pick one of them anew in every tile. This way
/// it is the later one everywhere. The edges of tiles stay on the same side of
/// every pixel's centre and of every sample that smooth edges take.
const TIE_OFFSET_PX: f64 = 1.0 / 16.0;

/// How far a picture lies up and to the left within a diamond, in half tiles:
/// a few thousandths of a texel. On bent ground the border of two texels can
/// still run right through the centres of a row of pixels, and backends would
/// round to one or the other. This way all take the later one.
const TIE_OFFSET_TILES: f64 = 1.0 / 16_384.0;

/// Parts of a pixel on which the corners of a tile lie. Renderers draw on
/// 1/256 px, so the quarters of an edge lie on it to the last bit: a tile that
/// is one quad and a bent one of several meet along all of it.
const CORNER_STEPS: f64 = 64.0;

/// Parts of a pixel below which the same corner may differ from one draw to the
/// next, as one is worked out from the camera and another from the object.
const FINE_STEPS: f64 = 65_536.0;

/// Most quads one footprint takes from above, one for each time the picture
/// repeats under it. Those of its second draw are numbered from 0x8000 on.
const MOST_PARTS: usize = 0x7000;

/// Where the edge of a picture runs through a tile. It can only be one of the
/// two lines from corner to corner, as a picture is whole tiles wide and high,
/// and never both, as it is an even number of half tiles in both directions.
#[derive(Clone, Copy)]
enum Edge {
    /// Between the back and the front corner.
    Upright,
    /// Between the left and the right corner.
    Level,
}

/// Where a tile lies in a picture, in half tiles.
#[derive(Clone, Copy)]
struct Place {
    /// How wide and high the picture is.
    size: [f64; 2],
    /// The back corner of the tile. The two differ if the picture's edge runs
    /// through it: that of its left or back half, and that of the other.
    back: [[f64; 2]; 2],
    edge: Option<Edge>,
}

impl Place {
    #[allow(clippy::cast_precision_loss)]
    fn new(picture: &GroundPicture, [x, y]: [i64; 2]) -> Self {
        let size = picture.tiles().map(|tiles| 2 * tiles);
        let at = [(x - y).rem_euclid(size[0]), (x + y).rem_euclid(size[1])];
        let [across, down] = at.map(|at| at as f64);
        let [width, height] = size.map(|size| size as f64);
        let (back, edge) = if at[0] == 0 {
            ([[width, down], [0.0, down]], Some(Edge::Upright))
        } else if at[1] == size[1] - 1 {
            ([[across, down], [across, -1.0]], Some(Edge::Level))
        } else {
            ([[across, down]; 2], None)
        };
        Self {
            size: [width, height],
            back,
            edge,
        }
    }

    /// The pieces of one cell of a tile of `steps` × `steps` cells: the corners
    /// of each, and in which half of the tile it lies.
    fn pieces(
        &self,
        [column, row]: [u16; 2],
        steps: u16,
    ) -> impl Iterator<Item = ([usize; 4], usize)> {
        const WHOLE: [usize; 4] = [0, 1, 2, 3];
        let (side, halves) = match self.edge {
            None => (Ordering::Less, [WHOLE; 2]),
            // Two triangles that share the line from corner to corner.
            Some(Edge::Upright) => (column.cmp(&row), [[0, 2, 3, 3], [0, 1, 2, 2]]),
            Some(Edge::Level) => (
                (column + row).cmp(&(steps - 1)),
                [[3, 0, 1, 1], [1, 2, 3, 3]],
            ),
        };
        let pieces = match side {
            Ordering::Less => [Some((WHOLE, 0)), None],
            Ordering::Equal => [Some((halves[0], 0)), Some((halves[1], 1))],
            Ordering::Greater => [Some((WHOLE, 1)), None],
        };
        pieces.into_iter().flatten()
    }

    /// The texture coordinates of a point of the tile, seen from one half.
    #[allow(clippy::cast_possible_truncation, clippy::manual_clamp)]
    fn uv(&self, half: usize, [east, south]: [f64; 2], mirrored: bool) -> [f32; 2] {
        let [across, down] = self.back[half];
        let across = (across + east - south) / self.size[0];
        let down = (down + east + south) / self.size[1];
        let at = [if mirrored { 1.0 - across } else { across }, down];
        [0, 1].map(|axis| {
            let tie = TIE_OFFSET_TILES / self.size[axis];
            // As far within the picture's edges too, as rounding may carry a
            // point on one outside, where nothing shows. Over very many tiles
            // that is less than an `f32` can tell from 1.
            let margin = tie.max(f32::EPSILON.into());
            // Not `clamp`: see `Projector::raster_estimate`.
            (at[axis] + tie).max(margin).min(1.0 - margin) as f32
        })
    }
}

/// The value at a point of a tile, from those of its corners.
fn between<const N: usize>(corners: [[f64; N]; 4], [east, south]: [f64; 2]) -> [f64; N] {
    let weights = [
        (1.0 - east) * (1.0 - south),
        east * (1.0 - south),
        east * south,
        (1.0 - east) * south,
    ];
    std::array::from_fn(|axis| {
        let parts = weights.iter().zip(corners);
        parts.map(|(weight, corner)| weight * corner[axis]).sum()
    })
}

/// The tiles from `first` on, `count` of them, in runs that each lie within one
/// repeat of a picture of this many `tiles`: where each starts and ends.
fn runs(first: i64, count: u16, tiles: i64) -> impl Iterator<Item = [i64; 2]> + Clone {
    let end = first + i64::from(count);
    (first.div_euclid(tiles)..=(end - 1).div_euclid(tiles))
        .map(move |repeat| [first.max(repeat * tiles), end.min((repeat + 1) * tiles)])
}

impl WorldObject {
    /// The picture its ground shows a part of.
    pub(crate) fn picture_in<'view>(&self, view: &'view WorldView) -> Option<&'view GroundPicture> {
        view.ground_pictures.get(&self.picture?)
    }
}

impl Projector {
    /// How many rows and columns of quads a tile of a picture takes: one if it
    /// is even and evenly shaded, whichever way it slopes.
    fn picture_steps(&self, heights: &[f64; 4], shades: Option<&[f32; 4]>) -> u16 {
        let [back, right, front, left] = heights;
        let twist = ((back + front) - (right + left)).abs();
        let bent = twist * f64::from(self.stretch.pixels_per_unit) > 1.0 / 256.0;
        if bent || shades.is_some_and(uneven) {
            MESH_STEPS
        } else {
            1
        }
    }

    /// How many quads the ground of an object that shows this picture takes.
    pub(crate) fn picture_quads(
        &self,
        view: &WorldView,
        object: &WorldObject,
        picture: &GroundPicture,
    ) -> usize {
        match self.projection {
            Projection::Isometric { .. } => {
                let heights = self.ground_corners(view, object);
                let shades = self.corner_shades(view, object);
                let steps = usize::from(self.picture_steps(&heights, shades.as_ref()));
                let edge = Place::new(picture, object.tile).edge;
                steps * steps + if edge.is_some() { steps } else { 0 }
            }
            Projection::TopDown { .. } => {
                let [across, down] = [0, 1].map(|axis| {
                    let tiles = picture.tiles()[axis];
                    runs(object.tile[axis], object.footprint[axis], tiles).count()
                });
                across * down
            }
        }
    }

    /// Where a corner of a tile lies on screen. Every tile around it works it
    /// out from the same numbers, so they meet to the last bit.
    fn picture_corner(&self, [x, y]: [f64; 2], height: f64) -> [f64; 2] {
        let [across, down] = self.screen(self.world(x, y, height));
        [self.picture_edge(0, across), self.picture_edge(1, down)]
    }

    /// As [`Self::picture_corner`], for one axis of a point of the screen.
    pub(crate) fn picture_edge(&self, axis: usize, at: f64) -> f64 {
        // All ground of a view moves by the same.
        let shift = if self.zoom.fract() == 0.0 {
            self.ground_shift(axis, 0.0, 0.0)
        } else {
            0.0
        };
        // Halves are worked out from one side only, however little rounding did
        // to them on the way.
        let fine = ((at + shift - TIE_OFFSET_PX) * FINE_STEPS).round();
        (fine * (CORNER_STEPS / FINE_STEPS) + 0.5).floor() / CORNER_STEPS
    }

    /// As [`Self::emit`], for ground that shows its part of a picture.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn emit_picture(
        &self,
        view: &WorldView,
        object: &WorldObject,
        picture: &GroundPicture,
        painter_order: u32,
        repeat: bool,
        sight: Sight,
        quads: Option<&mut Vec<Quad>>,
    ) -> Result<u64, Error> {
        let cover = self.ground_cover(object);
        // As on other ground, what lies needs light, which then has the fog.
        let covered = cover.kind().is_some();
        let sight = if covered { sight.clear() } else { sight };
        let mut base = self.base_quad(object, picture.frame(), painter_order, repeat, sight);
        if object.cliff.is_some() {
            base.part += FACE_PARTS;
        }
        // The colour of a quad is at most 1, and its shade takes the rest. Where
        // something can lie it is up to 2, as that takes the shade but no tint.
        let bright = if covered {
            1.0
        } else {
            picture.tint.into_iter().fold(1.0, f32::max)
        };
        for (color, tint) in base.color.iter_mut().zip(picture.tint) {
            *color *= tint / bright;
        }
        let paint = Paint {
            base,
            cover,
            bright,
        };
        match self.projection {
            Projection::Isometric { .. } => {
                self.picture_diamond(view, object, picture, &paint, quads)
            }
            Projection::TopDown { .. } => {
                self.picture_rectangles(view, object, picture, &paint, quads)
            }
        }
    }

    /// The light, the water and what can lie on a quad of ground whose corners lie
    /// at these points of its tiles.
    fn laid(&self, object: &WorldObject, at: [[f64; 2]; 4], paint: &Paint) -> Quad {
        Quad {
            light: self.ground_light(object, paint.cover, at),
            water: object.water.map(|water| self.water(object, water, at)),
            ..paint.base
        }
    }

    fn picture_diamond(
        &self,
        view: &WorldView,
        object: &WorldObject,
        picture: &GroundPicture,
        paint: &Paint,
        mut quads: Option<&mut Vec<Quad>>,
    ) -> Result<u64, Error> {
        const CORNERS: [[f64; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let heights = self.ground_corners(view, object);
        let shades = self.corner_shades(view, object);
        let steps = self.picture_steps(&heights, shades.as_ref());
        let place = Place::new(picture, object.tile);
        #[allow(clippy::cast_precision_loss)]
        let tile = object.tile.map(|at| at as f64);
        let corners = std::array::from_fn(|corner| {
            let [east, south] = CORNERS[corner];
            self.picture_corner([tile[0] + east, tile[1] + south], heights[corner])
        });
        // The same from the tile's own geometry, so that spans do not depend on
        // where it lies.
        let own = std::array::from_fn(|corner| {
            let [east, south] = CORNERS[corner];
            self.world(east, south, heights[corner] - heights[0])
                .map(|value| value * self.zoom)
        });
        let shades = shades.map(|shades| shades.map(|shade| [f64::from(shade)]));
        let shade = |at| paint.lit(shades.map_or(1.0, |shades| between(shades, at)[0]));
        let mut samples = 0_u64;
        let mut part = paint.base.part;
        for row in 0..steps {
            for column in 0..steps {
                let cell = CORNERS.map(|[east, south]| {
                    let steps = f64::from(steps);
                    [
                        (f64::from(column) + east) / steps,
                        (f64::from(row) + south) / steps,
                    ]
                });
                for (order, half) in place.pieces([column, row], steps) {
                    let at = order.map(|corner| cell[corner]);
                    let quad = Quad {
                        part,
                        uvs: at.map(|at| place.uv(half, at, picture.mirrored)),
                        shade: at.map(shade),
                        ..self.laid(object, at, paint)
                    };
                    part += 1;
                    samples = samples.saturating_add(self.push(
                        quads.as_deref_mut(),
                        quad,
                        at.map(|at| between(corners, at)),
                        span_of(&at.map(|at| between(own, at))),
                        true,
                    )?);
                }
            }
        }
        Ok(samples)
    }

    /// The ground of a footprint seen from above, cut along the picture's
    /// edges.
    #[allow(clippy::cast_precision_loss)]
    fn picture_rectangles(
        &self,
        view: &WorldView,
        object: &WorldObject,
        picture: &GroundPicture,
        paint: &Paint,
        mut quads: Option<&mut Vec<Quad>>,
    ) -> Result<u64, Error> {
        let rise = Self::tile_height(view, object) * f64::from(self.stretch.pixels_per_unit);
        let tiles = picture.tiles();
        let footprint = object.footprint.map(f64::from);
        let shades = self.corner_shades(view, object);
        let shades = shades.map(|shades| shades.map(|shade| [f64::from(shade)]));
        // Texels' edges lie on the centres of pixels at whole zooms only if they
        // are not moved.
        let tie = if self.zoom.fract() == 0.0 {
            TIE_OFFSET_PX
        } else {
            0.0
        };
        let [columns, rows] =
            [0, 1].map(|axis| runs(object.tile[axis], object.footprint[axis], tiles[axis]));
        // Every quad of an object has a number of its own.
        if columns.clone().count().saturating_mul(rows.clone().count()) > MOST_PARTS {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
        let mut samples = 0_u64;
        let mut part = paint.base.part;
        for down in rows {
            for across in columns.clone() {
                let run = [across, down];
                let [start, end] =
                    [0, 1].map(|end| [run[0][end], run[1][end]].map(|tile| tile as f64));
                let size = [0, 1].map(|axis| end[axis] - start[axis]);
                let (corners, uvs) = self.ground_art(
                    self.world(start[0], start[1], 0.0),
                    self.world(end[0], end[1], 0.0),
                    rise,
                    tie,
                );
                // Each corner in tiles from where the run starts.
                let along = uvs.map(|uv| [0, 1].map(|axis| f64::from(uv[axis]) * size[axis]));
                let from = [0, 1].map(|axis| (run[axis][0] - object.tile[axis]) as f64);
                let at = along.map(|along| [0, 1].map(|axis| from[axis] + along[axis]));
                let into = [0, 1].map(|axis| run[axis][0].rem_euclid(tiles[axis]) as f64);
                #[allow(clippy::cast_possible_truncation)]
                let uvs = along.map(|along| {
                    let [u, v] = [0, 1].map(|axis| (into[axis] + along[axis]) / tiles[axis] as f64);
                    [if picture.mirrored { 1.0 - u } else { u }, v].map(|value| value as f32)
                });
                let shade = |[east, south]: [f64; 2]| {
                    let at = [
                        (from[0] + east * size[0]) / footprint[0],
                        (from[1] + south * size[1]) / footprint[1],
                    ];
                    paint.lit(shades.map_or(1.0, |shades| between(shades, at)[0]))
                };
                let quad = Quad {
                    part,
                    uvs,
                    shade: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(shade),
                    ..self.laid(object, at, paint)
                };
                part += 1;
                let whole = self.world(1.0, 1.0, 0.0).map(|side| side * self.zoom);
                samples = samples.saturating_add(self.push(
                    quads.as_deref_mut(),
                    quad,
                    corners,
                    [whole[0] * size[0], whole[1] * size[1]],
                    false,
                )?);
            }
        }
        Ok(samples)
    }
}

/// What all quads of a tile that shows a picture have.
struct Paint {
    base: Quad,
    cover: QuadCover,
    /// How much brighter the picture is than the colour of these quads says.
    bright: f32,
}

impl Paint {
    /// The shade of a corner.
    #[allow(clippy::cast_possible_truncation, clippy::manual_clamp)] // As in `Place::uv`.
    fn lit(&self, shade: f64) -> f32 {
        (shade as f32 * self.bright).max(0.0).min(MAXIMUM_SHADE)
    }
}
