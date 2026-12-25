// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Procedural textures and world views for the conformance corpus. Every
//! texture is generated from constants; no game art is involved.

use crate::{FakeResourceProvider, texture_envelope};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_resources::Error as ResourceError;
use tilewright_render_world::{
    AmbientField, Anchor, Animation, AnimationFrame, BlockShape, Camera, Cap, CliffArt,
    ContactShadow, Cutaway, EaveShape, Flicker, FogField, FogStyle, Frame, GlowEffect, HeightField,
    Level, Light, Lighting, Material, MoundShape, ObjectFace, Opening, Pane, Projection, RockKind,
    RockShape, RockTile, RoundFog, Shadow, Shape, ShapeArt, ShapePlace, Side, Sky, SkyLight,
    SlopeLight, Stretch, TextureRef, Visibility, Wall, WallField, WallShape, WallSide, Water,
    WorldObject, WorldView, compile, shape_faces,
};
use tilewright_scene::{
    Bloom, Digest256, Grade, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId,
    TextureRect,
};

pub(crate) const GRASS: u64 = 101;
pub(crate) const SAND: u64 = 102;
pub(crate) const PILLAR: u64 = 103;
pub(crate) const ORB: u64 = 104;
pub(crate) const MEADOW: u64 = 105;
pub(crate) const STONE: u64 = 106;
const GROUND_GRID: u64 = 201;

fn atx1(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(12 + pixels.len() * 4);
    bytes.extend_from_slice(b"ATX1");
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    for pixel in pixels {
        bytes.extend_from_slice(pixel);
    }
    bytes
}

/// A 48 × 23 isometric diamond: rows widen by 4 px to 48 at row 11.
fn diamond(primary: [u8; 4], secondary: [u8; 4]) -> Vec<u8> {
    let mut pixels = vec![[0_u8; 4]; 48 * 23];
    for row in 0..23_usize {
        let half = 2 + 2 * row.min(22 - row);
        for column in (24 - half)..(24 + half) {
            let checker = (column / 6 + row / 3) % 2 == 0;
            pixels[row * 48 + column] = if checker { primary } else { secondary };
        }
    }
    atx1(48, 23, &pixels)
}

fn pillar() -> Vec<u8> {
    let mut pixels = vec![[0_u8; 4]; 16 * 40];
    for row in 2..40_usize {
        for column in 3..13_usize {
            let shade = u8::try_from(80 + row * 4).unwrap_or(u8::MAX);
            pixels[row * 16 + column] = [shade, shade / 2, 200, 255];
        }
    }
    atx1(16, 40, &pixels)
}

fn orb() -> Vec<u8> {
    let mut pixels = vec![[0_u8; 4]; 10 * 10];
    for row in 0..10_i32 {
        for column in 0..10_i32 {
            let dx = 2 * column - 9;
            let dy = 2 * row - 9;
            if dx * dx + dy * dy <= 64 {
                pixels[usize::try_from(row * 10 + column).unwrap_or(0)] = [250, 220, 90, 255];
            }
        }
    }
    atx1(10, 10, &pixels)
}

fn square(primary: [u8; 4], border: [u8; 4]) -> Vec<u8> {
    let mut pixels = vec![primary; 16 * 16];
    for index in 0..16 {
        pixels[index] = border;
        pixels[index * 16] = border;
    }
    atx1(16, 16, &pixels)
}

fn textures() -> [(u64, u32, u32, Vec<u8>); 6] {
    [
        (
            GRASS,
            48,
            23,
            diamond([70, 150, 60, 255], [60, 130, 55, 255]),
        ),
        (
            SAND,
            48,
            23,
            diamond([210, 190, 120, 255], [190, 170, 105, 255]),
        ),
        (PILLAR, 16, 40, pillar()),
        (ORB, 10, 10, orb()),
        (
            MEADOW,
            16,
            16,
            square([90, 160, 70, 255], [70, 130, 60, 255]),
        ),
        (
            STONE,
            16,
            16,
            square([130, 130, 140, 255], [100, 100, 110, 255]),
        ),
    ]
}

/// The texture identity of a corpus world texture.
#[must_use]
pub fn world_texture(id: u64) -> TextureRef {
    let (_, width, height, bytes) = textures()
        .into_iter()
        .find(|texture| texture.0 == id)
        .unwrap_or_else(|| (0, 1, 1, Vec::new()));
    TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest: Digest256(Sha256::digest(&bytes).into()),
        width,
        height,
    }
}

/// A provider holding every corpus world texture.
///
/// # Errors
/// Returns a provider availability error if its internal lock is poisoned.
pub fn world_provider() -> Result<Arc<FakeResourceProvider>, ResourceError> {
    let provider = Arc::new(FakeResourceProvider::default());
    for (id, _, _, bytes) in textures() {
        provider.insert(ResourceId(id), 1, bytes)?;
    }
    Ok(provider)
}

pub(crate) fn compiled(view: &WorldView) -> Result<SceneBundle, tilewright_scene::Error> {
    compile(view, SceneLimits::default()).map_err(|error| match error {
        tilewright_render_world::Error::Scene(error) => error,
        tilewright_render_world::Error::InvalidValue => tilewright_scene::Error::InvalidValue,
    })
}

/// An isometric 6 × 6 hill with stretched terrain, a tall pillar drawn twice,
/// a pulsing glow, tint and greyscale, and a rotated object.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn iso_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&iso_world_view(width, height))
}

/// [`iso_world_scene`] with contact shadows under its standing objects, on
/// slopes and level ground.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn contact_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = iso_world_view(width, height);
    for (object, radius) in view
        .objects
        .iter_mut()
        .filter(|object| object.anchor == Anchor::Standing)
        .zip([0.5, 0.25, 0.4, 0.35])
    {
        object.contact = Some(ContactShadow {
            radius,
            strength: 0.75,
        });
    }
    compiled(&view)
}

/// [`iso_world_scene`] with a pivot in every standing object, one of them
/// animated with frames of other sizes, and narrow ground art on slopes and
/// level ground. Contact shadows show where the objects still stand.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn pivot_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = iso_world_view(width, height);
    let part = |texture, [x, y, width, height]: [u32; 4], millis, pivot| AnimationFrame {
        pivot: Some(pivot),
        ..AnimationFrame::part(
            world_texture(texture),
            TextureRect {
                x,
                y,
                width,
                height,
            },
            millis,
        )
    };
    for object in &mut view.objects {
        let frames = match object.semantic_id.0 {
            37 => vec![part(PILLAR, [0, 0, 16, 40], 0, [4.0, 38.0])],
            38 => vec![part(ORB, [0, 0, 10, 10], 0, [5.0, 14.5])],
            // The same point of the pillar, whatever a frame shows of it.
            39 => vec![
                part(PILLAR, [0, 0, 16, 40], 100, [8.0, 40.0]),
                part(PILLAR, [3, 2, 10, 38], 100, [5.0, 38.0]),
                part(PILLAR, [3, 10, 7, 30], 100, [5.0, 30.0]),
            ],
            40 => vec![part(ORB, [0, 0, 10, 10], 0, [1.0, 10.0])],
            _ => continue,
        };
        object.animation.frames = frames;
        object.contact = Some(ContactShadow {
            radius: 0.3,
            strength: 0.75,
        });
    }
    let whole = [0, 0, 48, 23];
    for (id, tile, rank, texture, rect, pivot) in [
        (41, [6, 6], 1, GRASS, whole, [24.0, 23.0]),
        (42, [6, 6], 2, SAND, [0, 0, 14, 23], [24.0, 23.0]),
        (43, [1, 1], 2, SAND, [0, 0, 20, 23], [24.0, 23.0]),
        (44, [3, 4], 2, GRASS, [30, 0, 18, 23], [-6.0, 23.0]),
    ] {
        let mut ground = WorldObject::new(
            SemanticId(id),
            tile,
            rank,
            Anchor::Ground,
            world_texture(texture),
        );
        ground.animation.frames = vec![part(texture, rect, 0, pivot)];
        view.objects.push(ground);
    }
    compiled(&view)
}

/// [`iso_world_scene`] with all of its ground under flowing water, on slopes
/// and level ground.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn water_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = iso_world_view(width, height);
    flood(&mut view);
    compiled(&view)
}

/// [`lit_world_scene`] with all of its ground under flowing water.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn lit_water_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    flood(&mut view);
    compiled(&view)
}

fn flood(view: &mut WorldView) {
    for object in &mut view.objects {
        if object.anchor == Anchor::Ground {
            object.water = Some(Water {
                size: 1.5,
                speed: 2.0,
                flow: [0.5, -0.25],
                ripple: 0.75,
                glint: 1.0,
            });
        }
    }
}

