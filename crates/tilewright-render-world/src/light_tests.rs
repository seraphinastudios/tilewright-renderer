// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use super::{
    AmbientField, Anchor, Camera, Cap, Error, Flicker, FogField, HeightField, Level, Light,
    Lighting, MAXIMUM_LEVELS, MAXIMUM_LIGHTS, Material, ObjectFace, Projection, RetainedWorld,
    RockKind, RockShape, RockTile, Shadow, Shape, ShapeArt, ShapePlace, Side, Sky, SkyLight,
    Stretch, TextureRef, Visibility, Wall, WallField, WallShape, WallSide, WorldObject,
    WorldUpdate, WorldView, compile, shape_faces,
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_scene::{
    Digest256, LIGHT_STEPS, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId,
};

pub(crate) const SIDE: i64 = 12;
pub(crate) const OPAQUE: u8 = u8::MAX;

/// Flat ground from above, tile (0, 0) at the view's corner, in the dark.
pub(crate) fn dark() -> WorldView {
    let side = u32::try_from(SIDE).unwrap();
    WorldView {
        revision: 1,
        clock_millis: 0,
        camera: Camera {
            projection: Projection::TopDown { tile_size: 16 },
            center: [6.0, 6.0],
            zoom: 1.0,
            width: side * 16,
            height: side * 16,
            sampling: Sampling::Nearest,
        },
        clear_color: [0.0, 0.0, 0.0, 1.0],
        heights: HeightField::empty(),
        stretch: Stretch::default(),
        ground_layer_ranks: 2,
        levels: BTreeMap::new(),
        surfaces: BTreeMap::new(),
        cutaway: None,
        fog: BTreeMap::new(),
        fog_style: crate::FogStyle::default(),
        slope_light: crate::SlopeLight::default(),
        sky: None,
        bloom: None,
        grade: None,
        round_fog: None,
        lighting: Some(Lighting {
            ambient: [0.0; 3],
            maximum: 2.0,
            ..Lighting::default()
        }),
        lights: BTreeMap::new(),
        walls: BTreeMap::new(),
        ambient: BTreeMap::new(),
        objects: (0..SIDE * SIDE)
            .map(|index| {
                WorldObject::new(
                    SemanticId(u32::try_from(index + 1).unwrap()),
                    [index % SIDE, index / SIDE],
                    1,
                    Anchor::Ground,
                    texture(16, 16),
                )
            })
            .collect(),
    }
}

pub(crate) fn texture(width: u32, height: u32) -> TextureRef {
    TextureRef {
        id: ResourceId(1),
        revision: 1,
        digest: Digest256([7; 32]),
        width,
        height,
    }
}

/// The light and objects of a view, for a kept world.
pub(crate) fn changes(view: &WorldView) -> WorldUpdate {
    let mut update = WorldUpdate {
        lighting: Some(view.lighting),
        stretch: Some(view.stretch),
        ground_layer_ranks: Some(view.ground_layer_ranks),
        clear_color: Some(view.clear_color),
        ..WorldUpdate::default()
    };
    for object in &view.objects {
        update.put(object.clone());
    }
    update
}

fn with_light(light: Light) -> WorldView {
    let mut view = dark();
    view.lights.insert(1, light);
    view
}

pub(crate) fn walls(tiles: &[([i64; 2], Wall)]) -> BTreeMap<i16, Arc<WallField>> {
    let side = u32::try_from(SIDE).unwrap();
    let mut field = vec![Wall::default(); usize::try_from(SIDE * SIDE).unwrap()];
    for ([x, y], wall) in tiles {
        field[usize::try_from(y * SIDE + x).unwrap()] = *wall;
    }
    BTreeMap::from([(
        0,
        Arc::new(WallField {
            origin: [0, 0],
            width: side,
            height: side,
            tiles: field,
        }),
    )])
}

/// Adds level 1, 2 tiles up at a `tile_height` of 16, with ground and an
/// opaque floor on some tiles.
pub(crate) fn add_storey(view: &mut WorldView, there: impl Fn([i64; 2]) -> bool) {
    let level = Level {
        elevation: 32,
        heights: HeightField::empty(),
    };
    view.levels.insert(1, Arc::new(level));
    let tiles: Vec<[i64; 2]> = (0..SIDE * SIDE)
        .map(|index| [index % SIDE, index / SIDE])
        .filter(|tile| there(*tile))
        .collect();
    let floor = Wall {
        floor: OPAQUE,
        ..Wall::default()
    };
    let field: Vec<_> = tiles.iter().map(|tile| (*tile, floor)).collect();
    let field = walls(&field).remove(&0).unwrap();
    view.walls.insert(1, field);
    view.objects.extend(tiles.into_iter().map(|[x, y]| {
        let id = SemanticId(u32::try_from(1_000 + y * SIDE + x).unwrap());
        WorldObject {
            level: 1,
            ..WorldObject::new(id, [x, y], 1, Anchor::Ground, texture(16, 16))
        }
    }));
    view.lighting.as_mut().unwrap().tile_height = 16.0;
}

/// As [`sample`], on level 1's ground.
pub(crate) fn upstairs(scene: &SceneBundle, tile: [i64; 2], at: [u32; 2], plane: usize) -> f32 {
    ground(scene, 1_000 + tile[1] * SIDE + tile[0], at, plane)[0]
}

fn solid() -> Wall {
    Wall {
        body: OPAQUE,
        sides: [0; 4],
        floor: 0,
    }
}

pub(crate) fn scene(view: &WorldView) -> SceneBundle {
    compile(view, SceneLimits::default()).unwrap()
}

/// The light at sample (`x`, `y`) of a ground tile, on a plane: 0 the
/// ground's and 1 the raised one's.
pub(crate) fn sample(scene: &SceneBundle, tile: [i64; 2], at: [u32; 2], plane: usize) -> [f32; 4] {
    ground(scene, tile[1] * SIDE + tile[0] + 1, at, plane)
}

fn ground(scene: &SceneBundle, id: i64, [x, y]: [u32; 2], plane: usize) -> [f32; 4] {
    let id = u32::try_from(id).unwrap();
    let quad = scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == SemanticId(id))
        .unwrap();
    let light = quad.light.unwrap();
    let field = scene.light().unwrap();
    let [width, height] = field.size().map(|side| side * field.steps());
    let column = u32::from(light.tiles[0]) * field.steps() + x;
    let row = u32::from(light.tiles[1]) * field.steps() + y;
    let layer = u32::from(light.level) * 2 + u32::try_from(plane).unwrap();
    let index = (layer * height + row) * width + column;
    field.samples()[index as usize].map(|value| f32::from(value) / LIGHT_STEPS)
}

pub(crate) fn near(value: f32, expected: f32) {
    assert!((value - expected).abs() < 1e-3, "{value} is not {expected}");
}

#[test]
fn unlit_worlds_carry_no_light() {
    let mut view = with_light(Light::new([6.0, 6.0], 4.0, [1.0; 3]));
    view.lighting = None;
    let scene = scene(&view);
    assert!(scene.light().is_none());
    assert!(scene.quads().iter().all(|quad| quad.light.is_none()));
}

#[test]
fn full_ambient_light_shows_art_as_it_was_drawn() {
    let mut view = dark();
    view.lighting = Some(Lighting::default());
    let scene = scene(&view);
    let field = scene.light().unwrap();
    let full = [32_767, 32_767, 32_767, 0];
    assert!(field.samples().iter().all(|sample| *sample == full));
}

#[test]
fn lights_fall_off_smoothly_and_add_up_as_light() {
    let mut view = with_light(Light::new([6.0, 6.0], 4.0, [0.5; 3]));
    let alone = scene(&view);
    near(sample(&alone, [6, 6], [0, 0], 0)[0], 0.5);
    // Two tiles out of four the light is (1 − ¼)² as strong, and art shows
    // the square root of light.
    near(sample(&alone, [8, 6], [0, 0], 0)[0], 0.5 * 0.75);
    assert_eq!(sample(&alone, [10, 6], [0, 0], 0)[0], 0.0);
    // Neighbours agree at the corner they share.
    assert_eq!(
        sample(&alone, [7, 6], [3, 0], 0),
        sample(&alone, [8, 6], [0, 0], 0)
    );
    view.lights.insert(2, view.lights[&1]);
    near(sample(&scene(&view), [6, 6], [0, 0], 0)[0], 0.5_f32.sqrt());
    // High above the ground half of a light is gone, but no ambient light.
    near(sample(&alone, [6, 6], [0, 0], 1)[0], 0.5 * 0.5_f32.sqrt());
}

#[test]
fn bright_light_keeps_its_hue() {
    let mut view = with_light(Light::new([6.0, 6.0], 4.0, [4.0, 2.0, 1.0]));
    view.lighting = Some(Lighting {
        ambient: [0.0; 3],
        maximum: 1.0,
        ..Lighting::default()
    });
    let [red, green, blue, _] = sample(&scene(&view), [6, 6], [0, 0], 0);
    near(red, 1.0);
    near(green, 0.5);
    near(blue, 0.25);
}

#[test]
fn walls_stop_light_and_soft_sources_soften_their_shadows() {
    let light = Light {
        softness: 0.0,
        ..Light::new([2.5, 6.5], 9.0, [1.0; 3])
    };
    let mut view = with_light(light);
    let open = sample(&scene(&view), [8, 6], [1, 1], 0)[0];
    // A thin wall on either tile's side of the line stops all of it.
    for (tile, side) in [([5, 6], 1), ([6, 6], 3)] {
        let mut wall = Wall::default();
        wall.sides[side] = OPAQUE;
        view.walls = walls(&[(tile, wall)]);
        let shadow = scene(&view);
        assert_eq!(sample(&shadow, [8, 6], [1, 1], 0)[0], 0.0);
        // Its light stays on its own side, right up to the wall.
        assert!(sample(&shadow, [5, 6], [3, 1], 0)[0] > 0.5);
        assert_eq!(sample(&shadow, [6, 6], [0, 1], 0)[0], 0.0);
    }
    // Half of the light passes a half-clear tile.
    let half = Wall {
        body: 128,
        sides: [0; 4],
        floor: 0,
    };
    view.walls = walls(&[([5, 6], half)]);
    let dimmed = sample(&scene(&view), [8, 6], [1, 1], 0)[0];
    near(dimmed, open * (127.0_f32 / 255.0).sqrt());
    // Across a hard shadow's edge light is all or nothing; a wide source
    // leaves parts between.
    let levels = |softness: f32, view: &mut WorldView| {
        view.walls = walls(&[([5, 6], solid())]);
        view.lights.get_mut(&1).unwrap().softness = softness;
        let mut clear = view.clone();
        clear.walls.clear();
        let (shadow, clear) = (scene(view), scene(&clear));
        (0..48_u32)
            .filter(|row| {
                let (tile, y) = ([9, i64::from(row / 4)], row % 4);
                let lit = sample(&shadow, tile, [0, y], 0)[0];
                lit > 0.0 && lit < 0.98 * sample(&clear, tile, [0, y], 0)[0]
            })
            .count()
    };
    assert_eq!(levels(0.0, &mut view), 0);
    assert!(levels(0.8, &mut view) > 3);
}

#[test]
fn solid_tiles_show_the_light_on_their_front() {
    // A row of rock with a light in front of it, then one behind it.
    let rock: Vec<_> = (0..SIDE).map(|x| ([x, 6], solid())).collect();
    let mut view = with_light(Light::new([6.5, 8.5], 5.0, [1.0; 3]));
    view.walls = walls(&rock);
    let front = scene(&view);
    for x in 0..4 {
        assert_eq!(
            sample(&front, [6, 6], [x, 0], 0),
            sample(&front, [6, 7], [x, 0], 0)
        );
    }
    // It runs on from tile to tile.
    assert_eq!(
        sample(&front, [6, 6], [3, 2], 0),
        sample(&front, [7, 6], [0, 2], 0)
    );
    assert_eq!(sample(&front, [6, 5], [1, 1], 0)[0], 0.0);
    view.lights.get_mut(&1).unwrap().position = [6.5, 3.5];
    assert_eq!(sample(&scene(&view), [6, 6], [1, 1], 0)[0], 0.0);
}

#[test]
fn ambient_shares_blend_between_open_tiles_only() {
    let mut view = dark();
    view.lighting = Some(Lighting::default());
    let mut tiles = vec![[255; 3]; usize::try_from(SIDE * SIDE).unwrap()];
    for y in 0..SIDE {
        for x in 6..SIDE {
            tiles[usize::try_from(y * SIDE + x).unwrap()] = [51; 3];
        }
    }
    let side = u32::try_from(SIDE).unwrap();
    view.ambient.insert(
        0,
        Arc::new(AmbientField {
            origin: [0, 0],
            width: side,
            height: side,
            tiles,
        }),
    );
    let smooth = scene(&view);
    near(sample(&smooth, [5, 4], [3, 1], 0)[0], 0.6);
    assert_eq!(
        sample(&smooth, [5, 4], [3, 1], 0),
        sample(&smooth, [6, 4], [0, 1], 0)
    );
    near(sample(&smooth, [4, 4], [0, 1], 0)[0], 1.0);
    // Between them, a wall keeps each side's own light.
    let wall: Vec<_> = (0..SIDE)
        .map(|y| {
            (
                [5, y],
                Wall {
                    body: 0,
                    sides: [0, OPAQUE, 0, 0],
                    floor: 0,
                },
            )
        })
        .collect();
    view.walls = walls(&wall);
    let split = scene(&view);
    near(sample(&split, [5, 4], [3, 1], 0)[0], 1.0);
    near(sample(&split, [6, 4], [0, 1], 0)[0], 0.2);
}

#[test]
fn fog_fades_across_the_tiles_it_starts_on() {
    let mut view = dark();
    view.lighting = Some(Lighting::default());
    let side = u32::try_from(SIDE).unwrap();
    view.fog.insert(
        0,
        Arc::new(FogField {
            origin: [0, 0],
            width: side,
            height: 2,
            tiles: [Visibility::Unseen, Visibility::Remembered]
                .into_iter()
                .flat_map(|known| vec![known; side as usize])
                .collect(),
        }),
    );
    let scene = scene(&view);
    // Unseen tiles are not drawn; what borders them is black there.
    let style = view.fog_style;
    assert_eq!(sample(&scene, [4, 1], [1, 0], 0)[..3], [0.0; 3]);
    near(sample(&scene, [4, 1], [1, 3], 0)[0], style.tint[0]);
    near(sample(&scene, [4, 1], [1, 3], 0)[3], style.grayscale);
    assert_eq!(
        sample(&scene, [4, 1], [1, 3], 0),
        sample(&scene, [4, 2], [1, 0], 0)
    );
    // It fades beside the edge only, so the middle of a visible tile, however
    // narrow the way it lies on, is clear at any number of samples.
    near(sample(&scene, [4, 2], [1, 1], 0)[0], 1.0);
    near(sample(&scene, [4, 2], [1, 3], 0)[0], 1.0);
    // The light carries the fog, so the art's own colour does not.
    assert!(scene.quads().iter().all(|quad| quad.color == [1.0; 4]));
}

#[test]
fn emissive_art_takes_no_light_and_keeps_its_fog() {
    let mut view = dark();
    let mut flame = WorldObject::new(
        SemanticId(999),
        [3, 0],
        3,
        Anchor::Standing,
        texture(16, 16),
    );
    flame.emissive = true;
    view.objects.push(flame);
    view.fog.insert(
        0,
        Arc::new(FogField {
            origin: [3, 0],
            width: 1,
            height: 1,
            tiles: vec![Visibility::Remembered],
        }),
    );
    let scene = scene(&view);
    let quad = scene.quads().last().unwrap();
    assert_eq!(quad.semantic_id, SemanticId(999));
    assert!(quad.light.is_none());
    assert_eq!(quad.color[0], view.fog_style.tint[0]);
}

#[test]
fn flicker_is_smooth_bounded_and_repeatable() {
    let mut view = with_light(Light {
        flicker: Some(Flicker {
            depth: 0.5,
            millis: 100,
        }),
        ..Light::new([6.0, 6.0], 4.0, [1.0; 3])
    });
    let mut at = |clock: u64| {
        view.clock_millis = clock;
        sample(&scene(&view), [6, 6], [0, 0], 0)[0]
    };
    let values: Vec<f32> = (0..200).map(|step| at(step * 5)).collect();
    let low = 0.5_f32.sqrt() - 1e-3;
    assert!(values.iter().all(|value| (low..=1.0).contains(value)));
    let moved = |pair: &[f32]| (pair[0] - pair[1]).abs();
    assert!(values.windows(2).all(|pair| moved(pair) < 0.05));
    assert!(values.iter().any(|value| moved(&[*value, values[0]]) > 0.1));
    assert_eq!(at(35), values[7]);
    assert!(at(u64::MAX).is_finite());
}

#[test]
fn the_field_stays_put_while_the_camera_moves_a_little() {
    let mut view = with_light(Light::new([6.0, 6.0], 4.0, [1.0; 3]));
    let first = scene(&view);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.lights.insert(1, Some(view.lights[&1]));
    let kept = world.frame(update, view.camera, 0).unwrap();
    assert_eq!(kept.light(), first.light());
    view.camera.center = [6.01, 6.01];
    let moved = world.frame(WorldUpdate::default(), view.camera, 0).unwrap();
    assert!(Arc::ptr_eq(kept.light().unwrap(), moved.light().unwrap()));
    view.revision = 2;
    assert_eq!(moved, scene(&view));
}

