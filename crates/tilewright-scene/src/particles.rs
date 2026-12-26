// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{
    Digest256, Error, MAXIMUM_SCENE_TEXTURES, ResourceId, SceneBundle, SceneLimits,
    TextureIdentity, TextureRect, Viewport,
};
use std::collections::HashSet;

/// Most particles one scene may hold.
pub const MAXIMUM_SCENE_PARTICLES: usize = 32_768;

/// Steps in a pixel that particles are placed and sized in.
pub const PARTICLE_STEPS: i32 = 8;

/// Largest half of a particle on either axis, in [`PARTICLE_STEPS`]: 1,024
/// pixels.
pub const MAXIMUM_PARTICLE_HALF: u16 = 8_192;

/// The length of [`Particle::turn`].
pub const PARTICLE_TURN_ONE: i16 = 16_384;

/// One small picture that light or smoke is made of. It has no identity, is
/// never pickable and leaves the marks of [`Reveal`](crate::Reveal) alone.
///
/// Everything is in whole numbers, so every renderer draws the same pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Particle {
    /// Its middle, in [`PARTICLE_STEPS`] of a logical pixel.
    pub center: [i32; 2],
    /// Half its size along and across its turn, in the same steps, from 1 to
    /// [`MAXIMUM_PARTICLE_HALF`].
    pub half: [u16; 2],
    /// Where its first axis points: a vector [`PARTICLE_TURN_ONE`] long. See
    /// [`Self::turn_toward`].
    pub turn: [i16; 2],
    /// Red, green, blue and opacity, not multiplied with each other.
    pub color: [u8; 4],
    /// 255 adds its light to what is behind it, 0 covers that, and between
    /// them it does some of both.
    pub shine: u8,
    pub shape: ParticleShape,
}

/// What a [`Particle`] looks like within its size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParticleShape {
    /// Round and soft: strongest in the middle, nothing at the edge.
    Spot,
    /// A soft ring, strongest seven tenths of the way out.
    Ring,
    /// A stroke along its first axis, even along its length and soft across.
    Streak,
    /// A star with four soft points on its axes.
    Flake,
    /// Texels of the run's texture, which multiply the colour. The first axis
    /// runs along their rows. Sampled as
    /// [`Sampling::Nearest`](crate::Sampling::Nearest) does.
    Art(TextureRect),
}

impl Particle {
    /// The turn of a particle that is not turned.
    pub const UPRIGHT: [i16; 2] = [PARTICLE_TURN_ONE, 0];

