// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Quads made around their own object and placed for the camera, which a
//! retained world keeps between frames.
//!
//! A camera on a whole pixel moves all it sees by whole pixels, so nothing that
//! rounds to pixels rounds another way: a quad is the one made around its
//! object's tile, and a whole number of pixels. A new view makes its quads the
//! same way, so kept ones have the same bits.

use crate::{
    Camera, Draw, GroundPicture, HeightField, Lighting, Projection, Projector, Sight, SlopeLight,
    Stretch, WorldObject, WorldView, collapsed,
    large::Part,
    snap,
    storeys::{Edge, Rim},
    surfaces::SurfaceKey,
};
use std::{cell::RefCell, collections::BTreeMap, sync::Arc};
use tilewright_scene::{Quad, SemanticId};

/// How far from a whole pixel rounding may leave a camera on one that is near
/// the world's origin. Far from it, it may be more: see [`noise`].
const NOISE_PX: f64 = 1.0 / 1_048_576.0;
/// Where rounding leaves more than this, no camera counts as on a pixel.
const MOST_NOISE_PX: f64 = 1.0 / 1_024.0;
/// Most quads that a frame begins to keep; a draw far out of view counts as
/// one. Keeping one takes time too, so a world that is all new spreads that
/// over many frames, in which the others are made as if nothing were kept.
const MOST_NEW: usize = 256;
/// How many pixels around the view draws are made ahead, as far as
/// [`MOST_NEW`] allows.
const AHEAD_PX: f64 = 192.0;
/// How far around its footprint an object's quads depend on the ground.
const GROUND_REACH: i64 = 2;

#[cfg(test)]
thread_local! {
    /// Takes every camera to the nearest whole pixel, so that tests with any
    /// camera try kept quads.
    pub(crate) static ALL_WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Takes no camera for one on whole pixels.
    pub(crate) static NONE_WHOLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many draws kept worlds placed without making them.
    pub(crate) static PLACED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many draws were made, by kept worlds and new ones.
    pub(crate) static MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The corners of a quad, in pixels or, for water, in repeats of its waves.
pub(crate) type Corners = [[f64; 2]; 4];

/// What a [`Projector`] needs to make quads around an object.
#[derive(Clone, Debug, Default)]
pub(crate) struct Local {
    /// The whole pixel of the world that the object's quads count from.
    base: [f64; 2],
    /// What half of an odd view adds.
    middle: [f64; 2],
    /// Those of every quad that was made.
    pub corners: RefCell<Vec<Corners>>,
    /// Where on their tile the corners of every water quad lie.
    pub waters: RefCell<Vec<Corners>>,
}

impl Local {
    /// Where an object's quads place this point, by its axis and its place in
    /// unscaled world pixels.
    pub fn at(&self, axis: usize, world: f64, zoom: f64) -> f64 {
        world * zoom + self.middle[axis] - self.base[axis]
    }

    /// As [`Self::at`], but the same for all objects.
    pub fn anywhere(&self, axis: usize, world: f64, zoom: f64) -> f64 {
        world * zoom + self.middle[axis]
    }

    pub fn made(&self, corners: Corners) {
        self.corners.borrow_mut().push(corners);
    }

    pub fn made_water(&self, corners: Corners) {
        self.waters.borrow_mut().push(corners);
    }
}

/// What rounding may add to a camera's place on screen, in pixels, on its way
/// through tile coordinates.
fn noise(camera: &Camera) -> f64 {
    let tiles: f64 = camera.center.iter().map(|value| value.abs()).sum();
    let size = match camera.projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => tile_width.max(tile_height),
        Projection::TopDown { tile_size } => tile_size,
    };
    NOISE_PX + tiles * f64::from(size) * f64::from(camera.zoom) * 2.0 * f64::EPSILON
}

