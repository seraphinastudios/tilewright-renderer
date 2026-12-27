// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Draws the solid world of a scene, one triangle after another, by depth.

use crate::Images;
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::Arc,
};
use tilewright_render_api::{Error as RenderError, FrameOutput, SolidPlanes};
use tilewright_render_resources::{
    BoneMatrix, Model, ModelKind, SolidCorner, SolidPart, SolidPicture, SolidPoint, SolidTriangle,
    SolidView, Spot, level_triangles, picture_place, solid_parts, surface_rgb, surface_tint,
};
use tilewright_scene::{
    MAXIMUM_SOLID_TRIANGLES, SolidModel, SolidScene, SolidSprite, SolidThing, TextureIdentity,
};

/// How many points of a thing are kept while its triangles are drawn.
const RECENT: usize = 256;

/// The least alpha of a picture that shows. Calm reading rounds, and gives 127.5 on
/// the border of an opaque and a clear texel, 128 for texels of 128, and even mixes of
/// the two. This lies between them, so rounding never decides.
const HALF: f64 = 127.7;

/// A model of the scene with its pictures, one for each surface.
struct Loaded {
    model: Arc<Model>,
    pictures: Vec<Option<Arc<SolidPicture>>>,
}

/// A thing that is not what its model is for.
fn unfit(what: &str) -> RenderError {
    RenderError::Resource(format!("solid scene: {what}"))
}

type Pictures = HashMap<(TextureIdentity, bool, bool), Arc<SolidPicture>>;

fn load(
    named: &SolidModel,
    images: &mut Images<'_>,
    pictures: &mut Pictures,
) -> Result<Loaded, RenderError> {
    let model = images.model(named.model)?;
    if model.surfaces().len() != named.textures.len() {
        return Err(unfit("a model needs one texture for each surface"));
    }
    let mut own = Vec::new();
    for (surface, texture) in model.surfaces().iter().zip(&named.textures) {
        let picture = match (&surface.picture, texture) {
            (None, None) => None,
            (Some(_), Some(texture)) => {
                let key = (*texture, surface.cut_out, surface.repeat > 1);
                let picture = match pictures.entry(key) {
                    Entry::Occupied(entry) => entry.into_mut(),
                    Entry::Vacant(entry) => {
                        let image = images.get(*texture)?;
                        let picture = SolidPicture::new(image.as_ref(), key.1, key.2);
                        entry.insert(Arc::new(picture))
                    }
                };
                Some(picture.clone())
            }
            _ => {
                return Err(unfit(
                    "a surface has a picture and no texture, or no picture and one",
                ));
            }
        };
        own.push(picture);
    }
    Ok(Loaded {
        model,
        pictures: own,
    })
}

/// A body and one of its poses. `None` for a still thing.
type Pose = Option<(u32, u16)>;

/// The body that holds a thing, and its pose.
fn pose(thing: &SolidThing, models: &[Loaded]) -> Result<Pose, RenderError> {
    let model = &models[thing.model as usize].model;
    let body = match (model.kind(), thing.body) {
        (ModelKind::Still, None) if thing.pose == 0 => return Ok(None),
        (ModelKind::Still, None) => return Err(unfit("a still thing has no poses")),
        (ModelKind::Body, None) => thing.model,
        (ModelKind::Piece, Some(body)) => {
            model
                .fits(&models[body as usize].model)
                .map_err(|error| unfit(&error.to_string()))?;
            body
        }
        (ModelKind::Piece, None) => return Err(unfit("a piece needs a body")),
        _ => return Err(unfit("only a piece hangs on a body")),
    };
    if usize::from(thing.pose) >= models[body as usize].model.pose_count() {
        return Err(unfit("the body has no such pose"));
    }
    Ok(Some((body, thing.pose)))
}

/// Its triangles may look at `most` pixels together.
pub fn draw(
    scene: &SolidScene,
    images: &mut Images<'_>,
    output: &mut FrameOutput,
    most: u64,
) -> Result<(), RenderError> {
    let mut pictures = Pictures::new();
    let models = scene
        .models
        .iter()
        .map(|named| load(named, images, &mut pictures))
        .collect::<Result<Vec<_>, _>>()?;
    let triangles: u64 = scene
        .things
        .iter()
        .map(|thing| level_triangles(&models[thing.model as usize].model, thing.level).len() as u64)
        .sum();
    // Of each sprite there are three boards at most.
    if triangles + 6 * scene.sprites.len() as u64 > MAXIMUM_SOLID_TRIANGLES {
        return Err(RenderError::LimitExceeded);
    }
    let mut frames = HashMap::new();
    let pixels = output.semantic_ids.len();
    let mut frame = Frame {
        view: SolidView::new(&scene.camera, output.width, output.height),
        scene,
        planes: SolidPlanes {
            depth: vec![0; pixels],
            facing: vec![[0; 3]; pixels],
        },
        output,
        left: most,
    };
    let poses = scene.things.iter().map(|thing| pose(thing, &models));
    let poses = poses.collect::<Result<Vec<_>, _>>()?;
    let mut matrices: HashMap<Pose, Vec<BoneMatrix>> = HashMap::new();
    for part in solid_parts(scene, |at| &models[at].model) {
        let pose = poses[part.thing];
        let matrices = matrices.entry(pose).or_insert_with(|| {
            let matrices =
                pose.and_then(|(body, pose)| models[body as usize].model.matrices(pose.into()));
            matrices.unwrap_or_default()
        });
        let thing = &scene.things[part.thing];
        frame.draw(thing, &part, &models[thing.model as usize], matrices)?;
    }
    for sprite in &scene.sprites {
        let key = (sprite.texture, sprite.frame);
        let picture = match frames.entry(key) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                let image = images.get(sprite.texture)?;
                let picture = SolidPicture::of_frame(image.as_ref(), sprite.frame);
                entry.insert(picture.map_err(|error| unfit(&error.to_string()))?)
            }
        };
        frame.draw_sprite(sprite, picture)?;
    }
    let Frame { planes, .. } = frame;
    output.solid = Some(planes);
    Ok(())
}

struct Frame<'a> {
    view: SolidView,
    scene: &'a SolidScene,
    planes: SolidPlanes,
    output: &'a mut FrameOutput,
    /// How many more pixels its triangles may look at.
    left: u64,
}

