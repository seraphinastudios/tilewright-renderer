// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Puts an interface over a scene.

use crate::{
    Error, Layer, MAXIMUM_SCENE_TEXTURES, Quad, SceneBundle, SceneLimits, TextureIdentity,
    raster_samples, relief, validate_quad,
};
use std::collections::HashSet;

impl SceneBundle {
    /// The scene with these quads added to its interface. Everything else stays
    /// as it is, whatever a scene can hold. The new quads are checked as
    /// [`SceneBundle::from_tables`] checks them, may use the light and the lists
    /// that the scene has, and are sorted among those of its interface.
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a quad that is not valid or not
    /// [`Layer::Interface`], [`Error::DuplicateSemanticId`] for an identity and
    /// part that the scene has already, and [`Error::LimitExceeded`] if both
    /// together are over a limit.
    pub fn with_overlay(
        mut self,
        quads: impl IntoIterator<Item = Quad>,
        limits: SceneLimits,
    ) -> Result<Self, Error> {
        let viewport = self.viewport;
        if viewport.width > limits.maximum_dimension
            || viewport.height > limits.maximum_dimension
            || u64::from(viewport.width) * u64::from(viewport.height) > limits.maximum_pixels
        {
            return Err(Error::InvalidValue);
        }
        let world = self.world_quads();
        let things = self.solid().into_iter().flat_map(|solid| &solid.things);
        let mut identities: HashSet<_> = things
            .map(|thing| (thing.semantic_id, thing.part))
            .chain(self.quads.iter().map(|quad| (quad.semantic_id, quad.part)))
            .collect();
        for quad in quads {
            if self.quads.len() >= limits.maximum_quads {
                return Err(Error::LimitExceeded);
            }
            if quad.layer != Layer::Interface
                || (quad.relief.is_some() && relief::entry(&self.reliefs, &quad).is_none())
            {
                return Err(Error::InvalidValue);
            }
            // Nothing lies on the interface.
            validate_quad(&quad, self.light.as_deref(), None, limits.maximum_dimension)?;
            if !identities.insert((quad.semantic_id, quad.part)) {
                return Err(Error::DuplicateSemanticId);
            }
            // Quads of the interface have no lines.
            let samples = raster_samples(&quad, None, viewport);
            self.raster_samples = self.raster_samples.saturating_add(samples);
            self.quads.push(quad);
        }
        // `raster_samples` leaves particles out.
        let sparks: u64 = self
            .particles()
            .iter()
            .map(|particle| particle.raster_samples(viewport))
            .sum();
        let lists = self.reliefs.len().max(self.lines.len());
        if self.quads.len().max(lists) > limits.maximum_quads
            || self.raster_samples.saturating_add(sparks) > limits.maximum_raster_samples
            || self.textures().len() > MAXIMUM_SCENE_TEXTURES
        {
            return Err(Error::LimitExceeded);
        }
        self.quads[world..].sort_by_key(Quad::order);
        Ok(self)
    }

    /// Every texture that the scene names: those of its quads, its particles and
    /// its solid world.
    #[must_use]
    pub fn textures(&self) -> HashSet<TextureIdentity> {
        let mut textures = HashSet::new();
        let mut last = None;
        for quad in &self.quads {
            // Quads often share the texture of the one before.
            if quad.relief.is_some() || last != Some(quad.texture()) {
                textures.extend(self.textures_of(quad));
                last = Some(quad.texture());
            }
        }
        let runs = self.particle_runs().iter();
        textures.extend(runs.filter_map(|run| run.texture.map(|texture| texture.identity())));
        textures.extend(
            self.solid()
                .into_iter()
                .flat_map(crate::SolidScene::textures),
        );
        textures
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Bloom, Digest256, EdgeLine, LightField, LinePlace, Particle, ParticleRun, ParticleShape,
        ParticleTexture, QuadCover, QuadLight, QuadRelief, ResourceId, Reveal, Sampling,
        SceneTables, SemanticId, Sprite, Viewport,
    };

    fn quad(semantic_id: u32, texture: u64, layer: Layer) -> Quad {
        Quad::from(Sprite {
            semantic_id: SemanticId(semantic_id),
            resource_id: ResourceId(texture),
            resource_revision: 1,
            resource_digest: Digest256([1; 32]),
            frame: None,
            x: 0.0,
            y: 0.0,
            width: 8.0,
            height: 8.0,
            depth: 0,
            painter_order: 0,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer,
        })
    }

    /// A world quad, one of the interface with the same art and a relief map, light, a
    /// particle with a picture, and bloom: 192 samples for the quads and up to 9 for
    /// the particle.
    fn full() -> SceneBundle {
        let tables = SceneTables {
            reliefs: vec![QuadRelief {
                resource_id: ResourceId(9),
                resource_revision: 1,
                resource_digest: Digest256([1; 32]),
                origin: [0, 0],
                ways: [[[0.0, 0.0, 1.0, 1.0]; 3]; 4],
            }],
            light: Some(
                LightField::new(1, 1, 1, 2, vec![[256; 4]; 8])
                    .unwrap()
                    .into(),
            ),
            ..SceneTables::default()
        };
        let quads = [
            quad(1, 1, Layer::World),
            Quad {
                relief: Some(0),
                ..quad(5, 1, Layer::Interface)
            },
        ];
        let viewport = Viewport {
            width: 8,
            height: 8,
            scale_milli: 1_000,
        };
        let limits = SceneLimits::default();
        let spark = Particle {
            center: [32, 32],
            half: [8, 8],
            turn: Particle::UPRIGHT,
            color: [255; 4],
            shine: 0,
            shape: ParticleShape::Spot,
        };
        let run = ParticleRun {
            quads: 1,
            count: 1,
            texture: Some(ParticleTexture {
                resource_id: ResourceId(8),
                resource_revision: 1,
                resource_digest: Digest256([1; 32]),
            }),
        };
        SceneBundle::from_tables(1, 0, viewport, [0.0; 4], tables, quads, limits)
            .and_then(|scene| scene.with_particles(vec![spark], vec![run], limits))
            .and_then(|scene| {
                scene.with_bloom(Some(Bloom {
                    threshold: 0.5,
                    strength: 1.0,
                    radius: 2.0,
                }))
            })
            .unwrap()
    }

