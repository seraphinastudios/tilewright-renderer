// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Scenes of models that stand in real space and are sorted by depth.

use crate::{
    Digest256, Error, MAXIMUM_SCENE_TEXTURES, ResourceId, SceneBundle, SemanticId, TextureIdentity,
};
use std::collections::HashSet;

/// Steps of a tile side in [`SolidThing::place`] and [`SolidCamera::middle`].
pub const PLACE_STEPS_PER_TILE: i32 = 4_096;

/// The steepest [`SolidCamera::tilt`]: straight down.
pub const MAXIMUM_TILT: u16 = 9_000;

/// Steps of a pixel in [`SolidCamera::scale`].
pub const SCALE_STEPS: u32 = 1 << 22;

/// The largest [`SolidCamera::scale`]: 512 pixels for a tile side.
pub const MAXIMUM_SCALE: u32 = 512 * SCALE_STEPS;

/// What [`SolidReading::calm`] is when all of a picture is read calmly, and one
/// size smaller in [`SolidReading::softness`].
pub const READING_STEPS: u16 = 256;

/// Most [`SolidModel`]s in a scene.
pub const MAXIMUM_SOLID_MODELS: usize = 4_096;

/// Most [`SolidThing`]s in a scene.
pub const MAXIMUM_SOLID_THINGS: usize = 16_384;

/// Most triangles that the things of a scene may have together. Renderers count
/// them, as a scene only names its models.
pub const MAXIMUM_SOLID_TRIANGLES: u64 = 4_194_304;

/// Most textures that a [`SolidModel`] may name: one for each surface.
pub const MAXIMUM_SOLID_TEXTURES: usize = 16;

/// Where a solid scene is seen from. There is no perspective, so moving the
/// camera never changes how a thing looks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidCamera {
    /// The place in the middle of the view: east, up and south, in
    /// [`PLACE_STEPS_PER_TILE`]. The picture moves with it by whole pixels.
    pub middle: [i32; 3],
    /// Which way the viewer looks, in 65,536 steps for a whole turn: 0 is north,
    /// and it goes on clockwise, as [`SolidThing::turn`] does. 57,344 is
    /// north-west, the view of an isometric world.
    pub turn: u16,
    /// How far the viewer looks down, in hundredths of a degree, from 0 to
    /// [`MAXIMUM_TILT`]. 3,000 draws a tile twice as wide as high.
    pub tilt: u16,
    /// How long a tile side across the view is, in [`SCALE_STEPS`] of a pixel:
    /// above 0 and at most [`MAXIMUM_SCALE`].
    pub scale: u32,
}

/// How the pictures on models are read.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SolidReading {
    /// From 0, where a pixel shows one texel, to [`READING_STEPS`], where it
    /// shows the mean of what it covers. That stays calm while the camera turns.
    pub calm: u16,
    /// How many sizes smaller calm pictures are, in [`READING_STEPS`]: 0 to 512.
    pub softness: u16,
}

/// A model file and the textures of its surfaces.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SolidModel {
    /// The file, which the scene's resources hold as they hold textures.
    pub model: TextureIdentity,
    /// One for each surface of the file, in its order, or `None` for a surface
    /// without a picture.
    pub textures: Vec<Option<TextureIdentity>>,
}

/// A model that stands somewhere.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidThing {
    /// Picking identity. Several models of one object, such as a body and its
    /// gear, share it.
    pub semantic_id: SemanticId,
    /// Distinguishes models that share a semantic identity.
    pub part: u16,
    /// Its place in [`SolidScene::models`].
    pub model: u32,
    /// The place in that list of the body a piece hangs on. `None` for all others.
    pub body: Option<u32>,
    /// The pose, counted among all poses of the body. 0 for a still thing.
    pub pose: u16,
    /// Its level of detail, 0 for the finest. A model with fewer shows its
    /// simplest one.
    pub level: u8,
    /// East, up and south, in [`PLACE_STEPS_PER_TILE`].
    pub place: [i32; 3],
    /// Which way it faces, in 65,536 steps for a whole turn: 0 is north, and it
    /// goes on clockwise.
    pub turn: u16,
    /// The colours of the dye areas 1 to 4, or `None` for one that is not dyed.
    pub dyes: [Option<[u8; 3]>; 4],
}

/// What a scene shows in real space.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SolidScene {
    pub camera: SolidCamera,
    pub reading: SolidReading,
    pub models: Vec<SolidModel>,
    pub things: Vec<SolidThing>,
}

fn named((id, revision, digest): &TextureIdentity) -> bool {
    let (ResourceId(id), Digest256(digest)) = (id, digest);
    *id != 0 && *revision != 0 && digest.iter().any(|byte| *byte != 0)
}

