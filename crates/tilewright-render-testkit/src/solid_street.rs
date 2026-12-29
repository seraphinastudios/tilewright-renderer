// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Larger solid worlds: a street with people, and scenes made by chance.

use crate::{
    FakeResourceProvider, ISOMETRIC_SCALE, ISOMETRIC_TURN, SolidCase, SolidCases, digest_of,
    isometric_camera,
    models::{Shapes, surface},
    solid_world,
    solid_world::insert_solid_world,
};
use std::sync::Arc;
use tilewright_render_resources::{
    AgeGroup, BonePose, Finish, Model, ModelBone, ModelKind, ModelLevel, ModelParts, ModelPoint,
    Movement, PointWeights,
};
use tilewright_scene::{
    Error as SceneError, MAXIMUM_SCALE, MAXIMUM_TILT, PLACE_STEPS_PER_TILE, ResourceId,
    SceneBundle, SceneLimits, SemanticId, SolidCamera, SolidMarks, SolidModel, SolidReading,
    SolidScene, SolidSprite, SolidThing, Stands, Viewport,
};

const PERSON: u64 = 790;
const LEAF: u64 = 791;
const BONES: u8 = 24;
const POSES: u16 = 64;

/// How high each ring of a person begins and how many there are, for each level.
const RINGS: [u16; 2] = [64, 12];
const AROUND: u16 = 24;

/// A tube that sways: 3,024 triangles with 24 bones and 64 poses, and a simpler level.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // All far within.
fn person_model() -> Option<Model> {
    let (mut points, mut weights, mut corners) = (Vec::new(), Vec::new(), Vec::new());
    let mut levels = Vec::new();
    for rings in RINGS {
        let first = points.len();
        let begins = u16::try_from(first).ok()?;
        for ring in 0..rings {
            let height = f64::from(ring) / f64::from(rings - 1);
            let wide = 0.16 + 0.05 * (height * 15.0).sin();
            for number in 0..AROUND {
                let turn = f64::from(number) / f64::from(AROUND) * std::f64::consts::TAU;
                let (sine, cosine) = turn.sin_cos();
                let steps = |part: f64| (part * 4_096.0).round() as i16;
                points.push(ModelPoint {
                    place: [cosine * wide, height * 1.7, sine * wide].map(steps),
                    shade: (150.0 + 100.0 * sine) as u8,
                    facing: [(cosine * 127.0) as i8, 0, (sine * 127.0) as i8],
                    surface: 0,
                    texture: [number * 2_700, (height * 65_520.0) as u16],
                });
                let bone = (height * f64::from(BONES - 4)) as u8;
                weights.push(PointWeights {
                    bones: [bone, bone + 1, bone + 2, bone + 3],
                    shares: [100, 80, 50, 25],
                });
            }
        }
        let before = corners.len();
        for ring in 0..rings - 1 {
            for number in 0..AROUND {
                let row = begins + ring * AROUND;
                let [one, two] = [number, (number + 1) % AROUND].map(|at| row + at);
                let [over, beside] = [one + AROUND, two + AROUND];
                corners.extend([one, two, over, two, beside, over]);
            }
        }
        levels.push(ModelLevel {
            points: u32::try_from(points.len() - first).ok()?,
            corners: vec![u32::try_from(corners.len() - before).ok()?],
        });
    }
    let bones = (0..BONES)
        .map(|bone| ModelBone {
            name: format!("bone-{bone}"),
            place: [0, i16::from(bone) * 290, 0],
            ..ModelBone::default()
        })
        .collect();
    let mut poses = Vec::new();
    for pose in 0..POSES {
        let sway = (f64::from(pose) / f64::from(POSES) * std::f64::consts::TAU).sin();
        for bone in 0..BONES {
            let turn = sway * f64::from(bone) * 0.02;
            let (sine, cosine) = (turn / 2.0).sin_cos();
            let part = |part: f64| (part * 32_767.0).round() as i16;
            poses.push(BonePose {
                turn: [part(sine), 0, 0, part(cosine)],
                shift: [0, 0, (turn * 900.0) as i16],
            });
        }
    }
    let mut skin = surface(Finish::Plain, [255; 3]);
    skin.picture = Some("skin".to_owned());
    skin.area = 1;
    Model::make(&ModelParts {
        kind: ModelKind::Body,
        age_group: AgeGroup::Adult,
        grid: 12,
        skeleton: [0; 32],
        skeleton_bones: 0,
        least_bones: 0,
        license: "MIT".to_owned(),
        author: "Seraphina Studios".to_owned(),
        source: "synthetic".to_owned(),
        bones,
        movements: vec![Movement {
            name: "sway".to_owned(),
            millis: 1_000,
            poses: POSES,
            stride: 0,
            stops: false,
        }],
        named_points: Vec::new(),
        surfaces: vec![skin],
        levels,
        poses,
        points,
        weights,
        corners,
        blocks: Vec::new(),
    })
    .ok()
}

