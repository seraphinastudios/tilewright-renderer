// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where something can lie in a world, on its ground, roofs and walls, such as
//! snow, and how much of it lies now.

use crate::{
    Camera, Error, FogField, MAXIMUM_HEIGHT_FIELD_CELLS, Projector, Visibility, Wall, WallField,
    WorldObject, WorldView,
    levels::{MAXIMUM_LEVELS, cells_ok},
    light::{solid, storeys},
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{
    COVER_AREAS, COVER_CELL_STEPS, CoverAmount, CoverKind, CoverLand, CoverLook, CoverSquare,
    CoverTile, LIGHT_SQUARE, LightField, MAXIMUM_COVER_CELL, MAXIMUM_COVER_KINDS,
    MAXIMUM_COVER_LAYERS, Quad, QuadCover, QuadLight, SceneCover,
};

/// What lies on the ground and the roofs of a world, such as snow, ash or sand: how much, and
/// how it looks. [`WorldView::land`] says where it can lie, and
/// [`WorldObject::cover`] on what.
///
/// Growing it changes only [`Self::amounts`], and that costs next to nothing.
///
/// The pattern lies fast on the world if the camera stands on whole pixels, so
/// use [`Camera::on_whole_pixels`]. Between them it is up to half a pixel off,
/// and trembles while the camera moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    /// How much lies now in each area that [`LandTile::areas`] names.
    pub amounts: [CoverAmount; COVER_AREAS],
    /// The kinds of surface that [`WorldObject::cover`] names by their place, at
    /// most [`MAXIMUM_COVER_KINDS`].
    pub kinds: Vec<CoverKind>,
    pub look: CoverLook,
}

impl Cover {
    /// Whether it has the kind that an object names, if that names one.
    pub(crate) fn has(&self, object: &WorldObject) -> bool {
        object
            .cover
            .is_none_or(|kind| usize::from(kind) < self.kinds.len())
    }
}

/// Tiles along a side of a square.
const SIDE: i64 = LIGHT_SQUARE as i64;
const ALONG: usize = LIGHT_SQUARE as usize;
const TILES: usize = (LIGHT_SQUARE * LIGHT_SQUARE) as usize;

/// What the viewer has been told of a tile that something can lie on.
///
/// Say of a tile only what follows from what the viewer has been told. The
/// numbers of a tile that they see must not depend on a room that they have not
/// seen.
///
/// Corners run from the tile's first one along x: (x, y), (x + 1, y),
/// (x + 1, y + 1), (x, y + 1). Neighbours only meet if they give their common
/// corners the same numbers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LandTile {
    /// How far the sky reaches the level's own ground, from 0, under a roof, to
    /// 255. It blends from tile to tile, but not through walls. The top of a wall
    /// lies as openly as the less open tile beside it.
    pub open: u8,
    /// The same for what lies above that: roofs, which are
    /// [`WorldObject::overhead`], and further surfaces of the level, such as a
    /// bridge. It blends whatever walls there are below.
    pub open_above: u8,
    /// The two areas whose amounts mix here, below 8.
    pub areas: [u8; 2],
    /// The second one's part at each corner, from 0 to 255.
    pub second: [u8; 4],
    /// Where each corner of the level's own ground lies between the least amount
    /// of its areas, at 0, and the most, at 255: beside walls more gathers than
    /// amid a street.
    pub place: [u8; 4],
    /// The same for what lies above that.
    pub place_above: [u8; 4],
}

/// A rectangle of tiles.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileRect {
    pub origin: [i64; 2],
    pub width: u32,
    pub height: u32,
}

impl TileRect {
    /// The tile after its last along x and y.
    fn end(&self) -> [i64; 2] {
        [
            self.origin[0].saturating_add(self.width.into()),
            self.origin[1].saturating_add(self.height.into()),
        ]
    }

    fn holds(&self, tile: [i64; 2]) -> bool {
        let end = self.end();
        (0..2).all(|axis| (self.origin[axis]..end[axis]).contains(&tile[axis]))
    }

    fn within(&self, other: &Self) -> bool {
        let (end, other_end) = (self.end(), other.end());
        self.width == 0
            || self.height == 0
            || (0..2)
                .all(|axis| other.origin[axis] <= self.origin[axis] && end[axis] <= other_end[axis])
    }

    fn valid(&self) -> Result<(), Error> {
        let cells = u64::from(self.width) * u64::from(self.height);
        cells_ok(
            self.origin,
            self.width,
            self.height,
            usize::try_from(cells).unwrap_or(usize::MAX),
        )
    }

