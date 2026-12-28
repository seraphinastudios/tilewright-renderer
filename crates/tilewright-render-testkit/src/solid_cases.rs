// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Cases of who stands before whom in a solid world. All things are blocks. Each
//! case can show them as models, or as pictures of those models painted for an
//! isometric view, with people who are always models.

use crate::{
    FakeResourceProvider, ReferenceRenderer, digest_of, isometric_camera,
    models::{Shapes, surface},
    offscreen_target,
    solid_world::with_shaded_sides,
    texture_envelope,
};
use std::sync::Arc;
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::{Finish, Model, ModelKind, place_on_sprite};
use tilewright_scene::{
    ResourceId, SceneBundle, SceneLimits, SemanticId, SolidArt, SolidCamera, SolidLook, SolidMarks,
    SolidModel, SolidReading, SolidScene, SolidSprite, SolidThing, Stands, TextureIdentity,
    TextureRect, Viewport,
};

const SOUTH: u16 = 32_768;
const EAST: u16 = 16_384;

/// Two corners, in hundredths of a tile side, and a colour.
type Block = ([i16; 3], [i16; 3], [u8; 3]);

const WOOD: [u8; 3] = [150, 100, 60];
const DARK: [u8; 3] = [105, 68, 42];
const LINEN: [u8; 3] = [225, 220, 205];
const STONE: [u8; 3] = [165, 165, 175];

/// How a thing is shown as a picture.
#[derive(Clone, Copy, Debug)]
struct Shown {
    stands: Stands,
    /// The point of the thing that is the foot of its picture, in hundredths.
    foot: [i32; 3],
    rank: u8,
    /// The picture on which it lies: its foot, and the side it faces.
    on: Option<([i32; 3], u16)>,
}

const fn shown(stands: Stands, foot: [i32; 3], rank: u8) -> Shown {
    Shown {
        stands,
        foot,
        rank,
        on: None,
    }
}

const fn south(foot: [i32; 3], rank: u8) -> Shown {
    shown(
        Stands::Along {
            side: SOUTH,
            back: 0,
        },
        foot,
        rank,
    )
}

/// How far a chest, or a bed that is one picture, steps back: 0.3 tile sides.
const BACK: u16 = 1_229;

/// The side that faces the viewer of the art.
const VIEWER: u16 = SolidArt::ISOMETRIC.turn - SOUTH;

const FREE: Shown = shown(Stands::Free { back: 0 }, [0; 3], 0);

/// What of a thing's painted art one of its pictures shows.
#[derive(Clone, Copy, Debug)]
struct Piece {
    /// Its block.
    block: usize,
    /// Only the sides that face up, or only the others.
    up: Option<bool>,
    shown: Shown,
}

struct Object {
    blocks: Vec<Block>,
    /// In hundredths.
    place: [i32; 3],
    /// `None` for a model in both.
    shown: Option<Shown>,
    /// How the art to the right of its foot stands, if not as the rest.
    end: Option<Stands>,
    /// More than one picture, instead of `shown`.
    pieces: Vec<Piece>,
    /// Where a model lies on a picture, as `Shown::on`.
    lies: Option<([i32; 3], u16)>,
}

impl Object {
    const fn new(blocks: Vec<Block>, place: [i32; 3], shown: Option<Shown>) -> Self {
        Self {
            blocks,
            place,
            shown,
            end: None,
            pieces: Vec::new(),
            lies: None,
        }
    }
}

/// One case: its things, and where people stand, in hundredths.
pub struct SolidCase {
    pub name: &'static str,
    objects: Vec<Object>,
    people: Vec<[i32; 3]>,
}

/// The identity of the ground.
pub const GROUND: u32 = 1;
/// The identity of the first thing of a case.
pub const FIRST_OBJECT: u32 = 10;
/// The identity of the first person of a case.
pub const FIRST_PERSON: u32 = 100;

fn person() -> Vec<Block> {
    vec![
        ([-16, 0, -10], [16, 75, 10], [70, 75, 100]),
        ([-22, 75, -12], [22, 130, 12], [60, 110, 170]),
        ([-11, 130, -11], [11, 156, 11], [230, 185, 150]),
    ]
}

