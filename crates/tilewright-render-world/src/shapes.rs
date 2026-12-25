// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Shapes: walls, blocks, eaves, mounds and rock, described by what stands there
//! and what it is made of, and turned into the [`ObjectFace`]s that draw them.

use crate::{
    Error, MAXIMUM_OBJECT_FACES, MAXIMUM_TILE_COORDINATE, ObjectFace, Projection, SEAM_BLEED_PX,
    TextureRef, faces::MAXIMUM_FACE_HEIGHT, finite,
};
use tilewright_scene::{MAXIMUM_SHADE, TextureRect};

#[path = "rock.rs"]
mod rock;

pub use rock::{
    MAXIMUM_ROCK_GRAIN, MAXIMUM_ROCK_GROUNDS, MAXIMUM_ROCK_ROUGHNESS, RockKind, RockShape, RockTile,
};

/// Most squares a mound has along each side of its tile.
pub const MAXIMUM_MOUND_STEPS: u8 = 8;

/// Most panes one opening may hold.
pub const MAXIMUM_PANES: usize = 4;

/// Half a circle in steps of 30°, from the left: the points of an arch. Written
/// out, so that every platform gets the same.
const ARCH: [[f64; 2]; 7] = {
    const LONG: f64 = 0.866_025_403_784_438_6;
    [
        [-1.0, 0.0],
        [-LONG, 0.5],
        [-0.5, LONG],
        [0.0, 1.0],
        [0.5, LONG],
        [LONG, 0.5],
        [1.0, 0.0],
    ]
};

/// Brightness of a wall's level top, of the sill of an opening, and of the
/// inner side of one at the wall's face and at its back.
const CAP_SHADE: f64 = 1.12;
const SILL_SHADE: f64 = 0.85;
const JAMB_SHADE: [f64; 2] = [0.8, 0.62];

/// Most repeats of a pattern one surface may show, each at least a face.
#[allow(clippy::cast_possible_truncation)] // 1,024.
const MAXIMUM_CUTS: u16 = MAXIMUM_OBJECT_FACES as u16;

/// Repeats of a pattern by which a shape may pass a line without being cut.
const SLACK: f64 = 1.0e-6;

/// A texture, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeArt {
    pub texture: TextureRef,
    /// The part of the texture to use; `None` uses all of it.
    pub rect: Option<TextureRect>,
}

/// What a surface is made of: art that repeats, placed by its tile in the
/// world, so that it runs on from one object to the next. Faces are cut where
/// it repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Art of sides and slopes that face along tile y, towards the south.
    pub south: ShapeArt,
    /// Art of sides and slopes that face along tile x, towards the east.
    pub east: ShapeArt,
    /// Art of level tops.
    pub top: ShapeArt,
    /// Tiles the art covers before it repeats: along a wall or across a slope,
    /// and down a slope. On level tops, along tile x and tile y.
    pub tiles: [f32; 2],
    /// Art pixels it covers up a wall before it repeats.
    pub rise: f32,
    /// Colour that multiplies the art as it is stored, each channel from 0 to
    /// [`MAXIMUM_SHADE`]; white leaves it alone.
    pub dye: [f32; 3],
    /// Brightness of what shows its south, east and top art, each from 0 to
    /// [`MAXIMUM_SHADE`], so that one picture serves all sides however
    /// differently [`crate::SlopeLight`] shades them.
    pub brightness: [f32; 3],
    /// The brightest that shapes, `brightness` and the slope light together make
    /// it, before `dye` counts, up to [`MAXIMUM_SHADE`]. It keeps pale art from
    /// turning white where the slope light changes.
    pub limit: f32,
    /// The art lies mirrored along its diagonal: what ran along runs down, or up
    /// a wall. So one picture of boards serves both ways to lay them. `tiles` and
    /// `rise` still say how much of the surface it covers.
    pub turn: bool,
}

impl Material {
    /// The same art on all sides, over one tile and `rise` art pixels, as it is.
    #[must_use]
    pub const fn new(art: ShapeArt, rise: f32) -> Self {
        Self {
            south: art,
            east: art,
            top: art,
            tiles: [1.0, 1.0],
            rise,
            dye: [1.0; 3],
            brightness: [1.0; 3],
            limit: MAXIMUM_SHADE,
            turn: false,
        }
    }
}

/// The uppermost stones of a wall or of a level block, which may stick out past
/// it on the sides where it ends. They are part of its height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cap {
    pub material: Material,
    /// Art pixels its edge is high.
    pub height: f32,
    /// Tiles it sticks out, at most 1. It does so over ground in front that is
    /// lower, over the inner side of a wall, and past an [`WallSide::Open`] end.
    pub over: f32,
    /// Whether it also does past the far ends, where nothing else tells it: the
    /// block's side towards tile y − 1 or that end of an east wall, and the
    /// side towards tile x − 1 or that end of a south wall.
    pub ends: [bool; 2],
    /// How much darker the wall is right under it, 0–1.
    pub shade: f32,
    /// Art pixels below it where that has faded to nothing.
    pub reach: f32,
}

/// One side of a [`WallShape`].
#[derive(Clone, Debug, PartialEq)]
pub enum WallSide {
    /// No wall on this side. The end of one on the other side shows.
    Open,
    /// No wall on this side, and another tile's wall runs on from here, so no
    /// end shows.
    Joined,
    Solid,
    Opening(Box<Opening>),
}

/// A wall on the two front edges of its tile, [`Self::south`] at tile y + 1
/// and [`Self::east`] at tile x + 1: a side, an outside corner with both, or
/// with neither the post where the walls of two tiles behind it meet.
///
/// Its foot, and that of a [`BlockShape`] on ground at height 0, reaches
/// [`SEAM_BLEED_PX`] below height 0, to cover ground art that reaches past the tile's edge.
#[derive(Clone, Debug, PartialEq)]
pub struct WallShape {
    pub south: WallSide,
    pub east: WallSide,
    /// Art pixels.
    pub height: f32,
    /// Art pixels its foot lies above where patterns start, so that they run
    /// on from storey to storey.
    pub base: f32,
    /// Tiles, from the tile's edge inwards; at most 1.
    pub thickness: f32,
    pub material: Material,
    /// Material of the top and of sills; `None` uses the wall's own.
    pub coping: Option<Material>,
    /// Replaces the wall's plain top.
    pub cap: Option<Cap>,
    /// How much darker the wall is at its foot than at its top, 0–1.
    pub soften: f32,
}

