// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Effects in a world: which of them show, where their particles lie between
//! the pictures, and what light, fog, cutaways and limits do to them.
//!
//! Particles never change the order of anything else. They look up their
//! place in it. See `docs/EFFECTS.md`.

use crate::{
    Anchor, Draw, Effect, EffectMoment, EffectParticle, EffectPlace, EffectPoint, Error,
    MAXIMUM_PARTICLE_CLIMB, MAXIMUM_TILE_COORDINATE, Order, OrderKey, ParticleLook, Projection,
    Projector, SPAN_MARGIN_PX, Sight, TextureRef, Visibility, WorldObject, WorldView,
    effects::circle,
    effects_way::{EffectWay, Stand},
    holds_back,
    large::{self, Part, Strips},
    levels::tiles,
    storeys,
    surfaces::Terrain,
};
use std::{
    cell::{Cell, OnceCell},
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
    hash::Hash,
    ops::Bound,
    sync::Arc,
};
use tilewright_scene::{
    Digest256, LIGHT_STEPS, Layer, LightField, MAXIMUM_PARTICLE_HALF, MAXIMUM_SCENE_PARTICLES,
    MAXIMUM_SCENE_TEXTURES, PARTICLE_STEPS, PARTICLE_TURN_ONE, Particle, ParticleRun,
    ParticleShape, ParticleTexture, Quad, QuadLight, ResourceId, Sampling, SceneBundle,
    SceneLimits, SemanticId, Sprite, TextureRect,
};

/// Most effects a view may have.
pub const MAXIMUM_WORLD_EFFECTS: usize = 1_024;

/// An [`Effect`] at a place in a world.
///
/// It belongs to a level and one of its surfaces, and starts from the ground
/// drawn there. All of its particles move when its place does.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacedEffect {
    pub effect: Arc<Effect>,
    /// Heights are above the ground under `at`.
    pub place: EffectPlace,
    pub level: i16,
    /// The surface of the level, as [`WorldObject::surface`].
    pub surface: u16,
    /// Part of a roof on its own level, as [`WorldObject::overhead`]: a
    /// cutaway that opens the roof takes the effect with it.
    pub overhead: bool,
    /// Where it draws among what stands on the same tile, by the numbers of
    /// [`WorldObject::layer_rank`] and [`WorldObject::sub_layer`]. Of things
    /// with the same two, particles behind the middle of their tile draw
    /// before and the others after.
    pub layer_rank: u16,
    pub sub_layer: i16,
    /// Shows in front of everything in the world, for rain and snow: see
    /// `docs/EFFECTS.md`. Rank and sub-layer then only order it among other such
    /// effects. As nothing has to find places between things for it, it costs less.
    pub over: bool,
    /// The clock at which it starts.
    pub start_millis: u64,
    /// The clock from which nothing more is born; what is there lives out.
    pub end_millis: Option<u64>,
    /// Two effects with the same seed look alike.
    pub seed: u64,
    /// When there are too many particles, those of the least important effects
    /// go first, and of equal ones those farthest from the camera's centre.
    pub importance: u8,
    /// Where it was before, for one that moves: see [`Self::go`].
    pub way: EffectWay,
    /// The pictures of its emitters, by name.
    pub art: Arc<BTreeMap<String, EffectArt>>,
}

impl PlacedEffect {
    /// An effect on the base level that starts at clock 0, for setting the
    /// rest with struct update syntax.
    #[must_use]
    pub fn new(effect: Arc<Effect>, at: EffectPoint) -> Self {
        Self {
            effect,
            place: at.into(),
            level: 0,
            surface: 0,
            overhead: false,
            layer_rank: 0,
            sub_layer: 0,
            over: false,
            start_millis: 0,
            end_millis: None,
            seed: 0,
            importance: 0,
            way: EffectWay::default(),
            art: Arc::default(),
        }
    }

    fn valid(&self, view: &WorldView, limits: SceneLimits) -> bool {
        #[allow(clippy::cast_precision_loss)]
        let bound = MAXIMUM_TILE_COORDINATE as f64;
        let on_map = |point: &EffectPoint| {
            point.tile.iter().all(|value| value.abs() <= bound)
                && (0.0..=MAXIMUM_PARTICLE_CLIMB).contains(&point.height)
        };
        let place = |place: &EffectPlace| on_map(&place.at) && place.to.as_ref().is_none_or(on_map);
        place(&self.place)
            && self.way.stands().all(|stand| place(&stand.place))
            && exists(view, self.level, self.surface)
            && self.effect.art().all(|(name, frames)| {
                self.art
                    .get(name)
                    .is_some_and(|art| art.valid(frames, limits))
            })
    }
}

/// Whether a view has a level and a surface of it.
fn exists(view: &WorldView, level: i16, surface: u16) -> bool {
    (level == 0 || view.levels.contains_key(&level))
        && (surface == 0 || view.surfaces.contains_key(&(level, surface)))
}

/// The frames of a picture that particles show.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectArt {
    pub texture: TextureRef,
    /// At least as many as the emitter runs through.
    pub frames: Vec<TextureRect>,
}

impl EffectArt {
    fn valid(&self, frames: u16, limits: SceneLimits) -> bool {
        self.texture.valid(limits)
            && self.frames.len() >= usize::from(frames)
            && self
                .frames
                .iter()
                .all(|frame| frame.fits(self.texture.width, self.texture.height))
    }
}

/// How a view shows all of its effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EffectStyle {
    /// The part of the particles to show, 0 to 1. Those shown with less are
    /// also shown with more, in the same places. Above 0, the first of a burst
    /// always shows.
    pub amount: f64,
    /// For people who ask for less motion: every effect shows its
    /// [`EffectSpec::still_millis`](crate::EffectSpec::still_millis) moment
    /// without moving. One that ends by itself fades from there over its
    /// length, and one that is told to end fades over the longest life of its
    /// particles.
    pub still: bool,
}

impl Default for EffectStyle {
    fn default() -> Self {
        Self {
            amount: 1.0,
            still: false,
        }
    }
}

/// Checks the effects, which change neither the draw order nor whether the
/// rest of a view is valid.
pub(crate) fn effects_ok(view: &WorldView, limits: SceneLimits) -> Result<(), Error> {
    if view.effects.len() > MAXIMUM_WORLD_EFFECTS {
        return Err(Error::Scene(tilewright_scene::Error::LimitExceeded));
    }
    let valid = (0.0..=1.0).contains(&view.effect_style.amount)
        && view
            .effects
            .values()
            .all(|effect| effect.valid(view, limits));
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidValue)
    }
}

/// A particle on its way into the scene.
struct Drawn {
    particle: Particle,
    /// Its texture's place among the pictures.
    picture: Option<u32>,
    /// Its effect's place among those that show, the most important first.
    rank: u32,
}

/// The particles of a view.
#[derive(Default)]
pub(crate) struct Particles {
    drawn: Vec<Drawn>,
    /// Where each of them goes, to be sorted: see [`order`].
    order: Vec<u64>,
    pictures: Vec<ParticleTexture>,
    /// Those that take light: the particle, the probe that knows the light,
    /// and where in that tile it is.
    lit: Vec<(usize, usize, [f64; 3])>,
    /// Pictures added to the end of the quads to learn the light of a tile.
    probes: usize,
}

/// Where a particle goes, as one number that sorts fast: how many of the
/// world's draws come before it, whether it stands or lies on the ground, its
/// effect's place from back to front, and its own place in the list.
/// [`MAXIMUM_WORLD_EFFECTS`] and [`MAXIMUM_SCENE_PARTICLES`] fit in 16 bits
/// each.
fn order(draw: u32, stands: bool, effect: u16, index: u16) -> u64 {
    u64::from(draw) << DRAW_SHIFT
        | u64::from(stands) << 32
        | u64::from(effect) << 16
        | u64::from(index)
}

/// Where the draws are in [`order`].
const DRAW_SHIFT: u32 = 33;

/// More draws than a view can have, with the copies that show through, which are
/// numbered after them: the place of what is in front of everything.
const OVER: u32 = u32::MAX >> (DRAW_SHIFT - 32);

/// An effect that shows, with what all of its particles share.
struct Active<'view> {
    placed: &'view PlacedEffect,
    id: u32,
    moment: EffectMoment,
    opacity: f64,
    /// Where it is.
    now: Grounded,
    /// Whether it is and was nowhere else.
    stays: bool,
    /// Its distance from the camera's centre, squared.
    away: f64,
}

/// A place of an effect, with the height of the ground there in art pixels.
#[derive(Clone, Copy)]
struct Grounded {
    stand: Stand,
    ground: f64,
    /// Whether the level and the surface are still there.
    there: bool,
}

/// The ground under effects. Places in a row are mostly on the same tile.
struct Grounds<'view> {
    view: &'view WorldView,
    projector: &'view Projector,
    last: Option<(TileKey, [f64; 4], bool)>,
}

impl<'view> Grounds<'view> {
    fn new(view: &'view WorldView, projector: &'view Projector) -> Self {
        Self {
            view,
            projector,
            last: None,
        }
    }

    fn under(&mut self, stand: Stand) -> Grounded {
        let at = stand.place.at.tile;
        let key = (stand.level, stand.surface, at.map(tile_of));
        let (tile, corners, there) = match self.last {
            Some((last, corners, there)) if last == key => (last.2, corners, there),
            _ => {
                let corners = self.corners(key);
                let there = exists(self.view, stand.level, stand.surface);
                self.last = Some((key, corners, there));
                (key.2, corners, there)
            }
        };
        #[allow(clippy::cast_precision_loss)]
        let height = match self.projector.projection {
            Projection::Isometric { .. } => {
                blend(&corners, [0, 1].map(|axis| at[axis] - tile[axis] as f64))
            }
            // Seen from above, tiles are level.
            Projection::TopDown { .. } => corners[0],
        };
        Grounded {
            stand,
            ground: height * f64::from(self.projector.stretch.pixels_per_unit),
            there,
        }
    }