/// One upright leaf with two sides, whose direction is the same from both.
fn leaf_model() -> Option<Model> {
    let mut shapes = Shapes::new(1);
    shapes.level();
    let corners = [[0, 0, 0], [4_096, 0, 0], [4_096, 4_096, 0], [0, 4_096, 0]];
    shapes.side(0, [0, 90, 90], 255, corners);
    let mut leaf = surface(Finish::Plain, [90, 160, 60]);
    (leaf.both_sides, leaf.keeps_facing) = (true, true);
    Model::make(&shapes.into_parts(ModelKind::Still, vec![leaf])).ok()
}

/// A numbers' maker that is the same everywhere.
struct Dice(u64);

impl Dice {
    fn next(&mut self, below: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        u32::try_from((self.0 >> 11) % u64::from(below.max(1))).unwrap_or(0)
    }

    /// From `-half` to `half`.
    fn around(&mut self, half: i32) -> i32 {
        let width = half.unsigned_abs() * 2 + 1;
        self.next(width).cast_signed() - half
    }

    fn turn(&mut self) -> u16 {
        u16::try_from(self.next(65_536)).unwrap_or(0)
    }

    fn one_in(&mut self, count: u32) -> bool {
        self.next(count) == 0
    }
}

/// The models and pictures of the test world and of all cases, with people.
pub struct SolidStreet {
    provider: Arc<FakeResourceProvider>,
    /// The ground, stairs, a box, the arm, its sleeve, blades, a person and a leaf.
    world: SolidScene,
    /// Those of the cases, as they stand there.
    sprites: Vec<SolidSprite>,
}

const PERSON_MODEL: u32 = 6;
const LEAF_MODEL: u32 = 7;

impl SolidStreet {
    /// `None` if a model could not be made.
    #[must_use]
    pub fn new() -> Option<Self> {
        let mut cases = SolidCases::new();
        let mut sprites = Vec::new();
        for case in SolidCase::all() {
            sprites.extend(cases.scene(&case, true)?.sprites);
        }
        let provider = cases.provider();
        insert_solid_world(&provider).ok()?;
        let mut world = solid_world().ok()?;
        let skin = world.models[1].textures[0];
        for (id, model, texture) in [(PERSON, person_model()?, skin), (LEAF, leaf_model()?, None)] {
            let bytes = model.bytes().to_vec();
            let name = (ResourceId(id), 1, digest_of(&bytes));
            provider.insert(name.0, name.1, bytes).ok()?;
            world.models.push(SolidModel {
                model: name,
                textures: vec![texture],
            });
        }
        Some(Self {
            provider,
            world,
            sprites,
        })
    }

    #[must_use]
    pub fn provider(&self) -> Arc<FakeResourceProvider> {
        self.provider.clone()
    }

    fn thing(id: u32, model: u32, place: [i32; 3], turn: u16) -> SolidThing {
        SolidThing {
            semantic_id: SemanticId(id),
            part: 0,
            model,
            body: None,
            pose: 0,
            level: 0,
            place,
            turn,
            dyes: [None; 4],
            marks: SolidMarks::default(),
        }
    }

