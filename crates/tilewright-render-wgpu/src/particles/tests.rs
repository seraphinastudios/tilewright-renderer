// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{INSTANCE_BYTES, WgpuRenderer};
use crate::tests::{fill_texture_cache, open_renderer};
use std::sync::Arc;
use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::ResourceProvider;
use tilewright_render_testkit::{
    ATLAS_ID, FakeResourceProvider, PARTICLE_BYTES, ReferenceRenderer, art_and_quad_scenes,
    atlas_digest, atlas_provider, lit_show_through_world_scene, offscreen_target, particles_scene,
    synthetic_digest, synthetic_provider, synthetic_scene, world_provider,
};
use tilewright_scene::{
    Bloom, Grade, Particle, ParticleRun, ParticleShape, ParticleTexture, ResourceId, SceneBundle,
    SceneLimits, TextureRect,
};

fn renderer(scene: &SceneBundle) -> Option<WgpuRenderer> {
    let viewport = scene.viewport();
    let made = open_renderer(offscreen_target(viewport.width, viewport.height));
    if made.is_err() {
        eprintln!("skipping GPU particle test: no supported adapter");
    }
    made.ok()
}

fn reference(
    scene: &SceneBundle,
    resources: &Arc<FakeResourceProvider>,
) -> Result<FrameOutput, Error> {
    let viewport = scene.viewport();
    ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height))?.render(
        RenderRequest {
            scene,
            resources: resources.clone(),
        },
    )
}

/// Both pictures and every plane. The shader is exact, and so are GPUs whose
/// blending rounds to the nearest. Mesa's software renderer in version 25.2
/// rounds 24 of the 65,536 products it may meet the wrong way, by one step.
fn assert_same(
    renderer: &mut WgpuRenderer,
    scene: &SceneBundle,
    resources: &Arc<FakeResourceProvider>,
) -> FrameOutput {
    let actual = renderer
        .render(RenderRequest {
            scene,
            resources: resources.clone(),
        })
        .unwrap();
    let expected = reference(scene, resources).unwrap();
    let off: Vec<u8> = actual
        .rgba8
        .iter()
        .zip(&expected.rgba8)
        .map(|(actual, expected)| actual.abs_diff(*expected))
        .filter(|off| *off != 0)
        .collect();
    let most = off.iter().max();
    assert!(most <= Some(&1), "off by {most:?}");
    let few = actual.rgba8.len() / 200;
    assert!(off.len() <= few, "{} bytes are off", off.len());
    assert_eq!(actual.semantic_ids, expected.semantic_ids);
    assert_eq!(actual.depth, expected.depth);
    assert_eq!(actual.coverage, expected.coverage);
    actual
}

#[test]
fn an_instance_is_as_large_as_the_reference_counts() {
    assert_eq!(INSTANCE_BYTES, PARTICLE_BYTES);
}

#[test]
fn particles_match_the_reference() {
    let resources = atlas_provider().unwrap();
    for (width, height) in [(160, 96), (201, 119), (640, 360)] {
        let scene = particles_scene(width, height).unwrap();
        let Some(mut renderer) = renderer(&scene) else {
            return;
        };
        let frame = assert_same(&mut renderer, &scene, &resources);
        // Without them the picture is another, but picking is the same.
        let plain = scene
            .with_particles(Vec::new(), Vec::new(), SceneLimits::default())
            .unwrap();
        let without = assert_same(&mut renderer, &plain, &resources);
        assert_ne!(frame.rgba8, without.rgba8);
        assert_eq!(frame.semantic_ids, without.semantic_ids);
    }
}

/// Its texels are found in whole numbers, so also those on an edge are the same,
/// whichever way it is turned.
#[test]
fn art_matches_wherever_its_edges_are() {
    let resources = atlas_provider().unwrap();
    let first = art_and_quad_scenes([1, 1], 0).unwrap();
    let Some(mut renderer) = renderer(&first[0]) else {
        return;
    };
    for wide in [1, 2, 3, 7, 16] {
        for high in [1, 2, 15] {
            for middle in 0..8 {
                let [art, _] = art_and_quad_scenes([wide, high], middle).unwrap();
                let (particle, runs) = (art.particles()[0], art.particle_runs().to_vec());
                for turn in [[16_384, 0], [0, 16_384], [-16_384, 0], [0, -16_384]] {
                    let turned = vec![Particle { turn, ..particle }];
                    let limits = SceneLimits::default();
                    let scene = art.clone().with_particles(turned, runs.clone(), limits);
                    assert_same(&mut renderer, &scene.unwrap(), &resources);
                }
            }
        }
    }
}