#[test]
fn kept_light_is_the_light_of_a_fresh_view() {
    let mut view = with_light(Light::new([2.5, 6.5], 6.0, [1.0, 0.5, 0.2]));
    add_storey(&mut view, |[x, _]| x > 5);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.lights.insert(1, Some(view.lights[&1]));
    first.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
    first.walls.insert(1, Some(Arc::clone(&view.walls[&1])));
    world.frame(first, view.camera, 0).unwrap();
    let mut state = 7_u32;
    let mut next = |bound: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % bound
    };
    for step in 0..400_u64 {
        let mut update = WorldUpdate::default();
        match next(7) {
            0 => {
                let id = next(4);
                let light = Light {
                    softness: f32::from(u8::try_from(next(3)).unwrap()) / 2.0,
                    level: i16::from(next(3) == 0),
                    height: f32::from(u8::try_from(next(60)).unwrap()),
                    flicker: (next(2) == 0).then_some(Flicker {
                        depth: 0.4,
                        millis: 150,
                    }),
                    ..Light::new(
                        [next(3600), next(3600)].map(|value| f64::from(value) / 100.0 - 12.0),
                        1.5 + f32::from(u8::try_from(next(4)).unwrap()),
                        [0.7, 0.9, 1.0],
                    )
                };
                view.lights.insert(id, light);
                update.lights.insert(id, Some(light));
            }
            1 => {
                let id = next(4);
                view.lights.remove(&id);
                update.lights.insert(id, None);
            }
            2 => {
                let tiles: Vec<_> = (0..8)
                    .map(|_| {
                        let wall = Wall {
                            body: if next(2) == 0 { OPAQUE } else { 0 },
                            sides: [0; 4].map(|_: u8| if next(3) == 0 { OPAQUE } else { 0 }),
                            floor: if next(2) == 0 { OPAQUE } else { 90 },
                        };
                        ([i64::from(next(12)), i64::from(next(12))], wall)
                    })
                    .collect();
                let level = i16::from(next(2) == 0);
                let field = walls(&tiles).remove(&0).unwrap();
                view.walls.insert(level, Arc::clone(&field));
                update.walls.insert(level, Some(field));
            }
            3 => {
                view.camera.center = [next(12), next(12)].map(f64::from);
            }
            5 => {
                // Level 1 rises or falls, and one below comes and goes.
                let raised = Level {
                    elevation: i32::try_from(8 * next(6)).unwrap(),
                    heights: HeightField::empty(),
                };
                view.levels.insert(1, Arc::new(raised));
                update.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
                let cellar = (next(2) == 0).then(|| {
                    Arc::new(Level {
                        elevation: -20,
                        heights: HeightField::empty(),
                    })
                });
                view.levels.remove(&-1);
                view.levels
                    .extend(cellar.clone().map(|cellar| (-1, cellar)));
                update.levels.insert(-1, cellar);
                view.stretch.pixels_per_unit = [0.5, 1.0][next(2) as usize];
                update.stretch = Some(view.stretch);
            }
            4 => {
                let lighting = Lighting {
                    steps: 2 + next(3),
                    ambient: [0.1 * f32::from(u8::try_from(next(5)).unwrap()); 3],
                    tile_height: if next(3) == 0 { 0.0 } else { 16.0 },
                    fade_height: [24.0, 96.0][next(2) as usize],
                    ..Lighting::default()
                };
                view.lighting = Some(lighting);
                update.lighting = Some(Some(lighting));
            }
            _ => {}
        }
        view.clock_millis = step * 40;
        view.revision = step + 2;
        let kept = world.frame(update, view.camera, view.clock_millis).unwrap();
        assert_eq!(kept, scene(&view), "step {step}");
    }
}

#[test]
fn wide_views_lose_samples_before_light() {
    let mut view = with_light(Light::new([6.0, 6.0], 4.0, [1.0; 3]));
    view.camera.zoom = 0.02;
    // One wide object across the whole view.
    let mut plain = WorldObject::new(SemanticId(1), [0, 5], 1, Anchor::Ground, texture(16, 16));
    for (reach, steps) in [(200, 4), (300, 3), (450, 2), (4_000, 2)] {
        plain.tile = [6 - i64::from(reach), -44];
        plain.footprint = [2 * reach, 100];
        view.objects = vec![plain.clone()];
        let scene = scene(&view);
        let field = scene.light().unwrap();
        assert_eq!(field.steps(), steps, "{reach}");
        assert!(field.size()[0] <= 2_048 / steps);
        // The camera's own tiles keep their light.
        let brightest = field.samples().iter().map(|sample| sample[0]).max();
        assert_eq!(brightest, Some(32_767), "{reach}");
    }
}

#[test]
fn light_reaches_as_far_from_the_origin_as_near_it() {
    let mut view = with_light(Light::new([2.25, 6.5], 6.0, [1.0, 0.5, 0.2]));
    view.walls = walls(&[([4, 6], solid())]);
    let near = scene(&view);
    let far = 1_i64 << 38;
    view.camera.center = view.camera.center.map(|value| value + far as f64);
    for object in &mut view.objects {
        object.tile = object.tile.map(|value| value + far);
    }
    let light = view.lights.get_mut(&1).unwrap();
    light.position = light.position.map(|value| value + far as f64);
    let mut field = WallField::clone(&view.walls[&0]);
    field.origin = [far, far];
    view.walls.insert(0, Arc::new(field));
    let moved = scene(&view);
    assert_eq!(near.light(), moved.light());
    let light = |scene: &SceneBundle| {
        scene
            .quads()
            .iter()
            .map(|quad: &Quad| quad.light)
            .collect::<Vec<_>>()
    };
    assert_eq!(light(&near), light(&moved));
}

#[test]
fn light_is_checked_before_it_is_worked_out() {
    let check = |change: &dyn Fn(&mut WorldView)| {
        let mut view = with_light(Light::new([6.0, 6.0], 4.0, [1.0; 3]));
        change(&mut view);
        compile(&view, SceneLimits::default()).err()
    };
    let light = |change: &dyn Fn(&mut Light)| {
        check(&|view: &mut WorldView| change(view.lights.get_mut(&1).unwrap()))
    };
    let lighting = |change: &dyn Fn(&mut Lighting)| {
        check(&|view: &mut WorldView| change(view.lighting.as_mut().unwrap()))
    };
    let invalid = Some(Error::InvalidValue);
    assert_eq!(check(&|_| {}), None);
    assert_eq!(light(&|light| light.radius = 0.0), invalid);
    assert_eq!(light(&|light| light.radius = f32::NAN), invalid);
    assert_eq!(light(&|light| light.radius = 33.0), invalid);
    assert_eq!(light(&|light| light.position[0] = f64::NAN), invalid);
    assert_eq!(light(&|light| light.position[1] = 1e300), invalid);
    assert_eq!(light(&|light| light.color[2] = -0.1), invalid);
    assert_eq!(light(&|light| light.softness = 3.0), invalid);
    assert_eq!(light(&|light| light.height = -1.0), invalid);
    assert_eq!(light(&|light| light.height = f32::NAN), invalid);
    assert_eq!(lighting(&|lighting| lighting.tile_height = 0.5), invalid);
    assert_eq!(
        lighting(&|lighting| lighting.tile_height = f32::NAN),
        invalid
    );
    let flicker = |depth, millis| light(&|light| light.flicker = Some(Flicker { depth, millis }));
    assert_eq!(flicker(0.5, 1), None);
    assert_eq!(flicker(0.5, 0), invalid);
    assert_eq!(flicker(1.5, 100), invalid);
    assert_eq!(lighting(&|lighting| lighting.steps = 1), invalid);
    assert_eq!(lighting(&|lighting| lighting.steps = 5), invalid);
    assert_eq!(
        lighting(&|lighting| lighting.ambient[0] = f32::NAN),
        invalid
    );
    assert_eq!(lighting(&|lighting| lighting.maximum = 0.0), invalid);
    assert_eq!(lighting(&|lighting| lighting.fade = -1.0), invalid);
    assert_eq!(
        lighting(&|lighting| lighting.fade_height = f32::INFINITY),
        invalid
    );
    // Too many lights, and lights that reach too many samples.
    let many = |count: usize, radius: f32| {
        check(&|view: &mut WorldView| {
            for id in 0..u32::try_from(count).unwrap() {
                view.lights
                    .insert(id, Light::new([6.0, 6.0], radius, [0.1; 3]));
            }
        })
    };
    let limit = Some(Error::Scene(tilewright_scene::Error::LimitExceeded));
    assert_eq!(many(MAXIMUM_LIGHTS, 0.5), None);
    assert_eq!(many(MAXIMUM_LIGHTS + 1, 0.5), limit);
    assert_eq!(many(100, 32.0), limit);
    // Lights take no work without lighting, so it can always be turned off.
    assert_eq!(
        check(&|view: &mut WorldView| {
            for id in 0..100 {
                view.lights
                    .insert(id, Light::new([6.0, 6.0], 32.0, [0.1; 3]));
            }
            view.lighting = None;
        }),
        None
    );
    // Fields must match their size.
    assert!(
        check(&|view: &mut WorldView| {
            let mut field = WallField::clone(&walls(&[])[&0]);
            field.tiles.pop();
            view.walls.insert(0, Arc::new(field));
        })
        .is_some()
    );
}

#[test]
fn a_light_that_leaves_view_leaves_nothing_behind() {
    let mut view = with_light(Light::new([6.0, 6.0], 3.0, [1.0; 3]));
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.lights.insert(1, Some(view.lights[&1]));
    world.frame(update, view.camera, 0).unwrap();
    // Away, then to other samples, which its old shadows do not fit.
    view.lights.get_mut(&1).unwrap().position = [500.0, 500.0];
    view.revision = 2;
    let update = WorldUpdate {
        lights: BTreeMap::from([(1, Some(view.lights[&1]))]),
        ..WorldUpdate::default()
    };
    assert_eq!(world.frame(update, view.camera, 0).unwrap(), scene(&view));
    view.lighting.as_mut().unwrap().steps = 3;
    view.revision = 3;
    let update = WorldUpdate {
        lighting: Some(view.lighting),
        ..WorldUpdate::default()
    };
    assert_eq!(world.frame(update, view.camera, 0).unwrap(), scene(&view));
}

#[test]
fn a_visible_corridor_stays_clear_at_any_number_of_samples() {
    for steps in 2..=4 {
        let mut view = dark();
        view.lighting = Some(Lighting {
            steps,
            ..Lighting::default()
        });
        let side = u32::try_from(SIDE).unwrap();
        let mut tiles = vec![Visibility::Unseen; (side * side) as usize];
        tiles[(5 * side) as usize..(6 * side) as usize].fill(Visibility::Visible);
        let fog = FogField {
            origin: [0, 0],
            width: side,
            height: side,
            tiles,
        };
        view.fog.insert(0, Arc::new(fog));
        let scene = scene(&view);
        let brightest = (0..steps)
            .map(|y| sample(&scene, [6, 5], [1, y], 0)[0])
            .fold(0.0, f32::max);
        near(brightest, 1.0);
    }
}

#[test]
fn nearly_opaque_tiles_and_wall_lamps_let_no_light_through() {
    // A column of tiles that stops nearly all light, and a light so close to
    // it that part of its source would lie inside.
    let behind = |x: f64, body: u8| {
        let mut view = with_light(Light::new([x, 6.5], 8.0, [1.0; 3]));
        let wall = Wall {
            body,
            sides: [0; 4],
            floor: 0,
        };
        let column: Vec<_> = (0..SIDE).map(|y| ([4, y], wall)).collect();
        view.walls = walls(&column);
        sample(&scene(&view), [5, 6], [1, 1], 0)[0]
    };
    assert!(behind(3.9, OPAQUE - 1) < 0.08);
    // A lamp right on the face of solid tiles hangs outside them, whichever
    // side they are on.
    assert_eq!(behind(4.0, OPAQUE), 0.0);
    // On a corner between three solid tiles, it hangs in the fourth.
    for open in [[3, 3], [4, 3], [3, 4], [4, 4]] {
        let mut view = with_light(Light::new([4.0, 4.0], 8.0, [1.0; 3]));
        let corner: Vec<_> = [[3, 3], [4, 3], [3, 4], [4, 4]]
            .into_iter()
            .filter(|tile| *tile != open)
            .map(|tile| (tile, solid()))
            .collect();
        view.walls = walls(&corner);
        let lit = scene(&view);
        for [x, y] in [[2, 2], [5, 2], [2, 5], [5, 5]] {
            let beyond = [x, y].map(|value| if value == 2 { 3 } else { 4 }) == open;
            assert_eq!(sample(&lit, [x, y], [1, 1], 0)[0] > 0.0, beyond);
        }
    }
    let mut view = with_light(Light::new([5.0, 6.5], 8.0, [1.0; 3]));
    let column: Vec<_> = (0..SIDE).map(|y| ([4, y], solid())).collect();
    view.walls = walls(&column);
    let lit = scene(&view);
    assert_eq!(sample(&lit, [3, 6], [1, 1], 0)[0], 0.0);
    assert!(sample(&lit, [5, 6], [1, 1], 0)[0] > 0.9);
}

#[test]
fn wide_standing_art_takes_the_light_along_its_front() {
    // A solid block of 3 × 3 tiles whose inside is unseen, lit from in front.
    let mut view = with_light(Light::new([9.0, 9.0], 9.0, [1.0; 3]));
    view.camera.projection = Projection::Isometric {
        tile_width: 32,
        tile_height: 16,
    };
    let block = |x: i64, y: i64| (4..7).contains(&x) && (4..7).contains(&y);
    let tiles: Vec<_> = (0..SIDE * SIDE)
        .map(|index| [index % SIDE, index / SIDE])
        .filter(|[x, y]| block(*x, *y))
        .map(|tile| (tile, solid()))
        .collect();
    view.walls = walls(&tiles);
    let side = u32::try_from(SIDE).unwrap();
    let known = |index: i64| {
        let (x, y) = (index % SIDE, index / SIDE);
        if x < 6 && y < 6 {
            Visibility::Unseen
        } else {
            Visibility::Visible
        }
    };
    view.fog.insert(
        0,
        Arc::new(FogField {
            origin: [0, 0],
            width: side,
            height: side,
            tiles: (0..SIDE * SIDE).map(known).collect(),
        }),
    );
    let id = SemanticId(1_000);
    view.objects.push(WorldObject {
        footprint: [3, 3],
        ..WorldObject::new(id, [4, 4], 5, Anchor::Standing, texture(96, 80))
    });
    let scene = scene(&view);
    let halves: Vec<&Quad> = scene
        .quads()
        .iter()
        .filter(|quad| quad.semantic_id == id)
        .collect();
    let [left, right] = halves[..] else {
        panic!("{} quads", halves.len());
    };
    // They meet, and so do their art and light.
    assert_eq!(left.positions[1], right.positions[0]);
    assert_eq!(left.uvs[1], right.uvs[0]);
    assert_eq!(left.positions[1][0] - left.positions[0][0], 48.0);
    let (left, right) = (left.light.unwrap(), right.light.unwrap());
    assert_eq!(left.at[1], right.at[0]);
    // All across the foot, light falls on it.
    let field = scene.light().unwrap();
    for light in [left, right] {
        for step in 1..16_u8 {
            let along = f32::from(step) / 16.0;
            let at = [0, 1, 2]
                .map(|axis| light.at[3][axis] + (light.at[2][axis] - light.at[3][axis]) * along);
            let tile = [0, 1].map(|axis| {
                (at[axis].floor() as i64).clamp(
                    i64::from(light.tiles[axis]),
                    i64::from(light.tiles[axis + 2]) - 1,
                )
            });
            let steps = usize::try_from(field.steps()).unwrap();
            let row = usize::try_from(field.size()[0]).unwrap() * steps;
            let place = |axis: usize| usize::try_from(tile[axis]).unwrap() * steps + 1;
            let red = field.samples()[place(1) * row + place(0)][0];
            assert!(f32::from(red) / LIGHT_STEPS > 0.2, "{at:?}");
        }
    }
}

#[test]
fn turning_light_on_counts_the_quads_it_adds() {
    let mut view = dark();
    view.lighting = None;
    view.camera.projection = Projection::Isometric {
        tile_width: 32,
        tile_height: 16,
    };
    view.objects = (0..60)
        .map(|index| WorldObject {
            footprint: [2, 2],
            ..WorldObject::new(
                SemanticId(u32::try_from(index + 1).unwrap()),
                [index * 2, 0],
                5,
                Anchor::Standing,
                texture(16, 16),
            )
        })
        .collect();
    let limits = SceneLimits {
        maximum_quads: 100,
        ..SceneLimits::default()
    };
    let mut world = RetainedWorld::new(view.camera, limits);
    let mut update = changes(&view);
    update.lighting = Some(None);
    world.frame(update, view.camera, 0).unwrap();
    let light = |lighting| WorldUpdate {
        lighting: Some(lighting),
        ..WorldUpdate::default()
    };
    assert!(
        world
            .frame(light(Some(Lighting::default())), view.camera, 0)
            .is_err()
    );
    // The world stays as it was.
    world.frame(light(None), view.camera, 0).unwrap();
}

fn lamp(position: [f64; 2], height: f32) -> Light {
    Light {
        height,
        softness: 0.0,
        ..Light::new(position, 8.0, [1.0; 3])
    }
}

#[test]
fn light_falls_off_with_height_too() {
    let mut view = with_light(lamp([6.5, 6.5], 8.0));
    let flat = sample(&scene(&view), [6, 6], [1, 1], 0)[0];
    // Off, the height does not count; on, a lamp as high as light is looked
    // up gives the same.
    view.lights.get_mut(&1).unwrap().height = 40.0;
    assert_eq!(sample(&scene(&view), [6, 6], [1, 1], 0)[0], flat);
    view.lighting.as_mut().unwrap().tile_height = 16.0;
    view.lights.get_mut(&1).unwrap().height = 8.0;
    assert_eq!(sample(&scene(&view), [6, 6], [1, 1], 0)[0], flat);
    // 4 tiles above that, a quarter of the reach's square is used up.
    view.lights.get_mut(&1).unwrap().height = 72.0;
    let away = |across: f32| 1.0 - (16.0 + across) / 64.0;
    let sixth = 1.0_f32 / 6.0;
    near(
        sample(&scene(&view), [6, 6], [1, 1], 0)[0],
        away(2.0 * sixth * sixth),
    );
    // High up, light is weakened by its own distance and the fade.
    let lighting = view.lighting.as_mut().unwrap();
    (lighting.fade, lighting.fade_height) = (0.0, 72.0);
    let high = sample(&scene(&view), [6, 6], [1, 1], 1)[0];
    near(high, 1.0 - 2.0 * sixth * sixth / 64.0);
}

