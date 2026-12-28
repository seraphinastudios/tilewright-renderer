// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The water of [`QuadWater`], with sums that GPU backends repeat exactly.

use tilewright_scene::{QuadWater, WATER_REPEAT};

/// From 0 down to -1, up to 1 and back to 0 as `at` runs from one whole
/// number to the next: two parabolas, close to a sine.
fn wave(at: f32) -> f32 {
    let way = (at - at.floor()) * 2.0 - 1.0;
    4.0 * way * (1.0 - way.abs())
}

/// How high the water stands, from -1 to 1, and how much it glints, up to 1.
/// Every wave fits a whole number of times into the pattern and into the time,
/// so both repeat without a seam. Three waves of about one length alone make a
/// lattice, which shows from far away. So a slow wave of its own shifts each, and
/// another makes it strong in some places and weak in others.
#[must_use]
pub fn water_surface(at: [f32; 2], time: f32) -> [f32; 2] {
    let [x, y] = at.map(|value| value / WATER_REPEAT);
    // Bent first, so that crests are not straight.
    let bend = [
        wave(3.0 * x + 5.0 * y + 3.0 * time) * 0.03,
        wave(-6.0 * x + 4.0 * y - 4.0 * time) * 0.03,
    ];
    let slow = [
        wave(x + 2.0 * y + time),
        wave(2.0 * x - y - time),
        wave(-x + y + time),
    ];
    let [x, y] = [x + bend[0], y + bend[1]];
    let waves = [
        wave(7.0 * x + 11.0 * y + 11.0 * time + slow[0] * 0.6),
        wave(-13.0 * x + 6.0 * y + 9.0 * time + slow[1] * 0.6),
        wave(5.0 * x - 15.0 * y + 13.0 * time + slow[2] * 0.6),
    ];
    let height = (waves[0] * (1.0 + slow[1] * 0.8)
        + waves[1] * (1.0 + slow[2] * 0.8)
        + waves[2] * (1.0 + slow[0] * 0.8))
        / 3.0;
    // Thin lines where two waves cancel out, where the third is high.
    let line = (1.0 - (waves[0] + waves[2]).abs() * 3.0).max(0.0);
    [height.clamp(-1.0, 1.0), line * line * waves[1].max(0.0)]
}

/// A texel as its water shows it at a point of the pattern, in the same steps
/// of 1/255.
#[must_use]
pub fn water_texel(texel: [f32; 4], water: &QuadWater, at: [f32; 2]) -> [f32; 4] {
    let [height, glint] = water_surface(at, water.time);
    let ripple = 1.0 + height * water.ripple * 0.5;
    let glint = glint * water.glint * 255.0;
    let [red, green, blue, alpha] = texel;
    let [red, green, blue] = [red, green, blue].map(|channel| channel * ripple + glint);
    [red, green, blue, alpha]
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::float_cmp)]
mod tests {
    use super::*;

    #[test]
    fn the_pattern_repeats_in_space_and_time() {
        let (mut high, mut low, mut glints) = (0.0_f32, 0.0_f32, 0);
        for index in 0..4_096_u16 {
            let at = [f32::from(index % 64) * 0.25, f32::from(index / 64) * 0.25];
            let time = f32::from(index % 7) / 8.0;
            let [height, glint] = water_surface(at, time);
            let same = |at: [f32; 2], time: f32| {
                let other = water_surface(at, time);
                assert!((other[0] - height).abs() < 1e-3 && (other[1] - glint).abs() < 1e-2);
            };
            same([at[0] + WATER_REPEAT, at[1] - 3.0 * WATER_REPEAT], time);
            if time == 0.0 {
                same(at, 1.0);
            }
            assert!((0.0..=1.0).contains(&glint));
            (high, low) = (high.max(height), low.min(height));
            glints += u32::from(glint > 0.2);
        }
        assert!(high > 0.8 && low < -0.8 && high.max(-low) <= 1.0);
        // Glints are thin.
        assert!((40..400).contains(&glints), "{glints}");
    }

    /// Seen from far away, nothing of it stands beside its like, as in a weave.
    #[test]
    fn the_pattern_is_no_lattice() {
        const SIDE: usize = 64;
        let step = WATER_REPEAT / 64.0;
        let at = |index: usize| [index % SIDE, index / SIDE].map(|side| side as f32 * step);
        for time in [0.0, 0.3, 0.7] {
            let shown = (0..SIDE * SIDE).map(|index| {
                let [height, glint] = water_surface(at(index), time);
                height * 0.15 + glint * 0.4
            });
            let mut shown: Vec<f32> = shown.collect();
            let mean = shown.iter().sum::<f32>() / shown.len() as f32;
            for value in &mut shown {
                *value -= mean;
            }
            let alike = |[right, down]: [usize; 2]| -> f32 {
                let other = |index: usize| {
                    let [x, y] = [index % SIDE + right, index / SIDE + down];
                    shown[y % SIDE * SIDE + x % SIDE]
                };
                (0..shown.len())
                    .map(|index| shown[index] * other(index))
                    .sum()
            };
            let all = alike([0, 0]);
            for apart in (0..SIDE * SIDE).map(|index| [index % SIDE, index / SIDE]) {
                let away = apart.map(|side| side.min(SIDE - side) as f32 * step);
                if away[0].hypot(away[1]) > 2.5 {
                    let share = alike(apart) / all;
                    assert!(share < 0.25, "{time}: {share} at {away:?}");
                }
            }
        }
    }

    #[test]
    fn water_keeps_transparency_and_can_do_nothing() {
        let still = QuadWater {
            at: [[0.0; 2]; 4],
            time: 0.25,
            ripple: 0.0,
            glint: 0.0,
        };
        let texel = [10.0, 200.0, 30.0, 128.0];
        assert_eq!(water_texel(texel, &still, [3.3, 4.4]), texel);
        let moving = QuadWater {
            ripple: 1.0,
            glint: 1.0,
            ..still
        };
        let shown = water_texel(texel, &moving, [3.3, 4.4]);
        assert!(shown[0] != texel[0] && shown[3] == texel[3]);
    }
}