#[test]
fn particles_glow_with_bloom_and_lie_under_the_interface() {
    let scene = particles_scene(200, 120).unwrap();
    let Some(mut renderer) = renderer(&scene) else {
        return;
    };
    let resources = atlas_provider().unwrap();
    let bloomed = scene
        .clone()
        .with_bloom(Some(Bloom {
            threshold: 0.5,
            strength: 0.8,
            radius: 20.0,
        }))
        .unwrap();
    let glows = assert_same(&mut renderer, &bloomed, &resources);
    let plain = assert_same(&mut renderer, &scene, &resources);
    assert_ne!(glows.rgba8, plain.rgba8);
    let interface = |frame: &FrameOutput| frame.rgba8[(110 * 200 + 40) * 4..][..4].to_vec();
    assert_eq!(interface(&glows), interface(&plain));
}

/// Runs change the pipeline and its buffers, so every stretch of quads has to
/// bind the light again, in the picture and in bloom's own target.
#[test]
fn particles_lie_between_the_quads_of_a_lit_scene() {
    let bright = lit_show_through_world_scene(255, 190).unwrap();
    let Some(mut renderer) = renderer(&bright) else {
        return;
    };
    assert!(bright.reveals() && bright.light().is_some());
    let resources = world_provider().unwrap();
    let quads = bright.world_quads();
    let texture = bright.quads()[0];
    let texture = ParticleTexture {
        resource_id: texture.resource_id,
        resource_revision: texture.resource_revision,
        resource_digest: texture.resource_digest,
    };
    let (mut particles, mut runs) = (Vec::new(), Vec::new());
    for (index, before) in (0..=quads).step_by(quads / 12).enumerate() {
        let across = i32::try_from(index).unwrap() * 150;
        for (row, shape) in [
            ParticleShape::Spot,
            ParticleShape::Ring,
            ParticleShape::Art(TextureRect::whole(4, 4)),
        ]
        .into_iter()
        .enumerate()
        {
            particles.push(Particle {
                center: [across + 80, 400 + 300 * i32::try_from(row).unwrap()],
                half: [130, 90],
                turn: Particle::turn_toward([2.0, 1.0]),
                color: [255, 180, 90, 200],
                shine: 60,
                shape,
            });
        }
        runs.push(ParticleRun {
            quads: before,
            count: 3,
            texture: Some(texture),
        });
    }
    let bright = bright
        .with_particles(particles, runs, SceneLimits::default())
        .unwrap();
    let dull = bright.clone().with_bloom(None).unwrap();
    let graded = bright
        .clone()
        .with_grade(Some(Grade {
            tint: [0.8, 0.9, 1.0],
            contrast: 0.9,
            saturation: 0.6,
        }))
        .unwrap();
    // One step in the picture, one more from bloom, and what a grade adds.
    for (scene, allowed) in [(dull, 1), (bright, 2), (graded, 3)] {
        let frame = renderer
            .render(RenderRequest {
                scene: &scene,
                resources: resources.clone(),
            })
            .unwrap();
        let expected = reference(&scene, &resources).unwrap();
        let most = frame
            .rgba8
            .iter()
            .zip(&expected.rgba8)
            .map(|(actual, expected)| actual.abs_diff(*expected))
            .max();
        assert!(most <= Some(allowed), "{most:?} of {allowed}");
        assert_eq!(frame.semantic_ids, expected.semantic_ids);
        assert_eq!(frame.depth, expected.depth);
        assert_eq!(frame.coverage, expected.coverage);
    }
}