/// A hole in a wall, such as a door or a window. Its sill and its side towards
/// the viewer show how thick the wall is.
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// Where it starts and ends along the wall, 0–1 from the viewer's left. It
    /// belongs to one tile: at the tile's edge the wall still shows its
    /// thickness, so openings of two tiles do not join into one.
    pub span: [f32; 2],
    /// Its lowest and highest point, in art pixels above the wall's foot.
    pub heights: [f32; 2],
    /// Art pixels at its top that are rounded; 0 leaves it square.
    pub arch: f32,
    /// Tiles the frame and panes lie behind the wall's face.
    pub depth: f32,
    /// Sheets over the whole hole, back ones first.
    pub panes: Vec<Pane>,
    pub frame: Option<Frame>,
}

/// A sheet in an opening, such as glass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub material: Material,
    pub alpha: f32,
    /// Brightness, up to [`MAXIMUM_SHADE`].
    pub shade: f32,
    /// Shows the light of the wall's own tile instead of that in front of it.
    pub inside: bool,
}

/// A border inside an opening. It is rectangular; an arch hides its corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub material: Material,
    /// Art pixels.
    pub width: f32,
    /// Adds a cross in the middle, 0.7 as wide.
    pub bars: bool,
}

/// A solid block over its tile whose top has a height at each corner: level,
/// a slope, a ridge, a hip or a valley.
///
/// Slopes that face away from the viewer by more than the projection sees do
/// not show, whatever is behind them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockShape {
    /// Art pixels at the corners (x, y), (x + 1, y), (x + 1, y + 1) and
    /// (x, y + 1).
    pub heights: [f32; 4],
    /// Heights of the neighbour in front at tile y + 1, at the corners (x, y
    /// + 1) and (x + 1, y + 1); the block's side shows down to them.
    pub south: [f32; 2],
    /// Heights of the neighbour at tile x + 1, at the corners (x + 1, y) and
    /// (x + 1, y + 1).
    pub east: [f32; 2],
    /// As [`WallShape::base`], for the sides.
    pub base: f32,
    pub material: Material,
    /// Material of the upright sides; `None` uses the top's.
    pub sides: Option<Material>,
    /// Brightness of the top at each corner, as `heights`.
    pub shades: [f32; 4],
    /// As [`WallShape::soften`], for the sides, down to the neighbours' heights.
    pub soften: f32,
    /// Marks its level top as [`ObjectFace::wall_top`], as walls do theirs.
    pub wall_top: bool,
    /// Replaces its top, which must be level, and is marked so too.
    pub cap: Option<Cap>,
}

/// The side of a tile, by where it faces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Side {
    /// Tile y − 1.
    North,
    /// Tile x + 1.
    East,
    /// Tile y + 1.
    South,
    /// Tile x − 1.
    West,
}

/// The part of a roof that reaches past its tile, over a wall. On the north
/// and west it covers the top of the wall behind the roof; list it before the
/// roof's block there, and after it on the other sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EaveShape {
    pub side: Side,
    /// Art pixels of its upper edge, on the tile's side.
    pub height: f32,
    /// Tiles it reaches past the tile; at most 1.
    pub over: f32,
    /// Art pixels it falls a tile.
    pub fall: f32,
    /// Tiles its outer edge reaches past each end of the side, the left one
    /// first as seen from outside: `over` around an outside corner, `-over`
    /// into an inside one.
    pub ends: [f32; 2],
    pub material: Material,
    /// Material and height, in art pixels, of its front edge.
    pub trim: Option<(Material, f32)>,
    /// Brightness.
    pub shade: f32,
}

/// Rough ground that rises, such as rock: a mesh over one tile. Its art lies on
/// it as the viewer sees it, so it never stretches.
#[derive(Clone, Debug, PartialEq)]
pub struct MoundShape {
    /// Squares along each side, at most [`MAXIMUM_MOUND_STEPS`].
    pub steps: u8,
    /// Heights in art pixels, row by row, of the `steps + 1` points a side and
    /// one more all around the tile, `(steps + 3)²` in all. The outer ones only
    /// shape the light, so that neighbours look like one surface.
    pub heights: Vec<f32>,
    /// Brightness at the `(steps + 1)²` points of the tile, or empty for 1.
    pub shades: Vec<f32>,
    /// How strongly slopes catch the light; 1 is as steep as they are.
    pub relief: f32,
    pub art: ShapeArt,
    /// Art pixels on screen the art covers before it repeats.
    pub repeat: [f32; 2],
}

/// Something with a shape; see [`shape_faces`].
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Wall(WallShape),
    Block(BlockShape),
    Eave(EaveShape),
    Mound(MoundShape),
    Rock(Box<RockShape>),
}

/// Where shapes stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapePlace {
    /// The object's tile, which places patterns.
    pub tile: [i64; 2],
    /// The projection of the view that will draw them, for its art pixels a
    /// tile.
    pub projection: Projection,
}

/// Builds the faces of an object made of these shapes, in the order given,
/// for [`crate::WorldObject::faces`].
///
/// # Errors
/// Returns [`Error::InvalidValue`] for a value outside its documented range,
/// and [`Error::Scene`] for more than [`MAXIMUM_OBJECT_FACES`] faces, checked
/// before they are built.
pub fn shape_faces(place: &ShapePlace, shapes: &[Shape]) -> Result<Vec<ObjectFace>, Error> {
    let mut builder = Builder::new(place)?;
    for shape in shapes {
        ensure(shape.valid())?;
        match shape {
            Shape::Wall(wall) => builder.wall(wall)?,
            Shape::Block(block) => builder.block(block)?,
            Shape::Eave(eave) => builder.eave(eave)?,
            Shape::Mound(mound) => builder.mound(mound)?,
            Shape::Rock(rock) => builder.rock(rock)?,
        }
    }
    Ok(builder.faces)
}

fn ensure(valid: bool) -> Result<(), Error> {
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidValue)
    }
}

fn heights_ok(heights: &[f32]) -> bool {
    heights
        .iter()
        .all(|height| height.abs() <= MAXIMUM_FACE_HEIGHT)
}