/// A table so wide and a tile deep.
fn table(half: i16) -> Vec<Block> {
    vec![
        ([-half, 66, -50], [half, 74, 50], WOOD),
        ([-half + 4, 0, -46], [-half + 14, 66, -36], DARK),
        ([half - 14, 0, -46], [half - 4, 66, -36], DARK),
        ([-half + 4, 0, 36], [-half + 14, 66, 46], DARK),
        ([half - 14, 0, 36], [half - 4, 66, 46], DARK),
    ]
}

impl SolidCase {
    /// All cases.
    #[must_use]
    pub fn all() -> Vec<Self> {
        vec![
            Self::chest(),
            Self::loot(),
            Self::carpets(),
            Self::bed(),
            Self::cut_bed(),
            Self::painting(),
            Self::door(),
            Self::tree(),
            Self::deck(),
            Self::statue(),
        ]
    }

    /// A person in the same place as a chest that stands on a rug.
    fn chest() -> Self {
        Self {
            name: "chest",
            objects: vec![
                Object::new(
                    vec![
                        ([-34, 0, -22], [34, 34, 22], WOOD),
                        ([-36, 34, -24], [36, 48, 24], DARK),
                    ],
                    [0; 3],
                    Some(shown(Stands::Free { back: BACK }, [0; 3], 1)),
                ),
                Object::new(
                    vec![([-90, 0, -90], [90, 1, 90], LINEN)],
                    [0; 3],
                    Some(shown(Stands::Flat, [0; 3], 0)),
                ),
            ],
            people: vec![[0, 1, 0]],
        }
    }

    /// A long table with loot, and people beside both of its ends, behind it and in
    /// front of it. Its art is cut at the corner that is nearest to the viewer.
    fn loot() -> Self {
        let corner = [150, 0, 50];
        let mut table = Object::new(table(150), [0; 3], Some(south(corner, 0)));
        table.end = Some(Stands::Along {
            side: EAST,
            back: 0,
        });
        let flask = |place: [i32; 3], color, side, rank| {
            Object::new(
                vec![
                    ([-7, 0, -7], [7, 16, 7], color),
                    ([-3, 16, -3], [3, 26, 3], LINEN),
                ],
                place,
                Some(Shown {
                    on: Some((corner, side)),
                    ..shown(Stands::Along { side, back: 0 }, [0; 3], rank)
                }),
            )
        };
        Self {
            name: "long table with loot",
            objects: vec![
                table,
                flask([-90, 74, 5], [190, 50, 50], SOUTH, 1),
                flask([-10, 74, -14], [60, 90, 200], SOUTH, 2),
                flask([8, 74, 10], [70, 170, 80], SOUTH, 3),
                flask([110, 74, -5], [220, 180, 60], EAST, 4),
            ],
            people: vec![[-205, 0, 0], [205, 0, 0], [-70, 0, -85], [80, 0, 85]],
        }
    }

    fn carpets() -> Self {
        let carpet = |half: [i16; 2], color, place, rank| {
            Object::new(
                vec![([-half[0], 0, -half[1]], [half[0], 1, half[1]], color)],
                place,
                Some(shown(Stands::Flat, [0; 3], rank)),
            )
        };
        Self {
            name: "two carpets",
            objects: vec![
                carpet([150, 100], [170, 50, 50], [0; 3], 0),
                carpet([80, 50], [60, 80, 170], [50, 1, 20], 1),
            ],
            people: vec![[-90, 1, 40], [60, 2, 10], [0, 0, 135]],
        }
    }

    /// A bed whose high head is in the north, somebody asleep in it, and people
    /// right behind the head, at both sides of the bed and at its end. As one
    /// picture it is right in the view of the art, not when the camera turns.
    fn bed() -> Self {
        let mut sleeper = Object::new(
            vec![
                ([-22, 0, -60], [22, 20, 80], [150, 60, 70]),
                ([-12, 0, -86], [12, 20, -62], [230, 185, 150]),
            ],
            [0, 45, 0],
            None,
        );
        // Before the picture, as far as that steps back from its foot.
        sleeper.lies = Some(([30, 0, 30], VIEWER));
        Self {
            name: "bed",
            objects: vec![
                Object::new(
                    vec![
                        ([-48, 10, -92], [48, 45, 96], LINEN),
                        ([-52, 0, -102], [52, 112, -92], DARK),
                        ([-52, 0, 96], [52, 58, 104], DARK),
                    ],
                    [0; 3],
                    Some(shown(Stands::Free { back: BACK }, [0; 3], 0)),
                ),
                sleeper,
            ],
            people: vec![
                [0, 0, -128],
                [85, 0, -20],
                [0, 0, 135],
                [85, 0, -80],
                [-85, 0, -20],
                [-85, 0, -80],
            ],
        }
    }