#[test]
fn the_largest_particle_matches_at_every_turn() {
    let scene = synthetic_scene(64, 64)
        .unwrap()
        .with_particles(Vec::new(), Vec::new(), SceneLimits::default())
        .unwrap();
    let Some(mut renderer) = renderer(&scene) else {
        return;
    };
    let limits = SceneLimits::default();
    let black = |particle| {
        SceneBundle::from_quads(1, 0, scene.viewport(), [0.0; 4], [], limits)
            .and_then(|scene| {
                scene.with_particles(
                    vec![particle],
                    vec![ParticleRun {
                        quads: 0,
                        count: 1,
                        texture: None,
                    }],
                    limits,
                )
            })
            .unwrap()
    };
    let resources = synthetic_provider().unwrap();
    let mut seen = 0;
    for step in 0..24_i32 {
        let angle = f64::from(step) * 0.27;
        for half in [[8_192, 8_192], [8_192, 9], [1, 1], [5, 40]] {
            let reach = f64::from(half[0]) * 0.9;
            #[allow(clippy::cast_possible_truncation)]
            let center = [angle.cos(), angle.sin()].map(|axis| 256 - (axis * reach) as i32);
            let scene = black(Particle {
                center,
                half,
                turn: Particle::turn_toward([angle.cos(), angle.sin()]),
                color: [255, 130, 7, 255],
                shine: 90,
                shape: ParticleShape::Streak,
            });
            let frame = assert_same(&mut renderer, &scene, &resources);
            seen += usize::from(frame.rgba8.iter().any(|value| *value != 0));
        }
    }
    assert!(seen > 48, "{seen}");
}

/// A texture that only particles show is loaded, counted, kept, and freed.
#[test]
fn run_textures_are_cached_like_any_other() {
    let scene = synthetic_scene(64, 64).unwrap();
    let Some(mut renderer) = renderer(&scene) else {
        return;
    };
    let resources = Arc::new(FakeResourceProvider::default());
    for (id, digest, from) in [
        (ResourceId(1), synthetic_digest(), synthetic_provider()),
        (ATLAS_ID, atlas_digest(), atlas_provider()),
    ] {
        let blob = from
            .unwrap()
            .load(tilewright_render_resources::ResourceRequest {
                id,
                revision: 1,
                digest,
                maximum_bytes: 1 << 20,
            })
            .unwrap();
        resources.insert(id, 1, blob.bytes().to_vec()).unwrap();
    }
    let with = |rect| {
        let particle = Particle {
            center: [256, 256],
            half: [100, 100],
            turn: Particle::UPRIGHT,
            color: [255; 4],
            shine: 0,
            shape: ParticleShape::Art(rect),
        };
        scene
            .clone()
            .with_particles(
                vec![particle],
                vec![ParticleRun {
                    quads: 1,
                    count: 1,
                    texture: Some(ParticleTexture {
                        resource_id: ATLAS_ID,
                        resource_revision: 1,
                        resource_digest: atlas_digest(),
                    }),
                }],
                SceneLimits::default(),
            )
            .unwrap()
    };
    let outside = with(TextureRect::whole(65, 64));
    let request = RenderRequest {
        scene: &outside,
        resources: resources.clone(),
    };
    let failed = renderer.render(request).unwrap_err();
    assert!(matches!(failed, Error::Resource(_)), "{failed:?}");
    assert_eq!(reference(&outside, &resources).unwrap_err(), failed);

    let inside = with(TextureRect::whole(64, 64));
    let expected = reference(&inside, &resources).unwrap();
    for loads in [2, 0] {
        let frame = renderer
            .render(RenderRequest {
                scene: &inside,
                resources: resources.clone(),
            })
            .unwrap();
        assert_eq!(frame.metrics.resource_requests, loads);
        if loads == 2 {
            assert_eq!(
                frame.metrics.uploaded_bytes,
                expected.metrics.uploaded_bytes
            );
        }
    }

    // Eviction spares it while a run shows it, and only then.
    let atlas = |renderer: &WgpuRenderer| renderer.textures.keys().any(|key| key.0 == ATLAS_ID);
    for (scene, loads, stays) in [(&inside, 0, true), (&scene, 0, false), (&inside, 1, true)] {
        fill_texture_cache(&mut renderer);
        let frame = renderer
            .render(RenderRequest {
                scene,
                resources: resources.clone(),
            })
            .unwrap();
        assert_eq!(frame.metrics.resource_requests, loads);
        assert_eq!(atlas(&renderer), stays);
        assert!(renderer.textures.len() <= 2);
    }
}

#[test]
fn shader_is_valid_portable_wgsl() {
    let module = naga::front::wgsl::parse_str(include_str!("../particles.wgsl")).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
}