    #[test]
    fn an_overlay_keeps_everything_else() {
        let limits = SceneLimits::default();
        let before = full();
        let under = Quad {
            depth: -1,
            ..quad(7, 2, Layer::Interface)
        };
        let after = before
            .clone()
            .with_overlay([quad(8, 2, Layer::Interface), under], limits)
            .unwrap();
        let ids: Vec<_> = after
            .quads()
            .iter()
            .map(|quad| quad.semantic_id.0)
            .collect();
        assert_eq!(ids, [1, 7, 5, 8]);
        assert_eq!(after.raster_samples(), before.raster_samples() + 128);
        let bare = SceneBundle {
            quads: before.quads.clone(),
            raster_samples: before.raster_samples,
            ..after
        };
        assert_eq!(bare, before);
        assert_eq!(before.clone().with_overlay([], limits), Ok(before));
    }

    #[test]
    fn an_overlay_keeps_the_lines_of_the_world() {
        let line = EdgeLine {
            color: [1.0; 4],
            inner: [0.0, 0.0, 0.0, 1.0],
            step_uv: [0.125; 2],
            light: 0.5,
        };
        let copy = |line| Quad {
            reveal: Reveal::Copy,
            pickable: false,
            line: LinePlace::new(line),
            ..quad(2, 1, Layer::World)
        };
        let limits = SceneLimits::default();
        let scene = |quads: &[Quad]| {
            let tables = SceneTables {
                lines: vec![EdgeLine { light: 0.0, ..line }, line],
                ..SceneTables::default()
            };
            let viewport = full().viewport();
            let quads = quads.iter().copied();
            SceneBundle::from_tables(1, 0, viewport, [0.0; 4], tables, quads, limits).unwrap()
        };
        let sign = quad(7, 2, Layer::Interface);
        let over = scene(&[copy(1)]).with_overlay([sign], limits).unwrap();
        assert_eq!(over, scene(&[copy(1), sign]));
        assert_eq!(over.line_of(&over.quads()[0]), Some(&line));
        // The lists count as they do for a scene made at once, used or not.
        let few = |maximum_quads| {
            let limits = SceneLimits {
                maximum_quads,
                ..limits
            };
            scene(&[]).with_overlay([sign], limits).map(|_| ())
        };
        assert_eq!([few(2), few(1)], [Ok(()), Err(Error::LimitExceeded)]);
        // The interface has no copies, so it has no lines, wherever they point.
        for place in [1, 2] {
            for reveal in [Reveal::None, Reveal::Copy] {
                let lined = Quad {
                    reveal,
                    pickable: false,
                    line: LinePlace::new(place),
                    ..sign
                };
                let refused = scene(&[copy(1)]).with_overlay([lined], limits);
                assert_eq!(refused, Err(Error::InvalidValue), "{place} {reveal:?}");
            }
        }
    }

    #[test]
    fn an_overlay_is_checked() {
        let on = |quad, limits| full().with_overlay([quad], limits).map(|_| ());
        let limits = SceneLimits::default();
        let good = quad(7, 2, Layer::Interface);
        let lit = |level| Quad {
            light: Some(QuadLight {
                level,
                tiles: [0, 0, 1, 1],
                at: [[0.5, 0.5, 0.0]; 4],
                cover: QuadCover::NONE,
            }),
            ..good
        };
        assert_eq!(on(lit(0), limits), Ok(()));
        let wrong = [
            lit(1),
            quad(7, 2, Layer::World),
            quad(7, 0, Layer::Interface),
            Quad {
                relief: Some(1),
                ..good
            },
        ];
        for quad in wrong {
            assert_eq!(on(quad, limits), Err(Error::InvalidValue));
        }
        let twice = quad(5, 2, Layer::Interface);
        assert_eq!(on(twice, limits), Err(Error::DuplicateSemanticId));
        let most = |maximum_quads, maximum_raster_samples| SceneLimits {
            maximum_quads,
            maximum_raster_samples,
            ..limits
        };
        let sparks = full().particles()[0].raster_samples(full().viewport);
        let samples = 4 * 64 + sparks;
        assert!(sparks > 0);
        assert_eq!(on(good, most(3, samples)), Ok(()));
        assert_eq!(on(good, most(2, samples)), Err(Error::LimitExceeded));
        assert_eq!(on(good, most(3, samples - 1)), Err(Error::LimitExceeded));
        let bare = |limits| full().with_overlay([], limits).map(|_| ());
        assert_eq!(bare(most(2, samples)), Ok(()));
        assert_eq!(bare(most(1, samples)), Err(Error::LimitExceeded));
        let mut small = limits;
        small.maximum_dimension = 7;
        assert_eq!(on(good, small), Err(Error::InvalidValue));
        small = limits;
        small.maximum_pixels = 63;
        assert_eq!(on(good, small), Err(Error::InvalidValue));
        // The scene has three textures: art, its relief map and that of the particle.
        let many = |count: u32| {
            let quads = (0..count).map(|at| quad(10 + at, 10 + u64::from(at), Layer::Interface));
            full().with_overlay(quads, limits).map(|_| ())
        };
        assert_eq!(many(4_093), Ok(()));
        assert_eq!(many(4_094), Err(Error::LimitExceeded));
    }
}