    /// The turn that points the first axis along a vector in pixels, or
    /// [`Self::UPRIGHT`] for one that points nowhere.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn turn_toward([x, y]: [f64; 2]) -> [i16; 2] {
        // Scaled first, so that no square is too large or small.
        let most = x.abs().max(y.abs());
        if !x.is_finite() || !y.is_finite() || most == 0.0 {
            return Self::UPRIGHT;
        }
        let (x, y) = (x / most, y / most);
        let length = (x * x + y * y).sqrt();
        [x, y].map(|axis| (axis / length * f64::from(PARTICLE_TURN_ONE)).round() as i16)
    }

    /// The particle as renderers draw it. A shape is looked at in the middle
    /// of each pixel only, so a very small one that moves would blink as it
    /// passes between them. One below the least size for its shape is drawn
    /// at that size instead, and as much fainter as it is larger, so it adds
    /// as much in all. Art stays as it is.
    #[must_use]
    pub fn drawn(&self) -> Self {
        // Halves at which it adds much the same wherever it lies.
        let least = match self.shape {
            ParticleShape::Spot => [8, 8],
            ParticleShape::Ring => [16, 16],
            ParticleShape::Streak => [10, 8],
            ParticleShape::Flake => [24, 24],
            ParticleShape::Art(_) => return *self,
        };
        let half = [0, 1].map(|axis| self.half[axis].max(least[axis]));
        let area = |[long, wide]: [u16; 2]| u64::from(long) * u64::from(wide);
        let (own, drawn) = (area(self.half), area(half).max(1));
        let [red, green, blue, opacity] = self.color;
        let opacity = (u64::from(opacity) * own + drawn / 2) / drawn;
        Self {
            half,
            // Never more than it was.
            color: [red, green, blue, u8::try_from(opacity).unwrap_or(u8::MAX)],
            ..*self
        }
    }

    /// The first pixel on each axis, and the first past the last, that it may
    /// draw in a view of this size.
    #[must_use]
    pub fn pixel_bounds(&self, width: u32, height: u32) -> [[u32; 2]; 2] {
        let [across, down] = self.turn.map(|axis| i64::from(axis).abs());
        let [long, wide] = self.drawn().half.map(i64::from);
        let one = i64::from(PARTICLE_TURN_ONE);
        let steps = i64::from(PARTICLE_STEPS);
        let span = |center: i32, reach: i64, size: u32| {
            // A step more, as the turn's length is not exact.
            let (center, reach) = (i64::from(center), reach / one + steps);
            let first = (center - reach).div_euclid(steps);
            let end = (center + reach).div_euclid(steps) + 1;
            [first, end].map(|at| u32::try_from(at.clamp(0, i64::from(size))).unwrap_or(0))
        };
        let [left, right] = span(self.center[0], across * long + down * wide, width);
        let [top, bottom] = span(self.center[1], down * long + across * wide, height);
        [[left, top], [right, bottom]]
    }

    fn valid(&self, textured: bool, maximum_dimension: u32) -> bool {
        // As far off as a quad's corner may be.
        let far = i64::from(maximum_dimension) * 2 * i64::from(PARTICLE_STEPS);
        let [x, y] = self.turn.map(i64::from);
        let one = i64::from(PARTICLE_TURN_ONE).pow(2);
        self.center
            .iter()
            .all(|value| i64::from(*value).abs() <= far)
            && self
                .half
                .iter()
                .all(|half| (1..=MAXIMUM_PARTICLE_HALF).contains(half))
            && (x * x + y * y - one).abs() <= one / 1_024
            && match self.shape {
                ParticleShape::Art(frame) => {
                    textured && frame.fits(maximum_dimension, maximum_dimension)
                }
                _ => true,
            }
    }

    pub(crate) fn raster_samples(&self, viewport: Viewport) -> u64 {
        let [from, to] = self.pixel_bounds(viewport.width, viewport.height);
        u64::from(to[0] - from[0]) * u64::from(to[1] - from[1])
    }
}

/// The texture that the [`ParticleShape::Art`] of a run shows.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ParticleTexture {
    pub resource_id: ResourceId,
    pub resource_revision: u64,
    pub resource_digest: Digest256,
}

/// Particles drawn one after another between two quads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParticleRun {
    /// How many of [`SceneBundle::quads`] are drawn before it: at most
    /// [`SceneBundle::world_quads`], as no particle lies over the interface.
    pub quads: usize,
    /// How many particles it has, at least 1. Each run takes those that
    /// follow the run before it.
    pub count: usize,
    pub texture: Option<ParticleTexture>,
}

/// A scene's particles, and where they lie between its quads.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Particles {
    all: Vec<Particle>,
    runs: Vec<ParticleRun>,
}

