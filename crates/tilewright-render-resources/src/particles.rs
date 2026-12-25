// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Particles, in whole numbers from start to end. `particles.wgsl` does the
//! same steps, so both give the same pixels, however many lie on each other.

use crate::{Error, Texels, frame_in_image};
use tilewright_scene::{PARTICLE_STEPS, Particle, ParticleShape, TextureRect};

/// The edge of a particle on either axis; its middle is 0.
const EDGE: i32 = 1_024;

/// What a particle adds at a pixel, and how much of what is behind it it
/// covers, 0 to 255 each. `texels` is the texture of its run, for
/// [`ParticleShape::Art`]; art without one, or outside it, shows nothing.
///
/// The colour is already multiplied with the opacity, so a pixel becomes
/// `added + behind * (255 - covered) / 255`, rounded, and at most 255. That
/// leaves a blending unit one multiplication, so one that rounds to the
/// nearest gives exactly this.
#[must_use]
pub fn particle_rgba8<T: Texels>(
    particle: &Particle,
    [x, y]: [u32; 2],
    texels: Option<&T>,
) -> [u8; 4] {
    let way = |pixel: u32, center: i32| {
        i64::from(pixel) * i64::from(PARTICLE_STEPS) + i64::from(PARTICLE_STEPS / 2)
            - i64::from(center)
    };
    let [dx, dy] = [way(x, particle.center[0]), way(y, particle.center[1])];
    let [cos, sin] = particle.turn.map(i64::from);
    // Along each axis in parts of the edge. 16 is the turn's length over it.
    let along = |way: i64, half: u16| (way / (16 * i64::from(half))).clamp(-2_048, 2_048);
    let u = along(dx * cos + dy * sin, particle.half[0]);
    let v = along(dy * cos - dx * sin, particle.half[1]);
    let (Ok(u), Ok(v)) = (i32::try_from(u), i32::try_from(v)) else {
        return [0; 4];
    };
    if u.abs() >= EDGE || v.abs() >= EDGE {
        return [0; 4];
    }
    let mut color = particle.color.map(i32::from);
    if let ParticleShape::Art(frame) = particle.shape {
        let texel = texels.map_or([0; 4], |texels| art(texels, frame, [u, v]));
        color = std::array::from_fn(|channel| part(color[channel], i32::from(texel[channel])));
    } else {
        color[3] = part(strength(particle.shape, u, v), color[3]);
    }
    let [red, green, blue, alpha] = color;
    [
        part(red, alpha),
        part(green, alpha),
        part(blue, alpha),
        part(alpha, 255 - i32::from(particle.shine)),
    ]
    .map(|value| u8::try_from(value).unwrap_or(u8::MAX))
}

/// One part of 255 of another, rounded.
const fn part(value: i32, of: i32) -> i32 {
    (value * of + 127) / 255
}

/// How strong a built-in shape is at a point inside its edge, 0 to 255.
const fn strength(shape: ParticleShape, u: i32, v: i32) -> i32 {
    // 256 in the middle, 0 on the circle and outside it.
    let left = EDGE * EDGE - u * u - v * v;
    let near = if left > 0 { left / 4_096 } else { 0 };
    match shape {
        ParticleShape::Spot => near * near / 257,
        ParticleShape::Ring => {
            let ring = near * (256 - near) / 64;
            let thin = ring * ring / 256;
            thin * thin / 257
        }
        ParticleShape::Streak => {
            let (across, far) = (256 - v * v / 4_096, u * u / 4_096);
            across * across / 256 * (256 - far * far / 256) / 257
        }
        ParticleShape::Flake => {
            // Thin away from the axes.
            let off = u.abs() * v.abs() / 341;
            let point = if off < 256 { 256 - off } else { 0 };
            near * near / 256 * point / 257
        }
        ParticleShape::Art(_) => 255,
    }
}