#[allow(clippy::too_many_lines)] // Mostly one literal.
pub(crate) fn iso_world_view(width: u32, height: u32) -> WorldView {
    let size = 6_i64;
    let mut heights = Vec::new();
    for row in 0..size {
        for column in 0..size {
            let distance = (row - 2).abs().max((column - 3).abs());
            heights.push(Some(i32::try_from((3 - distance).max(0) * 8).unwrap_or(0)));
        }
    }
    let mut objects = Vec::new();
    let mut next = 1_u32;
    for row in 0..size {
        for column in 0..size {
            let texture = if (row + column) % 3 == 0 { SAND } else { GRASS };
            objects.push(WorldObject::new(
                SemanticId(next),
                [column, row],
                1,
                Anchor::Ground,
                world_texture(texture),
            ));
            next += 1;
        }
    }
    let mut tall = WorldObject::new(
        SemanticId(next),
        [1, 4],
        3,
        Anchor::Standing,
        world_texture(PILLAR),
    );
    tall.double_draw = true;
    let mut lamp = WorldObject::new(
        SemanticId(next + 1),
        [4, 1],
        3,
        Anchor::Standing,
        world_texture(ORB),
    );
    lamp.z = 6;
    lamp.glow = Some(GlowEffect {
        color: [1.0, 0.6, 0.1, 0.9],
        radius_px: 3.0,
        pulse_millis: 1_000,
    });
    let mut summit = WorldObject::new(
        SemanticId(next + 2),
        [3, 2],
        3,
        Anchor::Standing,
        world_texture(PILLAR),
    );
    summit.tint = [0.6, 1.0, 0.8];
    summit.grayscale = 0.5;
    summit.alpha = 0.8;
    let mut spun = WorldObject::new(
        SemanticId(next + 3),
        [2, 4],
        3,
        Anchor::Standing,
        world_texture(ORB),
    );
    spun.rotation_degrees = 30.0;
    spun.scale = [2.0, 1.5];
    objects.extend([tall, lamp, summit, spun]);
    WorldView {
        revision: 1,
        clock_millis: 250,
        camera: Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [3.0, 3.0],
            zoom: 1.0,
            width,
            height,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.05, 0.05, 0.08, 1.0],
        heights: HeightField {
            origin: [0, 0],
            width: 6,
            height: 6,
            heights,
        },
        stretch: Stretch::default(),
        ground_layer_ranks: 3,
        levels: BTreeMap::new(),
        surfaces: BTreeMap::new(),
        cutaway: None,
        fog: BTreeMap::new(),
        fog_style: tilewright_render_world::FogStyle::default(),
        lighting: None,
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lights: BTreeMap::new(),
        walls: BTreeMap::new(),
        ambient: BTreeMap::new(),
        slope_light: tilewright_render_world::SlopeLight::default(),
        objects,
    }
}

/// A top-down 6 × 4 field with standing art, an animated object and a glow.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn top_down_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut objects = Vec::new();
    let mut next = 1_u32;
    for row in 0..4_i64 {
        for column in 0..6_i64 {
            let texture = if row == 2 { STONE } else { MEADOW };
            objects.push(WorldObject::new(
                SemanticId(next),
                [column, row],
                0,
                Anchor::Ground,
                world_texture(texture),
            ));
            next += 1;
        }
    }
    let mut walker = WorldObject::new(
        SemanticId(next),
        [2, 1],
        3,
        Anchor::Standing,
        world_texture(PILLAR),
    );
    walker.animation = Animation::uniform([world_texture(PILLAR), world_texture(ORB)], 200, 0);
    let mut lamp = WorldObject::new(
        SemanticId(next + 1),
        [4, 3],
        3,
        Anchor::Standing,
        world_texture(ORB),
    );
    lamp.glow = Some(GlowEffect {
        color: [0.3, 0.6, 1.0, 1.0],
        radius_px: 2.0,
        pulse_millis: 0,
    });
    let behind = WorldObject::new(
        SemanticId(next + 2),
        [2, 2],
        3,
        Anchor::Standing,
        world_texture(PILLAR),
    );
    objects.extend([walker, lamp, behind]);
    compiled(&WorldView {
        revision: 1,
        clock_millis: 300,
        camera: Camera {
            projection: Projection::TopDown { tile_size: 16 },
            center: [3.0, 2.0],
            zoom: 1.0,
            width,
            height,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.0, 0.0, 0.0, 1.0],
        heights: HeightField::empty(),
        stretch: Stretch {
            enabled: false,
            ..Stretch::default()
        },
        ground_layer_ranks: 3,
        levels: BTreeMap::new(),
        surfaces: BTreeMap::new(),
        cutaway: None,
        fog: BTreeMap::new(),
        fog_style: tilewright_render_world::FogStyle::default(),
        lighting: None,
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lights: BTreeMap::new(),
        walls: BTreeMap::new(),
        ambient: BTreeMap::new(),
        slope_light: tilewright_render_world::SlopeLight::default(),
        objects,
    })
}

/// Two houses on flat ground, each with walls and an upper floor. A cutaway
/// fades the second one's upper floor, and fog hides one column of tiles and
/// dims the next.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn levels_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&levels_world_view(width, height))
}

/// [`levels_world_scene`] with the pillars under its floors showing through
/// what covers them, and a glowing one in front that does not.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn show_through_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&show_through_world_view(width, height))
}

/// [`lit_world_scene`] with all of its standing art showing through what
/// covers it.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn lit_show_through_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    for object in &mut view.objects {
        if object.anchor == Anchor::Standing {
            object.show_through = 0.5;
        }
    }
    view.bloom = Some(Bloom {
        threshold: 0.4,
        strength: 0.9,
        radius: 21.0,
    });
    compiled(&view)
}

pub(crate) fn show_through_world_view(width: u32, height: u32) -> WorldView {
    let mut view = levels_world_view(width, height);
    for object in &mut view.objects {
        match object.semantic_id.0 {
            50 | 52 | 54 | 56 => object.show_through = 0.375,
            59 | 61 | 63 | 65 => object.show_through = 0.75,
            68 => {
                // Too faint to count as a cover.
                object.alpha = 0.375;
                object.contact = Some(ContactShadow {
                    radius: 0.5,
                    strength: 0.5,
                });
                object.glow = Some(GlowEffect {
                    color: [1.0, 0.75, 0.25, 0.5],
                    radius_px: 8.0,
                    pulse_millis: 0,
                });
            }
            _ => {}
        }
    }
    view
}

pub(crate) fn levels_world_view(width: u32, height: u32) -> WorldView {
    let mut objects = Vec::new();
    let mut put = |tile, level, rank, anchor, texture| {
        let id = SemanticId(u32::try_from(objects.len() + 1).unwrap_or(u32::MAX));
        objects.push(WorldObject {
            level,
            ..WorldObject::new(id, tile, rank, anchor, world_texture(texture))
        });
    };
    for row in 0..7 {
        for column in 0..7 {
            put([column, row], 0, 1, Anchor::Ground, GRASS);
        }
    }
    for corner in [[1, 1], [4, 3]] {
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let tile = [corner[0] + x, corner[1] + y];
            put(tile, 0, 3, Anchor::Standing, PILLAR);
            put(tile, 1, 1, Anchor::Ground, SAND);
        }
        put([corner[0] + 1, corner[1]], 1, 3, Anchor::Standing, PILLAR);
    }
    // In front of the first house, and tall enough to cover its upper floor.
    put([3, 3], 0, 3, Anchor::Standing, PILLAR);
    if let Some(tree) = objects.last_mut() {
        tree.scale = [1.0, 2.0];
    }
    let fog = FogField {
        origin: [0, 0],
        width: 2,
        height: 7,
        tiles: [Visibility::Unseen, Visibility::Remembered].repeat(7),
    };
    WorldView {
        revision: 1,
        clock_millis: 0,
        camera: Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [3.5, 3.0],
            zoom: 1.0,
            width,
            height,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.05, 0.05, 0.08, 1.0],
        heights: HeightField::empty(),
        stretch: Stretch::default(),
        ground_layer_ranks: 2,
        surfaces: BTreeMap::new(),
        levels: BTreeMap::from([(
            1,
            Arc::new(Level {
                elevation: 40,
                heights: HeightField::empty(),
            }),
        )]),
        cutaway: Some(Cutaway {
            tile: [5, 4],
            level: 0,
            opacity: 0.5,
        }),
        fog: BTreeMap::from([(0, Arc::new(fog))]),
        fog_style: FogStyle::default(),
        lighting: None,
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lights: BTreeMap::new(),
        walls: BTreeMap::new(),
        ambient: BTreeMap::new(),
        slope_light: tilewright_render_world::SlopeLight::default(),
        objects,
    }
}