impl SceneBundle {
    /// The scene with these particles instead of any it had. Runs come in
    /// drawing order, and together take every particle.
    ///
    /// Particles count towards [`SceneLimits::maximum_raster_samples`] with
    /// the pixels of their bounds, and textures of runs towards
    /// [`MAXIMUM_SCENE_TEXTURES`].
    ///
    /// # Errors
    /// Returns [`Error::InvalidValue`] for a particle or run outside its
    /// range or a particle in a scene with a solid world, and
    /// [`Error::LimitExceeded`] for more than [`MAXIMUM_SCENE_PARTICLES`] or
    /// for more samples or textures than a scene may have.
    pub fn with_particles(
        self,
        particles: Vec<Particle>,
        runs: Vec<ParticleRun>,
        limits: SceneLimits,
    ) -> Result<Self, Error> {
        if particles.len() > MAXIMUM_SCENE_PARTICLES {
            return Err(Error::LimitExceeded);
        }
        if !particles.is_empty() && self.solid().is_some() {
            return Err(Error::InvalidValue);
        }
        let mut samples = self.raster_samples;
        let mut left = particles.as_slice();
        let mut last = 0;
        let world = self.world_quads();
        for run in &runs {
            if run.count == 0
                || run.count > left.len()
                || run.quads < last
                || run.quads > world
                || run.texture.is_some_and(|texture| !texture.valid())
            {
                return Err(Error::InvalidValue);
            }
            last = run.quads;
            let (own, rest) = left.split_at(run.count);
            left = rest;
            for particle in own {
                if !particle.valid(run.texture.is_some(), limits.maximum_dimension) {
                    return Err(Error::InvalidValue);
                }
                samples = samples.saturating_add(particle.raster_samples(self.viewport));
            }
        }
        if !left.is_empty() {
            return Err(Error::InvalidValue);
        }
        if samples > limits.maximum_raster_samples {
            return Err(Error::LimitExceeded);
        }
        if runs.iter().any(|run| run.texture.is_some()) {
            let textures: HashSet<_> = runs
                .iter()
                .filter_map(|run| run.texture.map(|texture| texture.identity()))
                .chain(self.quads.iter().flat_map(|quad| self.textures_of(quad)))
                .collect();
            if textures.len() > MAXIMUM_SCENE_TEXTURES {
                return Err(Error::LimitExceeded);
            }
        }
        Ok(Self {
            particles: Particles {
                all: particles,
                runs,
            },
            ..self
        })
    }

    /// Every particle, run after run.
    #[must_use]
    pub fn particles(&self) -> &[Particle] {
        &self.particles.all
    }

    #[must_use]
    pub fn particle_runs(&self) -> &[ParticleRun] {
        &self.particles.runs
    }
}

impl ParticleTexture {
    pub(crate) const fn identity(&self) -> TextureIdentity {
        (
            self.resource_id,
            self.resource_revision,
            self.resource_digest,
        )
    }

