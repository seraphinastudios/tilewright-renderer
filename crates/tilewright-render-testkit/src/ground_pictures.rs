// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world whose ground shows parts of pictures larger than a tile.

use crate::world::{ORB, PAVING, PILLAR, STONE, TURF, compiled, world_texture};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Camera, CliffArt, ContactShadow, CornerRule, Cover, GroundPicture, HeightField,
    LandField, LandTile, Light, Lighting, Projection, RetainedWorld, SlopeLight, Stretch, TileRect,
    Water, WorldObject, WorldView,
};
use tilewright_scene::{
    COVER_AREAS, CoverAmount, CoverJoints, CoverKind, CoverLook, Sampling, SceneBundle,
    SceneLimits, SemanticId,
};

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
    compiled(&lit_pictures_view(width, height))
}

fn lit_pictures_view(width: u32, height: u32) -> WorldView {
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
    view
}

/// [`lit_pictures_world_scene`] with what lies on it, as the world compiler makes it:
/// on all ground but the water, under the bridge none, and `most` of it at most.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn covered_pictures_world_scene(
    width: u32,
    height: u32,
    most: u8,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&covered_pictures_view(width, height, most))
}

pub(crate) fn covered_pictures_view(width: u32, height: u32, most: u8) -> WorldView {
    let mut view = lit_pictures_view(width, height);
    // So bright that light and shade have to come before it is cut off at white.
    let dry = view.ground_pictures.get_mut(&DRY).expect("a picture");
    dry.tint = [2.0, 2.0, 1.5];
    for ground in &mut view.objects {
        if ground.picture.is_some() && ground.water.is_none() {
            ground.cover = Some(0);
        }
    }
    let area = TileRect {
        origin: [0, 0],
        width: 10,
        height: 10,
    };
    let tile = |x: u8, y: u8| {
        let under = (1..3).contains(&x) && y >= 3;
        // Corners give the same to all tiles around them.
        let place = |x: u8, y: u8| x.wrapping_mul(53) ^ y.wrapping_mul(29);
        let places = [
            place(x, y),
            place(x + 1, y),
            place(x + 1, y + 1),
            place(x, y + 1),
        ];
        Some(LandTile {
            open: if under { 0 } else { 255 },
            open_above: 255,
            place: places,
            place_above: places,
            ..LandTile::default()
        })
    };
    let tiles: Vec<_> = (0..10)
        .flat_map(|y| (0..10).map(move |x| tile(x, y)))
        .collect();
    let land = LandField::new(area, &tiles).expect("as many tiles as the area has");
    view.land = BTreeMap::from([(0, Arc::new(land))]);
    let amount = CoverAmount {
        least: most / 4,
        most,
    };
    view.cover = Some(Cover {
        amounts: [amount; COVER_AREAS],
        kinds: vec![CoverKind {
            holds: 255,
            joints: CoverJoints::None,
            patch_share: 100,
            joint_share: 0,
            grain_share: 78,
            soft: 24,
            trodden: 0,
        }],
        look: CoverLook::default(),
    });
    view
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