impl SolidScene {
    /// Every texture that its models name.
    pub fn textures(&self) -> impl Iterator<Item = TextureIdentity> + '_ {
        self.models
            .iter()
            .flat_map(|model| model.textures.iter().copied().flatten())
    }

    fn check(&self) -> Result<(), Error> {
        if self.models.len() > MAXIMUM_SOLID_MODELS || self.things.len() > MAXIMUM_SOLID_THINGS {
            return Err(Error::LimitExceeded);
        }
        let camera = &self.camera;
        let models_ok = self.models.iter().all(|model| {
            named(&model.model)
                && model.textures.len() <= MAXIMUM_SOLID_TEXTURES
                && model.textures.iter().flatten().all(named)
        });
        let listed = |model: u32| usize::try_from(model).is_ok_and(|at| at < self.models.len());
        let things_ok = self.things.iter().all(|thing| {
            thing.semantic_id.0 != 0 && listed(thing.model) && thing.body.is_none_or(listed)
        });
        if camera.tilt > MAXIMUM_TILT
            || !(1..=MAXIMUM_SCALE).contains(&camera.scale)
            || self.reading.calm > READING_STEPS
            || self.reading.softness > 2 * READING_STEPS
            || !models_ok
            || !things_ok
        {
            return Err(Error::InvalidValue);
        }
        Ok(())
    }
}

impl SceneBundle {
    /// The scene with a solid world, or without one for `None`. All its quads
    /// must be [`crate::Layer::Interface`] and it can have no particles: the painter's
    /// order and real depth never mix in one picture. Bloom, the vignette and
    /// grading cover the solid world as they do a painted one.
    ///
    /// Its things are sorted by semantic identity and part. Where two lie at the
    /// same depth, the later one shows.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a value outside its range or a scene
    /// with a painted world, [`Error::LimitExceeded`] for more models, things or
    /// textures than a scene may have, and [`Error::DuplicateSemanticId`] for an
    /// identity and part that a quad or another thing has.
    pub fn with_solid(self, solid: Option<SolidScene>) -> Result<Self, Error> {
        let Some(mut solid) = solid else {
            return Ok(Self {
                solid: None,
                ..self
            });
        };
        if self.world_quads() > 0 || !self.particles().is_empty() {
            return Err(Error::InvalidValue);
        }
        solid.check()?;
        let mut identities: HashSet<_> = self
            .quads()
            .iter()
            .map(|quad| (quad.semantic_id, quad.part))
            .collect();
        let things = &mut solid.things;
        if !things
            .iter()
            .all(|thing| identities.insert((thing.semantic_id, thing.part)))
        {
            return Err(Error::DuplicateSemanticId);
        }
        things.sort_by_key(|thing| (thing.semantic_id, thing.part));
        let scene = Self {
            solid: Some(solid.into()),
            ..self
        };
        if scene.textures().len() > MAXIMUM_SCENE_TEXTURES {
            return Err(Error::LimitExceeded);
        }
        Ok(scene)
    }

    /// What the scene shows in real space.
    #[must_use]
    pub fn solid(&self) -> Option<&SolidScene> {
        self.solid.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Layer, Quad, Sampling, SceneLimits, Sprite, Viewport};

    fn quad(semantic_id: u32, layer: Layer) -> Quad {
        Quad::from(Sprite {
            semantic_id: SemanticId(semantic_id),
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
            layer,
        })
    }

    fn scene(quads: Vec<Quad>) -> SceneBundle {
        let viewport = Viewport {
            width: 8,
            height: 8,
            scale_milli: 1_000,
        };
        let limits = SceneLimits::default();
        SceneBundle::from_quads(1, 0, viewport, [0.0; 4], quads, limits).unwrap()
    }

    fn name(id: u64) -> TextureIdentity {
        (ResourceId(id), 1, Digest256([1; 32]))
    }

    fn thing(semantic_id: u32, part: u16) -> SolidThing {
        SolidThing {
            semantic_id: SemanticId(semantic_id),
            part,
            model: 0,
            body: None,
            pose: 0,
            level: 0,
            place: [0; 3],
            turn: 0,
            dyes: [None; 4],
        }
    }

    fn solid() -> SolidScene {
        SolidScene {
            camera: SolidCamera {
                middle: [0; 3],
                turn: 0,
                tilt: 3_000,
                scale: SCALE_STEPS,
            },
            reading: SolidReading::default(),
            models: vec![SolidModel {
                model: name(7),
                textures: vec![None, Some(name(8))],
            }],
            things: vec![thing(3, 0), thing(2, 1), thing(2, 0)],
        }
    }