    /// The same bed, its art cut into four pictures.
    fn cut_bed() -> Self {
        let mut case = Self::bed();
        case.objects[1].lies = None;
        let bed = &mut case.objects[0];
        bed.shown = None;
        let piece = |block, up, shown| Piece { block, up, shown };
        let east = Stands::Along {
            side: EAST,
            back: 0,
        };
        bed.pieces = vec![
            piece(0, Some(true), shown(Stands::Flat, [0, 45, 0], 0)),
            piece(0, Some(false), shown(east, [48, 0, 0], 0)),
            piece(1, None, south([0, 0, -92], 0)),
            piece(2, None, south([0, 0, 104], 0)),
        ];
        Self {
            name: "bed in four pictures",
            ..case
        }
    }

    /// A wall with a painting, and people before and behind it.
    fn painting() -> Self {
        Self {
            name: "painting",
            objects: vec![
                Object::new(
                    vec![
                        ([-35, -22, 0], [35, 22, 4], [200, 160, 60]),
                        ([-28, -16, 4], [28, 16, 5], [60, 120, 150]),
                    ],
                    [0, 105, 15],
                    Some(shown(Stands::OnWall { side: SOUTH }, [0; 3], 0)),
                ),
                Object::new(vec![([-200, 0, -15], [200, 170, 15], STONE)], [0; 3], None),
            ],
            people: vec![[20, 0, 60], [-60, 0, -60]],
        }
    }

    /// A door in a wall, and somebody in it.
    fn door() -> Self {
        Self {
            name: "open door",
            objects: vec![
                Object::new(
                    vec![
                        ([-50, 0, -4], [-40, 170, 4], DARK),
                        ([40, 0, -4], [50, 170, 4], DARK),
                        ([-40, 160, -4], [40, 170, 4], DARK),
                    ],
                    [0, 0, 16],
                    Some(south([0, 0, 4], 0)),
                ),
                Object::new(
                    vec![
                        ([-200, 0, -15], [-50, 170, 15], STONE),
                        ([50, 0, -15], [200, 170, 15], STONE),
                    ],
                    [0; 3],
                    None,
                ),
            ],
            people: vec![[0; 3], [0, 0, 80], [0, 0, -80]],
        }
    }

    fn tree() -> Self {
        Self {
            name: "tree",
            objects: vec![Object::new(
                vec![
                    ([-10, 0, -10], [10, 110, 10], DARK),
                    ([-55, 110, -55], [55, 200, 55], [70, 130, 60]),
                    ([-30, 200, -30], [30, 250, 30], [85, 150, 70]),
                ],
                [0; 3],
                Some(FREE),
            )],
            people: vec![[0, 0, 85], [0, 0, -85], [85, 0, 0], [-85, 0, 0]],
        }
    }

    /// A deck with people on, below and before it.
    fn deck() -> Self {
        Self {
            name: "deck",
            objects: vec![Object::new(
                vec![([-100, -8, -100], [100, 0, 100], WOOD)],
                [0, 180, 0],
                Some(shown(Stands::Flat, [0; 3], 0)),
            )],
            people: vec![[0, 180, 0], [20, 0, 20], [0, 0, 150], [0, 0, -150]],
        }
    }

    /// A thing of two by two tiles, people at its corners and beside it.
    fn statue() -> Self {
        let around = [-140, 0, 140];
        let people = around
            .iter()
            .flat_map(|x| around.iter().map(|z| [*x, 0, *z]));
        Self {
            name: "2 x 2 tiles",
            objects: vec![Object::new(
                vec![
                    ([-95, 0, -95], [95, 35, 95], STONE),
                    ([-45, 35, -45], [45, 190, 45], [140, 140, 155]),
                    ([-30, 190, -30], [30, 240, 30], [185, 185, 195]),
                ],
                [0; 3],
                Some(FREE),
            )],
            people: people.filter(|place| *place != [0; 3]).collect(),
        }
    }

