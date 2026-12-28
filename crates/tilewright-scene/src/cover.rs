// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What lies on ground, roofs and wall tops, such as snow, ash or sand.

use crate::{Error, LIGHT_SQUARE, LightField, MAXIMUM_LIGHT_LEVELS, QuadLight};
use std::sync::Arc;

/// Areas a scene tells apart, each with an amount of its own.
pub const COVER_AREAS: usize = 8;

/// Most kinds of surface a scene may have.
pub const MAXIMUM_COVER_KINDS: usize = 15;

/// Most layers [`CoverLand`] may have: two for each level of light, but as many
/// as a [`QuadCover`] can name.
pub const MAXIMUM_COVER_LAYERS: u32 = MAXIMUM_LIGHT_LEVELS * 2;

/// Most tiles of [`CoverLand`], over all its layers.
pub const MAXIMUM_COVER_TILES: usize = 1 << 20;

/// What the three shares of a [`CoverKind`] add up to. A surface that holds all
/// that falls on it is closed at the latest when more than this lies there, of 255.
pub const COVER_CLOSED: u8 = 178;

/// Steps a pixel has in [`SceneCover::cell`].
pub const COVER_CELL_STEPS: u32 = 256;

/// The largest [`SceneCover::cell`]: 64 pixels.
pub const MAXIMUM_COVER_CELL: u32 = 64 * COVER_CELL_STEPS;

/// The farthest [`SceneCover::corner`] may lie from 0 along each axis.
pub const MAXIMUM_COVER_CORNER: i32 = 1 << 22;

/// What lies on the scene's surfaces: how much, where, and what it looks like.
///
/// Amounts, shares and tones are whole numbers, and nothing here knows a clock.
/// A scene says how much lies now, and the same scene always looks the same.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneCover {
    /// Where it lies. More of it needs only other [`Self::amounts`], so scenes
    /// can share the land.
    pub land: Arc<CoverLand>,
    /// How much lies in each area.
    pub amounts: [CoverAmount; COVER_AREAS],
    /// The kinds of surface that [`QuadCover::kind`] names by their place, at
    /// most [`MAXIMUM_COVER_KINDS`].
    pub kinds: Vec<CoverKind>,
    pub look: CoverLook,
    /// The world's whole pixel in the viewport's top left corner, at most
    /// [`MAXIMUM_COVER_CORNER`] from 0. The pattern lies fast on the world if
    /// this moves as the art does, so the camera must stand on whole pixels.
    pub corner: [i32; 2],
    /// The side of the squares that are covered as one, in
    /// [`COVER_CELL_STEPS`] of a pixel: the size of an art pixel looks best. At
    /// least one pixel and at most [`MAXIMUM_COVER_CELL`].
    ///
    /// The pattern repeats after 512 squares. That is twice as many whole pixels
    /// as this number, so a corner may leave out any multiple of them.
    pub cell: u32,
}

/// How much lies in an area, from 0 to 255: less in the open, more where it
/// gathers, as [`CoverTile::place`] says. Raising both lets it close from there
/// towards the open.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CoverAmount {
    /// Where the place is 0.
    pub least: u8,
    /// Where the place is 255.
    pub most: u8,
}

/// The colours of what lies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoverLook {
    /// Where little lies over the ground, such as at the edges of what lies.
    pub rim: [u8; 3],
    /// Everywhere else.
    pub body: [u8; 3],
    /// Where much lies.
    pub deep: [u8; 3],
    /// What [`Self::body`] turns into where it is trodden, as
    /// [`CoverKind::trodden`] says. The other two change as much.
    pub pressed: [u8; 3],
}

impl Default for CoverLook {
    /// Snow.
    fn default() -> Self {
        Self {
            rim: [198, 207, 219],
            body: [211, 218, 228],
            deep: [220, 226, 235],
            pressed: [176, 176, 178],
        }
    }
}