impl Frame<'_> {
    fn draw(
        &mut self,
        thing: &SolidThing,
        part: &SolidPart,
        loaded: &Loaded,
        matrices: &[BoneMatrix],
    ) -> Result<(), RenderError> {
        let Ok(steps) = self.view.steps(thing.place, thing.turn) else {
            return Ok(());
        };
        let model = &loaded.model;
        let surface = &model.surfaces()[part.surface];
        let picture = loaded.pictures[part.surface].as_deref();
        let tint = surface_tint(surface, &thing.dyes);
        // Not all points of the model: other surfaces and levels have some, and a file
        // may hold many that no triangle uses. Neighbours share points, and those of a
        // body that moves take the most work, so the last ones are kept.
        let mut recent: [Option<(usize, Option<SolidPoint>)>; RECENT] = [None; RECENT];
        for corners in part.triangles(model) {
            let place = |corner: usize| {
                let slot = &mut recent[corner % RECENT];
                match slot {
                    Some((number, point)) if *number == corner => *point,
                    _ => {
                        let point = steps.point(model, matrices, corner);
                        *slot = Some((corner, point));
                        point
                    }
                }
            };
            let [Some(a), Some(b), Some(c)] = corners.map(place) else {
                continue;
            };
            let [Some(first), Some(second), Some(third)] =
                corners.map(|corner| model.point(corner))
            else {
                continue;
            };
            let places = [first, second, third].map(|point| picture_place(point.texture, surface));
            self.triangle(&Paint {
                corners: [a, b, c].map(|point| point.corner),
                picture: picture.map(|picture| (picture, places)),
                shades: [first, second, third].map(|point| f64::from(point.shade) / 255.0),
                facings: [a, b, c].map(|point| point.facing),
                tint,
                both_sides: surface.both_sides,
                turns: !surface.keeps_facing,
                semantic_id: thing.semantic_id.0,
            })?;
        }
        Ok(())
    }

    fn draw_sprite(
        &mut self,
        sprite: &SolidSprite,
        picture: &SolidPicture,
    ) -> Result<(), RenderError> {
        for board in self.view.boards(sprite, self.scene.art) {
            for corners in [[0, 1, 2], [0, 2, 3]] {
                self.triangle(&Paint {
                    corners: corners.map(|corner| board.corners[corner]),
                    picture: Some((picture, corners.map(|corner| board.texture[corner]))),
                    shades: [1.0; 3],
                    facings: [board.facing; 3],
                    tint: [1.0; 3],
                    both_sides: board.both_sides,
                    turns: false,
                    semantic_id: sprite.semantic_id.0,
                })?;
            }
        }
        Ok(())
    }

    fn triangle(&mut self, paint: &Paint<'_>) -> Result<(), RenderError> {
        let Some(triangle) = SolidTriangle::new(paint.corners) else {
            return Ok(());
        };
        if !triangle.front() && !paint.both_sides {
            return Ok(());
        }
        let (width, height) = (self.output.width, self.output.height);
        let bounds = triangle.bounds(width, height);
        let seen = u64::from(bounds.right.saturating_sub(bounds.left))
            * u64::from(bounds.bottom.saturating_sub(bounds.top));
        self.left = self
            .left
            .checked_sub(seen)
            .ok_or(RenderError::LimitExceeded)?;

        let picture = paint.picture.map(|(picture, places)| {
            let sides = picture.sides();
            let [across, along] =
                [0, 1].map(|axis| triangle.slope(places.map(|place| place[axis] * sides[axis])));
            let spot = Spot::new([across[0], along[0]], [across[1], along[1]]);
            (picture, places, spot)
        });
        let behind = paint.turns && !triangle.front();
        let side = if behind { -127.0 } else { 127.0 };
        let (planes, output) = (&mut self.planes, &mut *self.output);
        let reading = self.scene.reading;
        triangle.for_each_pixel(width, height, |pixel| {
            let at = pixel.y as usize * width as usize + pixel.x as usize;
            if pixel.depth < planes.depth[at] {
                return;
            }
            let blend = |values: [f64; 3]| -> f64 {
                values
                    .into_iter()
                    .zip(pixel.weights)
                    .map(|(value, share)| value * share)
                    .sum()
            };
            let mut art = [255.0; 3];
            if let Some((picture, places, spot)) = &picture {
                let place = [0, 1].map(|axis| blend(places.map(|place| place[axis])));
                let [red, green, blue, alpha] = picture.read(place, spot, reading);
                if alpha < HALF {
                    return;
                }
                art = [red, green, blue];
            }
            let [red, green, blue] = surface_rgb(art, blend(paint.shades), paint.tint);
            output.rgba8[at * 4..at * 4 + 4].copy_from_slice(&[red, green, blue, 255]);
            output.semantic_ids[at] = paint.semantic_id;
            output.coverage[at] = 255;
            planes.depth[at] = pixel.depth;
            let facing: [f64; 3] =
                std::array::from_fn(|axis| blend(paint.facings.map(|facing| facing[axis])));
            planes.facing[at] = whole_facing(facing, side);
        });
        Ok(())
    }
}

/// A triangle and how it looks.
struct Paint<'a> {
    corners: [SolidCorner; 3],
    /// With the places of the corners in it.
    picture: Option<(&'a SolidPicture, [[f64; 2]; 3])>,
    shades: [f64; 3],
    facings: [[f64; 3]; 3],
    tint: [f64; 3],
    both_sides: bool,
    /// Whether it faces the other way when it is seen from behind.
    turns: bool,
    semantic_id: u32,
}