impl Camera {
    /// This camera with its centre moved to the nearest whole pixel of the
    /// screen, by half a pixel at most along each axis, but for rounding.
    ///
    /// Everything in a view then moves together, by whole pixels, and a
    /// [`RetainedWorld`](crate::RetainedWorld) keeps what it made for the frame
    /// before, which takes much less time than any other camera.
    ///
    /// Place whatever the camera follows, and all that lies over the view, such
    /// as names, from the centre this returns. Each object is put on a whole
    /// pixel by itself, so a figure at the centre from before the move lies up
    /// to half a pixel from the middle of the view, now on one side and now on
    /// the other, and jumps to and fro while the ground glides.
    ///
    /// A centre between two pixels always goes the same way, whatever rounding
    /// adds to it: a walk along a row of the screen stays on that row.
    ///
    /// It is one for this zoom and projection only. Beyond some billions of
    /// tiles from the origin, or some hundred millions with the largest tiles
    /// at the highest zoom, numbers are too coarse for that, and a view takes
    /// it as any other.
    #[must_use]
    pub fn on_whole_pixels(self) -> Self {
        let zoom = f64::from(self.zoom);
        let whole = |world: f64| snap(world * zoom) / zoom;
        let [u, v] = self.center;
        let center = match self.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => {
                let [half, tall] = [tile_width, tile_height].map(|size| f64::from(size) / 2.0);
                let [x, y] = [whole((u - v) * half) / half, whole((u + v) * tall) / tall];
                [f64::midpoint(x, y), (y - x) / 2.0]
            }
            Projection::TopDown { tile_size } => self
                .center
                .map(|at| whole(at * f64::from(tile_size)) / f64::from(tile_size)),
        };
        // Not for a camera that no view takes.
        let valid = center.iter().all(|value| value.is_finite());
        Self {
            center: if valid { center } else { self.center },
            ..self
        }
    }
}

/// What the kept quads were made with, besides the objects and the ground
/// around them.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    projection: Projection,
    zoom: f32,
    size: (u32, u32),
    stretch: Stretch,
    slope_light: SlopeLight,
    smooth_edges: bool,
    light: Option<(f32, bool)>,
}

impl Made {
    fn of(view: &WorldView) -> Self {
        let camera = view.camera;
        let light = |light: Lighting| (light.fade_height, light.facing);
        Self {
            projection: camera.projection,
            zoom: camera.zoom,
            size: (camera.width, camera.height),
            stretch: view.stretch,
            slope_light: view.slope_light,
            smooth_edges: view.smooth_edges,
            light: view.lighting.map(light),
        }
    }
}

/// Which draw of an object it is. As [`Part`], but names a floor by its
/// identity, which stays when other objects come and go.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Name {
    repeat: bool,
    part: Part,
    floor: Option<SemanticId>,
}

impl Name {
    /// That of a draw, which may show last pixels under `floor`.
    pub fn new(draw: &Draw, floor: Option<SemanticId>) -> Self {
        let part = match draw.part {
            Part::LastPixels(side, slot, _) => Part::LastPixels(side, slot, 0),
            part => part,
        };
        Self {
            repeat: draw.repeat,
            part,
            floor,
        }
    }
}

/// A floor that cuts an object, and where: see [`Edge`].
type Cutting = Option<(SemanticId, Rim)>;

/// The level of an object, as far as its quads follow from it. Levels come and
/// go with where a camera is; those that stay keep their quads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Storey {
    elevation: i32,
    /// Its place among the levels, by which light is found.
    place: usize,
    /// How high its walls reach; see [`crate::light::tall`].
    tall: f32,
}

impl Storey {
    pub fn of(view: &WorldView, projector: &Projector, level: i16) -> Self {
        let place = projector.levels.binary_search(&level).unwrap_or(0);
        let own = view.levels.get(&level);
        Self {
            elevation: own.map_or(0, |level| level.elevation),
            place,
            tall: projector.tall.get(place).copied().unwrap_or(0.0),
        }
    }
}

/// What the quads of a draw follow from, besides what [`Made`] holds.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cause {
    /// The frame of its animation.
    pub frame: usize,
    pub sight: Sight,
    storey: Storey,
    /// The floors that cut it.
    sides: Vec<Cutting>,
}

impl Cause {
    pub fn new<'a>(
        objects: &[&WorldObject],
        frame: usize,
        sight: Sight,
        storey: Storey,
        sides: impl Iterator<Item = &'a Option<Edge>>,
    ) -> Self {
        let cutting = |edge: &Option<Edge>| {
            edge.map(|(floor, rim)| (objects[floor as usize].semantic_id, rim))
        };
        Self {
            frame,
            sight,
            storey,
            sides: sides.map(cutting).collect(),
        }
    }
}