    fn corners(&self, (level, surface, tile): TileKey) -> [f64; 4] {
        let terrain = Terrain::at(self.view, level, surface);
        match self.projector.projection {
            Projection::Isometric { .. } => self.projector.surface_corners(terrain, tile),
            Projection::TopDown { .. } => {
                let height = terrain.heights.get(tile[0], tile[1]).unwrap_or(0);
                [f64::from(height) + terrain.elevation; 4]
            }
        }
    }
}

impl Grounded {
    /// The pixel of a point this far above the ground here.
    fn screen(&self, projector: &Projector, [x, y]: [f64; 2], above: f64) -> [f64; 2] {
        let [across, down] = projector.world(x, y, 0.0);
        projector.screen([across, down - self.ground - above])
    }
}

impl Particles {
    /// Works out the particles of a view and appends a probe to `quads` for
    /// each tile whose light they take.
    pub(crate) fn new(
        view: &WorldView,
        objects: &[&WorldObject],
        projector: &Projector,
        order: &Order,
        cut: &[bool],
        quads: &mut Vec<Quad>,
    ) -> Self {
        if view.effects.is_empty() {
            return Self::default();
        }
        let opened = cut_tiles(view, objects, cut);
        let mut active: Vec<_> = view
            .effects
            .iter()
            .filter_map(|(id, placed)| Active::new(view, projector, *id, placed, &opened))
            .collect();
        active.sort_by(|one, other| {
            Reverse(one.placed.importance)
                .cmp(&Reverse(other.placed.importance))
                .then(one.away.total_cmp(&other.away))
                .then(one.id.cmp(&other.id))
        });
        let places = from_back(&active, projector.projection);
        // Moving them to a larger place again and again takes long.
        let room = |over: bool| {
            let its = active.iter().filter(|active| active.placed.over == over);
            let most = its.fold(0_usize, |most, active| {
                most.saturating_add(active.placed.effect.most_particles() as usize)
            });
            most.min(MAXIMUM_SCENE_PARTICLES)
        };
        let mut found = Vec::with_capacity(room(false));
        let mut particles = Self::default();
        particles.drawn.reserve(room(true));
        particles.order.reserve(room(true));
        let mut probes = Probes::new(view, quads.len());
        let mut left = MAXIMUM_SCENE_PARTICLES;
        for (rank, active) in (0_u32..).zip(&mut active) {
            // An effect that asks for more than there is room for gets thinner.
            let asks = f64::from(active.placed.effect.most_particles()) * active.moment.amount;
            #[allow(clippy::cast_precision_loss)]
            let room = left as f64;
            if asks > room {
                active.moment.amount *= room / asks;
            }
            // Those that follow show nothing either.
            if active.moment.amount <= 0.0 {
                break;
            }
            let mut shown = 0;
            active.find(view, projector, particles.pictures.len(), |mut one| {
                if shown == left {
                    return;
                }
                shown += 1;
                one.rank = rank;
                if active.placed.over {
                    let probe = one.lit.then(|| probes.of(projector, quads, &one));
                    let light = probe.flatten().map(|probe| probes.point(probe, &one));
                    particles.take((OVER, places[rank as usize]), &one, light);
                } else {
                    found.push(one);
                }
            });
            left -= shown;
            particles.pictures.extend(active.pictures());
        }
        if !found.is_empty() {
            let around = Around::new((view, objects), projector, order, cut, &found);
            particles.place(&around, quads, (&active, &places), &found, &mut probes);
        }
        particles.order.sort_unstable();
        particles.probes = quads.len() - probes.first;
        particles
    }

    /// Takes a particle to its place: how many draws come before it, and its
    /// effect's place from back to front. `light` is as [`Probes::point`] has it.
    fn take(&mut self, (draw, effect): (u32, u16), one: &Found, light: Option<(usize, [f64; 3])>) {
        let index = self.drawn.len();
        let number = u16::try_from(index).unwrap_or(u16::MAX);
        self.order.push(order(draw, !one.flat, effect, number));
        self.drawn.push(Drawn {
            particle: one.particle,
            picture: one.picture,
            rank: one.rank,
        });
        self.lit
            .extend(light.map(|(probe, point)| (index, probe, point)));
    }

