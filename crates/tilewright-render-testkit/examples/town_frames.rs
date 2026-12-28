// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! How long frames of a kept town take on the processor, with and without
//! `cut_at_floors`: some 8,000 objects in houses of several storeys, most of
//! them in view at a zoom of 1 and few at 6. No graphics card takes part.
//!
//! ```sh
//! cargo run --release -p tilewright-render-testkit --example town_frames -- --zoom 1
//! ```

use std::{sync::Arc, time::Instant};
use tilewright_render_testkit::world_texture;
use tilewright_render_world::{
    Anchor, Camera, HeightField, Level, Lighting, ObjectFace, Projection, RetainedWorld, WallTop,
    WorldObject, WorldUpdate, compile,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// Houses of 6 × 6 tiles with a lane of one tile beside them.
const HOUSES: [i64; 2] = [6, 5];
const STOREYS: i16 = 4;
const STOREY: i32 = 48;
const PEOPLE: u32 = 100_000;

const GRASS: u64 = 101;
const SAND: u64 = 102;
const PILLAR: u64 = 103;
const STONE: u64 = 106;

fn wall([east, south]: [bool; 2]) -> Vec<ObjectFace> {
    let height = 48.0;
    let face = |corners, wall_top: bool| ObjectFace {
        texture: world_texture(STONE),
        rect: None,
        corners,
        uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        normals: [[0.0; 3]; 4],
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: [0, 0],
        wall_top: wall_top.then_some(WallTop::South),
    };
    let sides = [
        (
            south,
            [
                [0.0, 1.0, height],
                [1.0, 1.0, height],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
        ),
        (
            east,
            [
                [1.0, 1.0, height],
                [1.0, 0.0, height],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
        ),
    ];
    let top = [
        [0.0, 0.0, height],
        [1.0, 0.0, height],
        [1.0, 1.0, height],
        [0.0, 1.0, height],
    ];
    let sides = sides.into_iter().filter(|(shown, _)| *shown);
    sides
        .map(|(_, corners)| face(corners, false))
        .chain([face(top, true)])
        .collect()
}

/// Somebody who walks, after so many frames.
#[allow(clippy::cast_precision_loss)]
fn walker(index: u32, frame: u32) -> WorldObject {
    let steps = i64::from(frame / 8 + index * 5);
    let along = (steps % (HOUSES[0] * 7 - 2), i64::from(index % 4) * 7 + 6);
    let mut person = WorldObject::new(
        SemanticId(PEOPLE + index),
        [along.0, along.1],
        4,
        Anchor::Standing,
        world_texture(PILLAR),
    );
    let glide = (frame % 8) as f32 / 8.0;
    person.offset_px = [24.0 * glide, 12.0 * glide];
    person
}

fn town() -> WorldUpdate {
    let mut update = WorldUpdate {
        ground_layer_ranks: Some(2),
        lighting: Some(None),
        ..WorldUpdate::default()
    };
    let mut id = 0;
    let mut put = |level: i16, tile: [i64; 2], rank, anchor, texture, faces: Vec<ObjectFace>| {
        id += 1;
        let object = WorldObject {
            level,
            faces,
            ..WorldObject::new(SemanticId(id), tile, rank, anchor, world_texture(texture))
        };
        update.put(object);
        id
    };
    for y in 0..HOUSES[1] * 7 {
        for x in 0..HOUSES[0] * 7 {
            put(0, [x, y], 1, Anchor::Ground, GRASS, Vec::new());
            let ([i, j], house) = ([x % 7, y % 7], [x / 7, y / 7]);
            if i == 6 || j == 6 {
                continue;
            }
            for level in 0..STOREYS {
                if level > 0 {
                    put(level, [x, y], 1, Anchor::Ground, SAND, Vec::new());
                }
                let edge = i == 0 || j == 0 || i == 5 || j == 5;
                if edge && (house[0] + house[1]) % 3 > 0 {
                    let faces = wall([i == 5 || j == 0, j == 5 || i == 0]);
                    put(level, [x, y], 3, Anchor::Standing, STONE, faces);
                } else if edge || (i + 2 * j + i64::from(level)) % 5 == 0 {
                    put(level, [x, y], 3, Anchor::Standing, PILLAR, Vec::new());
                }
            }
        }
    }
    // Pillars reach a storey up, as walls do.
    for object in update.objects.values_mut().flatten() {
        if object.anchor == Anchor::Standing && object.faces.is_empty() {
            object.scale = [2.0, 1.75];
        }
    }
    for level in 1..STOREYS {
        let ground = Level {
            elevation: i32::from(level) * STOREY,
            heights: HeightField::empty(),
        };
        update.levels.insert(level, Some(Arc::new(ground)));
    }
    for index in 0..40 {
        update.put(walker(index, 0));
    }
    update
}

struct Options {
    zoom: f32,
    size: [u32; 2],
    frames: u32,
    light: bool,
    check: bool,
    raw: bool,
}

fn options() -> Result<Options, String> {
    let mut options = Options {
        zoom: 1.0,
        size: [1920, 1080],
        frames: 300,
        light: false,
        check: false,
        raw: false,
    };
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut number = || {
            let value = arguments.next().and_then(|value| value.parse::<u32>().ok());
            value.ok_or_else(|| format!("{argument} needs a whole number"))
        };
        match argument.as_str() {
            "--zoom" => {
                let value: u16 = number()?.try_into().map_err(|_| "too large")?;
                options.zoom = value.into();
            }
            "--width" => options.size[0] = number()?,
            "--height" => options.size[1] = number()?,
            "--frames" => options.frames = number()?.max(1),
            "--light" => options.light = true,
            // Leaves the camera between pixels.
            "--raw" => options.raw = true,
            // Compares every frame with a fresh compile. Say nothing of times.
            "--check" => options.check = true,
            _ => return Err(format!("unknown argument {argument}")),
        }
    }
    Ok(options)
}

/// What changes from frame to frame.
#[derive(Clone, Copy)]
enum Change {
    /// Nothing but the camera.
    Camera,
    /// This many people walk, and the camera with them.
    Walk(u32),
    /// As before, and a row of the town goes and comes back in every eighth frame.
    Rows,
}

fn run(options: &Options, cut: bool, change: Change) -> (Vec<f64>, Arc<SceneBundle>) {
    let limits = SceneLimits {
        maximum_raster_samples: 1 << 32,
        ..SceneLimits::default()
    };
    let at = |frame: u32| Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [
            17.0 + f64::from(frame % 64) / 16.0,
            16.0 + f64::from(frame % 7) / 7.0,
        ],
        zoom: options.zoom,
        width: options.size[0],
        height: options.size[1],
        sampling: Sampling::Nearest,
    };
    let camera = |frame| {
        if options.raw {
            at(frame)
        } else {
            at(frame).on_whole_pixels()
        }
    };
    let mut world = RetainedWorld::new(camera(0), limits);
    let mut start = town();
    start.cut_at_floors = Some(cut);
    start.lighting = Some(options.light.then(Lighting::default));
    let row: Vec<_> = start
        .objects
        .values()
        .flatten()
        .filter(|object| object.tile[1] == 0)
        .cloned()
        .collect();
    let mut last = Arc::new(world.frame(start, camera(0), 0).unwrap());
    let mut times = Vec::new();
    for frame in 1..=options.frames {
        let mut update = WorldUpdate::default();
        let walkers = match change {
            Change::Camera => 0,
            Change::Walk(count) => count,
            Change::Rows => 3,
        };
        for index in 0..walkers {
            update.put(walker(index, frame));
        }
        if matches!(change, Change::Rows) && frame % 8 == 0 {
            for object in &row {
                if frame % 16 == 0 {
                    update.put(object.clone());
                } else {
                    update.remove(object.semantic_id);
                }
            }
        }
        let started = Instant::now();
        let scene = world.frame(update, camera(frame), u64::from(frame) * 16);
        times.push(started.elapsed().as_secs_f64() * 1_000.0);
        last = Arc::new(scene.unwrap());
        if options.check {
            let fresh = compile(&world.view(), limits).unwrap();
            assert!(last.quads() == fresh.quads() && last.light() == fresh.light());
        }
    }
    times.sort_by(f64::total_cmp);
    if matches!(change, Change::Camera) && !cut {
        println!("{} objects", world.len());
    }
    (times, last)
}

fn main() -> Result<(), String> {
    let options = options()?;
    println!(
        "zoom {}, {} x {}, {} frames, light {}; milliseconds: median, 95 of 100, most",
        options.zoom, options.size[0], options.size[1], options.frames, options.light
    );
    for (name, change) in [
        ("camera", Change::Camera),
        ("3 walk", Change::Walk(3)),
        ("rows", Change::Rows),
    ] {
        let mut typical = [0.0; 2];
        for cut in [false, true] {
            let (times, scene) = run(&options, cut, change);
            let at = |share: usize| times[(times.len() * share / 100).min(times.len() - 1)];
            typical[usize::from(cut)] = at(50);
            println!(
                "{name:8} {:5} {:7.3} {:7.3} {:7.3}  {} quads",
                if cut { "cut" } else { "uncut" },
                at(50),
                at(95),
                at(100),
                scene.quads().len()
            );
        }
        println!("{name:8} ratio {:.2}", typical[1] / typical[0]);
    }
    Ok(())
}