#[test]
fn a_street_lamp_lights_the_edge_of_a_roof_and_a_taller_one_all_of_it() {
    let mut view = with_light(lamp([3.5, 6.5], 8.0));
    add_storey(&mut view, |[x, _]| x > 5);
    let low = scene(&view);
    // Under the roof the street's light goes on.
    assert!(sample(&low, [8, 6], [1, 1], 0)[0] > 0.3);
    // It comes up past the edge, but not through the roof.
    assert!(upstairs(&low, [6, 6], [0, 1], 0) > 0.2);
    assert_eq!(upstairs(&low, [8, 6], [1, 1], 0), 0.0);
    view.lights.get_mut(&1).unwrap().height = 64.0;
    let tall = scene(&view);
    assert!(upstairs(&tall, [8, 6], [1, 1], 0) > 0.3);
    // Now the roof shades the ground under it.
    assert_eq!(sample(&tall, [8, 6], [1, 1], 0)[0], 0.0);
    // A wall upstairs stops it there; one downstairs does not.
    let wall = Wall {
        body: OPAQUE,
        floor: OPAQUE,
        ..Wall::default()
    };
    let column: Vec<_> = (0..SIDE).map(|y| ([6, y], wall)).collect();
    let field = walls(&column).remove(&0).unwrap();
    let before = view.walls.insert(1, Arc::clone(&field)).unwrap();
    assert_eq!(upstairs(&scene(&view), [8, 6], [1, 1], 0), 0.0);
    view.walls.insert(1, before);
    view.walls.insert(0, field);
    let past = upstairs(&scene(&view), [8, 6], [1, 1], 0);
    assert_eq!(past, upstairs(&tall, [8, 6], [1, 1], 0));
}

#[test]
fn light_goes_down_and_up_through_holes() {
    let hole = |[x, y]: [i64; 2]| x == 6 && y == 6;
    // A lamp above the hole lights the ground right under it only.
    let mut view = with_light(Light {
        level: 1,
        ..lamp([6.5, 6.5], 16.0)
    });
    add_storey(&mut view, |tile| !hole(tile));
    let down = scene(&view);
    assert!(sample(&down, [6, 6], [1, 1], 0)[0] > 0.5);
    assert_eq!(sample(&down, [2, 6], [1, 1], 0)[0], 0.0);
    assert!(upstairs(&down, [2, 6], [1, 1], 0) > 0.3);
    // One in the cellar shows around the hole's edge and no further.
    view.lights.insert(1, lamp([6.5, 6.5], 8.0));
    let up = scene(&view);
    assert!(upstairs(&up, [7, 6], [0, 1], 0) > 0.2);
    assert_eq!(upstairs(&up, [10, 6], [1, 1], 0), 0.0);
    // Half a floor lets half the light through.
    let wall = |floor| Wall {
        floor,
        ..Wall::default()
    };
    let through = |view: &mut WorldView, floor: u8| {
        view.lights.insert(
            1,
            Light {
                level: 1,
                ..lamp([6.5, 6.5], 16.0)
            },
        );
        view.walls = BTreeMap::from([(1, walls(&[([6, 6], wall(floor))]).remove(&0).unwrap())]);
        sample(&scene(view), [6, 6], [1, 1], 0)[0]
    };
    let open = through(&mut view, 0);
    near(through(&mut view, 128), open * (127.0_f32 / 255.0).sqrt());
    assert_eq!(through(&mut view, OPAQUE), 0.0);
    // Without heights each light stays on its own level.
    view.lighting.as_mut().unwrap().tile_height = 0.0;
    assert_eq!(through(&mut view, 0), 0.0);
}

/// Level `number` at an elevation, without anything on it.
fn add_level(view: &mut WorldView, number: i16, elevation: i32) {
    let level = Level {
        elevation,
        heights: HeightField::empty(),
    };
    view.levels.insert(number, Arc::new(level));
}

#[test]
fn levels_in_reach_count_towards_the_limit() {
    let mut view = dark();
    for id in 0..20 {
        view.lights
            .insert(id, Light::new([6.0, 6.0], 32.0, [1.0; 3]));
    }
    let check = |view: &WorldView| compile(view, SceneLimits::default()).err();
    let limit = Some(Error::Scene(tilewright_scene::Error::LimitExceeded));
    view.lighting.as_mut().unwrap().tile_height = 16.0;
    assert_eq!(check(&view), None);
    add_level(&mut view, 1, 32);
    assert_eq!(check(&view), limit);
    // Out of reach, or with every light on its own level, it does not count.
    add_level(&mut view, 1, 32 * 40);
    assert_eq!(check(&view), None);
    add_level(&mut view, 1, 32);
    view.lighting.as_mut().unwrap().tile_height = 0.0;
    assert_eq!(check(&view), None);
}

#[test]
fn heights_come_from_the_levels_and_the_stretch() {
    // A lamp in the cellar, 2 tiles down, right under the camera.
    let mut view = with_light(Light {
        level: -1,
        ..lamp([6.5, 6.5], 0.0)
    });
    view.lighting.as_mut().unwrap().tile_height = 16.0;
    add_level(&mut view, -1, -32);
    let sixth = 1.0_f32 / 6.0;
    let light = |up: f32| 1.0 - (up * up + 2.0 * sixth * sixth) / 64.0;
    let at = |view: &WorldView| sample(&scene(view), [6, 6], [1, 1], 0)[0];
    near(at(&view), light(2.5));
    view.stretch.pixels_per_unit = 2.0;
    near(at(&view), light(4.5));
    view.walls = walls(&[(
        [6, 6],
        Wall {
            floor: OPAQUE,
            ..Wall::default()
        },
    )]);
    near(at(&view), 0.0);
}

#[test]
fn low_storeys_take_the_light_below_the_next_floor() {
    // The next level is a quarter of a tile up, so light is looked up an
    // eighth above the ground, on both planes.
    let mut view = with_light(lamp([6.5, 6.5], 0.0));
    let lighting = view.lighting.as_mut().unwrap();
    (lighting.tile_height, lighting.fade) = (16.0, 0.0);
    add_level(&mut view, 1, 4);
    let lit = scene(&view);
    let sixth = 1.0_f32 / 6.0;
    let light = 1.0 - (0.125_f32 * 0.125 + 2.0 * sixth * sixth) / 64.0;
    for plane in 0..2 {
        let value = sample(&lit, [6, 6], [1, 1], plane)[0];
        assert!((value - light).abs() < 1e-4, "{plane}: {value} {light}");
    }
}

#[test]
fn a_lamp_on_a_floor_is_above_it() {
    // As high as level 1 lies: it lights the roof and not the ground.
    let mut view = with_light(lamp([8.5, 6.5], 32.0));
    add_storey(&mut view, |[x, _]| x > 5);
    let lit = scene(&view);
    assert!(upstairs(&lit, [8, 6], [1, 1], 0) > 0.9);
    near(sample(&lit, [8, 6], [1, 1], 0)[0], 0.0);
}

#[test]
fn light_on_one_level_keeps_its_exact_values() {
    // Walls that stop a little each, where a step more or less of rounding
    // shows in the samples.
    let mut view = with_light(Light {
        softness: 0.25,
        ..Light::new([2.3, 3.1], 15.0, [0.9; 3])
    });
    let other = Light {
        softness: 0.25,
        ..Light::new([9.6, 8.4], 20.0, [0.7, 0.8, 1.0])
    };
    view.lights.insert(2, other);
    let tiles: Vec<_> = (0..SIDE * SIDE)
        .map(|index| {
            let part = |salt: i64| u8::try_from((index * 37 + salt * 11) % 30).unwrap();
            let wall = Wall {
                body: part(5),
                sides: [part(1), part(2), part(3), part(4)],
                ..Wall::default()
            };
            ([index % SIDE, index / SIDE], wall)
        })
        .collect();
    view.walls = walls(&tiles);
    let lit = scene(&view);
    let digest = lit
        .light()
        .unwrap()
        .samples()
        .iter()
        .flatten()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, value| {
            (hash ^ u64::from(*value)).wrapping_mul(0x0100_0000_01b3)
        });
    assert_eq!(digest, 17_476_026_077_374_684_156);
}

/// An upright side of a tile, towards higher y (`axis` 1) or x (0), that shows
/// the light of the tile in front of it.
fn side(axis: usize) -> ObjectFace {
    let mut normal = [0.0; 3];
    normal[axis] = 1.0;
    let corner = |along: f32, up: f32| {
        if axis == 1 {
            [along, 1.0, up]
        } else {
            [1.0, 1.0 - along, up]
        }
    };
    ObjectFace {
        texture: texture(16, 16),
        rect: None,
        corners: [
            corner(0.0, 0.0),
            corner(1.0, 0.0),
            corner(1.0, 40.0),
            corner(0.0, 40.0),
        ],
        uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        normals: [normal; 4],
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: if axis == 1 { [0, 1] } else { [1, 0] },
        wall_top: false,
        corner_light: false,
        tint: [1.0; 3],
        limit: 2.0,
        side: None,
    }
}

const SOUTH: usize = 1;
const EAST: usize = 0;

/// Stands faces on a tile as object 5,000, seen at a slant so that both sides
/// show.
fn stand(view: &mut WorldView, tile: [i64; 2], faces: Vec<ObjectFace>) {
    view.camera.projection = Projection::Isometric {
        tile_width: 16,
        tile_height: 8,
    };
    (view.camera.width, view.camera.height) = (400, 1_400);
    view.objects.push(WorldObject {
        faces,
        ..WorldObject::new(
            SemanticId(5_000),
            tile,
            3,
            Anchor::Standing,
            texture(16, 16),
        )
    });
}

/// The light at the four corners of one of object 5,000's faces, on a plane,
/// as a renderer looks it up.
fn on_face(scene: &SceneBundle, part: u16, plane: u32) -> [[f32; 4]; 4] {
    let quad = scene
        .quads()
        .iter()
        .find(|quad| quad.semantic_id == SemanticId(5_000) && quad.part == part)
        .unwrap();
    let light = quad.light.unwrap();
    let field = scene.light().unwrap();
    assert!(u32::from(light.level) < field.levels());
    let steps = field.steps();
    let [width, height] = field.size().map(|side| side * steps);
    light.at.map(|at| {
        let [column, row] = [0, 1].map(|axis| {
            let first = light.tiles[axis];
            assert_eq!(first + 1, light.tiles[axis + 2]);
            let within = (at[axis] - f32::from(first)).clamp(0.0, 1.0);
            u32::from(first) * steps + (within * (steps - 1) as f32).round() as u32
        });
        let layer = u32::from(light.level) * 2 + plane;
        let index = (layer * height + row) * width + column;
        field.samples()[index as usize].map(|value| f32::from(value) / LIGHT_STEPS)
    })
}

fn faced(view: &WorldView) -> SceneBundle {
    let mut view = view.clone();
    view.lighting.as_mut().unwrap().facing = true;
    scene(&view)
}

#[test]
fn a_lamp_in_a_room_does_not_light_the_outside_of_its_walls() {
    for (axis, inside, outside) in [
        (SOUTH, [5.5, 4.5], [5.5, 7.5]),
        (EAST, [4.5, 5.5], [7.5, 5.5]),
    ] {
        // A window in a wall: only half of the light is stopped.
        let mut wall = Wall::default();
        wall.sides[if axis == SOUTH { 2 } else { 1 }] = 128;
        let lamp = |position| {
            let mut view = with_light(Light::new(position, 4.0, [1.0; 3]));
            view.walls = walls(&[([5, 5], wall)]);
            stand(&mut view, [5, 5], vec![side(axis)]);
            view
        };
        for plane in 0..2 {
            let within = lamp(inside);
            assert!(
                on_face(&scene(&within), 0, plane)
                    .iter()
                    .all(|light| light[0] > 0.3)
            );
            assert_eq!(on_face(&faced(&within), 0, plane), [[0.0; 4]; 4]);
            // One in front lights it just as before.
            let before = on_face(&scene(&lamp(outside)), 0, plane);
            assert!(before.iter().all(|light| light[0] > 0.2));
            assert_eq!(on_face(&faced(&lamp(outside)), 0, plane), before);
        }
        // The ground outside keeps the light that falls through the window.
        let ground = |scene: &SceneBundle| sample(scene, [5, 6], [1, 1], 0);
        let within = lamp(inside);
        assert_eq!(ground(&faced(&within)), ground(&scene(&within)));
        // A soft lamp on the line itself is half in front if nothing is there.
        let mut line = [5.5, 5.5];
        line[axis] = 6.0;
        let lamp = |position| WorldView {
            walls: BTreeMap::new(),
            ..lamp(position)
        };
        let (whole, half) = (
            on_face(&scene(&lamp(line)), 0, 0),
            on_face(&faced(&lamp(line)), 0, 0),
        );
        for (whole, half) in whole.iter().zip(half) {
            near(half[0], whole[0] * 0.5_f32.sqrt());
        }
    }
}

/// A lamp's soft source stays on its own side of a wall, and so does its light.
#[test]
fn a_lamp_on_a_wall_lights_the_side_it_hangs_on() {
    for axis in [SOUTH, EAST] {
        let mut thin = Wall::default();
        thin.sides[if axis == SOUTH { 2 } else { 1 }] = OPAQUE;
        for wall in [thin, solid()] {
            for softness in [0.0, f32::from_bits(1), 0.25, 0.5] {
                for out in [0.0, 0.05, 0.2, 0.6] {
                    let mut at = [5.5, 5.5];
                    at[axis] = 6.0 + out;
                    let light = Light {
                        softness,
                        ..Light::new(at, 4.0, [1.0; 3])
                    };
                    let mut view = with_light(light);
                    view.walls = walls(&[([5, 5], wall)]);
                    stand(&mut view, [5, 5], vec![side(axis)]);
                    let before = on_face(&scene(&view), 0, 0);
                    assert!(before.iter().any(|light| light[0] > 0.5));
                    assert_eq!(on_face(&faced(&view), 0, 0), before, "{softness} {out}");
                }
            }
        }
        // Behind it the light stays off the wall past an opening.
        let mut row = vec![([5, 5], thin)];
        let mut far = [5, 5];
        far[1 - axis] = 7;
        row.push((far, thin));
        for softness in [0.0, 0.25, 1.0] {
            for behind in [1.0 / 64.0, 0.05, 0.1, 0.3] {
                let mut at = [5.0, 5.0];
                at[axis] = 6.0 - behind;
                // Out of the source's reach of the opening.
                let mut start = [5, 5];
                for back in 1..4 {
                    start[1 - axis] = 5 - back;
                    row.push((start, thin));
                }
                at[1 - axis] = if softness < 1.0 { 5.7 } else { 4.9 };
                let light = Light {
                    softness,
                    ..Light::new(at, 5.0, [1.0; 3])
                };
                let mut view = with_light(light);
                view.walls = walls(&row);
                let mut next = side(axis);
                next.light_tile[1 - axis] = 1;
                for corner in &mut next.corners {
                    corner[1 - axis] += 1.0;
                }
                stand(&mut view, [5, 5], vec![next]);
                let before = on_face(&scene(&view), 0, 0);
                assert!(before.iter().any(|light| light[0] > 0.1));
                let after = on_face(&faced(&view), 0, 0);
                assert_eq!(after, [[0.0; 4]; 4], "{softness} {behind}");
            }
        }
    }
}

/// Neither past the end of a wall nor through its line does light jump.
#[test]
fn a_moving_lamp_changes_the_light_on_a_wall_smoothly() {
    let row: Vec<_> = (0..=5).map(|x| ([x, 5], solid())).collect();
    let shown = |at: [f64; 2], walled: bool| {
        let mut view = with_light(Light::new(at, 4.0, [1.0; 3]));
        if walled {
            view.walls = walls(&row);
        }
        stand(&mut view, [5, 5], vec![side(SOUTH)]);
        [scene(&view), faced(&view)].map(|scene| on_face(&scene, 0, 0)[1][0])
    };
    for (walled, start, step) in [
        (true, [5.6, 6.02], [0.005, 0.0]),
        (true, [5.6, 6.1], [0.005, 0.0]),
        (false, [5.5, 5.7], [0.0, 0.005]),
    ] {
        let mut last: Option<[f32; 2]> = None;
        for index in 0..120 {
            let at = [0, 1].map(|axis| start[axis] + step[axis] * f64::from(index));
            let now = shown(at, walled);
            assert!(now[1] <= now[0] + 1e-3);
            if let Some(last) = last {
                // Shadows change by a part of the source at a time themselves.
                let change = [0, 1].map(|way| (now[way].powi(2) - last[way].powi(2)).abs());
                assert!(change[1] < change[0] + 0.13, "{at:?}: {last:?} to {now:?}");
            }
            last = Some(now);
        }
    }
    // Beside a doorway a lamp still lights most of its own wall.
    let [before, after] = shown([5.9, 6.05], true);
    assert!(after > 0.85 * before, "{after} of {before}");
}

