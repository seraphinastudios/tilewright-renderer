// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! How far a card's pictures of solid worlds are from the reference's.

use std::fmt;
use tilewright_render_api::FrameOutput;
use tilewright_render_resources::DEPTH_STEPS;

/// The most that a colour inside a surface may be off, of 255.
const COLOR: u8 = 2;

/// Counts over any number of pictures. Pixels where both show nothing do not count.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SolidDifference {
    pub pictures: u64,
    pub pixels: u64,
    /// Pixels that show another thing.
    pub other: u64,
    /// Of those, the ones that show a thing that the reference shows nowhere beside
    /// them.
    pub foreign: u64,
    /// `other` of a thousand, in the worst picture. One that shows something at fewer
    /// than 1,000 pixels counts as if it were 1,000.
    pub worst: f64,
    /// Pixels that show another thing at the same depth, but for one step. Two surfaces
    /// have no true order where they cross, nor where they lie in one plane by chance.
    pub tied: u64,
    /// Pixels whose neighbours all show the same thing and face the same way.
    pub inside: u64,
    /// Colours off by more than 2 of 255, inside and elsewhere.
    pub color_inside: u64,
    pub color_edges: u64,
    /// Depths off by more than 3 steps, and the furthest that one is off.
    pub depth: u64,
    pub depth_most: u32,
    /// Directions off by more than 2 of 127.
    pub facing: u64,
}

impl SolidDifference {
    /// Compares two pictures of one scene, both with [`FrameOutput::solid`].
    pub fn add(&mut self, reference: &FrameOutput, card: &FrameOutput) {
        let (Some(truth), Some(shown)) = (&reference.solid, &card.solid) else {
            // Nothing of it is right.
            self.pixels += reference.semantic_ids.len() as u64;
            self.foreign += reference.semantic_ids.len() as u64;
            return;
        };
        let (width, height) = (reference.width as usize, reference.height as usize);
        let around = |x: usize, y: usize, test: &dyn Fn(usize) -> bool| {
            let mut rows = y.saturating_sub(1)..(y + 2).min(height);
            rows.all(|y| (x.saturating_sub(1)..(x + 2).min(width)).all(|x| test(y * width + x)))
        };
        let (mut pixels, mut other) = (0, 0);
        for (at, (id, own)) in (reference.semantic_ids.iter())
            .zip(&card.semantic_ids)
            .enumerate()
        {
            if (*id, *own) == (0, 0) {
                continue;
            }
            let (x, y) = (at % width, at / width);
            pixels += 1;
            let off = truth.depth[at].abs_diff(shown.depth[at]);
            if id != own && off <= 1 {
                self.tied += 1;
                continue;
            }
            if id != own {
                other += 1;
                let nowhere = around(x, y, &|at| reference.semantic_ids[at] != *own);
                self.foreign += u64::from(nowhere);
                continue;
            }
            self.depth += u64::from(off > 3);
            self.depth_most = self.depth_most.max(off);
            let turned = (truth.facing[at].iter().zip(shown.facing[at]))
                .any(|(truth, shown)| truth.abs_diff(shown) > 2);
            self.facing += u64::from(turned);
            let pixel = at * 4..at * 4 + 4;
            let colored = (reference.rgba8[pixel.clone()].iter())
                .zip(&card.rgba8[pixel])
                .any(|(truth, shown)| truth.abs_diff(*shown) > COLOR);
            let inside = around(x, y, &|near| {
                reference.semantic_ids[near] == *id && truth.facing[near] == truth.facing[at]
            });
            self.inside += u64::from(inside);
            self.color_inside += u64::from(colored && inside);
            self.color_edges += u64::from(colored && !inside);
        }
        self.pictures += 1;
        self.pixels += pixels;
        self.other += other;
        self.worst = self.worst.max(per_thousand(other, pixels.max(1_000)));
    }

    /// Adds what another one counted.
    pub fn join(&mut self, more: &Self) {
        self.pictures += more.pictures;
        self.pixels += more.pixels;
        self.other += more.other;
        self.foreign += more.foreign;
        self.worst = self.worst.max(more.worst);
        self.tied += more.tied;
        self.inside += more.inside;
        self.color_inside += more.color_inside;
        self.color_edges += more.color_edges;
        self.depth += more.depth;
        self.depth_most = self.depth_most.max(more.depth_most);
        self.facing += more.facing;
    }

    /// Whether a card that keeps 8 bits of a pixel's sides, as nearly all do, can be
    /// this far off: another thing at 2 of 1,000 pixels of a picture and nowhere a
    /// foreign one, and colours, depths and directions at 1 of 10,000.
    #[must_use]
    pub fn is_near(&self) -> bool {
        self.worst <= 2.0 && self.foreign == 0 && self.values_are_near(0.1)
    }

    /// As [`Self::is_near`] for cards that keep 4 bits, which is the least that they
    /// must. Their corners are up to 1/32 pixel off, and with them the depth of every
    /// slanted surface, by 4 tile sides at most, and the texel that a crisp pixel shows
    /// near the border of two. Of all pictures together, 1 of 1,000 pixels shows another
    /// thing, 1 of 10,000 a foreign one, 1 of 1,000 another direction and 20 of 1,000
    /// another colour. `worst` is for the caller: it stays below 6 but where a surface is
    /// seen from its edge, or two lie almost in one plane.
    #[must_use]
    pub fn is_near_with_4_bits(&self) -> bool {
        self.share(self.other + self.tied) <= 1.0
            && self.share(self.foreign) <= 0.1
            && self.colors_are_near(20.0)
            && i64::from(self.depth_most) <= 4 * DEPTH_STEPS
            && self.share(self.facing) <= 1.0
    }

