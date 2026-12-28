// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Scenes of models that stand in real space and are sorted by depth.

use crate::{
    Digest256, Error, MAXIMUM_SCENE_TEXTURES, ResourceId, SceneBundle, SemanticId, SolidLook,
    SolidMarks, TextureIdentity, TextureRect,
};
use std::{collections::HashSet, sync::Arc};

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

/// Most [`SolidSprite`]s in a scene.
pub const MAXIMUM_SOLID_SPRITES: usize = 16_384;

/// Largest side of a [`SolidSprite::frame`], and how far its foot may be from
/// the frame's corner either way, in texels.
pub const MAXIMUM_SPRITE_SIDE: u32 = 16_384;

/// Most texels that the different [`SolidSprite::frame`]s of a scene may have
/// together: as many as its textures. Renderers keep a copy of each, with smaller
/// sizes. Frames that do not overlap never come to more.
pub const MAXIMUM_SOLID_FRAME_TEXELS: u64 = 67_108_864;

/// The end of the ways that [`Stands`] can step back, in
/// [`PLACE_STEPS_PER_TILE`]: half a tile side.
pub const STEP_BACK_END: u16 = 2_048;

/// The highest [`SolidSprite::rank`]. Its sprite is a quarter of a tile side nearer.
pub const MAXIMUM_RANK: u8 = 63;

/// The least and the most [`SolidArt::tilt`].
const ART_TILT: std::ops::RangeInclusive<u16> = 500..=8_500;

/// How near, in steps of a turn, a side can be to edge-on in the view of the
/// art: an eighth of a right angle.
const EDGE_ON: u16 = 2_048;

/// A quarter of a turn.
const QUARTER: u16 = 1 << 14;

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

/// A model file and the textures of its surfaces. Its order is that of these names.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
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
    /// Its light, its line and its shadow.
    pub marks: SolidMarks,
}

/// The view for which the art of all [`SolidSprite`]s was painted. From there,
/// at that scale and with [`SolidReading::calm`] at 0, one whose foot falls on a whole
/// pixel looks just as it was painted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidArt {
    /// As [`SolidCamera::turn`].
    pub turn: u16,
    /// As [`SolidCamera::tilt`], from 500 to 8,500.
    pub tilt: u16,
    /// As [`SolidCamera::scale`]: texels instead of pixels for a tile side, and at
    /// least one.
    pub scale: u32,
}

impl SolidArt {
    /// Art of an isometric world, whose tiles are 48 texels wide and 24 high.
    pub const ISOMETRIC: Self = Self {
        turn: 57_344,
        tilt: 3_000,
        // 24 times the square root of 2.
        scale: 142_359_398,
    };

    /// How far a side is from facing the viewer of the art, in steps of a turn.
    const fn away(&self, side: u16) -> u16 {
        side.wrapping_sub(self.turn)
            .wrapping_sub(1 << 15)
            .cast_signed()
            .unsigned_abs()
    }

    /// Whether its viewer sees a side almost edge-on. No sprite can stand
    /// [`Stands::Along`] or [`Stands::OnWall`] such a side.
    #[must_use]
    pub const fn edge_on(&self, side: u16) -> bool {
        self.away(side).abs_diff(QUARTER) < EDGE_ON
    }

    /// Whether its values are in their ranges.
    #[must_use]
    pub fn valid(&self) -> bool {
        ART_TILT.contains(&self.tilt) && (SCALE_STEPS..=MAXIMUM_SCALE).contains(&self.scale)
    }
}

/// How a [`SolidSprite`] stands in the world. `back` is how far it steps back,
/// in [`PLACE_STEPS_PER_TILE`] below [`STEP_BACK_END`], for whoever stands in the
/// same place. It stays above the ground then, and looks the same. 0.3 of a tile side
/// is enough for a person; more can reach into a wall at the edge of the tile.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Stands {
    /// Upright on its foot, and it turns with the viewer, like a tree. What is
    /// below its foot lies on the ground in front of it.
    Free { back: u16 },
    /// In the upright plane through its foot that faces `side`, a turn as that of
    /// a thing, like a fence. It is seen from both sides. What is below its foot in
    /// that plane lies on the ground in front of it, so the foot of what hangs, like
    /// a curtain, is at its lower edge.
    Along { side: u16, back: u16 },
    /// In the plane of a wall that faces `side`. It is seen from there only.
    OnWall { side: u16 },
    /// Level, at the height of its foot, like a carpet.
    Flat,
}