/// Light differs along a face and between the faces of a corner.
#[test]
fn faces_take_the_light_along_their_own_edge() {
    let mut view = with_light(Light::new([7.5, 7.5], 5.0, [1.0, 0.5, 0.25]));
    view.lights
        .insert(2, Light::new([3.5, 8.5], 4.0, [0.0, 0.0, 1.0]));
    view.lights
        .insert(3, Light::new([8.5, 3.5], 4.0, [0.0, 1.0, 0.0]));
    view.lighting.as_mut().unwrap().ambient = [0.2, 0.1, 0.3];
    stand(&mut view, [5, 5], vec![side(SOUTH), side(EAST)]);
    let (before, after) = (scene(&view), faced(&view));
    // From the south side only the light at (8.5, 3.5) is behind, and from the
    // east side only the one at (3.5, 8.5).
    let without = |id: u32| {
        let mut view = view.clone();
        view.lights.remove(&id);
        scene(&view)
    };
    for (part, behind) in [(0, 3), (1, 2)] {
        for plane in 0..2 {
            let shown = on_face(&after, part, plane);
            assert_eq!(shown, on_face(&without(behind), part, plane));
            assert_ne!(shown, on_face(&before, part, plane));
            assert_ne!(shown[0], shown[1]);
        }
    }
    let corners = |part: u16| on_face(&after, part, 0);
    assert_ne!(corners(0), corners(1));
}

/// `south` and `east` sides that are rough, stand back from their tile's edge
/// or stick out past it, and say which side they are.
fn rough(axis: usize, out: f32) -> ObjectFace {
    let mut face = side(axis);
    for (corner, normal) in face.normals.iter_mut().enumerate() {
        normal[1 - axis] = [2.0, -2.0, 0.5, -0.5][corner];
        normal[2] = 1.5;
    }
    for corner in &mut face.corners {
        corner[axis] += out;
    }
    face.side = Some(if axis == SOUTH {
        Side::South
    } else {
        Side::East
    });
    face
}

/// The light on object 5,000's face, and between its planes, as on a flat side
/// of the tile: whatever it looks like and however far from the edge it lies.
#[test]
fn a_face_that_says_its_side_is_lit_as_the_side_is() {
    let mut view = with_light(Light::new([7.5, 7.0], 5.0, [1.0, 0.5, 0.25]));
    view.lights
        .insert(2, Light::new([4.5, 3.5], 5.0, [0.0, 1.0, 1.0]));
    // Walls with windows, for the light behind them.
    let sides = [0, 128, 128, 0];
    view.walls = walls(&[(
        [5, 5],
        Wall {
            sides,
            ..Wall::default()
        },
    )]);
    for axis in [SOUTH, EAST] {
        let shown = |face: ObjectFace, facing: bool| {
            let mut view = view.clone();
            view.lighting.as_mut().unwrap().facing = facing;
            stand(&mut view, [5, 5], vec![face]);
            let scene = scene(&view);
            let up = scene
                .quads()
                .iter()
                .find(|quad| quad.semantic_id.0 == 5_000);
            let up = up.unwrap().light.unwrap().at.map(|at| at[2]);
            (on_face(&scene, 0, 0), on_face(&scene, 0, 1), up)
        };
        for facing in [false, true] {
            let flat = shown(side(axis), facing);
            assert!(flat.0.iter().all(|light| light[0] > 0.0));
            for out in [-0.4, -0.2, 0.0, 0.1, 0.45] {
                assert_eq!(
                    shown(rough(axis, out), facing),
                    flat,
                    "{axis} {out} {facing}"
                );
            }
        }
        // Without it, such a face loses what `facing` keeps off the others.
        let lost = ObjectFace {
            side: None,
            ..rough(axis, 0.0)
        };
        assert_ne!(shown(lost, true), shown(side(axis), true));
        assert_eq!(shown(lost, true), shown(lost, false));
    }
}

/// A lamp in a room behind rock, with a door beside the rock, does not light the
/// rock's outside; one in front does.
#[test]
fn a_lamp_behind_rough_rock_does_not_light_its_outside() {
    for axis in [SOUTH, EAST] {
        let lamp = |ahead: f64| {
            let mut at = [7.5, 7.5];
            at[axis] = 6.0 + ahead;
            let mut view = with_light(Light::new(at, 5.0, [1.0; 3]));
            // The door is right beside it, two tiles wide.
            let row = (2..=9).filter(|along| ![6, 7].contains(along));
            let row: Vec<_> = row
                .map(|along| {
                    (
                        if axis == SOUTH {
                            [along, 5]
                        } else {
                            [5, along]
                        },
                        solid(),
                    )
                })
                .collect();
            view.walls = walls(&row);
            stand(&mut view, [5, 5], vec![rough(axis, -0.3), rough(axis, 0.1)]);
            view
        };
        let (behind, ahead) = (lamp(-0.3), lamp(1.5));
        for part in 0..2 {
            let before = on_face(&scene(&behind), part, 0);
            assert!(before.iter().any(|light| light[0] > 0.1), "{before:?}");
            assert_eq!(on_face(&faced(&behind), part, 0), [[0.0; 4]; 4]);
            let before = on_face(&scene(&ahead), part, 0);
            assert!(before.iter().all(|light| light[0] > 0.2), "{before:?}");
            assert_eq!(on_face(&faced(&ahead), part, 0), before);
        }
    }
}

/// Two rocks in one line, one further back, look the same where they meet.
#[test]
fn neighbours_that_stand_back_differently_are_lit_alike_where_they_meet() {
    for axis in [SOUTH, EAST] {
        for facing in [false, true] {
            let other = if axis == SOUTH { [6, 5] } else { [5, 6] };
            let ends = [[5, 5], other].map(|tile| {
                let mut view = with_light(Light::new([7.25, 7.75], 5.0, [1.0; 3]));
                view.lighting.as_mut().unwrap().facing = facing;
                view.walls = walls(&[([5, 5], solid()), (other, solid())]);
                let out = if tile == [5, 5] { -0.02 } else { -0.33 };
                stand(&mut view, tile, vec![rough(axis, out)]);
                on_face(&scene(&view), 0, 0)
            });
            // `side` runs along x, and against y.
            let [own, next] = if axis == SOUTH { [1, 0] } else { [0, 1] };
            assert!(ends[0][own][0] > 0.2);
            near(ends[0][own][0], ends[1][next][0]);
        }
    }
}

/// Ground that shows under a foot that stands back is lit as the ground in
/// front of it, also from behind through a door, and not as the tile's own,
/// which shows the brighter of its two sides.
#[test]
fn level_faces_that_say_their_side_take_the_light_of_the_ground_in_front() {
    let mut view = with_light(Light::new([8.0, 5.5], 4.0, [1.0; 3]));
    view.lights
        .insert(2, Light::new([3.2, 5.2], 5.0, [0.0, 0.5, 1.0]));
    view.walls = walls(&[
        ([5, 5], solid()),
        (
            [5, 6],
            Wall {
                sides: [0, OPAQUE, 0, 0],
                ..Wall::default()
            },
        ),
    ]);
    let strip = |axis: usize| ObjectFace {
        corners: [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.0, 1.0]].map(|[x, y]| {
            if axis == SOUTH {
                [x, y, 0.0]
            } else {
                [y, x, 0.0]
            }
        }),
        normals: [[0.0, 0.0, 1.0]; 4],
        ..rough(axis, 0.0)
    };
    let own = flat(0.0, false);
    stand(&mut view, [5, 5], vec![strip(SOUTH), strip(EAST), own]);
    for scene in [scene(&view), faced(&view)] {
        let steps = scene.light().unwrap().steps();
        let shown = |part| on_face(&scene, part, 0);
        let [south, east, own] = [0, 1, 2].map(shown);
        // The corner in the middle and the ones along the edge.
        for (corner, along) in [(1, steps - 1), (2, 0)] {
            assert_eq!(south[corner], sample(&scene, [5, 6], [along, 0], 0));
            assert_eq!(east[corner], sample(&scene, [6, 5], [0, along], 0));
        }
        // From behind, past the end of the rock.
        assert!(south[2][2] > 0.1);
        assert!(east[1][0] > south[1][0] + 0.1);
        assert_eq!(own[2][0], east[1][0]);
    }
}

/// What sticks out of a wall is lit as the wall is.
#[test]
fn a_cap_is_lit_as_the_wall_under_it() {
    let art = ShapeArt {
        texture: texture(16, 16),
        rect: None,
    };
    let material = Material::new(art, 16.0);
    let wall = |south, east| WallShape {
        south,
        east,
        height: 40.0,
        base: 0.0,
        thickness: 0.25,
        material,
        coping: None,
        cap: Some(Cap {
            material: Material {
                tiles: [8.0, 8.0],
                ..material
            },
            height: 8.0,
            over: 0.1,
            ends: [false; 2],
            shade: 0.0,
            reach: 0.0,
        }),
        soften: 0.0,
    };
    let place = ShapePlace {
        tile: [5, 5],
        projection: Projection::Isometric {
            tile_width: 16,
            tile_height: 8,
        },
    };
    // A window in both walls, and a lamp behind them.
    let mut thin = Wall::default();
    (thin.sides[1], thin.sides[2]) = (128, 128);
    let mut view = with_light(Light::new([4.5, 4.75], 5.0, [1.0; 3]));
    view.lights
        .insert(2, Light::new([7.5, 7.0], 4.0, [0.0, 1.0, 0.5]));
    view.walls = walls(&[([5, 5], thin)]);
    for (shape, axis) in [
        (wall(WallSide::Solid, WallSide::Joined), SOUTH),
        (wall(WallSide::Joined, WallSide::Solid), EAST),
    ] {
        let faces = shape_faces(&place, &[Shape::Wall(shape)]).unwrap();
        let [edge] = faces
            .iter()
            .filter(|face| face.side.is_some())
            .collect::<Vec<_>>()[..]
        else {
            panic!("{faces:?}")
        };
        assert!(edge.corners.iter().all(|corner| corner[axis] == 1.1));
        let mut view = view.clone();
        stand(&mut view, [5, 5], vec![side(axis), *edge]);
        let (before, after) = (scene(&view), faced(&view));
        for scene in [&before, &after] {
            let [wall, edge] = [0, 1].map(|part| on_face(scene, part, 0));
            // Its corners go round from the top, those of `side` from the foot.
            assert_eq!(edge, [wall[3], wall[2], wall[1], wall[0]]);
        }
        assert!(on_face(&before, 1, 0)[0][0] > 0.2);
        assert_eq!(on_face(&after, 1, 0)[0][0], 0.0);
        assert!(on_face(&after, 1, 0)[0][1] > 0.1);
    }
}

/// Only faces right behind the tile they show the light of have a side that
/// faces away from it.
#[test]
fn other_faces_and_the_ground_keep_their_light() {
    let mut view = with_light(Light::new([5.5, 4.5], 4.0, [1.0; 3]));
    let own = ObjectFace {
        light_tile: [0, 0],
        ..side(SOUTH)
    };
    let jamb = ObjectFace {
        light_tile: [0, 1],
        ..side(EAST)
    };
    let level = ObjectFace {
        normals: [[0.0, 0.0, 1.0]; 4],
        ..side(SOUTH)
    };
    let slope = ObjectFace {
        normals: [[0.0, 1.0, 1.0]; 4],
        ..side(SOUTH)
    };
    let back = ObjectFace {
        normals: [[0.0, -1.0, 0.0]; 4],
        ..side(SOUTH)
    };
    // The side of an opening as wide as its tile, on the tile's own edge.
    let edge = ObjectFace {
        corners: side(EAST).corners.map(|[_, y, z]| [0.0, 0.75 + y / 4.0, z]),
        ..jamb
    };
    stand(&mut view, [5, 5], vec![own, jamb, level, slope, back, edge]);
    assert_eq!(faced(&view), scene(&view));
    // Set back into the wall it still has.
    let mut frame = side(SOUTH);
    for corner in &mut frame.corners {
        corner[1] = 0.75;
    }
    view.objects.last_mut().unwrap().faces = vec![frame];
    assert_eq!(on_face(&faced(&view), 0, 0), [[0.0; 4]; 4]);
}

#[test]
fn the_sun_does_not_light_the_side_it_is_behind() {
    let lit = |toward: [f32; 3], axis: usize| {
        let mut view = dark();
        view.lighting.as_mut().unwrap().tile_height = 16.0;
        let mut sky = Sky {
            open: [0.25; 3],
            ..Sky::default()
        };
        sky.lights[0] = Some(SkyLight::new(toward, [1.0; 3]));
        view.sky = Some(sky);
        stand(&mut view, [5, 5], vec![side(axis)]);
        (
            on_face(&scene(&view), 0, 0)[0][0],
            on_face(&faced(&view), 0, 0)[0][0],
        )
    };
    for (toward, south, east) in [
        ([0.0, 1.0, 1.0], 1.0, 0.5),
        ([1.0, 0.0, 1.0], 0.5, 1.0),
        ([-1.0, 1.0, 1.0], 1.0, 0.0),
        ([-1.0, -1.0, 1.0], 0.0, 0.0),
    ] {
        for (axis, part) in [(SOUTH, south), (EAST, east)] {
            let (before, after) = lit(toward, axis);
            near(before, (1.0_f32 + 0.0625).sqrt());
            near(after, (part + 0.0625_f32).sqrt());
        }
    }
}

/// What is kept between frames never shows, and the last level has room.
#[test]
fn faced_light_is_that_of_a_fresh_view_on_any_level() {
    let mut view = with_light(Light::new([5.5, 4.5], 4.0, [1.0; 3]));
    let last = i16::try_from(MAXIMUM_LEVELS - 1).unwrap();
    for number in 1..=last {
        add_level(&mut view, number, i32::from(number) * 8);
    }
    stand(&mut view, [5, 5], vec![side(SOUTH), side(EAST)]);
    for level in 0..=last {
        let place = [i64::from(level) % SIDE, i64::from(level) / SIDE];
        let mut wall = view.objects.last().unwrap().clone();
        wall.semantic_id = SemanticId(6_000 + u32::from(level.cast_unsigned()));
        (wall.tile, wall.level) = (place, level);
        view.objects.push(wall);
    }
    let all = faced(&view);
    assert_eq!(
        all.light().unwrap().levels(),
        2 * u32::try_from(MAXIMUM_LEVELS).unwrap()
    );
    assert_eq!(on_face(&all, 0, 0), [[0.0; 4]; 4]);

    view.levels.clear();
    view.objects.retain(|object| object.semantic_id.0 <= 5_000);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.lights = [(1, Some(view.lights[&1]))].into();
    world.frame(update, view.camera, 0).unwrap();
    for step in 0..12_u8 {
        let mut update = WorldUpdate::default();
        let mut lighting = view.lighting.unwrap();
        lighting.facing = step % 4 != 3;
        update.lighting = Some(Some(lighting));
        view.lighting = Some(lighting);
        let light = Light::new([5.5, 3.5 + f64::from(step) / 2.0], 4.0, [1.0; 3]);
        update.lights = [(1, Some(light))].into();
        view.lights.insert(1, light);
        view.camera.center[0] += 0.75;
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert_eq!(kept.light(), scene(&view).light(), "step {step}");
        assert_eq!(kept.quads(), scene(&view).quads(), "step {step}");
    }
}

/// A level face over all of a tile, at a height, in the tile's own light.
fn flat(height: f32, wall_top: bool) -> ObjectFace {
    ObjectFace {
        corners: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]].map(|[x, y]| [x, y, height]),
        normals: [[0.0, 0.0, 1.0]; 4],
        light_tile: [0, 0],
        wall_top,
        ..side(SOUTH)
    }
}

/// The light one of object 5,000's faces shows at its corners.
fn shown(scene: &SceneBundle, part: u16) -> [f32; 4] {
    let mut quads = scene.quads().iter();
    let quad = quads.find(|quad| quad.semantic_id == SemanticId(5_000) && quad.part == part);
    let blends = quad.unwrap().light.unwrap().at;
    let [ground, raised] = [0, 1].map(|plane| on_face(scene, part, plane));
    std::array::from_fn(|corner| {
        let [ground, raised] = [ground, raised].map(|plane| plane[corner][0]);
        ground + (raised - ground) * blends[corner][2].clamp(0.0, 1.0)
    })
}

/// A wall 48 high that slants from (3, 7) to (7, 3), all corners, and these
/// faces on a tile. Light fades up to twice as high.
fn slanted(tile: [i64; 2], faces: Vec<ObjectFace>, toward: [f32; 3]) -> WorldView {
    let mut view = dark();
    let lighting = view.lighting.as_mut().unwrap();
    (lighting.tile_height, lighting.fade_height) = (36.0, 96.0);
    add_level(&mut view, 1, 48);
    let corner = Wall {
        sides: [0, OPAQUE, OPAQUE, 0],
        ..Wall::default()
    };
    view.walls = walls(&[3, 4, 5, 6, 7].map(|x| ([x, 10 - x], corner)));
    let mut sky = Sky::default();
    sky.lights[0] = Some(SkyLight {
        softness: 0.0,
        ..SkyLight::new(toward, [1.0; 3])
    });
    view.sky = Some(sky);
    stand(&mut view, tile, faces);
    view
}

/// Along the ground, and nearly straight down.
const SUNS: [[f32; 3]; 5] = [
    [1.0, 1.0, 1.0],
    [1.0, 0.5, 0.2],
    [0.2, 0.25, 1.3],
    [-1.0, 0.2, 0.1],
    [0.0, -1.0, 0.5],
];

fn assert_near(now: [f32; 4], expected: [f32; 4], what: &str) {
    for (a, b) in now.into_iter().zip(expected) {
        assert!((a - b).abs() < 2.0e-3, "{what}: {now:?} for {expected:?}");
    }
}

