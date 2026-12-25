// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Quads drawn with several samples a pixel, which smooths their edges.

use crate::{
    SHADE_STEPS, SUBPIXEL_STEPS, Surface, blend_ways, covers, edge, packed_shade, relief, snap,
    snapped,
};
use tilewright_scene::{Quad, QuadRelief};

/// Where the four samples of a pixel lie, from its upper left corner in
/// [`SUBPIXEL_STEPS`]: the standard places of Vulkan, Direct3D and WebGPU.
/// WebGL2 does not promise them, but the drivers measured use the same.
pub const SMOOTH_SAMPLES: [[i64; 2]; 4] = [[96, 32], [224, 96], [32, 160], [160, 224]];

/// Most samples a pixel can have in [`for_each_smooth_pixel`].
pub const MAXIMUM_SAMPLES: usize = 256;

/// Which samples of a pixel a quad covers, by their place in the list.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CoveredSamples([u64; MAXIMUM_SAMPLES / 64]);

impl CoveredSamples {
    #[must_use]
    pub const fn holds(&self, sample: usize) -> bool {
        self.0[sample / 64] >> (sample % 64) & 1 == 1
    }
}

/// Whether a quad drawn with several samples a pixel holds its texture
/// coordinates within its art. At an edge a pixel's centre can lie outside the
/// quad, where they run past the art; without this, clear dots would show. A
/// quad that itself reaches past its art shows nothing there, as ever.
#[must_use]
pub fn holds_uvs(quad: &Quad) -> bool {
    quad.glow.is_none()
        && !quad.spot
        && quad
            .uvs
            .iter()
            .flatten()
            .all(|value| (0.0..=1.0).contains(value))
}

/// The lowest and the highest shade of a quad's corners. A pixel's centre can
/// lie far outside a quad seen nearly edge-on, for the shade to run on to any
/// value, so quads that hold their texture coordinates hold it between these.
#[must_use]
pub fn shade_bounds(shades: [f32; 4]) -> [f32; 2] {
    let [first, rest @ ..] = shades;
    [
        rest.into_iter().fold(first, f32::min),
        rest.into_iter().fold(first, f32::max),
    ]
}