/// The quads of one draw, wherever the camera is.
#[derive(Clone, Debug)]
pub(crate) struct KeptDraw {
    pub name: Name,
    pub cause: Cause,
    /// What it counts towards the limits, if that was asked for.
    pub samples: Option<u64>,
    /// The box around it, from its base.
    bounds: [[f64; 2]; 2],
    base: [f64; 2],
    /// The last frame that asked for it.
    asked: u64,
    /// `None` while it is out of view.
    quads: Option<Quads>,
}

#[derive(Clone, Debug, Default)]
struct Quads {
    all: Vec<Quad>,
    corners: Vec<Corners>,
    waters: Vec<Corners>,
}

/// Where a box lies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Place {
    /// All of it in view.
    Inside,
    Edge,
    /// Out of view, but not far.
    Near,
    Far,
}

/// The draws of a world's last frames, by its objects.
#[derive(Clone, Debug, Default)]
pub(crate) struct Kept {
    made: Option<Made>,
    objects: Vec<Vec<KeptDraw>>,
    /// Counts the frames.
    frame: u64,
    /// How many quads the last frame had.
    pub in_view: usize,
    /// How many quads this frame may still begin to keep.
    room: usize,
}

impl Kept {
    /// Gets ready for a frame of a camera on a whole pixel, with this many
    /// objects.
    pub fn begin(&mut self, view: &WorldView, objects: usize) {
        let made = Some(Made::of(view));
        if self.made != made || self.objects.len() != objects {
            self.made = made;
            self.objects.clear();
            self.objects.resize_with(objects, Vec::new);
        }
        self.frame += 1;
        self.room = MOST_NEW;
    }

    /// Follows the objects from `before` to `after`, both by ascending
    /// identity: those that are still the same keep their draws.
    pub fn follow(&mut self, before: &[Arc<WorldObject>], after: &[Arc<WorldObject>]) {
        if before.is_empty() || self.objects.len() != before.len() {
            self.objects.clear();
            return;
        }
        let mut old = std::mem::take(&mut self.objects);
        let mut from = 0;
        self.objects = after
            .iter()
            .map(|object| {
                while before
                    .get(from)
                    .is_some_and(|known| known.semantic_id < object.semantic_id)
                {
                    from += 1;
                }
                match before.get(from) {
                    Some(known) if Arc::ptr_eq(known, object) => std::mem::take(&mut old[from]),
                    _ => Vec::new(),
                }
            })
            .collect();
    }

    /// Forgets the draws of these objects on ground that changed. `fields` are
    /// surfaces that were replaced: what they were and what they are.
    pub fn follow_ground<'a>(
        &mut self,
        fields: impl Iterator<Item = (SurfaceKey, &'a HeightField, &'a HeightField)>,
        objects: impl Iterator<Item = &'a WorldObject>,
    ) {
        if self.objects.is_empty() {
            return;
        }
        let changes: BTreeMap<_, _> = fields
            .map(|(key, before, after)| (key, Changes::between(before, after)))
            .filter(|(_, changes)| changes.any())
            .collect();
        if changes.is_empty() {
            return;
        }
        for (kept, object) in self.objects.iter_mut().zip(objects) {
            // Surfaces never join each other.
            let own = changes.get(&(object.level, object.surface));
            if own.is_some_and(|changes| changes.under(object)) {
                kept.clear();
            }
        }
    }

    /// Forgets the draws of these objects that show a picture that changed.
    pub fn follow_pictures<'a>(
        &mut self,
        before: &BTreeMap<u16, GroundPicture>,
        after: &BTreeMap<u16, GroundPicture>,
        objects: impl Iterator<Item = &'a WorldObject>,
    ) {
        for (kept, object) in self.objects.iter_mut().zip(objects) {
            let number = object.picture;
            if number.is_some_and(|number| before.get(&number) != after.get(&number)) {
                kept.clear();
            }
        }
    }

    /// The kept draw of this name, if it is still what the object draws.
    /// `counts` says that its samples have to be known.
    fn find(&mut self, object: usize, name: Name, cause: &Cause, counts: bool) -> Option<usize> {
        let draws = &mut self.objects[object];
        let place = draws.iter().position(|draw| draw.name == name)?;
        let same = draws[place].cause == *cause && (!counts || draws[place].samples.is_some());
        if same {
            draws[place].asked = self.frame;
        } else {
            draws.swap_remove(place);
        }
        same.then_some(place)
    }

    /// How many draws it knows, and how many quads it holds.
    #[cfg(test)]
    pub fn sizes(&self) -> [usize; 2] {
        let draws = || self.objects.iter().flatten();
        let held = draws().filter_map(|draw| draw.quads.as_ref());
        [draws().count(), held.map(|quads| quads.all.len()).sum()]
    }
}