fn art(texels: &impl Texels, frame: TextureRect, at: [i32; 2]) -> [u8; 4] {
    let [x, y] = at.map(|at| u64::from((at + EDGE).unsigned_abs()));
    let column = u64::from(frame.x) + x * u64::from(frame.width) / 2_048;
    let row = u64::from(frame.y) + y * u64::from(frame.height) / 2_048;
    if column >= u64::from(texels.width()) || row >= u64::from(texels.height()) {
        return [0; 4];
    }
    usize::try_from((row * u64::from(texels.width()) + column) * 4)
        .ok()
        .and_then(|start| texels.pixels().get(start..start + 4))
        .and_then(|texel| texel.try_into().ok())
        .unwrap_or([0; 4])
}

/// Draws a particle over row-major RGBA8 pixels `width` across.
pub fn draw_particle_rgba8<T: Texels>(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    particle: &Particle,
    texels: Option<&T>,
) {
    let [from, to] = particle.pixel_bounds(width, height);
    for y in from[1]..to[1] {
        for x in from[0]..to[0] {
            let drawn = particle_rgba8(particle, [x, y], texels);
            if drawn == [0; 4] {
                continue;
            }
            let start = (y as usize * width as usize + x as usize) * 4;
            let Some(behind) = pixels.get_mut(start..start + 4) else {
                return;
            };
            let left = 255 - u32::from(drawn[3]);
            for (behind, added) in behind.iter_mut().zip(drawn) {
                let sum = u32::from(added) + (u32::from(*behind) * left + 127) / 255;
                *behind = u8::try_from(sum).unwrap_or(u8::MAX);
            }
        }
    }
}