#[test]
fn the_top_of_a_wall_is_not_shaded_by_walls_of_its_level() {
    let faces = || vec![flat(48.0, true), flat(24.0, true), flat(0.0, true)];
    for toward in SUNS {
        // A corner of the wall, the post where two of them meet behind it, and
        // a tile whose walls all belong to its neighbours.
        for tile in [[5, 5], [4, 5], [6, 5]] {
            let what = format!("{toward:?} {tile:?}");
            let view = slanted(tile, faces(), toward);
            let lit = scene(&view);
            assert_near(shown(&lit, 0), [1.0; 4], &what);
            // Lower ones take more of the ground's light, evenly.
            let ground = shown(&lit, 2);
            let half = ground.map(|ground| f32::midpoint(ground, 1.0));
            assert_near(shown(&lit, 1), half, &what);
            let plain = scene(&slanted(tile, vec![flat(0.0, false)], toward));
            assert_near(ground, shown(&plain, 0), &what);
        }
    }
    // A wall may be as high as light fades, or higher.
    for fade_height in [12.0, 48.0] {
        let mut view = slanted([4, 5], faces(), SUNS[0]);
        view.lighting.as_mut().unwrap().fade_height = fade_height;
        let lit = scene(&view);
        assert_near(shown(&lit, 0), [1.0; 4], "at the top");
        let half = shown(&lit, 2).map(|ground| f32::midpoint(ground, 1.0));
        assert_near(shown(&lit, 1), half, "half way");
    }
}

#[test]
fn walls_and_floors_above_shade_the_top_of_a_wall() {
    // A wall on the next storey, a tile away towards the sun.
    let mut view = slanted([5, 5], vec![flat(48.0, true)], [1.0, 0.0, 1.0]);
    let above = |tile, wall| walls(&[(tile, wall)]).remove(&0).unwrap();
    let solid = Wall {
        body: OPAQUE,
        ..Wall::default()
    };
    view.walls.insert(1, above([6, 5], solid));
    assert_near(shown(&scene(&view), 0), [0.0; 4], "beside a wall");
    let floor = Wall {
        floor: OPAQUE,
        ..Wall::default()
    };
    view.walls.insert(1, above([5, 5], floor));
    assert_near(shown(&scene(&view), 0), [0.0; 4], "below a floor");
    view.walls.insert(1, above([4, 5], solid));
    assert_near(shown(&scene(&view), 0), [1.0; 4], "before a wall");
    // One that the sun on the ground passes below.
    let faces = vec![flat(48.0, true), flat(0.0, false)];
    let mut view = slanted([8, 5], faces, [1.0, 0.0, 0.3]);
    view.walls.insert(1, above([9, 5], solid));
    let lit = scene(&view);
    assert_near(shown(&lit, 0), [0.0; 4], "beside a wall farther up");
    assert_near(shown(&lit, 1), [1.0; 4], "below that wall");
    // Rock as high as its storey shows its own top, not what is beside it.
    let mut view = slanted([5, 5], vec![flat(48.0, true)], [0.0, 0.0, 1.0]);
    view.walls = walls(&[([5, 5], solid)]);
    let roofs = walls(&[([6, 5], floor), ([5, 6], floor)]).remove(&0);
    view.walls.insert(1, roofs.unwrap());
    assert_near(shown(&scene(&view), 0), [1.0; 4], "on rock");
}

/// Rows of tiles with the same walls.
fn rows(rows: std::ops::Range<i64>, wall: Wall) -> Arc<WallField> {
    let tiles = rows.flat_map(|y| (0..SIDE).map(move |x| ([x, y], wall)));
    walls(&tiles.collect::<Vec<_>>()).remove(&0).unwrap()
}

/// A walk three tiles deep with a wall behind it and a floor over it, open to the
/// south, and faces on one of its rows.
fn covered_walk(row: i64, faces: Vec<ObjectFace>, toward: [f32; 3], floor: u8) -> WorldView {
    // Off the diagonal, so that x and y cannot be mixed up.
    let mut view = slanted([9, row], faces, toward);
    let back = Wall {
        sides: [OPAQUE, 0, 0, 0],
        ..Wall::default()
    };
    let floor = Wall {
        floor,
        ..Wall::default()
    };
    view.walls.insert(0, rows(4..5, back));
    view.walls.insert(1, rows(4..7, floor));
    view
}

/// Somebody upstairs who casts a shadow, on one tile or in the middle of more.
fn guest(view: &mut WorldView, tile: [i64; 2], footprint: [u16; 2], strength: f32) {
    let ground = view.objects[0].animation.frames[0].texture;
    view.objects.push(WorldObject {
        level: 1,
        footprint,
        shadow: Some(Shadow {
            height: 40.0,
            radius: 0.35,
            strength,
        }),
        ..WorldObject::new(SemanticId(6_000), tile, 3, Anchor::Standing, ground)
    });
}

#[test]
fn a_wall_top_under_a_floor_keeps_the_light_on_the_ground() {
    for toward in [
        [0.0, 1.0, 0.3],
        [0.0, 1.0, 1.0],
        [0.3, 1.0, 0.6],
        [0.0, 1.0, -1.0],
    ] {
        for (row, top) in [6, 5]
            .into_iter()
            .flat_map(|row| [12.0, 24.0, 36.0, 48.0].map(|top| (row, top)))
        {
            let faces = vec![flat(top, true), flat(top, false), flat(0.0, false)];
            let mut view = covered_walk(row, faces, toward, OPAQUE);
            view.sky.as_mut().unwrap().open = [0.3; 3];
            let lit = scene(&view);
            let what = format!("{toward:?}, row {row}, {top} high");
            let [marked, plain, ground] = [0, 1, 2].map(|part| shown(&lit, part));
            assert_near(marked, ground, &what);
            for (marked, plain) in marked.into_iter().zip(plain) {
                assert!(marked >= plain - 1.0e-3, "{what}: {marked} for {plain}");
            }
        }
    }
}

/// Levels may begin at the same height. Which of them has the floor does not
/// matter, nor that one comes or goes.
#[test]
fn a_level_without_a_floor_between_a_wall_top_and_one_changes_nothing() {
    let faces = vec![flat(48.0, true), flat(24.0, true), flat(0.0, false)];
    let mut view = slanted([5, 5], faces, [0.0, 1.0, 0.3]);
    let floor = Wall {
        floor: OPAQUE,
        ..Wall::default()
    };
    view.walls = walls(&[4, 5, 6].map(|x| ([x, 5], floor)));
    let floor = view.walls.remove(&0).unwrap();
    view.walls.insert(2, Arc::clone(&floor));
    add_level(&mut view, 2, 48);
    let between = view.levels[&1].clone();
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.sky = Some(view.sky);
    update.walls.insert(2, Some(floor));
    update.levels.insert(2, Some(view.levels[&2].clone()));
    update.levels.insert(1, Some(between.clone()));
    for comes in [true, false, true] {
        view.levels.remove(&1);
        if comes {
            view.levels.insert(1, between.clone());
        }
        update.levels.insert(1, comes.then(|| between.clone()));
        let kept = world.frame(std::mem::take(&mut update), view.camera, 0);
        let kept = kept.unwrap();
        for part in 0..3 {
            assert_near(shown(&kept, part), [1.0; 4], "under the floor");
        }
        assert!(kept.light() == scene(&view).light(), "{comes}");
    }
}

/// Under a floor on (5, 5), beside a solid tile upstairs that takes the sun from
/// the storey's top but not from the ground.
fn under(floor: u8) -> WorldView {
    let mut view = slanted(
        [5, 5],
        vec![flat(48.0, true), flat(0.0, false)],
        [1.0, 0.0, 0.3],
    );
    let floor = Wall {
        floor,
        ..Wall::default()
    };
    let solid = Wall {
        body: OPAQUE,
        ..Wall::default()
    };
    view.walls = walls(&[([5, 5], floor), ([8, 5], solid)]);
    let upstairs = view.walls.remove(&0).unwrap();
    view.walls.insert(1, upstairs);
    view
}

#[test]
fn a_floor_that_fades_leaves_a_wall_top_step_by_step() {
    for floor in [255, 200, 128, 64, 16, 2, 1, 0] {
        let lit = scene(&under(floor));
        assert_near(shown(&lit, 1), [1.0; 4], "ground");
        let share = (f32::from(floor) / 255.0).sqrt();
        assert_near(shown(&lit, 0), [share; 4], &format!("floor {floor}"));
        // The shadow of somebody on that floor makes it no brighter, and takes
        // nothing of the light from the ground.
        for strength in [0.01, 1.0] {
            let mut view = under(floor);
            guest(&mut view, [6, 5], [1, 1], strength);
            let what = format!("floor {floor}, shadow {strength}");
            assert_near(shown(&scene(&view), 0), [share; 4], &what);
        }
    }
}

/// With somebody on that floor, the light at the storey's top is that on the
/// ground as far as the floor stops light, or more, and never more than the
/// brighter of the ground's and its own. Somebody beside or below the floor can
/// shade the ground alone, which leaves the top its light, as without a floor.
#[test]
fn somebody_on_the_floor_over_a_wall_top_shades_it_as_the_ground() {
    let people = [
        ([8, 6], [2, 2], 0),
        ([8, 5], [2, 2], 0),
        ([9, 5], [1, 1], 0),
        ([9, 6], [1, 1], 0),
        // A little sunk into the floor.
        ([9, 6], [1, 1], -2),
    ];
    let mut shaded = 0;
    for floor in [OPAQUE, 90] {
        let share = f32::from(floor) / 255.0;
        let own = (1.0 - share).sqrt();
        for toward in [
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
            [0.0, 1.0, 0.3],
            [0.3, 1.0, 0.6],
        ] {
            for (row, (tile, footprint, z)) in [5, 6]
                .into_iter()
                .flat_map(|row| people.map(|who| (row, who)))
            {
                for strength in [0.5, 1.0] {
                    let faces = vec![flat(48.0, true), flat(0.0, false)];
                    let mut view = covered_walk(row, faces, toward, floor);
                    let alone = shown(&scene(&view), 1);
                    guest(&mut view, tile, footprint, strength);
                    view.objects.last_mut().unwrap().z = z;
                    let lit = scene(&view);
                    let [top, ground] = [0, 1].map(|part| shown(&lit, part));
                    let what = format!("{floor} {toward:?} {row} {tile:?} {z}: {top:?} {ground:?}");
                    for (top, ground) in top.into_iter().zip(ground) {
                        assert!(top >= ground * share.sqrt() - 2.0e-3, "{what}");
                        assert!(top <= ground.max(own) + 2.0e-3, "{what}");
                    }
                    shaded += u32::from(alone != ground);
                }
            }
        }
    }
    assert!(shaded > 10, "{shaded}");
    // Straight below somebody on a clear floor, it is as dark as the ground.
    let faces = vec![flat(48.0, true), flat(24.0, true), flat(0.0, false)];
    let mut view = covered_walk(6, faces, [0.0, 0.0, 1.0], 90);
    guest(&mut view, [8, 6], [2, 2], 1.0);
    let lit = scene(&view);
    for part in 0..3 {
        assert!(shown(&lit, part)[3] < 2.0e-3, "{part}");
    }
}

/// It is the brighter of its own light and what it has from the ground, and only
/// a floor right over it counts.
#[test]
fn a_wall_top_under_a_clear_floor_keeps_its_own_light() {
    let faces = || vec![flat(48.0, true), flat(0.0, false)];
    let clear: f32 = 1.0 - 90.0 / 255.0;
    // The wall behind it shades the ground.
    let lit = scene(&covered_walk(4, faces(), [0.0, -1.0, 1.0], 90));
    assert_near(shown(&lit, 1), [0.0; 4], "ground in the shade");
    assert_near(shown(&lit, 0), [clear.sqrt(); 4], "through the floor");
    // The sun comes in below the floor.
    let lit = scene(&covered_walk(6, faces(), [0.0, 1.0, 1.0], 90));
    assert_near(shown(&lit, 1), [1.0; 4], "ground in the sun");
    let both = clear + (1.0 - clear) * (1.0 - clear);
    assert_near(shown(&lit, 0), [both.sqrt(); 4], "from both");
    // A roof two storeys up, and no floor in between.
    let mut view = covered_walk(5, faces(), [0.0, 1.0, 0.3], 0);
    add_level(&mut view, 2, 96);
    let solid = Wall {
        body: OPAQUE,
        ..Wall::default()
    };
    let roof = Wall {
        floor: OPAQUE,
        ..Wall::default()
    };
    view.walls.insert(1, rows(7..8, solid));
    view.walls.insert(2, rows(4..6, roof));
    let lit = scene(&view);
    assert_near(shown(&lit, 1), [1.0; 4], "ground below a roof");
    assert_near(shown(&lit, 0), [0.0; 4], "a roof farther up");
}

#[test]
fn only_taller_objects_shade_the_top_of_a_wall() {
    // Off the diagonal, so that x and y cannot be mixed up.
    let shaded = |height| {
        let mut view = slanted([4, 6], vec![flat(48.0, true)], [1.0, 0.0, 1.0]);
        let ground = view.objects[0].animation.frames[0].texture;
        view.objects.push(WorldObject {
            shadow: Some(Shadow {
                height,
                radius: 0.8,
                strength: 1.0,
            }),
            ..WorldObject::new(SemanticId(6_000), [5, 6], 3, Anchor::Standing, ground)
        });
        shown(&scene(&view), 0).into_iter().fold(1.0, f32::min)
    };
    assert_eq!(shaded(46.0), 1.0);
    assert!(shaded(90.0) < 0.7);
}

#[test]
fn how_high_a_storey_is_decides_what_a_wall_top_shows() {
    let half = |scene: &SceneBundle, part| {
        let ground = shown(scene, 2);
        let half = ground.map(|ground| f32::midpoint(ground, 1.0));
        assert_near(shown(scene, part), half, "half way");
        assert!(ground[2] < 0.1, "{ground:?}");
    };
    let faces = |top: f32| vec![flat(top, true), flat(top / 2.0, true), flat(0.0, true)];
    let sun = SUNS[0];
    // Height units of two pixels.
    let mut view = slanted([5, 5], faces(48.0), sun);
    view.stretch.pixels_per_unit = 2.0;
    add_level(&mut view, 1, 24);
    half(&scene(&view), 1);
    // What the object is raised by counts.
    let mut view = slanted([5, 5], vec![flat(24.0, true); 3], sun);
    let mut low = view.objects.pop().unwrap();
    low.faces[0] = flat(36.0, true);
    low.faces[2] = flat(-12.0, true);
    low.faces[1] = flat(12.0, true);
    low.z = 12;
    view.objects.push(low);
    half(&scene(&view), 1);
    assert_near(shown(&scene(&view), 0), [1.0; 4], "raised");
    // Between two levels, up from the lower one, whether that is given or not.
    for (level, next) in [(1, 2), (-1, 0)] {
        let mut view = slanted([5, 5], faces(40.0), sun);
        view.levels.clear();
        add_level(&mut view, level, i32::from(level) * 40);
        if next != 0 {
            add_level(&mut view, next, 80);
        }
        let own = view.walls.remove(&0).unwrap();
        view.walls.insert(level, own);
        view.objects.last_mut().unwrap().level = level;
        half(&scene(&view), 1);
        assert_near(shown(&scene(&view), 0), [1.0; 4], "on another level");
    }
    // On the highest level, as the sky says.
    let mut view = slanted([5, 5], faces(48.0), sun);
    view.levels.clear();
    view.sky.as_mut().unwrap().wall_height = 48.0;
    half(&scene(&view), 1);
}

#[test]
fn marked_faces_that_no_storey_measures_show_what_others_do() {
    let same = |change: &dyn Fn(&mut WorldView), height: f32| {
        let [marked, plain] = [true, false].map(|mark| {
            let mut view = slanted([5, 5], vec![flat(height, mark)], SUNS[0]);
            view.lights.insert(1, lamp([5.5, 4.5], 20.0));
            change(&mut view);
            scene(&view)
        });
        assert_eq!(marked.light(), plain.light());
        assert_eq!(marked.quads(), plain.quads());
    };
    // Above the top of its storey, without a storey, and without a sky.
    same(&|_| {}, 49.0);
    same(
        &|view| {
            view.levels.clear();
            view.sky.as_mut().unwrap().wall_height = 0.0;
        },
        24.0,
    );
    same(&|view| view.sky = None, 48.0);
    // Below the ground of a storey of next to no height.
    let mut view = slanted([5, 5], vec![flat(-8.0, true)], SUNS[0]);
    view.levels.clear();
    view.sky.as_mut().unwrap().wall_height = 1.0e-4;
    scene(&view);
    // With more levels than a field has room for.
    same(
        &|view| {
            view.lighting.as_mut().unwrap().facing = true;
            // Low storeys, so that all of them are in view.
            add_level(view, 1, 8);
            let wall = view.objects.last().unwrap().clone();
            for level in 1..MAXIMUM_LEVELS {
                let level = i16::try_from(level).unwrap();
                add_level(view, level, i32::from(level) * 8);
                view.objects.push(WorldObject {
                    semantic_id: SemanticId(6_000 + level as u32),
                    level,
                    faces: vec![side(SOUTH), wall.faces[0]],
                    ..wall.clone()
                });
            }
        },
        8.0,
    );
}