    /// The first square with any of its tiles, and how many there are along each
    /// side.
    fn squares(&self) -> ([i64; 2], [usize; 2]) {
        let first = self.origin.map(|side| side.div_euclid(SIDE));
        if self.width == 0 || self.height == 0 {
            return (first, [0; 2]);
        }
        let end = self.end();
        let across = [0, 1].map(|axis| {
            usize::try_from((end[axis] - 1).div_euclid(SIDE) - first[axis] + 1).unwrap_or(0)
        });
        (first, across)
    }
}

/// Some tiles, by their place in a square, row by row.
type Tiles = [Option<LandTile>; TILES];

/// The tile at a place of a square.
#[allow(clippy::cast_possible_wrap)] // Within a square.
fn tile_of(square: [i64; 2], place: usize) -> [i64; 2] {
    let place = place as i64;
    [
        square[0] * SIDE + place % SIDE,
        square[1] * SIDE + place / SIDE,
    ]
}

/// Where a square lies among those from a first one on.
fn index_of(square: [i64; 2], first: [i64; 2], across: [usize; 2]) -> Option<usize> {
    let [x, y] = [0, 1].map(|axis| usize::try_from(square[axis] - first[axis]).ok());
    let (x, y) = x.zip(y)?;
    (x < across[0] && y < across[1]).then_some(y * across[0] + x)
}

/// The squares from a first one on, row by row.
#[allow(clippy::cast_possible_wrap)] // Within a field.
fn squares_from(first: [i64; 2], across: [usize; 2]) -> impl Iterator<Item = [i64; 2]> {
    let [columns, rows] = across.map(|side| side as i64);
    (0..rows).flat_map(move |y| (0..columns).map(move |x| [first[0] + x, first[1] + y]))
}

/// The land of a rectangle of one level's tiles. Nothing lies outside it, nor on
/// tiles that are `None`: those that the viewer knows nothing of. Tiles beside
/// them look as if they were not there.
///
/// Copies share what they have in common, so one that is like another but for a
/// few tiles costs little.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LandField {
    area: TileRect,
    /// The squares of the area, row by row; `None` for one without any tile.
    squares: Vec<Option<Arc<Tiles>>>,
}

impl LandField {
    /// Land with these tiles, row by row.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a number of tiles that does not match
    /// the area, an area too far from the origin and a tile with an
    /// [area](LandTile::areas) that does not exist, and [`Error::Scene`] for more
    /// than [`MAXIMUM_HEIGHT_FIELD_CELLS`] tiles.
    pub fn new(area: TileRect, tiles: &[Option<LandTile>]) -> Result<Self, Error> {
        cells_ok(area.origin, area.width, area.height, tiles.len())?;
        let mut areas = tiles.iter().flatten().flat_map(|tile| tile.areas);
        if !areas.all(|area| usize::from(area) < COVER_AREAS) {
            return Err(Error::InvalidValue);
        }
        let get = |tile: [i64; 2]| {
            let [x, y] = [0, 1].map(|axis| tile[axis] - area.origin[axis]);
            let place = usize::try_from(y * i64::from(area.width) + x).ok()?;
            tiles.get(place).copied().flatten()
        };
        let (first, across) = area.squares();
        let squares = squares_from(first, across).map(|square| {
            let own: Tiles = std::array::from_fn(|place| {
                let tile = tile_of(square, place);
                area.holds(tile).then(|| get(tile)).flatten()
            });
            own.iter().any(Option::is_some).then(|| Arc::new(own))
        });
        Ok(Self {
            area,
            squares: squares.collect(),
        })
    }

    /// Its tiles.
    #[must_use]
    pub const fn area(&self) -> TileRect {
        self.area
    }

    /// What it says of a tile.
    #[must_use]
    pub fn get(&self, tile: [i64; 2]) -> Option<LandTile> {
        let own = self.square(tile.map(|side| side.div_euclid(SIDE)))?;
        let [x, y] = tile.map(|side| side.rem_euclid(SIDE));
        own[usize::try_from(y * SIDE + x).ok()?]
    }

    fn square(&self, square: [i64; 2]) -> Option<&Arc<Tiles>> {
        let (first, across) = self.area.squares();
        self.squares.get(index_of(square, first, across)?)?.as_ref()
    }