/// Which tiles of a height field are not as they were.
struct Changes {
    first: [i64; 2],
    width: usize,
    tiles: Vec<bool>,
    /// The fields lie too far apart to compare.
    all: bool,
}

impl Changes {
    fn between(before: &HeightField, after: &HeightField) -> Self {
        let mut changes = Self {
            first: [0; 2],
            width: 0,
            tiles: Vec::new(),
            all: false,
        };
        if before == after {
            return changes;
        }
        let fields = [before, after];
        let end = |field: &HeightField, axis: usize| {
            field.origin[axis].saturating_add(i64::from([field.width, field.height][axis]))
        };
        let first = [0, 1].map(|axis| before.origin[axis].min(after.origin[axis]));
        let size = [0, 1].map(|axis| {
            let end = end(before, axis).max(end(after, axis));
            usize::try_from(end.saturating_sub(first[axis])).unwrap_or(usize::MAX)
        });
        let cells = size[0].saturating_mul(size[1]);
        let most: usize = fields.iter().map(|field| field.heights.len()).sum();
        if cells > most.saturating_mul(4) {
            changes.all = true;
            return changes;
        }
        changes.first = first;
        changes.width = size[0];
        changes.tiles = (0..cells)
            .map(|cell| {
                #[allow(clippy::cast_possible_wrap)]
                let [x, y] = [cell % size[0], cell / size[0]].map(|at| at as i64);
                // Outside a field is not the same as a hole in it.
                let [was, is] = fields.map(|field| {
                    let place = field.index(first[0] + x, first[1] + y)?;
                    field.heights.get(place)
                });
                was != is
            })
            .collect();
        changes
    }

    fn any(&self) -> bool {
        self.all || self.tiles.contains(&true)
    }

    /// Whether the ground changed that an object's quads depend on.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn under(&self, object: &WorldObject) -> bool {
        if self.all {
            return true;
        }
        if self.width == 0 {
            return false;
        }
        let size = [self.width, self.tiles.len() / self.width];
        let size = size.map(|size| i64::try_from(size).unwrap_or(i64::MAX));
        let [across, down] = [0, 1].map(|axis| {
            let first = object.tile[axis] - GROUND_REACH - self.first[axis];
            let end = first + i64::from(object.footprint[axis]) + 2 * GROUND_REACH;
            let inside = |at: i64| at.clamp(0, size[axis]) as usize;
            inside(first)..inside(end)
        });
        across.start < across.end
            && down
                .into_iter()
                .any(|row| self.tiles[row * self.width..][across.clone()].contains(&true))
    }
}

fn bounds(corners: &[Corners]) -> [[f64; 2]; 2] {
    let start = [[f64::INFINITY; 2], [f64::NEG_INFINITY; 2]];
    corners.iter().flatten().fold(start, |[low, high], point| {
        [
            [low[0].min(point[0]), low[1].min(point[1])],
            [high[0].max(point[0]), high[1].max(point[1])],
        ]
    })
}