/// All but the marked faces, and the light they show, stay as they are: a
/// table, a slope, upright faces, standing art and the ground.
#[test]
fn marked_faces_change_no_other_light() {
    let slope = ObjectFace {
        corners: [
            [0.0, 0.0, 24.0],
            [1.0, 0.0, 24.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        ..flat(0.0, false)
    };
    for fade_height in [24.0, 96.0] {
        let [marked, plain] = [true, false].map(|mark| {
            let others = vec![flat(24.0, false), slope, side(SOUTH), side(EAST)];
            let mut view = slanted([5, 5], others, SUNS[0]);
            view.lighting.as_mut().unwrap().fade_height = fade_height;
            view.lights.insert(1, lamp([5.5, 4.5], 20.0));
            let ground = view.objects[0].animation.frames[0].texture;
            view.objects.push(WorldObject::new(
                SemanticId(6_000),
                [4, 6],
                3,
                Anchor::Standing,
                ground,
            ));
            let id = SemanticId(7_000);
            view.objects.push(WorldObject {
                faces: vec![flat(48.0, mark), flat(24.0, mark)],
                ..WorldObject::new(id, [5, 5], 3, Anchor::Standing, ground)
            });
            scene(&view)
        });
        let [with, without] = [&marked, &plain].map(|scene| scene.light().unwrap());
        assert_eq!(with.levels(), without.levels() + 1);
        assert_eq!(
            with.samples()[..without.samples().len()],
            *without.samples()
        );
        let others = |scene: &SceneBundle| {
            let quads = scene.quads().iter().copied();
            quads
                .filter(|quad| quad.semantic_id != SemanticId(7_000))
                .collect::<Vec<_>>()
        };
        assert_eq!(others(&marked), others(&plain));
    }
}

#[test]
fn lamps_light_a_marked_face_as_they_do_any() {
    for (position, height) in [([5.5, 7.5], 90.0), ([5.5, 4.5], 16.0), ([3.5, 3.5], 40.0)] {
        for top in [12.0, 24.0, 48.0] {
            let mut view = slanted([5, 5], vec![flat(top, true), flat(top, false)], SUNS[0]);
            view.sky = Some(Sky::default());
            view.sky.as_mut().unwrap().wall_height = 48.0;
            view.lights.insert(1, lamp(position, height));
            let lit = scene(&view);
            let what = format!("{position:?} {height} {top}");
            assert_near(shown(&lit, 0), shown(&lit, 1), &what);
        }
    }
}

/// A town of storeys 48 high under a sun, on a screen of so many pixels. On each
/// level a wall slants past its middle, with a marked top on every tile. Object
/// 5,000 is one on the ground, where alone they stop light.
fn town(storeys: i16, [width, height]: [u32; 2]) -> WorldView {
    let faces = vec![flat(48.0, true), side(SOUTH), side(EAST)];
    let mut view = slanted([5, 5], faces, SUNS[0]);
    view.lighting.as_mut().unwrap().facing = true;
    view.sky.as_mut().unwrap().wall_height = 48.0;
    view.levels.clear();
    let wall = view.objects.pop().unwrap();
    // Enough of the ground to reach the edges of the screen.
    let ground = view.objects[0].clone();
    view.objects.clear();
    for index in 0..80 * 80 {
        view.objects.push(WorldObject {
            semantic_id: SemanticId(100_000 + index as u32),
            tile: [index % 80, index / 80].map(|side| side * 3 - 115),
            ..ground.clone()
        });
    }
    for level in 0..storeys {
        if level > 0 {
            add_level(&mut view, level, i32::from(level) * 48);
        }
        for x in 3..=7 {
            let id = if (level, x) == (0, 5) {
                5_000
            } else {
                6_000 + 10 * level as u32 + x as u32
            };
            view.objects.push(WorldObject {
                semantic_id: SemanticId(id),
                level,
                tile: [x, 10 - x],
                ..wall.clone()
            });
        }
    }
    view.camera.projection = Projection::Isometric {
        tile_width: 64,
        tile_height: 32,
    };
    (view.camera.width, view.camera.height) = (width, height);
    view
}

/// A field that no longer had room for them would show the walls' shadow.
#[test]
fn wall_tops_stay_lit_while_the_camera_walks() {
    for size in [[2_560, 1_300], [2_560, 1_440], [3_840, 2_160]] {
        let mut view = town(3, size);
        // Light on tops takes nothing from the rest.
        let mut plain = view.clone();
        for face in plain
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.faces)
        {
            face.wall_top = false;
        }
        let mut sizes = std::collections::BTreeSet::new();
        for step in 0..8 {
            view.camera.center = [3.5 + f64::from(step) / 4.0, 5.5];
            plain.camera.center = view.camera.center;
            let [lit, plain] = [&view, &plain].map(scene);
            assert_near(shown(&lit, 0), [1.0; 4], &format!("{size:?} {step}"));
            assert!(shown(&plain, 0)[2] < 0.1, "{size:?} {step}");
            let [field, main] = [&lit, &plain].map(|scene| scene.light().unwrap());
            assert_eq!((main.levels(), field.levels()), (6, 9));
            assert_eq!(
                (field.size(), field.steps()),
                (main.size(), main.steps()),
                "{size:?} {step}"
            );
            sizes.insert(field.size());
        }
        assert!(sizes.len() > 1, "{sizes:?}");
    }
}

#[test]
fn a_far_storey_coming_into_view_changes_no_wall_top() {
    let mut view = town(3, [2_560, 1_440]);
    for object in &mut view.objects {
        if object.level == 2 {
            object.tile[0] += 55;
        }
    }
    let mut layers = std::collections::BTreeSet::new();
    for step in 0..12 {
        view.camera.center = [3.5 + 2.0 * f64::from(step), 5.5];
        let lit = scene(&view);
        assert_near(shown(&lit, 0), [1.0; 4], &format!("{step}"));
        layers.insert(lit.light().unwrap().levels());
    }
    assert_eq!(layers.into_iter().collect::<Vec<_>>(), [6, 9]);
}

/// With `facing`, 42 levels are the most that all have room for tops. It is the
/// levels a view has that count, not those it shows.
#[test]
fn how_many_levels_a_view_has_decides_whether_it_shows_wall_tops() {
    for (levels, facing, lit) in [(42, true, true), (43, true, false), (64, false, true)] {
        let mut view = slanted([5, 5], vec![flat(48.0, true)], SUNS[0]);
        view.lighting.as_mut().unwrap().facing = facing;
        for level in 2..levels {
            add_level(&mut view, level, i32::from(level) * 48);
        }
        let shown = shown(&scene(&view), 0);
        assert_eq!(shown[2] > 0.99, lit, "{levels} {facing}: {shown:?}");
    }
}

/// Upright faces, tops on two levels of unequal height, and a lamp upstairs.
#[test]
fn wall_tops_on_two_levels_show_their_own_light_beside_faces() {
    let mut view = slanted([5, 5], vec![flat(48.0, true), side(SOUTH)], SUNS[0]);
    view.lighting.as_mut().unwrap().facing = true;
    view.sky.as_mut().unwrap().wall_height = 24.0;
    let own = Arc::clone(&view.walls[&0]);
    view.walls.insert(1, own);
    let lower = view.objects.pop().unwrap();
    let upper = WorldObject {
        level: 1,
        faces: vec![flat(24.0, true), side(SOUTH), flat(24.0, false)],
        ..lower.clone()
    };
    let other = |object: &WorldObject| WorldObject {
        semantic_id: SemanticId(6_000),
        ..object.clone()
    };
    let with = |objects: [WorldObject; 2]| {
        let mut view = view.clone();
        view.objects.extend(objects);
        view
    };
    let mut upstairs = with([other(&lower), upper.clone()]);
    assert_near(shown(&scene(&upstairs), 0), [1.0; 4], "the upper one");
    let light = Light {
        level: 1,
        ..lamp([5.5, 4.5], 10.0)
    };
    upstairs.lights.insert(1, light);
    upstairs.sky.as_mut().unwrap().lights = Default::default();
    let lit = scene(&upstairs);
    assert_near(shown(&lit, 0), shown(&lit, 2), "in the lamp's light");
    let mut downstairs = with([lower, other(&upper)]);
    downstairs.walls.remove(&1);
    assert_near(shown(&scene(&downstairs), 0), [1.0; 4], "the lower one");
}

#[test]
fn wall_tops_take_fog_and_ambient_shares_as_other_faces_do() {
    let mut view = slanted([5, 5], vec![flat(48.0, true), flat(48.0, false)], SUNS[0]);
    view.sky.as_mut().unwrap().lights = Default::default();
    view.lighting.as_mut().unwrap().ambient = [0.5; 3];
    let side = SIDE as u32;
    let known = |x| [Visibility::Visible, Visibility::Remembered][usize::from(x >= 6)];
    view.fog.insert(
        0,
        Arc::new(FogField {
            origin: [0, 0],
            width: side,
            height: side,
            tiles: (0..side * side).map(|index| known(index % side)).collect(),
        }),
    );
    view.ambient.insert(
        0,
        Arc::new(AmbientField {
            origin: [0, 0],
            width: side,
            height: side,
            tiles: vec![[100; 3]; (side * side) as usize],
        }),
    );
    let lit = scene(&view);
    for plane in [0, 1] {
        let marked = on_face(&lit, 0, plane);
        assert_eq!(marked, on_face(&lit, 1, plane));
        // Both are there: some light, and some of it greyed by the fog.
        assert!(marked.iter().all(|light| light[0] > 0.0));
        assert!(marked.iter().any(|light| light[3] > 0.0));
    }
}

#[test]
fn a_wall_top_partly_in_shade_over_even_ground_shows_both() {
    let solid = Wall {
        body: OPAQUE,
        ..Wall::default()
    };
    let mut view = slanted([5, 5], vec![flat(48.0, true)], [-9.0, -10.0, 2.0]);
    // Below the top, so that the light high up is as dark as the ground.
    view.lighting.as_mut().unwrap().fade_height = 24.0;
    let around = (0..SIDE * SIDE).map(|index| [index % SIDE, index / SIDE]);
    let around = around.filter(|tile| *tile != [5, 5]);
    view.walls = walls(&around.map(|tile| (tile, solid)).collect::<Vec<_>>());
    let above = walls(&[([6, 5], solid), ([4, 4], solid)]).remove(&0);
    view.walls.insert(1, above.unwrap());
    assert_near(shown(&scene(&view), 0), [0.0, 1.0, 0.0, 0.0], "in part");
}

/// One on the ground of a storey without height, and one partly above its own.
#[test]
fn marked_faces_at_odd_heights_show_what_others_do() {
    let slope = |mark| ObjectFace {
        corners: [
            [0.0, 0.0, 60.0],
            [1.0, 0.0, 60.0],
            [1.0, 1.0, 30.0],
            [0.0, 1.0, 30.0],
        ],
        ..flat(0.0, mark)
    };
    let [marked, plain] = [true, false].map(|mark| {
        let mut level = slanted([5, 5], vec![flat(0.0, mark)], SUNS[0]);
        level.levels.clear();
        level.sky.as_mut().unwrap().wall_height = 0.0;
        [level, slanted([5, 5], vec![slope(mark)], SUNS[0])].map(|view| scene(&view))
    });
    for (marked, plain) in marked.iter().zip(&plain) {
        assert_eq!(marked.quads(), plain.quads());
        assert_eq!(marked.light(), plain.light());
    }
}

/// The light of the sun's next place is worked out ahead, also on a top that
/// came later than the rest of it.
#[test]
fn a_sun_moves_on_over_wall_tops_without_a_long_frame() {
    let mut view = slanted([5, 5], Vec::new(), SUNS[0]);
    let cap = WorldObject {
        faces: vec![flat(48.0, true)],
        ..view.objects.pop().unwrap()
    };
    let sun = |toward, next| {
        let light = SkyLight {
            softness: 0.0,
            next,
            ..SkyLight::new(toward, [1.0; 3])
        };
        let mut sky = view.sky.unwrap();
        sky.lights[0] = Some(light);
        Some(Some(sky))
    };
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = sun(SUNS[0], Some(SUNS[1]));
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    first.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
    let mut put = WorldUpdate::default();
    put.put(cap);
    for update in [first, put] {
        world.frame(update, view.camera, 0).unwrap();
        for _ in 0..130 {
            world.frame(WorldUpdate::default(), view.camera, 0).unwrap();
        }
    }
    crate::sky::TRACED.take();
    let update = WorldUpdate {
        sky: sun(SUNS[1], None),
        ..WorldUpdate::default()
    };
    world.frame(update, view.camera, 0).unwrap();
    assert_eq!(crate::sky::TRACED.take(), 0);
}

#[test]
fn a_new_height_of_a_storey_lights_kept_wall_tops_anew() {
    // Nothing of a dark sky changes with it, only what the lamp lights and how
    // much of that shows at a height.
    let mut view = slanted([5, 5], vec![flat(24.0, true)], SUNS[0]);
    view.sky = Some(Sky {
        open: [0.0; 3],
        ..Sky::default()
    });
    view.lights.insert(1, lamp([5.5, 4.5], 16.0));
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    first.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
    first.lights.insert(1, Some(view.lights[&1]));
    let mut before = world.frame(first, view.camera, 0).unwrap();
    for elevation in [60, 61, 40, 48, 47] {
        add_level(&mut view, 1, elevation);
        let level = Some(Arc::clone(&view.levels[&1]));
        let update = WorldUpdate {
            levels: [(1, level)].into(),
            ..WorldUpdate::default()
        };
        let kept = world.frame(update, view.camera, 0).unwrap();
        let fresh = scene(&view);
        assert_eq!(kept.quads(), fresh.quads(), "{elevation}");
        assert_eq!(kept.light(), fresh.light(), "{elevation}");
        assert_ne!(kept.light(), before.light(), "{elevation}");
        before = kept;
    }
}

#[test]
fn a_wall_top_that_comes_back_is_lit_again() {
    let mut view = slanted([5, 5], vec![flat(48.0, true)], SUNS[0]);
    let cap = view.objects.last().unwrap().clone();
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    first.levels.insert(1, Some(Arc::clone(&view.levels[&1])));
    world.frame(first, view.camera, 0).unwrap();
    // A sun of another colour, from the same side: its light is put together
    // anew from what is kept, without the top.
    view.sky.as_mut().unwrap().lights[0].as_mut().unwrap().color = [0.5; 3];
    let mut gone = WorldUpdate {
        sky: Some(view.sky),
        ..WorldUpdate::default()
    };
    gone.remove(cap.semantic_id);
    world.frame(gone, view.camera, 0).unwrap();
    let mut back = WorldUpdate::default();
    back.put(cap);
    let kept = world.frame(back, view.camera, 0).unwrap();
    assert_near(shown(&kept, 0), [0.5; 4], "back");
    assert_eq!(kept.light(), scene(&view).light());
}

#[test]
#[allow(clippy::too_many_lines)] // One kind of change after another.
fn kept_wall_tops_are_those_of_a_fresh_view() {
    let mut view = slanted([5, 5], vec![flat(48.0, true)], SUNS[0]);
    let texture = view.objects[0].animation.frames[0].texture;
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut first = changes(&view);
    first.sky = Some(view.sky);
    first.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    // Two levels that begin at the same height.
    add_level(&mut view, 2, 48);
    for (number, level) in &view.levels {
        first.levels.insert(*number, Some(Arc::clone(level)));
    }
    world.frame(first, view.camera, 0).unwrap();
    // Small, so that fields grow, shrink and move.
    (view.camera.width, view.camera.height) = (120, 100);
    let mut state = 5_u32;
    let mut next = |bound: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % bound
    };
    let mut topped = 0;
    for step in 0..600_u64 {
        let mut update = WorldUpdate::default();
        match next(9) {
            0 | 1 => {
                // One of a few walls comes, moves, changes or goes.
                let id = SemanticId(6_000 + next(4));
                view.objects.retain(|object| object.semantic_id != id);
                if next(4) == 0 {
                    update.remove(id);
                } else {
                    let tile = [next(12), next(12)].map(i64::from);
                    let faces = vec![flat(12.0 * next(6) as f32, next(4) > 0), side(SOUTH)];
                    let object = WorldObject {
                        faces,
                        level: [0, 0, 0, 2][next(4) as usize],
                        shadow: (next(3) == 0).then_some(Shadow {
                            height: 70.0,
                            radius: 0.4,
                            strength: 0.8,
                        }),
                        ..WorldObject::new(id, tile, 3, Anchor::Standing, texture)
                    };
                    view.objects.push(object.clone());
                    // As a kept world has them, which decides what draws first.
                    view.objects.sort_by_key(|object| object.semantic_id);
                    update.put(object);
                }
            }
            2 => {
                let mut sky = view.sky.unwrap();
                sky.wall_height = 24.0 * next(3) as f32;
                sky.open = [0.2 * next(2) as f32; 3];
                sky.lights[0] = Some(SkyLight {
                    softness: 0.1 * next(2) as f32,
                    blend: 0.5 * next(2) as f32,
                    next: Some(SUNS[next(5) as usize]),
                    ..SkyLight::new(SUNS[next(5) as usize], [0.9; 3])
                });
                view.sky = Some(sky);
                update.sky = Some(Some(sky));
            }
            3 => {
                let mut field = WallField::clone(&view.walls[&0]);
                let place = next(u32::try_from(field.tiles.len()).unwrap()) as usize;
                field.tiles[place].sides[next(4) as usize] = [0, OPAQUE][next(2) as usize];
                field.tiles[place].floor = [0, 90, OPAQUE][next(3) as usize];
                let level = [0, 0, 0, 1, 2, 2][next(6) as usize];
                view.walls.insert(level, Arc::new(field));
                update
                    .walls
                    .insert(level, Some(Arc::clone(&view.walls[&level])));
            }
            4 => {
                // On the ground, level 0 has no walls to speak of.
                let up = [0, 36, 48, 60][next(4) as usize];
                add_level(&mut view, 2, up);
                view.levels.remove(&1);
                match next(4) {
                    0 => {}
                    1 => add_level(&mut view, 1, up / 2),
                    _ => add_level(&mut view, 1, up),
                }
                for number in [1, 2] {
                    let level = view.levels.get(&number).map(Arc::clone);
                    update.levels.insert(number, level);
                }
            }
            5 => {
                let mut lighting = view.lighting.unwrap();
                lighting.facing = next(2) == 0;
                lighting.fade_height = [24.0, 96.0][next(2) as usize];
                view.lighting = Some(lighting);
                update.lighting = Some(Some(lighting));
            }
            6 => {
                let light = lamp([next(12), next(12)].map(f64::from), 10.0 * next(9) as f32);
                view.lights.insert(1, light);
                update.lights = [(1, Some(light))].into();
            }
            _ => {
                let axis = next(2) as usize;
                view.camera.center[axis] = f64::from(next(24)) / 2.0;
            }
        }
        let kept = world.frame(update, view.camera, 0).unwrap();
        let fresh = scene(&view);
        assert_eq!(kept.quads(), fresh.quads(), "step {step}");
        assert!(kept.light() == fresh.light(), "step {step}");
        if step % 4 == 0 {
            let mut plain = view.clone();
            let faces = plain
                .objects
                .iter_mut()
                .flat_map(|object| &mut object.faces);
            faces.for_each(|face| face.wall_top = false);
            let [marked, plain] = [&fresh, &scene(&plain)]
                .map(|scene| scene.light().map_or(0, |light| light.levels()));
            topped += u32::from(marked > plain);
        }
    }
    assert!(topped > 50, "{topped}");
}

