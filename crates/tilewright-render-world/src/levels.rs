// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Levels above and below a world's base level, and what the viewer may see
//! of them: cutaways and fog.

use crate::{
    Anchor, Error, GroundKey, HeightField, MAXIMUM_HEIGHT_FIELD_CELLS, MAXIMUM_SURFACES,
    WorldObject, WorldView, coordinate, unit,
};

/// A storey above (positive) or below (negative) the base level 0, whose
/// heights are [`WorldView::heights`] and whose elevation is 0.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Level {
    /// Height units added to everything on the level. It never falls from
    /// one level to the next one up.
    pub elevation: i32,
    /// The level's own terrain, relative to `elevation`.
    pub heights: HeightField,
}

/// Opens up whatever covers one tile, so the viewer sees what is under it.
///
/// Objects on higher levels, and [`WorldObject::overhead`] objects, cover
/// the levels below them. If any ground or overhead object covers the focus
/// tile, the whole connected surface it belongs to is cut away, on every
/// level it spans, together with the other covering objects on it or on the
/// tiles around it, such as the walls at its edge. Surfaces connect through
/// tiles that share a side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cutaway {
    pub tile: [i64; 2],
    pub level: i16,
    /// How much of the cut-away objects still shows; 0 hides them. They
    /// cannot be picked either way.
    pub opacity: f32,
}

/// What the viewer knows of a tile.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Visibility {
    /// Never seen: objects there are not drawn.
    Unseen,
    /// Seen before: objects there draw in the view's [`FogStyle`].
    Remembered,
    #[default]
    Visible,
}

/// What the viewer knows of a rectangle of one level's tiles. Tiles outside
/// it are visible. An object takes the visibility of its front tile.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FogField {
    pub origin: [i64; 2],
    pub width: u32,
    pub height: u32,
    /// Row-major.
    pub tiles: Vec<Visibility>,
}

impl FogField {
    #[must_use]
    pub fn get(&self, tile: [i64; 2]) -> Visibility {
        let axis = |index: usize, size: u32| {
            tile[index]
                .checked_sub(self.origin[index])
                .filter(|offset| (0..i64::from(size)).contains(offset))
                .and_then(|offset| usize::try_from(offset).ok())
        };
        axis(0, self.width)
            .zip(axis(1, self.height))
            .and_then(|(x, y)| self.tiles.get(y * self.width as usize + x))
            .copied()
            .unwrap_or_default()
    }
}

/// How remembered tiles look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogStyle {
    /// Multiplies the objects' tint.
    pub tint: [f32; 3],
    /// The least greyscale objects have.
    pub grayscale: f32,
}

impl Default for FogStyle {
    fn default() -> Self {
        Self {
            tint: [0.5, 0.5, 0.55],
            grayscale: 0.6,
        }
    }
}