    /// Ground, walls of 60 stairs, 100 things and so many people, whose poses go on with
    /// `step`. It fills a picture of 1,920 by 1,080 pixels.
    #[must_use]
    pub fn scene(&self, people: u16, step: u16, camera: SolidCamera) -> SolidScene {
        const TILE: i32 = PLACE_STEPS_PER_TILE;
        let mut things = Vec::new();
        let mut add = |model: u32, x: i32, z: i32, turn: u16| {
            let id = u32::try_from(things.len()).unwrap_or(0) + 1;
            things.push(Self::thing(id, model, [x, 0, z], turn));
        };
        for x in -5..5 {
            for z in -5..5 {
                add(0, x * 8 * TILE, z * 8 * TILE, 0);
            }
        }
        for at in 0..60 {
            let row = if at < 30 { -5 } else { 5 };
            add(1, (at % 30 - 15) * TILE, row * TILE, 0);
        }
        for at in 0..100_u16 {
            let model = if at % 2 == 0 { 2 } else { 5 };
            let [column, row] = [at % 25, at / 25].map(i32::from);
            add(
                model,
                (column - 12) * 4_700,
                (row * 2 - 3) * TILE,
                at.wrapping_mul(991),
            );
        }
        for at in 0..people {
            let [column, row] = [at % 10, at / 10].map(i32::from);
            add(
                PERSON_MODEL,
                (column - 5) * 5_000,
                (row - 5) * 4_500 + 900,
                at.wrapping_mul(7_919),
            );
        }
        for (at, thing) in (0_u16..).zip(&mut things) {
            if thing.model == PERSON_MODEL {
                thing.pose = at.wrapping_mul(7).wrapping_add(step) % POSES;
            }
        }
        SolidScene {
            camera,
            things,
            ..self.world.clone()
        }
    }

    /// The camera over the street.
    #[must_use]
    pub fn camera(turn: u16) -> SolidCamera {
        SolidCamera {
            turn,
            ..isometric_camera([0; 3])
        }
    }

