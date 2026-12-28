// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A small solid world of the test models: ground with stairs, two boxes that
//! reach into one another, an arm with its sleeve, and crossed blades.

use crate::{
    FakeResourceProvider, ReferenceRenderer, digest_of,
    models::{Shapes, arm_model, blades_model, box_model, sleeve_model, stairs_model, surface},
    offscreen_target,
    solid_cases::{SolidCase, SolidCases, draw_case},
    texture_envelope,
};
use std::sync::Arc;
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::{Finish, Model, ModelError, ModelKind};
use tilewright_scene::{
    Digest256, Error as SceneError, ResourceId, SceneBundle, SceneLimits, SemanticId, SolidArt,
    SolidCamera, SolidLook, SolidMarks, SolidModel, SolidReading, SolidScene, SolidThing,
    TextureIdentity, Viewport,
};

/// The scale at which a tile is 48 pixels wide in an isometric view.
pub const ISOMETRIC_SCALE: u32 = SolidArt::ISOMETRIC.scale;

/// The turn of an isometric view: to the north-west.
pub const ISOMETRIC_TURN: u16 = SolidArt::ISOMETRIC.turn;

/// Which way the camera of an isometric world looks, at a place in the world.
#[must_use]
pub const fn isometric_camera(middle: [i32; 3]) -> SolidCamera {
    SolidCamera {
        middle,
        turn: ISOMETRIC_TURN,
        tilt: 3_000,
        scale: ISOMETRIC_SCALE,
    }
}

/// Gives sides that face different ways different shades, as solid scenes have
/// no light yet.
pub(crate) fn with_shaded_sides(model: &Model) -> Result<Model, ModelError> {
    let mut parts = model.parts();
    for point in &mut parts.points {
        point.shade = match point.facing {
            [_, up, _] if up > 0 => 255,
            [_, _, south] if south > 0 => 190,
            [east, _, _] if east > 0 => 120,
            [_, 0, _] => 80,
            _ => 40,
        };
    }
    Model::make(&parts)
}

/// Eight by eight tiles of ground, one picture for four of them.
fn ground_model() -> Result<Model, ModelError> {
    let mut shapes = Shapes::new(1);
    shapes.level();
    for at in 0..16_i16 {
        let (west, north) = ((at % 4 - 2) * 4_096, (at / 4 - 2) * 4_096);
        let [east, south] = [west, north].map(|from| from + 4_096);
        shapes.side(
            0,
            [0, 127, 0],
            255,
            [
                [west, 0, south],
                [east, 0, south],
                [east, 0, north],
                [west, 0, north],
            ],
        );
    }
    let mut ground = surface(Finish::Plain, [255; 3]);
    ground.picture = Some("ground".to_owned());
    let mut parts = shapes.into_parts(ModelKind::Still, vec![ground]);
    parts.grid = 11;
    Model::make(&parts)
}

const SIDE: u8 = 64;

/// Stones with dark joints, tiles of grass and sand, and a blade with holes.
fn pictures() -> [Vec<[u8; 4]>; 3] {
    let all = || (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y)));
    let grain = |x: u8, y: u8| (x.wrapping_mul(37) ^ y.wrapping_mul(91)) % 24;
    let stone = |(x, y): (u8, u8)| {
        let shifted = x + y / 16 % 2 * 16;
        let light = if y % 16 == 0 || shifted % 32 == 0 {
            70
        } else {
            150 + grain(x, y)
        };
        [light, light, light + 8, 255]
    };
    let ground = |(x, y): (u8, u8)| {
        if (x / 32 + y / 32) % 2 == 0 {
            [90, 130 + grain(x, y), 70, 255]
        } else {
            [170 + grain(x, y), 150, 100, 255]
        }
    };
    let blade = |(x, y): (u8, u8)| {
        // Five pointed blades side by side.
        let from_middle = (x % 13).abs_diff(6);
        let there = u16::from(from_middle) * 10 < u16::from(y) + 6;
        [60, 110 + y, 50, if there { 255 } else { 0 }]
    };
    [
        all().map(stone).collect(),
        all().map(ground).collect(),
        all().map(blade).collect(),
    ]
}

/// The models of [`solid_world_scene`] and their pictures, by their names.
struct Parts {
    /// The ground, stairs, a box, the arm, its sleeve, and blades.
    models: [Model; 6],
    pictures: [Vec<u8>; 3],
}

const FIRST_MODEL: u64 = 700;
const FIRST_PICTURE: u64 = 750;

impl Parts {
    fn new() -> Result<Self, ModelError> {
        let side = u32::from(SIDE);
        Ok(Self {
            models: [
                ground_model()?,
                with_shaded_sides(&stairs_model()?)?,
                with_shaded_sides(&box_model()?)?,
                with_shaded_sides(&arm_model()?)?,
                with_shaded_sides(&sleeve_model()?)?,
                blades_model()?,
            ],
            pictures: pictures().map(|texels| texture_envelope(side, side, &texels).0),
        })
    }

    fn named(&self) -> Vec<SolidModel> {
        let name =
            |id: u64, bytes: &[u8]| -> TextureIdentity { (ResourceId(id), 1, digest_of(bytes)) };
        let picture = |at: u8| {
            Some(name(
                FIRST_PICTURE + u64::from(at),
                &self.pictures[usize::from(at)],
            ))
        };
        let textures = [
            vec![picture(1)],
            vec![picture(0), None],
            vec![None],
            vec![None],
            vec![None, None],
            vec![picture(2)],
        ];
        (FIRST_MODEL..)
            .zip(&self.models)
            .zip(textures)
            .map(|((id, model), textures)| SolidModel {
                model: name(id, model.bytes()),
                textures,
            })
            .collect()
    }
}