/// A picture that stands or lies in a solid world. A texel shows if half of it or
/// more is covered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SolidSprite {
    /// Picking identity, as [`SolidThing::semantic_id`].
    pub semantic_id: SemanticId,
    /// Distinguishes sprites and things that share a semantic identity.
    pub part: u16,
    pub texture: TextureIdentity,
    /// Its part of the texture.
    pub frame: TextureRect,
    /// The point of the art that is at its place, in texels right of and below the
    /// frame's top left corner. It may be outside the frame.
    pub foot: [i32; 2],
    /// East, up and south, in [`PLACE_STEPS_PER_TILE`].
    pub place: [i32; 3],
    pub stands: Stands,
    /// Which of several in one plane shows: the highest, up to [`MAXIMUM_RANK`]. Each
    /// rank is 1/256 of a tile side nearer, and 0 is that much nearer than a model's
    /// surface. A high rank also covers what is a little in front, so begin at 0 in
    /// each place. What stands on a [`Stands::Flat`] sprite needs a higher rank than
    /// that one.
    pub rank: u8,
    /// Its light, its line and its shadow. It cannot have [`crate::SolidLight::Own`].
    pub marks: SolidMarks,
}

/// What a scene shows in real space.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SolidScene {
    pub camera: SolidCamera,
    pub reading: SolidReading,
    pub models: Vec<SolidModel>,
    pub things: Vec<SolidThing>,
    pub art: SolidArt,
    pub sprites: Vec<SolidSprite>,
    pub look: SolidLook,
}

fn named((id, revision, digest): &TextureIdentity) -> bool {
    let (ResourceId(id), Digest256(digest)) = (id, digest);
    *id != 0 && *revision != 0 && digest.iter().any(|byte| *byte != 0)
}

impl SolidScene {
    /// Every texture that its models and sprites name.
    pub fn textures(&self) -> impl Iterator<Item = TextureIdentity> + '_ {
        self.models
            .iter()
            .flat_map(|model| model.textures.iter().copied().flatten())
            .chain(self.sprites.iter().map(|sprite| sprite.texture))
    }

    /// The identity and part of each of its things and sprites.
    pub(crate) fn identities(&self) -> impl Iterator<Item = (SemanticId, u16)> + '_ {
        let things = self
            .things
            .iter()
            .map(|thing| (thing.semantic_id, thing.part));
        let sprites = self.sprites.iter();
        things.chain(sprites.map(|sprite| (sprite.semantic_id, sprite.part)))
    }

    fn check(&self) -> Result<(), Error> {
        if self.models.len() > MAXIMUM_SOLID_MODELS
            || self.things.len() > MAXIMUM_SOLID_THINGS
            || self.sprites.len() > MAXIMUM_SOLID_SPRITES
        {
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
            || !self.art.valid()
            || !self.sprites.iter().all(|sprite| self.sprite_ok(sprite))
        {
            return Err(Error::InvalidValue);
        }
        let frames: HashSet<_> = (self.sprites.iter())
            .map(|sprite| (sprite.texture, sprite.frame))
            .collect();
        let texels = (frames.iter())
            .map(|(_, frame)| u64::from(frame.width) * u64::from(frame.height))
            .sum::<u64>();
        if texels > MAXIMUM_SOLID_FRAME_TEXELS {
            return Err(Error::LimitExceeded);
        }
        Ok(())
    }

    fn sprite_ok(&self, sprite: &SolidSprite) -> bool {
        let stands_ok = match sprite.stands {
            Stands::Free { back } => back < STEP_BACK_END,
            Stands::Along { side, back } => back < STEP_BACK_END && !self.art.edge_on(side),
            // Its art shows its front.
            Stands::OnWall { side } => self.art.away(side) < QUARTER && !self.art.edge_on(side),
            Stands::Flat => true,
        };
        stands_ok
            && sprite.semantic_id.0 != 0
            && sprite.rank <= MAXIMUM_RANK
            && named(&sprite.texture)
            && (sprite.frame).fits(MAXIMUM_SPRITE_SIDE, MAXIMUM_SPRITE_SIDE)
            && (sprite.foot.iter()).all(|part| part.unsigned_abs() <= MAXIMUM_SPRITE_SIDE)
    }
}

