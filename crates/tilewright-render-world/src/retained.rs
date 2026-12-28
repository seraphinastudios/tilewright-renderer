// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A world kept between frames, so a frame costs only what changed.

use crate::differences::GroundChanges;
use crate::kept::Kept;
use crate::repair::{Moves, keeps_charge};
use crate::surfaces::lies;
use crate::{
    AmbientField, Anchor, Camera, Charges, Cover, Cutaway, EffectMove, EffectStyle, Error,
    FogField, FogStyle, GroundPicture, HeightField, LandCache, LandField, LandPart, Level, Light,
    LightCache, Lighting, Order, PlacedEffect, Projection, Projector, RoundFog, Sky, SlopeLight,
    Stretch, WallField, WorldObject, WorldView, camera_ok, cut_away, draw_order, effects_ok,
    emit_scene, land::laid, land_ok, levels::levels_ok, light_ok, object_ok, sight_ok,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};
use tilewright_scene::{Bloom, Grade, SceneBundle, SceneLimits, SemanticId};

/// Changes to a [`RetainedWorld`], applied together or not at all. Fields
/// left `None` keep their value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldUpdate {
    /// Forgets every object before `objects` applies.
    pub clear: bool,
    /// Per semantic ID, the object's new state, or `None` to remove it.
    /// Removing an object the world does not hold does nothing.
    pub objects: BTreeMap<SemanticId, Option<WorldObject>>,
    pub heights: Option<HeightField>,
    pub stretch: Option<Stretch>,
    pub ground_layer_ranks: Option<u16>,
    pub clear_color: Option<[f32; 4]>,
    /// Per level number, its new terrain, or `None` to remove it.
    pub levels: BTreeMap<i16, Option<Arc<Level>>>,
    /// Per level and number, the new heights of a further surface, or `None`
    /// to remove it.
    pub surfaces: BTreeMap<(i16, u16), Option<Arc<HeightField>>>,
    pub cut_at_floors: Option<bool>,
    /// The new cutaway; `Some(None)` closes it.
    pub cutaway: Option<Option<Cutaway>>,
    /// Per level number, its new fog, or `None` to see all of it.
    pub fog: BTreeMap<i16, Option<Arc<FogField>>>,
    pub fog_style: Option<FogStyle>,
    pub slope_light: Option<SlopeLight>,
    /// The new light; `Some(None)` turns it off.
    pub lighting: Option<Option<Lighting>>,
    /// The new sky; `Some(None)` takes it away.
    pub sky: Option<Option<Sky>>,
    /// The new bloom; `Some(None)` turns it off.
    pub bloom: Option<Option<Bloom>>,
    /// The new change of colour; `Some(None)` turns it off.
    pub grade: Option<Option<Grade>>,
    /// The new fog around a clearing; `Some(None)` turns it off.
    pub round_fog: Option<Option<RoundFog>>,
    /// Whether edges are smooth now; see [`WorldView::smooth_edges`].
    pub smooth_edges: Option<bool>,
    /// Per identity, the light's new state, or `None` to remove it.
    pub lights: BTreeMap<u32, Option<Light>>,
    /// Per level number, its new walls, or `None` for none.
    pub walls: BTreeMap<i16, Option<Arc<WallField>>>,
    /// Per level number, its new share of ambient light, or `None` for all
    /// of it.
    pub ambient: BTreeMap<i16, Option<Arc<AmbientField>>>,
    /// What lies on the ground now; `Some(None)` takes it all away.
    pub cover: Option<Option<Cover>>,
    /// Per level number, its new land, or `None` for none.
    pub land: BTreeMap<i16, Option<Arc<LandField>>>,
    /// Parts of land that lie over what the levels have, in this order. They
    /// come after `land`.
    pub land_parts: Vec<LandPart>,
    /// Per identity, the effect's new state, or `None` to remove it at once.
    pub effects: BTreeMap<u32, Option<Arc<PlacedEffect>>>,
    /// Per identity, where the effect goes at this frame's clock. Its flames
    /// stay behind. An effect the world does not hold stays away.
    pub effect_moves: BTreeMap<u32, EffectMove>,
    /// Per identity, the clock from which nothing more of the effect is born.
    /// What is there lives out, and then the world forgets the effect. This
    /// comes after `effects` and `effect_moves`.
    pub effect_ends: BTreeMap<u32, u64>,
    pub effect_style: Option<EffectStyle>,
    /// Per number, the new picture, or `None` to remove it. Ground that shows a
    /// replaced one shows the new one, without being sent again.
    pub ground_pictures: BTreeMap<u16, Option<GroundPicture>>,
}

impl WorldUpdate {
    /// Adds or replaces an object, by its semantic ID.
    pub fn put(&mut self, object: WorldObject) {
        self.objects.insert(object.semantic_id, Some(object));
    }

    /// Removes an object.
    pub fn remove(&mut self, id: SemanticId) {
        self.objects.insert(id, None);
    }
}

/// A tile of the ground, from [`RetainedWorld::ground_tile`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroundTile {
    pub tile: [i64; 2],
    pub level: i16,
    /// 0 for the level's own ground, or the number of a further surface.
    pub surface: u16,
}

