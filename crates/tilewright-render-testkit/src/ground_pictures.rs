// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world whose ground shows parts of pictures larger than a tile.

use crate::world::{ORB, PAVING, PILLAR, STONE, TURF, compiled, world_texture};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Camera, CliffArt, ContactShadow, CornerRule, GroundPicture, HeightField, Light,
    Lighting, Projection, RetainedWorld, SlopeLight, Stretch, Water, WorldObject, WorldView,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// The number of a picture in [`pictures_world_view`].
const GRASS: u16 = 0;
const DRY: u16 = 1;
const FLOOR: u16 = 2;

/// A hill and a block of grass beside dry ground, which is the same picture in
/// another colour and turned left to right, a pond, and a paved bridge.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn pictures_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&pictures_world_view(width, height))
}

/// [`pictures_world_scene`] at dusk, with a warm lamp and a blue one.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn lit_pictures_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = pictures_world_view(width, height);
    view.lighting = Some(Lighting {
        ambient: [0.5, 0.5, 0.6],
        ..Lighting::default()
    });
    let light = |id, position, color| (id, Light::new(position, 4.0, color));
    view.lights = BTreeMap::from([
        light(1, [3.5, 6.0], [1.3, 0.9, 0.5]),
        light(2, [7.5, 2.5], [0.2, 0.5, 1.2]),
    ]);
    compiled(&view)
}

#[allow(clippy::too_many_lines)] // A scene.
pub(crate) fn pictures_world_view(width: u32, height: u32) -> WorldView {
    let hill = |[x, y]: [i64; 2]| {
        let block = (3..5).contains(&x) && y < 2;
        let rise = 24 - 8 * (x - 6).abs().max((y - 3).abs()).min(3);
        rise + if block { 32 } else { 0 }
    };
    let tiles = || (0..10_i64).flat_map(|y| (0..10).map(move |x| [x, y]));
    let heights = tiles().map(|tile| i32::try_from(hill(tile)).ok()).collect();
    let bridge = HeightField {
        origin: [1, 3],
        width: 2,
        height: 7,
        heights: [0, 10, 20, 30, 20, 10, 0]
            .iter()
            .flat_map(|height| [Some(*height); 2])
            .collect(),
    };
    let cliff = CliffArt {
        texture: world_texture(STONE),
        rect: None,
    };
    let mut objects: Vec<_> = (1..)
        .zip(tiles())
        .map(|(id, tile)| {
            let [x, y] = tile;
            let kind = if x > y + 1 { GRASS } else { DRY };
            let mut ground = WorldObject::pictured(SemanticId(id), tile, 1, kind);
            ground.cliff = Some(cliff);
            if x >= 4 && y >= 6 {
                ground.water = Some(Water::default());
            }
            ground
        })
        .collect();
    for (id, tile) in (201..).zip((3..10).flat_map(|y| [[1, y], [2, y]])) {
        objects.push(WorldObject {
            surface: 1,
            cliff: Some(cliff),
            ..WorldObject::pictured(SemanticId(id), tile, 1, FLOOR)
        });
    }
    for (id, tile, surface, texture) in [
        (300, [1, 6], 1, PILLAR),
        (301, [6, 3], 0, PILLAR),
        (302, [4, 4], 0, ORB),
    ] {
        let contact = ContactShadow {
            radius: 0.4,
            strength: 0.75,
        };
        let (id, texture) = (SemanticId(id), world_texture(texture));
        objects.push(WorldObject {
            surface,
            contact: Some(contact),
            ..WorldObject::new(id, tile, 3, Anchor::Standing, texture)
        });
    }
    let turf = GroundPicture::new(world_texture(TURF), [96, 48]);
    let dry = GroundPicture {
        tint: [1.5, 1.0, 0.75],
        mirrored: true,
        ..turf
    };
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [4.5, 4.5],
        zoom: 1.0,
        width,
        height,
        sampling: Sampling::Nearest,
    };
    WorldView {
        revision: 1,
        clock_millis: 2_000,
        clear_color: [0.05, 0.05, 0.08, 1.0],
        ground_layer_ranks: 2,
        heights: HeightField {
            origin: [0, 0],
            width: 10,
            height: 10,
            heights,
        },
        stretch: Stretch {
            rule: CornerRule::Mean,
            cliff_threshold: Some(12),
            linked_corners: true,
            ..Stretch::default()
        },
        slope_light: SlopeLight {
            strength: 0.75,
            ..SlopeLight::default()
        },
        surfaces: BTreeMap::from([((0, 1), Arc::new(bridge))]),
        ground_pictures: BTreeMap::from([
            (GRASS, turf),
            (DRY, dry),
            (FLOOR, GroundPicture::new(world_texture(PAVING), [48, 24])),
        ]),
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}