/// How a kind of surface is covered.
///
/// Each point of a surface has a threshold, the sum of three parts: soft
/// patches, the joints of the art, and a fine grain. What lies covers the point
/// if there is more of it. The shares say how much each part counts, and must
/// add up to [`COVER_CLOSED`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoverKind {
    /// How much of what lies stays on it: 255 for all. With less it is covered
    /// later and never as thick. It never closes if this is not above the highest
    /// threshold of its points: [`COVER_CLOSED`] without joints, and less with them
    /// if no point of the art fills as late as can be.
    pub holds: u8,
    /// What fills first.
    pub joints: CoverJoints,
    pub patch_share: u8,
    /// 0 with [`CoverJoints::None`].
    pub joint_share: u8,
    pub grain_share: u8,
    /// How much must lie over a point's threshold before it loses the
    /// [`CoverLook::rim`], which makes edges look soft. 0 has none.
    pub soft: u8,
    /// How trodden what lies there is: 0 for not at all, 255 for the colour
    /// [`CoverLook::pressed`].
    pub trodden: u8,
}

impl CoverKind {
    /// Whether its shares add up, and it has none of joints without any.
    #[must_use]
    pub fn valid(&self) -> bool {
        let shares = [self.patch_share, self.joint_share, self.grain_share];
        shares.into_iter().map(u32::from).sum::<u32>() == u32::from(COVER_CLOSED)
            && (self.joints != CoverJoints::None || self.joint_share == 0)
    }
}

/// What a surface's art says about where cover lies first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoverJoints {
    /// Nothing, for sand and other art without joints.
    None,
    /// The darker a texel, the sooner it is covered.
    Dark,
    /// The dark rows that run across the art, such as those between rows of roof
    /// tiles, but not the short lines between the tiles of a row.
    Rows,
}

/// How much lies where: layers of tiles, as large as the scene's
/// [`LightField`] and from the same first corner.
///
/// Two surfaces over one tile, such as a floor and the deck or roof above it,
/// need two layers.
///
/// Lands share the squares of tiles that are the same, so one that is like
/// another but for a few squares costs little to make, to keep and to draw. Two
/// lands are equal if their tiles are, wherever they lie.
#[derive(Clone, Debug)]
pub struct CoverLand {
    size: [u32; 2],
    layers: u32,
    place: [i64; 2],
    /// Per layer, its squares row by row, on whole squares from the origin of
    /// `place`; `None` where nothing can lie.
    squares: Vec<Option<CoverSquare>>,
}

const SQUARE: usize = LIGHT_SQUARE as usize;

/// What [`LIGHT_SQUARE`] × [`LIGHT_SQUARE`] tiles of a [`CoverLand`] say, row by
/// row.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CoverSquare(Arc<[CoverTile; SQUARE * SQUARE]>);

impl CoverSquare {
    /// `None` if a tile names an area that does not exist.
    #[must_use]
    pub fn new(tiles: [CoverTile; SQUARE * SQUARE]) -> Option<Self> {
        let areas = tiles.iter().flat_map(|tile| tile.areas);
        let valid = areas
            .into_iter()
            .all(|area| usize::from(area) < COVER_AREAS);
        valid.then(|| Self(Arc::new(tiles)))
    }

    #[must_use]
    pub fn tiles(&self) -> &[CoverTile; SQUARE * SQUARE] {
        &self.0
    }