/// The models and pictures of [`solid_world_scene`].
///
/// # Errors
/// None, unless the model format changed.
///
/// # Panics
/// If another test poisoned the provider's lock.
pub fn solid_world_provider() -> Result<Arc<FakeResourceProvider>, ModelError> {
    let provider = FakeResourceProvider::default();
    insert_solid_world(&provider)?;
    Ok(Arc::new(provider))
}

/// Puts the models and pictures into another provider. It panics as above.
pub(crate) fn insert_solid_world(provider: &FakeResourceProvider) -> Result<(), ModelError> {
    let parts = Parts::new()?;
    let models = (FIRST_MODEL..).zip(parts.models.iter().map(|model| model.bytes().to_vec()));
    for (id, bytes) in models.chain((FIRST_PICTURE..).zip(parts.pictures.clone())) {
        provider
            .insert(ResourceId(id), 1, bytes)
            .expect("nobody else holds this provider");
    }
    Ok(())
}

/// A small solid world of the test models, for [`solid_world_provider`].
///
/// # Errors
/// None, unless the model format or the scene contract changed.
pub fn solid_world() -> Result<SolidScene, ModelError> {
    let thing = |semantic_id: u32, model: u32, [x, y, z]: [i32; 3], turn: u16| SolidThing {
        semantic_id: SemanticId(semantic_id),
        part: 0,
        model,
        body: None,
        pose: 0,
        level: 0,
        // Eighths of a tile side.
        place: [x * 512, y * 512, z * 512],
        turn,
        dyes: [None; 4],
        marks: SolidMarks::default(),
    };
    let arm = SolidThing {
        pose: 3,
        ..thing(4, 3, [-4, 0, 14], 4_000)
    };
    let sleeve = SolidThing {
        part: 1,
        model: 4,
        body: Some(3),
        dyes: [None, Some([170, 40, 50]), None, None],
        ..arm
    };
    Ok(SolidScene {
        art: SolidArt::ISOMETRIC,
        sprites: Vec::new(),
        camera: isometric_camera([0; 3]),
        reading: SolidReading::default(),
        models: Parts::new()?.named(),
        things: vec![
            thing(1, 0, [0; 3], 0),
            thing(2, 1, [-12, 0, -10], 0),
            thing(3, 2, [11, 0, -8], 0),
            // Turned by an eighth, a little higher and through the first box.
            thing(5, 2, [13, 1, -6], 8_192),
            arm,
            sleeve,
            thing(6, 5, [10, 0, 10], 0),
            thing(7, 2, [-14, 0, 8], 5_000),
        ],
        look: SolidLook::default(),
    })
}

/// A scene of [`solid_world`], seen from any turn.
///
/// # Errors
/// Returns a scene validation error for an invalid viewport.
///
/// # Panics
/// If the model format changed.
pub fn solid_world_scene(turn: u16, width: u32, height: u32) -> Result<SceneBundle, SceneError> {
    let mut solid = solid_world().expect("the test models are valid");
    solid.camera.turn = turn;
    let viewport = Viewport {
        width,
        height,
        scale_milli: 1_000,
    };
    SceneBundle::from_quads(
        1,
        0,
        viewport,
        [0.08, 0.09, 0.12, 1.0],
        [],
        SceneLimits::default(),
    )?
    .with_solid(Some(solid))
}

/// Everything that comes out of [`solid_world`] from two sides, read crisp, calm
/// and halfway between with some softness, and of all [`SolidCase`]s with their
/// pictures, as bytes. `None` if one cannot be drawn.
fn solid_probe() -> Option<Vec<u8>> {
    let (width, height) = (240, 160);
    let resources = solid_world_provider().ok()?;
    let mut bytes = Vec::new();
    let mut put = |frame: FrameOutput| {
        let solid = frame.solid?;
        bytes.extend(frame.rgba8);
        bytes.extend(frame.coverage);
        bytes.extend(frame.semantic_ids.iter().flat_map(|id| id.to_le_bytes()));
        bytes.extend(solid.depth.iter().flat_map(|depth| depth.to_le_bytes()));
        bytes.extend(
            solid
                .facing
                .iter()
                .flatten()
                .map(|part| part.cast_unsigned()),
        );
        Some(())
    };
    let between = SolidReading {
        calm: 128,
        softness: 100,
    };
    let mut cases = SolidCases::new();
    for case in SolidCase::all() {
        let mut scene = cases.scene(&case, true)?;
        scene.reading = between;
        put(draw_case(&cases, &scene, 5_000, [208, 176])?)?;
    }
    for turn in [ISOMETRIC_TURN, 5_000] {
        for reading in [
            SolidReading::default(),
            between,
            SolidReading {
                calm: 256,
                softness: 0,
            },
        ] {
            let scene = solid_world_scene(turn, width, height).ok()?;
            let mut solid = scene.solid()?.clone();
            solid.reading = reading;
            let scene = scene.with_solid(Some(solid)).ok()?;
            let mut renderer = ReferenceRenderer::new(offscreen_target(width, height)).ok()?;
            let request = RenderRequest {
                scene: &scene,
                resources: resources.clone(),
            };
            put(renderer.render(request).ok()?)?;
        }
    }
    Some(bytes)
}

/// The SHA-256 of a solid world's pictures, all 0 if they could not be drawn. It
/// is the same on every machine.
#[must_use]
pub fn solid_probe_digest() -> Digest256 {
    solid_probe().map_or(Digest256([0; 32]), |bytes| digest_of(&bytes))
}