impl SceneBundle {
    /// The scene with a solid world, or without one for `None`. All its quads
    /// must be [`crate::Layer::Interface`] and it can have no particles and no
    /// [`crate::SceneCover`]: the painter's order and real depth never mix in one
    /// picture. Bloom, the vignette and
    /// grading cover the solid world as they do a painted one.
    ///
    /// Its things are sorted by semantic identity and part, and so are its sprites,
    /// which come after them. Where two sprites lie at the same depth, the later one
    /// shows. Among things, the names of their models decide first.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a value outside its range, a scene
    /// with a painted world, or light from a level that its light field has not,
    /// [`Error::LimitExceeded`] for more models, things, sprites, spots, samples,
    /// textures or texels in frames than a scene may have, and
    /// [`Error::DuplicateSemanticId`] for an identity and part that two of its quads,
    /// things and sprites have.
    pub fn with_solid(self, solid: Option<SolidScene>) -> Result<Self, Error> {
        let Some(mut solid) = solid else {
            return Ok(Self {
                solid: None,
                ..self
            });
        };
        if self.world_quads() > 0 || !self.particles().is_empty() || self.cover().is_some() {
            return Err(Error::InvalidValue);
        }
        solid.check()?;
        solid.check_look(self.light().map(Arc::as_ref), self.viewport())?;
        let mut identities: HashSet<_> = self
            .quads()
            .iter()
            .map(|quad| (quad.semantic_id, quad.part))
            .collect();
        if !solid
            .identities()
            .all(|identity| identities.insert(identity))
        {
            return Err(Error::DuplicateSemanticId);
        }
        solid
            .things
            .sort_by_key(|thing| (thing.semantic_id, thing.part));
        solid
            .sprites
            .sort_by_key(|sprite| (sprite.semantic_id, sprite.part));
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
    use crate::{
        Layer, LightField, MAXIMUM_LIGHT_OUT, MAXIMUM_PIXEL_STEP, MAXIMUM_SPOT_RADIUS, Quad,
        Sampling, SceneLimits, SceneTables, SolidLight, SolidLine, SolidSides, SolidSpot, Sprite,
        Viewport,
    };
    use std::sync::Arc;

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
            marks: SolidMarks::default(),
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
            art: SolidArt::ISOMETRIC,
            sprites: vec![sprite(3, 2), sprite(2, 3)],
            look: SolidLook::default(),
        }
    }

    fn sprite(semantic_id: u32, part: u16) -> SolidSprite {
        SolidSprite {
            semantic_id: SemanticId(semantic_id),
            part,
            texture: name(9),
            frame: TextureRect::whole(4, 4),
            foot: [2, 4],
            place: [0; 3],
            stands: Stands::Flat,
            rank: 0,
            marks: SolidMarks::default(),
        }
    }

    #[test]
    fn sprites_are_checked_and_sorted() {
        let with = |change: &dyn Fn(&mut SolidScene)| {
            let mut solid = solid();
            change(&mut solid);
            scene(vec![quad(1, Layer::Interface)]).with_solid(Some(solid))
        };
        let whole = with(&|_| ()).unwrap();
        assert_eq!(whole.solid().unwrap().sprites, [sprite(2, 3), sprite(3, 2)]);
        assert!(whole.textures().contains(&name(9)));
        let stands = |stands| with(&|solid| solid.sprites[0].stands = stands).map(|_| ());
        let wrong = Err(Error::InvalidValue);
        // South and east are the two sides that an isometric view shows; the other
        // two are seen from behind.
        for side in [0, 16_384, 32_768, 49_152] {
            assert_eq!(
                stands(Stands::Along { side, back: 2_047 }),
                Ok(()),
                "{side}"
            );
            let shown = matches!(side, 16_384 | 32_768);
            assert_eq!(stands(Stands::OnWall { side }).is_ok(), shown, "{side}");
        }
        // North-east and south-west are edge-on.
        for side in [8_192, 40_960, 40_960 - 2_047, 8_192 + 2_047] {
            assert_eq!(stands(Stands::Along { side, back: 0 }), wrong, "{side}");
            assert_eq!(stands(Stands::OnWall { side }), wrong, "{side}");
        }
        assert_eq!(
            stands(Stands::Along {
                side: 40_960 - 2_048,
                back: 0
            }),
            Ok(())
        );
        assert_eq!(
            stands(Stands::OnWall {
                side: 40_960 - 2_048
            }),
            Ok(())
        );
        assert_eq!(stands(Stands::Free { back: 2_048 }), wrong);
        let highest = with(&|solid| solid.sprites[0].rank = 63);
        assert!(highest.is_ok());
        assert_eq!(
            stands(Stands::Along {
                side: 0,
                back: 2_048
            }),
            wrong
        );
        let cases: [&dyn Fn(&mut SolidScene); 10] = [
            &|solid| solid.sprites[0].rank = MAXIMUM_RANK + 1,
            &|solid| solid.art.tilt = 499,
            &|solid| solid.art.tilt = 8_501,
            &|solid| solid.art.scale = SCALE_STEPS - 1,
            &|solid| solid.art.scale = MAXIMUM_SCALE + 1,
            &|solid| solid.sprites[0].semantic_id = SemanticId(0),
            &|solid| solid.sprites[0].texture = name(0),
            &|solid| solid.sprites[0].frame.width = 0,
            &|solid| solid.sprites[0].frame.x = 16_381,
            &|solid| solid.sprites[0].foot[1] = -16_385,
        ];
        for (at, change) in cases.into_iter().enumerate() {
            assert_eq!(with(change).map(|_| ()), wrong, "{at}");
        }
        let twice = with(&|solid| solid.sprites[0].part = 0).map(|_| ());
        assert_eq!(twice, Err(Error::DuplicateSemanticId));
        let many = |count| {
            let sprites = (0..count).map(|id| sprite(id + 9, 0)).collect::<Vec<_>>();
            with(&|solid| solid.sprites.clone_from(&sprites)).map(|_| ())
        };
        assert_eq!(many(16_384), Ok(()));
        assert_eq!(many(16_385), Err(Error::LimitExceeded));
        // Each names a texture of its own, and the models name two more.
        let named = |count| {
            let sprites = (0..count).map(|id| SolidSprite {
                texture: name(u64::from(id) + 9),
                ..sprite(id + 9, 0)
            });
            let sprites: Vec<_> = sprites.collect();
            with(&|solid| solid.sprites.clone_from(&sprites)).map(|_| ())
        };
        assert_eq!(named(4_094), Ok(()));
        assert_eq!(named(4_095), Err(Error::LimitExceeded));
        // Four frames have as many texels as they may, however often they are shown. The
        // same frame of another texture is another one.
        let framed = |frames: u32, textures: u32| {
            let sprites = (0..8).map(|id| SolidSprite {
                texture: name(u64::from(id % textures) + 9),
                frame: TextureRect {
                    x: id % frames,
                    ..TextureRect::whole(4_096, 4_096)
                },
                ..sprite(id + 9, 0)
            });
            let sprites: Vec<_> = sprites.collect();
            with(&|solid| solid.sprites.clone_from(&sprites)).map(|_| ())
        };
        assert_eq!([framed(4, 1), framed(1, 4)], [Ok(()); 2]);
        let refused = Err(Error::LimitExceeded);
        assert_eq!([framed(5, 1), framed(1, 5)], [refused; 2]);
        let under = quad(3, Layer::Interface);
        let over = whole.with_overlay([Quad { part: 2, ..under }], SceneLimits::default());
        assert_eq!(over, Err(Error::DuplicateSemanticId));
    }

    #[test]
    fn the_look_and_the_marks_are_checked() {
        let field = Arc::new(LightField::new(1, 1, 2, 2, vec![[0; 4]; 16]).unwrap());
        let in_light = |light: Option<&Arc<LightField>>, solid: SolidScene, side: u32| {
            let viewport = Viewport {
                width: side,
                height: side,
                scale_milli: 1_000,
            };
            let tables = SceneTables {
                light: light.cloned(),
                ..SceneTables::default()
            };
            let limits = SceneLimits::default();
            SceneBundle::from_tables(1, 0, viewport, [0.0; 4], tables, [], limits)
                .and_then(|scene| scene.with_solid(Some(solid)))
                .map(|_| ())
        };
        let with = |change: &dyn Fn(&mut SolidScene)| {
            let mut solid = solid();
            change(&mut solid);
            in_light(Some(&field), solid, 8)
        };
        let at = |level, tall| SolidLight::At {
            level,
            place: [0; 2],
            floor: 0,
            tall,
        };
        let own = |tiles, tall, front, back, out| SolidLight::Own {
            ground: 0,
            tiles,
            sides: Some(SolidSides { front, back, out }),
            floor: 0,
            tall,
        };
        let tile = [0, 0, 1, 1];
        let spot = |radius, strength| Some(SolidSpot { radius, strength });
        let fine: [&dyn Fn(&mut SolidScene); 10] = [
            &|solid| solid.look.samples = 2,
            &|solid| solid.look.step = MAXIMUM_PIXEL_STEP,
            &|solid| (solid.look.line, solid.look.crease) = (0, 0),
            &|solid| solid.look.sides = [512; 6],
            &|solid| solid.look.hold = 256,
            &|solid| solid.look.light_from = [i32::MIN, i32::MAX],
            &|solid| solid.sprites[0].marks.light = at(1, 1),
            &|solid| solid.things[0].marks.light = own(tile, 1, 1, 1, MAXIMUM_LIGHT_OUT),
            &|solid| solid.things[0].marks.spot = spot(MAXIMUM_SPOT_RADIUS, 256),
            &|solid| {
                solid.look.samples = 2;
                solid.camera.scale = MAXIMUM_SCALE / 2;
            },
        ];
        for (number, fine) in fine.into_iter().enumerate() {
            assert_eq!(with(fine), Ok(()), "{number}");
        }
        let wrong: [&dyn Fn(&mut SolidScene); 22] = [
            &|solid| solid.look.samples = 0,
            &|solid| solid.look.samples = 3,
            &|solid| solid.look.step = 0,
            &|solid| solid.look.step = MAXIMUM_PIXEL_STEP + 1,
            &|solid| solid.look.line = 257,
            &|solid| solid.look.crease = 257,
            &|solid| solid.look.hold = 257,
            &|solid| solid.look.sides[5] = 513,
            &|solid| {
                solid.look.samples = 2;
                solid.camera.scale = MAXIMUM_SCALE / 2 + 1;
            },
            &|solid| solid.sprites[0].marks.light = at(2, 1),
            &|solid| solid.sprites[0].marks.light = at(0, 0),
            &|solid| solid.sprites[0].marks.light = own(tile, 1, 1, 1, 0),
            &|solid| solid.things[0].marks.light = own(tile, 0, 1, 1, 0),
            &|solid| solid.things[0].marks.light = own(tile, 1, 2, 1, 0),
            &|solid| solid.things[0].marks.light = own(tile, 1, 1, 2, 0),
            &|solid| solid.things[0].marks.light = own(tile, 1, 1, 1, MAXIMUM_LIGHT_OUT + 1),
            &|solid| solid.things[0].marks.light = own([0, 0, 0, 1], 1, 1, 1, 0),
            &|solid| solid.things[0].marks.light = own([0, 1, 1, 1], 1, 1, 1, 0),
            &|solid| solid.things[0].marks.spot = spot(0, 1),
            &|solid| solid.things[0].marks.spot = spot(MAXIMUM_SPOT_RADIUS + 1, 1),
            &|solid| solid.things[0].marks.spot = spot(1, 257),
            &|solid| solid.sprites[0].marks.spot = spot(0, 1),
        ];
        for (number, wrong) in wrong.into_iter().enumerate() {
            assert_eq!(with(wrong), Err(Error::InvalidValue), "{number}");
        }
        // Light needs a field.
        let mut lit = solid();
        lit.things[0].marks.light = at(0, 1);
        assert_eq!(in_light(None, lit, 8), Err(Error::InvalidValue));

        let spots = |count: u32| {
            let things = (0..count).map(|id| {
                let mut thing = thing(id + 9, 0);
                thing.marks.spot = spot(1, 1);
                thing
            });
            let things: Vec<_> = things.collect();
            with(&|solid| solid.things.clone_from(&things))
        };
        assert_eq!(spots(4_096), Ok(()));
        assert_eq!(spots(4_097), Err(Error::LimitExceeded));
        // Those of sprites count too.
        let mut both = solid();
        both.things = (0..4_096).map(|id| thing(id + 9, 0)).collect();
        for thing in &mut both.things {
            thing.marks.spot = spot(1, 1);
        }
        assert_eq!(in_light(None, both.clone(), 8), Ok(()));
        both.sprites[0].marks.spot = spot(1, 1);
        assert_eq!(in_light(None, both, 8), Err(Error::LimitExceeded));
        // 2,896 squared times four is just below the limit. Larger pixels make fewer.
        let samples = |side: u32, samples: u8, step: u8| {
            let mut solid = solid();
            (solid.look.samples, solid.look.step) = (samples, step);
            in_light(None, solid, side)
        };
        assert_eq!(samples(2_896, 2, 1), Ok(()));
        assert_eq!(samples(2_897, 2, 1), Err(Error::LimitExceeded));
        assert_eq!([samples(2_897, 1, 1), samples(2_897, 2, 2)], [Ok(()); 2]);
        // The small picture counts, which is larger with a line.
        let lined = |side: u32| {
            let mut solid = solid();
            (solid.look.samples, solid.look.line) = (2, 0);
            in_light(None, solid, side)
        };
        assert_eq!(lined(2_894), Ok(()));
        assert_eq!(lined(2_895), Err(Error::LimitExceeded));
    }

    #[test]
    fn only_the_defaults_are_plain() {
        let mut plain = solid();
        plain.look.light_from = [3, -4];
        assert!(plain.is_plain());
        let changes: [&dyn Fn(&mut SolidScene); 6] = [
            &|solid| solid.look.samples = 2,
            &|solid| solid.look.step = 2,
            &|solid| solid.look.sides[1] = 255,
            &|solid| solid.things[1].marks.held = true,
            &|solid| solid.sprites[1].marks.line = SolidLine::Thing,
            &|solid| solid.things[2].marks.takes_spots = true,
        ];
        for (number, change) in changes.into_iter().enumerate() {
            let mut solid = plain.clone();
            change(&mut solid);
            assert!(!solid.is_plain(), "{number}");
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
        // Cover lies on painted worlds, whether a quad shows it or not.
        let tile = crate::CoverTile::default();
        let cover = crate::SceneCover {
            land: Arc::new(crate::CoverLand::new(1, 1, 1, vec![tile]).unwrap()),
            amounts: [crate::CoverAmount::default(); crate::COVER_AREAS],
            kinds: vec![],
            look: crate::CoverLook::default(),
            corner: [0; 2],
            cell: crate::COVER_CELL_STEPS,
        };
        for (cover, fits) in [(None, true), (Some(Arc::new(cover)), false)] {
            let light = crate::LightField::new(1, 1, 1, 2, vec![[0; 4]; 8]).unwrap();
            let tables = crate::SceneTables {
                light: Some(Arc::new(light)),
                cover,
                ..crate::SceneTables::default()
            };
            let viewport = scene(vec![]).viewport();
            let quads = [quad(1, Layer::Interface)];
            let painted = SceneBundle::from_tables(1, 0, viewport, [0.0; 4], tables, quads, limits);
            let mixed = painted.unwrap().with_solid(Some(solid()));
            assert_eq!(mixed.err(), (!fits).then_some(Error::InvalidValue));
        }
    }
}