    /// This land on another area, with the tiles of `part` over it. What lies
    /// outside the area is forgotten, and what comes to it is `None`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for an area too far from the origin and for
    /// a part that is not within it, and [`Error::Scene`] for more than
    /// [`MAXIMUM_HEIGHT_FIELD_CELLS`] tiles.
    pub fn with(&self, area: TileRect, part: &Self) -> Result<Self, Error> {
        area.valid()?;
        if !part.area.within(&area) {
            return Err(Error::InvalidValue);
        }
        let (first, across) = area.squares();
        let (part_first, part_across) = part.area.squares();
        let squares = squares_from(first, across).map(|square| {
            let old = self.square(square);
            let ends = [tile_of(square, 0), tile_of(square, TILES - 1)];
            let cut = old.is_some() && !ends.into_iter().all(|tile| area.holds(tile));
            let over = index_of(square, part_first, part_across).is_some();
            if !cut && !over {
                return old.cloned();
            }
            let new = part.square(square);
            let own: Tiles = std::array::from_fn(|place| {
                let tile = tile_of(square, place);
                if over && part.area.holds(tile) {
                    new.and_then(|new| new[place])
                } else if area.holds(tile) {
                    old.and_then(|old| old[place])
                } else {
                    None
                }
            });
            own.iter().any(Option::is_some).then(|| Arc::new(own))
        });
        Ok(Self {
            area,
            squares: squares.collect(),
        })
    }
}

/// A part of a level's land, for a [`WorldUpdate`](crate::WorldUpdate), so that a
/// walk can send each edge that comes in. Besides its tiles it takes a little for
/// each square of 4 × 4 tiles of the land, so keep lands about as large as what is
/// in view.
#[derive(Clone, Debug, PartialEq)]
pub struct LandPart {
    /// A level that has land.
    pub level: i16,
    /// All tiles of the level's land from now on, as in [`LandField::with`]: what
    /// it says of those stays, and the others are forgotten.
    pub area: TileRect,
    /// The tiles that are new, within `area`.
    pub tiles: LandField,
}

/// Lays parts over the land of the levels, one after another.
pub(crate) fn laid(
    land: &mut BTreeMap<i16, Arc<LandField>>,
    parts: &[LandPart],
) -> Result<(), Error> {
    for part in parts {
        let own = land.get_mut(&part.level).ok_or(Error::InvalidValue)?;
        *own = Arc::new(own.with(part.area, &part.tiles)?);
    }
    Ok(())
}

/// Checks a view's cover, but for the kinds that its objects name.
pub(crate) fn land_ok(view: &WorldView) -> Result<(), Error> {
    let tiles = |land: &Arc<LandField>| u64::from(land.area.width) * u64::from(land.area.height);
    let all: u64 = view.land.values().map(tiles).sum();
    if all > MAXIMUM_HEIGHT_FIELD_CELLS as u64 {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    // Also those of ground that is not in view.
    let kinds_ok = view.cover.as_ref().is_none_or(|cover| {
        cover.kinds.len() <= MAXIMUM_COVER_KINDS && cover.kinds.iter().all(CoverKind::valid)
    });
    kinds_ok.then_some(()).ok_or(Error::InvalidValue)
}

/// Whether the view's cover has all kinds that objects name. Without cover they
/// name nothing.
pub(crate) fn kinds_ok(view: &WorldView, objects: &[&WorldObject]) -> bool {
    let cover = view.cover.as_ref();
    cover.is_none_or(|cover| objects.iter().all(|object| cover.has(object)))
}

/// What a world keeps of its land between frames. It only saves work.
#[derive(Clone, Debug, Default)]
pub(crate) struct LandCache {
    last: Option<Last>,
}

#[derive(Clone, Debug)]
struct Last {
    /// The levels, and what their layers follow from.
    levels: Vec<(i16, Inputs)>,
    first: [i64; 2],
    across: [usize; 2],
    land: Arc<CoverLand>,
}

/// The layers of a level's land, from its first one on. Quads name one of these
/// until [`name_layers`] knows where each level's begin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(crate) enum LandLayer {
    /// The level's own ground.
    Ground,
    /// What lies above that.
    Above,
    /// Tops of walls on the side of their tile at y + 1, and of posts at its
    /// corner. A level has this layer and the next only while tops are in view.
    SouthTop,
    /// Tops of walls at x + 1.
    EastTop,
}

/// The layers of a level without tops of walls, and of one with them.
const LAYERS: [usize; 2] = [2, 4];

// There is room for all levels of a view.
const _: () = assert!(MAXIMUM_LEVELS * LAYERS[1] <= MAXIMUM_COVER_LAYERS as usize);