    /// A scene made by chance: things and sprites of every kind, from any side, at any
    /// tilt and scale and with any reading. The same `seed` gives the same scene.
    #[must_use]
    pub fn by_chance(&self, seed: u32) -> SolidScene {
        let mut dice = Dice((u64::from(seed) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let scale = match dice.next(4) {
            0 => ISOMETRIC_SCALE,
            // From an eighth of the usual scale up to the largest.
            _ => ((ISOMETRIC_SCALE / 8) << dice.next(7)) + dice.next(ISOMETRIC_SCALE / 8),
        };
        let scale = scale.min(MAXIMUM_SCALE);
        // About what a small picture shows.
        let reach = i32::try_from(u64::from(ISOMETRIC_SCALE) * 16_384 / u64::from(scale))
            .unwrap_or(i32::MAX)
            .max(2_048);
        // Anywhere, but not so far that the edge of the world is near.
        let middle = [1 << 24, 1 << 16, 1 << 24].map(|half| dice.around(half));
        let camera = SolidCamera {
            middle,
            turn: dice.turn(),
            tilt: match dice.next(6) {
                0 => 0,
                1 => MAXIMUM_TILT,
                2 | 3 => 3_000,
                _ => u16::try_from(dice.next(u32::from(MAXIMUM_TILT))).unwrap_or(0),
            },
            scale,
        };
        let reading = match dice.next(3) {
            0 => SolidReading::default(),
            1 => SolidReading {
                calm: 256,
                softness: 0,
            },
            _ => SolidReading {
                calm: u16::try_from(dice.next(257)).unwrap_or(0),
                softness: u16::try_from(dice.next(513)).unwrap_or(0),
            },
        };
        let mut things = vec![Self::thing(1, 0, middle, 0)];
        for id in 2..3 + dice.next(12) {
            let model = 1 + dice.next(LEAF_MODEL);
            let place = [
                middle[0] + dice.around(reach),
                middle[1] + dice.around(reach / 8),
                middle[2] + dice.around(reach),
            ];
            let mut thing = Self::thing(id, model, place, dice.turn());
            thing.level = u8::try_from(dice.next(3)).unwrap_or(0);
            if dice.one_in(3) {
                let color = [0; 3].map(|_: i32| u8::try_from(dice.next(256)).unwrap_or(0));
                thing.dyes = [Some(color); 4];
            }
            match model {
                // The sleeve hangs on the arm.
                4 => (thing.body, thing.pose) = (Some(3), 3),
                3 => thing.pose = 3,
                PERSON_MODEL => thing.pose = dice.turn() % POSES,
                _ => (),
            }
            if dice.one_in(10) {
                // So far away that nothing of it shows, or that its depth needs more than
                // 32 bits.
                let far = dice.next(4).cast_signed() * (1 << 22) + (1 << 22);
                thing.place[dice.next(3) as usize] += if dice.one_in(2) { far } else { -far };
            }
            things.push(thing);
        }
        let mut sprites = Vec::new();
        for id in 100..100 + dice.next(8) {
            let mut sprite = self.sprites[dice.next(whole(self.sprites.len())) as usize];
            sprite.semantic_id = SemanticId(id);
            sprite.part = 0;
            sprite.rank = u8::try_from(id - 100).unwrap_or(0) * 2;
            sprite.place = [
                middle[0] + dice.around(reach),
                middle[1] + dice.around(reach / 8),
                middle[2] + dice.around(reach),
            ];
            if dice.one_in(4) {
                sprite.stands = Stands::Free {
                    back: u16::try_from(dice.next(2_048)).unwrap_or(0),
                };
            }
            sprites.push(sprite);
        }
        SolidScene {
            camera,
            reading,
            things,
            sprites,
            ..self.world.clone()
        }
    }
}

/// The scene from one of many cameras: from every side, now and then at other tilts and
/// scales.
#[must_use]
pub fn seen_from(mut solid: SolidScene, number: u16) -> SolidScene {
    let camera = &mut solid.camera;
    // Straight views are the hardest: borders of texels run through middles of pixels.
    camera.turn = if number.is_multiple_of(8) {
        ISOMETRIC_TURN.wrapping_add((number / 8 % 8) * 8_192)
    } else {
        number.wrapping_mul(40_503).wrapping_add(977)
    };
    let kind = usize::from(number / 8 % 8);
    camera.tilt = [3_000, 3_000, 3_000, 4_500, 3_000, 1_500, 6_000, 3_000][kind];
    let kind = usize::from(number / 4 % 8);
    camera.scale = camera.scale / 100 * [100, 100, 100, 150, 100, 70, 200, 100][kind];
    solid
}

fn whole(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// A scene of a solid world alone, over dark blue.
///
/// # Errors
/// Returns what is wrong with it.
pub fn solid_scene(solid: SolidScene, width: u32, height: u32) -> Result<SceneBundle, SceneError> {
    let viewport = Viewport {
        width,
        height,
        scale_milli: 1_000,
    };
    let clear = [0.08, 0.09, 0.12, 1.0];
    SceneBundle::from_quads(1, 0, viewport, clear, [], SceneLimits::default())?
        .with_solid(Some(solid))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReferenceRenderer, offscreen_target};
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};

    fn render(street: &SolidStreet, solid: SolidScene) -> FrameOutput {
        let (width, height) = (160, 112);
        ReferenceRenderer::new(offscreen_target(width, height))
            .unwrap()
            .render(RenderRequest {
                scene: &solid_scene(solid, width, height).unwrap(),
                resources: street.provider(),
            })
            .unwrap()
    }

    #[test]
    fn scenes_made_by_chance_show_things_of_every_kind() {
        let street = SolidStreet::new().unwrap();
        assert_eq!(street.by_chance(5), street.by_chance(5));
        let mut kinds = std::collections::BTreeMap::new();
        for seed in 0..120 {
            let solid = street.by_chance(seed);
            let frame = render(&street, solid.clone());
            for thing in &solid.things {
                if frame.semantic_ids.contains(&thing.semantic_id.0) {
                    *kinds.entry(i64::from(thing.model)).or_insert(0) += 1;
                }
            }
            for sprite in &solid.sprites {
                if frame.semantic_ids.contains(&sprite.semantic_id.0) {
                    *kinds.entry(-1).or_insert(0) += 1;
                }
            }
        }
        assert_eq!(kinds.len(), 9, "{kinds:?}");
        assert!(kinds.values().all(|count| *count >= 10), "{kinds:?}");
    }

    #[test]
    fn a_street_has_people_that_move() {
        let street = SolidStreet::new().unwrap();
        let scene = |step| street.scene(20, step, SolidStreet::camera(0));
        assert_eq!(scene(0).things.len(), 280);
        let near = |step| {
            let mut solid = scene(step);
            let person = solid.things[279].place;
            solid.camera.middle = person;
            render(&street, solid)
        };
        let (now, later) = (near(0).semantic_ids, near(9).semantic_ids);
        assert!(now.contains(&280));
        let changed = now.iter().zip(&later);
        assert!(changed.filter(|(one, other)| one != other).count() > 20);
    }
}