/// Visits each pixel of which a quad covers a sample, as GPUs draw it with
/// several samples a pixel: its index, the covered samples, and what the quad
/// gives at the pixel's centre, even if that lies outside the quad. A pixel
/// the quad's two triangles share is visited once for each. `samples` holds up
/// to [`MAXIMUM_SAMPLES`] places as [`SMOOTH_SAMPLES`] does; more are ignored.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::float_cmp
)]
pub fn for_each_smooth_pixel(
    quad: &Quad,
    relief: Option<&QuadRelief>,
    samples: &[[i64; 2]],
    width: u32,
    height: u32,
    mut visit: impl FnMut(usize, CoveredSamples, f32, f32, Surface),
) {
    let held = holds_uvs(quad);
    let quad = &snapped(quad);
    let shades = quad
        .shade
        .map(|shade| f32::from(packed_shade(shade)) / SHADE_STEPS);
    let lights = quad.light.map(|light| light.at);
    let waters = quad.water.map(|water| water.at);
    let reliefs = relief.map(|relief| relief.ways.map(|ways| ways.map(relief::stored_way)));
    let [low, high] = shade_bounds(shades);
    // As GPUs draw it: there the bounds take the rectangle's place.
    let rect = quad.aligned_rect().filter(|_| !held || low == high);
    for triangle in [[0_usize, 1, 2], [0, 2, 3]] {
        let mut order = triangle;
        let mut points = triangle.map(|corner| {
            let [x, y] = quad.positions[corner];
            (snap(x), snap(y))
        });
        let mut area = edge(points[0], points[1], points[2]);
        if area == 0 {
            continue;
        }
        if area < 0 {
            points.swap(1, 2);
            order.swap(1, 2);
            area = -area;
        }
        let sides = [(1, 2), (2, 0), (0, 1)].map(|(from, to)| (points[from], points[to]));
        let pixels = |values: [i64; 3], side: u32| {
            let [low, high] = [values.iter().min(), values.iter().max()]
                .map(|value| value.map_or(0, |value| value.div_euclid(SUBPIXEL_STEPS)));
            low.max(0)..(high + 1).min(i64::from(side))
        };
        for y in pixels(points.map(|point| point.1), height) {
            for x in pixels(points.map(|point| point.0), width) {
                let corner = [x * SUBPIXEL_STEPS, y * SUBPIXEL_STEPS];
                let mut covered = CoveredSamples::default();
                for (index, [across, down]) in samples.iter().take(MAXIMUM_SAMPLES).enumerate() {
                    let at = (corner[0] + across, corner[1] + down);
                    if sides.iter().all(|(a, b)| covers(edge(*a, *b, at), *a, *b)) {
                        covered.0[index / 64] |= 1 << (index % 64);
                    }
                }
                if covered == CoveredSamples::default() {
                    continue;
                }
                let half = SUBPIXEL_STEPS / 2;
                let centre = (corner[0] + half, corner[1] + half);
                let weights = sides.map(|(a, b)| edge(a, b, centre) as f64);
                let blend = |corners: [f32; 4]| {
                    let sum: f64 = (0..3)
                        .map(|index| weights[index] * f64::from(corners[order[index]]))
                        .sum();
                    (sum / area as f64) as f32
                };
                let [u, v] = rect
                    .map_or_else(
                        || [0, 1].map(|axis| blend(quad.uvs.map(|uv| uv[axis]))),
                        |rect| {
                            let across = (x as f32 + 0.5 - rect.left) / (rect.right - rect.left);
                            let down = (y as f32 + 0.5 - rect.top) / (rect.bottom - rect.top);
                            [
                                rect.uv_min[0] + across * (rect.uv_max[0] - rect.uv_min[0]),
                                rect.uv_min[1] + down * (rect.uv_max[1] - rect.uv_min[1]),
                            ]
                        },
                    )
                    .map(|value| if held { value.clamp(0.0, 1.0) } else { value });
                let surface = Surface {
                    shade: if shades.iter().all(|shade| *shade == shades[0]) {
                        shades[0]
                    } else {
                        let shade = blend(shades);
                        if held { shade.clamp(low, high) } else { shade }
                    },
                    light: lights.map_or([0.0; 3], |at| {
                        std::array::from_fn(|axis| blend(at.map(|at| at[axis])))
                    }),
                    water: waters.map_or([0.0; 2], |at| {
                        std::array::from_fn(|axis| blend(at.map(|at| at[axis])))
                    }),
                    ways: reliefs.map_or([[0.0; 4]; 3], |ways| {
                        blend_ways(|colour, part| blend(ways.map(|ways| ways[colour][part])))
                    }),
                };
                let index = y as usize * width as usize + x as usize;
                visit(index, covered, u, v, surface);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SMOOTH_SAMPLES, for_each_smooth_pixel};
    use crate::{SUBPIXEL_STEPS, for_each_relief_pixel};
    use tilewright_scene::{Digest256, Layer, Quad, ResourceId, Sampling, SemanticId, Sprite};

    fn quad(positions: [[f32; 2]; 4]) -> Quad {
        let sprite = Sprite {
            semantic_id: SemanticId(1),
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: Digest256([7; 32]),
            frame: None,
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            depth: 0,
            painter_order: 0,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer: Layer::World,
        };
        Quad {
            positions,
            shade: [0.25, 0.5, 1.0, 0.75],
            ..Quad::from(sprite)
        }
    }

    #[test]
    fn one_sample_at_the_centre_is_a_pixel_as_ever() {
        let half = SUBPIXEL_STEPS / 2;
        for positions in [
            [[1.0, 2.0], [9.0, 2.0], [9.0, 7.0], [1.0, 7.0]],
            [[1.3, 2.2], [9.7, 2.2], [9.7, 7.6], [1.3, 7.6]],
            [[5.0, 1.0], [11.0, 4.0], [5.0, 7.0], [-1.0, 4.0]],
            [[1.3, 9.1], [2.9, 0.4], [10.2, 3.3], [7.7, 8.8]],
        ] {
            let quad = quad(positions);
            let (mut plain, mut smooth) = (Vec::new(), Vec::new());
            for_each_relief_pixel(&quad, None, 10, 10, |_, _, index, u, v, surface| {
                plain.push((index, u, v, surface));
            });
            for_each_smooth_pixel(
                &quad,
                None,
                &[[half; 2]],
                10,
                10,
                |index, _, u, v, surface| {
                    smooth.push((index, u, v, surface));
                },
            );
            // A rectangle's halves come one after the other here.
            smooth.sort_by_key(|(index, ..)| *index);
            plain.sort_by_key(|(index, ..)| *index);
            assert_eq!(plain.len(), smooth.len());
            for (plain, smooth) in plain.iter().zip(&smooth) {
                assert_eq!((plain.0, plain.1, plain.2), (smooth.0, smooth.1, smooth.2));
                assert!((plain.3.shade - smooth.3.shade).abs() < 1.0e-6);
            }
        }
    }

    /// Slivers, slanted and upright, whose shade runs from 1 to 0.5 over a
    /// quarter of a pixel.
    #[test]
    fn a_shade_stays_between_those_of_the_corners() {
        for slant in [0.01, 0.0] {
            let mut quad = quad([[0.0, 1.0], [12.0, 1.0], [12.0, 1.25], [0.0, 1.25]]);
            quad.positions = quad.positions.map(|[x, y]| [x, x.mul_add(slant, y)]);
            quad.shade = [1.0, 1.0, 0.5, 0.5];
            let mut shades = Vec::new();
            for_each_smooth_pixel(
                &quad,
                None,
                &SMOOTH_SAMPLES,
                12,
                4,
                |_, _, _, _, surface| {
                    shades.push(surface.shade);
                },
            );
            assert!(!shades.is_empty());
            assert!(
                shades.iter().all(|shade| (0.5..=1.0).contains(shade)),
                "{shades:?}"
            );
        }
    }

    /// A quad three eighths of a pixel into one: only the sample left of that
    /// is covered, and the art is held at its edge.
    #[test]
    fn part_of_a_pixel_shows_the_edge_of_the_art() {
        let mut quad = quad([[0.0, 0.0], [1.375, 0.0], [1.375, 1.0], [0.0, 1.0]]);
        let second = |quad: &Quad| {
            let mut found = Vec::new();
            for_each_smooth_pixel(
                quad,
                None,
                &SMOOTH_SAMPLES,
                4,
                4,
                |index, covered, u, _, _| {
                    if index == 1 {
                        found.push(([0, 1, 2, 3].map(|sample| covered.holds(sample)), u));
                    }
                },
            );
            found
        };
        assert_eq!(second(&quad), [([false, false, true, false], 1.0)]);
        // Art that ends inside the quad is not held.
        quad.uvs = quad.uvs.map(|[u, v]| [u * 2.0, v]);
        assert!(second(&quad)[0].1 > 2.0);
    }
}