impl Projector {
    /// The whole pixel of the world in the view's top left corner, if the
    /// camera lies on whole pixels.
    pub(crate) fn whole_pixels(&self, camera: &Camera) -> Option<[f64; 2]> {
        let noise = noise(camera);
        let most = noise <= MOST_NOISE_PX;
        #[cfg(test)]
        let most = most && !NONE_WHOLE.get();
        #[cfg(test)]
        let noise = if ALL_WHOLE.get() { 1.0 } else { noise };
        let at = self.camera_world.map(|value| value * self.zoom);
        let whole = at.map(f64::round);
        let on = most && (0..2).all(|axis| (at[axis] - whole[axis]).abs() <= noise);
        on.then(|| std::array::from_fn(|axis| whole[axis] - self.half_viewport[axis].floor()))
    }

    /// This projector, to make quads around their objects with.
    pub(crate) fn around_objects(&self) -> Self {
        let local = Local {
            middle: self.half_viewport.map(f64::fract),
            ..Local::default()
        };
        Self {
            local: Some(local),
            ..self.clone()
        }
    }

    /// Makes quads around this object from now on, if it makes them so.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn go_to(&mut self, object: &WorldObject) {
        let [x, y] = object.tile.map(|value| value as f64);
        let base = self
            .world(x, y, 0.0)
            .map(|value| (value * self.zoom).floor());
        if let Some(local) = &mut self.local {
            self.light_origin = object.tile;
            local.base = base;
            local.corners.get_mut().clear();
            local.waters.get_mut().clear();
        }
    }

    /// Where a box lies in the view once it is moved by `shift`.
    fn place_of(&self, [low, high]: [[f64; 2]; 2], shift: [f64; 2]) -> Place {
        let within = |margin: f64| {
            (0..2).all(|axis| {
                high[axis] + shift[axis] >= -margin
                    && low[axis] + shift[axis] <= self.viewport[axis] + margin
            })
        };
        let inside = (0..2).all(|axis| {
            low[axis] + shift[axis] >= 1.0 && high[axis] + shift[axis] <= self.viewport[axis] - 1.0
        });
        // Positions round to `f32`, and so may reach the edge from beside it.
        if inside {
            Place::Inside
        } else if within(1.0) {
            Place::Edge
        } else if within(AHEAD_PX) {
            Place::Near
        } else {
            Place::Far
        }
    }

    /// Sets what follows from the clock in kept quads: how far water has run
    /// and how bright a glow is.
    fn tell_time(
        &self,
        object: &WorldObject,
        sight: Sight,
        waters: &[Corners],
        quads: &mut [Quad],
    ) {
        if let Some(water) = object.water {
            let quads = quads.iter_mut().filter_map(|quad| quad.water.as_mut());
            for (shown, at) in quads.zip(waters) {
                *shown = self.water(object, water, *at);
            }
        }
        if let Some(glow) = object.glow.filter(|glow| glow.pulse_millis > 0) {
            for shown in quads.iter_mut().filter_map(|quad| quad.glow.as_mut()) {
                shown.color[3] = self.glow_alpha(object, glow, sight);
            }
        }
    }

    /// Moves the last quads, those with these `corners`, which were made
    /// around `object`, to where the camera sees them, and drops those out of
    /// view.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn place(
        &self,
        object: &WorldObject,
        corners: &[Corners],
        shift: [f64; 2],
        inside: bool,
        painter_order: u32,
        quads: &mut Vec<Quad>,
    ) {
        let first = quads.len() - corners.len();
        let tiles = [0, 1].map(|axis| object.tile[axis] - self.light_origin[axis]);
        let mut end = first;
        for (index, corners) in corners.iter().enumerate() {
            // Quads are large, so each is changed where it is.
            let quad = &mut quads[first + index];
            quad.positions =
                corners.map(|point| [(point[0] + shift[0]) as f32, (point[1] + shift[1]) as f32]);
            if (!inside && !self.visible(quad)) || collapsed(quad) {
                continue;
            }
            quad.painter_order = painter_order;
            quad.sampling = self.sampling;
            if let Some(light) = &mut quad.light {
                for axis in 0..2 {
                    for side in [axis, axis + 2] {
                        let tile = i64::from(light.tiles[side]) + tiles[axis];
                        light.tiles[side] = tile.clamp(0, i64::from(u16::MAX)) as u16;
                    }
                    for at in &mut light.at {
                        at[axis] = (f64::from(at[axis]) + tiles[axis] as f64)
                            .clamp(-65_536.0, 65_536.0) as f32;
                    }
                }
            }
            if end != first + index {
                quads[end] = quads[first + index];
            }
            end += 1;
        }
        quads.truncate(end);
    }
}