    /// How many people it has.
    #[must_use]
    pub const fn people(&self) -> usize {
        self.people.len()
    }

    /// How many things it has.
    #[must_use]
    pub const fn objects(&self) -> usize {
        self.objects.len()
    }
}

fn steps(hundredths: i32) -> i32 {
    (hundredths * 4_096 + 50).div_euclid(100)
}

fn model(blocks: &[Block]) -> Option<Model> {
    let mut shapes = Shapes::new(blocks.len());
    shapes.level();
    let place = |place: [i16; 3]| place.map(|part| i16::try_from(steps(part.into())).unwrap_or(0));
    let mut surfaces = Vec::new();
    for (at, (low, high, color)) in (0..).zip(blocks) {
        shapes.block(at, place(*low), place(*high));
        surfaces.push(surface(Finish::Plain, *color));
    }
    let model = Model::make(&shapes.into_parts(ModelKind::Still, surfaces)).ok()?;
    with_shaded_sides(&model).ok()
}

/// The resources of cases, and the frames and feet of the pictures in them.
#[derive(Default)]
pub struct SolidCases {
    provider: Arc<FakeResourceProvider>,
    next: u64,
}

const BAKED: u32 = 320;

impl SolidCases {
    #[must_use]
    pub fn new() -> Self {
        Self {
            provider: Arc::default(),
            next: 1,
        }
    }

    #[must_use]
    pub fn provider(&self) -> Arc<FakeResourceProvider> {
        self.provider.clone()
    }

    fn insert(&mut self, bytes: Vec<u8>) -> Option<TextureIdentity> {
        let name = (ResourceId(self.next), 1, digest_of(&bytes));
        self.next += 1;
        self.provider.insert(name.0, name.1, bytes).ok()?;
        Some(name)
    }

    fn insert_model(&mut self, blocks: &[Block]) -> Option<SolidModel> {
        let model = self.insert(model(blocks)?.bytes().to_vec())?;
        let textures = vec![None; blocks.len()];
        Some(SolidModel { model, textures })
    }

    /// Paints what is seen of a thing, or a piece of that, for an isometric view:
    /// the texture, its size and the texel of the thing's `foot`.
    fn paint(
        &mut self,
        blocks: &[Block],
        foot: [i32; 3],
        piece: Option<&Piece>,
    ) -> Option<(TextureIdentity, TextureRect, [i32; 2])> {
        // Each block by itself, to tell them apart.
        let models = (blocks.iter())
            .map(|block| self.insert_model(std::slice::from_ref(block)))
            .collect::<Option<Vec<_>>>()?;
        let things = (0..).zip(&models).map(|(at, _)| thing(at + 1, at, [0; 3]));
        let scene = SolidScene {
            camera: isometric_camera(foot.map(steps)),
            reading: SolidReading::default(),
            things: things.collect(),
            models,
            art: SolidArt::ISOMETRIC,
            sprites: Vec::new(),
            look: SolidLook::default(),
        };
        let mut frame = render(&bundle(scene, [BAKED; 2])?, self.provider())?;
        if let Some(piece) = piece {
            let facing = frame.solid.as_ref()?.facing.iter();
            for ((coverage, id), facing) in
                (frame.coverage.iter_mut().zip(&frame.semantic_ids)).zip(facing)
            {
                let kept = *id as usize == piece.block + 1
                    && piece.up.is_none_or(|up| up == (facing[1] > 0));
                if !kept {
                    *coverage = 0;
                }
            }
        }
        let covered: Vec<_> = (0_u32..)
            .zip(&frame.coverage)
            .filter(|(_, coverage)| **coverage > 0)
            .map(|(at, _)| [at % BAKED, at / BAKED])
            .collect();
        let least = |axis: usize| covered.iter().map(|at| at[axis]).min();
        let most = |axis: usize| covered.iter().map(|at| at[axis]).max();
        let (left, top) = (least(0)?, least(1)?);
        let (width, height) = (most(0)? + 1 - left, most(1)? + 1 - top);
        let texels: Vec<[u8; 4]> = (top..top + height)
            .flat_map(|y| (left..left + width).map(move |x| (y * BAKED + x) as usize))
            .map(|at| {
                let texel = &frame.rgba8[at * 4..at * 4 + 4];
                [texel[0], texel[1], texel[2], frame.coverage[at]]
            })
            .collect();
        let texture = self.insert(texture_envelope(width, height, &texels).0)?;
        let from = |edge: u32| (BAKED / 2).cast_signed() - edge.cast_signed();
        Some((
            texture,
            TextureRect::whole(width, height),
            [from(left), from(top)],
        ))
    }