    /// Finds the particles' places in the order.
    fn place(
        &mut self,
        around: &Around<'_>,
        quads: &mut Vec<Quad>,
        (active, places): (&[Active<'_>], &[u16]),
        found: &[Found],
        probes: &mut Probes,
    ) {
        let projector = around.projector;
        // First how far the particles over each tile reach together, so that
        // they go equally far in the order.
        let mut tiles: Vec<Tile> = Vec::new();
        let mut numbers = Numbers::default();
        let mut tile_of_each = Vec::with_capacity(found.len());
        for one in found {
            let key = (one.level, one.surface, one.tile);
            let number = numbers.of(key, || {
                tiles.push(around.tile(key));
                tiles.len() - 1
            });
            tiles[number].take(one);
            tile_of_each.push(number);
        }
        for tile in &mut tiles {
            tile.rises = around.rises(tile);
        }

        self.drawn.reserve(found.len());
        self.order.reserve(found.len());
        for (one, number) in found.iter().zip(tile_of_each) {
            let tile = &mut tiles[number];
            let rank = SpotRank::new(projector.projection, &active[one.rank as usize], one);
            let spot = tile.spot(around, rank);
            let Some(draw) = tile.draw(around, spot, one.inside(), one) else {
                continue;
            };
            if one.lit && tile.probe.is_none() {
                tile.probe = probes.of(projector, quads, one);
            }
            let probe = tile.probe.filter(|_| one.lit);
            let light = probe.map(|probe| probes.point(probe, one));
            self.take((draw, places[one.rank as usize]), one, light);
        }
    }

    /// Takes the probes out of `quads` again, once they know their light, and
    /// lights the particles by them.
    pub(crate) fn light(&mut self, quads: &mut Vec<Quad>, field: Option<&LightField>) {
        let probes = quads.split_off(quads.len() - self.probes);
        let Some(field) = field else {
            return;
        };
        for (index, probe, at) in &self.lit {
            if let Some(light) = probes[*probe].light {
                let color = &mut self.drawn[*index].particle.color;
                *color = shaded(*color, sample(field, &light, *at));
            }
        }
    }

    /// The scene with the particles in their places.
    pub(crate) fn add_to(
        self,
        scene: SceneBundle,
        limits: SceneLimits,
    ) -> Result<SceneBundle, tilewright_scene::Error> {
        if self.drawn.is_empty() {
            return Ok(scene);
        }
        let fits = self.fit(&scene, limits);
        // The world's quads are sorted by the draw they belong to.
        let quads = scene.quads();
        let mut runs: Vec<ParticleRun> = Vec::new();
        let mut particles = Vec::with_capacity(self.drawn.len());
        let mut last = None;
        for place in &self.order {
            let (draw, index) = (place >> DRAW_SHIFT, (place & 0xffff) as usize);
            let drawn = &self.drawn[index];
            if !fits[drawn.rank as usize] {
                continue;
            }
            let before = match last {
                Some((same, before)) if same == draw => before,
                _ => quads.partition_point(|quad| u64::from(quad.painter_order) < draw),
            };
            last = Some((draw, before));
            let texture = drawn.picture.map(|index| self.pictures[index as usize]);
            particles.push(drawn.particle);
            match runs.last_mut() {
                // Only art looks at the texture.
                Some(run)
                    if run.quads == before
                        && (texture.is_none()
                            || run.texture.is_none()
                            || run.texture == texture) =>
                {
                    run.count += 1;
                    run.texture = run.texture.or(texture);
                }
                _ => runs.push(ParticleRun {
                    quads: before,
                    count: 1,
                    texture,
                }),
            }
        }
        scene.with_particles(particles, runs, limits)
    }

    /// Which effects the scene has room for, the most important first: too
    /// many of them never make a view fail.
    fn fit(&self, scene: &SceneBundle, limits: SceneLimits) -> Vec<bool> {
        let viewport = scene.viewport();
        let ranks = self.drawn.iter().map(|drawn| drawn.rank as usize + 1);
        let mut costs = vec![0_u64; ranks.max().unwrap_or(0)];
        let mut pictures = Vec::new();
        for drawn in &self.drawn {
            let bounds = drawn.particle.pixel_bounds(viewport.width, viewport.height);
            let [from, to] = bounds;
            costs[drawn.rank as usize] += u64::from(to[0] - from[0]) * u64::from(to[1] - from[1]);
            pictures.extend(drawn.picture.map(|picture| (drawn.rank, picture)));
        }
        let mut left = limits
            .maximum_raster_samples
            .saturating_sub(scene.raster_samples());
        let mut fits = Vec::with_capacity(costs.len());
        for cost in costs {
            fits.push(cost <= left);
            left -= if cost <= left { cost } else { 0 };
        }
        if pictures.is_empty() {
            return fits;
        }
        pictures.sort_unstable();
        pictures.dedup();
        let of_quads = scene
            .quads()
            .iter()
            .flat_map(|quad| scene.textures_of(quad));
        let mut textures: HashSet<_> = of_quads
            .map(
                |(resource_id, resource_revision, resource_digest)| ParticleTexture {
                    resource_id,
                    resource_revision,
                    resource_digest,
                },
            )
            .collect();
        for (rank, picture) in pictures {
            textures.insert(self.pictures[picture as usize]);
            if textures.len() > MAXIMUM_SCENE_TEXTURES {
                textures.remove(&self.pictures[picture as usize]);
                fits[rank as usize] = false;
            }
        }
        fits
    }
}

/// The place of each effect from the back to the front. They draw whole in this
/// order wherever nothing lies between their particles, and on one tile by rank,
/// as if somebody stood between them. Nothing ever lies between those in front of
/// everything, so they go by rank before all else.
fn from_back(active: &[Active<'_>], projection: Projection) -> Vec<u16> {
    let mut from_back: Vec<_> = active.iter().enumerate().collect();
    from_back.sort_by(|(_, one), (_, other)| {
        let [one_place, other_place] = [one, other].map(|active| {
            let [x, y] = active.now.stand.place.at.tile;
            let (row, depth) = match projection {
                Projection::Isometric { .. } => (tile_of(x) + tile_of(y), x + y),
                Projection::TopDown { .. } => (tile_of(y), y),
            };
            let rank = (active.placed.layer_rank, active.placed.sub_layer);
            ((active.placed.over.then_some(rank), row, rank), depth)
        });
        (one_place.0.cmp(&other_place.0))
            .then(one_place.1.total_cmp(&other_place.1))
            .then(one.id.cmp(&other.id))
    });
    let mut places = vec![0; active.len()];
    for (place, (rank, _)) in (0_u16..).zip(from_back) {
        places[rank] = place;
    }
    places
}

/// How many of the last tiles are kept at hand.
const RECENT: usize = 16;

/// Numbers for the tiles under particles. An effect's particles are over few of
/// them, so the last ones are looked at first.
struct Numbers<Key> {
    last: Vec<(Key, usize)>,
    all: HashMap<Key, usize>,
}

impl<Key> Default for Numbers<Key> {
    fn default() -> Self {
        Self {
            last: Vec::new(),
            all: HashMap::new(),
        }
    }
}

impl<Key: Copy + Eq + Hash> Numbers<Key> {
    /// The number of a tile, which `new` gives if it has none.
    fn of(&mut self, key: Key, new: impl FnOnce() -> usize) -> usize {
        if let Some((_, number)) = self.last.iter().find(|(same, _)| *same == key) {
            return *number;
        }
        let number = *self.all.entry(key).or_insert_with(new);
        if self.last.len() == RECENT {
            self.last.clear();
        }
        self.last.push((key, number));
        number
    }
}

/// Pictures at the end of the quads that learn the light of the tiles under lit
/// particles.
struct Probes {
    /// None without light.
    quad: Option<Quad>,
    /// How high art takes no light of the ground any more, in art pixels.
    high: f64,
    /// How many quads come before them.
    first: usize,
    /// Effects on other surfaces share those of a tile.
    numbers: Numbers<(i16, [i64; 2])>,
}

impl Probes {
    fn new(view: &WorldView, first: usize) -> Self {
        let high = view
            .lighting
            .map_or(1.0, |lighting| f64::from(lighting.fade_height).max(1.0));
        Self {
            quad: view.lighting.map(|_| probe()),
            high,
            first,
            numbers: Numbers::default(),
        }
    }

    /// The one of the tile that a particle is over.
    fn of(&mut self, projector: &Projector, quads: &mut Vec<Quad>, one: &Found) -> Option<usize> {
        let probe = self.quad?;
        let first = self.first;
        Some(self.numbers.of((one.level, one.tile), || {
            let light = projector.light_at(one.tile, [1, 1], one.level, false, PROBE);
            quads.push(Quad { light, ..probe });
            quads.len() - 1 - first
        }))
    }

    /// What [`Particles::lit`] needs of a particle: its probe, and where in the
    /// tile it is.
    fn point(&self, probe: usize, one: &Found) -> (usize, [f64; 3]) {
        let [x, y] = one.inside();
        (probe, [x, y, one.above / self.high])
    }
}

/// A particle in sight, before its place in the order is known.
struct Found {
    particle: Particle,
    /// Its texture's place among the pictures.
    picture: Option<u32>,
    /// Its effect, by its place among those that show.
    rank: u32,
    /// Over which point of the ground it is, and the tile that holds it.
    at: [f64; 2],
    tile: [i64; 2],
    level: i16,
    surface: u16,
    /// In art pixels, from height 0 of the base level.
    height: f64,
    /// The height it comes from, as [`EffectParticle`] has it.
    born: f64,
    /// The height its effect has there, or had.
    from: f64,
    /// In art pixels, from the ground under its effect.
    above: f64,
    /// How far its picture goes down from its middle, in art pixels.
    low: f64,
    /// Its left and its right end, in pixels.
    sides: [f64; 2],
    lit: bool,
    flat: bool,
}

impl Found {
    /// Where in its tile it is.
    fn inside(&self) -> [f64; 2] {
        self.at.map(|value| value - value.floor())
    }
}

impl<'view> Active<'view> {
    /// An effect as it is now, or `None` if nothing of it can show.
    #[allow(clippy::cast_precision_loss)]
    fn new(
        view: &WorldView,
        projector: &Projector,
        id: u32,
        placed: &'view PlacedEffect,
        cut: &[[i64; 2]],
    ) -> Option<Self> {
        let clock = view.clock_millis;
        let age = clock.checked_sub(placed.start_millis)?;
        // Told to end before anything of it was born.
        let first =
            u64::from(placed.effect.first_birth_millis()).saturating_add(placed.start_millis);
        if placed.end_millis.is_some_and(|end| end <= first) {
            return None;
        }
        let part_left =
            |past: u64, length: u64| (past < length).then(|| 1.0 - past as f64 / length as f64);
        // How much is left of it, if it ends at all.
        let mut left = match placed.effect.length_millis() {
            Some(length) => part_left(age, length)?,
            None => 1.0,
        };
        if let Some(past) = placed.end_millis.and_then(|end| clock.checked_sub(end)) {
            left *= part_left(past, u64::from(placed.effect.longest_life_millis()))?;
        }
        let mut moment = EffectMoment {
            clock_millis: clock,
            start_millis: placed.start_millis,
            end_millis: placed.end_millis,
            seed: placed.seed,
            amount: view.effect_style.amount,
        };
        let mut opacity = 1.0;
        if view.effect_style.still {
            let still = u64::from(placed.effect.still_millis());
            moment.clock_millis = placed.start_millis.saturating_add(still);
            moment.end_millis = None;
            opacity = left;
        }
        let stand = placed.way.at(clock, placed.stand());
        let stays = view.effect_style.still || placed.way.is_empty();
        let at = stand.place.at.tile;
        let tile = at.map(tile_of);
        if let Some(cutaway) = view.cutaway {
            let covers =
                stand.level > cutaway.level || (placed.overhead && stand.level == cutaway.level);
            let near = |[x, y]: [i64; 2]| {
                (-1..=1).any(|dx| (-1..=1).any(|dy| cut.binary_search(&[x + dx, y + dy]).is_ok()))
            };
            if covers && near(tile) {
                opacity *= f64::from(cutaway.opacity);
            }
        }
        let camera = view.camera.center;
        let [x, y] = [0, 1].map(|axis| at[axis] - camera[axis]);
        let active = Self {
            placed,
            id,
            moment,
            opacity,
            now: Grounds::new(view, projector).under(stand),
            stays,
            away: x * x + y * y,
        };
        (opacity > 0.0 && active.near_view(&mut Grounds::new(view, projector))).then_some(active)
    }

    /// Whether any of its particles could be in view, wherever chance puts
    /// them.
    fn near_view(&self, grounds: &mut Grounds<'_>) -> bool {
        let projector = grounds.projector;
        let reach = self.placed.effect.reach();
        // The tallest picture for its width.
        let tall = self
            .placed
            .art
            .values()
            .flat_map(|art| &art.frames)
            .map(|frame| f64::from(frame.height) / f64::from(frame.width))
            .fold(1.0, f64::max);
        // Turned art reaches out by its diagonal at most.
        let size = reach.size * (0.5 + 0.5 * tall) * projector.zoom + 2.0;
        let [aside, down] = match projector.projection {
            // The diagonal of a square around it, in half tiles.
            Projection::Isometric {
                tile_width,
                tile_height,
            } => [tile_width, tile_height].map(|side| reach.tiles * f64::from(side)),
            Projection::TopDown { tile_size } => [reach.tiles * f64::from(tile_size); 2],
        };
        let [aside, down] = [aside, down].map(|side| side * projector.zoom + size);
        let mut low = [f64::INFINITY; 2];
        let mut high = [f64::NEG_INFINITY; 2];
        let at = self.now.stand.place.at;
        let mut shows = |its: &Grounded| {
            let place = its.stand.place;
            // What is carried keeps its way from one end toward the other.
            let carried = place.to.map(|to| EffectPoint {
                tile: [0, 1].map(|axis| at.tile[axis] + to.tile[axis] - place.at.tile[axis]),
                height: at.height + to.height - place.at.height,
            });
            let ends = [Some(place.at), place.to].map(|end| (its, end));
            for (its, point) in ends.into_iter().chain([(&self.now, carried)]) {
                let Some(point) = point else { continue };
                let foot = its.screen(projector, point.tile, 0.0);
                let top = foot[1] - (point.height + reach.up) * projector.zoom;
                low = [low[0].min(foot[0] - aside), low[1].min(top - down)];
                high = [high[0].max(foot[0] + aside), high[1].max(foot[1] + down)];
            }
            (0..2).all(|axis| high[axis] >= 0.0 && low[axis] <= projector.viewport[axis])
        };
        // What it left behind may be in view without it, on the way between
        // two places too.
        shows(&self.now)
            || (!self.stays
                && self
                    .placed
                    .way
                    .stands()
                    .any(|stand| shows(&grounds.under(*stand))))
    }

    /// The textures of its emitters' pictures, one for each that has any.
    fn pictures(&self) -> impl Iterator<Item = ParticleTexture> {
        let names = self.placed.effect.art();
        names.filter_map(|(name, _)| {
            let art = self.placed.art.get(name)?;
            Some(ParticleTexture {
                resource_id: art.texture.id,
                resource_revision: art.texture.revision,
                resource_digest: art.texture.digest,
            })
        })
    }

    /// Gives `each` every particle of it that is in view and in sight. Its
    /// first picture will have the place `pictures` among all.
    fn find(
        &self,
        view: &WorldView,
        projector: &Projector,
        pictures: usize,
        mut each: impl FnMut(Found),
    ) {
        let placed = self.placed;
        // Asked for each particle, and right after for its ground.
        let asked = Cell::new((self.moment.clock_millis, self.now.stand));
        let next = Cell::new(0);
        let at = |clock| {
            let (last, stand) = asked.get();
            if self.stays || clock == last {
                return stand;
            }
            let mut step = next.get();
            let stand = placed.way.near(&mut step, clock, placed.stand());
            next.set(step);
            asked.set((clock, stand));
            stand
        };
        let mut grounds = Grounds::new(view, projector);
        placed.effect.particles(
            &self.moment,
            |clock| at(clock).place,
            |one| {
                // What is carried is where the effect is, all else where it
                // was born.
                let its = if self.stays || one.carried {
                    self.now
                } else {
                    grounds.under(at(one.birth_millis))
                };
                if !its.there {
                    return;
                }
                let Stand {
                    place,
                    level,
                    surface,
                } = its.stand;
                let tile = one.place.tile.map(tile_of);
                let fog = view.fog.get(&level);
                if fog.is_some_and(|fog| fog.get(tile) != Visibility::Visible) {
                    return;
                }
                let Some((particle, picture)) = self.picture(projector, &its, &one) else {
                    return;
                };
                let [wide, low] = half(&particle);
                let middle = f64::from(particle.center[0]) / f64::from(PARTICLE_STEPS);
                each(Found {
                    particle,
                    picture: picture.and_then(|own| u32::try_from(pictures + own).ok()),
                    rank: 0,
                    at: one.place.tile,
                    tile,
                    level,
                    surface,
                    height: its.ground + one.place.height,
                    born: its.ground + one.born,
                    from: its.ground + place.at.height,
                    above: one.place.height,
                    low: low / projector.zoom,
                    sides: [middle - wide, middle + wide],
                    lit: one.lit,
                    flat: one.flat,
                });
            },
        );
    }

    /// A particle as the scene has it, and which of the effect's pictures it
    /// shows, or `None` if it is not in view.
    fn picture(
        &self,
        projector: &Projector,
        its: &Grounded,
        one: &EffectParticle<'_>,
    ) -> Option<(Particle, Option<usize>)> {
        let steps = f64::from(PARTICLE_STEPS);
        let screen = |point: EffectPoint| its.screen(projector, point.tile, point.height);
        let at = screen(one.place);
        let long = f64::from(one.size) * projector.zoom * 0.5;
        // A circle on the ground is as much wider than high in the view as a
        // tile is.
        let lying = match projector.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } if one.flat => f64::from(tile_height) / f64::from(tile_width),
            _ => 1.0,
        };
        let mut picture = None;
        let (half, turn, shape) = match one.look {
            ParticleLook::Spot => ([long, long * lying], Particle::UPRIGHT, ParticleShape::Spot),
            ParticleLook::Ring => ([long, long * lying], Particle::UPRIGHT, ParticleShape::Ring),
            ParticleLook::Streak {
                long: times,
                toward,
            } => {
                let ahead = screen(toward);
                let turn = Particle::turn_toward([ahead[0] - at[0], ahead[1] - at[1]]);
                ([long, long / times], turn, ParticleShape::Streak)
            }
            ParticleLook::Flake { turn } => {
                let turn = if one.flat {
                    Particle::UPRIGHT
                } else {
                    Particle::turn_toward(circle(turn))
                };
                ([long, long * lying], turn, ParticleShape::Flake)
            }
            ParticleLook::Art { name, frame } => {
                let art = self.placed.art.get(name)?;
                let frame = *art.frames.get(usize::from(frame))?;
                let mut names = self.placed.effect.art();
                picture = names.position(|(other, _)| other == name);
                let high = long * f64::from(frame.height) / f64::from(frame.width);
                (
                    [long, high * lying],
                    Particle::UPRIGHT,
                    ParticleShape::Art(frame),
                )
            }
        };
        let [red, green, blue, opacity] = one.color;
        // The casts saturate, and what is far away is left out below.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let particle = Particle {
            center: at.map(|value| (value * steps + 0.5).floor() as i32),
            half: half.map(|value| {
                ((value * steps + 0.5).floor() as u16).clamp(1, MAXIMUM_PARTICLE_HALF)
            }),
            turn,
            color: [
                red,
                green,
                blue,
                (f64::from(opacity) * self.opacity + 0.5).floor() as u8,
            ],
            shine: one.shine,
            shape,
        };
        // A scene takes no particle that is farther off, seen or not.
        let far = (projector.maximum_span + SPAN_MARGIN_PX) * 2.0 * steps;
        let near = particle
            .center
            .iter()
            .all(|value| f64::from(*value).abs() <= far);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let [width, height] = projector.viewport.map(|side| side as u32);
        let [from, to] = particle.pixel_bounds(width, height);
        (near && particle.color[3] > 0 && from[0] < to[0] && from[1] < to[1])
            .then_some((particle, picture))
    }
}

