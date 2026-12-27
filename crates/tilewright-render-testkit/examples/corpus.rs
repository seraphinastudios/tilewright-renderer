// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use sha2::{Digest, Sha256};
use std::{fmt::Write as _, time::Instant};
use tilewright_render_api::{RenderRequest, Renderer};
use tilewright_render_testkit::{
    ATLAS_ID, CoverView, RELIEF_ART_ID, RELIEF_MAP_ID, ReferenceRenderer, atlas_digest,
    atlas_provider, atlas_scene, bloom_world_scene, contact_world_scene,
    corpus_maximum_rgba_channel_difference, cover_provider, cover_textures, cover_world_scene,
    dense_scene, effects_world_scene, faces_world_scene, facing_world_scene, fog_world_scene,
    grade_world_scene, hidden_line_world_scene, iso_world_scene, large_art_world_scene,
    levels_world_scene, lit_world_scene, moving_effects_world_scene, offscreen_target,
    particles_scene, pictures_world_scene, pivot_world_scene, relief_art, relief_map,
    relief_provider, relief_scene, shapes_world_scene, shared_ui_provider, shared_ui_scene,
    show_through_world_scene, sky_world_scene, storey_cut_world_scene, storeys_world_scene,
    structural_scene, surfaces_world_scene, synthetic_digest, synthetic_provider, synthetic_scene,
    terrain_world_scene, top_down_world_scene, water_world_scene, world_provider, world_texture,
};
use tilewright_scene::{Digest256, SceneBundle};

/// How many times a scenario is drawn at most before it counts as too slow. A
/// machine that does other work at the same time only ever adds to the time, so
/// the best one counts.
const MOST_TRIES: u32 = 3;

/// The resources a corpus scenario draws from.
#[derive(Clone, Copy)]
enum Resources {
    Synthetic,
    World,
    Atlas,
    Relief,
    Cover,
    Ui,
}

/// Every fixture texture the scenarios draw: its name, identity, size and
/// digest. The manifest records each one's provenance beside these.
fn resources() -> Vec<(&'static str, u64, u32, u32, Digest256)> {
    let mut resources = vec![("synthetic-2x2", 1, 2, 2, synthetic_digest())];
    for (name, id) in [
        ("world-grass", 101),
        ("world-sand", 102),
        ("world-pillar", 103),
        ("world-orb", 104),
        ("world-meadow", 105),
        ("world-stone", 106),
        ("world-turf", 107),
        ("world-paving", 108),
    ] {
        let texture = world_texture(id);
        resources.push((name, id, texture.width, texture.height, texture.digest));
    }
    resources.push(("atlas-character-sheet", ATLAS_ID.0, 64, 64, atlas_digest()));
    let digest = |bytes: Vec<u8>| Digest256(Sha256::digest(bytes).into());
    resources.push(("relief-art", RELIEF_ART_ID.0, 32, 16, digest(relief_art())));
    let map = relief_map().unwrap_or_default();
    resources.push(("relief-map", RELIEF_MAP_ID.0, 48, 24, digest(map)));
    for (name, id, [width, height], digest) in cover_textures() {
        resources.push((name, id.0, width, height, digest));
    }
    resources.push((
        "ui-roboto-mono-atlas",
        301,
        512,
        256,
        Digest256(tilewright_render_ui::builtin::ATLAS_SHA256),
    ));
    resources.push((
        "ui-solid",
        302,
        1,
        1,
        Digest256(tilewright_render_ui::builtin::SOLID_SHA256),
    ));
    resources
}

fn print_resources() {
    for (index, (name, id, width, height, sha256)) in resources().into_iter().enumerate() {
        println!(
            "{}{{\"name\":\"{name}\",\"resource_id\":{id},\"revision\":1,\"width\":{width},\"height\":{height},\"sha256\":\"{}\"}}",
            if index == 0 { "" } else { "," },
            hex(&sha256.0),
        );
    }
}