/// A shaded hill with a stone cliff in front of it and a pit beside it, on
/// ground flat and bent, with a pillar on the hilltop and one below.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn terrain_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    #[rustfmt::skip]
    let heights = [
        0,  0,  0,  0,  0,  0,  0,
        0,  6, 12, 12,  6,  0,  0,
        0, 12, 48, 52,  8,  0,  0,
        0, 12, 50, 54,  8,  0,  0,
        0,  6,  8,  8,  4,  0,  0,
        0,  0,  0,  0,  0, -24, 0,
        0,  0,  0,  0,  0,  0,  0,
    ];
    let cliff = Some(CliffArt {
        texture: world_texture(STONE),
        // 16 texels across a tile's 24 pixels would put pixel centres right
        // on texel borders, where renderers may pick either texel.
        rect: Some(TextureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 16,
        }),
    });
    let mut objects = Vec::new();
    for (id, tile) in (1_u32..).zip((0..7).flat_map(|row| (0..7).map(move |column| [column, row])))
    {
        objects.push(WorldObject {
            cliff,
            ..WorldObject::new(
                SemanticId(id),
                tile,
                1,
                Anchor::Ground,
                world_texture(GRASS),
            )
        });
    }
    for (id, tile) in [(100, [3, 3]), (101, [4, 4])] {
        objects.push(WorldObject::new(
            SemanticId(id),
            tile,
            3,
            Anchor::Standing,
            world_texture(PILLAR),
        ));
    }
    compiled(&WorldView {
        revision: 1,
        clock_millis: 0,
        camera: Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [3.5, 3.5],
            zoom: 1.0,
            width,
            height,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.05, 0.05, 0.08, 1.0],
        heights: HeightField {
            origin: [0, 0],
            width: 7,
            height: 7,
            heights: heights.map(Some).to_vec(),
        },
        stretch: Stretch {
            cliff_threshold: Some(20),
            ..Stretch::default()
        },
        ground_layer_ranks: 2,
        levels: BTreeMap::new(),
        surfaces: BTreeMap::new(),
        cutaway: None,
        fog: BTreeMap::new(),
        fog_style: FogStyle::default(),
        lighting: None,
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lights: BTreeMap::new(),
        walls: BTreeMap::new(),
        ambient: BTreeMap::new(),
        slope_light: SlopeLight {
            strength: 0.75,
            ..SlopeLight::default()
        },
        objects,
    })
}

/// A garden at night around a room with thin walls and a doorway. A warm
/// flickering light in the room shines out of the door past a stone and a
/// pillar, across a blue one; the rock along the back shows the light on its
/// front. Less ambient light reaches the room, an upper floor has a light of
/// its own, and fog fades out one side.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn lit_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&lit_world_view(width, height))
}

/// [`lit_world_scene`] with bloom around what is bright.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn bloom_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    view.bloom = Some(Bloom {
        threshold: 0.4,
        strength: 0.9,
        radius: 21.0,
    });
    compiled(&view)
}

/// [`lit_world_scene`] in the colours of a cold night.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn grade_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    view.grade = Some(Grade {
        tint: [0.8, 0.9, 1.0],
        contrast: 0.9,
        saturation: 0.6,
    });
    compiled(&view)
}

/// [`lit_world_scene`] with a round clearing in dim, grey fog.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn fog_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    view.round_fog = Some(RoundFog {
        center: view.camera.center,
        clear: 1.0,
        reach: 3.5,
        tint: [0.35, 0.35, 0.38],
        grayscale: 0.7,
    });
    compiled(&view)
}

/// [`bloom_world_scene`] in strong, warm colours.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn graded_bloom_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    bloom_world_scene(width, height)?.with_grade(Some(Grade {
        tint: [1.2, 1.0, 0.8],
        contrast: 1.3,
        saturation: 1.4,
    }))
}

/// [`lit_world_scene`] with light that reaches from level to level: a lamp
/// taller than the platform lights it and the garden, the platform shades
/// what is under it, and its own light falls past its edges.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn storeys_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    if let Some(lighting) = &mut view.lighting {
        lighting.tile_height = 29.0;
    }
    let floor = Wall {
        floor: u8::MAX,
        ..Wall::default()
    };
    let platform = WallField {
        origin: [7, 5],
        width: 2,
        height: 2,
        tiles: vec![floor; 4],
    };
    view.walls.insert(1, Arc::new(platform));
    let tall = Light {
        height: 64.0,
        ..Light::new([6.25, 4.5], 4.5, [0.2, 0.5, 1.1])
    };
    let upstairs = Light {
        level: 1,
        height: 20.0,
        ..Light::new([8.0, 6.0], 4.0, [0.9, 0.9, 0.3])
    };
    view.lights.extend([(2, tall), (3, upstairs)]);
    compiled(&view)
}

/// [`lit_world_scene`] by day: a low sun on its way down, whose shadows the
/// room, the stone, the platform and the pillars cast, under a pale sky.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn sky_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    if let Some(lighting) = &mut view.lighting {
        lighting.ambient = [0.1; 3];
        lighting.tile_height = 29.0;
    }
    let platform = WallField {
        origin: [7, 5],
        width: 2,
        height: 2,
        tiles: vec![
            Wall {
                floor: u8::MAX,
                ..Wall::default()
            };
            4
        ],
    };
    view.walls.insert(1, Arc::new(platform));
    let sun = SkyLight {
        next: Some([-1.0, 0.25, 0.75]),
        blend: 0.25,
        softness: 0.1,
        ..SkyLight::new([-1.0, 0.25, 1.0], [0.95, 0.85, 0.7])
    };
    view.sky = Some(Sky {
        open: [0.4, 0.45, 0.6],
        lights: [Some(sun), None, None, None],
        wall_height: 40.0,
    });
    for object in &mut view.objects {
        let pillar = object.scale[0].to_bits() == 1.0_f32.to_bits();
        if object.anchor == Anchor::Standing && pillar {
            object.shadow = Some(Shadow {
                height: 38.0,
                radius: 0.2,
                strength: 0.9,
            });
        }
    }
    view.lights.clear();
    compiled(&view)
}

/// [`lit_world_scene`] with the walls the light already stops at drawn as
/// faces, a pane in the doorway, and a small roof whose sides look round.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
#[allow(clippy::too_many_lines)] // Mostly literals.
pub fn faces_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    const UPRIGHT: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let mut view = lit_world_view(width, height);
    view.slope_light.strength = 0.75;
    let face = |texture, corners, uvs, normals| ObjectFace {
        texture: world_texture(texture),
        // As for the cliffs of `terrain_world_scene`.
        rect: Some(TextureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 16,
        }),
        corners,
        uvs,
        normals,
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: [0, 0],
        wall_top: false,
        corner_light: false,
        tint: [1.0; 3],
        limit: 2.0,
        side: None,
    };
    let south = ObjectFace {
        light_tile: [0, 1],
        ..face(
            STONE,
            [
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
                [1.0, 1.0, 37.0],
                [0.0, 1.0, 37.0],
            ],
            UPRIGHT,
            [[0.0, 1.0, 0.0]; 4],
        )
    };
    let east = ObjectFace {
        light_tile: [1, 0],
        // Darker at the foot.
        shade: [0.5, 0.5, 1.0, 1.0],
        ..face(
            STONE,
            [
                [1.0, 1.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 37.0],
                [1.0, 1.0, 37.0],
            ],
            UPRIGHT,
            [[1.0, 0.0, 0.0]; 4],
        )
    };
    // Two courses that meet between whole pixels, where a pixel centre can lie
    // right on the line.
    let courses = |face: ObjectFace| {
        let part = |low: f32, high: f32| {
            let mut part = face;
            for (corner, height) in part.corners.iter_mut().zip([low, low, high, high]) {
                corner[2] = height;
            }
            part
        };
        [part(0.0, 13.25), part(13.25, 37.0)]
    };
    let both = [courses(south), courses(east)].concat();
    let pane = ObjectFace {
        texture: world_texture(MEADOW),
        alpha: 0.5,
        ..east
    };
    let rim: [[f32; 3]; 4] = [
        [0.0, 0.0, 16.0],
        [1.0, 0.0, 16.0],
        [1.0, 1.0, 16.0],
        [0.0, 1.0, 16.0],
    ];
    let ways: [[f32; 3]; 4] = [
        [-1.0, -1.0, 1.0],
        [1.0, -1.0, 1.0],
        [1.0, 1.0, 1.0],
        [-1.0, 1.0, 1.0],
    ];
    let roof = (0..4)
        .map(|side| {
            let next = (side + 1) % 4;
            let (top, up) = ([0.5, 0.5, 38.0], [0.0, 0.0, 1.0]);
            face(
                MEADOW,
                [rim[side], rim[next], top, top],
                [[0.0, 1.0], [1.0, 1.0], [0.5, 0.0], [0.5, 0.0]],
                [ways[side], ways[next], up, up],
            )
        })
        .collect();
    for (id, tile, faces) in [
        (200, [2, 4], courses(south).to_vec()),
        (201, [3, 4], courses(south).to_vec()),
        (202, [4, 4], both),
        (203, [4, 2], courses(east).to_vec()),
        (204, [4, 3], vec![pane]),
        (205, [7, 3], roof),
    ] {
        view.objects.push(WorldObject {
            faces,
            ..WorldObject::new(
                SemanticId(id),
                tile,
                4,
                Anchor::Standing,
                world_texture(STONE),
            )
        });
    }
    compiled(&view)
}

