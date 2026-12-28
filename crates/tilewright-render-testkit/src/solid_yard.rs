// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A yard with everything that the look of solid scenes is about: a closed room with a
//! lamp in it, a round rock, a slope, a platform, people and small plants.

use crate::{
    FakeResourceProvider, digest_of, isometric_camera,
    models::{Shapes, surface},
    solid_world, solid_world_provider,
};
use std::sync::Arc;
use tilewright_render_resources::{Finish, Model, ModelKind, ModelPoint};
use tilewright_scene::{
    Error as SceneError, LightField, ResourceId, SceneBundle, SceneLimits, SceneTables, SemanticId,
    SolidLight, SolidLine, SolidLook, SolidMarks, SolidModel, SolidScene, SolidSides, SolidSpot,
    SolidThing, TextureIdentity, Viewport,
};

const TILE: i32 = 4_096;

/// The light in the room and outside it, as the samples of a field.
const INSIDE: [u16; 4] = [32_000, 22_000, 7_000, 0];
const OUTSIDE: [u16; 4] = [7_000, 9_500, 14_000, 0];
/// No face may ever show it.
const NOWHERE: [u16; 4] = [32_767, 0, 32_767, 0];

/// The models and the light of the yard, which is 8 x 8 tiles around the place 0.
pub struct SolidYard {
    provider: Arc<FakeResourceProvider>,
    solid: SolidScene,
}

/// Tiles across and down.
const SIDE: i32 = 8;

impl SolidYard {
    pub const GROUND: u32 = 1;
    pub const SLOPE: u32 = 2;
    pub const PLATFORM: u32 = 3;
    pub const ROCK: u32 = 4;
    /// On the ground, on the platform and in the room.
    pub const PEOPLE: [u32; 3] = [5, 6, 7];
    pub const PLANTS: u32 = 8;
    /// The first of the pieces of the walls, which are the last things.
    pub const WALLS: u32 = 100;

    /// `None` if a model could not be made.
    #[must_use]
    pub fn new() -> Option<Self> {
        let provider = solid_world_provider().ok()?;
        let mut world = solid_world().ok()?;
        let stone = world.models[1].textures[0];
        let person = [([-600, 0, -400], [600, 6_400, 400])];
        let new = [
            (
                blocks(&[([0; 3], [4_096, 5_120, 4_096])], stone.is_some())?,
                stone,
            ),
            (blocks(&person, false)?, None),
            (
                blocks(&[([0, 3_796, 0], [4_096, 4_096, 4_096])], true)?,
                stone,
            ),
            (slope()?, stone),
            (rock()?, stone),
        ];
        let first = u32::try_from(world.models.len()).ok()?;
        for (id, (model, texture)) in (900..).zip(new) {
            let bytes = model.bytes().to_vec();
            let model: TextureIdentity = (ResourceId(id), 1, digest_of(&bytes));
            provider.insert(model.0, 1, bytes).ok()?;
            let textures = vec![texture];
            world.models.push(SolidModel { model, textures });
        }
        let [wall, person, platform, slope, rock] = [0, 1, 2, 3, 4].map(|at| first + at);
        let mut things = vec![
            piece(Self::GROUND, 0, [0; 3]),
            piece(Self::SLOPE, slope, [2, 0, 2]),
            piece(Self::PLATFORM, platform, [-3, 0, 2]),
            piece(Self::ROCK, rock, [2, 0, -2]),
        ];
        let people = [
            [6_000, 0, 5_500],
            [-10_300, TILE, 10_200],
            [-6_144, 0, -6_144],
        ];
        for (id, place) in Self::PEOPLE.into_iter().zip(people) {
            things.push(who(id, person, place));
        }
        let mut plants = who(Self::PLANTS, 5, [2_048, 0, 10_240]);
        (plants.marks.line, plants.marks.spot, plants.marks.held) = (SolidLine::None, None, false);
        things.push(plants);
        let around = (-3..=0).flat_map(|x| (-3..=0).map(move |z| [x, z]));
        for (id, [x, z]) in (Self::WALLS..).zip(around.filter(|tile| walled(*tile))) {
            things.push(piece(id, wall, [x, 0, z]));
        }
        world.things = things;
        world.camera = isometric_camera([0; 3]);
        world.look = SolidLook {
            samples: 2,
            step: 1,
            line: 165,
            crease: 215,
            sides: [220, 256, 240, 200, 180, 190],
            hold: 256,
            light_from: [-SIDE / 2; 2],
        };
        Some(Self {
            provider,
            solid: world,
        })
    }

