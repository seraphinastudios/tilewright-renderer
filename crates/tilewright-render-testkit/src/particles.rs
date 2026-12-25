// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Particles in the reference renderer, and the corpus scene that has them.

use crate::{
    Images,
    atlas::{ATLAS_FRAME_SIZE, ATLAS_ID, atlas_digest, atlas_quad, frame},
    smooth::SmoothFrame,
};
use std::{iter::Peekable, slice::Iter, sync::Arc};
use tilewright_render_api::{Error as RenderError, FrameOutput};
use tilewright_render_resources::{Rgba8Image, check_particle_frames, draw_particle_rgba8};
use tilewright_scene::{
    Digest256, Error, Layer, PARTICLE_STEPS, Particle, ParticleRun, ParticleShape, ParticleTexture,
    Quad, ResourceId, SceneBundle, SceneLimits, TextureRect, Viewport,
};

type Key = (ResourceId, u64, Digest256);

/// One run of a scene, ready to draw.
pub(crate) struct Run<'a> {
    quads: usize,
    particles: &'a [Particle],
    image: Option<Arc<Rgba8Image>>,
}

const fn key(texture: &ParticleTexture) -> Key {
    (
        texture.resource_id,
        texture.resource_revision,
        texture.resource_digest,
    )
}

/// The textures that a scene's runs name.
pub(crate) fn run_textures(scene: &SceneBundle) -> impl Iterator<Item = Key> {
    scene
        .particle_runs()
        .iter()
        .filter_map(|run| run.texture.as_ref().map(key))
}

/// Loads the runs' textures and checks their art, run after run.
pub(crate) fn prepare<'a>(
    scene: &'a SceneBundle,
    images: &mut Images<'_>,
) -> Result<Vec<Run<'a>>, RenderError> {
    let mut left = scene.particles();
    let mut runs = Vec::with_capacity(scene.particle_runs().len());
    for run in scene.particle_runs() {
        let (particles, rest) = left.split_at(run.count);
        left = rest;
        let image = run
            .texture
            .as_ref()
            .map(|texture| images.get(key(texture)))
            .transpose()?;
        if let Some(image) = &image {
            check_particle_frames(particles, image.width(), image.height())
                .map_err(|error| RenderError::Resource(error.to_string()))?;
        }
        runs.push(Run {
            quads: run.quads,
            particles,
            image,
        });
    }
    Ok(runs)
}

/// Draws the runs that come before quad `index`.
pub(crate) fn draw_before(
    index: usize,
    runs: &mut Peekable<Iter<'_, Run<'_>>>,
    output: &mut FrameOutput,
    smooth: &mut SmoothFrame<'_>,
) {
    while let Some(run) = runs.next_if(|run| run.quads <= index) {
        for particle in run.particles {
            draw_particle_rgba8(
                &mut output.rgba8,
                output.width,
                output.height,
                particle,
                run.image.as_deref(),
            );
            smooth.draw_particle(
                particle,
                run.image.as_deref(),
                [output.width, output.height],
            );
        }
    }
}

fn atlas_texture() -> ParticleTexture {
    ParticleTexture {
        resource_id: ATLAS_ID,
        resource_revision: 1,
        resource_digest: atlas_digest(),
    }
}

/// Whole numbers without a pattern.
struct Dice(u32);

impl Dice {
    /// From 0 to below `sides`.
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 16) % sides
    }

    fn between(&mut self, least: i32, most: i32) -> i32 {
        least + i32::try_from(self.roll(least.abs_diff(most) + 1)).unwrap_or(0)
    }

    fn half(&mut self, most: u32) -> u16 {
        u16::try_from(4 + self.roll(most)).unwrap_or(4)
    }

    fn byte(&mut self) -> u8 {
        u8::try_from(self.roll(256)).unwrap_or(0)
    }

    fn turn(&mut self) -> [i16; 2] {
        Particle::turn_toward([(); 2].map(|()| f64::from(self.between(-100, 100))))
    }
}

/// A floor, two posts, and a panel of the interface.
#[allow(clippy::cast_precision_loss)]
fn backdrop(width: u32, height: u32) -> Vec<Quad> {
    let side = ATLAS_FRAME_SIZE * 2;
    let square = |id: u32, art, [x, y]: [u32; 2], [wide, high]: [u32; 2]| {
        let [left, top] = [x as f32, y as f32];
        atlas_quad(
            id,
            0,
            art,
            [left, top, left + wide as f32, top + high as f32],
        )
    };
    let mut quads = Vec::new();
    for y in 0..height.div_ceil(side) {
        for x in 0..width.div_ceil(side) {
            let id = u32::try_from(quads.len()).unwrap_or(0) + 1;
            quads.push(Quad {
                depth: -1,
                painter_order: id,
                ..square(id, frame((x + y) % 4, 3), [x * side, y * side], [side; 2])
            });
        }
    }
    let first = u32::try_from(quads.len()).unwrap_or(0) + 1;
    for (id, x) in [(first, 48), (first + 1, 104)] {
        quads.push(Quad {
            painter_order: id,
            ..square(id, frame(2, 3), [x, 24], [16, 64])
        });
    }
    quads.push(Quad {
        layer: Layer::Interface,
        ..square(first + 2, frame(0, 3), [0, height - 16], [80, 16])
    });
    quads
}

