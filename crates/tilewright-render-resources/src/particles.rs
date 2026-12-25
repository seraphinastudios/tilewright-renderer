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
    let particle = particle.drawn();
    let way = |pixel: u32, center: i32| {
        i64::from(pixel) * i64::from(PARTICLE_STEPS) + i64::from(PARTICLE_STEPS / 2)
            - i64::from(center)
    };
    let [dx, dy] = [way(x, particle.center[0]), way(y, particle.center[1])];
    let [cos, sin] = particle.turn.map(i64::from);
    let [across, down] = [dx * cos + dy * sin, dy * cos - dx * sin];
    if let ParticleShape::Art(frame) = particle.shape {
        let texel = texels.and_then(|texels| art(texels, frame, [across, down], particle.half));
        let texel = texel.unwrap_or([0; 4]).map(i32::from);
        let color = particle.color.map(i32::from);
        return covering(
            std::array::from_fn(|channel| part(color[channel], texel[channel])),
            particle.shine,
        );
    }
    // Along each axis in parts of the edge. 16 is the turn's length over it.
    let along = |way: i64, half: u16| (way / (16 * i64::from(half))).clamp(-2_048, 2_048);
    let u = along(across, particle.half[0]);
    let v = along(down, particle.half[1]);
    let (Ok(u), Ok(v)) = (i32::try_from(u), i32::try_from(v)) else {
        return [0; 4];
    };
    if u.abs() >= EDGE || v.abs() >= EDGE {
        return [0; 4];
    }
    let mut color = particle.color.map(i32::from);
    color[3] = part(strength(particle.shape, u, v), color[3]);
    covering(color, particle.shine)
}

/// A colour multiplied with its opacity, and how much of what is behind it
/// goes.
fn covering([red, green, blue, alpha]: [i32; 4], shine: u8) -> [u8; 4] {
    [
        part(red, alpha),
        part(green, alpha),
        part(blue, alpha),
        part(alpha, 255 - i32::from(shine)),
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

/// The texel of a frame at a way from the middle, in steps times the length of
/// a turn. As for a quad, the first edge on each axis belongs to it and the
/// last does not.
fn art(texels: &impl Texels, frame: TextureRect, way: [i64; 2], half: [u16; 2]) -> Option<[u8; 4]> {
    // In eighths of a step from the first edge, rounded down: exact when it is
    // not turned, and small enough for 32 bits in the shader.
    let texel = |way: i64, half: u16, texels: u32| {
        let half = i64::from(half);
        let from = (way >> 11) + 8 * half;
        (0..16 * half)
            .contains(&from)
            .then(|| u64::try_from(from * i64::from(texels) / (16 * half)).ok())?
    };
    let column = u64::from(frame.x) + texel(way[0], half[0], frame.width)?;
    let row = u64::from(frame.y) + texel(way[1], half[1], frame.height)?;
    if column >= u64::from(texels.width()) || row >= u64::from(texels.height()) {
        return None;
    }
    let start = usize::try_from((row * u64::from(texels.width()) + column) * 4).ok()?;
    texels.pixels().get(start..start + 4)?.try_into().ok()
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

    /// A small shape adds much the same wherever in a pixel it lies, so it
    /// does not blink as it moves, and as much as its size says.
    #[test]
    fn small_shapes_do_not_blink() {
        use ParticleShape::{Flake, Ring, Spot, Streak};
        // The least and the most of its mean, and its share of its area.
        for (shape, least, most, share) in [
            (Spot, 0.8, 1.2, 0.26),
            (Ring, 0.7, 1.35, 0.31),
            (Streak, 0.7, 1.3, 0.43),
            (Flake, 0.5, 2.0, 0.10),
        ] {
            let (mut low, mut high, mut off) = (1.0_f64, 1.0_f64, 0.0_f64);
            for half in [
                [2, 2],
                [4, 4],
                [3, 9],
                [40, 2],
                [9, 9],
                [12, 1],
                [12, 9],
                [17, 17],
                [18, 18],
                [24, 24],
            ] {
                for turn in 0..8 {
                    let angle = f64::from(turn) * 0.196;
                    let adds: Vec<f64> = (0..64)
                        .map(|place| {
                            let particle = Particle {
                                center: [80 + place % 8, 80 + place / 8],
                                half,
                                turn: Particle::turn_toward([angle.cos(), angle.sin()]),
                                color: [255; 4],
                                shape,
                                ..SPOT
                            };
                            let [from, to] = particle.pixel_bounds(24, 24);
                            (from[1]..to[1])
                                .flat_map(|y| (from[0]..to[0]).map(move |x| (x, y)))
                                .map(|(x, y)| f64::from(alpha(&particle, x, y)))
                                .sum()
                        })
                        .collect();
                    let mean = adds.iter().sum::<f64>() / 64.0;
                    for sum in adds {
                        low = low.min(sum / mean);
                        high = high.max(sum / mean);
                    }
                    // Below that, whole numbers are too coarse to tell.
                    if half[0] * half[1] > 15 {
                        let area = f64::from(half[0]) * f64::from(half[1]) / 16.0;
                        off = off.max((mean / 255.0 / area / share - 1.0).abs());
                    }
                }
            }
            let found = format!("{shape:?}: {low} to {high}, {off} off its share");
            assert!(low > least && high < most && off < 0.2, "{found}");
        }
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