pub(crate) fn cells_ok(
    origin: [i64; 2],
    width: u32,
    height: u32,
    cells: usize,
) -> Result<(), Error> {
    if !usize::try_from(u64::from(width) * u64::from(height)).is_ok_and(|count| count == cells)
        || !origin.into_iter().all(coordinate)
    {
        return Err(Error::InvalidValue);
    }
    if cells > MAXIMUM_HEIGHT_FIELD_CELLS {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    Ok(())
}

/// Checks a height field's shape, size and origin.
pub(crate) fn heights_ok(field: &HeightField) -> Result<(), Error> {
    cells_ok(field.origin, field.width, field.height, field.heights.len())
}

/// Checks the levels and surfaces, whose total cells are bounded together.
pub(crate) fn levels_ok(view: &WorldView) -> Result<(), Error> {
    if view.surfaces.len() > MAXIMUM_SURFACES {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    if view.surfaces.keys().any(|(_, surface)| *surface == 0) {
        return Err(Error::InvalidValue);
    }
    let mut cells = 0;
    let levels = view.levels.values().map(|level| &level.heights);
    let surfaces = view.surfaces.values().map(|heights| &**heights);
    for heights in [&view.heights].into_iter().chain(levels).chain(surfaces) {
        heights_ok(heights)?;
        cells += heights.heights.len();
        if cells > MAXIMUM_HEIGHT_FIELD_CELLS {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
    }
    if view.levels.len() >= MAXIMUM_LEVELS {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    let below = view.levels.range(..0).map(|(_, level)| level.elevation);
    let above = view.levels.range(1..).map(|(_, level)| level.elevation);
    let rising = below
        .chain([0])
        .chain(above)
        .try_fold(i32::MIN, |last, elevation| {
            (elevation >= last).then_some(elevation)
        });
    if view.levels.contains_key(&0) || rising.is_none() {
        return Err(Error::InvalidValue);
    }
    Ok(())
}

/// Checks the cutaway and fog, which change neither the draw order nor what
/// a view may cost.
pub(crate) fn sight_ok(view: &WorldView) -> Result<(), Error> {
    let mut cells = 0;
    for fog in view.fog.values() {
        cells_ok(fog.origin, fog.width, fog.height, fog.tiles.len())?;
        cells += fog.tiles.len();
        if cells > MAXIMUM_HEIGHT_FIELD_CELLS {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
    }
    let valid = unit(&view.fog_style.tint)
        && unit(&[view.fog_style.grayscale])
        && view.cutaway.is_none_or(|cutaway| {
            cutaway.tile.into_iter().all(coordinate) && unit(&[cutaway.opacity])
        });
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidValue)
    }
}

/// Most levels a view may have, the base level included.
pub const MAXIMUM_LEVELS: usize = 64;

/// Most tiles the objects a cutaway may open can cover together (512 × 512),
/// so moving it stays quick.
pub const MAXIMUM_CUTAWAY_TILES: u64 = 1 << 18;

/// The tiles an object stands on or covers.
pub(crate) fn tiles(object: &WorldObject) -> impl Iterator<Item = [i64; 2]> + '_ {
    let [x, y] = object.tile;
    (0..i64::from(object.footprint[1])).flat_map(move |down| {
        (0..i64::from(object.footprint[0])).map(move |right| [x + right, y + down])
    })
}

/// Which objects `view.cutaway` cuts away, or nothing if it cuts none.
///
/// If nothing covers the tile, one look at each object finds that out.
/// Otherwise each covering object's tiles are listed once and sorted, so the
/// work is O(t log t) for t tiles, whatever the coordinates.
///
/// # Errors
/// Returns a limit error if the covering objects' footprints hold more than
/// [`MAXIMUM_CUTAWAY_TILES`] tiles together.
pub(crate) fn cut_away(view: &WorldView, objects: &[&WorldObject]) -> Result<Vec<bool>, Error> {
    let Some(cutaway) = view.cutaway else {
        return Ok(Vec::new());
    };
    let covers = |object: &WorldObject| {
        object.level > cutaway.level || (object.overhead && object.level == cutaway.level)
    };
    let is_surface = |object: &WorldObject| object.overhead || object.anchor == Anchor::Ground;
    let is_over = |object: &WorldObject| {
        [0, 1].into_iter().all(|axis| {
            let offset = cutaway.tile[axis] - object.tile[axis];
            (0..i64::from(object.footprint[axis])).contains(&offset)
        })
    };
    if !objects
        .iter()
        .any(|object| covers(object) && is_surface(object) && is_over(object))
    {
        return Ok(Vec::new());
    }
    let mut area = 0_u64;
    // The shape `GroundMarks` sorts, so the two share one sort's code.
    let key = |[x, y]: [i64; 2]| -> (GroundKey, u32) { (((0, x), y, 0), 0) };
    let mut surface = Vec::new();
    for object in objects.iter().filter(|object| covers(object)) {
        area += u64::from(object.footprint[0]) * u64::from(object.footprint[1]);
        if area > MAXIMUM_CUTAWAY_TILES {
            return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
        }
        if is_surface(object) {
            surface.extend(tiles(object).map(key));
        }
    }
    surface.sort_unstable();
    surface.dedup();
    let Ok(start) = surface.binary_search(&key(cutaway.tile)) else {
        return Ok(Vec::new());
    };
    let mut reached = vec![false; surface.len()];
    reached[start] = true;
    let mut open = vec![start];
    while let Some(index) = open.pop() {
        let (((_, x), y, _), _) = surface[index];
        for next in [[x - 1, y], [x + 1, y], [x, y - 1], [x, y + 1]] {
            if let Ok(next) = surface.binary_search(&key(next))
                && !std::mem::replace(&mut reached[next], true)
            {
                open.push(next);
            }
        }
    }
    let on = |tile: [i64; 2]| {
        surface
            .binary_search(&key(tile))
            .is_ok_and(|index| reached[index])
    };
    let beside = |[x, y]: [i64; 2]| (-1..=1).any(|dy| (-1..=1).any(|dx| on([x + dx, y + dy])));
    Ok(objects
        .iter()
        .map(|object| {
            covers(object)
                && if is_surface(object) {
                    tiles(object).any(on)
                } else {
                    tiles(object).any(beside)
                }
        })
        .collect())
}