/// Checks the art of a run's particles against the size of its texture.
///
/// # Errors
/// Returns [`Error::FrameOutOfBounds`] for texels outside it.
pub fn check_particle_frames(particles: &[Particle], width: u32, height: u32) -> Result<(), Error> {
    for particle in particles {
        if let ParticleShape::Art(frame) = particle.shape {
            frame_in_image(Some(frame), width, height)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{draw_particle_rgba8, particle_rgba8};
    use crate::{Rgba8Image, Texels};
    use tilewright_scene::{Particle, ParticleShape, TextureRect};

    const NONE: Option<&Rgba8Image> = None;
    /// 32 pixels across, its middle on the corner of four pixels.
    const SPOT: Particle = Particle {
        center: [160, 160],
        half: [128, 128],
        turn: Particle::UPRIGHT,
        color: [200, 100, 50, 255],
        shine: 0,
        shape: ParticleShape::Spot,
    };

    fn alpha(particle: &Particle, x: u32, y: u32) -> u8 {
        particle_rgba8(particle, [x, y], NONE)[3]
    }

    fn shaped(shape: ParticleShape) -> Particle {
        Particle { shape, ..SPOT }
    }

    #[test]
    fn shapes_are_where_they_should_be() {
        let spot = shaped(ParticleShape::Spot);
        assert!(alpha(&spot, 20, 20) > 250);
        assert!(alpha(&spot, 28, 20) < 160 && alpha(&spot, 28, 20) > 100);
        assert_eq!([alpha(&spot, 36, 20), alpha(&spot, 33, 33)], [0, 0]);

        let ring = shaped(ParticleShape::Ring);
        assert_eq!(alpha(&ring, 20, 20), 0);
        // Seven tenths of 16 pixels.
        assert!(alpha(&ring, 31, 20) > 230);
        assert!(alpha(&ring, 35, 20) < 30);

        let streak = Particle {
            half: [128, 16],
            ..shaped(ParticleShape::Streak)
        };
        assert!(alpha(&streak, 20, 20) > 200);
        assert!(alpha(&streak, 28, 20) > 200);
        assert_eq!([alpha(&streak, 20, 23), alpha(&streak, 37, 20)], [0, 0]);

        let flake = shaped(ParticleShape::Flake);
        assert!(alpha(&flake, 20, 20) > 240);
        assert!(alpha(&flake, 28, 20) > 100);
        assert_eq!(alpha(&flake, 27, 27), 0);
    }

    #[test]
    fn a_turn_moves_the_shape_with_it() {
        let streak = Particle {
            half: [128, 16],
            ..shaped(ParticleShape::Streak)
        };
        let up = Particle {
            turn: [0, 16_384],
            ..streak
        };
        for (along, across) in [(20, 20), (30, 19), (9, 21), (35, 20)] {
            // A quarter turn swaps the axes; one of them runs backwards.
            assert_eq!(
                alpha(&up, 39 - across, along),
                alpha(&streak, along, across)
            );
        }
        let slanted = Particle {
            turn: Particle::turn_toward([1.0, 1.0]),
            ..streak
        };
        assert!(alpha(&slanted, 28, 28) > 150);
        assert_eq!(alpha(&slanted, 28, 12), 0);
    }

    #[test]
    fn shine_adds_and_smoke_covers() {
        let on = |shine, behind: [u8; 4]| {
            let mut pixels = behind.repeat(40 * 40);
            let particle = Particle {
                center: [164, 164],
                shine,
                ..SPOT
            };
            draw_particle_rgba8(&mut pixels, 40, 40, &particle, NONE);
            let start = (20 * 40 + 20) * 4;
            [0, 1, 2, 3].map(|channel| pixels[start + channel])
        };
        let near = |actual: [u8; 4], expected: [u8; 4]| {
            let off = (0..4).map(|channel| actual[channel].abs_diff(expected[channel]));
            assert!(off.max() <= Some(2), "{actual:?} is not {expected:?}");
        };
        near(on(255, [100, 100, 100, 255]), [255, 200, 150, 255]);
        near(on(0, [100, 100, 100, 255]), [200, 100, 50, 255]);
        near(on(128, [100, 100, 100, 255]), [250, 150, 100, 255]);
        near(on(0, [0, 0, 0, 0]), [200, 100, 50, 255]);
        near(on(255, [0, 0, 0, 0]), [200, 100, 50, 0]);
    }

    struct Two([u8; 8]);

    impl Texels for Two {
        fn width(&self) -> u32 {
            2
        }

        fn height(&self) -> u32 {
            1
        }

        fn pixels(&self) -> &[u8] {
            &self.0
        }
    }

    #[test]
    fn art_shows_its_texels_edge_to_edge() {
        let texels = Two([255, 255, 255, 255, 0, 255, 0, 128]);
        let whole = Particle {
            half: [64, 32],
            shape: ParticleShape::Art(TextureRect::whole(2, 1)),
            ..SPOT
        };
        let at = |particle: &Particle, x, y| particle_rgba8(particle, [x, y], Some(&texels));
        // 16 by 8 pixels around (20, 20).
        assert_eq!(at(&whole, 12, 16), [200, 100, 50, 255]);
        assert_eq!(at(&whole, 19, 23), [200, 100, 50, 255]);
        assert_eq!(at(&whole, 20, 20), [0, 50, 0, 128]);
        assert_eq!(at(&whole, 27, 20), [0, 50, 0, 128]);
        for outside in [[11, 20], [28, 20], [20, 15], [20, 24]] {
            assert_eq!(at(&whole, outside[0], outside[1]), [0; 4]);
        }
        let second = Particle {
            shape: ParticleShape::Art(TextureRect {
                x: 1,
                ..TextureRect::whole(1, 1)
            }),
            ..whole
        };
        assert_eq!(at(&second, 12, 16), [0, 50, 0, 128]);
        assert_eq!(particle_rgba8(&whole, [20, 20], NONE), [0; 4]);
    }

    /// The bounds hold every pixel that shows, for any turn and size.
    #[test]
    fn nothing_shows_outside_the_bounds() {
        for step in 0..400_u32 {
            let angle = f64::from(step) * 0.37;
            let half = |by: u32| u16::try_from(1 + step * by % 150).unwrap();
            let particle = Particle {
                center: [200 + i32::try_from(step % 13).unwrap(), 197],
                half: [half(7), half(11)],
                turn: Particle::turn_toward([angle.cos(), angle.sin()]),
                shape: ParticleShape::Art(TextureRect::whole(1, 1)),
                ..SPOT
            };
            let texel = Two([255; 8]);
            let [from, to] = particle.pixel_bounds(50, 50);
            for y in 0..50 {
                for x in 0..50 {
                    let inside = (from[0]..to[0]).contains(&x) && (from[1]..to[1]).contains(&y);
                    let shows = particle_rgba8(&particle, [x, y], Some(&texel)) != [0; 4];
                    assert!(inside || !shows, "{particle:?} at {x}, {y}");
                }
            }
        }
    }
}
