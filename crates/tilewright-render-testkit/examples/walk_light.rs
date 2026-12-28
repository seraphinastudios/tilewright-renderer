// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! How long the light of a kept town takes on the processor while somebody walks
//! through it: on frames with a step onto another tile, between steps, and
//! standing still. Prints how much longer frames take than without any light. No
//! graphics card takes part.
//!
//! ```sh
//! cargo run --release -p tilewright-render-testkit --example walk_light
//! ```
//!
//! Parts can be left out: `--without own,flicker,sun,shadows,lamps,fields,sky`.
//! `--check` compares every frame with a fresh compile, and says nothing of times.

use std::{collections::BTreeSet, sync::Arc, time::Instant};
use tilewright_render_testkit::world_texture;
use tilewright_render_world::{
    AmbientField, Anchor, Camera, Flicker, FogField, HeightField, Level, Light, Lighting,
    Projection, RetainedWorld, Shadow, Sky, SkyLight, Visibility, Wall, WallField, WorldObject,
    WorldUpdate, compile,
};
use tilewright_scene::{Sampling, SceneLimits, SemanticId};

/// Tiles along a side of what the fields show around the walker.
const SHOWN: i64 = 80;
const TOWN: i64 = 96;
/// Tiles from one house to the next, and along a house.
const LOT: i64 = 12;
const HOUSE: i64 = 7;
const STOREYS: i16 = 3;
const STOREY: i32 = 48;
/// Frames from one tile to the next.
const FRAMES: u32 = 16;
const PEOPLE: u32 = 100_000;
/// The tile the walk begins on.
const START: [i64; 2] = [46, 55];
const GRASS: u64 = 101;
const SAND: u64 = 102;
const PILLAR: u64 = 103;

fn place([x, y]: [i64; 2]) -> [i64; 2] {
    [x.rem_euclid(LOT), y.rem_euclid(LOT)]
}

fn wall(level: i16, tile: [i64; 2]) -> Wall {
    let [column, row] = place(tile);
    if column >= HOUSE || row >= HOUSE || level >= STOREYS {
        return Wall::default();
    }
    let edge = HOUSE - 1;
    let sides = [row == 0, column == edge, row == edge, column == 0];
    let mut sides = sides.map(|wall| if wall { u8::MAX } else { 0 });
    if row == edge && column == 3 && level == 0 {
        sides[2] = 0;
    }
    Wall {
        body: 0,
        sides: if level == STOREYS - 1 { [0; 4] } else { sides },
        floor: if level > 0 { u8::MAX } else { 0 },
        round: 0,
    }
}

fn tiles<T>(origin: [i64; 2], tile: impl Fn([i64; 2]) -> T) -> Vec<T> {
    let all = (0..SHOWN).flat_map(|y| (0..SHOWN).map(move |x| [origin[0] + x, origin[1] + y]));
    all.map(tile).collect()
}

/// How far the walker sees, and where the fields begin, which stay in place.
const SIGHT: i64 = 18;
const FIRST: [i64; 2] = [8, 16];

/// Whether the walker has come near enough to a tile to know it.
fn known([x, y]: [i64; 2], walker: [i64; 2]) -> bool {
    let past = (x - walker[0].min(x.max(START[0])), y - walker[1]);
    past.0 * past.0 + past.1 * past.1 <= SIGHT * SIGHT
}

/// What the walker knows: whole new fields, most of whose tiles say the same.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn fields(walker: [i64; 2], update: &mut WorldUpdate) {
    let origin = FIRST;
    let [width, height] = [SHOWN as u32; 2];
    for level in 0..STOREYS {
        let tiles = tiles(origin, |tile| {
            // Roofs are seen from far away.
            if level > 0 || known(tile, walker) {
                wall(level, tile)
            } else {
                Wall::default()
            }
        });
        let field = WallField {
            origin,
            width,
            height,
            tiles,
        };
        update.walls.insert(level, Some(Arc::new(field)));
    }
    let ambient = AmbientField {
        origin,
        width,
        height,
        tiles: tiles(origin, |tile| {
            let inside = place(tile).iter().all(|side| *side < HOUSE);
            [if inside && known(tile, walker) {
                90
            } else {
                u8::MAX
            }; 3]
        }),
    };
    update.ambient.insert(0, Some(Arc::new(ambient)));
    let fog = FogField {
        origin,
        width,
        height,
        tiles: tiles(origin, |tile| {
            let [x, y] = [0, 1].map(|axis| tile[axis] - walker[axis]);
            if x * x + y * y <= SIGHT * SIGHT {
                Visibility::Visible
            } else if known(tile, walker) {
                Visibility::Remembered
            } else {
                Visibility::Unseen
            }
        }),
    };
    update.fog.insert(0, Some(Arc::new(fog)));
}

fn own(walker: [f64; 2]) -> Light {
    Light {
        height: 24.0,
        softness: 0.3,
        ..Light::new(walker, 7.0, [0.2, 0.2, 0.15])
    }
}

#[allow(clippy::cast_precision_loss)]
fn person(index: u32, frame: u32) -> WorldObject {
    let steps = i64::from(frame / FRAMES);
    let tile = [
        42 + steps + i64::from(index % 5) * 4,
        43 + i64::from(index / 5) * 12,
    ];
    let mut person = WorldObject::new(
        SemanticId(PEOPLE + index),
        tile,
        4,
        Anchor::Standing,
        world_texture(PILLAR),
    );
    let glide = (frame % FRAMES) as f32 / FRAMES as f32;
    person.offset_px = [24.0 * glide, 12.0 * glide];
    person
}

