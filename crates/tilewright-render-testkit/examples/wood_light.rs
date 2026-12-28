// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! How long the light of a wood takes on the processor while somebody walks
//! through it with a lamp: with trunks that fill their tiles, with round ones and
//! with none. No graphics card takes part.
//!
//! ```sh
//! cargo run --release -p tilewright-render-testkit --example wood_light
//! ```

use std::{sync::Arc, time::Instant};
use tilewright_render_testkit::world_texture;
use tilewright_render_world::{
    Anchor, Camera, Light, Lighting, Projection, RetainedWorld, Sky, SkyLight, Wall, WallField,
    WorldObject, WorldUpdate,
};
use tilewright_scene::{Sampling, SceneLimits, SemanticId};

const SIDE: i64 = 80;
/// Frames from one tile to the next.
const FRAMES: u32 = 16;

fn tree([x, y]: [i64; 2]) -> bool {
    let dice = (x.wrapping_mul(73_856_093) ^ y.wrapping_mul(19_349_663)).wrapping_mul(83_492_791);
    y != 40 && (dice >> 7).rem_euclid(every()) == 0
}

/// One tile in how many has a tree.
fn every() -> i64 {
    static EVERY: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *EVERY.get_or_init(|| {
        std::env::args()
            .nth(1)
            .and_then(|every| every.parse().ok())
            .unwrap_or(5)
    })
}

#[allow(clippy::too_many_lines)]
/// The median and the 95th percentile of the milliseconds a frame took.
fn walk(trunk: Wall, lamps: bool, sun: bool) -> [f64; 2] {
    let limits = SceneLimits {
        maximum_raster_samples: 1 << 32,
        ..SceneLimits::default()
    };
    let at = |frame: u32| [28.5 + f64::from(frame) / f64::from(FRAMES), 40.5];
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
    let lighting = Lighting {
        ambient: [0.1, 0.1, 0.2],
        tile_height: 29.0,
        fade: 0.6,
        fade_height: 96.0,
        ..Lighting::default()
    };
    let mut update = WorldUpdate {
        ground_layer_ranks: Some(2),
        lighting: Some(Some(lighting)),
        ..WorldUpdate::default()
    };
    let tiles = || (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| [x, y]));
    for (id, tile) in (1..).zip(tiles()) {
        let ground = WorldObject::new(SemanticId(id), tile, 1, Anchor::Ground, world_texture(101));
        update.put(ground);
        if tree(tile) {
            let id = SemanticId(100_000 + id);
            let tree = WorldObject::new(id, tile, 4, Anchor::Standing, world_texture(103));
            update.put(tree);
        }
    }
    let side = 80;
    let field = WallField {
        origin: [0; 2],
        width: side,
        height: side,
        tiles: tiles()
            .map(|tile| if tree(tile) { trunk } else { Wall::default() })
            .collect(),
    };
    update.walls.insert(0, Some(Arc::new(field)));
    if lamps {
        for (id, tile) in (10..).zip(tiles().filter(|[x, y]| x % 8 == 4 && y % 8 == 3)) {
            let at = tile.map(|side| f64::from(u8::try_from(side).unwrap_or(0)) + 0.4);
            let lamp = Light {
                height: 40.0,
                softness: 0.4,
                ..Light::new(at, 6.0, [1.0, 0.7, 0.4])
            };
            update.lights.insert(id, Some(lamp));
        }
    }
    let sky = |frame: u32| {
        let mut sky = Sky {
            open: [0.3; 3],
            wall_height: 56.0,
            ..Sky::default()
        };
        #[allow(clippy::cast_precision_loss)]
        let toward = [0.2 + frame as f32 / 2_000.0, 0.45, 1.3];
        sky.lights[0] = sun.then_some(SkyLight {
            softness: 0.06,
            ..SkyLight::new(toward, [0.8; 3])
        });
        sky
    };
    update.sky = Some(sun.then(|| sky(0)));
    let mut world = RetainedWorld::new(camera(0), limits);
    let mut took_all = Vec::new();
    for frame in 0..=FRAMES * 16 {
        let light = Light {
            height: 24.0,
            softness: 0.4,
            ..Light::new(at(frame), 7.0, [0.62, 0.59, 0.55])
        };
        if !sun {
            update.lights.insert(1, Some(light));
        } else if frame > 0 {
            update.sky = Some(Some(sky(frame)));
        }
        let started = Instant::now();
        let scene = world.frame(update, camera(if sun { 0 } else { frame }), 0);
        let took = started.elapsed().as_secs_f64() * 1_000.0;
        assert!(scene.is_ok_and(|scene| scene.light().is_some()));
        if frame > 0 {
            took_all.push(took);
        }
        update = WorldUpdate::default();
    }
    took_all.sort_by(f64::total_cmp);
    [took_all.len() / 2, took_all.len() * 19 / 20].map(|index| took_all[index])
}

fn main() {
    let whole = Wall {
        body: u8::MAX,
        ..Wall::default()
    };
    let round = Wall { round: 6, ..whole };
    println!("median and 95th percentile of a frame, in milliseconds");
    for (name, lamps, sun) in [
        ("own light", false, false),
        ("own light among lamps", true, false),
        ("sun that moves", false, true),
    ] {
        for (kind, trunk) in [
            ("none", Wall::default()),
            ("whole", whole),
            ("round", round),
        ] {
            let mut best = [f64::INFINITY; 2];
            for _ in 0..3 {
                let took = walk(trunk, lamps, sun);
                best = [best[0].min(took[0]), best[1].min(took[1])];
            }
            println!("{name:22} {kind:6} {:7.3} {:7.3}", best[0], best[1]);
        }
    }
}
