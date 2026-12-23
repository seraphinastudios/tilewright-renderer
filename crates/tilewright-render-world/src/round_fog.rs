// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{MAXIMUM_TILE_COORDINATE, Projection, Projector};
use tilewright_scene::{MAXIMUM_VIGNETTE_CENTER, MAXIMUM_VIGNETTE_RADIUS, Vignette};

/// Farthest a [`RoundFog`] may reach, in tiles.
pub const MAXIMUM_ROUND_FOG_REACH: f32 = 256.0;

/// Fog with a soft round clearing in it, on every level alike.
///
/// It lies over the finished view, so moving it changes neither light nor
/// draw order and costs next to nothing, unlike a new
/// [`FogField`](crate::FogField). That one says what is known tile by tile;
/// both can be used together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoundFog {
    /// In plane tile coordinates, usually where the camera looks.
    pub center: [f64; 2],
    /// How far around the middle nothing changes, in tiles.
    pub clear: f32,
    /// From how far on all of the fog shows, in tiles; more than `clear` and
    /// at most [`MAXIMUM_ROUND_FOG_REACH`].
    pub reach: f32,
    /// Multiplies red, green and blue there, 0 to 1.
    pub tint: [f32; 3],
    /// How grey it is there, 0 to 1.
    pub grayscale: f32,
}

impl RoundFog {
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn valid(&self) -> bool {
        let share = 0.0..=1.0;
        let bound = MAXIMUM_TILE_COORDINATE as f64;
        self.center.iter().all(|value| value.abs() <= bound)
            && self.clear >= 0.0
            && self.clear < self.reach
            && self.reach <= MAXIMUM_ROUND_FOG_REACH
            && self.tint.iter().all(|value| share.contains(value))
            && share.contains(&self.grayscale)
    }

    /// A circle on the ground is an ellipse in the view. A middle or radius
    /// too large for a vignette is cut off: with over 1,000 pixels to a tile,
    /// a clearing of hundreds of tiles comes out smaller than asked for.
    #[allow(clippy::cast_possible_truncation)]
    pub(crate) fn vignette(&self, projector: &Projector) -> Vignette {
        let [x, y] = self.center;
        let tile = match projector.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => [tile_width, tile_height]
                .map(|side| f64::from(side) * std::f64::consts::FRAC_1_SQRT_2),
            Projection::TopDown { tile_size } => [f64::from(tile_size); 2],
        };
        let far = f64::from(MAXIMUM_VIGNETTE_CENTER);
        Vignette {
            center: projector
                .screen(projector.world(x, y, 0.0))
                .map(|value| value.clamp(-far, far) as f32),
            radius: tile.map(|side| {
                let radius = f64::from(self.reach) * side * projector.zoom;
                radius.clamp(1.0, f64::from(MAXIMUM_VIGNETTE_RADIUS)) as f32
            }),
            clear: self.clear / self.reach,
            tint: self.tint,
            grayscale: self.grayscale,
        }
    }
}