fn town(without: &BTreeSet<String>) -> WorldUpdate {
    let with = |part: &str| !without.contains(part);
    let lighting = Lighting {
        ambient: [0.3, 0.3, 0.45],
        tile_height: 34.0,
        ..Lighting::default()
    };
    let mut update = WorldUpdate {
        ground_layer_ranks: Some(2),
        lighting: Some(with("light").then_some(lighting)),
        ..WorldUpdate::default()
    };
    let mut id = 0;
    for tile in (0..TOWN).flat_map(|y| (0..TOWN).map(move |x| [x, y])) {
        for level in 0..STOREYS {
            if level == 0 || wall(level, tile).floor > 0 {
                id += 1;
                let texture = world_texture(if level == 0 { GRASS } else { SAND });
                let ground = WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, texture);
                update.put(WorldObject { level, ..ground });
            }
        }
    }
    for level in 1..STOREYS {
        let storey = Level {
            elevation: i32::from(level) * STOREY,
            heights: HeightField::empty(),
        };
        update.levels.insert(level, Some(Arc::new(storey)));
    }
    if with("sky") {
        let mut sky = Sky {
            open: [0.3, 0.3, 0.4],
            wall_height: 48.0,
            ..Sky::default()
        };
        let sun = SkyLight {
            softness: 0.1,
            ..SkyLight::new([-0.7, 0.4, 0.8], [0.5, 0.45, 0.3])
        };
        sky.lights[0] = with("sun").then_some(sun);
        update.sky = Some(Some(sky));
    }
    if with("lamps") {
        for index in 0..100_u32 {
            let at = [index % 10, index / 10].map(|at| f64::from(at) * 12.0 + 9.5);
            let lamp = Light {
                height: 40.0,
                softness: 0.2,
                flicker: (with("flicker") && index % 10 == 4 && index / 10 == 3).then_some(
                    Flicker {
                        depth: 0.2,
                        millis: 700,
                    },
                ),
                ..Light::new(at, 6.0, [1.0, 0.7, 0.4])
            };
            update.lights.insert(10 + index, Some(lamp));
        }
    }
    update
}

/// The median of the milliseconds a frame took: with a step, between steps and
/// standing.
fn walk(without: &BTreeSet<String>, check: bool) -> [f64; 3] {
    let with = |part: &str| !without.contains(part);
    let limits = SceneLimits {
        maximum_raster_samples: 1 << 32,
        ..SceneLimits::default()
    };
    // The first ones walk and the others stand.
    let walking = FRAMES * 12;
    let at = |frame: u32| {
        let along = f64::from(frame.min(walking)) / f64::from(FRAMES);
        [46.5 + along, 55.5]
    };
    let camera = |frame: u32| {
        Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center: at(frame),
            zoom: 2.0,
            width: 1920,
            height: 1080,
            sampling: Sampling::Nearest,
        }
        .on_whole_pixels()
    };
    #[allow(clippy::cast_possible_truncation)]
    let tile = |frame: u32| at(frame).map(|side| side.floor() as i64);
    let mut world = RetainedWorld::new(camera(0), limits);
    let mut first = town(without);
    fields(tile(0), &mut first);
    world.frame(first, camera(0), 0).unwrap();
    let mut times = [const { Vec::new() }; 3];
    for frame in 1..=walking * 2 {
        let mut update = WorldUpdate::default();
        let steps = tile(frame) != tile(frame - 1);
        if frame <= walking {
            if with("own") {
                update.lights.insert(1, Some(own(at(frame))));
            }
            for index in 0..10 {
                let shadow = with("shadows").then_some(Shadow {
                    height: 40.0,
                    radius: 0.35,
                    strength: 0.6,
                });
                update.put(WorldObject {
                    shadow,
                    ..person(index, frame)
                });
            }
        }
        if steps && with("fields") {
            fields(tile(frame), &mut update);
        }
        let started = Instant::now();
        let scene = world.frame(update, camera(frame), u64::from(frame) * 16);
        let took = started.elapsed().as_secs_f64() * 1_000.0;
        let scene = scene.unwrap();
        let kind = if steps {
            0
        } else {
            1 + usize::from(frame > walking)
        };
        times[kind].push(took);
        if check {
            let fresh = compile(&world.view(), limits).unwrap();
            assert!(scene.quads() == fresh.quads() && scene.light() == fresh.light());
        }
    }
    times.map(|mut times| {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    })
}

fn main() -> Result<(), String> {
    let mut without = BTreeSet::new();
    let mut check = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--without" => {
                let parts = arguments.next().ok_or("--without needs parts")?;
                without.extend(parts.split(',').map(str::to_owned));
            }
            "--check" => check = true,
            _ => return Err(format!("unknown argument {argument}")),
        }
    }
    let lit = walk(&without, check);
    without.insert("light".to_owned());
    let dark = walk(&without, false);
    println!("milliseconds   all  light");
    for (name, index) in [("step", 0), ("between", 1), ("standing", 2)] {
        println!(
            "{name:10} {:7.3} {:6.3}",
            lit[index],
            lit[index] - dark[index]
        );
    }
    Ok(())
}