    #[must_use]
    pub fn provider(&self) -> Arc<FakeResourceProvider> {
        self.provider.clone()
    }

    /// The yard as [`SolidYard::bundle`] takes it.
    #[must_use]
    pub fn solid(&self) -> SolidScene {
        self.solid.clone()
    }

    /// Whether a place, in tile sides, is in the room.
    #[must_use]
    pub fn in_room([x, z]: [f64; 2]) -> bool {
        [x, z].iter().all(|part| (-2.0..0.0).contains(part))
    }

    /// The light: each tile has one all over. Under walls and the rock it is one that no
    /// face may show, but where they look up.
    ///
    /// # Panics
    /// If the limits of light fields changed.
    #[must_use]
    pub fn field() -> LightField {
        let (side, steps) = (SIDE.unsigned_abs(), 2);
        let mut samples = Vec::new();
        for plane in 0..6 {
            for row in 0..side * steps {
                for column in 0..side * steps {
                    let tile = [column, row].map(|at| (at / steps).cast_signed() - SIDE / 2);
                    let middle = tile.map(|at| f64::from(at) + 0.5);
                    samples.push(if walled(tile) || tile == [2, -2] {
                        if plane < 2 { OUTSIDE } else { NOWHERE }
                    } else if Self::in_room(middle) {
                        INSIDE
                    } else {
                        OUTSIDE
                    });
                }
            }
        }
        LightField::new(side, side, 3, steps, samples).expect("it is small")
    }

    /// A scene with this light.
    ///
    /// # Errors
    /// Returns what is wrong with it.
    pub fn bundle(
        solid: SolidScene,
        field: LightField,
        [width, height]: [u32; 2],
    ) -> Result<SceneBundle, SceneError> {
        let viewport = Viewport {
            width,
            height,
            scale_milli: 1_000,
        };
        let tables = SceneTables {
            light: Some(Arc::new(field)),
            ..SceneTables::default()
        };
        let clear = [0.02, 0.02, 0.03, 1.0];
        SceneBundle::from_tables(1, 0, viewport, clear, tables, [], SceneLimits::default())?
            .with_solid(Some(solid))
    }
}

/// Whether a wall fills the tile: a ring of 4 x 4 tiles around the room.
fn walled(tile: [i32; 2]) -> bool {
    let within = |low: i32, high: i32| tile.iter().all(|at| (low..=high).contains(at));
    within(-3, 0) && !within(-2, -1)
}

fn thing(id: u32, model: u32, place: [i32; 3], marks: SolidMarks) -> SolidThing {
    SolidThing {
        semantic_id: SemanticId(id),
        part: 0,
        model,
        body: None,
        pose: 0,
        level: 0,
        place,
        turn: 0,
        dyes: [None; 4],
        marks,
    }
}

/// A piece of the map at a tile.
fn piece(id: u32, model: u32, tile: [i32; 3]) -> SolidThing {
    let [x, _, z] = tile;
    // The ground is all one piece.
    let tiles = if id == SolidYard::GROUND {
        [-SIDE / 2, -SIDE / 2, SIDE / 2, SIDE / 2]
    } else {
        [x, z, x + 1, z + 1]
    };
    let marks = SolidMarks {
        light: SolidLight::Own {
            ground: 0,
            tiles,
            sides: Some(SolidSides {
                front: 1,
                back: 2,
                out: 2_048,
            }),
            floor: 0,
            tall: 4_096,
        },
        line: SolidLine::Map,
        takes_spots: true,
        ..SolidMarks::default()
    };
    thing(id, model, tile.map(|at| at * TILE), marks)
}