    /// A case, its things as pictures or as models.
    ///
    /// `None` if a model could not be made.
    pub fn scene(&mut self, case: &SolidCase, pictures: bool) -> Option<SolidScene> {
        let ground = self.insert_model(&[([-600, -20, -600], [600, 0, 600], [110, 140, 90])])?;
        let mut models = vec![ground, self.insert_model(&person())?];
        let mut things = vec![thing(GROUND, 0, [0; 3])];
        let mut sprites = Vec::new();
        for (id, object) in (FIRST_OBJECT..).zip(&case.objects) {
            let place = object.place.map(steps);
            let whole = object.shown.map(|shown| (None, shown));
            let pieces = object.pieces.iter().map(|piece| (Some(piece), piece.shown));
            let shown: Vec<_> = whole.into_iter().chain(pieces).collect();
            if !pictures || shown.is_empty() {
                let place = match object.lies {
                    Some((on, side)) if pictures => {
                        place_on_sprite(SolidArt::ISOMETRIC, place, on.map(steps), side)?
                    }
                    _ => place,
                };
                things.push(thing(id, u32::try_from(models.len()).ok()?, place));
                models.push(self.insert_model(&object.blocks)?);
                continue;
            }
            for (part, (piece, shown)) in (0..).zip(shown) {
                let (texture, frame, foot) = self.paint(&object.blocks, shown.foot, piece)?;
                let mut place: [i32; 3] =
                    std::array::from_fn(|axis| place[axis] + steps(shown.foot[axis]));
                if let Some((on, side)) = shown.on {
                    place = place_on_sprite(SolidArt::ISOMETRIC, place, on.map(steps), side)?;
                }
                let mut sprite = SolidSprite {
                    semantic_id: SemanticId(id),
                    part,
                    texture,
                    frame,
                    foot,
                    place,
                    stands: shown.stands,
                    rank: shown.rank,
                    marks: SolidMarks::default(),
                };
                if let Some(stands) = object.end {
                    let left = u32::try_from(foot[0]).ok()?;
                    let mut end = sprite;
                    (end.part, end.stands, end.foot[0]) = (1, stands, 0);
                    (end.frame.x, end.frame.width) = (left, frame.width - left);
                    sprite.frame.width = left;
                    sprites.push(end);
                }
                sprites.push(sprite);
            }
        }
        for (id, place) in (FIRST_PERSON..).zip(&case.people) {
            things.push(thing(id, 1, place.map(steps)));
        }
        Some(SolidScene {
            camera: isometric_camera([0, 3_000, 0]),
            reading: SolidReading::default(),
            models,
            things,
            art: SolidArt::ISOMETRIC,
            sprites,
            look: SolidLook::default(),
        })
    }
}

fn thing(semantic_id: u32, model: u32, place: [i32; 3]) -> SolidThing {
    SolidThing {
        semantic_id: SemanticId(semantic_id),
        part: 0,
        model,
        body: None,
        pose: 0,
        level: 0,
        place,
        turn: 0,
        dyes: [None; 4],
        marks: SolidMarks::default(),
    }
}

fn bundle(solid: SolidScene, [width, height]: [u32; 2]) -> Option<SceneBundle> {
    let viewport = Viewport {
        width,
        height,
        scale_milli: 1_000,
    };
    let clear = [0.08, 0.09, 0.12, 1.0];
    SceneBundle::from_quads(1, 0, viewport, clear, [], SceneLimits::default())
        .and_then(|scene| scene.with_solid(Some(solid)))
        .ok()
}

fn render(scene: &SceneBundle, resources: Arc<FakeResourceProvider>) -> Option<FrameOutput> {
    let viewport = scene.viewport();
    let target = offscreen_target(viewport.width, viewport.height);
    ReferenceRenderer::new(target)
        .ok()?
        .render(RenderRequest { scene, resources })
        .ok()
}

