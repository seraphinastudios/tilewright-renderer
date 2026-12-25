// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{Digest256, Quad, ResourceId};

/// The farthest place a [`QuadRelief`] may name, in tiles.
pub const MAXIMUM_RELIEF_PLACE: f32 = 8.0;

/// The largest share of a [`QuadRelief`]'s way.
pub const MAXIMUM_RELIEF_SHARE: f32 = 2.0;

/// What names a texture: its ID, revision and digest.
pub type TextureIdentity = (ResourceId, u64, Digest256);

/// A relief map over a quad's texture, and where the quad's light comes from.
///
/// Each pixel of the map says which way the art faces there. Where it faces
/// the light more than the quad does, it is brighter; where it faces away, it
/// is darker. Level points keep the colour they have without a map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuadRelief {
    /// The map: a texture of its own, which several quads can share.
    pub resource_id: ResourceId,
    pub resource_revision: u64,
    pub resource_digest: Digest256,
    /// The texel of the map that belongs to the first one of the quad's
    /// frame. The part from there, as large as the frame, must lie inside the
    /// map.
    pub origin: [u32; 2],
    /// For each corner, where its red, green and blue light come from. The
    /// first three numbers are the place of the light as seen from the
    /// corner, in tiles: along the art's right, along its up, and out of it.
    /// Only its direction counts, but as places blend across the quad as
    /// [`Quad::shade`] does, a near light stays where it is. A place is at
    /// most [`MAXIMUM_RELIEF_PLACE`] long.
    ///
    /// The last number says how much of the light comes from there, times the
    /// strength of the relief: 1 for one lamp at full strength, 0 for light
    /// from all sides, at most [`MAXIMUM_RELIEF_SHARE`].
    pub ways: [[[f32; 4]; 3]; 4],
}

impl QuadRelief {
    /// The map's identity.
    #[must_use]
    pub const fn texture(&self) -> TextureIdentity {
        (
            self.resource_id,
            self.resource_revision,
            self.resource_digest,
        )
    }

    pub(crate) fn valid(&self, maximum_dimension: u32) -> bool {
        let way_ok = |[right, up, out, share]: &[f32; 4]| {
            // A place that is not finite has no length within the bound.
            right * right + up * up + out * out <= MAXIMUM_RELIEF_PLACE * MAXIMUM_RELIEF_PLACE
                && (0.0..=MAXIMUM_RELIEF_SHARE).contains(share)
        };
        self.resource_id.0 != 0
            && self.resource_revision != 0
            && self.resource_digest.0.iter().any(|byte| *byte != 0)
            && self.origin.iter().all(|at| *at < maximum_dimension)
            && self.ways.iter().flatten().all(way_ok)
    }
}

impl Quad {
    /// The identity of the quad's texture.
    #[must_use]
    pub const fn texture(&self) -> TextureIdentity {
        (
            self.resource_id,
            self.resource_revision,
            self.resource_digest,
        )
    }

