// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What shows at one pixel of a scene, found on the CPU without drawing it.

use crate::{errors::CodedError, textures::WebTextures};
use tilewright_render_resources::quad_coverage_at;
use tilewright_render_world::{GroundTile, RetainedWorld};
use tilewright_scene::{Quad, SceneBundle, SemanticId};

/// What a pixel shows, each part `None` where there is nothing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Picked {
    /// The topmost pickable object: the frame's semantic plane there.
    pub object: Option<SemanticId>,
    /// The topmost ground of the world, pickable or not, whatever stands in
    /// front of it, and its tile.
    pub ground: Option<(SemanticId, GroundTile)>,
}

/// What `scene` shows at a pixel from its top left. `world` is the world the
/// scene is the last frame of, if it is one's.
///
/// # Errors
/// Returns `unknown-texture` if a texture shown there has been removed, and
/// `resource` if a quad's frame lies outside its texture.
pub fn pick(
    scene: &SceneBundle,
    world: Option<&RetainedWorld>,
    textures: &WebTextures,
    pixel: [u32; 2],
) -> Result<Picked, CodedError> {
    let mut picked = Picked::default();
    let viewport = scene.viewport();
    if pixel[0] >= viewport.width || pixel[1] >= viewport.height {
        return Ok(picked);
    }
    // Later quads draw over earlier ones.
    for quad in scene.quads().iter().rev() {
        let wants_object = picked.object.is_none();
        let wants_ground = world.is_some() && picked.ground.is_none();
        if !wants_object && !wants_ground {
            break;
        }
        if !near(quad, pixel) {
            continue;
        }
        let object = quad.pickable && wants_object;
        let tile = world
            .filter(|_| wants_ground)
            .and_then(|world| world.ground_tile(quad.semantic_id, pixel));
        if !object && tile.is_none() {
            continue;
        }
        let coverage = quad_coverage_at(quad, pixel, scene.clock_millis(), || {
            textures.texels(
                quad.resource_id,
                quad.resource_revision,
                quad.resource_digest,
            )
        })
        .map_err(|error| CodedError::from(&error))?;
        if coverage == 0 {
            continue;
        }
        if object {
            picked.object = Some(quad.semantic_id);
        }
        if let Some(tile) = tile {
            picked.ground = Some((quad.semantic_id, tile));
        }
    }
    Ok(picked)
}