    /// Whether both are one that lands share, which is known at a glance.
    #[must_use]
    pub fn shared(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Each corner's number blends across the tile. Corners run from the tile's
/// first one along x: (x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1).
/// Neighbours only meet if they give their common corners the same numbers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CoverTile {
    /// The two areas whose amounts mix here, below [`COVER_AREAS`].
    pub areas: [u8; 2],
    /// The second one's part at each corner, from 0 to 255.
    pub second: [u8; 4],
    /// Where each corner lies between the least amount of its areas, at 0, and
    /// the most, at 255: beside walls more gathers than amid a street.
    pub place: [u8; 4],
    /// How far each corner lies under open sky, from 0 to 255.
    pub open: [u8; 4],
}

impl CoverLand {
    /// Layers of `width` × `height` tiles, row by row.
    ///
    /// # Errors
    /// Returns [`Error::LimitExceeded`] past [`MAXIMUM_COVER_LAYERS`] or
    /// [`MAXIMUM_COVER_TILES`], and [`Error::InvalidValue`] for an empty size, a
    /// number of tiles that does not match it or an area that does not exist.
    pub fn new(width: u32, height: u32, layers: u32, tiles: &[CoverTile]) -> Result<Self, Error> {
        let mut land = Self::bare([width, height], layers, [0; 2])?;
        let [across, down] = [width, height].map(|side| side as usize);
        if tiles.len() != across * down * layers as usize {
            return Err(Error::InvalidValue);
        }
        let [columns, rows] = land.squares_across().map(|side| side as usize);
        for (index, square) in land.squares.iter_mut().enumerate() {
            let [left, top] = [index % columns, index / columns % rows].map(|at| at * SQUARE);
            let first = index / (columns * rows) * down;
            let mut own = [CoverTile::default(); SQUARE * SQUARE];
            for (place, own) in own.iter_mut().enumerate() {
                let [x, y] = [left + place % SQUARE, top + place / SQUARE];
                if x < across && y < down {
                    *own = tiles[(first + y) * across + x];
                }
            }
            *square = Some(CoverSquare::new(own).ok_or(Error::InvalidValue)?);
        }
        Ok(land)
    }

    /// Land of `size` tiles, the first of them `place`, made of squares: per
    /// layer those that its tiles lie on, row by row, or `None` where nothing can
    /// lie. A square begins at every multiple of [`LIGHT_SQUARE`] tiles from tile
    /// 0, so those at the edges may reach past the land.
    ///
    /// # Errors
    /// As [`Self::new`].
    pub fn from_squares(
        size: [u32; 2],
        layers: u32,
        place: [i64; 2],
        squares: Vec<Option<CoverSquare>>,
    ) -> Result<Self, Error> {
        let land = Self::bare(size, layers, place)?;
        if squares.len() != land.squares.len() {
            return Err(Error::InvalidValue);
        }
        Ok(Self { squares, ..land })
    }

    /// Land on which nothing can lie.
    fn bare(size: [u32; 2], layers: u32, place: [i64; 2]) -> Result<Self, Error> {
        if size.contains(&0) || layers == 0 {
            return Err(Error::InvalidValue);
        }
        let [width, height] = size.map(u64::from);
        width
            .checked_mul(height)
            .and_then(|count| count.checked_mul(u64::from(layers)))
            .and_then(|count| usize::try_from(count).ok())
            .filter(|count| layers <= MAXIMUM_COVER_LAYERS && *count <= MAXIMUM_COVER_TILES)
            .ok_or(Error::LimitExceeded)?;
        let mut land = Self {
            size,
            layers,
            place,
            squares: Vec::new(),
        };
        let [across, down] = land.squares_across().map(|side| side as usize);
        land.squares = vec![None; across * down * layers as usize];
        Ok(land)
    }

    /// Tiles along x and y.
    #[must_use]
    pub const fn size(&self) -> [u32; 2] {
        self.size
    }

    #[must_use]
    pub const fn layers(&self) -> u32 {
        self.layers
    }

    /// The first tile, in the tiles of the world that the land is a part of. As
    /// [`LightField::place`], it only says where squares are shared.
    #[must_use]
    pub const fn place(&self) -> [i64; 2] {
        self.place
    }

    /// Per layer, the squares its tiles lie on, as [`Self::from_squares`] takes
    /// them.
    #[must_use]
    pub fn squares(&self) -> &[Option<CoverSquare>] {
        &self.squares
    }

    /// How many squares lie along each side.
    #[must_use]
    pub fn squares_across(&self) -> [u32; 2] {
        let inset = self.inset();
        [0, 1].map(|axis| (inset[axis] + self.size[axis]).div_ceil(LIGHT_SQUARE))
    }