fn level(heights: &[f32; 4]) -> bool {
    let away = |height: &f32| f64::from(height - heights[0]).abs();
    heights.iter().all(|height| away(height) < SLACK)
}

fn shades_ok(shades: &[f32]) -> bool {
    shades
        .iter()
        .all(|shade| (0.0..=MAXIMUM_SHADE).contains(shade))
}

fn positive(values: &[f32]) -> bool {
    finite(values) && values.iter().all(|value| *value > 0.0)
}

impl Material {
    fn valid(&self) -> bool {
        positive(&self.tiles)
            && positive(&[self.rise])
            && shades_ok(&self.dye)
            && shades_ok(&self.brightness)
            && shades_ok(&[self.limit])
    }
}

impl Cap {
    fn valid(&self) -> bool {
        self.material.valid()
            && positive(&[self.height])
            && (0.0..=1.0).contains(&self.over)
            && (0.0..=1.0).contains(&self.shade)
            && heights_ok(&[self.height, self.reach])
            && self.reach >= 0.0
    }

    /// Its shade on what it covers up to a height.
    fn under(&self, top: f32) -> Option<Under> {
        (self.shade > 0.0 && self.reach > 0.0).then(|| Under {
            edge: f64::from(top) - f64::from(self.height),
            reach: f64::from(self.reach),
            shade: f64::from(self.shade),
        })
    }
}

impl Shape {
    fn valid(&self) -> bool {
        match self {
            Self::Wall(wall) => wall.valid(),
            Self::Block(block) => {
                heights_ok(&block.heights)
                    && heights_ok(&block.south)
                    && heights_ok(&block.east)
                    && finite(&[block.base])
                    && block.material.valid()
                    && block.sides.is_none_or(|sides| sides.valid())
                    && shades_ok(&block.shades)
                    && (0.0..=1.0).contains(&block.soften)
                    && block
                        .cap
                        .is_none_or(|cap| cap.valid() && level(&block.heights))
            }
            Self::Eave(eave) => {
                heights_ok(&[eave.height, eave.fall])
                    && eave.fall >= 0.0
                    && positive(&[eave.over])
                    && eave.over <= 1.0
                    && eave.ends.iter().all(|end| end.abs() <= eave.over)
                    // Two inside corners must not cross.
                    && eave.ends[0] + eave.ends[1] >= -1.0
                    && eave.material.valid()
                    && eave.trim.is_none_or(|(material, height)| {
                        material.valid() && positive(&[height]) && heights_ok(&[height])
                    })
                    && shades_ok(&[eave.shade])
            }
            Self::Mound(mound) => {
                let steps = usize::from(mound.steps);
                (1..=MAXIMUM_MOUND_STEPS).contains(&mound.steps)
                    && mound.heights.len() == (steps + 3).pow(2)
                    && heights_ok(&mound.heights)
                    && (mound.shades.is_empty() || mound.shades.len() == (steps + 1).pow(2))
                    && shades_ok(&mound.shades)
                    && finite(&[mound.relief])
                    && positive(&mound.repeat)
            }
            Self::Rock(rock) => rock.valid(),
        }
    }
}

impl WallShape {
    fn valid(&self) -> bool {
        let side_ok = |side: &WallSide| match side {
            WallSide::Opening(opening) => opening.valid(self),
            _ => true,
        };
        positive(&[self.height, self.thickness])
            && heights_ok(&[self.height])
            && self.thickness <= 1.0
            && finite(&[self.base])
            && self.material.valid()
            && self.coping.is_none_or(|coping| coping.valid())
            && self
                .cap
                .is_none_or(|cap| cap.valid() && cap.height <= self.height)
            && (0.0..=1.0).contains(&self.soften)
            && side_ok(&self.south)
            && side_ok(&self.east)
    }
}

impl Opening {
    fn valid(&self, wall: &WallShape) -> bool {
        let ([from, to], [low, high]) = (self.span, self.heights);
        0.0 <= from
            && from < to
            && to <= 1.0
            && 0.0 <= low
            && low < high
            && high <= wall.height
            && (0.0..=high - low).contains(&self.arch)
            && (0.0..=wall.thickness).contains(&self.depth)
            && self.panes.len() <= MAXIMUM_PANES
            && self.panes.iter().all(|pane| {
                pane.material.valid()
                    && (0.0..=1.0).contains(&pane.alpha)
                    && shades_ok(&[pane.shade])
            })
            && self
                .frame
                .is_none_or(|frame| frame.material.valid() && positive(&[frame.width]))
    }
}

/// A corner of a surface before it is cut.
#[derive(Clone, Copy)]
struct Point {
    at: [f64; 3],
    /// In repeats of the pattern; v grows downwards.
    uv: [f64; 2],
    normal: [f64; 3],
    shade: f64,
    /// On the ground, whose art reaches a little past the tile's edge: it is
    /// drawn lower to cover that.
    foot: bool,
}

impl Point {
    fn toward(&self, other: &Self, part: f64) -> Self {
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Self {
            at: std::array::from_fn(|axis| mix(self.at[axis], other.at[axis])),
            uv: std::array::from_fn(|axis| mix(self.uv[axis], other.uv[axis])),
            normal: std::array::from_fn(|axis| mix(self.normal[axis], other.normal[axis])),
            shade: mix(self.shade, other.shade),
            foot: self.foot && other.foot,
        }
    }
}

/// The part of a flat convex surface above (`way` 1) or below (`way` −1) a line
/// of its pattern.
fn clip(points: &[Point], axis: usize, line: f64, way: f64) -> Vec<Point> {
    let mut kept = Vec::with_capacity(points.len() + 1);
    for (index, point) in points.iter().enumerate() {
        let next = &points[(index + 1) % points.len()];
        let [here, there] = [point, next].map(|point| (point.uv[axis] - line) * way);
        if here >= 0.0 {
            kept.push(*point);
        }
        if here * there < 0.0 {
            kept.push(point.toward(next, here / (here - there)));
        }
    }
    kept
}

