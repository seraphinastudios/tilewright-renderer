// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world whose floors cut off what stands under them.

use crate::world::{GRASS, PILLAR, SAND, STONE, compiled};
use crate::world_texture;
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_world::{
    Anchor, Camera, ContactShadow, GlowEffect, HeightField, Level, ObjectFace, Projection,
    RetainedWorld, TextureRef, WorldObject, WorldView,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// A house with an upper floor and a deck beside it. Under them stand tall
/// pillars, one glowing, one turned and one half outside, and a block.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn storey_cut_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&storey_cut_world_view(width, height))
}

pub(crate) fn storey_cut_world_view(width: u32, height: u32) -> WorldView {
    let ground = |id, tile, texture| {
        WorldObject::new(
            SemanticId(id),
            tile,
            1,
            Anchor::Ground,
            world_texture(texture),
        )
    };
    let pillar = |id, tile, scale| WorldObject {
        scale,
        ..WorldObject::new(
            SemanticId(id),
            tile,
            3,
            Anchor::Standing,
            world_texture(PILLAR),
        )
    };
    let lawn = (0..7).flat_map(|y| (0..7).map(move |x| [x, y]));
    let floor = (1..4).flat_map(|y| (1..4).map(move |x| [x, y]));
    let mut objects: Vec<_> = (1..)
        .zip(lawn)
        .map(|(id, tile)| ground(id, tile, GRASS))
        .collect();
    objects.extend((101..).zip(floor).map(|(id, tile)| WorldObject {
        level: 1,
        ..ground(id, tile, SAND)
    }));
    objects.extend((201..).zip(1..4).map(|(id, y)| WorldObject {
        surface: 1,
        ..ground(id, [5, y], SAND)
    }));
    objects.extend([
        WorldObject {
            glow: Some(GlowEffect {
                color: [1.0, 0.75, 0.25, 0.5],
                radius_px: 6.0,
                pulse_millis: 0,
            }),
            contact: Some(ContactShadow {
                radius: 0.5,
                strength: 0.75,
            }),
            ..pillar(301, [3, 3], [1.0, 2.0])
        },
        WorldObject {
            rotation_degrees: 15.0,
            ..pillar(302, [2, 3], [2.0, 2.0])
        },
        WorldObject {
            footprint: [2, 2],
            ..pillar(303, [3, 1], [4.0, 2.0])
        },
        pillar(304, [5, 2], [1.0, 1.0]),
        WorldObject {
            level: 1,
            ..pillar(305, [2, 2], [1.0, 1.0])
        },
        pillar(306, [5, 5], [1.0, 2.0]),
        WorldObject {
            faces: block(world_texture(STONE), 52.0),
            ..pillar(307, [1, 3], [1.0, 1.0])
        },
    ]);
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.5, 3.0],
        zoom: 1.0,
        width,
        height,
        sampling: Sampling::Nearest,
    };
    let deck = HeightField {
        origin: [5, 1],
        width: 1,
        height: 3,
        heights: vec![Some(30); 3],
    };
    let storey = Level {
        elevation: 40,
        heights: HeightField::empty(),
    };
    WorldView {
        revision: 1,
        clear_color: [0.05, 0.05, 0.08, 1.0],
        ground_layer_ranks: 2,
        cut_at_floors: true,
        surfaces: BTreeMap::from([((0, 1), Arc::new(deck))]),
        levels: BTreeMap::from([(1, Arc::new(storey))]),
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

/// A block over a whole tile: its two sides towards the viewer and its top.
fn block(texture: TextureRef, height: f32) -> Vec<ObjectFace> {
    let face = |corners| ObjectFace {
        texture,
        rect: None,
        corners,
        uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        normals: [[0.0; 3]; 4],
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: [0, 0],
        wall_top: None,
    };
    vec![
        face([
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, height],
            [0.0, 1.0, height],
        ]),
        face([
            [1.0, 1.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 0.0, height],
            [1.0, 1.0, height],
        ]),
        face([
            [0.0, 0.0, height],
            [1.0, 0.0, height],
            [1.0, 1.0, height],
            [0.0, 1.0, height],
        ]),
    ]
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
mod tests {
    use super::block;
    use crate::ground_picture_tests::with_pictures;
    use crate::world::GRASS;
    use crate::{
        FakeResourceProvider, ReferenceRenderer, offscreen_target, texture_envelope,
        world_provider, world_texture,
    };
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_world::{
        Anchor, Camera, CornerRule, HeightField, Level, Lighting, Projection, RetainedWorld, Sky,
        SkyLight, Stretch, TextureRef, Wall, WallField, WallTop, WorldObject, WorldView, compile,
    };
    use tilewright_scene::{ResourceId, Sampling, SceneLimits, SemanticId};

    const ART: u32 = 900;
    const STOREY: i32 = 50;

    fn render(view: &WorldView, resources: &Arc<FakeResourceProvider>) -> FrameOutput {
        let scene = compile(view, SceneLimits::default()).unwrap();
        ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: resources.clone(),
            })
            .unwrap()
    }

    /// One solid picture beside the corpus's own.
    fn solid(width: u32, height: u32) -> (TextureRef, Arc<FakeResourceProvider>) {
        let pixels = vec![[200, 90, 40, 255]; (width * height) as usize];
        picture(width, height, &pixels)
    }

    /// The same with a colour of its own for each texel.
    fn noisy(width: u32, height: u32) -> (TextureRef, Arc<FakeResourceProvider>) {
        let texel = |index: u32| {
            let [_, blue, green, red] = index.wrapping_mul(0x9e37_79b1).to_be_bytes();
            [red, green, blue, 255]
        };
        let pixels: Vec<_> = (0..width * height).map(texel).collect();
        picture(width, height, &pixels)
    }

    fn picture(
        width: u32,
        height: u32,
        pixels: &[[u8; 4]],
    ) -> (TextureRef, Arc<FakeResourceProvider>) {
        let (bytes, digest) = texture_envelope(width, height, pixels);
        let resources = world_provider().unwrap();
        resources.insert(ResourceId(900), 1, bytes).unwrap();
        let texture = TextureRef {
            id: ResourceId(900),
            revision: 1,
            digest,
            width,
            height,
        };
        (texture, resources)
    }

    /// Floors of level 1 on `tiles`, over nothing but a bright background.
    fn floors(tiles: &[[i64; 2]], zoom: f32, center: [f64; 2]) -> WorldView {
        let camera = Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center,
            zoom,
            // Odd, so that strips would end in the middle of pixels.
            width: 421,
            height: 421,
            sampling: Sampling::Nearest,
        };
        let mut view = RetainedWorld::new(camera, SceneLimits::default()).view();
        view.revision = 1;
        view.clear_color = [1.0, 0.0, 1.0, 1.0];
        view.ground_layer_ranks = 2;
        view.cut_at_floors = true;
        let level = Level {
            elevation: STOREY,
            heights: HeightField::empty(),
        };
        view.levels.insert(1, Arc::new(level));
        view.objects = (1..)
            .zip(tiles)
            .map(|(id, tile)| WorldObject {
                level: 1,
                ..WorldObject::new(
                    SemanticId(id),
                    *tile,
                    1,
                    Anchor::Ground,
                    world_texture(GRASS),
                )
            })
            .collect();
        view
    }

    /// The same floors with art of their own, which ends in steps, and with
    /// parts of a picture, cut exactly to their tiles.
    fn either(view: WorldView) -> [WorldView; 2] {
        let pictured = with_pictures(view.clone());
        [view, pictured]
    }

    /// Asserts that `art` shows under the floors right up to their edge and
    /// nowhere above it, and that it hides no pixel of them.
    fn ends_at_the_floor(
        view: &WorldView,
        art: &WorldObject,
        resources: &Arc<FakeResourceProvider>,
        case: &str,
    ) {
        let floors = render(view, resources);
        let mut scene = view.clone();
        scene.objects.push(art.clone());
        let both = render(&scene, resources);
        scene.objects = vec![art.clone()];
        let alone = render(&scene, resources);
        scene.objects = view.objects.clone();
        scene.objects.push(art.clone());
        scene.cut_at_floors = false;
        let before = render(&scene, resources);
        let (width, height) = (view.camera.width as usize, view.camera.height as usize);
        let count = |frame: &FrameOutput| {
            let ids = frame.semantic_ids.iter();
            ids.filter(|id| **id == ART).count()
        };
        assert!(count(&both) > 100, "{case}: nothing shows");
        assert!(count(&before) > count(&both), "{case}: nothing is cut");
        for x in 0..width {
            let column = (0..height).map(|y| y * width + x);
            let lowest = column.clone().rfind(|at| floors.semantic_ids[*at] != 0);
            let Some(lowest) = lowest else { continue };
            for at in column {
                let place = [x, at / width];
                let floor = floors.semantic_ids[at];
                let expected = if floor != 0 {
                    floor
                } else if at > lowest {
                    alone.semantic_ids[at]
                } else {
                    0
                };
                assert_eq!(both.semantic_ids[at], expected, "{case}: {place:?}");
                let same = if floor != 0 { &floors } else { &alone };
                if expected != 0 {
                    let color = |frame: &FrameOutput| frame.rgba8[at * 4..at * 4 + 4].to_vec();
                    assert_eq!(color(&both), color(same), "{case}: colour at {place:?}");
                }
            }
        }
    }

    const ZOOMS: [f32; 5] = [1.0, 1.5, 2.0, 3.0, 0.75];

    /// Floors behind tile (3, 3) and to both sides of it.
    fn hall() -> Vec<[i64; 2]> {
        let tiles = (0..7).flat_map(|y| (0..7).map(move |x| [x, y]));
        tiles.filter(|[x, y]| x + y <= 6).collect()
    }

    #[test]
    fn art_goes_on_right_up_to_the_floor_above_it() {
        let tile = [3, 3];
        for zoom in ZOOMS {
            for center in [[3.0, 3.0], [3.3, 2.9]] {
                for around in [vec![tile], hall()] {
                    let views = either(floors(&around, zoom, center));
                    for (width, height) in [(26, 96), (48, 74), (16, 90), (110, 90)] {
                        if width > 48 && around.len() == 1 {
                            continue;
                        }
                        let (texture, resources) = solid(width, height);
                        let art =
                            WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture);
                        let case = format!("{width}x{height} {zoom} {center:?} {}", around.len());
                        for view in &views {
                            ends_at_the_floor(view, &art, &resources, &case);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn shapes_go_on_right_up_to_the_floor_above_them() {
        let tile = [3, 3];
        let (texture, resources) = solid(48, 48);
        for zoom in ZOOMS {
            for center in [[3.0, 3.0], [3.3, 2.9]] {
                for around in [vec![tile], hall()] {
                    let views = either(floors(&around, zoom, center));
                    for height in [50.0, 80.0] {
                        let art = WorldObject {
                            faces: block(texture, height),
                            ..WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture)
                        };
                        let case = format!("{height} {zoom} {center:?} {}", around.len());
                        for view in &views {
                            ends_at_the_floor(view, &art, &resources, &case);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_top_of_a_wall_keeps_its_light_where_a_floor_cuts_it() {
        let (texture, resources) = solid(48, 48);
        let wall = Wall {
            sides: [255; 4],
            ..Wall::default()
        };
        // A solid floor, and one that lets half of the light through.
        for (floor, zoom) in [(255, 1.0), (128, 1.5), (0, 2.0)] {
            // From the front corner to the back: level and sloping, up to its
            // storey's top, within it and through it.
            for [front, back] in [[50.0, 50.0], [30.0, 30.0], [10.0, 45.0], [20.0, 80.0]] {
                let mut view = floors(&hall(), zoom, [3.0, 3.0]);
                view.lighting = Some(Lighting {
                    ambient: [0.3; 3],
                    tile_height: 36.0,
                    ..Lighting::default()
                });
                let mut sky = Sky::default();
                sky.lights[0] = Some(SkyLight::new([1.0, 0.5, 0.3], [1.0; 3]));
                view.sky = Some(sky);
                let field = |tile| WallField {
                    origin: [0, 0],
                    width: 7,
                    height: 7,
                    tiles: vec![tile; 49],
                };
                let above = Wall {
                    floor,
                    ..Wall::default()
                };
                view.walls = [(0, Arc::new(field(wall))), (1, Arc::new(field(above)))].into();
                let mut faces = block(texture, front);
                let middle = f32::midpoint(front, back);
                for (corner, height) in faces[2]
                    .corners
                    .iter_mut()
                    .zip([back, middle, front, middle])
                {
                    corner[2] = height;
                }
                let pictures = [true, false].map(|wall_top| {
                    let mut faces = faces.clone();
                    faces[2].wall_top = wall_top.then_some(WallTop::South);
                    view.objects.truncate(hall().len());
                    view.objects.push(WorldObject {
                        faces,
                        ..WorldObject::new(SemanticId(ART), [3, 3], 3, Anchor::Standing, texture)
                    });
                    [true, false].map(|cut| {
                        view.cut_at_floors = cut;
                        render(&view, &resources)
                    })
                });
                let case = format!("floor {floor}, {front} to {back}");
                let [[marked, whole], [plain, _]] = &pictures;
                assert_eq!(marked.semantic_ids, plain.semantic_ids, "{case}");
                assert_ne!(
                    marked.semantic_ids, whole.semantic_ids,
                    "{case}: nothing is cut"
                );
                let shown =
                    (0..marked.semantic_ids.len()).filter(|at| marked.semantic_ids[*at] == ART);
                let mut differs = 0;
                for at in shown {
                    let color = |frame: &FrameOutput| frame.rgba8[at * 4..at * 4 + 4].to_vec();
                    for (cut, whole) in color(marked).into_iter().zip(color(whole)) {
                        assert!(
                            cut.abs_diff(whole) <= 1,
                            "{case}: {cut} for {whole} at {at}"
                        );
                    }
                    differs += usize::from(color(marked) != color(plain));
                }
                // The mark counts for a face that ends within its storey, unless a
                // solid floor leaves it the light on the ground.
                assert_eq!(
                    differs > 0,
                    floor < 255 && back <= 50.0,
                    "{case}: {differs}"
                );
            }
        }
    }

    #[test]
    fn large_art_goes_on_right_up_to_every_floor_above_it() {
        for zoom in ZOOMS {
            // As wide as the footprint, to both sides of its front corner.
            for (footprint, aside) in [([2, 2], 0.0), ([3, 1], -24.0), ([1, 3], 24.0)] {
                let (texture, resources) = solid(96, 120);
                let [x, y] = footprint.map(i64::from);
                let art = WorldObject {
                    footprint,
                    offset_px: [aside, 0.0],
                    ..WorldObject::new(
                        SemanticId(ART),
                        [4 - x, 4 - y],
                        3,
                        Anchor::Standing,
                        texture,
                    )
                };
                // No floor lies before its rear tiles: it draws after those.
                let mut tiles = hall();
                tiles.retain(|[x, y]| *x <= 3 && *y <= 3);
                for view in either(floors(&tiles, zoom, [3.0, 3.0])) {
                    ends_at_the_floor(&view, &art, &resources, &format!("{footprint:?} {zoom}"));
                }
            }
        }
    }

    #[test]
    fn art_goes_on_right_up_to_a_floor_that_bends() {
        let (texture, resources) = solid(48, 100);
        for zoom in ZOOMS {
            let mut view = floors(&hall(), zoom, [3.0, 3.0]);
            view.stretch = Stretch {
                rule: CornerRule::Max,
                cliff_threshold: Some(8),
                linked_corners: true,
                ..Stretch::default()
            };
            let heights = (0..7).flat_map(|y| (0..7).map(move |x| Some(4 * ((x * 2 + y) % 3))));
            let level = Level {
                elevation: STOREY,
                heights: HeightField {
                    origin: [0, 0],
                    width: 7,
                    height: 7,
                    heights: heights.collect(),
                },
            };
            view.levels.insert(1, Arc::new(level));
            let views = either(view);
            for tile in [[3, 3], [4, 2], [2, 4]] {
                let art = WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture);
                for view in &views {
                    ends_at_the_floor(view, &art, &resources, &format!("{tile:?} {zoom}"));
                }
            }
        }
    }

    #[test]
    fn cut_art_keeps_its_texels_while_the_camera_moves() {
        let tile = [3, 3];
        let (width, height) = (48_u32, 110);
        let (texture, resources) = noisy(width, height);
        let art = WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture);
        for zoom in [1.25_f32, 1.5] {
            // The lowest rows, below the floor, from the art's own corner.
            let rows = |step: u32, cut: bool| {
                let center = [3.3 + f64::from(step) * 0.0037, 2.9];
                let mut view = floors(&[tile], zoom, center);
                view.cut_at_floors = cut;
                view.objects.push(art.clone());
                let frame = render(&view, &resources);
                let size = view.camera.width as usize;
                let own = |at: &usize| frame.semantic_ids[*at] == ART;
                let last = (0..size * size).rfind(own).unwrap() / size;
                let first = last - (24.0 * zoom) as usize;
                let row = first * size..(last + 1) * size;
                let left = row.clone().filter(own).map(|at| at % size).min().unwrap();
                let texels = row.filter(own).map(|at| {
                    let color: [u8; 4] = frame.rgba8[at * 4..at * 4 + 4].try_into().unwrap();
                    ([at % size - left, at / size - first], color)
                });
                texels.collect::<Vec<_>>()
            };
            let first = rows(0, true);
            for step in 1..60 {
                assert!(rows(step, true) == first, "zoom {zoom}, step {step}");
            }
            if zoom > 1.25 {
                assert!(first == rows(0, false), "another texel at {zoom}");
            }
        }
    }

    /// Asserts that `rear` shows nowhere where `front` shows without it.
    fn covers(view: &WorldView, [front, rear]: [&WorldObject; 2], case: &str) {
        let (_, resources) = solid(48, 120);
        let mut view = view.clone();
        view.objects.push(front.clone());
        let alone = render(&view, &resources);
        view.objects.push(rear.clone());
        let both = render(&view, &resources);
        let shows = |frame: &FrameOutput, id: SemanticId| {
            let ids = frame.semantic_ids.iter();
            ids.map(|own| *own == id.0).collect::<Vec<_>>()
        };
        let front = shows(&alone, front.semantic_id);
        let rear = shows(&both, rear.semantic_id);
        assert!(front.iter().any(|shown| *shown), "{case}");
        let over = front
            .iter()
            .zip(rear)
            .filter(|(front, rear)| **front && *rear);
        assert_eq!(over.count(), 0, "{case}");
    }

    #[test]
    fn last_pixels_keep_the_order_of_their_objects() {
        let (texture, _) = solid(48, 120);
        let standing = |id: u32, tile: [i64; 2], rank: u16| {
            WorldObject::new(SemanticId(id), tile, rank, Anchor::Standing, texture)
        };
        let deck = |view: &mut WorldView, tiles: &[[i64; 2]], height: i32| {
            let heights = (0..49).map(|index| {
                let tile = [index % 7, index / 7];
                tiles.contains(&tile).then_some(height)
            });
            let field = HeightField {
                origin: [0, 0],
                width: 7,
                height: 7,
                heights: heights.collect(),
            };
            view.surfaces.insert((0, 1), Arc::new(field));
            for (id, tile) in (100..).zip(tiles) {
                view.objects.push(WorldObject {
                    surface: 1,
                    ..WorldObject::new(
                        SemanticId(id),
                        *tile,
                        1,
                        Anchor::Ground,
                        world_texture(GRASS),
                    )
                });
            }
        };
        let square = [[2, 2], [3, 2], [2, 3], [3, 3]];
        for zoom in [1.0, 2.0, 3.0] {
            for [front, rear] in [[50, 60], [60, 50]] {
                let case = |name: &str| format!("{name}, zoom {zoom}, front {front}");
                let level = floors(&hall(), zoom, [3.0, 3.0]);
                let mut low = floors(&[], zoom, [3.0, 3.0]);
                deck(&mut low, &square, 34);
                for (name, view) in [("floor", &level), ("deck", &low)] {
                    // One tile, two ranks.
                    let pair = [standing(front, [3, 3], 4), standing(rear, [3, 3], 3)];
                    covers(view, [&pair[0], &pair[1]], &case(name));
                    // Art of two tiles over art on its rear one.
                    let mut wide = standing(front, [2, 3], 3);
                    wide.footprint = [2, 1];
                    let behind = standing(rear, [2, 3], 3);
                    covers(view, [&wide, &behind], &case(&format!("wide, {name}")));
                    // One diagonal behind.
                    let pair = [standing(front, [3, 3], 3), standing(rear, [3, 2], 3)];
                    covers(
                        view,
                        [&pair[0], &pair[1]],
                        &case(&format!("behind, {name}")),
                    );
                }
                // The deck is too faint to cut, the floor above it cuts.
                let mut faint = floors(&hall(), zoom, [3.0, 3.0]);
                deck(&mut faint, &square, 34);
                for object in &mut faint.objects {
                    object.alpha = if object.surface == 1 { 0.3 } else { 1.0 };
                }
                let pair = [standing(front, [3, 3], 3), standing(rear, [3, 2], 3)];
                covers(&faint, [&pair[0], &pair[1]], &case("faint deck"));
                // A floor two levels up, and art of the one between behind.
                let mut hall = floors(&[[3, 2], [2, 2]], zoom, [3.0, 3.0]);
                for (level, elevation) in [(1, 40), (2, 80)] {
                    let storey = Level {
                        elevation,
                        heights: HeightField::empty(),
                    };
                    hall.levels.insert(level, Arc::new(storey));
                }
                for (id, tile) in (200..).zip(square) {
                    let template = hall.objects[0].clone();
                    hall.objects.push(WorldObject {
                        semantic_id: SemanticId(id),
                        tile,
                        level: 2,
                        ..template
                    });
                }
                let gallery = WorldObject {
                    level: 1,
                    ..standing(rear, [3, 2], 3)
                };
                let pillar = standing(front, [3, 3], 3);
                covers(&hall, [&pillar, &gallery], &case("level between"));
                for object in &mut hall.objects {
                    if object.level == 2 {
                        object.anchor = Anchor::Standing;
                        object.overhead = true;
                    }
                }
                covers(&hall, [&pillar, &gallery], &case("roof two levels up"));
            }
        }
    }

    #[test]
    fn last_pixels_of_large_art_keep_their_order_under_a_roof_levels_up() {
        let (texture, _) = solid(48, 120);
        for zoom in [1.0, 2.0] {
            for overhead in [false, true] {
                let mut hall = floors(&[[2, 2], [3, 2], [2, 3], [3, 3]], zoom, [3.0, 3.0]);
                for (level, elevation) in [(1, 40), (2, 80)] {
                    let storey = Level {
                        elevation,
                        heights: HeightField::empty(),
                    };
                    hall.levels.insert(level, Arc::new(storey));
                }
                for object in &mut hall.objects {
                    object.level = 2;
                    if overhead {
                        object.anchor = Anchor::Standing;
                        object.overhead = true;
                    }
                }
                let standing = |id: u32, tile: [i64; 2]| {
                    WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, texture)
                };
                let pillar = WorldObject {
                    footprint: [2, 2],
                    scale: [2.0, 1.2],
                    ..standing(ART, [2, 2])
                };
                for tile in [[3, 1], [1, 3], [2, 1]] {
                    let gallery = WorldObject {
                        level: 1,
                        ..standing(60, tile)
                    };
                    let case = format!("zoom {zoom}, overhead {overhead}, {tile:?}");
                    covers(&hall, [&pillar, &gallery], &case);
                }
            }
        }
    }

    #[test]
    fn last_pixels_under_an_overhead_tile_leave_the_floor_beside_it() {
        let (texture, resources) = solid(48, 120);
        for zoom in ZOOMS {
            let mut view = floors(&hall(), zoom, [3.0, 3.0]);
            for object in &mut view.objects {
                if object.tile == [3, 3] {
                    object.anchor = Anchor::Standing;
                    object.overhead = true;
                }
            }
            let floors = render(&view, &resources);
            // Twice as wide as its tile.
            let mut wide = WorldObject::new(SemanticId(ART), [3, 3], 3, Anchor::Standing, texture);
            wide.scale = [2.0, 1.0];
            view.objects.push(wide);
            let both = render(&view, &resources);
            assert!(both.semantic_ids.contains(&ART), "zoom {zoom}");
            let ids = floors.semantic_ids.iter().zip(&both.semantic_ids);
            let over = ids.filter(|(floor, both)| **floor != 0 && **both == ART);
            assert_eq!(over.count(), 0, "zoom {zoom}");
        }
    }
}
