// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Colour grading in whole numbers, so every renderer gets the same result
//! from the same picture. Tint, contrast and saturation together are one
//! linear step.

use crate::GRAYSCALE_WEIGHTS;
use tilewright_scene::Grade;

/// What renderers compute a [`Grade`] from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GradeMatrix {
    /// For red, green and blue, how much of each 8-bit channel of the picture
    /// it takes and what is added, in 4,096ths.
    pub rows: [[i32; 4]; 3],
}

impl GradeMatrix {
    /// The matrix of a valid grade. Without a tint, greys stay grey.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn new(grade: &Grade) -> Self {
        let whole = |value: f64| (value * 4_096.0).round() as i32;
        let [contrast, saturation] = [grade.contrast, grade.saturation].map(f64::from);
        let rows = std::array::from_fn(|channel| {
            let tint = f64::from(grade.tint[channel]);
            let mut row = GRAYSCALE_WEIGHTS
                .map(|weight| whole(tint * contrast * (1.0 - saturation) * f64::from(weight)));
            row[channel] = 0;
            row[channel] = whole(tint * contrast) - row.iter().sum::<i32>();
            let [red, green, blue] = row;
            [red, green, blue, whole(tint * (1.0 - contrast) * 127.5)]
        });
        Self { rows }
    }

    fn apply(&self, color: [u8; 3]) -> [u8; 3] {
        let [red, green, blue] = color.map(i32::from);
        self.rows.map(|row| {
            let sum = row[0] * red + row[1] * green + row[2] * blue + row[3];
            u8::try_from(((sum + 2_048) >> 12).clamp(0, 255)).unwrap_or(u8::MAX)
        })
    }
}

/// Grades RGBA8 pixels, leaving their alpha.
pub fn grade_rgba8(pixels: &mut [u8], grade: &Grade) {
    let matrix = GradeMatrix::new(grade);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let [red, green, blue, alpha] = *pixel;
        let [red, green, blue] = matrix.apply([red, green, blue]);
        *pixel = [red, green, blue, alpha];
    }
}

#[cfg(test)]
mod tests {
    use super::{GradeMatrix, grade_rgba8};
    use tilewright_scene::Grade;

    fn graded(grade: Grade, color: [u8; 3]) -> [u8; 3] {
        assert!(grade.valid());
        GradeMatrix::new(&grade).apply(color)
    }

    #[test]
    fn the_default_changes_nothing() {
        let mut pixels: Vec<u8> = (0..=255).flat_map(|level| [level, 255, 7, 91]).collect();
        let before = pixels.clone();
        grade_rgba8(&mut pixels, &Grade::default());
        assert_eq!(pixels, before);
    }

    #[test]
    fn each_value_does_its_own_part() {
        let grade = Grade::default();
        let color = [200, 100, 50];
        // 0.299 × 200 + 0.587 × 100 + 0.114 × 50 = 124.2.
        let grey = Grade {
            saturation: 0.0,
            ..grade
        };
        assert_eq!(graded(grey, color), [124; 3]);
        let vivid = Grade {
            saturation: 2.0,
            ..grade
        };
        assert_eq!(graded(vivid, color), [255, 76, 0]);
        let flat = Grade {
            contrast: 0.5,
            ..grade
        };
        assert_eq!(graded(flat, color), [164, 114, 89]);
        let harsh = Grade {
            contrast: 2.0,
            ..grade
        };
        assert_eq!(graded(harsh, color), [255, 73, 0]);
        let warm = Grade {
            tint: [1.0, 0.5, 0.0],
            ..flat
        };
        assert_eq!(graded(warm, color), [164, 57, 0]);
    }

    #[test]
    fn greys_stay_grey_and_extremes_fit() {
        for step in 0..=40_u8 {
            let value = f32::from(step) / 20.0;
            for contrast in [0.0, 0.37, 1.0, 2.0] {
                let grade = Grade {
                    tint: [1.0; 3],
                    contrast,
                    saturation: value,
                };
                for level in [0, 1, 99, 128, 254, 255] {
                    let [red, green, blue] = graded(grade, [level; 3]);
                    assert!(red == green && green == blue);
                }
            }
        }
        let most = Grade {
            tint: [2.0; 3],
            contrast: 2.0,
            saturation: 2.0,
        };
        assert_eq!(graded(most, [255; 3]), [255; 3]);
        assert_eq!(graded(most, [255, 0, 255]), [255, 0, 255]);
        assert_eq!(graded(most, [0; 3]), [0; 3]);
    }
}