    /// The tiles of the first square before the land's first.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Below the divisor.
    fn inset(&self) -> [u32; 2] {
        self.place
            .map(|first| first.rem_euclid(i64::from(LIGHT_SQUARE)) as u32)
    }

    /// One tile; one of no area's for a place past the last.
    #[must_use]
    pub fn tile(&self, layer: u32, [x, y]: [u32; 2]) -> CoverTile {
        if layer >= self.layers || x >= self.size[0] || y >= self.size[1] {
            return CoverTile::default();
        }
        let ([left, top], [across, down]) = (self.inset(), self.squares_across());
        let [x, y] = [x + left, y + top];
        let square = (layer * down + y / LIGHT_SQUARE) * across + x / LIGHT_SQUARE;
        let own = y % LIGHT_SQUARE * LIGHT_SQUARE + x % LIGHT_SQUARE;
        self.squares[square as usize]
            .as_ref()
            .map_or_else(CoverTile::default, |square| square.0[own as usize])
    }
}

impl PartialEq for CoverLand {
    fn eq(&self, other: &Self) -> bool {
        let size = |land: &Self| (land.size, land.layers);
        let same = |pair: (&Option<CoverSquare>, &Option<CoverSquare>)| match pair {
            (Some(one), Some(other)) => one.shared(other),
            (one, other) => one.is_none() && other.is_none(),
        };
        let [width, height] = self.size;
        size(self) == size(other)
            && (self.inset() == other.inset() && self.squares.iter().zip(&other.squares).all(same)
                || (0..self.layers).all(|layer| {
                    let mut tiles = (0..height).flat_map(|y| (0..width).map(move |x| [x, y]));
                    tiles.all(|at| self.tile(layer, at) == other.tile(layer, at))
                }))
    }
}

impl Eq for CoverLand {}

impl SceneCover {
    /// `light` is the scene's.
    pub(crate) fn valid(&self, light: Option<&LightField>) -> bool {
        light.is_some_and(|field| field.size() == self.land.size)
            && self.kinds.len() <= MAXIMUM_COVER_KINDS
            && self.kinds.iter().all(CoverKind::valid)
            && (COVER_CELL_STEPS..=MAXIMUM_COVER_CELL).contains(&self.cell)
            && self
                .corner
                .iter()
                .all(|at| at.unsigned_abs() <= MAXIMUM_COVER_CORNER.unsigned_abs())
    }

    /// The kind and the layer that a quad's light names, if it names any.
    #[must_use]
    pub fn kind_of(&self, light: &QuadLight) -> Option<&CoverKind> {
        self.kinds.get(usize::from(light.cover.kind()?))
    }
}

/// Which way the patches of what lies run on a quad.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum CoverWay {
    /// As wide as high, for a view from straight above.
    #[default]
    Round,
    /// Twice as wide as high, for the ground of an isometric view.
    Flat,
    /// Along lines that rise 1 to the right for each 2, for slopes there that
    /// face the lower right.
    Rising,
    /// Along lines that fall 1 to the right for each 2, for slopes there that
    /// face the lower left.
    Falling,
}

/// What can lie on a quad that takes light. It is part of [`QuadLight`], whose
/// tiles say where the quad lies.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct QuadCover {
    layer: u8,
    /// Bits 0 to 3: the kind and 1, or 0 for no cover. Bits 4 and 5: the way.
    /// Bits 6 and 7: whether its own tile is the one before along x and y.
    packed: u8,
}

impl QuadCover {
    /// A quad on which nothing can lie, such as the front of a wall.
    pub const NONE: Self = Self {
        layer: 0,
        packed: 0,
    };