    fn valid(&self) -> bool {
        self.resource_id.0 != 0
            && self.resource_revision != 0
            && self.resource_digest.0.iter().any(|byte| *byte != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MAXIMUM_PARTICLE_HALF, MAXIMUM_SCENE_PARTICLES, Particle, ParticleRun, ParticleShape,
        ParticleTexture,
    };
    use crate::{
        Digest256, Error, Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId,
        Sprite, TextureRect, Viewport,
    };

    const SPOT: Particle = Particle {
        center: [80, 80],
        half: [16, 16],
        turn: Particle::UPRIGHT,
        color: [255; 4],
        shine: 255,
        shape: ParticleShape::Spot,
    };

    const TEXTURE: ParticleTexture = ParticleTexture {
        resource_id: ResourceId(9),
        resource_revision: 1,
        resource_digest: Digest256([9; 32]),
    };

    /// Two quads of the world and one of the interface.
    fn scene() -> SceneBundle {
        let sprite = |id: u32, layer| Sprite {
            semantic_id: SemanticId(id),
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: Digest256([1; 32]),
            frame: None,
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            depth: 0,
            painter_order: id,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer,
        };
        SceneBundle::new(
            1,
            0,
            Viewport {
                width: 64,
                height: 32,
                scale_milli: 1_000,
            },
            [0.0; 4],
            [
                sprite(1, Layer::World),
                sprite(2, Layer::Effect),
                sprite(3, Layer::Interface),
            ],
            SceneLimits::default(),
        )
        .unwrap()
    }

    fn run(quads: usize, count: usize) -> ParticleRun {
        ParticleRun {
            quads,
            count,
            texture: None,
        }
    }

    fn with(particles: Vec<Particle>, runs: Vec<ParticleRun>) -> Result<SceneBundle, Error> {
        scene().with_particles(particles, runs, SceneLimits::default())
    }

    #[test]
    fn runs_share_out_every_particle_in_order() {
        let made = with(
            vec![SPOT; 5],
            vec![run(0, 1), run(1, 2), run(1, 1), run(2, 1)],
        )
        .unwrap();
        assert_eq!((made.particles().len(), made.particle_runs().len()), (5, 4));
        // No particles again is the scene as it was.
        let without = made
            .with_particles(Vec::new(), Vec::new(), SceneLimits::default())
            .unwrap();
        assert_eq!(without, scene());

        for runs in [
            vec![],
            vec![run(0, 4)],
            vec![run(0, 6)],
            vec![run(0, 5), run(0, 0)],
            vec![run(1, 2), run(0, 3)],
            // Over the interface.
            vec![run(3, 5)],
        ] {
            assert_eq!(with(vec![SPOT; 5], runs), Err(Error::InvalidValue));
        }
    }

    #[test]
    fn particles_are_checked() {
        let frame = TextureRect::whole(4, 4);
        let one = |particle, texture| {
            with(
                vec![particle],
                vec![ParticleRun {
                    texture,
                    ..run(0, 1)
                }],
            )
            .is_ok()
        };
        let art = Particle {
            shape: ParticleShape::Art(frame),
            ..SPOT
        };
        assert!(one(SPOT, None) && one(SPOT, Some(TEXTURE)) && one(art, Some(TEXTURE)));
        assert!(!one(art, None));
        assert!(!one(
            SPOT,
            Some(ParticleTexture {
                resource_revision: 0,
                ..TEXTURE
            })
        ));
        let far = 8_192 * 2 * 8;
        assert!(one(
            Particle {
                center: [far, -far],
                half: [1, MAXIMUM_PARTICLE_HALF],
                ..SPOT
            },
            None
        ));
        for bad in [
            Particle {
                center: [far + 1, 0],
                ..SPOT
            },
            Particle {
                center: [0, i32::MIN],
                ..SPOT
            },
            Particle {
                half: [0, 8],
                ..SPOT
            },
            Particle {
                half: [8, MAXIMUM_PARTICLE_HALF + 1],
                ..SPOT
            },
            Particle {
                turn: [0, 0],
                ..SPOT
            },
            Particle {
                turn: [i16::MIN, i16::MIN],
                ..SPOT
            },
            Particle {
                shape: ParticleShape::Art(TextureRect { width: 0, ..frame }),
                ..SPOT
            },
        ] {
            assert!(!one(bad, Some(TEXTURE)), "{bad:?}");
        }
    }

    #[test]
    fn particles_are_bounded() {
        let many = |count| with(vec![SPOT; count], vec![run(0, count)]);
        assert!(many(MAXIMUM_SCENE_PARTICLES).is_ok());
        assert_eq!(many(MAXIMUM_SCENE_PARTICLES + 1), Err(Error::LimitExceeded));
        // The quads take 300 samples and a spot 6 by 6 at most.
        let limits = |maximum_raster_samples| SceneLimits {
            maximum_raster_samples,
            ..SceneLimits::default()
        };
        let tight = |most| scene().with_particles(vec![SPOT; 10], vec![run(0, 10)], limits(most));
        assert_eq!(tight(300), Err(Error::LimitExceeded));
        assert!(tight(300 + 10 * 49).is_ok());
        // Textures of quads and runs count together, each once.
        let quads = (0_u16..4_096).map(|index| Quad {
            part: index,
            resource_id: ResourceId(u64::from(index) + 1),
            ..scene().quads()[0]
        });
        let all = SceneLimits::default();
        let full = SceneBundle::from_quads(1, 0, scene().viewport(), [0.0; 4], quads, all).unwrap();
        let showing = |id, digest| {
            let texture = Some(ParticleTexture {
                resource_id: ResourceId(id),
                resource_digest: digest,
                ..TEXTURE
            });
            let run = ParticleRun {
                texture,
                ..run(0, 1)
            };
            full.clone().with_particles(vec![SPOT], vec![run], all)
        };
        let known = full.quads()[6];
        assert!(showing(known.resource_id.0, known.resource_digest).is_ok());
        let new = showing(1 << 40, known.resource_digest);
        assert_eq!(new, Err(Error::LimitExceeded));
        // One that is out of sight costs nothing.
        let away = Particle {
            center: [-800, 80],
            ..SPOT
        };
        assert!(
            scene()
                .with_particles(vec![away], vec![run(0, 1)], limits(300))
                .is_ok()
        );
    }

    #[test]
    fn small_shapes_are_drawn_larger_and_fainter() {
        let drawn = |shape, half, opacity| {
            let small = Particle {
                half,
                color: [1, 2, 3, opacity],
                shape,
                ..SPOT
            };
            let drawn = small.drawn();
            assert_eq!(drawn.drawn(), drawn);
            assert_eq!(drawn.pixel_bounds(64, 32), small.pixel_bounds(64, 32));
            (drawn.half, drawn.color[3])
        };
        use ParticleShape::{Art, Flake, Ring, Spot, Streak};
        assert_eq!(drawn(Spot, [4, 4], 200), ([8, 8], 50));
        assert_eq!(drawn(Spot, [1, 80], 200), ([8, 80], 25));
        assert_eq!(drawn(Ring, [8, 16], 255), ([16, 16], 128));
        assert_eq!(drawn(Streak, [5, 4], 200), ([10, 8], 50));
        assert_eq!(drawn(Flake, [12, 12], 200), ([24, 24], 50));
        assert_eq!(drawn(Flake, [24, 25], 200), ([24, 25], 200));
        let all = [MAXIMUM_PARTICLE_HALF; 2];
        assert_eq!(drawn(Spot, all, 255), (all, 255));
        let art = Art(TextureRect::whole(1, 1));
        assert_eq!(drawn(art, [1, 4], 200), ([1, 4], 200));
    }

    #[test]
    fn turns_are_unit_vectors() {
        assert_eq!(Particle::turn_toward([5.0, 0.0]), Particle::UPRIGHT);
        assert_eq!(Particle::turn_toward([0.0, -1e-300]), [0, -16_384]);
        assert_eq!(Particle::turn_toward([1e300, 1e300]), [11_585, 11_585]);
        for nowhere in [[0.0, 0.0], [f64::NAN, 1.0], [f64::INFINITY, 1.0]] {
            assert_eq!(Particle::turn_toward(nowhere), Particle::UPRIGHT);
        }
        for step in 0..1_000 {
            let angle = f64::from(step) * 0.02;
            let particle = Particle {
                turn: Particle::turn_toward([angle.cos(), angle.sin()]),
                ..SPOT
            };
            assert!(particle.valid(false, 8_192));
        }
    }

    #[test]
    fn bounds_hold_a_turned_particle() {
        let long = Particle {
            center: [256, 128],
            half: [128, 8],
            ..SPOT
        };
        assert_eq!(long.pixel_bounds(64, 32), [[15, 14], [50, 19]]);
        let up = Particle {
            turn: [0, -16_384],
            ..long
        };
        assert_eq!(up.pixel_bounds(64, 32), [[30, 0], [35, 32]]);
        let slanted = Particle {
            turn: Particle::turn_toward([1.0, 1.0]),
            ..long
        };
        let [[left, _], [right, _]] = slanted.pixel_bounds(64, 32);
        assert!((18..=20).contains(&left) && (44..=46).contains(&right));
    }
}