#[derive(Clone, Debug)]
struct Inputs {
    /// Whether there are layers for tops of walls.
    tops: bool,
    land: Arc<LandField>,
    fog: Option<Arc<FogField>>,
    walls: Option<Arc<WallField>>,
}

impl Inputs {
    fn layers(&self) -> usize {
        LAYERS[usize::from(self.tops)]
    }

    /// Whether nothing changed, as far as that is seen at a glance.
    fn same(&self, other: &Self) -> bool {
        fn same<T>(one: Option<&Arc<T>>, other: Option<&Arc<T>>) -> bool {
            match (one, other) {
                (Some(one), Some(other)) => Arc::ptr_eq(one, other),
                (one, other) => one.is_none() && other.is_none(),
            }
        }
        self.tops == other.tops
            && Arc::ptr_eq(&self.land, &other.land)
            && same(self.fog.as_ref(), other.fog.as_ref())
            && same(self.walls.as_ref(), other.walls.as_ref())
    }
}

#[cfg(test)]
thread_local! {
    /// Squares of land worked out, for tests.
    pub(crate) static SQUARES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Points the quads on which something can lie at the layers of the land. Until
/// then theirs is a [`LandLayer`]. Returns the levels that have any, and whether
/// each has layers for tops of walls.
#[allow(clippy::cast_possible_truncation)] // At most as many as a land may have.
pub(crate) fn name_layers(view: &WorldView, quads: &mut [Quad]) -> Vec<(i16, bool)> {
    if view.cover.is_none() {
        return Vec::new();
    }
    let storeys = storeys(view);
    let storey = |light: &QuadLight| usize::from(light.level / 3);
    let top = |cover: QuadCover| cover.layer() >= LandLayer::SouthTop as u8;
    // For each level, whether it has any such quads, and tops of walls.
    let mut there = vec![[false; 2]; storeys.len()];
    let covered = quads.iter().filter_map(|quad| quad.light.as_ref());
    for light in covered.filter(|light| light.cover.kind().is_some()) {
        let there = &mut there[storey(light)];
        *there = [true, there[1] || top(light.cover)];
    }
    let mut levels = Vec::new();
    let mut next = 0;
    let layers: Vec<Option<u8>> = storeys
        .iter()
        .zip(there)
        .map(|((level, _), [there, tops])| {
            (there && view.land.contains_key(level)).then(|| {
                levels.push((*level, tops));
                let first = next;
                next += LAYERS[usize::from(tops)];
                first as u8
            })
        })
        .collect();
    for light in quads.iter_mut().filter_map(|quad| quad.light.as_mut()) {
        if light.cover.kind().is_some() {
            light.cover = layers[storey(light)].map_or(QuadCover::NONE, |first| {
                light.cover.on(first + light.cover.layer())
            });
        }
    }
    levels
}

/// What lies in a scene with this light, on the levels that its quads name.
pub(crate) fn scene_cover(
    view: &WorldView,
    projector: &Projector,
    levels: Vec<(i16, bool)>,
    light: Option<&LightField>,
    cache: &mut LandCache,
) -> Result<Option<Arc<SceneCover>>, Error> {
    let (Some(cover), Some(light)) = (&view.cover, light) else {
        cache.last = None;
        return Ok(None);
    };
    if levels.is_empty() {
        cache.last = None;
        return Ok(None);
    }
    let inputs = |(level, tops): (i16, bool)| {
        let inputs = Inputs {
            tops,
            land: Arc::clone(&view.land[&level]),
            fog: view.fog.get(&level).cloned(),
            walls: view.walls.get(&level).cloned(),
        };
        (level, inputs)
    };
    let levels = levels.into_iter().map(inputs).collect();
    let land = land(levels, light, cache).map_err(Error::Scene)?;
    let cell = cell(&view.camera);
    Ok(Some(Arc::new(SceneCover {
        land,
        amounts: cover.amounts,
        kinds: cover.kinds.clone(),
        look: cover.look,
        corner: projector.cover_corner(cell),
        cell,
    })))
}

/// The side of an art pixel, but at least one of the screen's.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Held to its range.
fn cell(camera: &Camera) -> u32 {
    let side = f64::from(camera.zoom) * f64::from(COVER_CELL_STEPS);
    side.round()
        .clamp(f64::from(COVER_CELL_STEPS), f64::from(MAXIMUM_COVER_CELL)) as u32
}

impl Projector {
    /// The whole pixel of the world nearest to the view's top left corner, less
    /// whole repeats of the pattern.
    #[allow(clippy::cast_possible_truncation)] // Below two cells.
    fn cover_corner(&self, cell: u32) -> [i32; 2] {
        [0, 1].map(|axis| {
            let at = (self.camera_world[axis] * self.zoom).round();
            (at - self.half_viewport[axis].floor()).rem_euclid(f64::from(cell) * 2.0) as i32
        })
    }
}

/// The land under a light field: the layers of each of these levels.
fn land(
    levels: Vec<(i16, Inputs)>,
    light: &LightField,
    cache: &mut LandCache,
) -> Result<Arc<CoverLand>, tilewright_scene::Error> {
    let area = TileRect {
        origin: light.place(),
        width: light.size()[0],
        height: light.size()[1],
    };
    let (first, across) = area.squares();
    let last = cache.last.take();
    if let Some(last) = &last
        && (last.first, last.across) == (first, across)
        && last.land.place() == area.origin
        && last.land.size() == light.size()
        && last.levels.len() == levels.len()
        && last
            .levels
            .iter()
            .zip(&levels)
            .all(|(last, own)| last.0 == own.0 && last.1.same(&own.1))
    {
        let land = Arc::clone(&last.land);
        cache.last = Some(Last {
            levels,
            ..last.clone()
        });
        return Ok(land);
    }
    let count = across[0] * across[1];
    let layers: usize = levels.iter().map(|(_, inputs)| inputs.layers()).sum();
    let mut squares = Vec::with_capacity(layers * count);
    // Squares of a layer of the last land.
    let kept = |last: &Last, layer: usize, square: [i64; 2]| {
        let place = index_of(square, last.first, last.across)?;
        let squares = last.across[0] * last.across[1];
        Some(last.land.squares()[layer * squares + place].clone())
    };
    for (level, inputs) in &levels {
        let before = last.as_ref().and_then(|last| {
            let place = last.levels.iter().position(|(known, _)| known == level)?;
            let before = last.levels[..place].iter();
            let first: usize = before.map(|(_, inputs)| inputs.layers()).sum();
            Some((last, first, &last.levels[place].1))
        });
        let changed = before.map(|(.., before)| changes(before, inputs, first, across));
        let start = squares.len();
        squares.resize(start + inputs.layers() * count, None);
        for (index, square) in squares_from(first, across).enumerate() {
            // Those that the last land had, which may have been without tops.
            let mut old: [Option<Option<CoverSquare>>; LAYERS[1]] = [const { None }; LAYERS[1]];
            if let Some((last, first, before)) = before {
                for (layer, old) in old.iter_mut().enumerate().take(before.layers()) {
                    *old = kept(last, first + layer, square);
                }
            }
            let whole = old[..inputs.layers()].iter().all(Option::is_some);
            let fresh = !whole || changed.as_ref().is_none_or(|changed| changed[index]);
            let new = fresh.then(|| inputs.square(square));
            for (layer, old) in old.into_iter().enumerate().take(inputs.layers()) {
                squares[start + layer * count + index] = match (old, &new) {
                    // What changed may not show here.
                    (Some(old), Some(new)) if old == new[layer] => old,
                    (_, Some(new)) => new[layer].clone(),
                    (old, None) => old.flatten(),
                };
            }
        }
    }
    #[allow(clippy::cast_possible_truncation)] // As many as were named.
    let layers = layers as u32;
    let land = CoverLand::from_squares(light.size(), layers, light.place(), squares)?;
    // One that is as the last is known by its place in memory.
    let same = |last: &CoverLand| {
        let mut pairs = last.squares().iter().zip(land.squares());
        (last.place(), last.size(), last.layers()) == (land.place(), land.size(), land.layers())
            && pairs.all(|pair| match pair {
                (Some(one), Some(other)) => one.shared(other),
                (one, other) => one.is_none() && other.is_none(),
            })
    };
    let land = match last {
        Some(last) if same(&last.land) => last.land,
        _ => Arc::new(land),
    };
    cache.last = Some(Last {
        levels,
        first,
        across,
        land: Arc::clone(&land),
    });
    Ok(land)
}

/// The squares whose tiles may be others than before, because they or a tile
/// right beside them changed.
#[allow(clippy::cast_possible_truncation)] // Within a light field.
fn changes(before: &Inputs, after: &Inputs, first: [i64; 2], across: [usize; 2]) -> Vec<bool> {
    let mut changed = vec![false; across[0] * across[1]];
    let mut mark = |tile: [i64; 2]| {
        let [from, to] = [-1, 1].map(|by| tile.map(|side| (side + by).div_euclid(SIDE)));
        for y in from[1]..=to[1] {
            for x in from[0]..=to[0] {
                if let Some(index) = index_of([x, y], first, across) {
                    changed[index] = true;
                }
            }
        }
    };
    if !Arc::ptr_eq(&before.land, &after.land) {
        // With the squares around, whose tiles count for the first and last.
        let around = squares_from(first.map(|side| side - 1), across.map(|side| side + 2));
        for square in around {
            let [was, is] = [before, after].map(|inputs| inputs.land.square(square));
            let same = match (was, is) {
                (Some(was), Some(is)) => Arc::ptr_eq(was, is),
                (was, is) => was.is_none() && is.is_none(),
            };
            if same {
                continue;
            }
            for place in 0..TILES {
                if was.and_then(|was| was[place]) != is.and_then(|is| is[place]) {
                    mark(tile_of(square, place));
                }
            }
        }
    }
    let area = TileRect {
        origin: first.map(|side| side * SIDE - 1),
        width: across[0] as u32 * LIGHT_SQUARE + 2,
        height: across[1] as u32 * LIGHT_SQUARE + 2,
    };
    differing(
        area,
        &[before, after].map(|inputs| inputs.fog.as_deref().map(Rows::of_fog)),
        |tile| *tile == Visibility::Unseen,
        &mut mark,
    );
    differing(
        area,
        &[before, after].map(|inputs| inputs.walls.as_deref().map(Rows::of_walls)),
        |wall| (solid(*wall), wall.sides.map(|side| side == u8::MAX)),
        &mut mark,
    );
    changed
}

/// The tiles of a field that others are compared with.
struct Rows<'a, T> {
    area: TileRect,
    tiles: &'a [T],
}