/// A direction as three bytes, `side` long.
#[allow(clippy::cast_possible_truncation)]
fn whole_facing(facing: [f64; 3], side: f64) -> [i8; 3] {
    let length = facing.iter().map(|part| part * part).sum::<f64>().sqrt();
    if length > 0.0 {
        facing.map(|part| (part / length * side).round() as i8)
    } else {
        [0; 3]
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        FakeResourceProvider, ISOMETRIC_SCALE, ISOMETRIC_TURN, Images, ReferenceRenderer,
        digest_of, isometric_camera,
        models::{Shapes, stairs_model, surface},
        offscreen_target, solid_probe_digest, solid_world, solid_world_provider, solid_world_scene,
        synthetic_scene, texture_envelope,
    };
    use std::sync::Arc;
    use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::{
        Finish, MIDDLE_DEPTH, Model, ModelKind, ModelLevel, ModelParts, level_triangles,
        solid_parts,
    };
    use tilewright_scene::{
        Grade, Layer, MAXIMUM_RANK, MAXIMUM_SCALE, Quad, ResourceId, SceneBundle, SceneLimits,
        SemanticId, SolidArt, SolidCamera, SolidModel, SolidReading, SolidScene, SolidSprite,
        SolidThing, Stands, TextureIdentity, TextureRect,
    };

    const WIDTH: u32 = 240;
    const HEIGHT: u32 = 160;

    fn render(scene: &SceneBundle, smooth: bool) -> Result<FrameOutput, Error> {
        let mut renderer = ReferenceRenderer::new(offscreen_target(WIDTH, HEIGHT))?;
        renderer.set_smooth_edges(smooth);
        renderer.render(RenderRequest {
            scene,
            resources: solid_world_provider().unwrap(),
        })
    }

    fn scene(turn: u16) -> SceneBundle {
        solid_world_scene(turn, WIDTH, HEIGHT).unwrap()
    }

    fn changed(change: impl FnOnce(&mut SolidScene)) -> SceneBundle {
        let mut solid = solid_world().unwrap();
        change(&mut solid);
        scene(0).with_solid(Some(solid)).unwrap()
    }

    /// The digest of the pictures of a solid world. The browser test
    /// (`packages/tilewright-render/test/smoke.test.mjs`) expects the same.
    const PROBE: &str = "8a816002a70e62d77c4fb870b64e97c341a7840bf2a672c12e77534287c2c20a";

    #[test]
    fn a_solid_world_is_the_same_everywhere() {
        let digest = solid_probe_digest()
            .0
            .iter()
            .fold(String::new(), |mut text, byte| {
                use std::fmt::Write as _;
                let _ = write!(text, "{byte:02x}");
                text
            });
        assert_eq!(digest, PROBE);
    }

    #[test]
    fn every_plane_says_the_same() {
        for turn in [ISOMETRIC_TURN, 5_000] {
            let frame = render(&scene(turn), false).unwrap();
            let solid = frame.solid.as_ref().unwrap();
            for (at, id) in frame.semantic_ids.iter().enumerate() {
                let there = *id != 0;
                assert_eq!(there, solid.depth[at] != 0);
                assert_eq!(there, solid.facing[at] != [0; 3]);
                assert_eq!(there, frame.coverage[at] == 255);
                assert_eq!(frame.depth[at], i16::MIN);
            }
            // The ground faces up, and in the middle it is as near as the camera's
            // middle but for half a pixel.
            let middle = (HEIGHT / 2 * WIDTH + WIDTH / 2) as usize;
            assert_eq!(frame.semantic_ids[middle], 1);
            assert_eq!(solid.facing[middle], [0, 127, 0]);
            let off = i64::from(solid.depth[middle]) - MIDDLE_DEPTH;
            assert!(off.abs() < 600, "{off}");
        }
    }

    #[test]
    fn depth_decides_and_not_the_order() {
        // The identities the other way round, so everything is drawn in reverse.
        let back = |id: u32| 100 - id;
        for turn in (0..8).map(|step| step * 8_192 + 100) {
            let whole = scene(turn);
            let mut solid = whole.solid().unwrap().clone();
            for thing in &mut solid.things {
                thing.semantic_id = SemanticId(back(thing.semantic_id.0));
                thing.part = 1 - thing.part.min(1);
            }
            let first = render(&whole, false).unwrap();
            let second = render(&whole.with_solid(Some(solid)).unwrap(), false).unwrap();
            assert_eq!(first.solid.unwrap().depth, second.solid.unwrap().depth);
            let differ = first
                .semantic_ids
                .iter()
                .zip(&second.semantic_ids)
                .filter(|(one, other)| **one != 0 && **one != back(**other))
                .count();
            // Only where two are at just the same depth.
            assert!(differ <= 12, "{turn}: {differ}");
        }
    }

    #[test]
    fn a_later_thing_shows_at_the_same_depth() {
        let twin = |solid: &mut SolidScene| {
            solid.things.push(SolidThing {
                semantic_id: SemanticId(9),
                ..solid.things[0]
            });
        };
        let ids = render(&changed(twin), false).unwrap().semantic_ids;
        assert!(ids.contains(&9) && !ids.contains(&1));
    }

    /// A solid world of a test's own models.
    struct World {
        provider: Arc<FakeResourceProvider>,
        solid: SolidScene,
        names: u64,
    }

    impl World {
        fn new(camera: SolidCamera) -> Self {
            Self {
                provider: Arc::default(),
                solid: SolidScene {
                    camera,
                    reading: SolidReading::default(),
                    models: Vec::new(),
                    things: Vec::new(),
                    art: SolidArt::ISOMETRIC,
                    sprites: Vec::new(),
                },
                names: 0,
            }
        }

        fn name(&mut self, bytes: Vec<u8>) -> TextureIdentity {
            self.names += 1;
            let name = (ResourceId(self.names), 1, digest_of(&bytes));
            self.provider.insert(name.0, 1, bytes).unwrap();
            name
        }

        /// A square picture.
        fn picture(&mut self, side: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> TextureIdentity {
            let texels: Vec<_> = (0..side * side)
                .map(|at| texel(at % side, at / side))
                .collect();
            self.name(texture_envelope(side, side, &texels).0)
        }

        /// A model with one surface, and a thing for each of the places.
        fn add(
            &mut self,
            parts: &ModelParts,
            picture: Option<TextureIdentity>,
            places: &[[i32; 3]],
        ) {
            let model = self.name(Model::make(parts).unwrap().bytes().to_vec());
            for place in places {
                self.solid.things.push(SolidThing {
                    semantic_id: SemanticId(u32::try_from(self.solid.things.len()).unwrap() + 1),
                    part: 0,
                    model: u32::try_from(self.solid.models.len()).unwrap(),
                    body: None,
                    pose: 0,
                    level: 0,
                    place: *place,
                    turn: 0,
                    dyes: [None; 4],
                });
            }
            self.solid.models.push(SolidModel {
                model,
                textures: vec![picture],
            });
        }

        /// A sprite in the middle of the world, whose foot is in the middle of its frame.
        fn stand(&mut self, texture: TextureIdentity, frame: TextureRect, stands: Stands) {
            self.solid.sprites.push(SolidSprite {
                semantic_id: SemanticId(u32::try_from(self.solid.sprites.len()).unwrap() + 20_000),
                part: 0,
                texture,
                frame,
                foot: [frame.width, frame.height].map(|side| (side / 2).cast_signed()),
                place: [0; 3],
                stands,
                rank: 0,
            });
        }

        fn render(&self) -> Result<FrameOutput, Error> {
            let scene = scene(0).with_solid(Some(self.solid.clone())).unwrap();
            ReferenceRenderer::new(offscreen_target(WIDTH, HEIGHT))?.render(RenderRequest {
                scene: &scene,
                resources: self.provider.clone(),
            })
        }
    }

    /// A tile of ground, or a wall of one tile that faces south.
    fn tile(wall: bool, picture: bool) -> ModelParts {
        let mut shapes = Shapes::new(1);
        shapes.level();
        let place = |x: i16, along: i16| if wall { [x, along, 0] } else { [x, 0, -along] };
        let facing = if wall { [0, 0, 127] } else { [0, 127, 0] };
        let corners = [(0, 0), (4_096, 0), (4_096, 4_096), (0, 4_096)];
        shapes.side(0, facing, 255, corners.map(|(x, along)| place(x, along)));
        let mut surface = surface(Finish::Plain, [255; 3]);
        surface.picture = picture.then(|| "picture".to_owned());
        shapes.into_parts(ModelKind::Still, vec![surface])
    }

    #[test]
    fn at_equal_depth_the_list_of_models_does_not_matter() {
        // Tiles that lie in one plane, a quarter further each time. One file is
        // there with two pictures, and one model has two things.
        let mut world = World::new(isometric_camera([0; 3]));
        let pictures = [[250, 0, 0, 255], [0, 250, 0, 255]];
        let pictures =
            pictures.map(|color| world.picture(4, |x, _| if x < 9 { color } else { [0; 4] }));
        for (at, picture) in [(0, Some(1)), (1, None), (2, Some(0)), (3, Some(1))] {
            let mut parts = tile(false, picture.is_some());
            if at == 3 {
                parts.points[0].shade = 200;
            }
            let picture = picture.map(|at: usize| pictures[at]);
            let mut places = vec![[at * 1_024, 0, at * 512]];
            if at == 1 {
                places.push([-1_024, 0, 700]);
            }
            world.add(&parts, picture, &places);
        }
        world.solid.models[0].model = world.solid.models[2].model;
        let first = world.render().unwrap();
        let mut ids = first.semantic_ids.clone();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids, [0, 1, 2, 3, 4, 5]);

        // Turned round, and with others between them that no thing uses, or twice.
        let named = std::mem::take(&mut world.solid.models);
        let lists: [&[usize]; 4] = [
            &[3, 2, 1, 0],
            &[1, 1, 0, 3, 0, 2],
            &[2, 0, 3, 1],
            &[0, 1, 2, 3],
        ];
        let things = world.solid.things.clone();
        for list in lists {
            world.solid.models = list.iter().map(|at| named[*at].clone()).collect();
            let more = tile(true, false);
            world.add(&more, None, &[]);
            for (thing, before) in world.solid.things.iter_mut().zip(&things) {
                // The last one of two.
                let at = list.iter().rposition(|at| *at == before.model as usize);
                thing.model = u32::try_from(at.unwrap()).unwrap();
            }
            let again = world.render().unwrap();
            assert_eq!(again.semantic_ids, first.semantic_ids, "{list:?}");
            assert_eq!(again.rgba8, first.rgba8, "{list:?}");
            assert_eq!(again.solid, first.solid, "{list:?}");
        }
        // A model that is there twice counts as one: of its things the later shows.
        world.solid.models = [&named[..], &named[1..2]].concat();
        world.solid.things.clone_from(&things);
        for model in [1, 4] {
            world.solid.things[1].model = model;
            assert_eq!(world.render().unwrap().semantic_ids, first.semantic_ids);
        }
        // Of one model the later thing shows, whatever its place.
        let count =
            |frame: &FrameOutput, id| frame.semantic_ids.iter().filter(|own| **own == id).count();
        world.solid.things = vec![things[1], things[2]];
        let later = count(&world.render().unwrap(), 3);
        world.solid.things[0].semantic_id = SemanticId(3);
        world.solid.things[1].semantic_id = SemanticId(2);
        assert_eq!(count(&world.render().unwrap(), 3), later);
        world.solid.things[1].semantic_id = SemanticId(4);
        assert!(count(&world.render().unwrap(), 3) < later);
    }

    #[test]
    fn surfaces_of_one_model_come_together() {
        let mut solid = solid_world().unwrap();
        // One arm and one flight of stairs more, and one of each with fewer details, of
        // which the stairs come before the others.
        let more = [(20, 3, 0), (21, 3, 9), (22, 1, 0), (1, 1, 9)];
        for (id, model, level) in more {
            let like = solid.things.iter().find(|thing| thing.model == model);
            let more = SolidThing {
                semantic_id: SemanticId(id),
                part: 1,
                level,
                ..*like.unwrap()
            };
            solid.things.push(more);
        }
        let scene = scene(0).with_solid(Some(solid)).unwrap();
        let solid = scene.solid().unwrap();
        let provider = solid_world_provider().unwrap();
        let mut images = Images::new(provider.as_ref());
        let models: Vec<_> = (solid.models.iter())
            .map(|named| images.model(named.model).unwrap())
            .collect();
        let shown: Vec<_> = solid_parts(solid, |at| &models[at])
            .iter()
            .map(|part| {
                let thing = &solid.things[part.thing];
                (thing.model, part.level, part.surface, thing.semantic_id.0)
            })
            .collect();
        // The numbers of these models rise as their names do.
        let expected = [
            (0, 0, 0, 1),
            (1, 0, 0, 2),
            (1, 0, 0, 22),
            (1, 0, 1, 2),
            (1, 0, 1, 22),
            (1, 1, 0, 1),
            (2, 0, 0, 3),
            (2, 0, 0, 5),
            (2, 0, 0, 7),
            (3, 0, 0, 4),
            (3, 0, 0, 20),
            (3, 1, 0, 21),
            (4, 0, 0, 4),
            (4, 0, 1, 4),
            (5, 0, 0, 6),
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn leaves_keep_their_directions_from_behind() {
        for (keeps, south) in [(false, 127), (true, -127)] {
            let mut leaf = tile(true, false);
            leaf.surfaces[0].both_sides = true;
            leaf.surfaces[0].keeps_facing = keeps;
            // It points away from whoever sees its front, as in a crown.
            for point in &mut leaf.points {
                point.facing = [0, 0, -127];
            }
            let mut world = World::new(FROM_SOUTH);
            world.add(&leaf, None, &[[0; 3]]);
            for (turn, expected) in [(0, -127), (32_768, south)] {
                world.solid.camera.turn = turn;
                let solid = world.render().unwrap().solid.unwrap();
                let mut seen = solid.facing.iter().filter(|facing| **facing != [0; 3]);
                assert!(seen.clone().count() > 500);
                assert!(
                    seen.all(|facing| *facing == [0, 0, expected]),
                    "{keeps} {turn}"
                );
            }
        }
    }

    #[test]
    fn things_far_away_are_left_out() {
        let mut world = World::new(FROM_SOUTH);
        world.add(&tile(true, false), None, &[[0; 3]]);
        let alone = world.render().unwrap().semantic_ids;
        let places = [[i32::MAX, 0, 0], [0, i32::MIN, 0], [i32::MIN, 0, i32::MAX]];
        for (part, place) in (1..).zip(places) {
            let far = SolidThing {
                part,
                place,
                ..world.solid.things[0]
            };
            world.solid.things.push(far);
        }
        assert_eq!(world.render().unwrap().semantic_ids, alone);
    }

    /// Level and from the south, 32 pixels for a tile side.
    const FROM_SOUTH: SolidCamera = SolidCamera {
        middle: [0; 3],
        turn: 0,
        tilt: 0,
        scale: 32 << 22,
    };

    #[test]
    fn a_floor_shows_one_size_of_its_picture() {
        let checks = |x: u32, y: u32| {
            let light = if (x / 2 + y / 2).is_multiple_of(2) {
                255
            } else {
                0
            };
            [light, light, light, 255]
        };
        let places: Vec<_> = (-4..4)
            .flat_map(|x| (-4..4).map(move |z| [x * 4_096, 0, z * 4_096]))
            .collect();
        // Tiles near the middle of two sizes: isometric ones, and some with sides of
        // 32 pixels. The smaller size is grey all over, the larger one nowhere.
        for (scale, grey) in [(ISOMETRIC_SCALE, false), (32 << 22, true)] {
            for turn in [0, 1_000, 57_345] {
                let mut world = World::new(SolidCamera {
                    turn,
                    scale,
                    ..isometric_camera([0; 3])
                });
                let picture = world.picture(48, checks);
                world.add(&tile(false, true), Some(picture), &places);
                let frame = world.render().unwrap();
                let shown = frame.semantic_ids.iter().zip(frame.rgba8.chunks(4));
                let even = shown
                    .filter(|(id, _)| **id != 0)
                    .all(|(_, rgba)| [0, 255].contains(&rgba[0]) != grey);
                assert!(even, "{scale} {turn}");
            }
        }
    }

    #[test]
    fn a_column_of_a_wall_shows_one_stripe() {
        // Borders of texels run through the middles of pixels here.
        let mut world = World::new(SolidCamera {
            scale: 3 * ISOMETRIC_SCALE,
            ..isometric_camera([0; 3])
        });
        let picture = world.picture(96, |x, _| [u8::try_from(x * 2).unwrap(), 0, 0, 255]);
        let mut wall = tile(true, true);
        for point in &mut wall.points {
            point.texture = point.texture.map(|part| part.div_ceil(2));
        }
        world.add(&wall, Some(picture), &[[0; 3]]);
        let frame = world.render().unwrap();
        for x in 0..WIDTH as usize {
            let column = (0..HEIGHT as usize).map(|y| y * WIDTH as usize + x);
            let stripes: std::collections::HashSet<_> = column
                .filter(|at| frame.semantic_ids[*at] != 0)
                .map(|at| frame.rgba8[at * 4])
                .collect();
            assert!(stripes.len() <= 1, "{x}: {stripes:?}");
        }
    }

    #[test]
    fn corners_keep_their_shade_and_facing() {
        let render = |long: i8| {
            let mut wall = tile(true, false);
            for (point, (shade, facing)) in wall.points.iter_mut().zip([
                (255, [0, 0, 127]),
                (128, [long, 0, 0]),
                (0, [0, long, 0]),
                (0, [0, long, 0]),
            ]) {
                (point.shade, point.facing) = (shade, facing);
            }
            let mut world = World::new(FROM_SOUTH);
            world.add(&wall, None, &[[0; 3]]);
            world.render().unwrap()
        };
        let frame = render(127);
        let solid = frame.solid.as_ref().unwrap();
        // The first pixel of the tile beside each corner: south-west, south-east and
        // north-east. White at half light is 188.
        let (left, bottom) = (WIDTH / 2, HEIGHT / 2 - 1);
        let corners = [(0, 0, 255, 2), (31, 0, 188, 0), (31, 31, 0, 1)];
        for (right, up, light, axis) in corners {
            let at = ((bottom - up) * WIDTH + left + right) as usize;
            assert_eq!(frame.semantic_ids[at], 1);
            let shown = frame.rgba8[at * 4];
            assert!(shown.abs_diff(light) < 40, "{right} {up}: {shown}");
            assert!(solid.facing[at][axis] > 120, "{:?}", solid.facing[at]);
        }
        // Of a facing only the direction counts, not how long it is.
        assert_eq!(render(1), frame);
    }

    #[test]
    fn a_picture_can_be_cut_out_on_one_model_and_whole_on_another() {
        let mut world = World::new(FROM_SOUTH);
        let picture = world.picture(4, |x, _| [200, 0, 0, if x < 2 { 255 } else { 0 }]);
        let mut wall = tile(true, true);
        world.add(&wall, Some(picture), &[[0; 3]]);
        wall.surfaces[0].cut_out = true;
        world.add(&wall, Some(picture), &[[8_192, 0, 0]]);
        let ids = world.render().unwrap().semantic_ids;
        let count = |id| ids.iter().filter(|shown| **shown == id).count();
        assert_eq!([count(1), count(2)], [32 * 32, 16 * 32]);
    }

    #[test]
    fn a_kept_point_is_never_taken_for_another() {
        // A wall above a wall, whose points would lie in the same places.
        let mut walls = tile(true, false);
        let below = walls.points.clone();
        walls.points.resize(super::RECENT, below[0]);
        walls.points.extend(below.iter().map(|point| {
            let mut point = *point;
            point.place[1] += 4_096;
            point
        }));
        let second = u16::try_from(super::RECENT).unwrap();
        let above: Vec<_> = walls.corners.iter().map(|corner| corner + second).collect();
        walls.corners.extend(above);
        walls.levels[0].points = u32::try_from(walls.points.len()).unwrap();
        walls.levels[0].corners[0] *= 2;
        let mut world = World::new(FROM_SOUTH);
        world.add(&walls, None, &[[0; 3]]);
        let ids = world.render().unwrap().semantic_ids;
        assert_eq!(ids.iter().filter(|id| **id == 1).count(), 2 * 32 * 32);
    }

    #[test]
    fn a_world_has_limits() {
        // A few triangles more than a scene may have, all outside the picture.
        let mut many = tile(true, false);
        many.corners = [0, 1, 2].repeat(257);
        many.levels[0].corners = vec![3 * 257];
        let mut world = World::new(FROM_SOUTH);
        let places: Vec<_> = (0..16_384).map(|x| [1 << 20, 0, x]).collect();
        // One triangle is all that it has from far away.
        many.corners.extend([4, 5, 6]);
        many.points.extend_from_within(..3);
        many.levels.push(ModelLevel {
            points: 3,
            corners: vec![3],
        });
        world.add(&many, None, &places);
        assert_eq!(world.render(), Err(Error::LimitExceeded));
        for thing in &mut world.solid.things {
            thing.level = 1;
        }
        assert!(world.render().is_ok());

        // Two triangles that look at 32 x 32 pixels each.
        let mut world = World::new(FROM_SOUTH);
        let wall = tile(true, false);
        world.add(&wall, None, &[[0; 3]]);
        let frame = world.render().unwrap();
        let bytes = Model::make(&wall).unwrap().bytes().len() as u64;
        assert_eq!(frame.metrics.uploaded_bytes, bytes);
        let draw = |most| {
            let mut images = Images::new(world.provider.as_ref());
            super::draw(&world.solid, &mut images, &mut frame.clone(), most)
        };
        assert_eq!(draw(2 * 32 * 32), Ok(()));
        assert_eq!(draw(2 * 32 * 32 - 1), Err(Error::LimitExceeded));
    }

    const ALONG_SOUTH: Stands = Stands::Along {
        side: 32_768,
        back: 0,
    };

    #[test]
    fn a_sprite_counts_as_six_triangles() {
        let mut many = tile(true, false);
        many.corners = [0, 1, 2].repeat(256);
        many.levels[0].corners = vec![3 * 256];
        let mut world = World::new(FROM_SOUTH);
        // Room for 256 more triangles.
        world.add(&many, None, &vec![[0; 3]; 16_383]);
        // Where there are not too many, this stops it before it draws.
        world.solid.things[0].pose = 1;
        let picture = world.picture(1, |_, _| [255; 4]);
        let mut with = |count| {
            world.solid.sprites.clear();
            for _ in 0..count {
                world.stand(picture, TextureRect::whole(1, 1), Stands::Flat);
            }
            world.render()
        };
        assert!(matches!(with(42), Err(Error::Resource(_))));
        assert_eq!(with(43), Err(Error::LimitExceeded));
    }

    #[test]
    fn frames_of_a_sheet_look_as_painted_wherever_their_foot_is() {
        let texel = |x: u32, y: u32| [x, y, 9, 25].map(|part| u8::try_from(part * 10).unwrap());
        let mut world = World::new(isometric_camera([0; 3]));
        let sheet = world.picture(8, texel);
        let stands = [
            Stands::Free { back: 0 },
            Stands::Free { back: 900 },
            ALONG_SOUTH,
            Stands::OnWall { side: 16_384 },
            Stands::Flat,
        ];
        // The foot within the frames, below them and above them.
        for (stands, foot_y) in (stands.iter()).flat_map(|own| [2, 9, -3].map(|y| (*own, y))) {
            world.solid.sprites.clear();
            // The left half of the sheet and, two pixels further, the right one.
            for (x, foot_x) in [(0, 5), (4, -1)] {
                let frame = TextureRect {
                    x,
                    y: 2,
                    width: 4,
                    height: 5,
                };
                world.stand(sheet, frame, stands);
                world.solid.sprites.last_mut().unwrap().foot = [foot_x, foot_y];
            }
            let frame = world.render().unwrap();
            let shown = frame.semantic_ids.iter().filter(|id| **id != 0).count();
            assert_eq!(shown, 2 * 4 * 5, "{stands:?} {foot_y}");
            for (id, first, left) in [(20_000, 0, -5), (20_001, 4, 1)] {
                for (x, y) in (0..5_u32).flat_map(|y| (0..4_u32).map(move |x| (x, y))) {
                    let column = (WIDTH / 2 + x).strict_add_signed(left);
                    let row = (HEIGHT / 2 + y).strict_add_signed(-foot_y);
                    let at = (row * WIDTH + column) as usize;
                    assert_eq!(frame.semantic_ids[at], id, "{stands:?} {foot_y}");
                    let [red, green, blue, _] = texel(first + x, 2 + y);
                    assert_eq!(frame.rgba8[at * 4..at * 4 + 3], [red, green, blue]);
                }
            }
        }
    }

    #[test]
    fn half_covered_texels_show_however_they_are_read() {
        let mut world = World::new(isometric_camera([0; 3]));
        let mut count = |alpha, turn, calm| {
            let picture = world.picture(48, |_, _| [200, 0, 0, alpha]);
            world.solid.sprites.clear();
            world.stand(picture, TextureRect::whole(48, 48), ALONG_SOUTH);
            world.solid.camera.turn = turn;
            world.solid.reading.calm = calm;
            let ids = world.render().unwrap().semantic_ids;
            ids.iter().filter(|id| **id != 0).count()
        };
        for turn in [ISOMETRIC_TURN, 1_000, 5_000] {
            for calm in [0, 1, 128, 256] {
                let whole = count(255, turn, calm);
                assert!(whole > 1_000);
                assert_eq!(count(128, turn, calm), whole, "{turn} {calm}");
                assert_eq!(count(127, turn, calm), 0, "{turn} {calm}");
            }
        }
    }

    #[test]
    fn surfaces_that_are_cut_out_show_half_covered_texels_too() {
        let mut world = World::new(isometric_camera([0; 3]));
        world.solid.reading.calm = 1;
        let mut wall = tile(true, true);
        wall.surfaces[0].cut_out = true;
        let mut count = |alpha| {
            let picture = world.picture(48, |_, _| [200, 0, 0, alpha]);
            world.solid.models.clear();
            world.solid.things.clear();
            world.add(&wall, Some(picture), &[[0; 3]]);
            let ids = world.render().unwrap().semantic_ids;
            ids.iter().filter(|id| **id != 0).count()
        };
        let whole = count(255);
        assert!(whole > 500);
        assert_eq!([count(128), count(127)], [whole, 0]);
    }

    #[test]
    fn outlines_have_no_specks() {
        let mut world = World::new(isometric_camera([0; 3]));
        world.solid.reading.calm = 256;
        // With bars of one texel, the next smaller size is 128 all over.
        for (bar, softness) in [(5, 0), (1, 128)] {
            let texel = |x: u32, _| [200, 0, 0, if x / bar % 2 == 1 { 255 } else { 0 }];
            let picture = world.picture(48, texel);
            world.solid.reading.softness = softness;
            // Quarters of a pixel to the right, so that borders lie on middles of pixels.
            for step in 0..8 {
                world.solid.sprites.clear();
                let frame = TextureRect::whole(48, 48);
                world.stand(picture, frame, Stands::Free { back: 0 });
                world.solid.sprites[0].place = [step * 64 / 3, 0, -step * 64 / 3];
                let ids = world.render().unwrap().semantic_ids;
                for column in 0..WIDTH as usize {
                    let shown = ids.iter().skip(column).step_by(WIDTH as usize);
                    let shown = shown.filter(|id| **id != 0).count();
                    assert!([0, 48].contains(&shown), "{bar} {step}: {shown}");
                }
            }
        }
    }

    #[test]
    fn neighbouring_ranks_are_told_apart() {
        // A tile side is 4 pixels wide and 2 high, the least for which that holds, or
        // as large as a scene may ask for.
        for scale in [4 << 22, 48 << 22, MAXIMUM_SCALE] {
            let mut world = World::new(SolidCamera {
                scale,
                ..isometric_camera([0; 3])
            });
            let picture = world.picture(200, |_, _| [255; 4]);
            world.stand(picture, TextureRect::whole(140, 150), Stands::Flat);
            world.stand(picture, TextureRect::whole(200, 200), Stands::Flat);
            // The lower one comes later.
            world.solid.sprites[0].rank = 1;
            world.solid.sprites[0].foot = [70, 77];
            world.solid.sprites[0].place = [137, 0, 59];
            for turn in (0..32).map(|step| step * 2_048 + 11) {
                world.solid.camera.turn = turn;
                let upper = |world: &World| {
                    let ids = world.render().unwrap().semantic_ids;
                    ids.iter().filter(|id| **id == 20_000).count()
                };
                let both = upper(&world);
                assert!(both > 0);
                let lower = world.solid.sprites.pop().unwrap();
                assert_eq!(both, upper(&world), "{scale} {turn}");
                world.solid.sprites.push(lower);
            }
        }
    }

    #[test]
    fn ranks_hold_in_a_slanted_plane_seen_nearly_edge_on() {
        // A tile of the plane is 2.1 pixels wide where it is narrowest.
        let mut world = World::new(SolidCamera {
            middle: [0; 3],
            turn: 34_878,
            tilt: 1_328,
            scale: MAXIMUM_SCALE,
        });
        let picture = world.picture(400, |_, _| [255; 4]);
        let along = Stands::Along {
            side: 18_451,
            back: 0,
        };
        for (rank, [width, height], foot) in [(1, [128, 48], [1, 25]), (0, [222, 369], [21, 358])] {
            world.stand(picture, TextureRect::whole(width, height), along);
            let sprite = world.solid.sprites.last_mut().unwrap();
            (sprite.rank, sprite.foot, sprite.place) = (rank, foot, [111, -287, -255]);
        }
        let upper = |world: &World| {
            let ids = world.render().unwrap().semantic_ids;
            ids.iter().filter(|id| **id == 20_000).count()
        };
        let both = upper(&world);
        world.solid.sprites.pop();
        assert_eq!(both, upper(&world));
        assert!(both > 400);
    }

    #[test]
    fn a_rank_covers_what_is_a_little_in_front() {
        // How many rows of a wall show that stands so many hundredths of a tile side
        // before the foot of a sprite. The wall is 87 pixels high at a tilt of 30 degrees.
        let shown = |stands, rank, front: i32, tilt| {
            let mut world = World::new(SolidCamera {
                scale: 100 << 22,
                tilt,
                ..FROM_SOUTH
            });
            let picture = world.picture(400, |_, _| [255; 4]);
            world.add(
                &tile(true, false),
                None,
                &[[-2_048, 0, front * 4_096 / 100]],
            );
            world.stand(picture, TextureRect::whole(400, 400), stands);
            world.solid.sprites[0].rank = rank;
            let ids = world.render().unwrap().semantic_ids;
            let middle = ids.iter().skip(WIDTH as usize / 2).step_by(WIDTH as usize);
            middle.filter(|id| **id == 1).count()
        };
        // As far as the documentation says: 1/256 of a tile side for each rank and one
        // more, times the cosine of the tilt.
        for (rank, last) in [(0, 0), (9, 3), (MAXIMUM_RANK, 21)] {
            assert_eq!(shown(ALONG_SOUTH, rank, last, 3_000), 0, "{rank}");
            assert!(shown(ALONG_SOUTH, rank, last + 1, 3_000) > 70, "{rank}");
        }
        // What lies covers feet, however far behind them it goes on: at rank 63 a quarter
        // of a tile side high, times the sine of the tilt. Of that the cosine shows.
        for (tilt, pixels) in [(1_500, 6), (3_000, 11), (4_500, 12), (6_000, 11)] {
            for front in [5, 20, 60] {
                let [low, high] =
                    [0, MAXIMUM_RANK].map(|rank| shown(Stands::Flat, rank, front, tilt));
                let feet = low - high;
                assert!(
                    (pixels - 1..=pixels).contains(&feet),
                    "{tilt} {front}: {feet}"
                );
            }
        }
    }

    #[test]
    fn a_sprite_faces_whoever_sees_it() {
        let mut world = World::new(FROM_SOUTH);
        let picture = world.picture(16, |_, _| [255; 4]);
        world.stand(picture, TextureRect::whole(16, 16), ALONG_SOUTH);
        for (turn, south) in [(0, 127), (32_768, -127)] {
            world.solid.camera.turn = turn;
            let solid = world.render().unwrap().solid.unwrap();
            let mut seen = solid.facing.iter().filter(|facing| **facing != [0; 3]);
            assert!(seen.clone().count() > 50);
            assert!(seen.all(|facing| *facing == [0, 0, south]), "{turn}");
        }
    }

    type Change<'a> = &'a dyn Fn(&mut SolidScene);

    #[test]
    fn unfit_things_are_refused() {
        let refused = |change: Change<'_>| {
            let error = render(&changed(change), false).unwrap_err();
            match error {
                Error::Resource(text) => text,
                other => panic!("{other:?}"),
            }
        };
        // 0: ground, 4: arm, 5: its sleeve.
        let cases: [(Change<'_>, &str); 9] = [
            (&|solid| solid.things[0].pose = 1, "no poses"),
            (&|solid| solid.things[0].body = Some(3), "only a piece"),
            (&|solid| solid.things[4].body = Some(3), "only a piece"),
            (&|solid| solid.things[4].pose = 13, "no such pose"),
            (&|solid| solid.things[5].body = None, "needs a body"),
            (&|solid| solid.things[5].body = Some(2), "wrong-skeleton"),
            (&|solid| solid.models[2].textures.clear(), "one texture"),
            (&|solid| solid.models[0].textures[0] = None, "no texture"),
            (&|solid| solid.models[2].model.1 = 2, "NotFound"),
        ];
        for (change, expected) in cases {
            let text = refused(change);
            assert!(text.contains(expected), "{text}");
        }
        assert!(render(&changed(|solid| solid.things[4].pose = 12), false).is_ok());
    }

    #[test]
    fn a_frame_outside_its_texture_is_refused() {
        let case = crate::SolidCase::all().swap_remove(0);
        let mut cases = crate::SolidCases::new();
        let mut scene = cases.scene(&case, true).unwrap();
        let size = [64, 64];
        assert!(crate::draw_case(&cases, &scene, 0, size).is_some());
        scene.sprites[0].frame.x = 1;
        assert!(crate::draw_case(&cases, &scene, 0, size).is_none());
    }

    #[test]
    fn a_solid_world_is_finished_under_the_interface() {
        let grade = Grade {
            tint: [1.0, 0.5, 0.0],
            contrast: 1.0,
            saturation: 1.0,
        };
        let bare = render(&scene(0), false).unwrap();
        // More samples a pixel change nothing.
        assert_eq!(render(&scene(0), true).unwrap(), bare);
        let graded = render(&scene(0).with_grade(Some(grade)).unwrap(), false).unwrap();
        for (before, after) in bare.rgba8.chunks(4).zip(graded.rgba8.chunks(4)) {
            assert_eq!((after[0], after[2]), (before[0], 0));
        }
        assert_eq!(graded.solid, bare.solid);
    }

    #[test]
    fn the_interface_lies_over_the_finished_world() {
        let graded = scene(0)
            .with_grade(Some(Grade {
                tint: [1.0, 0.5, 0.0],
                contrast: 1.0,
                saturation: 1.0,
            }))
            .unwrap();
        let picture = graded.solid().unwrap().textures().next().unwrap();
        // It covers a quarter of the picture.
        let sign = Quad {
            layer: Layer::Interface,
            semantic_id: SemanticId(900),
            depth: 7,
            resource_id: picture.0,
            resource_revision: picture.1,
            resource_digest: picture.2,
            ..synthetic_scene(WIDTH, HEIGHT).unwrap().quads()[0]
        };
        let with = |scene: SceneBundle| {
            let scene = scene.with_overlay([sign], SceneLimits::default()).unwrap();
            render(&scene, false).unwrap()
        };
        let (plain, both) = (with(scene(0)), with(graded.clone()));
        let world = render(&graded, false).unwrap();
        assert_ne!(plain.rgba8, both.rgba8);
        assert_eq!(both.solid, world.solid);
        let colour = |frame: &FrameOutput, at: usize| frame.rgba8[at * 4..at * 4 + 4].to_vec();
        for (at, id) in both.semantic_ids.iter().enumerate() {
            let (x, y) = (at % WIDTH as usize, at / WIDTH as usize);
            let under = (1..=120).contains(&x) && (1..=80).contains(&y);
            let (from, depth) = if under {
                (&plain, 7)
            } else {
                (&world, i16::MIN)
            };
            assert_eq!(*id == 900, under, "{x} {y}");
            assert_eq!(both.depth[at], depth, "{x} {y}");
            assert_eq!(colour(&both, at), colour(from, at), "{x} {y}");
        }
    }

    #[test]
    fn levels_follow_each_other_and_the_simplest_is_the_last() {
        let stairs = stairs_model().unwrap();
        let of = |level| level_triangles(&stairs, level).collect::<Vec<_>>();
        let corners: Vec<_> = stairs.corners().map(usize::from).collect();
        assert_eq!(stairs.levels().len(), 2);
        assert_eq!([of(0), of(1)].concat().concat(), corners);
        assert!(of(1).len() < of(0).len());
        assert_eq!(of(2), of(1));
        assert_eq!(of(255), of(1));
    }

    #[test]
    fn quads_of_a_painted_world_are_refused() {
        let painted = synthetic_scene(WIDTH, HEIGHT).unwrap();
        assert!(
            painted
                .quads()
                .iter()
                .any(|quad| quad.layer != Layer::Interface)
        );
        let mixed = painted.with_solid(Some(solid_world().unwrap()));
        assert_eq!(mixed, Err(tilewright_scene::Error::InvalidValue));
        let world: Vec<Quad> = synthetic_scene(WIDTH, HEIGHT).unwrap().quads().to_vec();
        let over = scene(0).with_overlay(world, SceneLimits::default());
        assert_eq!(over, Err(tilewright_scene::Error::InvalidValue));
    }
}