/// Why a frame of a [`RetainedWorld`] was refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateError {
    /// This object is invalid on its own, or is stored under another ID.
    Object(SemanticId),
    /// The camera, clear colour, or the world as a whole is invalid.
    World(Error),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Object(id) => write!(formatter, "object {} is invalid", id.0),
            Self::World(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for UpdateError {}

/// A tile world kept between frames.
///
/// Each [`Self::frame`] applies one [`WorldUpdate`] and returns the scene
/// [`compile`](crate::compile) gives for [`Self::view`], bit for bit. When
/// nothing but the camera centre, the clock, the cutaway, the fog, the
/// round fog, the light, the bloom, the grade or the effects changed, the kept
/// draw order is reused and objects are only projected again. So it is however
/// many objects change only their looks, such as those that fade in, or are put
/// as they were. When objects come, go or move, or heights under them change,
/// it is repaired, unless that is more than half of them.
///
/// For a camera on whole pixels, see [`Camera::on_whole_pixels`], the quads of
/// what did not change are kept too and only placed again, which takes much
/// less time. This needs some memory: about 400 bytes for each quad in and near
/// the view, and about 270 for each draw of the world wherever it lies.
///
/// Objects draw as if listed by ascending semantic ID, so the scene depends
/// on what the world holds and never on the order of past updates.
#[derive(Clone, Debug)]
pub struct RetainedWorld {
    /// Everything but the objects; its own list stays empty.
    settings: WorldView,
    /// Sorted by semantic ID.
    objects: Vec<Arc<WorldObject>>,
    /// The last checked draw order, until a change invalidates it.
    order: Option<Order>,
    /// The objects the last frame's cutaway cut.
    cut: Vec<bool>,
    /// What cut and large art counts towards the limits.
    charges: Charges,
    /// Light worked out for earlier frames.
    light: LightCache,
    /// And land.
    land: LandCache,
    /// The quads of the last frame, around their objects.
    quads: Kept,
    /// Effects that go by themselves, and the clock from which they are over.
    leaving: BTreeMap<u32, u64>,
    limits: SceneLimits,
}

impl RetainedWorld {
    /// An empty world: no objects, flat terrain and a black background.
    #[must_use]
    pub fn new(camera: Camera, limits: SceneLimits) -> Self {
        Self {
            settings: WorldView {
                revision: 0,
                clock_millis: 0,
                camera,
                clear_color: [0.0, 0.0, 0.0, 1.0],
                heights: HeightField::empty(),
                stretch: Stretch::default(),
                ground_layer_ranks: 0,
                levels: BTreeMap::new(),
                surfaces: BTreeMap::new(),
                cut_at_floors: false,
                cutaway: None,
                fog: BTreeMap::new(),
                fog_style: FogStyle::default(),
                slope_light: crate::SlopeLight::default(),
                lighting: None,
                sky: None,
                bloom: None,
                grade: None,
                round_fog: None,
                smooth_edges: false,
                lights: BTreeMap::new(),
                walls: BTreeMap::new(),
                ambient: BTreeMap::new(),
                cover: None,
                land: BTreeMap::new(),
                effects: BTreeMap::new(),
                effect_style: EffectStyle::default(),
                ground_pictures: BTreeMap::new(),
                objects: Vec::new(),
            },
            objects: Vec::new(),
            order: None,
            cut: Vec::new(),
            charges: Charges::default(),
            light: LightCache::default(),
            land: LandCache::default(),
            quads: Kept::default(),
            leaving: BTreeMap::new(),
            limits,
        }
    }

    #[cfg(test)]
    pub(crate) fn charges(&self) -> &Charges {
        &self.charges
    }

    /// Forgets the land worked out so far.
    #[cfg(test)]
    pub(crate) fn land_forgotten(&mut self) {
        self.land = LandCache::default();
    }

    /// How many draws it keeps, and how many quads.
    #[cfg(test)]
    pub(crate) fn kept(&self) -> [usize; 2] {
        self.quads.sizes()
    }

    /// The number of objects held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// An object by its semantic ID.
    #[must_use]
    pub fn object(&self, id: SemanticId) -> Option<&WorldObject> {
        self.objects
            .binary_search_by_key(&id, |object| object.semantic_id)
            .ok()
            .map(|index| &*self.objects[index])
    }

    /// The world as a plain view of the last frame, with its objects in
    /// ascending semantic ID.
    #[must_use]
    pub fn view(&self) -> WorldView {
        WorldView {
            objects: self
                .objects
                .iter()
                .map(|object| WorldObject::clone(object))
                .collect(),
            ..self.settings.clone()
        }
    }

    /// The tile an object's ground art shows at a pixel of the last frame,
    /// counted from the frame's top left: the object's own, or the one of
    /// its footprint under the pixel. `None` if it is not ground, or if the
    /// cutaway cut it. Whether the art shows there at all is for the scene's
    /// quads to say; a point outside the art gives the nearest tile.
    #[must_use]
    pub fn ground_tile(&self, id: SemanticId, pixel: [u32; 2]) -> Option<GroundTile> {
        let index = self
            .objects
            .binary_search_by_key(&id, |object| object.semantic_id)
            .ok()?;
        let object = &self.objects[index];
        if object.anchor != Anchor::Ground || self.cut.get(index) == Some(&true) {
            return None;
        }
        let projector = Projector::new(&self.settings, self.limits);
        Some(GroundTile {
            tile: projector.tile_at(&self.settings, object, pixel),
            level: object.level,
            surface: object.surface,
        })
    }

    /// Applies `update` and compiles the world as `camera` sees it at
    /// `clock_millis`. Each successful frame has the next scene revision.
    ///
    /// # Errors
    /// Returns [`UpdateError::Object`] for a changed object that is invalid
    /// on its own, and [`UpdateError::World`] wherever
    /// [`compile`](crate::compile) refuses the whole view. The world then
    /// stays exactly as it was: the entire update is dropped.
    #[allow(clippy::too_many_lines)]
    pub fn frame(
        &mut self,
        mut update: WorldUpdate,
        camera: Camera,
        clock_millis: u64,
    ) -> Result<SceneBundle, UpdateError> {
        for (id, object) in &update.objects {
            if let Some(object) = object
                && (object.semantic_id != *id || !object_ok(object, camera.projection, self.limits))
            {
                return Err(UpdateError::Object(*id));
            }
        }
        let mut land = replaced(&self.settings.land, std::mem::take(&mut update.land));
        laid(&mut land, &update.land_parts).map_err(UpdateError::World)?;
        if let Some(cover) = update.cover.as_ref().unwrap_or(&self.settings.cover) {
            // Those that stay were checked, unless there are fewer kinds now.
            let mut named = update.objects.values().flatten();
            if named.any(|object| !cover.has(object)) {
                return Err(UpdateError::World(Error::InvalidValue));
            }
        }
        if !update.clear {
            // Those put as they are, and those removed that are not here.
            update
                .objects
                .retain(|id, object| self.object(*id) != object.as_ref());
        }
        let keeps_way = self.keeps_way(&update, camera);
        let keeps_charges = keeps_way && self.keeps_storeys(&update);
        let keeps_settings = keeps_way
            && update.heights.is_none()
            && update.levels.is_empty()
            && update.surfaces.is_empty();
        let keeps_order = keeps_settings && !update.clear && update.objects.is_empty();
        let clears = update.clear;
        let (effects, leaving) = self.moved(&mut update, clock_millis);
        // They come back only from a frame that is not refused.
        let mut charges = std::mem::take(&mut self.charges);
        if !keeps_charges {
            charges = Charges::default();
        }
        let changes_fog = !update.fog.is_empty();
        let objects = (update.clear || !update.objects.is_empty())
            .then(|| merged(&self.objects, update.clear, update.objects));
        let mut settings = WorldView {
            revision: self.settings.revision + 1,
            clock_millis,
            camera,
            clear_color: update.clear_color.unwrap_or(self.settings.clear_color),
            stretch: update.stretch.unwrap_or(self.settings.stretch),
            ground_layer_ranks: update
                .ground_layer_ranks
                .unwrap_or(self.settings.ground_layer_ranks),
            heights: HeightField::empty(),
            levels: replaced(&self.settings.levels, update.levels),
            surfaces: replaced(&self.settings.surfaces, update.surfaces),
            cut_at_floors: update.cut_at_floors.unwrap_or(self.settings.cut_at_floors),
            cutaway: update.cutaway.unwrap_or(self.settings.cutaway),
            fog: replaced(&self.settings.fog, update.fog),
            slope_light: update.slope_light.unwrap_or(self.settings.slope_light),
            fog_style: update.fog_style.unwrap_or(self.settings.fog_style),
            lighting: update.lighting.unwrap_or(self.settings.lighting),
            sky: update.sky.unwrap_or(self.settings.sky),
            bloom: update.bloom.unwrap_or(self.settings.bloom),
            grade: update.grade.unwrap_or(self.settings.grade),
            round_fog: update.round_fog.unwrap_or(self.settings.round_fog),
            smooth_edges: update.smooth_edges.unwrap_or(self.settings.smooth_edges),
            lights: replaced(&self.settings.lights, update.lights),
            walls: replaced(&self.settings.walls, update.walls),
            ambient: replaced(&self.settings.ambient, update.ambient),
            cover: update.cover.unwrap_or_else(|| self.settings.cover.clone()),
            land,
            effects,
            effect_style: update.effect_style.unwrap_or(self.settings.effect_style),
            ground_pictures: replaced(&self.settings.ground_pictures, update.ground_pictures),
            objects: Vec::new(),
        };
        let opens = |view: &WorldView| view.cutaway.map(|cutaway| (cutaway.tile, cutaway.level));
        // The kept field is lent to the new settings, not copied, and handed
        // back if the frame fails.
        let replaces_heights = update.heights.is_some();
        let kept = std::mem::replace(&mut self.settings.heights, HeightField::empty());
        let (heights, spare) = match update.heights {
            Some(heights) => (heights, kept),
            None => (kept, HeightField::empty()),
        };
        settings.heights = heights;
        let mut light = std::mem::take(&mut self.light);
        let mut seen = std::mem::take(&mut self.land);
        let mut order = self.order.take();
        // They come back only from a frame that is not refused.
        let mut quads = std::mem::take(&mut self.quads);
        if let Some(objects) = &objects {
            quads.follow(&self.objects, objects);
        }
        let ground = GroundChanges::new({
            let base = replaces_heights.then_some(((0, 0), &spare, &settings.heights));
            let levels = settings.levels.iter().filter_map(|(number, level)| {
                let last = self.settings.levels.get(number)?;
                let new = !Arc::ptr_eq(last, level);
                new.then_some(((*number, 0), &last.heights, &level.heights))
            });
            let surfaces = settings.surfaces.iter().filter_map(|(key, heights)| {
                let last = self.settings.surfaces.get(key)?;
                (!Arc::ptr_eq(last, heights)).then_some((*key, &**last, &**heights))
            });
            base.into_iter().chain(levels).chain(surfaces)
        });
        let list = objects.as_ref().unwrap_or(&self.objects);
        quads.follow_ground(&ground, list.iter().map(|object| &**object));
        let [before, after] = [&self.settings, &settings].map(|view| &view.ground_pictures);
        if before != after {
            quads.follow_pictures(before, after, list.iter().map(|object| &**object));
        }
        if objects.is_some() || ground.any() {
            charges.forget(|id| {
                let place = list.binary_search_by_key(&id, |object| object.semantic_id);
                let pair = self.object(id).zip(place.ok().map(|place| &*list[place]));
                !pair.is_some_and(|(before, after)| {
                    (std::ptr::eq(before, after) || keeps_charge(before, after))
                        && !ground.under(after)
                })
            });
        }
        // Seen from above, ground says where things on other surfaces draw.
        let above = matches!(camera.projection, Projection::TopDown { .. });
        let moves = (keeps_charges && !clears && !(above && ground.any())).then(|| {
            if objects.is_none() && !ground.any() {
                return Moves::default();
            }
            Moves::new(&self.objects, list, &ground)
        });
        // Neither the looks of an object nor heights say what the cutaway opens.
        let in_place = moves.as_ref().is_some_and(Moves::is_empty);
        let keeps_cut = in_place && opens(&settings) == opens(&self.settings);
        // Which floors are drawn decides what they cut, and what that costs.
        let keeps_cost = keeps_cut && !changes_fog;
        let result = {
            let list: Vec<&WorldObject> = objects
                .as_ref()
                .unwrap_or(&self.objects)
                .iter()
                .map(|object| &**object)
                .collect();
            self.compiled(
                &settings,
                &list,
                &mut order,
                moves.as_ref(),
                [keeps_order, keeps_cut, keeps_cost, keeps_settings],
                &mut charges,
                (&mut light, &mut seen),
                &mut quads,
            )
        };
        self.light = light;
        self.land = seen;
        match result {
            Ok((scene, cut)) => {
                self.settings = settings;
                self.leaving = leaving;
                self.charges = charges;
                self.quads = quads;
                if let Some(objects) = objects {
                    self.objects = objects;
                }
                self.order = order;
                if let Some(cut) = cut {
                    self.cut = cut;
                }
                Ok(scene)
            }
            Err(error) => {
                // What was repaired for this frame fits no other.
                self.order = order.filter(|_| keeps_order);
                self.settings.heights = if replaces_heights {
                    spare
                } else {
                    settings.heights
                };
                Err(UpdateError::World(error))
            }
        }
    }

    /// The effects after changes, moves and ends, and which of them go by
    /// themselves.
    fn moved(
        &self,
        update: &mut WorldUpdate,
        clock: u64,
    ) -> (BTreeMap<u32, Arc<PlacedEffect>>, BTreeMap<u32, u64>) {
        let changes = std::mem::take(&mut update.effects);
        let moves = std::mem::take(&mut update.effect_moves);
        let ends = std::mem::take(&mut update.effect_ends);
        let mut leaving = self.leaving.clone();
        leaving.retain(|id, _| !changes.contains_key(id));
        let new: BTreeSet<_> = changes.keys().copied().collect();
        let mut effects = replaced(&self.settings.effects, changes);
        for (id, step) in moves {
            if let Some(effect) = effects.get_mut(&id) {
                // A new one was in no picture yet.
                let last = (!new.contains(&id)).then_some(self.settings.clock_millis);
                Arc::make_mut(effect).go(&step, clock, last);
            }
        }
        for (id, end) in ends {
            if let Some(effect) = effects.get_mut(&id) {
                let effect = Arc::make_mut(effect);
                effect.end_millis = Some(effect.end_millis.map_or(end, |known| known.min(end)));
                leaving.extend(effect.over_millis().map(|over| (id, over)));
            }
        }
        // Nobody remembers an effect that has ended, so it goes with its level
        // or surface instead of holding on to it.
        let there = |one: &PlacedEffect| {
            let (level, surface) = (one.level, (one.level, one.surface));
            (level == 0 || keeps(&self.settings.levels, &update.levels, &level))
                && (surface.1 == 0 || keeps(&self.settings.surfaces, &update.surfaces, &surface))
        };
        leaving.retain(|id, over| {
            let stays = clock < *over && effects.get(id).is_some_and(|one| there(one));
            if !stays {
                effects.remove(id);
            }
            stays
        });
        (effects, leaving)
    }

    /// The scene of `view`, with the cut objects if they were not kept.
    /// `order` becomes that of the view: kept or repaired if `moves` says how.
    #[allow(clippy::too_many_arguments)]
    fn compiled(
        &self,
        view: &WorldView,
        objects: &[&WorldObject],
        order: &mut Option<Order>,
        moves: Option<&Moves>,
        [keeps_objects, keeps_cut, keeps_cost, keeps_settings]: [bool; 4],
        charges: &mut Charges,
        caches: (&mut LightCache, &mut LandCache),
        quads: &mut Kept,
    ) -> Result<(SceneBundle, Option<Vec<bool>>), Error> {
        let mut kept = false;
        if let (Some(order), Some(moves)) = (&mut *order, moves) {
            // If one is wrong, a new order names the error.
            let valid = (keeps_settings || levels_ok(view).is_ok())
                && sight_ok(view).is_ok()
                && light_ok(view).is_ok()
                && land_ok(view).is_ok()
                && camera_ok(view)
                && effects_ok(view, self.limits).is_ok();
            kept = valid && (moves.is_empty() || order.repair(view, objects, moves, self.limits));
        }
        if !kept {
            // Each object was checked when it came, in the last projection.
            let known = view.camera.projection == self.settings.camera.projection;
            *order = Some(draw_order(view, objects, known, self.limits)?);
        }
        let cut = if keeps_cut {
            None
        } else {
            Some(cut_away(view, objects)?)
        };
        let empty = Order::default();
        let order = order.as_ref().unwrap_or(&empty);
        let same = kept && keeps_objects;
        let check = !(same && (keeps_cost || order.cuts.is_empty()));
        let scene = emit_scene(
            view,
            objects,
            order,
            cut.as_deref().unwrap_or(&self.cut),
            check.then_some(charges),
            Some(quads),
            caches,
            self.limits,
        )?;
        Ok((scene, cut))
    }

    /// Where the kept draw order lies in memory. That of a new one, which is
    /// made while the last is there, is another.
    #[cfg(test)]
    pub(crate) fn order_place(&self) -> Option<*const crate::Entry> {
        self.order.as_ref().map(|order| order.entries.as_ptr())
    }

    /// What the kept order says that ground draws after.
    #[cfg(test)]
    pub(crate) fn ground_places(&self) -> Vec<Option<u16>> {
        let order = self.order.as_ref();
        order.map(|order| order.after.clone()).unwrap_or_default()
    }

    /// Checks that the kept draw order is what a new one would be.
    #[cfg(test)]
    pub(crate) fn assert_order(&self, what: &str) {
        let kept = self.order.as_ref().expect("an order");
        let objects: Vec<_> = self.objects.iter().map(|object| &**object).collect();
        let new = draw_order(&self.settings, &objects, true, self.limits).unwrap();
        let draws =
            |order: &Order| -> Vec<_> { order.entries.iter().map(|(.., draw)| *draw).collect() };
        assert_eq!(draws(kept), draws(&new), "{what}");
        assert!(kept.entries == new.entries, "{what}: keys");
        assert_eq!(kept.cuts, new.cuts, "{what}");
        assert_eq!(kept.short, new.short, "{what}: short");
        assert_eq!(kept.strips, new.strips, "{what}");
        assert_eq!(kept.floors, new.floors, "{what}");
        assert_eq!(kept.after, new.after, "{what}");
        let numbers = |order: &Order| (order.ground_reach, order.quads.clone());
        assert_eq!(numbers(kept), numbers(&new), "{what}");
        assert!(kept.textures.is_superset(&new.textures), "{what}");
    }

    /// Whether the kept draw order, and the checks made with it, still hold
    /// after `update` as `camera` sees it, but for the objects and the ground
    /// that change: only the camera centre, the sampling, the clear colour, the
    /// clock, the cutaway, the fog, the effects and the light may differ, but
    /// light may not begin or end.
    ///
    /// [`Charges`] follow the same comparison. They need less: the slope light,
    /// the ground ranks and `cut_at_floors` itself are here only for the order.
    fn keeps_way(&self, update: &WorldUpdate, camera: Camera) -> bool {
        let last = self.settings.camera;
        update.stretch.is_none()
            && update.slope_light.is_none()
            && update.ground_layer_ranks.is_none()
            // Bent ground reaches further with smooth edges.
            && update
                .smooth_edges
                .is_none_or(|on| on == self.settings.smooth_edges)
            && update.cut_at_floors.is_none()
            // How many quads ground takes, and its textures.
            && update
                .ground_pictures
                .iter()
                .all(|(number, new)| self.settings.ground_pictures.get(number) == new.as_ref())
            // Wide art takes two quads in light and one without.
            && update
                .lighting
                .is_none_or(|lighting| lighting.is_some() == self.settings.lighting.is_some())
            // Without light, cover brings some.
            && update.cover.as_ref().is_none_or(|cover| {
                let kinds = |cover: &Option<Cover>| cover.as_ref().map(|cover| cover.kinds.len());
                let [last, new] = [&self.settings.cover, cover].map(kinds);
                last.is_some() == new.is_some() && last <= new
            })
            && camera.projection == last.projection
            && camera.zoom.to_bits() == last.zoom.to_bits()
            && (camera.width, camera.height) == (last.width, last.height)
    }

    /// Whether the same levels are there after `update`, at the same elevation,
    /// and the same further surfaces, and the same of these lie anywhere, so that
    /// only the ground on them may be other than before.
    fn keeps_storeys(&self, update: &WorldUpdate) -> bool {
        let levels = update.levels.iter().all(|(number, level)| {
            let last = self.settings.levels.get(number);
            let pair = last.zip(level.as_ref());
            pair.is_some_and(|(last, level)| last.elevation == level.elevation)
        });
        // One of holes only counts as none for what art costs and how often it
        // draws, but something may stand on it.
        let there = |heights: Option<&Arc<HeightField>>| heights.map(|it| lies(it));
        let mut surfaces = update.surfaces.iter();
        levels
            && surfaces.all(|(key, heights)| {
                there(self.settings.surfaces.get(key)) == there(heights.as_ref())
            })
    }
}

/// Whether `key` is still there after `changes`.
fn keeps<K: Ord, V>(old: &BTreeMap<K, V>, changes: &BTreeMap<K, Option<V>>, key: &K) -> bool {
    let change = changes.get(key).map(Option::is_some);
    change.unwrap_or_else(|| old.contains_key(key))
}

/// `kept` with `changes` applied; unchanged entries are shared.
fn replaced<K: Copy + Ord, T: Clone>(
    kept: &BTreeMap<K, T>,
    changes: BTreeMap<K, Option<T>>,
) -> BTreeMap<K, T> {
    let mut output = kept.clone();
    for (key, change) in changes {
        match change {
            Some(change) => output.insert(key, change),
            None => output.remove(&key),
        };
    }
    output
}

/// The kept objects with `changes` applied, sorted by semantic ID. Both
/// inputs are sorted, so this is one merge that shares unchanged objects.
fn merged(
    kept: &[Arc<WorldObject>],
    clear: bool,
    changes: BTreeMap<SemanticId, Option<WorldObject>>,
) -> Vec<Arc<WorldObject>> {
    let kept = if clear { &[] } else { kept };
    let mut output = Vec::with_capacity(kept.len() + changes.len());
    let mut kept = kept.iter().peekable();
    for (id, object) in changes {
        while let Some(before) = kept.next_if(|object| object.semantic_id < id) {
            output.push(Arc::clone(before));
        }
        kept.next_if(|object| object.semantic_id == id);
        output.extend(object.map(Arc::new));
    }
    output.extend(kept.cloned());
    output
}

#[cfg(test)]
mod tests {
    use super::{RetainedWorld, UpdateError, WorldUpdate};
    use crate::{
        Anchor, Animation, Camera, Error, HeightField, Projection, TextureRef, WorldObject, compile,
    };
    use std::sync::Arc;
    use tilewright_scene::{Digest256, ResourceId, Sampling, SceneLimits, SemanticId};

    fn texture(id: u64, width: u32, height: u32) -> TextureRef {
        TextureRef {
            id: ResourceId(id),
            revision: 1,
            digest: Digest256([7; 32]),
            width,
            height,
        }
    }

    fn camera(center: [f64; 2]) -> Camera {
        Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center,
            zoom: 1.0,
            width: 320,
            height: 200,
            sampling: Sampling::Nearest,
        }
    }

    fn ground(id: u32, tile: [i64; 2]) -> WorldObject {
        WorldObject::new(SemanticId(id), tile, 0, Anchor::Ground, texture(1, 48, 23))
    }

    fn tree(id: u32, tile: [i64; 2]) -> WorldObject {
        WorldObject {
            animation: Animation::uniform([texture(2, 40, 90), texture(3, 48, 70)], 100, id),
            ..WorldObject::new(
                SemanticId(id),
                tile,
                3,
                Anchor::Standing,
                texture(2, 40, 90),
            )
        }
    }

    fn filled() -> WorldUpdate {
        let mut update = WorldUpdate::default();
        for y in 0..8_i64 {
            for x in 0..8_i64 {
                let id = u32::try_from(y * 8 + x + 1).unwrap();
                let mut tile = ground(id, [x, y]);
                tile.water = (x > y).then(crate::Water::default);
                update.put(tile);
                if (x + y) % 3 == 0 {
                    update.put(tree(id + 100, [x, y]));
                }
            }
        }
        update.heights = Some(HeightField {
            origin: [0, 0],
            width: 8,
            height: 8,
            heights: (0..64).map(|index| Some((index * 7) % 13)).collect(),
        });
        update
    }

    /// The world matches a fresh compile of its own view.
    fn assert_matches_compile(world: &RetainedWorld, scene: &tilewright_scene::SceneBundle) {
        assert_eq!(
            *scene,
            compile(&world.view(), SceneLimits::default()).unwrap()
        );
    }

    #[test]
    fn every_frame_equals_a_fresh_compile() {
        let mut world = RetainedWorld::new(camera([4.0, 4.0]), SceneLimits::default());
        let scene = world.frame(filled(), camera([4.0, 4.0]), 0).unwrap();
        assert!(scene.quads().len() > 64);
        assert_matches_compile(&world, &scene);

        // Camera and clock only: the order is kept, the frame is not.
        for step in 1..12_u32 {
            let centre = [4.0 + f64::from(step) * 0.3, 4.0 - f64::from(step) * 0.17];
            let scene = world
                .frame(WorldUpdate::default(), camera(centre), u64::from(step) * 40)
                .unwrap();
            assert_eq!(scene.revision(), u64::from(step) + 1);
            assert_matches_compile(&world, &scene);
        }

        // Moves, replacements, removals and additions.
        let mut update = WorldUpdate::default();
        update.put(tree(101, [1, 0]));
        update.remove(SemanticId(1));
        update.remove(SemanticId(9_999));
        update.put(tree(50_000, [7, 7]));
        let scene = world.frame(update, camera([4.0, 4.0]), 500).unwrap();
        assert_eq!(world.object(SemanticId(101)).unwrap().tile, [1, 0]);
        assert!(world.object(SemanticId(1)).is_none());
        assert_matches_compile(&world, &scene);

        // Zoom, viewport and projection changes, together or apart, re-order.
        let mut other = camera([4.0, 4.0]);
        other.zoom = 1.5;
        other.width = 200;
        let scene = world.frame(WorldUpdate::default(), other, 500).unwrap();
        assert_matches_compile(&world, &scene);
        other.projection = Projection::TopDown { tile_size: 32 };
        let scene = world.frame(WorldUpdate::default(), other, 500).unwrap();
        assert_matches_compile(&world, &scene);

        let update = WorldUpdate {
            clear: true,
            heights: Some(HeightField::empty()),
            objects: [(SemanticId(3), Some(ground(3, [0, 0])))].into(),
            ..WorldUpdate::default()
        };
        let scene = world.frame(update, camera([0.0, 0.0]), 0).unwrap();
        assert_eq!(world.len(), 1);
        assert_matches_compile(&world, &scene);
    }

    /// A field that claims more tiles than it has costs nothing, and what was
    /// there stays.
    #[test]
    fn heights_of_another_size_or_far_out_are_refused() {
        let camera = camera([4.0, 4.0]);
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        world.frame(filled(), camera, 0).unwrap();
        let field = |origin, [width, height]: [u32; 2], count| HeightField {
            origin,
            width,
            height,
            heights: vec![Some(1); count],
        };
        for heights in [
            field([0; 2], [u32::MAX; 2], 0),
            field([0; 2], [3_000_000; 2], 1),
            field([0; 2], [1, 1], 2),
            field([i64::MIN; 2], [1, 1], 1),
            field([i64::MAX; 2], [1, 1], 1),
        ] {
            let update = |own: bool| WorldUpdate {
                heights: own.then(|| heights.clone()),
                surfaces: [((0, 1), (!own).then(|| Arc::new(heights.clone())))].into(),
                ..WorldUpdate::default()
            };
            for own in [true, false] {
                let refused = world.frame(update(own), camera, 0);
                assert_eq!(refused, Err(UpdateError::World(Error::InvalidValue)));
                let scene = world.frame(WorldUpdate::default(), camera, 0).unwrap();
                assert_eq!(world.view().heights, filled().heights.unwrap());
                assert_matches_compile(&world, &scene);
            }
        }
    }

    /// Settings that change the order or its checks are never passed over.
    #[test]
    fn settings_drop_the_kept_order() {
        let top_down = Camera {
            projection: Projection::TopDown { tile_size: 32 },
            ..camera([4.0, 4.0])
        };
        for (camera, update) in [
            (
                top_down,
                WorldUpdate {
                    ground_layer_ranks: Some(4),
                    ..WorldUpdate::default()
                },
            ),
            (
                camera([4.0, 4.0]),
                WorldUpdate {
                    stretch: Some(crate::Stretch {
                        pixels_per_unit: 0.0,
                        ..crate::Stretch::default()
                    }),
                    ..WorldUpdate::default()
                },
            ),
        ] {
            let mut world = RetainedWorld::new(camera, SceneLimits::default());
            world.frame(filled(), camera, 0).unwrap();
            let kept = world
                .order
                .as_ref()
                .map(|order| order.entries.clone())
                .clone();
            let scene = world.frame(update, camera, 0).unwrap();
            assert_matches_compile(&world, &scene);
            assert_ne!(
                world.order.as_ref().map(|order| order.entries.clone()),
                kept
            );
        }
        // The raster budget depends on the zoom and the viewport, and
        // charges art out of view, which the scene itself never sees.
        let small = Camera {
            width: 40,
            height: 40,
            ..camera([4.0, 4.0])
        };
        let limits = SceneLimits {
            maximum_raster_samples: 2_500,
            ..SceneLimits::default()
        };
        let mut update = WorldUpdate::default();
        update.put(tree(1, [90, 90]));
        let mut world = RetainedWorld::new(small, limits);
        world.frame(update, small, 0).unwrap();
        let wider = Camera {
            width: 200,
            height: 200,
            ..small
        };
        assert!(world.frame(WorldUpdate::default(), wider, 0).is_err());
        let limits = SceneLimits {
            maximum_raster_samples: 900,
            ..SceneLimits::default()
        };
        let far = Camera {
            zoom: 0.25,
            ..small
        };
        let mut update = WorldUpdate::default();
        update.put(tree(1, [90, 90]));
        let mut world = RetainedWorld::new(far, limits);
        world.frame(update, far, 0).unwrap();
        assert!(world.frame(WorldUpdate::default(), small, 0).is_err());
    }

    /// Far out, bent ground reaches further with smooth edges, so that more of
    /// it may have to wait for art.
    #[test]
    fn smooth_edges_drop_the_kept_order() {
        let far = Camera {
            zoom: 0.25,
            ..camera([4.0, 4.0])
        };
        let mut changed = 0;
        for aside in -48..=48_i16 {
            let mut update = filled();
            update.objects.retain(|id, _| id.0 <= 100);
            update.put(WorldObject {
                animation: Animation::still(texture(4, 2, 40)),
                offset_px: [aside.into(), 0.0],
                z: -20,
                ..tree(101, [3, 3])
            });
            let mut world = RetainedWorld::new(far, SceneLimits::default());
            world.frame(update, far, 0).unwrap();
            for on in [true, false] {
                let kept = world.order.as_ref().unwrap().entries.clone();
                let update = WorldUpdate {
                    smooth_edges: Some(on),
                    ..WorldUpdate::default()
                };
                let scene = world.frame(update, far, 0).unwrap();
                assert_matches_compile(&world, &scene);
                changed += u32::from(world.order.as_ref().unwrap().entries != kept);
            }
        }
        assert!(changed > 0);
    }

    #[test]
    fn scenes_do_not_depend_on_update_history() {
        let mut together = RetainedWorld::new(camera([4.0, 4.0]), SceneLimits::default());
        let expected = together.frame(filled(), camera([4.0, 4.0]), 0).unwrap();
        let mut apart = RetainedWorld::new(camera([4.0, 4.0]), SceneLimits::default());
        let all = filled();
        apart
            .frame(
                WorldUpdate {
                    heights: all.heights.clone(),
                    ..WorldUpdate::default()
                },
                camera([4.0, 4.0]),
                0,
            )
            .unwrap();
        let mut last = None;
        for (id, object) in all.objects.into_iter().rev() {
            let update = WorldUpdate {
                objects: [(id, object)].into(),
                ..WorldUpdate::default()
            };
            last = Some(apart.frame(update, camera([4.0, 4.0]), 0).unwrap());
        }
        assert_eq!(last.unwrap().quads(), expected.quads());
    }

    #[test]
    fn a_failed_update_changes_nothing() {
        let mut world = RetainedWorld::new(camera([4.0, 4.0]), SceneLimits::default());
        let before = world.frame(filled(), camera([4.0, 4.0]), 0).unwrap();
        let view = world.view();

        // An invalid object is named, and the valid change beside it dropped.
        let mut update = WorldUpdate::default();
        update.put(ground(70, [20, 20]));
        update.put(WorldObject {
            alpha: 2.0,
            ..tree(71, [0, 0])
        });
        assert_eq!(
            world.frame(update, camera([4.0, 4.0]), 0),
            Err(UpdateError::Object(SemanticId(71)))
        );
        assert_eq!(world.view(), view);

        // An object filed under another ID would break the ordering.
        let update = WorldUpdate {
            objects: [(SemanticId(900), Some(ground(70, [20, 20])))].into(),
            ..WorldUpdate::default()
        };
        assert_eq!(
            world.frame(update, camera([4.0, 4.0]), 0),
            Err(UpdateError::Object(SemanticId(900)))
        );

        // New heights that take the ground from under a tile fail as a
        // whole, and the old field comes back.
        let update = WorldUpdate {
            heights: Some(HeightField {
                origin: [0, 0],
                width: 1,
                height: 1,
                heights: vec![None],
            }),
            ..WorldUpdate::default()
        };
        assert_eq!(
            world.frame(update, camera([4.0, 4.0]), 0),
            Err(UpdateError::World(Error::InvalidValue))
        );
        assert_eq!(world.view(), view);

        // So does an invalid camera, on the path that keeps the order.
        assert_eq!(
            world.frame(WorldUpdate::default(), camera([f64::NAN, 0.0]), 0),
            Err(UpdateError::World(Error::InvalidValue))
        );
        assert_eq!(world.view(), view);

        let after = world
            .frame(WorldUpdate::default(), camera([4.0, 4.0]), 0)
            .unwrap();
        assert_eq!(after.quads(), before.quads());
        assert_eq!(after.revision(), before.revision() + 1);
    }

    #[test]
    fn limits_apply_to_the_whole_world() {
        let limits = SceneLimits {
            maximum_quads: 2,
            ..SceneLimits::default()
        };
        let mut world = RetainedWorld::new(camera([0.0, 0.0]), limits);
        let mut update = WorldUpdate::default();
        update.put(ground(1, [0, 0]));
        update.put(ground(2, [1, 0]));
        world.frame(update, camera([0.0, 0.0]), 0).unwrap();
        let mut update = WorldUpdate::default();
        update.put(ground(3, [90, 90]));
        assert_eq!(
            world.frame(update, camera([0.0, 0.0]), 0),
            Err(UpdateError::World(Error::Scene(
                tilewright_scene::Error::LimitExceeded
            )))
        );
        assert_eq!(world.len(), 2);
    }
}