/// Somebody or something that stands there.
fn who(id: u32, model: u32, place: [i32; 3]) -> SolidThing {
    let marks = SolidMarks {
        light: SolidLight::At {
            level: 0,
            place: [place[0], place[2]],
            floor: place[1],
            tall: 4_096,
        },
        line: SolidLine::Thing,
        spot: Some(SolidSpot {
            radius: 1_400,
            strength: 110,
        }),
        takes_spots: false,
        held: true,
    };
    thing(id, model, place, marks)
}

fn blocks(blocks: &[([i16; 3], [i16; 3])], picture: bool) -> Option<Model> {
    let mut shapes = Shapes::new(1);
    shapes.level();
    for (low, high) in blocks {
        shapes.block(0, *low, *high);
    }
    let mut surface = surface(Finish::Plain, [200; 3]);
    surface.picture = picture.then(|| "stone".to_owned());
    Model::make(&shapes.into_parts(ModelKind::Still, vec![surface])).ok()
}

/// A tile that rises to the north by half a tile side, with its three upright sides.
fn slope() -> Option<Model> {
    let mut shapes = Shapes::new(1);
    shapes.level();
    let (side, high) = (4_096, 2_048);
    shapes.side(
        0,
        [0, 114, 57],
        255,
        [[0, 0, side], [side, 0, side], [side, high, 0], [0, high, 0]],
    );
    shapes.side(
        0,
        [0, 0, -127],
        255,
        [[side, 0, 0], [0, 0, 0], [0, high, 0], [side, high, 0]],
    );
    shapes.side(
        0,
        [127, 0, 0],
        255,
        [
            [side, 0, side],
            [side, 0, 0],
            [side, high, 0],
            [side, 0, side],
        ],
    );
    shapes.side(
        0,
        [-127, 0, 0],
        255,
        [[0, 0, 0], [0, 0, side], [0, 0, side], [0, high, 0]],
    );
    let mut stone = surface(Finish::Plain, [255; 3]);
    stone.picture = Some("stone".to_owned());
    Model::make(&shapes.into_parts(ModelKind::Still, vec![stone])).ok()
}

/// Half an egg in the middle of a tile, whose sides are up to 0.35 inside its edges.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn rock() -> Option<Model> {
    const AROUND: u16 = 24;
    const RINGS: u16 = 7;
    let mut shapes = Shapes::new(1);
    shapes.level();
    let mut stone = surface(Finish::Plain, [255; 3]);
    stone.picture = Some("stone".to_owned());
    let mut parts = shapes.into_parts(ModelKind::Still, vec![stone]);
    let quarter = std::f64::consts::FRAC_PI_2;
    for ring in 0..=RINGS {
        let (up, out) = (f64::from(ring) / f64::from(RINGS) * quarter).sin_cos();
        for number in 0..AROUND {
            let turn = f64::from(number) / f64::from(AROUND) * 4.0 * quarter;
            let (south, east) = turn.sin_cos();
            let place = [0.5 + 0.45 * out * east, 0.95 * up, 0.5 + 0.45 * out * south];
            // An egg is steeper than a ball.
            let facing = [out * east / 0.45, up / 0.95, out * south / 0.45];
            let length = facing.iter().map(|part| part * part).sum::<f64>().sqrt();
            parts.points.push(ModelPoint {
                place: place.map(|part| (part * 4_096.0).round() as i16),
                shade: 255,
                facing: facing.map(|part| (part / length * 127.0).round() as i8),
                surface: 0,
                texture: [number * 2_700, ring * 9_000],
            });
        }
    }
    for ring in 0..RINGS {
        for number in 0..AROUND {
            let row = ring * AROUND;
            let [one, two] = [number, (number + 1) % AROUND].map(|at| row + at);
            let [over, beside] = [one + AROUND, two + AROUND];
            parts.corners.extend([one, over, two, two, over, beside]);
        }
    }
    parts.levels[0].points = u32::try_from(parts.points.len()).ok()?;
    parts.levels[0].corners = vec![u32::try_from(parts.corners.len()).ok()?];
    Model::make(&parts).ok()
}