    /// A quad of a kind of surface, by its place in [`SceneCover::kinds`], that
    /// reads a layer of [`SceneCover::land`]. `None` from
    /// [`MAXIMUM_COVER_KINDS`] on.
    #[must_use]
    pub const fn new(kind: u8, layer: u8, way: CoverWay) -> Option<Self> {
        if kind as usize >= MAXIMUM_COVER_KINDS {
            return None;
        }
        Some(Self {
            layer,
            packed: (kind + 1) | (way as u8) << 4,
        })
    }

    /// The same for a quad that lies on the tile before
    /// [`QuadLight::tiles`], along x or y or both: a window sill takes the light
    /// in front of its wall, but what lies there is its own tile's. That tile must
    /// be in the light field too.
    #[must_use]
    pub const fn behind(self, [x, y]: [bool; 2]) -> Self {
        Self {
            packed: self.packed & 0x3f | (x as u8) << 6 | (y as u8) << 7,
            ..self
        }
    }

    /// The same on another layer.
    #[must_use]
    pub const fn on(self, layer: u8) -> Self {
        Self { layer, ..self }
    }

    /// Its place in [`SceneCover::kinds`], or `None` if nothing can lie here.
    #[must_use]
    pub const fn kind(self) -> Option<u8> {
        (self.packed & 15).checked_sub(1)
    }

    #[must_use]
    pub const fn layer(self) -> u8 {
        self.layer
    }

    #[must_use]
    pub const fn way(self) -> CoverWay {
        match self.packed >> 4 & 3 {
            0 => CoverWay::Round,
            1 => CoverWay::Flat,
            2 => CoverWay::Rising,
            _ => CoverWay::Falling,
        }
    }

    /// How many tiles before [`QuadLight::tiles`] it lies along x and y.
    #[must_use]
    pub fn back(self) -> [u16; 2] {
        [self.packed >> 6 & 1, self.packed >> 7].map(u16::from)
    }
}

