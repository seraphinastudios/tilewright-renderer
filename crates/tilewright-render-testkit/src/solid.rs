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
    BoneMatrix, Model, ModelKind, SolidPicture, SolidPoint, SolidTriangle, SolidView, Spot,
    level_triangles, picture_place, surface_rgb, surface_tint,
};
use tilewright_scene::{
    MAXIMUM_SOLID_TRIANGLES, SceneLimits, SolidModel, SolidScene, SolidThing, TextureIdentity,
};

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

/// The matrices of the body that holds a thing.
fn pose(thing: &SolidThing, models: &[Loaded]) -> Result<Vec<BoneMatrix>, RenderError> {
    let model = &models[thing.model as usize].model;
    let body = match (model.kind(), thing.body) {
        (ModelKind::Still, None) if thing.pose == 0 => return Ok(Vec::new()),
        (ModelKind::Still, None) => return Err(unfit("a still thing has no poses")),
        (ModelKind::Body, None) => model,
        (ModelKind::Piece, Some(body)) => {
            let body = &models[body as usize].model;
            model
                .fits(body)
                .map_err(|error| unfit(&error.to_string()))?;
            body
        }
        (ModelKind::Piece, None) => return Err(unfit("a piece needs a body")),
        _ => return Err(unfit("only a piece hangs on a body")),
    };
    body.matrices(usize::from(thing.pose))
        .ok_or_else(|| unfit("the body has no such pose"))
}

pub fn draw(
    scene: &SolidScene,
    images: &mut Images<'_>,
    output: &mut FrameOutput,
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
        .map(|thing| {
            level_triangles(&models[thing.model as usize].model, thing.level).count() as u64
        })
        .sum();
    if triangles > MAXIMUM_SOLID_TRIANGLES {
        return Err(RenderError::LimitExceeded);
    }
    let pixels = output.semantic_ids.len();
    let mut frame = Frame {
        view: SolidView::new(&scene.camera, output.width, output.height),
        scene,
        planes: SolidPlanes {
            depth: vec![0; pixels],
            facing: vec![[0; 3]; pixels],
        },
        output,
        left: SceneLimits::default().maximum_raster_samples,
    };
    for thing in &scene.things {
        let matrices = pose(thing, &models)?;
        frame.draw(thing, &models[thing.model as usize], &matrices)?;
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
        loaded: &Loaded,
        matrices: &[BoneMatrix],
    ) -> Result<(), RenderError> {
        let model = &loaded.model;
        let points: Vec<Option<SolidPoint>> = (0..model.point_count())
            .map(|number| self.view.point(thing, model, matrices, number))
            .collect();
        let tints: Vec<_> = model
            .surfaces()
            .iter()
            .map(|surface| surface_tint(surface, &thing.dyes))
            .collect();
        for corners in level_triangles(model, thing.level) {
            let [Some(a), Some(b), Some(c)] = corners.map(|corner| points[corner]) else {
                continue;
            };
            let [Some(first), Some(second), Some(third)] =
                corners.map(|corner| model.point(corner))
            else {
                continue;
            };
            let number = usize::from(first.surface);
            let surface = &model.surfaces()[number];
            let Some(triangle) = SolidTriangle::new([a, b, c].map(|point| point.corner)) else {
                continue;
            };
            if !triangle.front() && !surface.both_sides {
                continue;
            }
            let (width, height) = (self.output.width, self.output.height);
            let bounds = triangle.bounds(width, height);
            let seen = u64::from(bounds.right.saturating_sub(bounds.left))
                * u64::from(bounds.bottom.saturating_sub(bounds.top));
            self.left = self
                .left
                .checked_sub(seen)
                .ok_or(RenderError::LimitExceeded)?;

            let picture = loaded.pictures[number].as_deref().map(|picture| {
                let sides = picture.sides();
                let places =
                    [first, second, third].map(|point| picture_place(point.texture, surface));
                let [across, along] = [0, 1]
                    .map(|axis| triangle.slope(places.map(|place| place[axis] * sides[axis])));
                let spot = Spot::new([across[0], along[0]], [across[1], along[1]]);
                (picture, places, spot)
            });
            let shades = [first, second, third].map(|point| f64::from(point.shade) / 255.0);
            let facings = [a, b, c].map(|point| point.facing);
            let side = if triangle.front() { 127.0 } else { -127.0 };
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
                    if alpha < 128.0 {
                        return;
                    }
                    art = [red, green, blue];
                }
                let [red, green, blue] = surface_rgb(art, blend(shades), tints[number]);
                output.rgba8[at * 4..at * 4 + 4].copy_from_slice(&[red, green, blue, 255]);
                output.semantic_ids[at] = thing.semantic_id.0;
                output.coverage[at] = 255;
                planes.depth[at] = pixel.depth;
                let facing: [f64; 3] =
                    std::array::from_fn(|axis| blend(facings.map(|facing| facing[axis])));
                planes.facing[at] = whole_facing(facing, side);
            });
        }
        Ok(())
    }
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
        ISOMETRIC_TURN, ReferenceRenderer, digest_of, offscreen_target, solid_world,
        solid_world_provider, solid_world_scene, synthetic_scene,
    };
    use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::MIDDLE_DEPTH;
    use tilewright_scene::{
        Grade, Layer, Quad, SceneBundle, SceneLimits, SemanticId, SolidScene, SolidThing,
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

    fn hex(bytes: &[u8]) -> String {
        let digest = digest_of(bytes).0;
        let first = digest.first_chunk().copied().unwrap_or_default();
        format!("{:016x}", u64::from_be_bytes(first))
    }

    #[test]
    fn a_solid_world_is_the_same_everywhere() {
        for (turn, expected) in [
            (ISOMETRIC_TURN, "c75e4859dd973e05"),
            (5_000, "7d540283c01738d7"),
        ] {
            let frame = render(&scene(turn), false).unwrap();
            let solid = frame.solid.as_ref().unwrap();
            let mut all = frame.rgba8.clone();
            all.extend(frame.semantic_ids.iter().flat_map(|id| id.to_le_bytes()));
            all.extend(solid.depth.iter().flat_map(|depth| depth.to_le_bytes()));
            all.extend(
                solid
                    .facing
                    .iter()
                    .flatten()
                    .map(|part| part.cast_unsigned()),
            );
            assert_eq!(hex(&all), expected, "{turn}");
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