const ISOMETRIC: Projection = Projection::Isometric {
    tile_width: 16,
    tile_height: 8,
};

/// Solid tiles in the dark with a lamp, and their light sample by sample.
fn rocks(projection: Projection, tiles: &[[i64; 2]], lamp: [f64; 2], radius: f32) -> WorldView {
    let mut view = with_light(Light::new(lamp, radius, [1.0; 3]));
    view.camera.projection = projection;
    (view.camera.width, view.camera.height) = (400, 400);
    let tiles: Vec<_> = tiles.iter().map(|tile| (*tile, solid())).collect();
    view.walls = walls(&tiles);
    view
}

fn whole(scene: &SceneBundle, tile: [i64; 2]) -> Vec<[f32; 4]> {
    let steps = scene.light().unwrap().steps();
    let at = (0..steps).flat_map(|y| (0..steps).map(move |x| [x, y]));
    at.map(|at| sample(scene, tile, at, 0)).collect()
}

/// The walls of a closed room from tile 4 to tile 8.
fn fort() -> Vec<[i64; 2]> {
    let tiles = (4..=8).flat_map(|y| (4..=8).map(move |x| [x, y]));
    tiles
        .filter(|tile| tile.iter().any(|side| [4, 8].contains(side)))
        .collect()
}

#[test]
fn the_back_corner_of_a_fort_is_lit_as_its_neighbours_are() {
    let mut view = rocks(ISOMETRIC, &fort(), [6.75, 6.25], 4.0);
    let lit = scene(&view);
    let steps = lit.light().unwrap().steps();
    let corner = sample(&lit, [5, 5], [0, 0], 0);
    assert!(corner[0] > 0.3);
    assert!(whole(&lit, [4, 4]).iter().all(|light| *light == corner));
    // So nothing changes across the lines to both neighbours.
    for step in 0..steps {
        assert_eq!(sample(&lit, [5, 4], [0, step], 0), corner);
        assert_eq!(sample(&lit, [4, 5], [step, 0], 0), corner);
    }
    // Tops show it whether they are marked or not, at any height.
    let tops = [0.0, 20.0, 48.0].map(|height| [flat(height, true), flat(height, false)]);
    stand(&mut view, [4, 4], tops.concat());
    for scene in [scene(&view), faced(&view)] {
        for part in 0..6 {
            assert_eq!(on_face(&scene, part, 0), [corner; 4]);
        }
    }
    // A light behind it, near enough for its back, leaves it dark.
    view.lights
        .insert(1, Light::new([3.25, 3.5], 4.0, [1.0; 3]));
    let behind = scene(&view);
    assert!(sample(&behind, [3, 4], [3, 1], 0)[0] > 0.5);
    for part in 0..6 {
        assert_eq!(on_face(&behind, part, 0), [[0.0; 4]; 4]);
        assert_eq!(on_face(&behind, part, 1), [[0.0; 4]; 4]);
    }
}

#[test]
fn a_block_of_rock_is_lit_from_its_front_to_its_back() {
    let tiles: Vec<_> = (5..=7).flat_map(|y| (5..=7).map(move |x| [x, y])).collect();
    let from_above = Projection::TopDown { tile_size: 16 };
    // Also by a lamp that reaches no farther than the front tiles.
    for (lamp, radius) in [([8.75, 8.5], 6.0), ([7.5, 9.25], 1.5)] {
        let lit = scene(&rocks(ISOMETRIC, &tiles, lamp, radius));
        for tile in &tiles {
            let steps = 7 - tile[0].max(tile[1]);
            let front = tile.map(|side| side + steps);
            assert_eq!(whole(&lit, *tile), whole(&lit, front), "{tile:?}");
        }
        assert!(whole(&lit, [5, 5]).iter().any(|light| light[0] > 0.2));
        let lit = scene(&rocks(from_above, &tiles, lamp, radius));
        // From above its left and right show the light beside them.
        for y in 5..=7 {
            assert_eq!(whole(&lit, [6, y]), whole(&lit, [6, 7]), "{y}");
        }
        assert!(whole(&lit, [6, 5]).iter().any(|light| light[0] > 0.02));
    }
    // Farther back than that it stays dark.
    let deep: Vec<_> = (3..=7).flat_map(|y| (3..=7).map(move |x| [x, y])).collect();
    let lit = scene(&rocks(ISOMETRIC, &deep, [8.5, 8.5], 9.0));
    assert!(whole(&lit, [5, 5])[0][0] > 0.2);
    assert!(whole(&lit, [4, 4]).iter().all(|light| light[0] == 0.0));
}

#[test]
fn the_back_of_deep_rock_is_lit_as_far_as_a_lamp_behind_it_reaches() {
    let from_above = Projection::TopDown { tile_size: 16 };
    let tiles: Vec<_> = (0..12).flat_map(|y| (6..12).map(move |x| [x, y])).collect();
    let turned: Vec<_> = tiles.iter().map(|[x, y]| [*y, *x]).collect();
    for radius in [2.0_f32, 3.0, 4.0] {
        for quarters in 1..f64::from(radius * 4.0) as u8 {
            let away = f64::from(quarters) / 4.0;
            let lit = scene(&rocks(ISOMETRIC, &tiles, [6.0 - away, 6.5], radius));
            assert!(
                whole(&lit, [6, 6]).iter().all(|light| light[0] > 0.0),
                "{away}"
            );
            let lit = scene(&rocks(from_above, &turned, [6.5, 6.0 - away], radius));
            assert!(
                whole(&lit, [6, 6]).iter().all(|light| light[0] > 0.0),
                "{away}"
            );
        }
    }
}

#[test]
fn from_above_the_side_walls_of_a_room_show_only_its_own_light() {
    let from_above = Projection::TopDown { tile_size: 16 };
    let inside = scene(&rocks(from_above, &fort(), [6.5, 6.5], 4.0));
    let street = scene(&rocks(from_above, &fort(), [6.5, 9.5], 4.0));
    for x in [4, 8] {
        for y in 5..=7 {
            assert!(whole(&inside, [x, y]).iter().any(|light| light[0] > 0.3));
            assert!(whole(&street, [x, y]).iter().all(|light| light[0] == 0.0));
        }
    }
}

#[test]
fn a_wall_that_turns_back_is_lit_from_the_gap_in_it() {
    // One tile thick around a gap that is one tile wide.
    let tiles = [[7, 5], [6, 5], [5, 5], [5, 6], [5, 7], [6, 7], [7, 7]];
    let lit = scene(&rocks(ISOMETRIC, &tiles, [6.75, 6.5], 3.0));
    let corner = sample(&lit, [6, 6], [0, 0], 0);
    assert!(corner[0] > 0.3);
    assert!(whole(&lit, [5, 5]).iter().all(|light| *light == corner));
    // The other turn has the ground in front of it.
    assert_eq!(whole(&lit, [5, 7])[0], sample(&lit, [5, 8], [0, 0], 0));
}

#[test]
fn kept_light_on_blocked_tiles_is_that_of_a_fresh_view() {
    let mut lit = 0;
    for projection in [ISOMETRIC, Projection::TopDown { tile_size: 16 }] {
        let mut view = rocks(projection, &fort(), [6.5, 6.5], 4.0);
        let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
        let mut update = changes(&view);
        update.lights.insert(1, Some(view.lights[&1]));
        update.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
        let mut state = 11_u32;
        let mut next = |bound: u32| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) % bound
        };
        for step in 0..400 {
            let kept = world.frame(update, view.camera, 0).unwrap();
            assert!(kept.light() == scene(&view).light(), "step {step}");
            lit += u32::from(whole(&kept, [4, 4])[0][0] > 0.0);
            update = WorldUpdate::default();
            match next(4) {
                0 | 1 => {
                    let mut field = WallField::clone(&view.walls[&0]);
                    let [x, y] = [next(6), next(6)].map(|side| side as usize + 3);
                    let tile = &mut field.tiles[y * SIDE as usize + x];
                    *tile = if next(3) > 0 {
                        solid()
                    } else {
                        Wall::default()
                    };
                    view.walls.insert(0, Arc::new(field));
                    update.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
                }
                2 => {
                    let at = [next(48), next(48)].map(|side| f64::from(side) / 4.0);
                    let light = Light::new(at, 1.5 + next(4) as f32, [1.0; 3]);
                    view.lights.insert(next(2), light);
                    let lights = view.lights.iter();
                    update.lights = lights.map(|(id, light)| (*id, Some(*light))).collect();
                }
                _ => view.camera.center = [next(12), next(12)].map(f64::from),
            }
        }
    }
    assert!(lit > 30, "{lit}");
}

#[test]
fn a_blocked_tile_is_lit_the_same_without_those_ahead_in_view() {
    let tiles: Vec<_> = (7..=9).flat_map(|y| (7..=9).map(move |x| [x, y])).collect();
    for lamp in [[11.5, 5.5], [5.5, 11.5], [11.0, 10.5]] {
        let mut view = rocks(ISOMETRIC, &tiles, lamp, 6.0);
        let all = whole(&scene(&view), [7, 7]);
        assert!(all.iter().any(|light| light[0] > 0.1), "{lamp:?}");
        let near = |object: &WorldObject| object.tile.iter().all(|side| *side < 8);
        view.objects.retain(near);
        assert_eq!(whole(&scene(&view), [7, 7]), all, "{lamp:?}");
    }
}

/// The faces of natural rock on one of these tiles, `ISOMETRIC`, with a picture
/// of the ground.
fn craggy(tiles: &[[i64; 2]], tile: [i64; 2]) -> Vec<ObjectFace> {
    crag(tiles, tile, 20.0, 1.0)
}

fn crag(tiles: &[[i64; 2]], tile: [i64; 2], top: f32, roughness: f32) -> Vec<ObjectFace> {
    let art = ShapeArt {
        texture: texture(16, 8),
        rect: None,
    };
    let rock = RockShape {
        around: std::array::from_fn(|index| {
            let index = i64::try_from(index).unwrap();
            let [x, y] = [index % 3 - 1, index / 3 - 1];
            let there = tiles.contains(&[tile[0] + x, tile[1] + y]);
            RockTile {
                kind: if there {
                    RockKind::Rock
                } else {
                    RockKind::Open
                },
                top,
                ..RockTile::default()
            }
        }),
        grain: 2,
        roughness,
        base: 0.0,
        soften: 0.0,
        top_shade: 1.0,
        art,
        repeat: [64.0; 2],
        margin: [32.0; 2],
        dye: [1.0; 3],
        limit: 2.0,
        ground: vec![art],
    };
    let projection = ISOMETRIC;
    shape_faces(
        &ShapePlace { tile, projection },
        &[Shape::Rock(Box::new(rock))],
    )
    .unwrap()
}

/// Of the faces of a rock on a tile that `chosen` picks: their corners in the
/// world, with the light each shows on the ground's plane.
fn on_rock(
    view: &WorldView,
    tiles: &[[i64; 2]],
    tile: [i64; 2],
    facing: bool,
    chosen: impl Fn(&ObjectFace) -> bool,
) -> Vec<([f32; 3], [f32; 4])> {
    let faces = craggy(tiles, tile);
    let mut view = view.clone();
    stand(&mut view, tile, faces.clone());
    let lit = if facing { faced(&view) } else { scene(&view) };
    let faces = (0..).zip(&faces).filter(|(_, face)| chosen(face));
    faces
        .flat_map(|(part, face)| {
            let place = |[x, y, up]: [f32; 3]| [x + tile[0] as f32, y + tile[1] as f32, up];
            face.corners
                .map(place)
                .into_iter()
                .zip(on_face(&lit, part, 0))
        })
        .collect()
}

fn strip(face: &ObjectFace) -> bool {
    face.side.is_some() && face.normals == [[0.0, 0.0, 1.0]; 4]
}

fn upright(face: &ObjectFace, side: Side) -> bool {
    face.side == Some(side) && !strip(face)
}

#[test]
fn a_lamp_behind_natural_rock_with_a_door_beside_it_does_not_light_its_outside() {
    // The gap from x = 6 to 8 is the door.
    let tiles: Vec<_> = (2..=9)
        .filter(|x| ![6, 7].contains(x))
        .map(|x| [x, 5])
        .collect();
    let lit = |lamp| {
        let view = rocks(ISOMETRIC, &tiles, lamp, 5.0);
        [[5, 5], [8, 5]].map(|tile| {
            let south = |face: &ObjectFace| upright(face, Side::South);
            let lights = on_rock(&view, &tiles, tile, true, south);
            assert!(lights.len() > 8);
            lights.iter().map(|(_, light)| light[0]).collect::<Vec<_>>()
        })
    };
    for behind in lit([7.0, 4.5]) {
        assert!(behind.iter().all(|light| *light == 0.0), "{behind:?}");
    }
    for ahead in lit([7.0, 7.5]) {
        assert!(ahead.iter().all(|light| *light > 0.2), "{ahead:?}");
    }
}

/// Rocks in one line stand back by different amounts. Where two meet, both show
/// the same light.
#[test]
fn rocks_that_stand_back_differently_are_lit_alike_where_they_meet() {
    let line: Vec<_> = (3..=8).map(|x| [x, 5]).collect();
    let view = rocks(ISOMETRIC, &line, [7.25, 7.5], 5.0);
    for facing in [false, true] {
        let mut meet = BTreeMap::<[u32; 3], [f32; 4]>::new();
        let (mut shared, mut bright) = (0, 0.0_f32);
        for tile in &line {
            let south = |face: &ObjectFace| upright(face, Side::South);
            let mut own = on_rock(&view, &line, *tile, facing, south);
            own.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            own.dedup();
            for (at, light) in own {
                bright = bright.max(light[0]);
                let key = at.map(f32::to_bits);
                if let Some(other) = meet.insert(key, light) {
                    assert_eq!(other, light, "{at:?}");
                    shared += 1;
                }
            }
        }
        assert!(shared >= 15, "{shared}");
        assert!(bright > 0.2);
    }
}

/// A staircase of rock looks like one slanting wall, so a lamp in front of that
/// lights all of it, also where it is behind the planes of the tiles' own sides,
/// and one behind it lights none.
#[test]
fn a_slanting_wall_is_lit_as_one() {
    let stairs: Vec<_> = (2..=8)
        .flat_map(|y| (2..=10 - y).map(move |x| [x, y]))
        .collect();
    let cut = [[3, 7], [4, 6], [5, 5], [6, 4], [7, 3]];
    let lit = |lamp, tiles: &[[i64; 2]]| {
        let view = rocks(ISOMETRIC, tiles, lamp, 9.0);
        let side = |face: &ObjectFace| !face.wall_top && !strip(face);
        [false, true].map(|facing| {
            cut.map(|tile| {
                let lights = on_rock(&view, tiles, tile, facing, side);
                assert!(lights.len() > 8);
                let light = lights[0].1[0];
                assert!(lights.iter().all(|(_, own)| own[0] == light), "{tile:?}");
                light
            })
        })
    };
    // Right in front of the wall, and further off: every tile has a side whose
    // plane one of these is behind.
    for lamp in [[5.75, 6.25], [6.5, 6.5], [4.5, 8.5], [8.5, 8.5]] {
        for lights in lit(lamp, &stairs) {
            assert!(
                lights.iter().all(|light| *light > 0.2),
                "{lamp:?} {lights:?}"
            );
        }
    }
    // In a room behind it.
    let shell: Vec<_> = stairs
        .iter()
        .copied()
        .filter(|[x, y]| x + y >= 9 || *x == 2 || *y == 2)
        .collect();
    for lights in lit([4.0, 4.0], &shell) {
        assert_eq!(lights, [0.0; 5]);
    }
}

/// In a cut corner, ground shows that belongs to the rock's tile. It has the
/// light and the shadow of the ground in front.
#[test]
fn ground_in_a_cut_corner_has_the_shadow_in_front_of_it() {
    let stairs: Vec<_> = (2..=8)
        .flat_map(|y| (2..=10 - y).map(move |x| [x, y]))
        .collect();
    // A pillar between the lamp and the tiles in front of one step.
    let mut tiles = stairs.clone();
    tiles.push([7, 7]);
    let view = rocks(ISOMETRIC, &tiles, [8.5, 8.5], 7.0);
    let bare = scene(&view);
    let steps = bare.light().unwrap().steps();
    let mut seen = [0; 2];
    for tile in [[3, 7], [4, 6], [5, 5], [6, 4], [7, 3]] {
        let [x, y] = tile;
        for facing in [false, true] {
            for (side, front) in [(Side::South, [x, y + 1]), (Side::East, [x + 1, y])] {
                let own = |face: &ObjectFace| strip(face) && face.side == Some(side);
                let lights = on_rock(&view, &tiles, tile, facing, own);
                assert_eq!(lights.len(), 4);
                for (at, light) in lights {
                    let along = if side == Side::South {
                        at[0] - x as f32
                    } else {
                        at[1] - y as f32
                    };
                    let along = along as u32 * (steps - 1);
                    let edge = if side == Side::South {
                        [along, 0]
                    } else {
                        [0, along]
                    };
                    assert_eq!(light, sample(&bare, front, edge, 0), "{tile:?} {side:?}");
                    seen[usize::from(light[0] > 0.1)] += 1;
                }
            }
        }
    }
    assert!(seen[0] > 4 && seen[1] > 4, "{seen:?}");
}