/// Particles of every shape between a floor, two posts and a panel on top:
/// turned, off the edges, over each other, and one stack of smoke 85 deep.
///
/// The art is opaque and unscaled in colour, so that every renderer agrees on
/// it exactly and any difference is the particles'.
///
/// # Errors
/// Returns [`Error::InvalidValue`] for a view smaller than 160 × 96.
pub fn particles_scene(width: u32, height: u32) -> Result<SceneBundle, Error> {
    if width < 160 || height < 96 {
        return Err(Error::InvalidValue);
    }
    let quads = backdrop(width, height);
    // The posts and the panel come last.
    let world = quads.len() - 1;
    let floor = world - 2;
    let viewport = Viewport {
        width,
        height,
        scale_milli: 1_000,
    };
    let limits = SceneLimits::default();
    let scene = SceneBundle::from_quads(1, 375, viewport, [0.0, 0.0, 0.0, 1.0], quads, limits)?;

    let mut dice = Dice(7);
    let [right, bottom] = [width, height].map(|side| i32::try_from(side * 8).unwrap_or(0));
    let mut any = |shape, most| Particle {
        center: [
            dice.between(-60, right + 60),
            dice.between(-60, bottom + 60),
        ],
        half: [dice.half(most), dice.half(most)],
        turn: dice.turn(),
        color: [(); 4].map(|()| dice.byte()),
        shine: [0, 255, dice.byte()][dice.roll(3) as usize],
        shape,
    };
    let shapes = [
        ParticleShape::Spot,
        ParticleShape::Ring,
        ParticleShape::Streak,
        ParticleShape::Flake,
    ];
    let mut particles = Vec::new();
    let mut runs = Vec::new();
    let mut run = |quads, texture, own: Vec<Particle>| {
        runs.push(ParticleRun {
            quads,
            count: own.len(),
            texture,
        });
        particles.extend(own);
    };
    // Behind both posts, between them, and before both.
    for (place, count) in [(floor, 60), (floor + 1, 40), (world, 60)] {
        run(
            place,
            None,
            (0..count)
                .map(|index| any(shapes[index % 4], 160))
                .collect(),
        );
    }
    run(
        world,
        Some(atlas_texture()),
        (0..24)
            .map(|index| match index % 3 {
                0 => any(shapes[2], 90),
                _ => any(ParticleShape::Art(frame(index % 4, index % 2)), 120),
            })
            .collect(),
    );
    run(
        world,
        None,
        (0..85)
            .map(|index| Particle {
                center: [1_000 + index % 7 * 9, 380 - index % 5 * 11],
                half: [200, 200],
                turn: Particle::UPRIGHT,
                color: [90, 80, 76, 24],
                shine: 0,
                shape: ParticleShape::Spot,
            })
            .collect(),
    );
    scene.with_particles(particles, runs, limits)
}

/// One scene with a piece of art as a particle and one with it as a quad of
/// the same size in the same place, its middle `middle` steps from a corner
/// of a pixel.
///
/// # Errors
/// Returns [`Error::InvalidValue`] for art that is not inside the atlas.
#[allow(clippy::cast_precision_loss)]
pub fn art_and_quad_scenes([wide, high]: [u16; 2], middle: i32) -> Result<[SceneBundle; 2], Error> {
    let limits = SceneLimits::default();
    let viewport = Viewport {
        width: 32,
        height: 32,
        scale_milli: 1_000,
    };
    let art = TextureRect {
        width: u32::from(wide),
        height: u32::from(high),
        ..frame(1, 3)
    };
    let center = 16 * PARTICLE_STEPS + middle;
    let edges = |size: u16| {
        let at = center as f32 / PARTICLE_STEPS as f32;
        [at - f32::from(size) / 2.0, at + f32::from(size) / 2.0]
    };
    let ([left, right], [top, bottom]) = (edges(wide), edges(high));
    let scene = |quads: Vec<Quad>| {
        SceneBundle::from_quads(1, 0, viewport, [0.0, 0.0, 0.0, 1.0], quads, limits)
    };
    let particle = Particle {
        center: [center; 2],
        half: [wide * 4, high * 4],
        turn: Particle::UPRIGHT,
        color: [255; 4],
        shine: 0,
        shape: ParticleShape::Art(art),
    };
    let run = ParticleRun {
        quads: 0,
        count: 1,
        texture: Some(atlas_texture()),
    };
    Ok([
        scene(Vec::new())?.with_particles(vec![particle], vec![run], limits)?,
        scene(vec![atlas_quad(1, 0, art, [left, top, right, bottom])])?,
    ])
}

#[cfg(test)]
mod tests {
    use super::art_and_quad_scenes;
    use crate::{ReferenceRenderer, atlas_provider, offscreen_target};
    use tilewright_render_api::{RenderRequest, Renderer};

    /// Art shows the texels that a quad of the same size shows, wherever its
    /// edges are.
    #[test]
    fn art_lies_like_a_quad() {
        let mut renderer = ReferenceRenderer::new(offscreen_target(32, 32)).unwrap();
        let resources = atlas_provider().unwrap();
        for wide in 1..=16 {
            for high in [1, 2, 3, 8, 15, 16] {
                for middle in 0..8 {
                    let pictures =
                        art_and_quad_scenes([wide, high], middle)
                            .unwrap()
                            .map(|scene| {
                                let request = RenderRequest {
                                    scene: &scene,
                                    resources: resources.clone(),
                                };
                                renderer.render(request).unwrap().rgba8
                            });
                    assert!(
                        pictures[0] == pictures[1],
                        "{wide} by {high}, {middle} steps from a corner"
                    );
                    let black = |pixel: &&[u8]| pixel[..3] != [0; 3];
                    let shown = pictures[0].chunks_exact(4).filter(black).count();
                    assert_eq!(shown, usize::from(wide) * usize::from(high));
                }
            }
        }
    }
}