/// Whether a pixel lies within a quad's bounding box: a quick no for nearly
/// every quad. Corners move by far less than half a pixel when they snap, so
/// this never drops one that covers the pixel's centre.
#[allow(clippy::cast_precision_loss)]
fn near(quad: &Quad, pixel: [u32; 2]) -> bool {
    pixel.iter().enumerate().all(|(axis, pixel)| {
        let start = *pixel as f32;
        quad.positions.iter().any(|point| point[axis] >= start)
            && quad
                .positions
                .iter()
                .any(|point| point[axis] <= start + 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::{Picked, pick};
    use crate::textures::WebTextures;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::{ResourceProvider, ResourceRequest};
    use tilewright_render_testkit::{
        ReferenceRenderer, iso_world_scene, large_art_world_scene, levels_world_scene,
        lit_world_scene, offscreen_target, pictures_world_scene, storey_cut_world_scene,
        surfaces_world_scene, terrain_world_scene, top_down_world_scene, world_provider,
        world_texture,
    };
    use tilewright_render_world::{
        Anchor, Camera, Cutaway, GroundTile, HeightField, Projection, RetainedWorld, Stretch,
        TextureRef, WorldObject, WorldUpdate,
    };
    use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

    const GRASS: u64 = 101;
    const PILLAR: u64 = 103;
    const MEADOW: u64 = 105;

    /// Every texture of the corpus worlds.
    fn textures() -> WebTextures {
        let (store, provider) = (WebTextures::default(), world_provider().unwrap());
        for texture in (101..=106).map(world_texture) {
            let blob = provider
                .load(ResourceRequest {
                    id: texture.id,
                    revision: texture.revision,
                    digest: texture.digest,
                    maximum_bytes: 1 << 20,
                })
                .unwrap();
            let stored = store.insert(
                texture.id,
                texture.revision,
                texture.width,
                texture.height,
                &blob.bytes()[12..],
            );
            assert_eq!(stored, Ok(texture.digest));
        }
        store
    }

    fn reference(scene: &SceneBundle) -> FrameOutput {
        let viewport = scene.viewport();
        ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height))
            .unwrap()
            .render(RenderRequest {
                scene,
                resources: world_provider().unwrap(),
            })
            .unwrap()
    }

    /// Every third pixel each way, at a different start per row.
    fn pixels(width: u32, height: u32) -> impl Iterator<Item = [u32; 2]> {
        (0..height)
            .step_by(3)
            .flat_map(move |y| (y / 3 % 3..width).step_by(3).map(move |x| [x, y]))
    }

    fn id(plane: &FrameOutput, [x, y]: [u32; 2]) -> Option<SemanticId> {
        let id = plane.semantic_ids[(y * plane.width + x) as usize];
        (id != 0).then_some(SemanticId(id))
    }

    #[test]
    fn picks_are_the_semantic_plane() {
        let textures = textures();
        for scene in [
            iso_world_scene(192, 128).unwrap(),
            top_down_world_scene(96, 64).unwrap(),
            levels_world_scene(224, 160).unwrap(),
            terrain_world_scene(224, 192).unwrap(),
            surfaces_world_scene(288, 224).unwrap(),
            pictures_world_scene(256, 192).unwrap(),
            large_art_world_scene(320, 224).unwrap(),
            storey_cut_world_scene(256, 192).unwrap(),
            lit_world_scene(256, 192).unwrap(),
        ] {
            let frame = reference(&scene);
            for pixel in pixels(frame.width, frame.height) {
                let picked = pick(&scene, None, &textures, pixel).unwrap();
                let expected = Picked {
                    object: id(&frame, pixel),
                    ground: None,
                };
                assert_eq!(picked, expected, "{pixel:?}");
            }
            for outside in [[frame.width, 0], [0, frame.height], [u32::MAX, u32::MAX]] {
                let picked = pick(&scene, None, &textures, outside);
                assert_eq!(picked, Ok(Picked::default()));
            }
        }
    }

    fn object(id: u32, tile: [i64; 2], anchor: Anchor, texture: u64) -> WorldObject {
        WorldObject::new(SemanticId(id), tile, 1, anchor, world_texture(texture))
    }

    fn camera(projection: Projection, center: [f64; 2], zoom: f32) -> Camera {
        Camera {
            projection,
            center,
            zoom,
            width: 160,
            height: 120,
            sampling: Sampling::Nearest,
        }
    }

    #[test]
    fn a_road_over_water_is_found_where_it_shows() {
        let textures = textures();
        let isometric = Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        };
        let camera = camera(isometric, [1.5, 3.5], 1.0);
        let rises = [0, 8, 16, 24, 16, 8, 0];
        let mut update = WorldUpdate {
            stretch: Some(Stretch {
                cliff_threshold: Some(8),
                linked_corners: true,
                ..Stretch::default()
            }),
            ..WorldUpdate::default()
        };
        let road = HeightField {
            origin: [1, 0],
            width: 1,
            height: 7,
            heights: rises.map(Some).to_vec(),
        };
        update.surfaces.insert((0, 1), Some(road.into()));
        let water = (0..7).flat_map(|y| (0..3).map(move |x| ([x, y], 0)));
        let tiles: Vec<_> = water.chain((0..7).map(|y| ([1, y], 1))).collect();
        for (id, (tile, surface)) in (1..).zip(&tiles) {
            update.put(WorldObject {
                surface: *surface,
                ..object(id, *tile, Anchor::Ground, GRASS)
            });
        }
        let mut world = RetainedWorld::new(camera, SceneLimits::default());
        let scene = world.frame(update, camera, 0).unwrap();
        let plane = reference(&scene);
        let mut found = [0; 2];
        for pixel in pixels(160, 120) {
            let picked = pick(&scene, Some(&world), &textures, pixel).unwrap();
            let expected = id(&plane, pixel).map(|id| {
                let (tile, surface) = tiles[id.0 as usize - 1];
                found[usize::from(surface)] += 1;
                let level = 0;
                (
                    id,
                    GroundTile {
                        tile,
                        level,
                        surface,
                    },
                )
            });
            assert_eq!(picked.ground, expected, "{pixel:?}");
        }
        assert!(found.iter().all(|found| *found > 100), "{found:?}");
        // The middle of the road's highest tile, which the camera
        // is on, 24 up.
        let picked = pick(&scene, Some(&world), &textures, [80, 60 - 24]).unwrap();
        let ground = picked.ground.unwrap().1;
        assert_eq!((ground.tile, ground.surface), ([1, 3], 1));

        // Art with its foot to one side, on the way up: it is found where it
        // shows, and the ground behind it as before.
        let mut pillar = WorldObject {
            surface: 1,
            ..object(1_000, [1, 2], Anchor::Standing, PILLAR)
        };
        pillar.animation.frames[0].pivot = Some([4.0, 20.0]);
        let mut update = WorldUpdate::default();
        update.put(pillar);
        let bare = scene;
        let scene = world.frame(update, camera, 0).unwrap();
        let plane = reference(&scene);
        let mut found = 0;
        for pixel in pixels(160, 120) {
            let picked = pick(&scene, Some(&world), &textures, pixel).unwrap();
            assert_eq!(picked.object, id(&plane, pixel), "{pixel:?}");
            found += usize::from(picked.object == Some(SemanticId(1_000)));
            let before = pick(&bare, Some(&world), &textures, pixel).unwrap();
            assert_eq!(picked.ground, before.ground, "{pixel:?}");
        }
        assert!(found > 20, "{found}");
    }

    #[test]
    fn ground_is_found_behind_art_at_its_height() {
        let textures = textures();
        let isometric = Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        };
        let heights = [0, 0, 0, 0, 0, 12, 30, 0, 0, 14, 28, 0, 0, 0, 0, 0];
        let ground = |cover: bool| {
            let mut update = WorldUpdate {
                heights: Some(HeightField {
                    origin: [0, 0],
                    width: 4,
                    height: 4,
                    heights: heights.map(Some).to_vec(),
                }),
                ..WorldUpdate::default()
            };
            for (id, tile) in (1..).zip((0..4).flat_map(|y| (0..4).map(move |x| [x, y]))) {
                let mut tile = object(id, tile, Anchor::Ground, GRASS);
                // Ground need not be pickable to be found.
                tile.pickable = !cover;
                update.put(tile);
            }
            if cover {
                for (id, tile) in [(50, [1, 1]), (51, [2, 2]), (52, [0, 3])] {
                    update.put(object(id, tile, Anchor::Standing, PILLAR));
                }
            }
            update
        };
        let camera = camera(isometric, [2.0, 2.0], 1.0);
        let world = |cover| {
            let mut world = RetainedWorld::new(camera, SceneLimits::default());
            let scene = world.frame(ground(cover), camera, 0).unwrap();
            (world, scene)
        };
        let bare = reference(&world(false).1);
        let (mut world, scene) = world(true);
        let covered = reference(&scene);
        let (mut found, mut behind) = (0, 0);
        for pixel in pixels(160, 120) {
            let picked = pick(&scene, Some(&world), &textures, pixel).unwrap();
            assert_eq!(picked.object, id(&covered, pixel));
            let expected = id(&bare, pixel).map(|id| {
                let index = i64::from(id.0) - 1;
                let tile = [index % 4, index / 4];
                (
                    id,
                    GroundTile {
                        tile,
                        level: 0,
                        surface: 0,
                    },
                )
            });
            assert_eq!(picked.ground, expected, "{pixel:?}");
            found += u32::from(expected.is_some());
            behind += u32::from(expected.is_some() && picked.object.is_some());
        }
        assert!(found > 500 && behind > 50, "{found} {behind}");

        // Ground opened by a cutaway gives way to what lies under it.
        let mut roofed = WorldUpdate::default();
        let mut roof = object(60, [2, 2], Anchor::Ground, GRASS);
        roof.layer_rank = 2;
        roof.overhead = true;
        roofed.put(roof);
        let scene = world.frame(roofed, camera, 0).unwrap();
        let shut = |scene: &SceneBundle, world: &RetainedWorld| {
            pixels(160, 120)
                .filter_map(|pixel| pick(scene, Some(world), &textures, pixel).unwrap().ground)
                .filter(|(id, _)| id.0 == 60)
                .count()
        };
        assert!(shut(&scene, &world) > 0);
        let open = WorldUpdate {
            cutaway: Some(Some(Cutaway {
                tile: [2, 2],
                level: 0,
                opacity: 0.5,
            })),
            ..WorldUpdate::default()
        };
        let scene = world.frame(open, camera, 0).unwrap();
        assert_eq!(shut(&scene, &world), 0);
    }

    #[test]
    fn wide_ground_gives_the_tile_under_the_pixel() {
        let textures = textures();
        let single = world_texture(MEADOW);
        let limits = SceneLimits::default();
        // Odd sizes and these centres put tile edges on pixel centres.
        for (zoom, height, center, [width, height_px]) in [
            (1.0, 0, [1.25, 1.5], [160, 120]),
            (2.0, 7, [1.25, 1.5], [160, 120]),
            (0.75, -5, [1.25, 1.5], [160, 120]),
            (1.0, 0, [1.0, 1.0], [161, 121]),
            (2.0, 3, [1.5, 1.5], [161, 121]),
            (1.0, 0, [1.031_25, 1.5], [160, 120]),
            (1.1, 2, [1.017_1, 0.93], [161, 121]),
        ] {
            let camera = Camera {
                width,
                height: height_px,
                ..camera(Projection::TopDown { tile_size: 16 }, center, zoom)
            };
            let field = || {
                Some(HeightField {
                    origin: [-2, -1],
                    width: 6,
                    height: 5,
                    heights: vec![Some(height); 30],
                })
            };
            let mut wide = WorldUpdate {
                heights: field(),
                ..WorldUpdate::default()
            };
            let mut mat = object(1, [-2, -1], Anchor::Ground, MEADOW);
            mat.footprint = [6, 5];
            wide.put(mat);
            let mut tiles = WorldUpdate {
                heights: field(),
                stretch: Some(Stretch::default()),
                ..WorldUpdate::default()
            };
            for (id, tile) in (1..).zip((-1..4).flat_map(|y| (-2..4).map(move |x| [x, y]))) {
                tiles.put(object(id, tile, Anchor::Ground, MEADOW));
            }
            let mut world = RetainedWorld::new(camera, limits);
            let scene = world.frame(wide, camera, 0).unwrap();
            let mut split = RetainedWorld::new(camera, limits);
            let split = reference(&split.frame(tiles, camera, 0).unwrap());
            for pixel in pixels(width, height_px) {
                let picked = pick(&scene, Some(&world), &textures, pixel).unwrap();
                let expected = id(&split, pixel).map(|id| {
                    let index = i64::from(id.0) - 1;
                    [index % 6 - 2, index / 6 - 1]
                });
                let tile = picked.ground.map(|(_, ground)| ground.tile);
                assert_eq!(tile, expected, "{pixel:?} at {zoom}");
            }
            assert_eq!(world.ground_tile(SemanticId(9), [0, 0]), None);
        }
        // The texture must still be there.
        let TextureRef {
            id,
            revision,
            digest,
            ..
        } = single;
        let scene = top_down_world_scene(96, 64).unwrap();
        assert!(textures.remove(id, revision, digest));
        let codes: Vec<_> = pixels(96, 64)
            .filter_map(|pixel| pick(&scene, None, &textures, pixel).err())
            .map(|error| error.code)
            .collect();
        assert!(!codes.is_empty() && codes.iter().all(|code| *code == "unknown-texture"));
    }
}