/// How far a particle's picture goes aside and down from its middle, in pixels.
fn half(particle: &Particle) -> [f64; 2] {
    let [across, down] = particle.turn.map(|axis| f64::from(axis).abs());
    let [long, wide] = particle.half.map(f64::from);
    [across * long + down * wide, down * long + across * wide]
        .map(|half| half / f64::from(PARTICLE_TURN_ONE) / f64::from(PARTICLE_STEPS))
}

/// A picture that only learns the light of a tile. It is gone before there is
/// a scene, so nobody misses its texture.
fn probe() -> Quad {
    Quad::from(Sprite {
        semantic_id: SemanticId(0),
        resource_id: ResourceId(0),
        resource_revision: 0,
        resource_digest: Digest256([0; 32]),
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
        frame: None,
        depth: 0,
        painter_order: 0,
        color: [1.0; 4],
        sampling: Sampling::Nearest,
        layer: Layer::World,
    })
}

#[allow(clippy::cast_possible_truncation)]
pub(crate) fn tile_of(value: f64) -> i64 {
    value.floor() as i64
}

/// The tiles whose ground or roof the cutaway cut, sorted, if any effect may
/// go with them.
fn cut_tiles(view: &WorldView, objects: &[&WorldObject], cut: &[bool]) -> Vec<[i64; 2]> {
    let mut opened = Vec::new();
    for (object, _) in objects.iter().zip(cut).filter(|(_, cut)| **cut) {
        if object.overhead || object.anchor == Anchor::Ground {
            opened.extend(tiles(object));
        }
    }
    if view.cutaway.is_some() {
        opened.sort_unstable();
        opened.dedup();
    }
    opened
}

/// A tile's height at a point in it, from those of its corners.
fn blend([back, right, front, left]: &[f64; 4], [east, south]: [f64; 2]) -> f64 {
    let far = back + (right - back) * east;
    let near = left + (front - left) * east;
    far + (near - far) * south
}

/// A tile with particles over it: the level and the surface of their effects,
/// and its place.
type TileKey = (i16, u16, [i64; 2]);

/// Where particles go among what stands on their tile.
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct SpotRank {
    layer_rank: u16,
    sub_layer: i16,
    /// Nearer to the viewer than the middle of the tile, or than an effect that
    /// moves.
    front: bool,
    /// How many diagonals of tiles in front it goes: see [`Self::beside`].
    ahead: i64,
}

impl SpotRank {
    /// What lies on the ground is under all that stands there.
    const LYING: Self = Self {
        layer_rank: 0,
        sub_layer: i16::MIN,
        front: false,
        ahead: 0,
    };

    fn new(projection: Projection, active: &Active<'_>, one: &Found) -> Self {
        if one.flat {
            return Self::LYING;
        }
        let depth = |at: [f64; 2]| match projection {
            Projection::Isometric { .. } => at[0] + at[1],
            Projection::TopDown { .. } => at[1] + 0.5,
        };
        let mut rank = Self {
            layer_rank: active.placed.layer_rank,
            sub_layer: active.placed.sub_layer,
            front: depth(one.inside()) >= 1.0,
            ahead: 0,
        };
        let Stand {
            place,
            level,
            surface,
        } = active.now.stand;
        if !active.stays && (level, surface) == (one.level, one.surface) {
            let before = depth(one.at) >= depth(place.at.tile);
            rank.beside(projection, place.at.tile, one, before);
        }
        rank
    }

    /// Whoever carries an effect along stands on one tile and walks all over
    /// it, and is drawn by the tile. So the particles near its feet are behind
    /// or in front of those, and not of the middle of the tile. In isometric
    /// views, those right beside that tile may have to go along with it.
    fn beside(&mut self, projection: Projection, feet: [f64; 2], one: &Found, before: bool) {
        let row = |tile: [i64; 2]| match projection {
            Projection::Isometric { .. } => tile[0] + tile[1],
            Projection::TopDown { .. } => tile[1],
        };
        let near = (0..2).all(|axis| (one.at[axis] - feet[axis]).abs() < 1.0);
        let ahead = row(feet.map(tile_of)) - row(one.tile);
        // By its tile it is in front of the feet, or behind them, already.
        let known = if before { ahead < 0 } else { ahead > 0 };
        if near && !known {
            (self.front, self.ahead) = (before, ahead);
        }
    }
}