type Case = (&'static str, SceneBundle, u64, Resources);

#[allow(clippy::too_many_lines)] // A list.
fn cases() -> Result<[Case; 34], tilewright_scene::Error> {
    Ok([
        (
            "overlap-square",
            synthetic_scene(16, 16)?,
            50_000_u64,
            Resources::Synthetic,
        ),
        (
            "unaligned-wide",
            synthetic_scene(31, 17)?,
            50_000,
            Resources::Synthetic,
        ),
        (
            "structural-fog-ui",
            structural_scene(48, 48)?,
            75_000,
            Resources::Synthetic,
        ),
        (
            "high-density-1024",
            dense_scene(128, 128)?,
            250_000,
            Resources::Synthetic,
        ),
        (
            "world-iso-terrain",
            iso_world_scene(192, 128)?,
            400_000,
            Resources::World,
        ),
        (
            "world-top-down",
            top_down_world_scene(96, 64)?,
            200_000,
            Resources::World,
        ),
        (
            "world-levels",
            levels_world_scene(224, 160)?,
            500_000,
            Resources::World,
        ),
        (
            "world-terrain",
            terrain_world_scene(224, 192)?,
            500_000,
            Resources::World,
        ),
        (
            "world-surfaces",
            surfaces_world_scene(288, 224)?,
            500_000,
            Resources::World,
        ),
        (
            "world-effects",
            effects_world_scene(288, 224)?,
            500_000,
            Resources::World,
        ),
        (
            "world-moving-effects",
            moving_effects_world_scene(288, 224)?,
            500_000,
            Resources::World,
        ),
        (
            "world-large-art",
            large_art_world_scene(320, 224)?,
            500_000,
            Resources::World,
        ),
        (
            "world-storey-cut",
            storey_cut_world_scene(256, 192)?,
            500_000,
            Resources::World,
        ),
        (
            "world-light",
            lit_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-light-storeys",
            storeys_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-light-sky",
            sky_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-contact",
            contact_world_scene(192, 128)?,
            500_000,
            Resources::World,
        ),
        (
            "world-bloom",
            bloom_world_scene(255, 190)?,
            750_000,
            Resources::World,
        ),
        (
            "world-water",
            water_world_scene(192, 128)?,
            500_000,
            Resources::World,
        ),
        (
            "world-grade",
            grade_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-round-fog",
            fog_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-pivot",
            pivot_world_scene(256, 192)?,
            500_000,
            Resources::World,
        ),
        (
            "world-show-through",
            show_through_world_scene(224, 160)?,
            500_000,
            Resources::World,
        ),
        (
            "world-hidden-line",
            hidden_line_world_scene(224, 160)?,
            500_000,
            Resources::World,
        ),
        (
            "world-faces",
            faces_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-shapes",
            shapes_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-facing",
            facing_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "world-ground-pictures",
            pictures_world_scene(256, 192)?,
            750_000,
            Resources::World,
        ),
        (
            "atlas-layered-characters",
            atlas_scene(112, 64)?,
            200_000,
            Resources::Atlas,
        ),
        (
            "particles",
            particles_scene(200, 120)?,
            500_000,
            Resources::Atlas,
        ),
        (
            "relief-lamps",
            relief_scene(192, 128)?,
            200_000,
            Resources::Relief,
        ),
        (
            "world-cover",
            cover_world_scene(&CoverView::corpus())?,
            4_000_000,
            Resources::Cover,
        ),
        (
            "shared-ui-dpi-125",
            shared_ui_scene(400, 240)?,
            400_000,
            Resources::Ui,
        ),
        (
            "shared-ui-dpi-150",
            shared_ui_scene(480, 288)?,
            500_000,
            Resources::Ui,
        ),
    ])
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("{{\"schema_version\":1,\"resources\":[");
    print_resources();
    println!("],\"cases\":[");
    for (index, (name, scene, maximum_micros, resources)) in cases()?.into_iter().enumerate() {
        let viewport = scene.viewport();
        let mut best_micros = u64::MAX;
        let mut tries = 0;
        let frame = loop {
            let started = Instant::now();
            let frame = ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height))?
                .render(RenderRequest {
                    scene: &scene,
                    resources: match resources {
                        Resources::Synthetic => synthetic_provider()?,
                        Resources::World => world_provider()?,
                        Resources::Atlas => atlas_provider()?,
                        Resources::Relief => relief_provider()?,
                        Resources::Cover => cover_provider()?,
                        Resources::Ui => shared_ui_provider()?,
                    },
                })?;
            let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
            best_micros = best_micros.min(micros);
            tries += 1;
            if best_micros <= maximum_micros || tries == MOST_TRIES {
                break frame;
            }
        };
        // Beside the output, so that a log shows how near the limits are.
        eprintln!("scenario={name} best_micros={best_micros} limit={maximum_micros} tries={tries}");
        if best_micros > maximum_micros {
            return Err(format!(
                "scenario {name} took too long: the best of {tries} tries was {best_micros} \
                 microseconds, and the limit is {maximum_micros}"
            )
            .into());
        }
        let semantic = frame
            .semantic_ids
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect::<Vec<_>>();
        let depth = frame
            .depth
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect::<Vec<_>>();
        println!(
            "{}{{\"name\":\"{}\",\"width\":{},\"height\":{},\"clock_millis\":{},\"maximum_rgba_channel_difference\":{},\"performance\":{{\"maximum_cpu_micros\":{},\"quad_count\":{},\"resource_requests\":{},\"uploaded_bytes\":{},\"vertex_count\":{},\"vertex_allocation_bytes\":{},\"target_allocation_bytes\":{}}},\"digests\":{{\"rgba8\":\"{}\",\"semantic_u32le\":\"{}\",\"depth_i16le\":\"{}\",\"coverage_u8\":\"{}\"}}}}",
            if index == 0 { "" } else { "," },
            name,
            viewport.width,
            viewport.height,
            scene.clock_millis(),
            corpus_maximum_rgba_channel_difference(name),
            maximum_micros,
            scene.quads().len(),
            frame.metrics.resource_requests,
            frame.metrics.uploaded_bytes,
            frame.metrics.vertex_count,
            frame.metrics.vertex_allocation_bytes,
            frame.metrics.target_allocation_bytes,
            digest(&frame.rgba8),
            digest(&semantic),
            digest(&depth),
            digest(&frame.coverage),
        );
    }
    println!("]}}");
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut output, "{byte:02x}").expect("writing to a String cannot fail");
    }
    output
}