    #[test]
    fn things_are_checked_and_sorted() {
        let whole = scene(vec![quad(1, Layer::Interface)])
            .with_solid(Some(solid()))
            .unwrap();
        let order: Vec<_> = whole.solid().unwrap().things.iter().collect();
        assert_eq!(order, [&thing(2, 0), &thing(2, 1), &thing(3, 0)]);
        assert_eq!(whole.clone().with_solid(None).unwrap().solid(), None);

        let with = |change: &dyn Fn(&mut SolidScene)| {
            let mut solid = solid();
            change(&mut solid);
            scene(vec![quad(1, Layer::Interface)])
                .with_solid(Some(solid))
                .map(|_| ())
        };
        assert_eq!(with(&|solid| solid.camera.tilt = MAXIMUM_TILT), Ok(()));
        assert_eq!(with(&|solid| solid.camera.scale = MAXIMUM_SCALE), Ok(()));
        let wrong: [&dyn Fn(&mut SolidScene); 12] = [
            &|solid| solid.camera.tilt = MAXIMUM_TILT + 1,
            &|solid| solid.camera.scale = 0,
            &|solid| solid.camera.scale = MAXIMUM_SCALE + 1,
            &|solid| solid.reading.calm = 257,
            &|solid| solid.reading.softness = 513,
            &|solid| solid.things[0].semantic_id = SemanticId(0),
            &|solid| solid.things[1].model = 1,
            &|solid| solid.things[2].body = Some(1),
            &|solid| solid.models[0].model.1 = 0,
            &|solid| solid.models[0].model.2 = Digest256([0; 32]),
            &|solid| solid.models[0].textures[1] = Some(name(0)),
            &|solid| solid.models[0].textures = vec![None; 17],
        ];
        for (number, wrong) in wrong.into_iter().enumerate() {
            assert_eq!(with(wrong), Err(Error::InvalidValue), "{number}");
        }
        let twice = Err(Error::DuplicateSemanticId);
        assert_eq!(with(&|solid| solid.things[0] = thing(2, 1)), twice);
        assert_eq!(with(&|solid| solid.things[0] = thing(1, 0)), twice);
        let over = |id| {
            let quads = [quad(id, Layer::Interface)];
            let whole = whole.clone().with_overlay(quads, SceneLimits::default());
            whole.map(|_| ())
        };
        assert_eq!(over(3), twice);
        assert_eq!(over(4), Ok(()));
        let too_many = Err(Error::LimitExceeded);
        let things = |count: u32| (0..count).map(|id| thing(id + 2, 0)).collect();
        assert_eq!(with(&|solid| solid.things = things(16_384)), Ok(()));
        assert_eq!(with(&|solid| solid.things = things(16_385)), too_many);
        let models = |count: usize| vec![solid().models[0].clone(); count];
        assert_eq!(with(&|solid| solid.models = models(4_096)), Ok(()));
        assert_eq!(with(&|solid| solid.models = models(4_097)), too_many);
        // The quad has a texture of its own.
        let textured = |count: u64| {
            let mut models = models(256);
            for (at, model) in (0..).zip(&mut models) {
                let first = 2 + at * 16;
                model.textures = (first..first + 16)
                    .map(|id| (id < 2 + count).then(|| name(id)))
                    .collect();
            }
            models
        };
        assert_eq!(with(&|solid| solid.models = textured(4_095)), Ok(()));
        assert_eq!(with(&|solid| solid.models = textured(4_096)), too_many);
    }

    #[test]
    fn painted_and_solid_worlds_never_mix() {
        for layer in [Layer::World, Layer::Effect] {
            let mixed = scene(vec![quad(1, layer)]).with_solid(Some(solid()));
            assert_eq!(mixed, Err(Error::InvalidValue));
        }
        let particle = crate::Particle {
            center: [8, 8],
            half: [8, 8],
            turn: crate::Particle::UPRIGHT,
            color: [255; 4],
            shine: 0,
            shape: crate::ParticleShape::Spot,
        };
        let run = crate::ParticleRun {
            quads: 0,
            count: 1,
            texture: None,
        };
        let limits = SceneLimits::default();
        let sparks = |scene: SceneBundle| scene.with_particles(vec![particle], vec![run], limits);
        let mixed = sparks(scene(vec![])).unwrap().with_solid(Some(solid()));
        assert_eq!(mixed, Err(Error::InvalidValue));
        let mixed = sparks(scene(vec![]).with_solid(Some(solid())).unwrap());
        assert_eq!(mixed, Err(Error::InvalidValue));
        let empty = scene(vec![]).with_solid(Some(solid())).unwrap();
        assert!(empty.with_particles(vec![], vec![], limits).is_ok());
    }
}