/// How many rows of tiles in front of a particle can cover it or be under it.
const REACH: i64 = 8;

/// [`REACH`] as a count.
const ROWS: usize = 8;

/// Most tiles of one object that are looked at one by one. Of a larger one
/// only the front tile counts.
const MOST_TILES: i64 = 4_096;

/// How many tiles an [`Area`] numbers at most, and how many more for each
/// particle and each draw.
const CELLS: [usize; 2] = [1_024, 4];

#[cfg(test)]
thread_local! {
    /// Searches for every tile and looks at all ground in front, which takes
    /// longer and has to come to the same.
    pub(crate) static LOOK_AT_ALL: Cell<bool> = const { Cell::new(false) };
    /// How often places between things were looked for.
    pub(crate) static SEARCHES: Cell<u32> = const { Cell::new(0) };
}

/// The tiles around the particles, numbered along y and then along x, so that
/// nobody has to search for the draws on one.
struct Area {
    first: [i64; 2],
    size: [i64; 2],
}

impl Area {
    /// The tiles from the first to the last, with this many particles and draws.
    /// If these are few and far apart, searching takes less time, and it numbers
    /// none.
    fn new(first: [i64; 2], last: [i64; 2], count: usize) -> Self {
        let size = [0, 1].map(|axis| last[axis] - first[axis] + 1);
        let most = CELLS[0].saturating_add(CELLS[1].saturating_mul(count));
        let cells = usize::try_from(size[0].saturating_mul(size[1]));
        let few = cells.is_ok_and(|cells| cells <= most);
        #[cfg(test)]
        let few = few && !LOOK_AT_ALL.get();
        Self {
            first,
            size: if few { size } else { [0; 2] },
        }
    }

    fn cells(&self) -> usize {
        usize::try_from(self.size[0] * self.size[1]).unwrap_or(0)
    }

    fn cell(&self, tile: [i64; 2]) -> Option<usize> {
        let [x, y] = [0, 1].map(|axis| tile[axis] - self.first[axis]);
        let inside = (0..self.size[0]).contains(&x) && (0..self.size[1]).contains(&y);
        inside.then(|| usize::try_from(x * self.size[1] + y).unwrap_or(0))
    }

    /// Sorts draws, which come in their order, by their tiles: those on each tile
    /// of the area in turn, and then all others. Also gives where each of these
    /// begins.
    fn sort(&self, draws: &[([i64; 2], u32)]) -> (Vec<([i64; 2], u32)>, Vec<u32>) {
        let others = self.cells();
        let cell = |tile| self.cell(tile).unwrap_or(others);
        let mut starts = vec![0; others + 1];
        for (tile, _) in draws {
            starts[cell(*tile)] += 1;
        }
        let mut end = 0;
        for start in &mut starts {
            end += *start;
            *start = end;
        }
        let mut places = vec![([0; 2], 0); draws.len()];
        for draw in draws.iter().rev() {
            let start = &mut starts[cell(draw.0)];
            *start -= 1;
            places[*start as usize] = *draw;
        }
        let (inside, outside) = places.split_at_mut(starts[others] as usize);
        debug_assert!(inside.is_sorted(), "the draws came in another order");
        outside.sort_unstable();
        (places, starts)
    }
}

/// More than the coordinates of any two tiles differ by.
#[allow(clippy::cast_precision_loss)]
const FAR: f64 = 4.0 * MAXIMUM_TILE_COORDINATE as f64;

/// The part whose tile a part is on.
fn sorts(part: Part) -> Part {
    match part {
        Part::LastPixels(side, slot, _) => Part::Strip(side, slot),
        _ => part,
    }
}

/// How far standing art reaches to the left and to the right, in art pixels, in
/// any frame.
fn ends(projector: &Projector, view: &WorldView, object: &WorldObject) -> Option<[f64; 2]> {
    let Projection::Isometric { tile_width, .. } = projector.projection else {
        return None;
    };
    let half = f64::from(tile_width) * 0.5;
    let (front, _) = large::place(object, Part::Whole, None);
    let (_, _, middle, reach) = holds_back(projector, view, object, front, false, half, 1.0, 1.0)?;
    Some([middle - reach, middle + reach])
}

/// How far a part of standing art with these [`ends`] reaches.
#[allow(clippy::cast_precision_loss)]
fn span(
    projector: &Projector,
    object: &WorldObject,
    [left, right]: [f64; 2],
    part: Part,
    strips: Option<Strips>,
) -> Option<[f64; 2]> {
    let Projection::Isometric { tile_width, .. } = projector.projection else {
        return None;
    };
    let half = f64::from(tile_width) * 0.5;
    let (front, _) = large::place(object, Part::Whole, None);
    let counts = match part {
        // Those under floors are not limited in number.
        Part::LastPixels(..) => object.footprint,
        _ => strips.map_or([1; 2], |strips| strips.counts),
    };
    let [column, _] = projector.world(front[0] as f64, front[1] as f64, 0.0);
    let [low, high] = large::halves(part, counts).map(|halves| column + halves * half);
    Some([low.max(left), high.min(right)])
}

/// What draws on the tiles around the particles.
struct Around<'view> {
    view: &'view WorldView,
    objects: &'view [&'view WorldObject],
    projector: &'view Projector,
    order: &'view Order,
    /// Which objects the cutaway opens.
    cut: &'view [bool],
    area: Area,
    /// Tiles and the draws on them, as [`Area::sort`] gives them. The strips of
    /// large art are on the tiles below them.
    places: Vec<([i64; 2], u32)>,
    /// Where those of each tile of the area begin, and those of all others.
    starts: Vec<u32>,
    /// For each tile of the area what [`Self::peak`] gives, once somebody asked.
    peaks: Vec<OnceCell<f64>>,
    /// For each of the places, the corners of its ground in art pixels, once
    /// somebody asked.
    corners: Vec<OnceCell<[f64; 4]>>,
    /// The [`ends`] of each object that stands near the particles.
    ends: Vec<Option<[f64; 2]>>,
    /// How far aside of its front tile the widest standing art reaches, in art
    /// pixels.
    widest: f64,
}

/// A tile with particles over it, and the ground around it.
struct Tile {
    key: TileKey,
    /// The height of its diamond, or `None` in top-down views.
    diamond: Option<f64>,
    /// In top-down views, the heights of the decks and floors that are there.
    floors: Vec<f64>,
    /// The first draw after the flat ground of the rows from the second one
    /// in front on, once somebody asked.
    ground: [OnceCell<u32>; ROWS],
    /// The own ground.
    floor: Option<[f64; 4]>,
    /// What [`Around::rises`] gives.
    rises: Vec<Rise>,
    /// The height of the lowest particle, as [`Found::height`] but not under the
    /// own ground.
    lowest: f64,
    /// How many rows in front the particles reach on flat ground, counted from
    /// the back corner of the tile, and how far to both sides, in pixels.
    rows: f64,
    sides: [f64; 2],
    spots: Vec<(SpotRank, Spot)>,
    /// The probe of the tile, once somebody asked for its light.
    probe: Option<usize>,
}

/// Where in the order particles of one rank over a tile may go.
struct Spot {
    /// The first draw after what is behind them by its tile and rank.
    natural: u32,
    /// After what they must not be behind.
    least: u32,
    /// The first standing art in front that they may touch.
    stop: u32,
    /// In top-down views, the heights of the higher surfaces over the tile,
    /// each with the first draw after what is behind those right under it.
    roofs: Vec<(f64, u32)>,
}

/// Ground that may be in front of a particle.
struct Rise {
    /// How many tiles on it is.
    on: [i64; 2],
    draw: u32,
    /// The draws of the last pixels right before all floors of its diagonal,
    /// once somebody asked.
    last_pixels: OnceCell<[u32; 2]>,
    corners: [f64; 4],
    highest: f64,
    /// Solid down to the bottom, as a level's own ground is. A deck, or the
    /// floor of another level, has room under it.
    solid: bool,
    /// The ground the effect itself is on.
    own: bool,
    /// Of a higher level or surface than the effect's.
    above: bool,
}