/// Draws a scene of [`SolidCases`] as seen from a turn.
#[must_use]
pub fn draw_case(
    cases: &SolidCases,
    solid: &SolidScene,
    turn: u16,
    size: [u32; 2],
) -> Option<FrameOutput> {
    let mut solid = solid.clone();
    solid.camera = SolidCamera {
        turn,
        ..solid.camera
    };
    render(&bundle(solid, size)?, cases.provider())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [u32; 2] = [208, 176];

    /// Both ways to show one case.
    struct Both {
        cases: SolidCases,
        models: SolidScene,
        pictures: SolidScene,
        /// The things that are pictures in one of them.
        shown: Vec<u32>,
        people: Vec<u32>,
    }

    impl Both {
        fn new(case: &SolidCase) -> Self {
            let mut cases = SolidCases::new();
            let models = cases.scene(case, false).unwrap();
            let pictures = cases.scene(case, true).unwrap();
            let mut shown: Vec<_> = (pictures.sprites.iter())
                .map(|sprite| sprite.semantic_id.0)
                .collect();
            shown.dedup();
            let people = (FIRST_PERSON..).take(case.people.len()).collect();
            Self {
                cases,
                models,
                pictures,
                shown,
                people,
            }
        }

        /// One thing or person by itself.
        fn alone(&self, scene: &SolidScene, id: u32, turn: u16) -> FrameOutput {
            let mut scene = scene.clone();
            scene.things.retain(|thing| thing.semantic_id.0 == id);
            scene.sprites.retain(|sprite| sprite.semantic_id.0 == id);
            draw_case(&self.cases, &scene, turn, SIZE).unwrap()
        }

        /// Checks from one side that each person is in front of and behind the
        /// pictures as of the models. Where a model is partly before and partly
        /// behind somebody, no picture can be right, and nothing is asked.
        fn check(&self, name: &str, turn: u16) {
            let depths = |scene, ids: &[u32]| -> Vec<_> {
                let alone = |id: &u32| self.alone(scene, *id, turn).solid.unwrap().depth;
                ids.iter().map(alone).collect()
            };
            let people = depths(&self.pictures, &self.people);
            let models = depths(&self.models, &self.shown);
            let pictures = depths(&self.pictures, &self.shown);
            for (at, person) in people.iter().enumerate() {
                // How many pixels each of the two gets of those that both cover.
                let count = |thing: &Vec<u32>| {
                    let both = person.iter().zip(thing).filter(|(p, t)| **p > 0 && **t > 0);
                    both.fold([0, 0], |[first, second], (person, thing)| {
                        let in_front = person > thing;
                        [first + u32::from(in_front), second + u32::from(!in_front)]
                    })
                };
                for ((id, model), picture) in self.shown.iter().zip(&models).zip(&pictures) {
                    let ([front, behind], [shows, hidden]) = (count(model), count(picture));
                    let wrong = if front > 9 * behind {
                        hidden
                    } else if behind > 9 * front {
                        shows
                    } else {
                        0
                    };
                    // A few pixels where a picture is wider than its model.
                    assert!(
                        wrong <= 4,
                        "{name}: person {at}, thing {id}, turn {turn}: {wrong} pixels"
                    );
                }
            }
        }
    }

    /// All cases that pictures show rightly from every side.
    fn right() -> impl Iterator<Item = SolidCase> {
        (SolidCase::all().into_iter()).filter(|case| !matches!(case.name, "chest" | "bed"))
    }

    #[test]
    fn pictures_look_as_painted_in_the_view_of_the_art() {
        // Those whose foot is on a whole texel.
        let whole = [
            "chest",
            "long table with loot",
            "two carpets",
            "tree",
            "2 x 2 tiles",
        ];
        for case in (SolidCase::all().iter()).filter(|case| whole.contains(&case.name)) {
            let both = Both::new(case);
            for id in &both.shown[..1] {
                let turn = SolidArt::ISOMETRIC.turn;
                let model = both.alone(&both.models, *id, turn);
                let picture = both.alone(&both.pictures, *id, turn);
                let off = (model.rgba8.chunks(4).zip(picture.rgba8.chunks(4)))
                    .filter(|(one, other)| one != other)
                    .count();
                assert_eq!(off, 0, "{}, thing {id}", case.name);
                assert_eq!(model.coverage, picture.coverage);
            }
        }
    }

    /// The pixels that show another thing in the view of the art if a case is made
    /// of pictures.
    fn other_pixels(case: &SolidCase) -> usize {
        let both = Both::new(case);
        let ids = |scene| {
            let turn = SolidArt::ISOMETRIC.turn;
            let frame = draw_case(&both.cases, scene, turn, SIZE);
            frame.unwrap().semantic_ids
        };
        let (models, pictures) = (ids(&both.models), ids(&both.pictures));
        let pairs = models.iter().zip(&pictures);
        pairs.filter(|(model, picture)| model != picture).count()
    }

    #[test]
    fn a_bed_in_one_picture_is_right_in_the_view_of_the_art() {
        assert_eq!(other_pixels(&SolidCase::bed()), 0);
    }

    #[test]
    fn models_lie_on_a_table_that_is_a_picture() {
        let with_models = |reach| {
            let mut case = SolidCase::loot();
            for flask in &mut case.objects[1..] {
                let (mut on, side) = flask.shown.take().unwrap().on.unwrap();
                on[if side == SOUTH { 2 } else { 0 }] += reach;
                flask.lies = Some((on, side));
            }
            other_pixels(&case)
        };
        // Each reaches 7 hundredths back from its place, and that part would sink in.
        assert_eq!(with_models(7), 0);
        assert!(with_models(0) > 20);
    }

    #[test]
    fn people_stand_before_and_behind_pictures_as_models() {
        for case in right() {
            let both = Both::new(&case);
            for turn in (0..8).map(|step| step * 8_192) {
                both.check(case.name, turn);
            }
        }
    }

    #[test]
    fn a_curtain_hangs_from_its_lower_edge() {
        let with_foot = |height| {
            Both::new(&SolidCase {
                name: "curtain",
                objects: vec![Object::new(
                    vec![([-50, 0, -2], [50, 80, 2], LINEN)],
                    [0, 90, 0],
                    Some(south([0, height, 2], 0)),
                )],
                people: vec![[0, 0, 40], [0, 0, -40]],
            })
        };
        // How many pixels it takes from somebody in front of it.
        let hidden = |both: &Both| {
            let turn = SolidArt::ISOMETRIC.turn;
            let [person, curtain] = [FIRST_PERSON, FIRST_OBJECT]
                .map(|id| both.alone(&both.pictures, id, turn).solid.unwrap().depth);
            let pairs = person.iter().zip(&curtain);
            pairs.filter(|(p, c)| **p > 0 && c >= p).count()
        };
        let right = with_foot(0);
        assert_eq!(hidden(&right), 0);
        for turn in (0..8).map(|step| step * 8_192) {
            right.check("curtain", turn);
        }
        // From its upper edge it would lie on the ground there.
        assert!(hidden(&with_foot(80)) > 100);
    }

    #[test]
    fn nobody_jumps_while_the_camera_turns() {
        for case in right().filter(|case| case.name.starts_with(['b', 'l', '2'])) {
            let both = Both::new(&case);
            for degree in 0..360_u32 {
                let turn = u16::try_from(degree * 65_536 / 360).unwrap();
                both.check(case.name, turn);
            }
        }
    }

    #[test]
    fn who_stands_in_a_chest_is_in_front_of_it() {
        let both = Both::new(&SolidCase::chest());
        for turn in (0..64).map(|step| step * 1_024) {
            let person = both.alone(&both.pictures, FIRST_PERSON, turn);
            let all = draw_case(&both.cases, &both.pictures, turn, SIZE).unwrap();
            let of = |frame: &FrameOutput, id| -> Vec<bool> {
                frame.semantic_ids.iter().map(|own| *own == id).collect()
            };
            assert_eq!(of(&all, FIRST_PERSON), of(&person, FIRST_PERSON), "{turn}");
            // Neither the ground nor the rug hides anything of the chest that steps back.
            let chest = both.alone(&both.pictures, FIRST_OBJECT, turn);
            for (at, there) in of(&chest, FIRST_OBJECT).into_iter().enumerate() {
                let shown = all.semantic_ids[at];
                assert!(
                    !there || [FIRST_OBJECT, FIRST_PERSON].contains(&shown),
                    "{turn}"
                );
            }
        }
    }
}