impl QuadLight {
    /// Whether the quad's cover is one that `cover` has.
    pub(crate) fn cover_fits(&self, cover: Option<&SceneCover>) -> bool {
        let quad = self.cover;
        quad.kind().is_none()
            || cover.is_some_and(|cover| {
                cover.kind_of(self).is_some()
                    && u32::from(quad.layer()) < cover.land.layers
                    && quad.back()[0] <= self.tiles[0]
                    && quad.back()[1] <= self.tiles[1]
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Digest256, EdgeLine, Glow, Layer, LinePlace, Quad, QuadWater, ResourceId, Reveal, Sampling,
        SceneBundle, SceneLimits, SceneTables, SemanticId, Sprite, Viewport,
    };

    const SAND: CoverKind = CoverKind {
        holds: 255,
        joints: CoverJoints::None,
        patch_share: 100,
        joint_share: 0,
        grain_share: 78,
        soft: 0,
        trodden: 0,
    };

    fn land(width: u32, layers: u32) -> CoverLand {
        let tiles = vec![CoverTile::default(); (width * 2 * layers) as usize];
        CoverLand::new(width, 2, layers, &tiles).unwrap()
    }

    fn cover() -> SceneCover {
        SceneCover {
            land: Arc::new(land(3, 2)),
            amounts: [CoverAmount::default(); COVER_AREAS],
            kinds: vec![SAND; 2],
            look: CoverLook::default(),
            corner: [0; 2],
            cell: COVER_CELL_STEPS,
        }
    }

    fn quad(cover: QuadCover) -> Quad {
        Quad {
            light: Some(QuadLight {
                level: 0,
                tiles: [1, 1, 2, 2],
                at: [[1.0, 1.0, 0.0]; 4],
                cover,
            }),
            pickable: false,
            ..Quad::from(Sprite {
                semantic_id: SemanticId(1),
                resource_id: ResourceId(1),
                resource_revision: 1,
                resource_digest: Digest256([1; 32]),
                frame: None,
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
                depth: 0,
                painter_order: 0,
                color: [1.0; 4],
                sampling: Sampling::Nearest,
                layer: Layer::World,
            })
        }
    }

    fn scene(cover: Option<SceneCover>, quad: Quad) -> Result<SceneBundle, Error> {
        let viewport = Viewport {
            width: 4,
            height: 4,
            scale_milli: 1_000,
        };
        let light = LightField::new(3, 2, 1, 2, vec![[0; 4]; 48])?;
        let tables = SceneTables {
            light: Some(Arc::new(light)),
            cover: cover.map(Arc::new),
            lines: vec![EdgeLine {
                color: [1.0; 4],
                inner: [0.0; 4],
                step_uv: [0.1; 2],
                light: 0.0,
            }],
            ..SceneTables::default()
        };
        let limits = SceneLimits::default();
        SceneBundle::from_tables(1, 0, viewport, [0.0; 4], tables, [quad], limits)
    }

    #[test]
    fn a_quads_cover_says_what_it_was_made_of() {
        assert_eq!(std::mem::size_of::<QuadCover>(), 2);
        assert_eq!(std::mem::size_of::<QuadLight>(), 60);
        let none = QuadCover::NONE;
        assert_eq!((none.kind(), QuadCover::default()), (None, none));
        assert_eq!(QuadCover::new(15, 0, CoverWay::Flat), None);
        for kind in 0..15 {
            for way in [
                CoverWay::Round,
                CoverWay::Flat,
                CoverWay::Rising,
                CoverWay::Falling,
            ] {
                for back in [[false, false], [true, false], [false, true], [true, true]] {
                    let layer = kind * 17;
                    let quad = QuadCover::new(kind, layer, way).unwrap().behind(back);
                    assert_eq!((quad.kind(), quad.layer()), (Some(kind), layer));
                    assert_eq!((quad.way(), quad.back()), (way, back.map(u16::from)));
                    assert_eq!(quad.behind([false; 2]).back(), [0; 2]);
                }
            }
        }
    }

    #[test]
    fn cover_is_checked() {
        let named = |kind, layer| quad(QuadCover::new(kind, layer, CoverWay::Round).unwrap());
        let good = scene(Some(cover()), named(1, 1)).unwrap();
        assert_eq!(good.version(), 17);
        assert_eq!(**good.cover().unwrap(), cover());
        let check = |cover, quad| assert_eq!(scene(cover, quad).err(), Some(Error::InvalidValue));
        // Kinds, layers and tiles that are not there, or no cover at all.
        check(Some(cover()), named(2, 0));
        check(Some(cover()), named(0, 2));
        check(None, named(0, 0));
        let edge = |x, back| {
            let mut quad = quad(QuadCover::new(0, 0, CoverWay::Flat).unwrap().behind(back));
            quad.light.as_mut().unwrap().tiles = [x, 0, x + 1, 1];
            quad
        };
        assert!(scene(Some(cover()), edge(1, [true, false])).is_ok());
        check(Some(cover()), edge(0, [true, false]));
        check(Some(cover()), edge(1, [false, true]));
        // The last value of each range fits.
        let last = SceneCover {
            kinds: vec![SAND; 15],
            cell: 16_384,
            corner: [4_194_304, -4_194_304],
            ..cover()
        };
        assert!(scene(Some(last), named(14, 1)).is_ok());
        // Values outside their ranges, whether a quad uses them or not.
        let kinds = |change: fn(&mut CoverKind)| {
            let mut kind = SAND;
            change(&mut kind);
            vec![SAND, kind]
        };
        for change in [
            (|cover| cover.land = Arc::new(land(2, 2))) as fn(&mut SceneCover),
            |cover| {
                let tiles = vec![CoverTile::default(); 9];
                cover.land = Arc::new(CoverLand::new(3, 3, 1, &tiles).unwrap());
            },
            |cover| cover.kinds = vec![SAND; 16],
            |cover| cover.cell = 255,
            |cover| cover.cell = 16_385,
            |cover| cover.corner = [0, 4_194_305],
            |cover| cover.corner = [i32::MIN, 0],
        ] {
            let mut bad = cover();
            change(&mut bad);
            check(Some(bad), quad(QuadCover::NONE));
        }
        for bad in [
            kinds(|kind| kind.patch_share = 101),
            kinds(|kind| kind.grain_share = 77),
            kinds(|kind| (kind.patch_share, kind.joint_share) = (90, 10)),
        ] {
            let bad = SceneCover {
                kinds: bad,
                ..cover()
            };
            check(Some(bad), quad(QuadCover::NONE));
        }
        let rows = kinds(|kind| {
            (kind.patch_share, kind.joint_share) = (90, 10);
            kind.joints = CoverJoints::Rows;
        });
        let rows = SceneCover {
            kinds: rows,
            ..cover()
        };
        assert!(scene(Some(rows), quad(QuadCover::NONE)).is_ok());
    }

    /// What lies takes the shade of its surface but not the colour, so more than 1 of
    /// that has to be somewhere else than in the shade.
    #[test]
    fn colours_beyond_one_are_only_for_what_takes_light() {
        let kind = QuadCover::new(0, 0, CoverWay::Flat).unwrap();
        for (color, fits) in [
            ([2.0, 1.5, 0.0, 1.0], true),
            ([2.001, 1.0, 1.0, 1.0], false),
            ([1.0, -0.1, 1.0, 1.0], false),
            ([1.0, 1.0, f32::NAN, 1.0], false),
            ([1.0, 1.0, 1.0, 1.001], false),
        ] {
            for cover in [kind, QuadCover::NONE] {
                let lit = Quad {
                    color,
                    ..quad(cover)
                };
                let dark = Quad { light: None, ..lit };
                assert_eq!(scene(Some(self::cover()), lit).is_ok(), fits, "{color:?}");
                assert!(scene(Some(self::cover()), dark).is_err(), "{color:?}");
            }
        }
    }

    #[test]
    fn only_art_of_the_world_is_covered() {
        let glow = Glow {
            color: [1.0; 4],
            radius_uv: [0.0; 2],
        };
        let water = QuadWater {
            at: [[0.0; 2]; 4],
            time: 0.0,
            ripple: 0.0,
            glint: 0.0,
        };
        for change in [
            Box::new(|quad: &mut Quad| quad.spot = true) as Box<dyn Fn(&mut Quad)>,
            Box::new(|quad| quad.layer = Layer::Interface),
            Box::new(move |quad| quad.water = Some(water)),
            Box::new(|quad| {
                quad.reveal = Reveal::Copy;
                quad.line = LinePlace::new(0);
            }),
        ] {
            let kind = QuadCover::new(0, 0, CoverWay::Flat).unwrap();
            // Without a kind it does not matter what else the cover says.
            let behind = QuadCover::NONE.behind([true, false]);
            for (cover, fits) in [(QuadCover::NONE, true), (behind, true), (kind, false)] {
                let mut quad = quad(cover);
                change(&mut quad);
                let scene = scene(Some(self::cover()), quad);
                assert_eq!(scene.is_ok(), fits, "{quad:?}");
            }
        }
        let mut halo = quad(QuadCover::NONE);
        halo.glow = Some(glow);
        // Halos take no light, so they have no place for cover.
        assert!(scene(Some(cover()), halo).is_err());
    }

    #[test]
    fn land_is_checked() {
        let tile = CoverTile {
            areas: [7, 0],
            ..CoverTile::default()
        };
        let mut tiles = vec![CoverTile::default(); 12];
        tiles[2 * 3 + 5] = tile;
        let land = CoverLand::new(3, 2, 2, &tiles).unwrap();
        assert_eq!((land.size(), land.layers()), ([3, 2], 2));
        assert_eq!(land.tile(1, [2, 1]), tile);
        assert_eq!(land.tile(0, [2, 1]), CoverTile::default());
        for (layer, at) in [(2, [0, 0]), (0, [3, 0]), (0, [0, 2])] {
            assert_eq!(land.tile(layer, at), CoverTile::default());
        }
        let make =
            |width, height, layers, tiles: Vec<_>| CoverLand::new(width, height, layers, &tiles);
        assert_eq!(make(3, 2, 1, tiles.clone()), Err(Error::InvalidValue));
        assert_eq!(make(0, 2, 1, vec![]), Err(Error::InvalidValue));
        let most = vec![CoverTile::default(); 1 << 20];
        assert_eq!(make(4_096, 1, 256, most).unwrap().layers(), 256);
        assert_eq!(make(1, 1, 257, vec![]), Err(Error::LimitExceeded));
        assert_eq!(make(1_024, 1_025, 1, vec![]), Err(Error::LimitExceeded));
        assert_eq!(
            make(u32::MAX, u32::MAX, 2, vec![]),
            Err(Error::LimitExceeded)
        );
        tiles[0].areas[1] = 8;
        assert_eq!(make(3, 2, 2, tiles), Err(Error::InvalidValue));
    }
    /// Tiles of a land that say where they lie.
    #[test]
    fn squares_lie_on_whole_squares_of_the_world() {
        let own = |layer: u8, [x, y]: [i64; 2]| CoverTile {
            open: [layer, x.rem_euclid(251) as u8, y.rem_euclid(251) as u8, 1],
            ..CoverTile::default()
        };
        let make = |place: [i64; 2], size: [u32; 2]| {
            let first = place.map(|at| at.div_euclid(4));
            let last = [0, 1].map(|axis| (place[axis] + i64::from(size[axis]) - 1).div_euclid(4));
            let mut squares = Vec::new();
            for layer in 0..2 {
                for y in first[1]..=last[1] {
                    for x in first[0]..=last[0] {
                        let tiles = std::array::from_fn(|at| {
                            own(layer, [x * 4 + at as i64 % 4, y * 4 + at as i64 / 4])
                        });
                        let bare = layer == 1 && [x, y] == first;
                        squares.push((!bare).then(|| CoverSquare::new(tiles).unwrap()));
                    }
                }
            }
            CoverLand::from_squares(size, 2, place, squares)
        };
        for (place, size) in [([0, 0], [4, 4]), ([-3, 5], [9, 2]), ([7, -8], [1, 8])] {
            let land = make(place, size).unwrap();
            let mut tiles = Vec::new();
            for layer in 0..2 {
                for y in 0..size[1] {
                    for x in 0..size[0] {
                        let at = [place[0] + i64::from(x), place[1] + i64::from(y)];
                        let bare = layer == 1
                            && (0..2)
                                .all(|axis| at[axis].div_euclid(4) == place[axis].div_euclid(4));
                        let tile = if bare {
                            CoverTile::default()
                        } else {
                            own(layer, at)
                        };
                        assert_eq!(land.tile(layer.into(), [x, y]), tile, "{place:?}, {at:?}");
                        tiles.push(tile);
                    }
                }
            }
            // The same tiles make the same land, wherever it lies.
            let mut whole = CoverLand::new(size[0], size[1], 2, &tiles).unwrap();
            assert_eq!(whole, land);
            tiles.last_mut().unwrap().areas = [1, 0];
            whole = CoverLand::new(size[0], size[1], 2, &tiles).unwrap();
            assert_ne!(whole, land);
        }
        // The same squares, but not the same tiles of them.
        let squares = make([0, 0], [8, 4]).unwrap().squares()[..2].to_vec();
        let [first, next] =
            [0, 1].map(|x| CoverLand::from_squares([5, 1], 1, [x, 0], squares.clone()).unwrap());
        assert_ne!(first, next);
        assert_eq!(
            CoverLand::from_squares([5, 1], 1, [0, 0], vec![None]),
            Err(Error::InvalidValue)
        );
        let wrong = CoverTile {
            areas: [0, 8],
            ..CoverTile::default()
        };
        assert_eq!(CoverSquare::new([wrong; 16]), None);
    }
}