impl<'view> Around<'view> {
    #[allow(clippy::cast_precision_loss)]
    fn new(
        (view, objects): (&'view WorldView, &'view [&'view WorldObject]),
        projector: &'view Projector,
        order: &'view Order,
        cut: &'view [bool],
        found: &[Found],
    ) -> Self {
        #[cfg(test)]
        SEARCHES.set(SEARCHES.get() + 1);
        let mut first = [i64::MAX; 2];
        let mut last = [i64::MIN; 2];
        for one in found {
            for axis in 0..2 {
                first[axis] = first[axis].min(one.tile[axis]);
                last[axis] = last[axis].max(one.tile[axis].saturating_add(REACH));
            }
        }
        let isometric = matches!(projector.projection, Projection::Isometric { .. });
        if isometric {
            // Wide ones reach as far aside.
            first = first.map(|first| first.saturating_sub(REACH));
            last = last.map(|last| last.saturating_add(REACH));
        }
        // Seen from above, only the decks and floors over effects matter.
        let lowest = found.iter().map(|one| (one.level, one.surface)).min();
        let mut places = Vec::new();
        let mut all_ends = vec![None; objects.len()];
        let mut widest = 0.0_f64;
        for (index, (.., draw)) in (0_u32..).zip(&order.entries) {
            let object = objects[draw.object as usize];
            // What the cutaway took away covers nothing, nor does somebody in
            // the fog.
            let hidden =
                object.anchor == Anchor::Standing && Sight::of(view, object, false).opacity <= 0.0;
            let on = Some((object.level, object.surface));
            if draw.repeat
                || hidden
                // Like ground, it draws before all who stand.
                || matches!(draw.part, Part::Band(..))
                || (object.anchor == Anchor::Ground && !isometric && on <= lowest)
                || cut.get(draw.object as usize) == Some(&true)
            {
                continue;
            }
            let end = [0, 1].map(|axis| object.tile[axis] + i64::from(object.footprint[axis]) - 1);
            let mut from = [0, 1].map(|axis| object.tile[axis].max(first[axis]));
            let to = [0, 1].map(|axis| end[axis].min(last[axis]));
            if from[0] > to[0] || from[1] > to[1] {
                continue;
            }
            if (to[0] - from[0] + 1).saturating_mul(to[1] - from[1] + 1) > MOST_TILES {
                from = to;
            }
            let strips = large::strips_of(&order.strips, draw.object);
            let (own, _) = large::place(object, sorts(draw.part), strips);
            if isometric && object.anchor == Anchor::Standing {
                let [column, _] = projector.world(own[0] as f64, own[1] as f64, 0.0);
                let its = &mut all_ends[draw.object as usize];
                // Going through all frames takes long, so once an object.
                *its = its.or_else(|| ends(projector, view, object));
                let span = its.and_then(|its| span(projector, object, its, draw.part, strips));
                if let Some([left, right]) = span {
                    widest = widest.max(column - left).max(right - column);
                }
            }
            if matches!(draw.part, Part::Whole) {
                for y in from[1]..=to[1] {
                    places.extend((from[0]..=to[0]).map(|x| ([x, y], index)));
                }
                continue;
            }
            // Its own tile also if the object has too many of them.
            places.push((own, index));
            let Part::Strip(..) = draw.part else {
                continue;
            };
            let counts = strips.map_or([1; 2], |strips| strips.counts);
            let halves = large::halves(draw.part, counts);
            for y in from[1]..=to[1] {
                #[allow(clippy::cast_possible_truncation)]
                let [low, high] = halves.map(|half| {
                    // Tiles are two halves wide.
                    let column = half.clamp(-FAR, FAR) as i64;
                    (column + (end[0] - end[1]) + y).clamp(from[0] - 1, to[0] + 1)
                });
                let tiles = (low.max(from[0])..=high.min(to[0])).map(|x| [x, y]);
                places.extend(tiles.filter(|tile| *tile != own).map(|tile| (tile, index)));
            }
        }
        let area = Area::new(first, last, found.len() + places.len());
        let (places, starts) = area.sort(&places);
        let corners = places.iter().map(|_| OnceCell::new()).collect();
        Self {
            view,
            objects,
            projector,
            order,
            cut,
            peaks: vec![OnceCell::new(); area.cells()],
            area,
            places,
            starts,
            corners,
            ends: all_ends,
            widest,
        }
    }

    /// How far a part of standing art reaches to the left and to the right, in
    /// art pixels, in any frame.
    fn span(&self, index: u32, part: Part, strips: Option<Strips>) -> Option<[f64; 2]> {
        let object = self.objects[index as usize];
        span(
            self.projector,
            object,
            self.ends[index as usize]?,
            part,
            strips,
        )
    }

    /// The draws on the tiles from `first` to `last` along y, with their tiles,
    /// their objects and their places in the list. These tiles are all in the
    /// area, or there is only one.
    fn on(
        &self,
        first: [i64; 2],
        last: i64,
    ) -> impl Iterator<Item = (usize, i64, u32, &'view WorldObject)> {
        let others = self.starts[self.area.cells()] as usize;
        let (start, end) = if let Some(cell) = self.area.cell(first) {
            (self.starts[cell] as usize, others)
        } else {
            let before = self.places[others..].partition_point(|(tile, _)| *tile < first);
            (others + before, self.places.len())
        };
        let places = self.places[start..end].iter().enumerate();
        places
            .take_while(move |(_, ([x, y], _))| *x == first[0] && *y <= last)
            .map(move |(index, ([_, y], draw))| {
                let object = self.order.entries[*draw as usize].2.object;
                (start + index, *y, *draw, self.objects[object as usize])
            })
    }

    /// A draw, and the strips of its object.
    fn part(&self, draw: u32) -> (Draw, Option<Strips>) {
        let draw = self.order.entries[draw as usize].2;
        (draw, large::strips_of(&self.order.strips, draw.object))
    }

    /// The place before a floor that covers a particle, and before the last
    /// pixels there of what stands in front of it. Those draw before all floors
    /// of the diagonal, in the order of what they belong to.
    fn under(&self, rise: &Rise, standing: &OrderKey) -> u32 {
        if !self.view.cut_at_floors {
            return rise.draw;
        }
        let [first, end] = *rise.last_pixels.get_or_init(|| {
            let first = OrderKey {
                rank: 0,
                sub_layer: i16::MIN,
                column: i64::MIN,
                ..self.order.entries[rise.draw as usize].0
            };
            let after = OrderKey {
                column: i64::MIN + 1,
                ..first
            };
            [self.before(&first), self.before(&after)]
        });
        let last_pixels = &self.order.entries[first as usize..end as usize];
        let behind =
            last_pixels.partition_point(|(_, own, _)| own.is_none_or(|own| own <= *standing));
        if behind == last_pixels.len() {
            return rise.draw;
        }
        u32::try_from(behind).map_or(rise.draw, |behind| rise.draw.min(first + behind))
    }

    /// Whether a floor ends the art of a draw below what is on this level and
    /// surface.
    fn ends_below(&self, draw: &Draw, strips: Option<Strips>, on: (i16, u16)) -> bool {
        let object = self.objects[draw.object as usize];
        if (object.level, object.surface) >= on {
            return false;
        }
        let lists = [&self.order.cuts, &self.order.short];
        let mut found = lists
            .into_iter()
            .filter_map(|cuts| storeys::over(cuts, draw.object));
        let Some(floors) = found.next() else {
            return false;
        };
        let counts = strips.map_or([1; 2], |strips| strips.counts);
        let [low, high] = large::halves(draw.part, counts);
        let tiles = [0, 1].into_iter().flat_map(|side| {
            let slots = 0..object.footprint[side];
            let below = slots.filter(move |slot| {
                let [near, far] = [f64::from(*slot), f64::from(*slot) + 1.0];
                if side == 0 {
                    -far < high && -near > low
                } else {
                    near < high && far > low
                }
            });
            below.map(move |slot| (side, usize::from(slot)))
        });
        floors.ends_below(self.view, self.objects, self.cut, tiles, on)
    }

    /// The corners of the ground at a place in the list.
    fn ground(&self, place: usize, object: &WorldObject) -> [f64; 4] {
        *self.corners[place].get_or_init(|| {
            let scale = f64::from(self.projector.stretch.pixels_per_unit);
            let corners = self.projector.ground_corners(self.view, object);
            corners.map(|height| height * scale)
        })
    }

    /// How high the ground rises on a tile and the two to both sides of it along
    /// y, or no limit if they are not all in the area.
    fn peak(&self, [x, y]: [i64; 2]) -> f64 {
        let [first, last] = [[x, y - 2], [x, y + 2]];
        let [Some(_), Some(cell), Some(_)] = [first, [x, y], last].map(|at| self.area.cell(at))
        else {
            return f64::INFINITY;
        };
        *self.peaks[cell].get_or_init(|| {
            self.on(first, last[1])
                .filter(|(.., object)| object.anchor != Anchor::Standing)
                .flat_map(|(place, _, _, object)| self.ground(place, object))
                .fold(f64::NEG_INFINITY, f64::max)
        })
    }

    /// How many draws come before a key.
    fn before(&self, key: &OrderKey) -> u32 {
        let entries = &self.order.entries;
        let count = entries.partition_point(|(own, ..)| own < key);
        u32::try_from(count).unwrap_or(u32::MAX)
    }

    /// The place of standing art on a tile, before or after all others of its
    /// rank.
    fn standing(&self, (level, surface, [x, y]): TileKey, rank: SpotRank) -> OrderKey {
        let key = OrderKey {
            storey: 0,
            group: 1,
            primary: x + y + 1 + rank.ahead,
            level,
            after: surface,
            phase: 1,
            surface,
            rank: u32::from(rank.layer_rank),
            sub_layer: rank.sub_layer,
            row: 0,
            column: if rank.front { i64::MAX } else { i64::MIN },
        };
        match self.projector.projection {
            Projection::Isometric { .. } => key,
            Projection::TopDown { .. } => OrderKey {
                storey: level,
                group: u32::MAX,
                primary: y,
                level: 0,
                after: 0,
                phase: 0,
                surface: 0,
                ..key
            },
        }
    }

    fn tile(&self, key: TileKey) -> Tile {
        let mut tile = Tile {
            key,
            diamond: None,
            floors: Vec::new(),
            ground: [const { OnceCell::new() }; ROWS],
            floor: None,
            rises: Vec::new(),
            lowest: f64::INFINITY,
            rows: 0.0,
            sides: [f64::INFINITY, f64::NEG_INFINITY],
            spots: Vec::new(),
            probe: None,
        };
        let Projection::Isometric { tile_height, .. } = self.projector.projection else {
            self.look_up(&mut tile);
            return tile;
        };
        tile.diamond = Some(f64::from(tile_height));
        let (level, surface, [x, y]) = key;
        let is_own = |object: &WorldObject| (object.level, object.surface) == (level, surface);
        let is_ground = |object: &WorldObject| object.anchor == Anchor::Ground;
        tile.floor = self
            .on([x, y], y)
            .find(|(_, _, _, object)| is_ground(object) && is_own(object))
            .map(|(place, _, _, object)| self.ground(place, object));
        tile
    }

    /// The ground near in front of a tile that rises above the own ground and the
    /// lowest particle, once all particles over the tile are taken.
    fn rises(&self, tile: &Tile) -> Vec<Rise> {
        let mut rises = Vec::new();
        if tile.diamond.is_none() {
            return rises;
        }
        let (level, surface, [x, y]) = tile.key;
        let is_own = |object: &WorldObject| (object.level, object.surface) == (level, surface);
        let is_ground = |object: &WorldObject| object.anchor == Anchor::Ground;
        let floor = tile.floor.map_or(f64::NEG_INFINITY, |floor| {
            floor.into_iter().fold(f64::INFINITY, f64::min)
        });
        // What is no higher than the lowest of them covers none.
        let lowest = floor.max(tile.lowest);
        #[cfg(test)]
        let lowest = if LOOK_AT_ALL.get() { floor } else { lowest };
        for i in 0..=REACH {
            let across = [x + i, y + (i - 2).max(0)];
            if self.peak([x + i, y + i]) <= if i == 0 { floor } else { lowest } {
                continue;
            }
            for (place, at, draw, object) in self.on(across, y + (i + 2).min(REACH)) {
                if object.anchor == Anchor::Standing {
                    continue;
                }
                let corners = self.ground(place, object);
                let highest = corners.into_iter().fold(f64::NEG_INFINITY, f64::max);
                let on = [i, at - y];
                // A deck over the tile itself may also end those above it.
                if highest > if on == [0, 0] { floor } else { lowest } {
                    rises.push(Rise {
                        on,
                        draw,
                        last_pixels: OnceCell::new(),
                        corners,
                        highest,
                        solid: object.level == level && object.surface == 0,
                        own: on == [0, 0] && is_ground(object) && is_own(object),
                        above: (object.level, object.surface) > (level, surface),
                    });
                }
            }
        }
        rises
    }

    /// Finds the decks and floors over a tile seen from above.
    fn look_up(&self, tile: &mut Tile) {
        let (level, surface, [x, y]) = tile.key;
        let scale = f64::from(self.projector.stretch.pixels_per_unit);
        // Only where there is one: a level's heights go on beside its floor,
        // and a cutaway leaves the heights of what it took.
        tile.floors = self
            .on([x, y], y)
            .filter(|(_, _, _, object)| {
                object.anchor == Anchor::Ground && (object.level, object.surface) > (level, surface)
            })
            .map(|(_, _, _, object)| {
                let terrain = Terrain::at(self.view, object.level, object.surface);
                let height = terrain.heights.get(x, y).unwrap_or(0);
                (f64::from(height) + terrain.elevation) * scale
            })
            .collect();
    }

    fn spot(&self, tile: &Tile, rank: SpotRank) -> Spot {
        let (level, surface, [x, y]) = tile.key;
        let mut least = 0;
        for (_, _, index, object) in self.on([x, y], y) {
            let (draw, strips) = self.part(index);
            if object.anchor == Anchor::Standing
                && (object.level, object.surface) == (level, surface)
                && !matches!(draw.part, Part::LastPixels(..))
            {
                let own = (object.layer_rank, object.sub_layer);
                let rank_of = (rank.layer_rank, rank.sub_layer);
                if own < rank_of || (own == rank_of && rank.front) {
                    let end = strips.map_or(Some(index), |strips| {
                        self.last_strip(tile, draw.object, strips)
                    });
                    least = least.max(end.map_or(0, |end| end + 1));
                }
            }
        }
        let standing = self.standing(tile.key, rank);
        let natural = self.before(&standing);
        let stop = if tile.rows >= 2.0 {
            self.stop(tile, natural.max(least), &standing)
        } else {
            u32::MAX
        };
        let roofs = if tile.diamond.is_none() {
            self.roofs(tile.key, &standing)
        } else {
            Vec::new()
        };
        Spot {
            natural,
            least,
            stop,
            roofs,
        }
    }

    /// The surfaces over a tile seen from above. As for objects, particles go
    /// right before the lowest one that is above them.
    fn roofs(&self, (level, surface, [x, y]): TileKey, standing: &OrderKey) -> Vec<(f64, u32)> {
        let scale = f64::from(self.projector.stretch.pixels_per_unit);
        let own = Terrain::at(self.view, level, surface);
        let above = (
            Bound::Excluded((level, surface)),
            Bound::Included((level, u16::MAX)),
        );
        let surfaces = self.view.surfaces.range(above);
        surfaces
            .filter_map(|((_, surface), heights)| {
                let height = (f64::from(heights.get(x, y)?) + own.elevation) * scale;
                let before = self.before(&OrderKey {
                    group: 2 * u32::from(*surface) - 1,
                    ..*standing
                });
                Some((height, before))
            })
            .collect()
    }

    /// The last strip of large art that the particles over a tile meet from
    /// left to right, if any.
    fn last_strip(&self, tile: &Tile, index: u32, strips: Strips) -> Option<u32> {
        let object = self.objects[index as usize];
        let met = strips.parts().filter_map(|part| {
            if !matches!(part, Part::Strip(..)) || !self.meets(tile, index, part, Some(strips)) {
                return None;
            }
            let (own, _) = large::place(object, part, Some(strips));
            let mut on = self.on(own, own[1]);
            on.find_map(|(_, _, draw, _)| {
                let other = self.order.entries[draw as usize].2;
                (other.object == index && other.part == part).then_some(draw)
            })
        });
        met.max()
    }

    /// Whether the particles over a tile meet a part of standing art from left
    /// to right.
    fn meets(&self, tile: &Tile, index: u32, part: Part, strips: Option<Strips>) -> bool {
        let [left, right] = tile.sides;
        // By all of its frames, in view or not, so that neither the camera nor
        // an animation changes the order.
        let art = self.span(index, part, strips);
        art.is_some_and(|art| {
            let [from, to] = art.map(|across| self.projector.screen([across, 0.0])[0]);
            from < to && from < right && to > left
        })
    }

    /// The first draw from `first` on of standing art that the particles over
    /// a tile may touch: what is at most half a tile aside of the way to the
    /// viewer, and what they meet from left to right. Of large art, only the
    /// strips count that are above such tiles. `standing` is their place.
    fn stop(&self, tile: &Tile, first: u32, standing: &OrderKey) -> u32 {
        let back = standing.primary <= tile.key.2[0] + tile.key.2[1];
        let Projection::Isometric { tile_width, .. } = self.projector.projection else {
            return u32::MAX;
        };
        let half = f64::from(tile_width) * 0.5;
        let (level, surface, [x, y]) = tile.key;
        let aside = self.aside(tile, half);
        #[allow(clippy::cast_precision_loss)]
        let [column, _] = self.projector.world(x as f64, y as f64, 0.0);
        let [left, right] = [column - half, column + half];
        let mut stop = u32::MAX;
        // Those who go behind the feet beside them must stop there.
        let beside = [[x - 1, y], [x, y - 1]].map(|tile| (0, tile, tile[1]));
        let beside = beside.into_iter().take(if back { 2 } else { 0 });
        let ahead = (-aside..=REACH).map(|i| {
            let across = [x + i, y + (i - aside).max(-i)];
            (i, across, y + (i + aside).min(REACH - i))
        });
        for (i, across, last) in beside.chain(ahead) {
            for (_, at, draw, object) in self.on(across, last) {
                if object.anchor != Anchor::Standing || !(first..stop).contains(&draw) {
                    continue;
                }
                let (part, strips) = self.part(draw);
                let (_, own, _) = self.order.entries[draw as usize];
                // Last pixels of what is not in front.
                if own.is_some_and(|own| own <= *standing) {
                    continue;
                }
                let near = match part.part {
                    Part::Strip(..) => (self.span(part.object, part.part, strips))
                        .is_some_and(|[from, to]| from < to && from < right && to > left),
                    Part::LastPixels(..) => false,
                    _ => (at - y - i).abs() <= 1,
                };
                if (near || self.meets(tile, part.object, part.part, strips))
                    // What a floor under them ends does not reach them.
                    && !self.ends_below(&part, strips, (level, surface))
                {
                    stop = draw;
                }
            }
        }
        stop
    }

    /// How many half tiles aside the particles over a tile can touch what
    /// stands there.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn aside(&self, tile: &Tile, half: f64) -> i64 {
        let (_, _, [x, y]) = tile.key;
        let middle = self.projector.world(x as f64 + 0.5, y as f64 + 0.5, 0.0);
        let [middle, _] = self.projector.screen(middle);
        let [left, right] = tile.sides;
        let reach = (middle - left).max(right - middle) / self.projector.zoom + self.widest;
        let aside = (reach / half).ceil() as i64;
        aside.min(REACH)
    }
}

impl Tile {
    /// Notes how far one of the particles over it reaches.
    fn take(&mut self, one: &Found) {
        let Some(diamond) = self.diamond else {
            return;
        };
        let [from, to] = self.sides;
        self.sides = [from.min(one.sides[0]), to.max(one.sides[1])];
        let [x, y] = one.inside();
        let floor = self.floor.map(|floor| blend(&floor, [x, y]));
        let height = floor.map_or(one.height, |floor| one.height.max(floor));
        self.lowest = self.lowest.min(height);
        let lift = floor.map_or(0.0, |floor| height - floor);
        let rows = (x + y + 2.0 * (one.low - lift) / diamond).ceil() - 1.0;
        self.rows = self.rows.max(rows);
    }