impl<'a> Rows<'a, Visibility> {
    fn of_fog(field: &'a FogField) -> Self {
        let (origin, width, height) = (field.origin, field.width, field.height);
        Self {
            area: TileRect {
                origin,
                width,
                height,
            },
            tiles: &field.tiles,
        }
    }
}

impl<'a> Rows<'a, Wall> {
    fn of_walls(field: &'a WallField) -> Self {
        let (origin, width, height) = (field.origin, field.width, field.height);
        Self {
            area: TileRect {
                origin,
                width,
                height,
            },
            tiles: &field.tiles,
        }
    }
}

impl<T> Rows<'_, T> {
    fn row(&self, y: i64) -> &[T] {
        let width = self.area.width as usize;
        let row = y.checked_sub(self.area.origin[1]).map(usize::try_from);
        match row {
            Some(Ok(row)) if row < self.area.height as usize => &self.tiles[row * width..][..width],
            _ => &[],
        }
    }
}

/// Marks the tiles of an area of which two fields do not say the same, as far as
/// `what` they say counts. Tiles outside a field have the default.
fn differing<T: Default, W: PartialEq>(
    area: TileRect,
    fields: &[Option<Rows<'_, T>>; 2],
    what: impl Fn(&T) -> W,
    mut mark: impl FnMut([i64; 2]),
) {
    let [Some(before), Some(after)] = fields else {
        if fields.iter().any(Option::is_some) {
            let there = fields.iter().flatten().next();
            let none = Rows {
                area: TileRect::default(),
                tiles: &[],
            };
            if let Some(there) = there {
                compare(area, [there, &none], &what, &mut mark);
            }
        }
        return;
    };
    // Mostly the same field.
    if !std::ptr::eq(before.tiles, after.tiles) {
        compare(area, [before, after], &what, &mut mark);
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)] // Within a field.
fn compare<T: Default, W: PartialEq>(
    area: TileRect,
    fields: [&Rows<'_, T>; 2],
    what: &impl Fn(&T) -> W,
    mark: &mut impl FnMut([i64; 2]),
) {
    let [left, end] = [area.origin[0], area.end()[0]];
    for y in area.origin[1]..area.end()[1] {
        let rows = fields.map(|field| (field.area.origin[0], field.row(y)));
        // Where both have tiles, which is nearly everywhere, all are compared at
        // once.
        let from = rows[0].0.max(rows[1].0).max(left);
        let ends = rows.map(|(first, row)| first + row.len() as i64);
        let to = ends[0].min(ends[1]).min(end);
        let same = from < to && {
            let [one, other] = rows.map(|(first, row)| {
                #[allow(clippy::cast_sign_loss)] // From no less than its first.
                let [from, to] = [from, to].map(|at| (at - first) as usize);
                &row[from..to]
            });
            let pairs = one.iter().zip(other);
            pairs.fold(true, |same, (one, other)| same & (what(one) == what(other)))
        };
        let get = |field: usize, x: i64| {
            let (first, row) = rows[field];
            let place = usize::try_from(x - first).ok();
            place
                .and_then(|place| row.get(place))
                .map_or_else(|| what(&T::default()), what)
        };
        let mut look = |xs: std::ops::Range<i64>| {
            for x in xs {
                if get(0, x) != get(1, x) {
                    mark([x, y]);
                }
            }
        };
        if same {
            look(left..from);
            look(to..end);
        } else {
            look(left..end);
        }
    }
}

/// The tiles around those of a square, and those, row by row.
const REACH: usize = ALONG + 2;

/// The tiles around a point, clockwise from the one before it, by their places
/// in [`REACH`] from the first of them on.
const AROUND: [usize; 4] = [0, 1, REACH + 1, REACH];

impl Inputs {
    /// What the viewer has been told of the tiles from a square's first one on
    /// that they have seen, and the walls of those. All that the land takes from
    /// a tile comes from here.
    #[allow(clippy::cast_possible_wrap)] // Within a few tiles.
    fn known(
        &self,
        square: [i64; 2],
    ) -> ([Option<LandTile>; REACH * REACH], [Wall; REACH * REACH]) {
        let mut tiles = [None; REACH * REACH];
        let mut walls = [Wall::default(); REACH * REACH];
        let near: [_; 9] = std::array::from_fn(|place| {
            let by = [place % 3, place / 3].map(|side| side as i64 - 1);
            self.land.square([square[0] + by[0], square[1] + by[1]])
        });
        if near.iter().all(Option::is_none) {
            return (tiles, walls);
        }
        let first = tile_of(square, 0).map(|side| side - 1);
        for y in 0..REACH {
            // Counted from the first tile of the squares around.
            let down = y + ALONG - 1;
            let at = |x: usize| [first[0] + x as i64, first[1] + y as i64];
            for x in 0..REACH {
                let along = x + ALONG - 1;
                let own = near[down / ALONG * 3 + along / ALONG];
                let tile = own.and_then(|own| own[down % ALONG * ALONG + along % ALONG]);
                if tile.is_none() {
                    continue;
                }
                let unseen = |fog: &Arc<FogField>| fog.get(at(x)) == Visibility::Unseen;
                if self.fog.as_ref().is_some_and(unseen) {
                    continue;
                }
                let place = y * REACH + x;
                tiles[place] = tile;
                if let Some(field) = &self.walls {
                    walls[place] = field.get(at(x));
                }
            }
        }
        (tiles, walls)
    }

    /// A square of each [`LandLayer`], without those of tops if there are none.
    #[allow(clippy::too_many_lines)] // One point after another.
    fn square(&self, square: [i64; 2]) -> [Option<CoverSquare>; LAYERS[1]] {
        #[cfg(test)]
        SQUARES.set(SQUARES.get() + 1);
        let (tiles, walls) = self.known(square);
        if tiles.iter().all(Option::is_none) {
            return [const { None }; LAYERS[1]];
        }
        // Whether anything stands between a tile and the one a step on, across
        // its side.
        let walled = |from: usize, step: usize, side: usize| {
            let to = from + step;
            walls[from].sides[side] == u8::MAX
                || walls[to].sides[(side + 2) % 4] == u8::MAX
                || solid(walls[from])
                || solid(walls[to])
        };
        // Whether they open onto each other.
        let opens = |from: usize, step: usize, side: usize| {
            tiles[from].is_some() && tiles[from + step].is_some() && !walled(from, step, side)
        };
        let mut own = [CoverTile::default(); TILES];
        for (place, own) in own.iter_mut().enumerate() {
            if let Some(tile) = tiles[(place / ALONG + 1) * REACH + place % ALONG + 1] {
                own.areas = tile.areas;
                own.second = tile.second;
                own.place = tile.place;
            }
        }
        let mut above = own;
        for (place, above) in above.iter_mut().enumerate() {
            if let Some(tile) = tiles[(place / ALONG + 1) * REACH + place % ALONG + 1] {
                above.place = tile.place_above;
            }
        }
        let mut tops = [own; 2];
        // Each point, for all tiles around it at once.
        for point in 0..(ALONG + 1) * (ALONG + 1) {
            let [x, y] = [point % (ALONG + 1), point / (ALONG + 1)];
            let first = y * REACH + x;
            let around = AROUND.map(|by| tiles[first + by]);
            // Whether each opens onto the next.
            let onto = [
                opens(first, 1, 1),
                opens(first + 1, REACH, 2),
                opens(first + REACH, 1, 1),
                opens(first, REACH, 2),
            ];
            let all = mean(&around, [true; 4], |tile| tile.open_above);
            // Mostly all of them open onto each other.
            let whole = onto == [true; 4];
            let shared = mean(&around, [true; 4], |tile| tile.open);
            for (slot, tile) in around.iter().enumerate() {
                // Only those of the square itself.
                let [x, y] = [
                    x + usize::from(slot == 1 || slot == 2),
                    y + usize::from(slot > 1),
                ];
                if tile.is_none() || !(1..=ALONG).contains(&x) || !(1..=ALONG).contains(&y) {
                    continue;
                }
                let place = (y - 1) * ALONG + x - 1;
                // It is the tile's corner on the other side.
                let corner = (slot + 2) % 4;
                above[place].open[corner] = all;
                own[place].open[corner] = if whole {
                    shared
                } else {
                    mean(&around, reached(slot, onto), |tile| tile.open)
                };
                if !self.tops {
                    continue;
                }
                // The top of a wall lies as openly as the less open one of the
                // two tiles that it stands between, if both are known. Each
                // blends only with the next one along the wall: what comes in
                // by a door or a window does not reach up there.
                let blended = |slot: usize, next: usize, joined: bool| {
                    let mut within = [false; 4];
                    within[slot] = true;
                    within[next] |= joined;
                    around[slot].map(|_| mean(&around, within, |tile| tile.open))
                };
                let row = |slot: &usize| blended(*slot, slot ^ 1, onto[slot & 2]);
                let column = |slot: &usize| {
                    blended(
                        *slot,
                        3 - slot,
                        onto[if slot.is_multiple_of(3) { 3 } else { 1 }],
                    )
                };
                // The wall ends at this corner and at the one beside it on the
                // same side of the tile. The two others say the same.
                if slot < 2 {
                    // A post ends the walls of any tile around it.
                    let post = slot == 0 && !walled(first, 1, 1) && !walled(first, REACH, 2);
                    let slots: &[usize] = if post {
                        &[0, 1, 2, 3]
                    } else {
                        &[slot, 3 - slot]
                    };
                    let open = slots.iter().filter_map(row).min().unwrap_or(0);
                    tops[0][place].open[corner] = open;
                    tops[0][place].open[3 - corner] = open;
                }
                if slot.is_multiple_of(3) {
                    let open = [slot, slot ^ 1]
                        .iter()
                        .filter_map(column)
                        .min()
                        .unwrap_or(0);
                    tops[1][place].open[corner] = open;
                    tops[1][place].open[corner ^ 1] = open;
                }
            }
        }
        // Their areas were checked with the land.
        let [south, east] = tops;
        [own, above, south, east].map(|tiles| {
            let any = tiles.iter().any(|tile| tile.open != [0; 4]);
            any.then(|| CoverSquare::new(tiles)).flatten()
        })
    }
}

/// The tiles around a point that one of them opens onto, one after another.
fn reached(from: usize, onto: [bool; 4]) -> [bool; 4] {
    let mut within = [false; 4];
    within[from] = true;
    for by in 0..3 {
        let at = (from + by) % 4;
        if !onto[at] {
            break;
        }
        within[(at + 1) % 4] = true;
    }
    for by in 1..4 {
        let at = (from + 4 - by) % 4;
        if !onto[at] {
            break;
        }
        within[at] = true;
    }
    within
}

/// The mean of what the known ones of some tiles say.
fn mean(tiles: &[Option<LandTile>; 4], within: [bool; 4], open: impl Fn(&LandTile) -> u8) -> u8 {
    let (mut sum, mut count) = (0, 0_u32);
    for (tile, within) in tiles.iter().zip(within) {
        if let Some(tile) = tile.as_ref().filter(|_| within) {
            sum += u32::from(open(tile));
            count += 1;
        }
    }
    // Rounded, by numbers known ahead, which is quicker.
    let mean = match count {
        0 | 1 => sum,
        2 => sum.div_ceil(2),
        3 => (2 * sum + 3) / 6,
        _ => (sum + 2) / 4,
    };
    u8::try_from(mean).unwrap_or(u8::MAX)
}