/// The part of a surface in one repeat of its pattern along an axis, of the
/// `count` it spans from the `first` on. Its own edges are left alone, even
/// where rounding puts them just past a repeat.
fn cell(points: &[Point], axis: usize, (first, count): (f64, f64), index: u16) -> Vec<Point> {
    let start = first + f64::from(index);
    let mut piece = points.to_vec();
    if index > 0 {
        piece = clip(&piece, axis, start, 1.0);
    }
    if f64::from(index) + 1.0 < count {
        piece = clip(&piece, axis, start + 1.0, -1.0);
    }
    piece
}

/// The shade under a cap.
#[derive(Clone, Copy)]
struct Under {
    /// The cap's lower edge, in art pixels as heights are.
    edge: f64,
    reach: f64,
    shade: f64,
}

/// How a surface is drawn, all over.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy)]
struct Look {
    art: ShapeArt,
    dye: [f32; 3],
    brightness: f64,
    limit: f32,
    turn: bool,
    light: [i8; 2],
    side: Option<Side>,
    under: Option<Under>,
    alpha: f32,
    /// It stands on the ground where its floor is at height 0.
    standing: bool,
    wall_top: bool,
    corner_light: bool,
}

impl Look {
    const fn new(art: ShapeArt, light: [i8; 2]) -> Self {
        Self {
            art,
            dye: [1.0; 3],
            brightness: 1.0,
            limit: MAXIMUM_SHADE,
            turn: false,
            light,
            side: None,
            under: None,
            alpha: 1.0,
            standing: false,
            wall_top: false,
            corner_light: false,
        }
    }

    /// Of what faces a side, or up.
    fn of(material: &Material, faces: Option<Side>, light: [i8; 2]) -> Self {
        let [south, east, top] = material.brightness.map(f64::from);
        let (art, brightness) = match faces {
            Some(Side::North | Side::South) => (material.south, south),
            Some(Side::East | Side::West) => (material.east, east),
            None => (material.top, top),
        };
        Self {
            dye: material.dye,
            brightness,
            limit: material.limit,
            turn: material.turn,
            ..Self::new(art, light)
        }
    }

    const fn standing(self) -> Self {
        Self {
            standing: true,
            ..self
        }
    }
}

impl Side {
    const fn outward(self) -> [f64; 2] {
        match self {
            Self::North => [0.0, -1.0],
            Self::East => [1.0, 0.0],
            Self::South => [0.0, 1.0],
            Self::West => [-1.0, 0.0],
        }
    }

    /// The tile on this side.
    pub(crate) const fn next(self) -> [i8; 2] {
        match self {
            Self::North => [0, -1],
            Self::East => [1, 0],
            Self::South => [0, 1],
            Self::West => [-1, 0],
        }
    }

    /// The point `along` this side from the left as seen from outside, `out`
    /// tiles beyond it.
    fn point(self, along: f64, out: f64) -> [f64; 2] {
        match self {
            Self::North => [1.0 - along, -out],
            Self::East => [1.0 + out, 1.0 - along],
            Self::South => [along, 1.0 + out],
            Self::West => [-out, along],
        }
    }
}

/// A run of an upright side: its corners, along it and up. Those on its floor
/// come last, after two others.
type Outline<'a> = &'a [[f64; 2]];

fn rectangle([left, right]: [f64; 2], [low, high]: [f64; 2]) -> [[f64; 2]; 4] {
    [[left, high], [right, high], [right, low], [left, low]]
}

struct Builder {
    /// The tile as it places patterns: x, then −y − 1, so that both grow to the
    /// viewer's right.
    tile: [f64; 2],
    /// Art pixels on screen a step along tile x and tile y goes across and down.
    step: [[f64; 2]; 2],
    /// Art pixels as long as a tile's side.
    side: f64,
    faces: Vec<ObjectFace>,
}