    /// The place of a rank, once all particles over the tile are taken.
    fn spot(&mut self, around: &Around<'_>, rank: SpotRank) -> usize {
        let spot = self.spots.binary_search_by_key(&rank, |(rank, _)| *rank);
        spot.unwrap_or_else(|at| {
            let spot = around.spot(self, rank);
            self.spots.insert(at, (rank, spot));
            at
        })
    }

    /// The first draw after the flat ground of a row of tiles in front.
    fn after_row(&self, around: &Around<'_>, row: usize) -> u32 {
        *self.ground[row].get_or_init(|| {
            let standing = around.standing(self.key, SpotRank::LYING);
            around.before(&OrderKey {
                // The first is one row past the one its own tile meets.
                primary: standing.primary + 1 + i64::try_from(row).unwrap_or(REACH),
                // Also what only waits for those under this deck.
                after: self.key.1,
                phase: 0,
                rank: u32::MAX,
                sub_layer: i16::MAX,
                row: i64::MAX,
                column: i64::MAX,
                ..standing
            })
        })
    }

    /// How many draws come before a particle here, or `None` if it has come to
    /// a deck or a floor from below or from above. `inside` is its place in
    /// the tile.
    fn draw(&self, around: &Around<'_>, spot: usize, inside: [f64; 2], one: &Found) -> Option<u32> {
        let Found {
            height, low, from, ..
        } = *one;
        let (rank, spot) = &self.spots[spot];
        let rank = *rank;
        // From below, one that touches it shows on top already. A large one
        // low under it may, or a blast under a bridge would show nothing.
        // What comes from above it, as snow does, lands on it.
        let through = |roof: f64| {
            if one.born >= roof {
                height < roof
            } else {
                from < roof && roof < height + low.min((roof - from) / 2.0)
            }
        };
        let Some(diamond) = self.diamond else {
            if self.floors.iter().any(|roof| through(*roof)) {
                return None;
            }
            let covers = spot.roofs.iter().find(|(roof, _)| *roof > height);
            let roof = covers.map_or(u32::MAX, |(_, draw)| *draw);
            return Some(spot.natural.max(spot.least).min(roof));
        };
        let own = self.rises.iter().filter(|rise| rise.on == [0, 0]);
        let mut roof = f64::INFINITY;
        for rise in own.filter(|rise| rise.above) {
            let own = blend(&rise.corners, inside);
            if through(own) {
                return None;
            }
            if own > height {
                roof = roof.min(own);
            }
        }
        let [x, y] = inside;
        // Never under the ground that is right below it.
        let floor = self.floor.map(|floor| blend(&floor, inside));
        let height = floor.map_or(height, |floor| height.max(floor));
        let mut place = spot.natural;

        // Flat ground some rows in front draws later, but lies under the lower
        // part of a particle near the ground: go on past it, up to what
        // stands there or rises above the particle. All over one tile go
        // equally far, or a wide one would cover what is in front of it.
        if self.rows >= 2.0 {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let row = (self.rows as usize - 2).min(self.ground.len() - 1);
            let above = self.rises.iter().filter(|rise| rise.highest > height + 1.0);
            place = above
                .map(|rise| rise.draw)
                .filter(|draw| *draw >= spot.natural)
                .fold(self.after_row(around, row).min(spot.stop), u32::min)
                .max(spot.natural);
        }

        // The way to the viewer: along both axes alike, and up by the height
        // of a tile for each tile.
        let (ahead, behind) = (x.max(y), x.min(y));
        // Under a deck, the upper edge must not show on it either.
        let top = if roof.is_finite() {
            (height + low).min(roof - 0.5).max(height)
        } else {
            height
        };
        let standing = around.standing(self.key, rank);
        let mut covered = u32::MAX;
        for rise in &self.rises {
            let [i, j] = rise.on;
            #[allow(clippy::cast_precision_loss)]
            let least = i.min(j) as f64;
            let way = if i == j {
                [(least - behind).max(0.0), least + 1.0 - ahead]
            } else if i - j == if x >= y { 1 } else { -1 } {
                [least + 1.0 - ahead, least + 1.0 - behind]
            } else {
                continue;
            };
            if rise.own || rise.highest - way[0] * diamond <= height {
                continue;
            }
            // How high a particle here must be for the ground to be no higher
            // than the way to the viewer, at both ends of the tile.
            let [enters, leaves] = way.map(|far| {
                #[allow(clippy::cast_precision_loss)]
                let inside = [x + far - i as f64, y + far - j as f64];
                blend(&rise.corners, inside) - far * diamond
            });
            let covers = if rise.solid {
                enters.max(leaves) > height
            } else {
                let crosses = |from| enters.min(leaves) <= from && from < enters.max(leaves);
                crosses(height) || crosses(top)
            };
            if covers {
                let under = around.under(rise, &standing);
                place = place.min(under);
                // Where floors cut art, a floor also goes before what is behind
                // the particle on its tile.
                if around.view.cut_at_floors && rise.above {
                    covered = covered.min(under);
                }
            }
        }
        Some(place.max(spot.least).min(covered))
    }
}

/// The corners of a tile, each at height 0.
const PROBE: [[f64; 3]; 4] = [
    [0.0, 0.0, 0.0],
    [1.0, 0.0, 0.0],
    [1.0, 1.0, 0.0],
    [0.0, 1.0, 0.0],
];

/// The light at a point of the tile that a probe is on: red, green, blue and
/// greyscale, as renderers blend it. `lift` goes from the ground, at 0, to
/// high above it, at 1.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn sample(field: &LightField, probe: &QuadLight, [x, y, lift]: [f64; 3]) -> [f64; 4] {
    let steps = field.steps();
    let [tile_x, tile_y, ..] = probe.tiles.map(u32::from);
    let along = |tile: u32, inside: f64| {
        let point = inside.clamp(0.0, 1.0) * f64::from(steps - 1);
        let low = point.floor().min(f64::from(steps - 2));
        (tile * steps + low as u32, point - low)
    };
    let ((column, right), (row, below)) = (along(tile_x, x), along(tile_y, y));
    // All four channels at once.
    let mix = |from: [f64; 4], to: [f64; 4], part: f64| -> [f64; 4] {
        std::array::from_fn(|channel| from[channel] + (to[channel] - from[channel]) * part)
    };
    let across = |plane: u32, row: u32| {
        let [from, to] = [column, column + 1].map(|x| field.sample(plane, [x, row]).map(f64::from));
        mix(from, to, right)
    };
    let [ground, raised] = [0, 1].map(|plane| {
        let plane = u32::from(probe.level) * 2 + plane;
        mix(across(plane, row), across(plane, row + 1), below)
    });
    mix(ground, raised, lift.clamp(0.0, 1.0)).map(|light| light / f64::from(LIGHT_STEPS))
}