    /// Every texture the quad names: its own, then its relief map.
    pub fn textures(&self) -> impl Iterator<Item = TextureIdentity> + use<> {
        std::iter::once(self.texture()).chain(self.relief.map(|relief| relief.texture()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Error, Glow, Layer, QuadWater, Sampling, SceneBundle, SceneLimits, SemanticId, Sprite,
        Viewport,
    };

    fn relief() -> QuadRelief {
        QuadRelief {
            resource_id: ResourceId(2),
            resource_revision: 1,
            resource_digest: Digest256([2; 32]),
            origin: [0; 2],
            ways: [[[0.0, 0.0, 8.0, 2.0]; 3]; 4],
        }
    }

    fn quad(relief: QuadRelief) -> Quad {
        Quad {
            relief: Some(relief),
            ..Quad::from(Sprite {
                semantic_id: SemanticId(1),
                resource_id: ResourceId(1),
                resource_revision: 1,
                resource_digest: Digest256([1; 32]),
                frame: None,
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
                depth: 0,
                painter_order: 0,
                color: [1.0; 4],
                sampling: Sampling::Nearest,
                layer: Layer::World,
            })
        }
    }

    fn scene(
        quads: impl IntoIterator<Item = Quad>,
        maximum_raster_samples: u64,
    ) -> Result<SceneBundle, Error> {
        let viewport = Viewport {
            width: 4,
            height: 4,
            scale_milli: 1_000,
        };
        let limits = SceneLimits {
            maximum_raster_samples,
            ..SceneLimits::default()
        };
        SceneBundle::from_quads(1, 0, viewport, [0.0; 4], quads, limits)
    }

    #[test]
    fn maps_and_ways_are_checked() {
        let render = |quad| scene([quad], 1_000).map(|_| ());
        assert_eq!(render(quad(relief())), Ok(()));
        let with = |way| QuadRelief {
            ways: [
                [[0.0; 4]; 3],
                [[0.0; 4], way, [0.0; 4]],
                [[0.0; 4]; 3],
                [[0.0; 4]; 3],
            ],
            ..relief()
        };
        assert_eq!(render(quad(with([-8.0, 0.0, 0.0, 0.0]))), Ok(()));
        for bad in [
            with([5.0, 5.0, 5.0, 1.0]),
            with([f32::NAN, 0.0, 0.0, 1.0]),
            with([0.0, f32::NEG_INFINITY, 0.0, 1.0]),
            with([0.0, 0.0, 1.0, 2.1]),
            with([0.0, 0.0, 1.0, -0.1]),
            with([0.0, 0.0, 1.0, f32::NAN]),
            QuadRelief {
                resource_id: ResourceId(0),
                ..relief()
            },
            QuadRelief {
                resource_revision: 0,
                ..relief()
            },
            QuadRelief {
                resource_digest: Digest256([0; 32]),
                ..relief()
            },
            QuadRelief {
                origin: [0, 8_192],
                ..relief()
            },
        ] {
            assert_eq!(render(quad(bad)), Err(Error::InvalidValue), "{bad:?}");
        }
    }

    #[test]
    fn glows_spots_and_water_have_no_relief() {
        let art = Quad {
            pickable: false,
            ..quad(relief())
        };
        for bad in [
            Quad {
                glow: Some(Glow {
                    color: [1.0; 4],
                    radius_uv: [0.0; 2],
                }),
                ..art
            },
            Quad { spot: true, ..art },
            Quad {
                water: Some(QuadWater {
                    at: [[0.0; 2]; 4],
                    time: 0.0,
                    ripple: 0.0,
                    glint: 0.0,
                }),
                ..art
            },
        ] {
            assert_eq!(scene([bad], 1_000).err(), Some(Error::InvalidValue));
            assert!(
                scene(
                    [Quad {
                        relief: None,
                        ..bad
                    }],
                    1_000
                )
                .is_ok()
            );
        }
    }

    #[test]
    fn maps_count_as_textures_and_samples() {
        let art = quad(relief());
        assert_eq!(art.textures().count(), 2);
        assert_eq!(
            Quad {
                relief: None,
                ..art
            }
            .textures()
            .count(),
            1
        );
        // The art and its map are both read at every pixel.
        assert!(scene([art], 32).is_ok());
        assert_eq!(scene([art], 31).err(), Some(Error::LimitExceeded));
        let many = |count: u32| {
            (0..count).map(move |index| Quad {
                semantic_id: SemanticId(index + 1),
                relief: Some(QuadRelief {
                    resource_id: ResourceId(u64::from(index) + 2),
                    ..relief()
                }),
                ..art
            })
        };
        assert!(scene(many(4_095), 1 << 20).is_ok());
        assert_eq!(
            scene(many(4_096), 1 << 20).err(),
            Some(Error::LimitExceeded)
        );
    }
}