/// [`lit_world_scene`] with its room, a hipped roof and some rock described as
/// shapes: walls with a window and an arched door, blocks, eaves and mounds.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn shapes_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&shapes_world_view(width, height)?)
}

/// [`shapes_world_scene`] with [`Lighting::facing`]: the light that leaves the
/// room by its door no longer brightens the wall around it.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn facing_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = shapes_world_view(width, height)?;
    if let Some(lighting) = &mut view.lighting {
        lighting.facing = true;
    }
    compiled(&view)
}

/// Rock for [`lit_world_scene`], over its first tiles: `#` rock, `B` a
/// block, `S` a thin wall and `.` nothing.
const ROCKS: [&str; 7] = [
    "####S####",
    "##.......",
    ".........",
    ".........",
    "........#",
    "#........",
    "##B......",
];

/// [`lit_world_scene`] with natural rock: a cave's cut corner with a wall in it, rock
/// beside a block, and a lone pillar.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn rock_world_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&rock_world_view(width, height)?)
}

fn rock_world_view(width: u32, height: u32) -> Result<WorldView, tilewright_scene::Error> {
    // As `lit_world_view` puts it there.
    rock_view(width, height, |y| {
        vec![ShapeArt {
            texture: world_texture(if y == 0 { STONE } else { GRASS }),
            rect: None,
        }]
    })
}

fn rock_view(
    width: u32,
    height: u32,
    ground: impl Fn(i64) -> Vec<ShapeArt>,
) -> Result<WorldView, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    view.slope_light.strength = 0.75;
    let art = ShapeArt {
        texture: world_texture(STONE),
        // As for the cliffs of `terrain_world_scene`.
        rect: Some(TextureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 16,
        }),
    };
    let material = Material {
        south: art,
        east: art,
        top: art,
        tiles: [1.5, 0.75],
        ..Material::new(art, 21.0)
    };
    let at = |x: i64, y: i64| {
        let row = usize::try_from(y).ok().and_then(|y| ROCKS.get(y));
        let what = row.and_then(|row| row.as_bytes().get(usize::try_from(x).ok()?));
        let (kind, top) = match what {
            Some(b'#') => (RockKind::Rock, 42.0),
            Some(b'B') => (RockKind::Block, 30.0),
            Some(b'S') => (RockKind::South, 0.0),
            _ => (RockKind::Open, 0.0),
        };
        RockTile {
            kind,
            top,
            ..RockTile::default()
        }
    };
    let mut id = 300;
    for [x, y] in (0..7).flat_map(|y| (0..9).map(move |x| [x, y])) {
        let around = [-1, 0, 1].map(|down| [-1, 0, 1].map(|across| at(x + across, y + down)));
        let shape = match at(x, y).kind {
            RockKind::Rock => Shape::Rock(Box::new(RockShape {
                around: std::array::from_fn(|index| around[index / 3][index % 3]),
                grain: 2,
                roughness: 1.0,
                base: 0.0,
                soften: 0.25,
                top_shade: 0.75,
                art,
                // 4 and 3 px a texel, so no pixel centre is on a texel border.
                repeat: [60.0, 48.0],
                margin: [0.0; 2],
                dye: [1.25, 1.0, 0.875],
                limit: 1.125,
                ground: ground(y),
            })),
            RockKind::Block => Shape::Block(BlockShape {
                heights: [30.0; 4],
                south: [0.0; 2],
                east: [0.0; 2],
                base: 0.0,
                material,
                sides: None,
                shades: [1.0; 4],
                soften: 0.0,
                wall_top: false,
                cap: None,
            }),
            RockKind::South => Shape::Wall(WallShape {
                south: WallSide::Solid,
                east: WallSide::Joined,
                height: 42.0,
                base: 0.0,
                thickness: 0.25,
                material,
                coping: None,
                cap: None,
                soften: 0.25,
            }),
            _ => continue,
        };
        let place = ShapePlace {
            tile: [x, y],
            projection: view.camera.projection,
        };
        let faces =
            shape_faces(&place, &[shape]).map_err(|_| tilewright_scene::Error::InvalidValue)?;
        view.objects.push(WorldObject {
            faces,
            ..WorldObject::new(
                SemanticId(id),
                place.tile,
                4,
                Anchor::Standing,
                world_texture(STONE),
            )
        });
        id += 1;
    }
    Ok(view)
}

#[allow(clippy::too_many_lines)] // Mostly literals.
fn shapes_world_view(width: u32, height: u32) -> Result<WorldView, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    view.slope_light.strength = 0.75;
    let art = |texture| ShapeArt {
        texture: world_texture(texture),
        // As for the cliffs of `terrain_world_scene`.
        rect: Some(TextureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 16,
        }),
    };
    let material = |texture, tiles, rise| Material {
        south: art(texture),
        east: art(texture),
        top: art(texture),
        tiles,
        rise,
        ..Material::new(art(texture), 1.0)
    };
    let stone = material(STONE, [1.5, 0.75], 21.0);
    let meadow = material(MEADOW, [2.0, 1.25], 9.0);
    let brick = Material {
        east: art(MEADOW),
        top: art(MEADOW),
        ..stone
    };
    let wall = |south, east| WallShape {
        south,
        east,
        height: 37.0,
        base: 5.0,
        thickness: 0.25,
        material: stone,
        coping: None,
        cap: None,
        soften: 0.25,
    };
    let window = WallSide::Opening(Box::new(Opening {
        span: [0.125, 0.75],
        heights: [11.0, 31.0],
        arch: 0.0,
        depth: 0.125,
        panes: vec![
            Pane {
                material: meadow,
                alpha: 0.5,
                shade: 1.75,
                inside: true,
            },
            Pane {
                material: stone,
                alpha: 0.25,
                shade: 1.0,
                inside: false,
            },
        ],
        frame: Some(Frame {
            material: meadow,
            width: 2.5,
            bars: true,
        }),
    }));
    let door = WallSide::Opening(Box::new(Opening {
        span: [0.1875, 0.8125],
        heights: [0.0, 33.0],
        arch: 9.0,
        depth: 0.25,
        panes: Vec::new(),
        frame: None,
    }));
    let coped = WallShape {
        coping: Some(meadow),
        thickness: 0.375,
        ..wall(WallSide::Joined, door)
    };
    // Four tiles that rise to the corner they share.
    let block = |heights: [f32; 4], south, east| {
        Shape::Block(BlockShape {
            heights,
            south,
            east,
            base: 3.0,
            material: brick,
            sides: Some(stone),
            shades: heights.map(|height| if height > 20.0 { 1.25 } else { 1.0 }),
            soften: 0.0,
            wall_top: false,
            cap: None,
        })
    };
    let eave = |side, ends, trim| {
        Shape::Eave(EaveShape {
            side,
            height: 14.0,
            over: 0.25,
            fall: 20.0,
            ends,
            material: brick,
            trim,
            shade: 0.875,
        })
    };
    let trim = Some((meadow, 3.0));
    let (low, up, down) = ([0.0; 2], [14.0, 34.0], [34.0, 14.0]);
    let mound = |tile: [i16; 2]| {
        let point = |x: i16, y: i16| f32::from((x * 7 + y * 5) % 11) * 2.25;
        // Halves of a tile, with one more around it.
        let place = |row: i16, column: i16| point(tile[0] * 2 + column, tile[1] * 2 + row);
        Shape::Mound(MoundShape {
            steps: 2,
            heights: (-1..=3)
                .flat_map(|row| (-1..=3).map(move |column| place(row, column)))
                .collect(),
            shades: vec![1.0, 1.125, 1.0, 0.75, 1.25, 0.75, 1.0, 1.125, 1.0],
            relief: 1.5,
            art: art(STONE),
            repeat: [31.0, 23.0],
        })
    };
    for (id, tile, shapes) in [
        (
            200,
            [2, 4],
            vec![Shape::Wall(wall(window, WallSide::Joined))],
        ),
        (
            201,
            [3, 4],
            vec![Shape::Wall(wall(WallSide::Solid, WallSide::Joined))],
        ),
        (
            202,
            [4, 4],
            vec![Shape::Wall(wall(WallSide::Solid, WallSide::Solid))],
        ),
        (
            203,
            [4, 2],
            vec![Shape::Wall(wall(WallSide::Open, WallSide::Solid))],
        ),
        (204, [4, 3], vec![Shape::Wall(coped)]),
        (
            205,
            [5, 1],
            vec![
                eave(Side::North, [0.0, 0.25], None),
                eave(Side::West, [0.25, 0.0], trim),
                block([14.0, 14.0, 34.0, 14.0], down, up),
            ],
        ),
        (
            206,
            [6, 1],
            vec![
                block([14.0, 14.0, 14.0, 34.0], down, low),
                eave(Side::East, [0.0, 0.25], trim),
            ],
        ),
        (
            207,
            [5, 2],
            vec![
                block([14.0, 34.0, 14.0, 14.0], low, down),
                eave(Side::South, [0.25, 0.0], trim),
            ],
        ),
        (
            208,
            [6, 2],
            vec![
                block([34.0, 14.0, 14.0, 14.0], low, low),
                eave(Side::South, [0.0, 0.25], trim),
                eave(Side::East, [0.25, 0.0], trim),
            ],
        ),
        (209, [2, 6], vec![mound([2, 6])]),
        (210, [3, 6], vec![mound([3, 6])]),
        (211, [3, 5], vec![mound([3, 5])]),
    ] {
        let place = ShapePlace {
            tile,
            projection: view.camera.projection,
        };
        let faces =
            shape_faces(&place, &shapes).map_err(|_| tilewright_scene::Error::InvalidValue)?;
        view.objects.push(WorldObject {
            faces,
            ..WorldObject::new(
                SemanticId(id),
                tile,
                4,
                Anchor::Standing,
                world_texture(STONE),
            )
        });
    }
    Ok(view)
}