/// A colour in a light.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn shaded([red, green, blue, opacity]: [u8; 4], [r, g, b, gray]: [f64; 4]) -> [u8; 4] {
    let [red, green, blue] =
        [(red, r), (green, g), (blue, b)].map(|(channel, light)| f64::from(channel) * light);
    let luma = 0.299 * red + 0.587 * green + 0.114 * blue;
    let [red, green, blue] = [red, green, blue].map(|channel| {
        let channel = channel + (luma - channel) * gray.min(1.0);
        (channel + 0.5).floor().clamp(0.0, 255.0) as u8
    });
    [red, green, blue, opacity]
}

#[cfg(test)]
mod tests {
    use super::{Drawn, Particles};
    use tilewright_scene::{
        Digest256, MAXIMUM_SCENE_TEXTURES, Particle, ParticleShape, ParticleTexture, Quad,
        QuadRelief, ResourceId, Sampling, SceneBundle, SceneLimits, SceneTables, SemanticId,
        Sprite, Viewport,
    };

    /// Relief maps of the world's quads take room among the textures too.
    #[test]
    fn a_picture_fits_beside_the_reliefs_of_quads_or_is_left_out() {
        let quad = Quad::from(Sprite {
            semantic_id: SemanticId(1),
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: Digest256([1; 32]),
            frame: None,
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            depth: 0,
            painter_order: 0,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer: super::Layer::World,
        });
        let picture = |id| ParticleTexture {
            resource_id: ResourceId(id),
            resource_revision: 1,
            resource_digest: Digest256([1; 32]),
        };
        let particles = Particles {
            drawn: vec![Drawn {
                particle: Particle {
                    center: [0; 2],
                    half: [16; 2],
                    turn: Particle::turn_toward([1.0, 0.0]),
                    color: [255; 4],
                    shine: 0,
                    shape: ParticleShape::Spot,
                },
                picture: Some(0),
                rank: 0,
            }],
            pictures: vec![picture(9_999)],
            ..Particles::default()
        };
        let viewport = Viewport {
            width: 8,
            height: 8,
            scale_milli: 1_000,
        };
        let limits = SceneLimits::default();
        // The art of the quads and the picture are two more.
        let most = u32::try_from(MAXIMUM_SCENE_TEXTURES).unwrap() - 2;
        for (maps, fits) in [(most, true), (most + 1, false)] {
            let tables = SceneTables {
                reliefs: (0..maps)
                    .map(|map| QuadRelief {
                        resource_id: ResourceId(u64::from(map) + 10),
                        resource_revision: 1,
                        resource_digest: Digest256([1; 32]),
                        origin: [0; 2],
                        ways: [[[0.0, 0.0, 1.0, 1.0]; 3]; 4],
                    })
                    .collect(),
                ..SceneTables::default()
            };
            let quads = (0..maps).map(|map| Quad {
                semantic_id: SemanticId(map + 1),
                painter_order: map,
                relief: Some(map),
                ..quad
            });
            let clear = [0.0; 4];
            let scene = SceneBundle::from_tables(1, 0, viewport, clear, tables, quads, limits);
            assert_eq!(
                particles.fit(&scene.unwrap(), limits),
                [fits],
                "{maps} maps"
            );
        }
    }
}