/// A view of rock on these tiles, each an object that stands on its own.
fn massif(tiles: &[[i64; 2]], lamp: [f64; 2], radius: f32) -> WorldView {
    let mut view = rocks(ISOMETRIC, tiles, lamp, radius);
    let lighting = view.lighting.as_mut().unwrap();
    (lighting.tile_height, lighting.fade_height) = (36.0, 96.0);
    for (id, tile) in (5_000..).zip(tiles) {
        stand(&mut view, *tile, craggy(tiles, *tile));
        view.objects.last_mut().unwrap().semantic_id = SemanticId(id);
    }
    view
}

/// The light on the tops of rock: per tile, all its samples high up, and what a
/// renderer looks up at each point of its faces.
type Tops = BTreeMap<[u16; 2], (Vec<[u16; 4]>, BTreeMap<[i64; 2], f32>)>;

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn rock_tops(view: &WorldView) -> Tops {
    let lit = scene(view);
    let field = lit.light().unwrap();
    let steps = field.steps() as usize;
    let [width, height] = field.size().map(|side| side as usize * steps);
    let mut tops = Tops::new();
    for quad in lit.quads() {
        let object = view
            .objects
            .iter()
            .find(|o| o.semantic_id == quad.semantic_id);
        let face = object.and_then(|object| object.faces.get(usize::from(quad.part)));
        let Some(light) = quad
            .light
            .filter(|_| face.is_some_and(|face| face.wall_top))
        else {
            continue;
        };
        // Its own tile, whichever others it may look at.
        let own = (0..2).map(|axis| {
            let middle = light.at.iter().map(|at| at[axis]).sum::<f32>() / 4.0;
            middle.floor() as u16
        });
        let tile = <[u16; 2]>::try_from(own.collect::<Vec<_>>()).unwrap();
        let sample = |raised: usize, tile: [u16; 2], x: usize, y: usize| {
            let plane = (usize::from(light.level) * 2 + raised) * height;
            let [column, row] = tile.map(|side| usize::from(side) * steps);
            field.samples()[(plane + row + y) * width + column + x]
        };
        let (samples, points) = tops.entry(tile).or_default();
        *samples = (0..steps * steps)
            .map(|at| sample(1, tile, at % steps, at / steps))
            .collect();
        for at in light.at {
            let tile = [0, 1].map(|axis| {
                let tile = (at[axis] + 1.0 / 1_023.0).floor() as u16;
                tile.clamp(light.tiles[axis], light.tiles[axis + 2] - 1)
            });
            let within = [0, 1].map(|axis| {
                (at[axis] - f32::from(tile[axis])).clamp(0.0, 1.0) * (steps - 1) as f32
            });
            let low = within.map(|at| (at as usize).min(steps - 2));
            let part = [0, 1].map(|axis| within[axis] - low[axis] as f32);
            let mix = |a: f32, b: f32, at: f32| a + (b - a) * at;
            let [ground, raised] = [0, 1].map(|raised| {
                let red = |x, y| {
                    let sample = sample(raised, tile, low[0] + x, low[1] + y);
                    f32::from(sample[0]) / LIGHT_STEPS
                };
                mix(
                    mix(red(0, 0), red(1, 0), part[0]),
                    mix(red(0, 1), red(1, 1), part[0]),
                    part[1],
                )
            });
            let shown = mix(ground, raised, at[2].clamp(0.0, 1.0));
            let point = [0, 1].map(|axis| (at[axis] * 4_096.0).round() as i64);
            points.insert(point, shown);
        }
    }
    tops
}

/// Rock around a room, on four diagonals.
fn diagonals() -> Vec<[i64; 2]> {
    let tiles = (0..12_i64).flat_map(|y| (0..12_i64).map(move |x| [x, y]));
    tiles
        .filter(|[x, y]| [4, 5].contains(&((2 * x - 11).abs() / 2 + (2 * y - 11).abs() / 2)))
        .collect()
}

#[test]
fn tops_of_natural_rock_agree_where_they_meet() {
    let mass: Vec<_> = (4..8).flat_map(|y| (3..8).map(move |x| [x, y])).collect();
    for (tiles, lamp) in [
        (&diagonals(), [5.5, 5.5]),
        (&diagonals(), [5.0, 6.0]),
        (&mass, [2.25, 5.5]),
        (&mass, [9.0, 8.5]),
    ] {
        let mut view = massif(tiles, lamp, 7.0);
        for sky in [
            None,
            Some(Sky {
                wall_height: 20.0,
                ..Sky::default()
            }),
        ] {
            view.sky = sky;
            let tops = rock_tops(&view);
            assert_eq!(tops.len(), tiles.len());
            let steps = (tops.values().next().unwrap().0.len()).isqrt();
            let (mut met, mut lit, mut worst) = (0, 0, 0.0_f32);
            for ([x, y], (own, points)) in &tops {
                lit += u32::from(own.iter().any(|light| light[0] != own[0][0]));
                for (next, down) in [([x + 1, *y], false), ([*x, y + 1], true)] {
                    let Some((next, others)) = tops.get(&next) else {
                        continue;
                    };
                    for at in 0..steps {
                        let (last, first) = if down {
                            ((steps - 1) * steps + at, at)
                        } else {
                            (at * steps + steps - 1, at * steps)
                        };
                        assert_eq!(own[last], next[first], "{x} {y} {at}");
                    }
                    for (place, light) in points {
                        if let Some(other) = others.get(place) {
                            worst = worst.max((light - other).abs());
                            met += 1;
                        }
                    }
                }
            }
            assert!(worst < 1.0e-5, "{worst}");
            assert!(met > 40 && lit > 3, "{met} {lit}");
        }
    }
}

/// Flat parts are lit as bent ones are, and flat rock as all other, however deep.
#[test]
fn a_rock_lights_all_of_its_top_in_one_way() {
    let mass: Vec<_> = (2..7).flat_map(|y| (2..10).map(move |x| [x, y])).collect();
    for (roughness, front) in [0.0, 0.05, 0.1, 1.0]
        .into_iter()
        .flat_map(|roughness| [8.5, 0.5].map(|front| (roughness, front)))
    {
        let mut view = rocks(ISOMETRIC, &mass, [6.0, front], 5.0);
        for (id, tile) in (5_000..).zip(&mass) {
            stand(&mut view, *tile, crag(&mass, *tile, 20.0, roughness));
            view.objects.last_mut().unwrap().semantic_id = SemanticId(id);
        }
        let lit = scene(&view);
        assert_eq!(lit.light().unwrap().levels(), 2);
        for object in view.objects.iter().filter(|o| !o.faces.is_empty()) {
            let quads = lit.quads().iter();
            let mut tops = quads
                .filter(|quad| quad.semantic_id == object.semantic_id)
                .filter(|quad| object.faces[usize::from(quad.part)].wall_top);
            assert!(tops.all(|quad| quad.light.unwrap().level == 1));
        }
        let tops = rock_tops(&view);
        assert_eq!(tops.len(), mass.len());
        let mut all = BTreeMap::new();
        let (mut met, mut most) = (0, 0.0_f32);
        for (place, light) in tops.values().flat_map(|(_, points)| points) {
            most = most.max(*light);
            if let Some(other) = all.insert(place, light) {
                assert!((light - other).abs() < 1.0e-5, "{roughness} {place:?}");
                met += 1;
            }
        }
        assert!(met > 60 && most > 0.2, "{met} {most}");
    }
}

/// Such a field begins where the camera says, and nobody works out the light of
/// the tiles past its edge.
#[test]
fn rock_in_a_field_too_wide_for_its_samples_keeps_its_light() {
    for first in 0..4 {
        let at = |[x, y]: [i64; 2]| [first + x, y];
        let tiles = [[0, 5], [0, 6], [1, 5], [1, 8], [2, 8], [3, 5], [5, 5]].map(at);
        let mut near = massif(&tiles, [first as f64 + 4.5, 6.5], 4.0);
        let outside = Light::new([first as f64 - 0.7, 5.5], 3.0, [1.0; 3]);
        near.lights.insert(2, outside);
        near.lighting.as_mut().unwrap().steps = 2;
        let mut wide = near.clone();
        for (id, tile) in (6_000..).zip([[-600, 0], [0, -600], [900, 0], [0, 900]]) {
            // Large, as the view is far away.
            let art = texture(320, 160);
            let far = WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, art);
            wide.objects.push(far);
        }
        wide.objects.sort_by_key(|object| object.semantic_id);
        (wide.camera.width, wide.camera.height) = (1_600, 1_600);
        wide.camera.zoom = 0.05;
        wide.camera.center = [first as f64 + 252.0; 2];
        // The camera comes from where the first of the rocks have all in view.
        let mut world = RetainedWorld::new(wide.camera, SceneLimits::default());
        let mut update = changes(&wide);
        update.walls.insert(0, Some(Arc::clone(&wide.walls[&0])));
        let lights = wide.lights.iter();
        update.lights = lights.map(|(id, light)| (*id, Some(*light))).collect();
        world.frame(update, wide.camera, 0).unwrap();
        wide.camera.center = [first as f64 + 256.0; 2];
        let kept = world.frame(WorldUpdate::default(), wide.camera, 0).unwrap();
        let fresh = scene(&wide);
        assert_eq!(fresh.light().unwrap().size(), [512; 2]);
        assert!(kept.light() == fresh.light(), "{first}");
        let (near, wide) = (rock_tops(&near), rock_tops(&wide));
        let start = near.keys().next().unwrap();
        for tile in tiles.iter().filter(|tile| tile[0] > first) {
            let own = [tile[0] as u16 - first as u16, tile[1] as u16 - first as u16];
            let there = [start[0] + own[0], start[1] + tile[1] as u16 - 5];
            assert_eq!(wide[&own].0, near[&there].0, "{first} {tile:?}");
        }
    }
}

/// Whichever side the lamp is on; and rock's sides do not show one behind it.
#[test]
fn light_on_rock_ends_one_row_from_its_edge() {
    let mass: Vec<_> = (3..9).flat_map(|y| (3..9).map(move |x| [x, y])).collect();
    for (lamp, near) in [([2.25, 5.5], [3, 5]), ([9.75, 5.5], [8, 5])] {
        for facing in [false, true] {
            let mut view = massif(&mass, lamp, 6.0);
            view.lighting.as_mut().unwrap().facing = facing;
            let ambient = massif(&mass, [100.0; 2], 1.0);
            let (lit, dark) = (rock_tops(&view), rock_tops(&ambient));
            let first = lit.keys().next().copied().unwrap();
            let light = |tops: &Tops, tile: [u16; 2]| {
                let at = [0, 1].map(|axis| first[axis] + tile[axis] - 3);
                tops[&at].0.iter().map(|light| light[0]).max().unwrap()
            };
            let dark = dark.values().next().unwrap().0[0][0];
            assert!(light(&lit, near) > dark + 1_000);
            for tile in (3..9).flat_map(|y| (3..9).map(move |x| [x, y])) {
                if tile[0] != near[0] {
                    assert_eq!(light(&lit, tile), dark, "{tile:?}");
                }
            }
        }
    }
    let view = rocks(ISOMETRIC, &mass, [2.25, 5.5], 6.0);
    for side in [Side::South, Side::East] {
        let lights = on_rock(&view, &mass, [8, 8], true, |face| upright(face, side));
        assert!(
            lights.iter().all(|(_, light)| light[0] == 0.0),
            "{lights:?}"
        );
    }
}

#[test]
fn kept_light_on_rock_is_that_of_a_fresh_view() {
    let home = diagonals();
    let mut view = massif(&home, [5.5, 5.5], 6.0);
    view.objects.sort_by_key(|object| object.semantic_id);
    (view.camera.width, view.camera.height) = (120, 100);
    let mut world = RetainedWorld::new(view.camera, SceneLimits::default());
    let mut update = changes(&view);
    update.lights.insert(1, Some(view.lights[&1]));
    update.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
    let mut state = 7_u32;
    let mut next = |bound: u32| {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (state >> 16) % bound
    };
    let mut tops = 0;
    for step in 0..500 {
        let kept = world.frame(update, view.camera, 0).unwrap();
        assert!(kept.light() == scene(&view).light(), "step {step}");
        tops += u32::from(kept.light().is_some_and(|light| light.levels() > 1));
        update = WorldUpdate::default();
        match next(6) {
            0 => {
                // Rock comes or goes, without its wall.
                let id = SemanticId(5_000 + next(8));
                if view.objects.iter().any(|object| object.semantic_id == id) {
                    view.objects.retain(|object| object.semantic_id != id);
                    update.remove(id);
                } else {
                    let tile = home[usize::try_from(id.0 - 5_000).unwrap()];
                    stand(&mut view, tile, craggy(&home, tile));
                    (view.camera.width, view.camera.height) = (120, 100);
                    let object = view.objects.last_mut().unwrap();
                    object.semantic_id = id;
                    update.put(object.clone());
                    view.objects.sort_by_key(|object| object.semantic_id);
                }
            }
            1 | 2 => {
                let mut field = WallField::clone(&view.walls[&0]);
                let [x, y] = [next(12), next(12)].map(|side| side as usize);
                let tile = &mut field.tiles[y * SIDE as usize + x];
                *tile = if next(2) > 0 {
                    solid()
                } else {
                    Wall::default()
                };
                view.walls.insert(0, Arc::new(field));
                update.walls.insert(0, Some(Arc::clone(&view.walls[&0])));
            }
            3 => {
                let at = [next(48), next(48)].map(|side| f64::from(side) / 4.0);
                view.lights
                    .insert(next(2), Light::new(at, 1.5 + next(5) as f32, [1.0; 3]));
                let lights = view.lights.iter();
                update.lights = lights.map(|(id, light)| (*id, Some(*light))).collect();
            }
            4 => {
                view.sky = (next(2) > 0).then(|| Sky {
                    wall_height: 20.0,
                    ..Sky::default()
                });
                update.sky = Some(view.sky);
            }
            _ => view.camera.center = [next(24), next(24)].map(|side| f64::from(side) - 6.0),
        }
    }
    assert!(tops > 100, "{tops}");
}

/// Without a sky, only tiles with rough tops are worked out for the light on tops.
/// Under one that gives no light, all are.
/// Rock as high as its storey does not stand in its own shade, though its lumps
/// rise above that, and though its points are rounded, here up.
#[test]
fn the_sky_lights_all_of_the_tops_of_rock_as_high_as_its_storey() {
    let home: Vec<_> = (3..=8).flat_map(|y| (3..=8).map(move |x| [x, y])).collect();
    for sun in SUNS {
        for top in [72.0, 72.7, 100.0] {
            for roughness in [0.0, 1.0, 2.0] {
                let mut view = rocks(ISOMETRIC, &home, [0.5, 0.5], 1.0);
                view.lights.clear();
                let lighting = view.lighting.as_mut().unwrap();
                (lighting.tile_height, lighting.fade_height) = (36.0, 96.0);
                view.sky = Some(Sky {
                    open: [0.3; 3],
                    lights: std::array::from_fn(|index| {
                        (index == 0).then(|| SkyLight::new(sun, [0.6; 3]))
                    }),
                    wall_height: top,
                });
                for (id, tile) in (5_000..).zip(&home) {
                    stand(&mut view, *tile, crag(&home, *tile, top, roughness));
                    view.objects.last_mut().unwrap().semantic_id = SemanticId(id);
                }
                let mut highest = 0.0_f32;
                for face in view.objects.iter().flat_map(|object| object.faces.iter()) {
                    highest = face.corners.iter().fold(highest, |up, at| up.max(at[2]));
                }
                assert!(roughness < 2.0 || highest > top + 0.5, "{highest}");
                let tops = rock_tops(&view);
                assert_eq!(tops.len(), home.len());
                let lights = tops.values().flat_map(|(_, points)| points.values());
                let (least, most) = lights.fold((9.0_f32, 0.0_f32), |(least, most), light| {
                    (least.min(*light), most.max(*light))
                });
                assert!(
                    least > 0.96 * most && most > 0.6,
                    "{sun:?} {top} {roughness} {least} {most}"
                );
            }
        }
    }
}

#[test]
fn light_on_tops_is_the_same_whether_copied_or_worked_out() {
    let home = diagonals();
    let mut differ = 0;
    for (step, lamp) in [[5.5, 5.5], [5.0, 6.0], [1.25, 9.5], [11.5, 4.75]]
        .into_iter()
        .enumerate()
    {
        let mut view = massif(&home, lamp, 7.0);
        let lighting = view.lighting.as_mut().unwrap();
        lighting.facing = step % 2 == 0;
        lighting.ambient = [0.3, 0.4, 0.5];
        lighting.fade = 0.4;
        let mut tiles = vec![[u8::MAX; 3]; 144];
        tiles[30..70].fill([90, 160, 10]);
        let ambient = AmbientField {
            origin: [0, 0],
            width: 12,
            height: 12,
            tiles,
        };
        view.ambient.insert(0, Arc::new(ambient));
        let copied = scene(&view);
        view.sky = Some(Sky {
            open: [0.0; 3],
            wall_height: 96.0,
            ..Sky::default()
        });
        let whole = scene(&view);
        let light = copied.light().unwrap();
        assert!(copied.light() == whole.light(), "{lamp:?}");
        // The ordinary light and that on tops, which comes last.
        let level = light.samples().len() / light.levels() as usize;
        let (first, last) = (
            &light.samples()[..level],
            light.samples().rchunks(level).next(),
        );
        differ += u32::from(Some(first) != last);
    }
    assert_eq!(differ, 4);
}