impl Builder {
    #[allow(clippy::cast_precision_loss)] // Bounded far below 2^52.
    fn new(place: &ShapePlace) -> Result<Self, Error> {
        let [x, y] = place.tile;
        ensure(
            place
                .tile
                .iter()
                .all(|value| value.unsigned_abs() <= MAXIMUM_TILE_COORDINATE.unsigned_abs()),
        )?;
        let (step, side) = match place.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => {
                ensure(tile_width > 0 && tile_height > 0)?;
                let [across, down] = [tile_width, tile_height].map(|size| f64::from(size) / 2.0);
                (
                    [[across, down], [-across, down]],
                    f64::from(tile_width) * std::f64::consts::FRAC_1_SQRT_2,
                )
            }
            Projection::TopDown { tile_size } => {
                ensure(tile_size > 0)?;
                let size = f64::from(tile_size);
                ([[size, 0.0], [0.0, size]], size)
            }
        };
        Ok(Self {
            tile: [x as f64, (-y - 1) as f64],
            step,
            side,
            faces: Vec::new(),
        })
    }

    /// Where a pattern stands `along` a side, in repeats of `tiles`.
    fn along(&self, side: Side, along: f64, tiles: f64) -> f64 {
        let [x, y] = self.tile.map(|start| start.rem_euclid(tiles));
        let place = match side {
            Side::South => x + along,
            Side::North => x + 1.0 - along,
            Side::East => y + along,
            Side::West => y + 1.0 - along,
        };
        place / tiles
    }

    /// Where a pattern stands `out` tiles past a side, going outwards.
    fn outward(&self, side: Side, out: f64, tiles: f64) -> f64 {
        // Tile y, and −x − 1.
        let start = match side {
            Side::South => -self.tile[1],
            Side::North => self.tile[1] + 1.0,
            Side::East => self.tile[0] + 1.0,
            Side::West => -self.tile[0],
        };
        (start.rem_euclid(tiles) + out) / tiles
    }

    /// Adds a flat convex surface, cut where its pattern repeats.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn lay(&mut self, look: Look, points: &[Point]) -> Result<(), Error> {
        let turned: Vec<_>;
        let points = if look.turn {
            let turn = |point: &Point| Point {
                uv: [point.uv[1], point.uv[0]],
                ..*point
            };
            turned = points.iter().map(turn).collect();
            &turned
        } else {
            points
        };
        let [columns, rows] = [0, 1].map(|axis| {
            let places = points.iter().map(|point| point.uv[axis]);
            let low = places.clone().fold(f64::INFINITY, f64::min);
            let high = places.fold(f64::NEG_INFINITY, f64::max);
            let first = (low + SLACK).floor();
            let count = ((high - SLACK).ceil() - first).max(1.0);
            (first, count)
        });
        if columns.1 * rows.1 > f64::from(MAXIMUM_CUTS) {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
        if columns.1 * rows.1 <= 1.0 {
            return self.push(look, points, [columns.0, rows.0]);
        }
        for row in 0..rows.1 as u16 {
            let strip = cell(points, 1, rows, row);
            for column in 0..columns.1 as u16 {
                let piece = cell(&strip, 0, columns, column);
                let place = [(columns, column), (rows, row)]
                    .map(|((first, _), index)| first + f64::from(index));
                self.push(look, &piece, place)?;
            }
        }
        Ok(())
    }

    /// Adds a surface within one repeat of its pattern, the one that starts at
    /// `cell`, as faces of at most four corners.
    #[allow(clippy::cast_possible_truncation)]
    fn push(&mut self, look: Look, points: &[Point], cell: [f64; 2]) -> Result<(), Error> {
        for second in (1..points.len().saturating_sub(1)).step_by(2) {
            if self.faces.len() >= MAXIMUM_OBJECT_FACES {
                return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
            }
            let corners = [0, second, second + 1, (second + 2).min(points.len() - 1)]
                .map(|index| points[index]);
            self.faces.push(ObjectFace {
                texture: look.art.texture,
                rect: look.art.rect,
                corners: corners.map(|corner| {
                    let [x, y, up] = corner.at;
                    let up = if corner.foot { up - SEAM_BLEED_PX } else { up };
                    [x, y, up].map(|value| value as f32)
                }),
                uvs: corners.map(|corner| {
                    std::array::from_fn(|axis| {
                        (corner.uv[axis] - cell[axis]).clamp(0.0, 1.0) as f32
                    })
                }),
                normals: corners.map(|corner| corner.normal.map(|value| value as f32)),
                shade: corners.map(|corner| {
                    let shade = corner.shade * look.brightness;
                    shade.clamp(0.0, f64::from(MAXIMUM_SHADE)) as f32
                }),
                alpha: look.alpha,
                light_tile: look.light,
                wall_top: look.wall_top,
                corner_light: look.corner_light,
                tint: look.dye,
                limit: look.limit,
                side: look.side,
            });
        }
        Ok(())
    }

    /// Part of an upright side, `out` tiles past the tile's own.
    fn upright(
        &mut self,
        look: Look,
        material: &Material,
        base: f64,
        (side, out): (Side, f64),
        outline: Outline<'_>,
        shade: &dyn Fn([f64; 2]) -> f64,
    ) -> Result<(), Error> {
        let tiles = f64::from(material.tiles[0]);
        let [across, down] = side.outward();
        let points: Vec<_> = outline
            .iter()
            .enumerate()
            .map(|(index, &[along, up])| {
                let [x, y] = side.point(along, out);
                Point {
                    at: [x, y, up],
                    uv: [
                        self.along(side, along, tiles),
                        -(base + up) / f64::from(material.rise),
                    ],
                    normal: [across, down, 0.0],
                    shade: shade([along, up]),
                    foot: look.standing && index >= 2 && up.abs() < SLACK,
                }
            })
            .collect();
        let Some(under) = look.under else {
            return self.lay(look, &points);
        };
        // Where a height is in the pattern, which grows downwards.
        let line = |up: f64| -(base + up) / f64::from(material.rise);
        let low = under.edge - under.reach;
        self.lay(look, &clip(&points, 1, line(low), 1.0))?;
        let near = clip(&points, 1, line(low), -1.0);
        let mut near = clip(&near, 1, line(under.edge), 1.0);
        for point in &mut near {
            point.shade *= 1.0 - under.shade * (point.at[2] - low) / under.reach;
        }
        self.lay(look, &near)?;
        // It goes on behind the cap: beside something higher the end of what
        // sticks out is open, and a cap may reach down to the foot.
        let mut behind = clip(&points, 1, line(under.edge), -1.0);
        for point in &mut behind {
            point.shade *= 1.0 - under.shade;
        }
        self.lay(look, &behind)
    }

    /// A level piece, from its first corner to the opposite one.
    fn level(
        &mut self,
        look: Look,
        tiles: [f32; 2],
        [left, top, right, bottom]: [f64; 4],
        height: f64,
        shade: f64,
    ) -> Result<(), Error> {
        let points = [[left, top], [right, top], [right, bottom], [left, bottom]].map(|[x, y]| {
            let [across, down] = tiles.map(f64::from);
            Point {
                at: [x, y, height],
                uv: [
                    self.along(Side::South, x, across),
                    self.outward(Side::South, y - 1.0, down),
                ],
                normal: [0.0, 0.0, 1.0],
                shade,
                foot: false,
            }
        });
        self.lay(look, &points)
    }

    fn wall(&mut self, wall: &WallShape) -> Result<(), Error> {
        let (thick, height) = (f64::from(wall.thickness), f64::from(wall.height));
        let soften = f64::from(wall.soften);
        let shade = |[_, up]: [f64; 2]| 1.0 - soften * (1.0 - up / height);
        let under = wall.cap.and_then(|cap| cap.under(wall.height));
        // The end of the other side's wall is on the right of the south side
        // and on the left of the east one.
        for (side, what, end) in [
            (Side::South, &wall.south, [1.0 - thick, 1.0]),
            (Side::East, &wall.east, [0.0, thick]),
        ] {
            let span = match what {
                WallSide::Joined => continue,
                WallSide::Opening(opening) => {
                    self.opening(wall, side, opening, &shade)?;
                    continue;
                }
                WallSide::Open => end,
                WallSide::Solid => [0.0, 1.0],
            };
            let look = Look::of(&wall.material, Some(side), side.next());
            self.upright(
                Look { under, ..look }.standing(),
                &wall.material,
                f64::from(wall.base),
                (side, 0.0),
                &rectangle(span, [0.0, height]),
                &shade,
            )?;
        }
        let stands = |side: &WallSide| matches!(side, WallSide::Solid | WallSide::Opening(_));
        let (south, east) = (stands(&wall.south), stands(&wall.east));
        let back = 1.0 - thick;
        let over = wall.cap.map_or(0.0, |cap| f64::from(cap.over));
        let past = |ends: bool| if ends { over } else { 0.0 };
        let [north, west] = wall.cap.map_or([0.0; 2], |cap| cap.ends.map(past));
        // Past the ends towards the viewer, unless another wall runs on.
        let ends = [&wall.south, &wall.east].map(|side| !matches!(side, WallSide::Joined));
        let [down, across] = ends.map(|end| 1.0 + past(end));
        // The part that is on the inner side of the wall, and what is seen of
        // its edges in front.
        let inner = back - over;
        let areas = [
            south.then_some(([0.0 - west, inner, across, down], [true, ends[1]])),
            east.then_some((
                [inner, 0.0 - north, across, if south { inner } else { down }],
                [ends[0] && !south, true],
            )),
            (!south && !east).then_some(([inner, inner, across, down], ends)),
        ];
        let coping = wall.coping.unwrap_or(wall.material);
        for (area, edges) in areas.into_iter().flatten() {
            if let Some(cap) = &wall.cap {
                self.cap(cap, height, area, edges.map(|seen| seen.then_some(0.0)))?;
                continue;
            }
            let look = Look {
                wall_top: true,
                ..Look::of(&coping, None, [0, 0])
            };
            self.level(look, coping.tiles, area, height, CAP_SHADE)?;
        }
        Ok(())
    }

    /// A cap over an area, up to a height, with its edges towards the south and
    /// the east where given how low they may reach.
    fn cap(
        &mut self,
        cap: &Cap,
        height: f64,
        area: [f64; 4],
        edges: [Option<f64>; 2],
    ) -> Result<(), Error> {
        let [left, top, right, bottom] = area;
        for (side, floor, span, end) in [
            (Side::South, edges[0], [left, right], bottom),
            (Side::East, edges[1], [1.0 - bottom, 1.0 - top], right),
        ] {
            let Some(floor) = floor else {
                continue;
            };
            let look = Look {
                side: Some(side),
                ..Look::of(&cap.material, Some(side), side.next())
            };
            let low = (height - f64::from(cap.height)).max(floor);
            // Its art starts at its upper edge.
            let place = (side, end - 1.0);
            let edge = rectangle(span, [low, height]);
            self.upright(look, &cap.material, -height, place, &edge, &|_| 1.0)?;
        }
        let look = Look {
            wall_top: true,
            ..Look::of(&cap.material, None, [0, 0])
        };
        self.level(look, cap.material.tiles, area, height, CAP_SHADE)
    }

    /// A side of a wall with a hole in it, from back to front.
    fn opening(
        &mut self,
        wall: &WallShape,
        side: Side,
        opening: &Opening,
        shade: &dyn Fn([f64; 2]) -> f64,
    ) -> Result<(), Error> {
        let [from, to] = opening.span.map(f64::from);
        let [low, high] = opening.heights.map(f64::from);
        let (height, base) = (f64::from(wall.height), f64::from(wall.base));
        let back = 1.0 - f64::from(wall.thickness);
        let arch = f64::from(opening.arch);
        let spring = high - arch;
        let south = side == Side::South;
        if low > 0.0 {
            let coping = wall.coping.unwrap_or(wall.material);
            let area = if south {
                [from, back, to, 1.0]
            } else {
                [back, 1.0 - to, 1.0, 1.0 - from]
            };
            let look = Look::of(&coping, None, side.next());
            self.level(look, coping.tiles, area, low, SILL_SHADE)?;
        }
        // The side of the hole the viewer sees faces the way the wall's other
        // side does: the left one in a south side, the right one in an east.
        let (jamb, plane) = if south {
            (Side::East, from - 1.0)
        } else {
            (Side::South, -to)
        };
        if spring > low {
            // From the wall's face to its back, as the jamb is seen.
            let (span, [left, right]) = if south {
                ([0.0, 1.0 - back], JAMB_SHADE)
            } else {
                ([back, 1.0], [JAMB_SHADE[1], JAMB_SHADE[0]])
            };
            self.upright(
                Look::of(&wall.material, Some(jamb), side.next()),
                &wall.material,
                base,
                (jamb, plane),
                &rectangle(span, [low, spring]),
                &|[along, _]| left + (right - left) * (along - span[0]) / (span[1] - span[0]),
            )?;
        }
        let (reach, middle) = ((to - from) / 2.0, f64::midpoint(from, to));
        let curve = ARCH.map(|[across, up]| [middle + reach * across, spring + arch * up]);
        if arch > 0.0 {
            self.arch(wall, side, opening, &curve)?;
        }
        self.fill(side, opening)?;
        let look = Look {
            under: wall.cap.and_then(|cap| cap.under(wall.height)),
            ..Look::of(&wall.material, Some(side), side.next()).standing()
        };
        let mut put = |outline: Outline<'_>| {
            self.upright(look, &wall.material, base, (side, 0.0), outline, shade)
        };
        for (span, heights) in [
            ([0.0, from], [0.0, height]),
            ([to, 1.0], [0.0, height]),
            ([from, to], [0.0, low]),
        ] {
            if span[0] < span[1] && heights[0] < heights[1] {
                put(&rectangle(span, heights))?;
            }
        }
        if arch > 0.0 {
            for pair in curve.windows(2) {
                put(&[[pair[0][0], height], [pair[1][0], height], pair[1], pair[0]])?;
            }
        } else if high < height {
            put(&rectangle([from, to], [high, height]))?;
        }
        Ok(())
    }

    /// The inside of an arch, where it faces the viewer.
    fn arch(
        &mut self,
        wall: &WallShape,
        side: Side,
        opening: &Opening,
        curve: &[[f64; 2]],
    ) -> Result<(), Error> {
        let thick = f64::from(wall.thickness);
        let (south, material) = (side == Side::South, &wall.material);
        let half = curve.len() / 2;
        let (seen, jamb) = if south {
            (&curve[..=half], Side::East)
        } else {
            (&curve[half..], Side::South)
        };
        let [from, to] = opening.span.map(f64::from);
        let (reach, middle) = ((to - from) / 2.0, f64::midpoint(from, to));
        let rise = f64::from(opening.arch) / self.side;
        let spring = f64::from(opening.heights[1]) - f64::from(opening.arch);
        for pair in seen.windows(2) {
            let corners = [
                (pair[0], 0.0),
                (pair[1], 0.0),
                (pair[1], thick),
                (pair[0], thick),
            ];
            let points = corners.map(|([along, up], deep)| {
                let [x, y] = side.point(along, -deep);
                // Towards the middle of the arch, and down.
                let across = (middle - along) / (reach * reach);
                let down = (spring - up) / self.side / (rise * rise);
                let [normal_x, normal_y] = if south { [across, 0.0] } else { [0.0, -across] };
                let along = if south { deep } else { 1.0 - deep };
                Point {
                    at: [x, y, up],
                    uv: [
                        self.along(jamb, along, f64::from(material.tiles[0])),
                        -(f64::from(wall.base) + up) / f64::from(material.rise),
                    ],
                    normal: [normal_x, normal_y, down],
                    shade: if deep > 0.0 {
                        JAMB_SHADE[1]
                    } else {
                        JAMB_SHADE[0]
                    },
                    foot: false,
                }
            });
            self.lay(Look::of(material, Some(jamb), side.next()), &points)?;
        }
        Ok(())
    }

    /// The panes and the frame of an opening.
    fn fill(&mut self, side: Side, opening: &Opening) -> Result<(), Error> {
        let plane = (side, -f64::from(opening.depth));
        let span = opening.span.map(f64::from);
        let heights = opening.heights.map(f64::from);
        for pane in &opening.panes {
            let light = if pane.inside { [0, 0] } else { side.next() };
            let look = Look {
                alpha: pane.alpha,
                ..Look::of(&pane.material, Some(side), light)
            };
            let hole = rectangle(span, heights);
            let shade = f64::from(pane.shade);
            self.upright(look, &pane.material, 0.0, plane, &hole, &|_| shade)?;
        }
        let Some(frame) = opening.frame else {
            return Ok(());
        };
        let ([from, to], [low, high]) = (span, heights);
        // No wider than half the hole, however wide the frame.
        let across = f64::from(frame.width) / self.step[0][0];
        let wide = across.min((to - from) / 2.0);
        let tall = f64::from(frame.width).min((high - low) / 2.0);
        let (middle, half) = (f64::midpoint(from, to), f64::midpoint(low, high));
        let bars = [
            ([middle - wide * 0.35, middle + wide * 0.35], heights),
            (span, [half - tall * 0.35, half + tall * 0.35]),
        ];
        let border = [
            ([from, from + wide], heights),
            ([to - wide, to], heights),
            (span, [high - tall, high]),
            (span, [low, low + tall]),
        ];
        let look = Look::of(&frame.material, Some(side), side.next());
        for (span, heights) in bars.iter().filter(|_| frame.bars).chain(&border) {
            let piece = rectangle(*span, *heights);
            self.upright(look, &frame.material, 0.0, plane, &piece, &|_| 1.0)?;
        }
        Ok(())
    }

    fn block(&mut self, block: &BlockShape) -> Result<(), Error> {
        let heights = block.heights.map(f64::from);
        let [north_west, north_east, south_east, south_west] = heights;
        let sides = block.sides.unwrap_or(block.material);
        let [east_far, east_near] = block.east.map(f64::from);
        let soften = f64::from(block.soften);
        // How low the sides that show reach.
        let mut seen = [None; 2];
        for (side, tops, floors) in [
            (
                Side::South,
                [south_west, south_east],
                block.south.map(f64::from),
            ),
            (Side::East, [south_east, north_east], [east_near, east_far]),
        ] {
            let outline = between(tops, floors);
            if !outline.is_empty() {
                seen[usize::from(side == Side::East)] = Some(floors[0].min(floors[1]));
                let look = Look {
                    under: block.cap.and_then(|cap| cap.under(block.heights[0])),
                    ..Look::of(&sides, Some(side), side.next()).standing()
                };
                let base = f64::from(block.base);
                let shade = |[along, up]: [f64; 2]| {
                    let [top, floor] = [tops, floors].map(|[a, b]| a + (b - a) * along);
                    // 0 at the foot, also where the side runs out.
                    let part = (up - floor) / (top - floor).max(SLACK);
                    1.0 - soften * (1.0 - part.clamp(0.0, 1.0))
                };
                self.upright(look, &sides, base, (side, 0.0), &outline, &shade)?;
            }
        }
        if let Some(cap) = &block.cap {
            let past = |sticks: bool| if sticks { f64::from(cap.over) } else { 0.0 };
            let [north, west] = cap.ends.map(past);
            let [south, east] = seen.map(|floor| 1.0 + past(floor.is_some()));
            return self.cap(
                cap,
                heights[0],
                [0.0 - west, 0.0 - north, east, south],
                seen,
            );
        }
        let corners: [_; 4] = std::array::from_fn(|index| {
            let [x, y] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]][index];
            ([x, y, heights[index]], f64::from(block.shades[index]))
        });
        let bend = north_west + south_east - north_east - south_west;
        if bend.abs() < SLACK {
            return self.slope(block, &corners);
        }
        // It folds through a corner that differs from three equal ones, as hips
        // and valleys do, and otherwise along the higher pair, as a ridge does.
        let odd = (0..4).find(|index| {
            let mut others = (1..4).map(|step| heights[(index + step) % 4]);
            let first = others.next().unwrap_or_default();
            others.all(|height| (height - first).abs() < SLACK)
        });
        let falling = odd.map_or(bend > 0.0, |index| index % 2 == 0);
        let halves = if falling {
            [[0, 1, 2], [0, 2, 3]]
        } else {
            [[1, 2, 3], [1, 3, 0]]
        };
        for half in halves {
            self.slope(block, &half.map(|index: usize| corners[index]))?;
        }
        Ok(())
    }

    /// A flat part of a block's top. Its pattern runs downhill, along the tile
    /// axis it falls more along.
    fn slope(&mut self, block: &BlockShape, corners: &[([f64; 3], f64)]) -> Result<(), Error> {
        let way = |to: usize| -> [f64; 3] {
            std::array::from_fn(|axis| {
                let scale = if axis == 2 { self.side } else { 1.0 };
                (corners[to].0[axis] - corners[0].0[axis]) / scale
            })
        };
        let (a, b) = (way(1), way(2));
        // Corners go round so that this looks up.
        let normal = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        let level = normal[0].abs().max(normal[1].abs()) < SLACK;
        let side = match (normal[0].abs() > normal[1].abs() + SLACK, normal) {
            (true, [across, ..]) if across < 0.0 => Side::West,
            (true, _) => Side::East,
            (false, [_, down, _]) if down < -SLACK => Side::North,
            (false, _) => Side::South,
        };
        let look = Look {
            wall_top: level && block.wall_top,
            ..Look::of(&block.material, (!level).then_some(side), [0, 0])
        };
        let [across, down] = block.material.tiles.map(f64::from);
        let points: Vec<_> = corners
            .iter()
            .map(|&(at, shade)| {
                let [x, y, _] = at;
                let (along, out) = match side {
                    Side::North => (1.0 - x, -y),
                    Side::East => (1.0 - y, x - 1.0),
                    Side::South => (x, y - 1.0),
                    Side::West => (y, -x),
                };
                Point {
                    at,
                    uv: [
                        self.along(side, along, across),
                        self.outward(side, out, down),
                    ],
                    normal,
                    shade,
                    foot: false,
                }
            })
            .collect();
        self.lay(look, &points)
    }

    fn eave(&mut self, eave: &EaveShape) -> Result<(), Error> {
        let side = eave.side;
        let (top, over) = (f64::from(eave.height), f64::from(eave.over));
        let [left, right] = [-f64::from(eave.ends[0]), 1.0 + f64::from(eave.ends[1])];
        let edge = top - f64::from(eave.fall) * over;
        let shade = f64::from(eave.shade);
        let [x, y] = side
            .outward()
            .map(|way| way * f64::from(eave.fall) / self.side);
        let [across, down] = eave.material.tiles.map(f64::from);
        let points = [
            [0.0, 0.0, top],
            [1.0, 0.0, top],
            [right, over, edge],
            [left, over, edge],
        ]
        .map(|[along, out, up]| {
            let [at_x, at_y] = side.point(along, out);
            Point {
                at: [at_x, at_y, up],
                uv: [
                    self.along(side, along, across),
                    self.outward(side, out, down),
                ],
                normal: [x, y, 1.0],
                shade,
                foot: false,
            }
        });
        self.lay(Look::of(&eave.material, Some(side), [0, 0]), &points)?;
        // On the far sides the trim faces away.
        if let (Some((trim, height)), Side::South | Side::East) = (eave.trim, side) {
            let height = f64::from(height);
            let look = Look::of(&trim, Some(side), [0, 0]);
            let outline = rectangle([left, right], [edge - height, edge]);
            // Its art starts at its upper edge.
            self.upright(look, &trim, -edge, (side, over), &outline, &|_| shade)?;
        }
        Ok(())
    }

    fn mound(&mut self, mound: &MoundShape) -> Result<(), Error> {
        let steps = usize::from(mound.steps);
        let size = f64::from(mound.steps);
        let row = steps + 3;
        let height = |x: usize, y: usize| f64::from(mound.heights[y * row + x]);
        let repeat = mound.repeat.map(f64::from);
        // Where the tile's first corner is seen, within one repeat.
        let [[x_across, x_down], [y_across, y_down]] = self.step;
        let [tile_x, tile_y] = [self.tile[0], -self.tile[1] - 1.0];
        let seen = [
            (tile_x * x_across + tile_y * y_across).rem_euclid(repeat[0]),
            (tile_x * x_down + tile_y * y_down).rem_euclid(repeat[1]),
        ];
        // A slope over two squares, in heights a tile.
        let steep = f64::from(mound.relief) * size / (2.0 * self.side);
        let mesh = |index: u8| f64::from(index) / size;
        let point = |column: u8, line: u8| {
            let (x, y) = (mesh(column), mesh(line));
            let [i, j] = [column, line].map(usize::from);
            let up = height(i + 1, j + 1);
            Point {
                at: [x, y, up],
                uv: [
                    (seen[0] + x * x_across + y * y_across) / repeat[0],
                    (seen[1] + x * x_down + y * y_down - up) / repeat[1],
                ],
                normal: [
                    (height(i, j + 1) - height(i + 2, j + 1)) * steep,
                    (height(i + 1, j) - height(i + 1, j + 2)) * steep,
                    1.0,
                ],
                shade: mound
                    .shades
                    .get(j * (steps + 1) + i)
                    .map_or(1.0, |shade| f64::from(*shade)),
                foot: false,
            }
        };
        let look = Look::new(mound.art, [0, 0]);
        for line in 0..mound.steps {
            for column in 0..mound.steps {
                let mut points = [
                    point(column, line),
                    point(column + 1, line),
                    point(column + 1, line + 1),
                    point(column, line + 1),
                ];
                // Fold it down the steeper of its two diagonals.
                let drop = |a: usize, b: usize| (points[a].at[2] - points[b].at[2]).abs();
                if drop(0, 2) < drop(1, 3) {
                    points.rotate_left(1);
                }
                // A cut square is no longer folded there, so cut its halves.
                let whole = [0, 1].into_iter().all(|axis| {
                    let cell = |point: &Point| (point.uv[axis] + SLACK).floor();
                    let end = |point: &Point| (point.uv[axis] - SLACK).ceil() - 1.0;
                    let first = points.iter().map(cell).fold(f64::INFINITY, f64::min);
                    points.iter().all(|point| end(point) <= first)
                });
                if whole {
                    self.lay(look, &points)?;
                } else {
                    let [a, b, c, d] = points;
                    self.lay(look, &[a, b, c])?;
                    self.lay(look, &[a, c, d])?;
                }
            }
        }
        Ok(())
    }
}

/// The part of a side below its top edge and above its floor, each given at its
/// left and right end.
fn between(tops: [f64; 2], floors: [f64; 2]) -> Vec<[f64; 2]> {
    let [left, right] = [tops[0] - floors[0], tops[1] - floors[1]];
    if left <= 0.0 && right <= 0.0 {
        return Vec::new();
    }
    // Where the two edges cross, if they do.
    let along = left / (left - right);
    let cross = [along, tops[0] + (tops[1] - tops[0]) * along];
    if left < 0.0 {
        vec![cross, [1.0, tops[1]], [1.0, floors[1]]]
    } else if right < 0.0 {
        vec![[0.0, tops[0]], cross, [0.0, floors[0]]]
    } else {
        vec![
            [0.0, tops[0]],
            [1.0, tops[1]],
            [1.0, floors[1]],
            [0.0, floors[0]],
        ]
    }
}
