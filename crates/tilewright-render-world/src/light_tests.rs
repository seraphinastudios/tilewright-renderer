// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::float_cmp
)]

use super::{
    AmbientField, Anchor, Camera, Error, Flicker, FogField, HeightField, Level, Light, Lighting,
    MAXIMUM_LEVELS, MAXIMUM_LIGHTS, ObjectFace, Projection, RetainedWorld, Sky, SkyLight, Stretch,
    TextureRef, Visibility, Wall, WallField, WorldObject, WorldUpdate, WorldView, compile,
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
        cut_at_floors: false,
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
    let quads = scene.quads().iter();
    let parts: Vec<&Quad> = quads.filter(|quad| quad.semantic_id == id).collect();
    // The corner of the art at a place on screen, with its light there.
    let corner = |at: [f32; 2]| {
        let corners = parts.iter().flat_map(|quad| {
            let light = quad.light.unwrap();
            (0..4).map(move |corner| (quad.positions[corner], light.at[corner], light))
        });
        let (_, at, light) = corners.into_iter().find(|corner| corner.0 == at).unwrap();
        (at, light)
    };
    let bound = |axis: usize, most: bool| {
        let values = parts
            .iter()
            .flat_map(|quad| quad.positions)
            .map(|at| at[axis]);
        values
            .reduce(|a, b| if (a > b) == most { a } else { b })
            .unwrap()
    };
    let (left, right, foot) = (bound(0, false), bound(0, true), bound(1, true));
    assert_eq!(right - left, 96.0);
    // The two halves of the art meet at its middle and share the light there.
    let ends = [left, left + 48.0, right].map(|x| corner([x, foot]));
    let half = |from: usize| {
        let mut light = ends[2 * from].1;
        (light.at[3], light.at[2]) = (ends[from].0, ends[from + 1].0);
        light
    };
    let (left, right) = (half(0), half(1));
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