    fn values_are_near(&self, most: f64) -> bool {
        self.colors_are_near(most)
            && self.share(self.depth) <= most
            && self.share(self.facing) <= most
    }

    fn colors_are_near(&self, most: f64) -> bool {
        per_thousand(self.color_inside, self.inside) <= most
            && per_thousand(self.color_edges, self.pixels - self.inside) <= most
    }

    /// `count` of a thousand pixels.
    #[must_use]
    pub fn share(&self, count: u64) -> f64 {
        per_thousand(count, self.pixels)
    }
}

#[allow(clippy::cast_precision_loss)]
fn per_thousand(count: u64, of: u64) -> f64 {
    count as f64 * 1_000.0 / of.max(1) as f64
}

impl fmt::Display for SolidDifference {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "{} pictures, {} pixels, of a thousand: another thing {:.4} (worst picture {:.2}), \
             foreign {:.4}, tied {:.4}, colour inside {:.4}, colour at edges {:.4}, depth {:.4} (most {}), \
             direction {:.4}",
            self.pictures,
            self.pixels,
            self.share(self.other),
            self.worst,
            self.share(self.foreign),
            self.share(self.tied),
            per_thousand(self.color_inside, self.inside),
            per_thousand(self.color_edges, self.pixels - self.inside),
            self.share(self.depth),
            self.depth_most,
            self.share(self.facing),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tilewright_render_api::{RecoveryMetrics, SolidPlanes};

    fn frame(ids: [u32; 9]) -> FrameOutput {
        FrameOutput {
            width: 3,
            height: 3,
            rgba8: vec![100; 36],
            semantic_ids: ids.to_vec(),
            depth: vec![i16::MIN; 9],
            coverage: vec![255; 9],
            solid: Some(SolidPlanes {
                depth: vec![1_000; 9],
                facing: vec![[0, 127, 0]; 9],
            }),
            metrics: RecoveryMetrics::default(),
        }
    }

    fn found(change: impl FnOnce(&mut FrameOutput)) -> SolidDifference {
        let truth = frame([1, 1, 2, 1, 1, 2, 1, 1, 0]);
        let mut shown = truth.clone();
        change(&mut shown);
        let mut difference = SolidDifference::default();
        difference.add(&truth, &shown);
        difference
    }

    #[test]
    fn each_kind_of_difference_is_counted() {
        let same = found(|_| ());
        assert_eq!((same.pixels, same.inside), (8, 3));
        let clean = SolidDifference {
            pictures: 1,
            pixels: 8,
            inside: 3,
            ..SolidDifference::default()
        };
        assert_eq!(same, clean);
        // The first has no neighbour that shows thing 2, the second has one.
        let another = |shown: &mut FrameOutput, at: usize| {
            shown.semantic_ids[at] = 2;
            shown.solid.as_mut().unwrap().depth[at] = 900;
        };
        let foreign = found(|shown| another(shown, 0));
        assert_eq!((foreign.other, foreign.foreign), (1, 1));
        assert!((foreign.worst - 1.0).abs() < 1e-9);
        let beside = found(|shown| another(shown, 1));
        assert_eq!((beside.other, beside.foreign), (1, 0));
        let tied = found(|shown| shown.semantic_ids[0] = 2);
        assert_eq!((tied.other, tied.foreign, tied.tied), (0, 0, 1));
        let colors = found(|shown| {
            shown.rgba8[0] = 103;
            shown.rgba8[4] = 97;
            shown.rgba8[12] = 102;
        });
        assert_eq!((colors.color_inside, colors.color_edges), (1, 1));
        let planes = found(|shown| {
            let solid = shown.solid.as_mut().unwrap();
            (solid.depth[0], solid.depth[1]) = (1_003, 996);
            (solid.facing[0], solid.facing[1]) = ([2, 125, 0], [0, 124, 0]);
        });
        assert_eq!((planes.depth, planes.depth_most, planes.facing), (1, 4, 1));
        assert!(found(|shown| shown.solid = None).foreign > 0);
    }

    /// What such a card gets wrong is little, so a picture in which one kind of value is
    /// wrong everywhere is not near.
    #[test]
    fn a_card_that_keeps_4_bits_may_not_be_wrong_everywhere() {
        let deep = found(|shown| shown.solid.as_mut().unwrap().depth.fill(24_000));
        assert!(deep.is_near_with_4_bits() && !deep.is_near());
        let wrong: [fn(&mut FrameOutput); 3] = [
            |shown| shown.rgba8.fill(110),
            |shown| shown.solid.as_mut().unwrap().depth.fill(1 << 23),
            |shown| shown.solid.as_mut().unwrap().facing.fill([0, -127, 0]),
        ];
        assert!(
            wrong
                .iter()
                .all(|wrong| !found(wrong).is_near_with_4_bits())
        );
    }
}