/// Which draw to show: the object by its place in the view, what its quads
/// follow from and whether its samples have to be known.
pub(crate) struct Wanted<'a> {
    pub index: usize,
    pub object: &'a WorldObject,
    pub name: Name,
    pub cause: Cause,
    pub counts: bool,
    pub painter_order: u32,
}

/// Shows a draw for a camera whose view starts at the whole pixel `corner`:
/// a kept one, or one that `make` adds around its object to the quads it is
/// given, before it says what that counts. Returns the samples if they are
/// known.
#[allow(clippy::too_many_arguments)]
pub(crate) fn show<E>(
    mut kept: Option<&mut Kept>,
    camera: &Projector,
    around: &mut Projector,
    corner: [f64; 2],
    wanted: Wanted<'_>,
    quads: &mut Vec<Quad>,
    make: impl FnOnce(&Projector, &mut Vec<Quad>) -> Result<Option<u64>, E>,
) -> Result<Option<u64>, E> {
    let Wanted {
        index,
        object,
        name,
        cause,
        counts,
        painter_order,
    } = wanted;
    let shift = |base: [f64; 2]| std::array::from_fn(|axis| base[axis] - corner[axis]);
    let first = quads.len();
    if let Some(kept) = &mut kept
        && let Some(found) = kept.find(index, name, &cause, counts)
    {
        let room = kept.room;
        let draw = &mut kept.objects[index][found];
        let place = camera.place_of(draw.bounds, shift(draw.base));
        let ahead = place == Place::Near && room > 0 && draw.quads.is_none();
        if place == Place::Far {
            // Not to hold all that a long walk has passed.
            draw.quads = None;
        }
        if place == Place::Far || (place == Place::Near && !ahead) {
            #[cfg(test)]
            PLACED.set(PLACED.get() + 1);
            return Ok(draw.samples);
        }
        if let Some(held) = &draw.quads {
            #[cfg(test)]
            PLACED.set(PLACED.get() + 1);
            quads.extend_from_slice(&held.all);
            camera.tell_time(object, draw.cause.sight, &held.waters, &mut quads[first..]);
            let inside = place == Place::Inside;
            camera.place(
                object,
                &held.corners,
                shift(draw.base),
                inside,
                painter_order,
                quads,
            );
            return Ok(draw.samples);
        }
    }
    #[cfg(test)]
    MADE.set(MADE.get() + 1);
    around.go_to(object);
    let samples = make(around, quads)?;
    let Some(local) = &mut around.local else {
        return Ok(samples);
    };
    let (corners, waters) = (local.corners.get_mut(), local.waters.get_mut());
    let bounds = bounds(corners);
    let place = camera.place_of(bounds, shift(local.base));
    if let Some(kept) = kept
        && kept.room > 0
    {
        // One that is far out of view is known by where it lies.
        let near = place != Place::Far;
        let new = if near { corners.len().max(1) } else { 1 };
        kept.room = kept.room.saturating_sub(new);
        let held = near.then(|| Quads {
            all: quads[first..].to_vec(),
            corners: corners.clone(),
            waters: waters.clone(),
        });
        let draws = &mut kept.objects[index];
        let known = draws.iter().position(|draw| draw.name == name);
        let samples = samples.or_else(|| known.and_then(|known| draws[known].samples));
        let draw = KeptDraw {
            name,
            cause,
            samples,
            bounds,
            base: local.base,
            asked: kept.frame,
            quads: held,
        };
        if let Some(known) = known {
            draws[known] = draw;
        } else {
            // Those under floors that went are not asked for any more.
            draws.retain(|draw| draw.asked + 1 >= kept.frame);
            // Most objects have a single draw.
            draws.reserve_exact(1);
            draws.push(draw);
        }
    }
    let inside = place == Place::Inside;
    camera.place(
        object,
        corners,
        shift(local.base),
        inside,
        painter_order,
        quads,
    );
    Ok(samples)
}