/// [`lit_world_scene`] with [`Lighting::facing`], its room under caps that stick
/// out, a small fort, and a rough stump made by hand that stands back from its
/// tile's edges. One stone picture serves all sides, dyed and brightened.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
#[allow(clippy::too_many_lines)] // Mostly literals.
pub fn materials_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = lit_world_view(width, height);
    view.slope_light.strength = 0.75;
    if let Some(lighting) = &mut view.lighting {
        lighting.facing = true;
    }
    let art = |texture| ShapeArt {
        texture: world_texture(texture),
        // As for the cliffs of `terrain_world_scene`.
        rect: Some(TextureRect {
            x: 0,
            y: 0,
            width: 15,
            height: 16,
        }),
    };
    let stone = Material {
        tiles: [1.5, 0.75],
        dye: [1.0, 0.875, 0.625],
        brightness: [1.25, 1.75, 1.0],
        limit: 1.125,
        ..Material::new(art(STONE), 21.0)
    };
    let boards = Material {
        tiles: [2.0, 1.25],
        dye: [1.75, 0.75, 0.5],
        turn: true,
        ..Material::new(art(MEADOW), 9.0)
    };
    let slab = Material {
        tiles: [2.0, 2.0],
        brightness: [1.5, 2.0, 1.25],
        ..Material::new(art(STONE), 11.0)
    };
    let cap = |ends| Cap {
        material: slab,
        height: 5.0,
        over: 0.0625,
        ends,
        shade: 0.375,
        reach: 7.0,
    };
    let wall = |south, east, ends| {
        Shape::Wall(WallShape {
            south,
            east,
            height: 37.0,
            base: 5.0,
            thickness: 0.25,
            material: stone,
            coping: Some(boards),
            cap: Some(cap(ends)),
            soften: 0.25,
        })
    };
    let hole = |low, arch| {
        WallSide::Opening(Box::new(Opening {
            span: [0.1875, 0.8125],
            heights: [low, 31.0],
            arch,
            depth: 0.25,
            panes: Vec::new(),
            frame: None,
        }))
    };
    let block = |height, south, east, cap: Option<Cap>| {
        Shape::Block(BlockShape {
            heights: [height; 4],
            south: [south; 2],
            east: [east; 2],
            base: 3.0,
            material: boards,
            sides: Some(stone),
            shades: [1.0; 4],
            soften: 0.25,
            wall_top: true,
            cap,
        })
    };
    let (end, along) = (WallSide::Joined, WallSide::Solid);
    let mut things = Vec::new();
    for (id, tile, shape) in [
        (
            200,
            [2, 4],
            wall(hole(11.0, 0.0), end.clone(), [false, true]),
        ),
        (201, [3, 4], wall(along.clone(), end.clone(), [false; 2])),
        (202, [4, 4], wall(along.clone(), along.clone(), [false; 2])),
        (203, [4, 2], wall(WallSide::Open, along, [true, false])),
        (204, [4, 3], wall(end, hole(0.0, 9.0), [false; 2])),
        (
            205,
            [5, 1],
            block(34.0, 34.0, 20.0, Some(cap([true, false]))),
        ),
        (206, [6, 1], block(20.0, 0.0, 0.0, None)),
        (207, [5, 2], block(34.0, 0.0, 0.0, Some(cap([false, true])))),
    ] {
        let place = ShapePlace {
            tile,
            projection: view.camera.projection,
        };
        let faces =
            shape_faces(&place, &[shape]).map_err(|_| tilewright_scene::Error::InvalidValue)?;
        things.push((id, tile, faces));
    }
    let face = |side, corners, normals| ObjectFace {
        texture: world_texture(STONE),
        rect: art(STONE).rect,
        corners,
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        normals,
        shade: [1.0, 1.0, 0.75, 0.75],
        alpha: 1.0,
        light_tile: if side == Side::South { [0, 1] } else { [1, 0] },
        wall_top: false,
        corner_light: false,
        tint: [1.25, 1.0, 0.75],
        limit: 1.0,
        side: Some(side),
    };
    let ground = |side, corner| ObjectFace {
        texture: world_texture(SAND),
        rect: None,
        shade: [0.75; 4],
        ..face(
            side,
            [[0.0, 0.0, 0.0], corner, [1.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
            [[0.0, 0.0, 1.0]; 4],
        )
    };
    let stump = vec![
        ground(Side::South, [0.0, 1.0, 0.0]),
        ground(Side::East, [1.0, 0.0, 0.0]),
        face(
            Side::South,
            [
                [0.125, 0.625, 26.0],
                [0.75, 0.75, 22.0],
                [0.875, 0.875, 0.0],
                [0.0, 0.75, 0.0],
            ],
            [
                [-1.0, 1.0, 1.0],
                [1.0, 1.0, 1.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
        ),
        face(
            Side::East,
            [
                [0.75, 0.75, 22.0],
                [0.625, 0.125, 26.0],
                [0.75, 0.0, 0.0],
                [0.875, 0.875, 0.0],
            ],
            [
                [1.0, 1.0, 1.0],
                [1.0, -1.0, 1.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
        ),
    ];
    things.push((208, [5, 5], stump));
    for (id, tile, faces) in things {
        view.objects.push(WorldObject {
            faces,
            ..WorldObject::new(
                SemanticId(id),
                tile,
                4,
                Anchor::Standing,
                world_texture(STONE),
            )
        });
    }
    compiled(&view)
}

#[allow(clippy::too_many_lines)]
pub(crate) fn lit_world_view(width: u32, height: u32) -> WorldView {
    const SIDE: usize = 9;
    let mut objects = Vec::new();
    let mut put = |tile, level, rank, anchor, texture| {
        let id = SemanticId(u32::try_from(objects.len() + 1).unwrap_or(u32::MAX));
        objects.push(WorldObject {
            level,
            ..WorldObject::new(id, tile, rank, anchor, world_texture(texture))
        });
    };
    let mut walls = vec![Wall::default(); SIDE * SIDE];
    let mut ambient = vec![[255; 3]; SIDE * SIDE];
    let mut fog = vec![Visibility::Visible; SIDE * SIDE];
    for (index, tile) in (0..9)
        .flat_map(|row| (0..9).map(move |column| [column, row]))
        .enumerate()
    {
        let [column, row] = tile;
        let rock = row == 0;
        put(tile, 0, 1, Anchor::Ground, if rock { STONE } else { GRASS });
        if rock || tile == [6, 3] {
            walls[index].body = u8::MAX;
        }
        // The room's tiles are 2 to 4 across and 2 to 4 down; its doorway is
        // in the middle of the side towards higher x.
        if (2..5).contains(&column) && (2..5).contains(&row) {
            ambient[index] = [90, 90, 110];
            let wall = |there: bool| if there { u8::MAX } else { 0 };
            walls[index].sides = [
                wall(row == 2),
                wall(column == 4 && row != 3),
                wall(row == 4),
                wall(column == 2),
            ];
        }
        if row >= 7 {
            fog[index] = if row == 8 {
                Visibility::Unseen
            } else {
                Visibility::Remembered
            };
        }
    }
    for tile in [[2, 2], [4, 2], [2, 4], [6, 5], [7, 1]] {
        put(tile, 0, 3, Anchor::Standing, PILLAR);
    }
    for tile in [[7, 5], [8, 5], [7, 6], [8, 6]] {
        put(tile, 1, 1, Anchor::Ground, SAND);
    }
    put([8, 5], 1, 3, Anchor::Standing, PILLAR);
    put([6, 3], 0, 3, Anchor::Standing, STONE);
    put([3, 3], 0, 3, Anchor::Standing, PILLAR);
    if let [.., stone, flame] = objects.as_mut_slice() {
        // 16 texels over 40 pixels, so no pixel centre is on a texel border.
        stone.scale = [2.5, 2.5];
        // The room's flame needs no light to be seen.
        flame.emissive = true;
        flame.scale = [0.5, 0.25];
        flame.tint = [1.0, 0.75, 0.25];
    }
    let warm = Light {
        softness: 0.3,
        flicker: Some(Flicker {
            depth: 0.3,
            millis: 200,
        }),
        ..Light::new([3.5, 3.5], 5.5, [1.2, 0.8, 0.4])
    };
    let blue = Light::new([5.75, 1.75], 3.5, [0.2, 0.5, 1.1]);
    let upstairs = Light {
        level: 1,
        ..Light::new([8.0, 6.0], 2.0, [0.9, 0.9, 0.3])
    };
    let (side, origin) = (9, 0);
    WorldView {
        revision: 1,
        clock_millis: 700,
        camera: Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: [4.75, 4.0],
            zoom: 1.0,
            width,
            height,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.0, 0.0, 0.02, 1.0],
        heights: HeightField::empty(),
        stretch: Stretch::default(),
        ground_layer_ranks: 2,
        surfaces: BTreeMap::new(),
        levels: BTreeMap::from([(
            1,
            Arc::new(Level {
                elevation: 40,
                heights: HeightField::empty(),
            }),
        )]),
        cutaway: None,
        fog: BTreeMap::from([(
            0,
            Arc::new(FogField {
                origin: [origin; 2],
                width: side,
                height: side,
                tiles: fog,
            }),
        )]),
        fog_style: FogStyle::default(),
        slope_light: SlopeLight::default(),
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lighting: Some(Lighting {
            ambient: [0.3, 0.32, 0.45],
            ..Lighting::default()
        }),
        lights: BTreeMap::from([(1, warm), (2, blue), (3, upstairs)]),
        walls: BTreeMap::from([(
            0,
            Arc::new(WallField {
                origin: [origin; 2],
                width: side,
                height: side,
                tiles: walls,
            }),
        )]),
        ambient: BTreeMap::from([(
            0,
            Arc::new(AmbientField {
                origin: [origin; 2],
                width: side,
                height: side,
                tiles: ambient,
            }),
        )]),
        objects,
    }
}

/// Art for [`ground_grid_view`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroundArt {
    /// Opaque art filling its whole quad: the tile square in top-down
    /// projection, or the isometric tile's bounding rectangle.
    Full,
    /// An opaque isometric diamond one pixel shorter than its tile, the usual
    /// shape of isometric ground art. Rows widen by four texels from the
    /// tips to the full width at the middle, so the diamonds of tiles twice
    /// as wide as they are tall interlock exactly. Top-down tiles draw
    /// [`GroundArt::Full`] instead.
    Diamond,
    /// [`GroundArt::Full`] in a checkerboard of single texels in two
    /// colours, so the texel every pixel samples shows in the picture.
    Checker,
}

/// Largest tile side the world compiler accepts, which bounds the ground
/// grid's texture before any of it is built.
const MAXIMUM_TILE_SIDE: u32 = 1_024;

/// The ground grid texture's size, or `None` for a tile side of 0 or over
/// [`MAXIMUM_TILE_SIDE`]. The projection's tile sides are checked before
/// the art's size is derived from them, so Diamond art, one texel shorter
/// than its tile, cannot bring an over-tall tile back inside the bound.
fn ground_grid_size(projection: Projection, art: GroundArt) -> Option<(u32, u32, bool)> {
    let (tile_width, tile_height) = match projection {
        Projection::TopDown { tile_size } => (tile_size, tile_size),
        Projection::Isometric {
            tile_width,
            tile_height,
        } => (tile_width, tile_height),
    };
    if !((1..=MAXIMUM_TILE_SIDE).contains(&tile_width)
        && (1..=MAXIMUM_TILE_SIDE).contains(&tile_height))
    {
        return None;
    }
    Some(match (projection, art) {
        (Projection::Isometric { .. }, GroundArt::Diamond) => {
            (tile_width, tile_height.saturating_sub(1).max(1), true)
        }
        _ => (tile_width, tile_height, false),
    })
}

/// The ground grid's texture: its size and `ATX1` envelope with digest. At
/// most 1,024 texels on a side, so at most 4 MiB.
fn ground_grid_texture(
    (width, height, diamond): (u32, u32, bool),
    art: GroundArt,
) -> (Vec<u8>, Digest256) {
    let (columns, rows) = (width as usize, height as usize);
    let mut pixels = vec![[0_u8; 4]; columns * rows];
    for row in 0..rows {
        let half = if diamond {
            (2 + 2 * row.min(rows - 1 - row)).min(columns / 2)
        } else {
            columns
        };
        for column in 0..columns {
            if column + half >= columns / 2 && column < columns / 2 + half {
                pixels[row * columns + column] =
                    if art == GroundArt::Checker && (row + column) % 2 != 0 {
                        [40, 70, 200, 255]
                    } else {
                        [170, 140, 90, 255]
                    };
            }
        }
    }
    texture_envelope(width, height, &pixels)
}

/// A provider holding the texture [`ground_grid_view`] draws for this
/// projection and art.
///
/// # Errors
/// Returns [`ResourceError::LimitExceeded`], before building the texture,
/// for a tile side of 0 or over 1,024 px, which the world compiler rejects,
/// or a provider availability error if its internal lock is poisoned.
pub fn ground_grid_provider(
    projection: Projection,
    art: GroundArt,
) -> Result<Arc<FakeResourceProvider>, ResourceError> {
    let size = ground_grid_size(projection, art).ok_or(ResourceError::LimitExceeded)?;
    let provider = Arc::new(FakeResourceProvider::default());
    let (bytes, _) = ground_grid_texture(size, art);
    provider.insert(ResourceId(GROUND_GRID), 1, bytes)?;
    Ok(provider)
}

/// Flat ground tiles covering the camera's whole view and two tiles past
/// it, all showing one opaque texture: a surface with no holes, for seam
/// and coverage checks. Semantic IDs count from 1 along each row of tiles,
/// rows from the lowest `y`.
///
/// # Errors
/// Returns [`tilewright_scene::Error::LimitExceeded`], before allocating
/// anything, for a tile side of 0 or over 1,024 px, which the world compiler
/// rejects, when the view needs more tiles than the default scene quad
/// budget, or for a zoom at which the view has no finite extent.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
pub fn ground_grid_view(
    camera: Camera,
    art: GroundArt,
) -> Result<WorldView, tilewright_scene::Error> {
    let size =
        ground_grid_size(camera.projection, art).ok_or(tilewright_scene::Error::LimitExceeded)?;
    // The view's corners in tile coordinates bound the tiles in view.
    let zoom = f64::from(camera.zoom);
    let tile = |x: u32, y: u32| -> [f64; 2] {
        let dx = (f64::from(x) - f64::from(camera.width) / 2.0) / zoom;
        let dy = (f64::from(y) - f64::from(camera.height) / 2.0) / zoom;
        let [across, down] = match camera.projection {
            Projection::TopDown { tile_size } => {
                let size = f64::from(tile_size);
                return [camera.center[0] + dx / size, camera.center[1] + dy / size];
            }
            Projection::Isometric {
                tile_width,
                tile_height,
            } => [
                2.0 * dx / f64::from(tile_width),
                2.0 * dy / f64::from(tile_height),
            ],
        };
        [
            camera.center[0] + f64::midpoint(across, down),
            camera.center[1] + (down - across) / 2.0,
        ]
    };
    let corners = [
        tile(0, 0),
        tile(camera.width, 0),
        tile(0, camera.height),
        tile(camera.width, camera.height),
    ];
    let along = |axis: usize| corners.iter().map(move |corner| corner[axis]);
    let low = |axis: usize| along(axis).fold(f64::INFINITY, f64::min).floor() - 2.0;
    let high = |axis: usize| along(axis).fold(f64::NEG_INFINITY, f64::max).ceil() + 2.0;
    let [left, top, right, bottom] = [low(0), low(1), high(0), high(1)];
    let tiles = (right - left + 1.0) * (bottom - top + 1.0);
    if !(tiles.is_finite() && tiles <= SceneLimits::default().maximum_quads as f64) {
        return Err(tilewright_scene::Error::LimitExceeded);
    }
    let (_, digest) = ground_grid_texture(size, art);
    let texture = TextureRef {
        id: ResourceId(GROUND_GRID),
        revision: 1,
        digest,
        width: size.0,
        height: size.1,
    };
    let mut objects = Vec::with_capacity(tiles as usize);
    for y in top as i64..=bottom as i64 {
        for x in left as i64..=right as i64 {
            let id = u32::try_from(objects.len() + 1).unwrap_or(u32::MAX);
            objects.push(WorldObject::new(
                SemanticId(id),
                [x, y],
                0,
                Anchor::Ground,
                texture,
            ));
        }
    }
    Ok(WorldView {
        revision: 1,
        clock_millis: 0,
        camera,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        heights: HeightField::empty(),
        stretch: Stretch::default(),
        ground_layer_ranks: 1,
        levels: BTreeMap::new(),
        surfaces: BTreeMap::new(),
        cutaway: None,
        fog: BTreeMap::new(),
        fog_style: tilewright_render_world::FogStyle::default(),
        lighting: None,
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lights: BTreeMap::new(),
        walls: BTreeMap::new(),
        ambient: BTreeMap::new(),
        slope_light: tilewright_render_world::SlopeLight::default(),
        objects,
    })
}

/// [`ground_grid_view`] compiled into a scene.
///
/// # Errors
/// Returns the view's error, or a scene validation error for a camera
/// outside scene bounds.
pub fn ground_grid_scene(
    camera: Camera,
    art: GroundArt,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&ground_grid_view(camera, art)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReferenceRenderer, offscreen_target};
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer as _};

    fn drawn(view: &WorldView) -> FrameOutput {
        let scene = compile(view, SceneLimits::default()).unwrap();
        ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: world_provider().unwrap(),
            })
            .unwrap()
    }

    fn pixel(frame: &FrameOutput, index: usize) -> &[u8] {
        &frame.rgba8[index * 4..index * 4 + 4]
    }

    /// Art shows only where it is covered; what is in sight, and picking,
    /// stay exactly as they were.
    #[test]
    fn showing_through_changes_covered_pixels_only() {
        let mut view = show_through_world_view(224, 160);
        // Art it fades cannot be picked, so the planes would not tell of it.
        view.cutaway = None;
        let mut plain = view.clone();
        for object in &mut plain.objects {
            object.show_through = 0.0;
        }
        let chosen: Vec<u32> = view
            .objects
            .iter()
            .filter(|object| object.show_through > 0.0)
            .map(|object| object.semantic_id.0)
            .collect();
        let (shown, hidden) = (drawn(&view), drawn(&plain));
        assert_eq!(shown.semantic_ids, hidden.semantic_ids);
        assert_eq!(shown.depth, hidden.depth);
        assert_eq!(shown.coverage, hidden.coverage);
        // Where each chosen object would be with nothing over it.
        let mut alone = plain.clone();
        alone
            .objects
            .retain(|object| chosen.contains(&object.semantic_id.0));
        let alone = drawn(&alone);
        let mut changed = 0;
        for index in 0..shown.semantic_ids.len() {
            let differs = pixel(&shown, index) != pixel(&hidden, index);
            changed += usize::from(differs);
            if differs {
                assert!(chosen.contains(&alone.semantic_ids[index]));
                assert!(!chosen.contains(&shown.semantic_ids[index]));
            }
        }
        assert!(changed > 200, "{changed}");
    }

    /// Whoever stands behind rock shows through it as through any wall, and
    /// the rock is still what a click there picks.
    #[test]
    fn whoever_is_behind_rock_shows_through_it() {
        let mut view = rock_world_view(256, 192).unwrap();
        let person = WorldObject::new(
            SemanticId(500),
            [7, 3],
            3,
            Anchor::Standing,
            world_texture(PILLAR),
        );
        view.objects.push(person);
        let hidden = drawn(&view);
        let mut alone = view.clone();
        alone.objects.retain(|object| object.semantic_id.0 == 500);
        let alone = drawn(&alone);
        view.objects.last_mut().unwrap().show_through = 0.5;
        let shown = drawn(&view);
        assert_eq!(shown.semantic_ids, hidden.semantic_ids);
        let mut seen = [0; 2];
        for index in 0..shown.semantic_ids.len() {
            let covered = alone.semantic_ids[index] == 500 && shown.semantic_ids[index] != 500;
            let differs = pixel(&shown, index) != pixel(&hidden, index);
            assert_eq!(differs, covered, "pixel {index}");
            seen[usize::from(covered)] += usize::from(alone.semantic_ids[index] == 500);
        }
        assert!(seen[0] > 40 && seen[1] > 40, "{seen:?}");
    }

    /// The strip of ground below a rock is drawn right over the tile's own ground,
    /// so without light it shows the same, wherever the camera is.
    #[test]
    fn ground_below_rock_lies_exactly_on_the_ground() {
        let piece = |texture| ShapeArt {
            texture: world_texture(texture),
            rect: None,
        };
        // A second ground on the first, narrower than its tile.
        let mut view = rock_view(256, 192, |_| vec![piece(GRASS), piece(ORB)]).unwrap();
        view.lighting = None;
        view.lights.clear();
        view.ground_layer_ranks = 3;
        let rocks = view.objects.iter().filter(|rock| rock.semantic_id.0 >= 300);
        let rocks: Vec<_> = rocks.map(|rock| rock.tile).collect();
        for object in &mut view.objects {
            if object.semantic_id.0 < 300 && rocks.contains(&object.tile) {
                object.animation.frames[0].texture = world_texture(GRASS);
            }
        }
        for (id, tile) in (600..).zip(rocks) {
            let texture = world_texture(ORB);
            let orb = WorldObject::new(SemanticId(id), tile, 2, Anchor::Ground, texture);
            view.objects.push(orb);
        }
        let mut bare = view.clone();
        let mut strips = 0;
        for object in &mut bare.objects {
            let before = object.faces.len();
            object.faces.retain(|face| {
                let level = face.normals == [[0.0, 0.0, 1.0]; 4];
                !(level && face.side.is_some())
            });
            strips += before - object.faces.len();
        }
        assert!(strips > 20, "{strips}");
        let mut shown = 0;
        for (zoom, [x, y]) in [
            (1.0, [0.0, 0.0]),
            (1.0, [0.3, 0.1]),
            (1.0, [0.02, 0.07]),
            (2.0, [0.41, 0.77]),
            (3.0, [-1.13, -0.6]),
            (1.5, [0.0, 0.0]),
            (0.75, [0.37, 0.21]),
            (1.37, [0.11, -0.45]),
        ] {
            let [with, without] = [&view, &bare].map(|view| {
                let mut view = view.clone();
                view.camera.zoom = zoom;
                view.camera.center[0] += x;
                view.camera.center[1] += y;
                drawn(&view)
            });
            let wrong = (0..with.semantic_ids.len())
                .filter(|index| pixel(&with, *index) != pixel(&without, *index));
            // The foot of the rock behind reaches a pixel down onto this tile.
            let (feet, ground): (Vec<_>, Vec<_>) =
                wrong.partition(|index| (300..600).contains(&without.semantic_ids[*index]));
            assert!(ground.is_empty(), "at {zoom} {x} {y}: {ground:?}");
            assert!(feet.len() <= 2, "at {zoom} {x} {y}: {feet:?}");
            let ids = with.semantic_ids.iter().zip(&without.semantic_ids);
            shown += ids.filter(|(with, without)| with != without).count();
        }
        assert!(shown > 500, "{shown}");
    }

    /// The raised ground of a rock's tile is drawn after the rock beside it, which
    /// has drawn back from the corner they share.
    #[test]
    fn raised_ground_and_its_cliffs_stay_below_rock() {
        let mut view = lit_world_view(256, 192);
        view.lighting = None;
        view.lights.clear();
        view.fog.clear();
        view.stretch.enabled = false;
        view.heights = HeightField {
            origin: [0, 0],
            width: 9,
            height: 2,
            heights: (0..18)
                .map(|at| Some(if at < 9 { 24 } else { 0 }))
                .collect(),
        };
        view.camera.center = [4.0, 1.0];
        view.camera.zoom = 2.0;
        view.objects.truncate(18);
        let (stone, high) = (world_texture(STONE), [3, 4]);
        let art = ShapeArt {
            texture: stone,
            rect: None,
        };
        for object in &mut view.objects {
            object.cliff = Some(CliffArt {
                texture: stone,
                rect: None,
            });
        }
        for (id, x) in (300..).zip(high) {
            let around = std::array::from_fn(|index| {
                let index = i64::try_from(index).unwrap();
                let rock = index / 3 == 1 && high.contains(&(x + index % 3 - 1));
                RockTile {
                    kind: if rock { RockKind::Rock } else { RockKind::Open },
                    floor: if index / 3 == 1 { 0.0 } else { -24.0 },
                    top: if rock { 40.0 } else { 0.0 },
                    ..RockTile::default()
                }
            });
            let shape = RockShape {
                around,
                grain: 2,
                roughness: 1.0,
                base: 24.0,
                soften: 0.0,
                top_shade: 1.0,
                art,
                repeat: [60.0, 48.0],
                margin: [0.0; 2],
                dye: [1.0; 3],
                limit: 2.0,
                ground: Vec::new(),
            };
            let place = ShapePlace {
                tile: [x, 0],
                projection: view.camera.projection,
            };
            view.objects.push(WorldObject {
                faces: shape_faces(&place, &[Shape::Rock(Box::new(shape))]).unwrap(),
                ..WorldObject::new(SemanticId(id), place.tile, 4, Anchor::Standing, stone)
            });
        }
        let mut bare = view.clone();
        bare.objects
            .retain(|object| object.anchor == Anchor::Standing);
        let (with, bare) = (drawn(&view), drawn(&bare));
        let wrong = (0..with.semantic_ids.len())
            .filter(|index| bare.semantic_ids[*index] >= 300)
            .filter(|index| [4, 5].contains(&with.semantic_ids[*index]))
            .count();
        assert!(wrong <= 2, "{wrong} pixels of ground on the rock");
    }

    /// Art below half opacity leaves what is behind it in sight, so nothing
    /// shows through it; more opaque art is a cover.
    #[test]
    fn nothing_shows_through_a_faint_cover() {
        let mut view = levels_world_view(224, 160);
        view.cutaway = None;
        view.fog.clear();
        view.objects.truncate(49);
        for (id, texture, show_through) in [(100, ORB, 0.5), (101, PILLAR, 0.0)] {
            view.objects.push(WorldObject {
                show_through,
                ..WorldObject::new(
                    SemanticId(id),
                    [3, 3],
                    3,
                    Anchor::Standing,
                    world_texture(texture),
                )
            });
        }
        for (alpha, shows) in [(0.3, false), (0.49, false), (0.5, true), (1.0, true)] {
            view.objects[50].alpha = alpha;
            let mut plain = view.clone();
            plain.objects[49].show_through = 0.0;
            assert_eq!(drawn(&view).rgba8 != drawn(&plain).rgba8, shows, "{alpha}");
        }
        // The same under a floor that the cutaway fades.
        view.objects.pop();
        for index in 0..49 {
            let WorldObject {
                semantic_id, tile, ..
            } = view.objects[index];
            view.objects.push(WorldObject {
                level: 1,
                ..WorldObject::new(
                    SemanticId(200 + semantic_id.0),
                    tile,
                    1,
                    Anchor::Ground,
                    world_texture(SAND),
                )
            });
        }
        for (opacity, shows) in [(0.3, false), (0.5, true)] {
            view.cutaway = Some(Cutaway {
                tile: [5, 5],
                level: 0,
                opacity,
            });
            let mut plain = view.clone();
            plain.objects[49].show_through = 0.0;
            assert_eq!(
                drawn(&view).rgba8 != drawn(&plain).rgba8,
                shows,
                "{opacity}"
            );
        }
    }

    /// Art at half its size, whose texel boundaries lie on pixel centres, takes
    /// the same one of each two texels all along a face, across and down.
    #[test]
    fn faces_take_even_texels_at_half_size() {
        let isometric = |tile_width| Projection::Isometric {
            tile_width,
            tile_height: tile_width / 2,
        };
        let top_down = Projection::TopDown { tile_size: 32 };
        for (projection, [art, tall], rows, zoom) in [
            (isometric(48), [48, 40], false, 1.0),
            (isometric(64), [64, 40], false, 1.0),
            (isometric(48), [96, 40], false, 2.0),
            (top_down, [64, 40], false, 1.0),
            (top_down, [32, 80], true, 1.0),
            (top_down, [32, 40], true, 0.5),
        ] {
            let provider = Arc::new(FakeResourceProvider::default());
            let stripes: Vec<[u8; 4]> = (0..art * tall)
                .map(|index| {
                    let line = if rows { index / art } else { index % art };
                    [if line % 2 == 0 { 255 } else { 0 }, 0, 255, 255]
                })
                .collect();
            let (bytes, digest) = texture_envelope(art, tall, &stripes);
            provider.insert(ResourceId(1), 1, bytes).unwrap();
            let half_art = TextureRef {
                id: ResourceId(1),
                revision: 1,
                digest,
                width: art,
                height: tall,
            };
            let mut view = levels_world_view(224, 160);
            view.camera.projection = projection;
            view.camera.zoom = zoom;
            view.cutaway = None;
            view.fog.clear();
            view.objects = vec![WorldObject {
                faces: vec![ObjectFace {
                    texture: half_art,
                    rect: None,
                    corners: [
                        [0.0, 1.0, 0.0],
                        [1.0, 1.0, 0.0],
                        [1.0, 1.0, 40.0],
                        [0.0, 1.0, 40.0],
                    ],
                    uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                    normals: [[0.0; 3]; 4],
                    shade: [1.0; 4],
                    alpha: 1.0,
                    light_tile: [0, 0],
                    wall_top: false,
                    corner_light: false,
                    tint: [1.0; 3],
                    limit: 2.0,
                    side: None,
                }],
                ..WorldObject::new(SemanticId(1), [3, 3], 3, Anchor::Standing, half_art)
            }];
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let frame = ReferenceRenderer::new(offscreen_target(224, 160))
                .unwrap()
                .render(RenderRequest {
                    scene: &scene,
                    resources: provider,
                })
                .unwrap();
            let reds: Vec<u8> = (0..frame.semantic_ids.len())
                .filter(|index| frame.semantic_ids[*index] == 1)
                .map(|index| pixel(&frame, index)[0])
                .collect();
            assert!(reds.len() >= 300, "{}", reds.len());
            assert!(reds.iter().all(|red| *red == reds[0]), "{projection:?}");
        }
    }

    /// Ground art reaches a little past its tile's edge, and a wall covers that.
    #[test]
    fn no_ground_shows_below_a_wall() {
        for (zoom, width, height) in [(1.0, 256, 192), (2.0, 512, 384), (3.0, 768, 576)] {
            let mut view = shapes_world_view(width, height).unwrap();
            view.camera.zoom = zoom;
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let ids = ReferenceRenderer::new(offscreen_target(width, height))
                .unwrap()
                .render(RenderRequest {
                    scene: &scene,
                    resources: world_provider().unwrap(),
                })
                .unwrap()
                .semantic_ids;
            for (wall, [column, row]) in [(200, [2, 4]), (201, [3, 4]), (202, [4, 4])] {
                let (ground, width) = (row * 9 + column + 1, width as usize);
                assert!(ids.contains(&wall));
                let bare = (width..ids.len())
                    .filter(|index| ids[*index] == ground && ids[index - width] == wall)
                    .count();
                assert_eq!(bare, 0, "wall {wall} at zoom {zoom}");
            }
        }
    }

    /// Of several covered objects only the front one shows, once.
    #[test]
    fn covered_objects_do_not_add_up() {
        let mut view = levels_world_view(224, 160);
        view.cutaway = None;
        view.fog.clear();
        view.objects.truncate(49);
        let mut put = |id, tile, level, anchor, texture, show_through| {
            view.objects.push(WorldObject {
                level,
                show_through,
                ..WorldObject::new(SemanticId(id), tile, 3, anchor, world_texture(texture))
            });
        };
        put(100, [3, 3], 0, Anchor::Standing, PILLAR, 0.5);
        put(101, [3, 3], 0, Anchor::Standing, ORB, 0.5);
        put(102, [3, 3], 0, Anchor::Standing, PILLAR, 0.0);
        view.objects[49].tint = [1.0, 0.25, 0.25];
        let both = drawn(&view);
        let mut front = view.clone();
        front.objects[49].show_through = 0.0;
        let front = drawn(&front);
        let mut none = view.clone();
        none.objects[49].show_through = 0.0;
        none.objects[50].show_through = 0.0;
        let none = drawn(&none);
        let mut orb = 0;
        for index in 0..both.semantic_ids.len() {
            if pixel(&front, index) != pixel(&none, index) {
                assert_eq!(pixel(&both, index), pixel(&front, index));
                orb += 1;
            }
        }
        assert!(orb > 40, "{orb}");
        assert!(both.rgba8 != front.rgba8, "the one behind shows beside it");
    }
}
