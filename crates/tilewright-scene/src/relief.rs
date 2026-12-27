// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{Digest256, EdgeLine, LightField, Quad, ResourceId, SceneBundle, SceneCover};
use std::sync::Arc;

/// The farthest place a [`QuadRelief`] may name, in tiles.
pub const MAXIMUM_RELIEF_PLACE: f32 = 8.0;

/// The largest share of a [`QuadRelief`]'s way.
pub const MAXIMUM_RELIEF_SHARE: f32 = 2.0;

/// What names a texture: its ID, revision and digest.
pub type TextureIdentity = (ResourceId, u64, Digest256);

/// What a scene's quads may use, besides textures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneTables {
    /// The light [`Quad::light`] takes from.
    pub light: Option<Arc<LightField>>,
    /// What [`Quad::relief`] names by its place in this list. Several quads
    /// may name one entry, and entries no quad names are allowed.
    pub reliefs: Vec<QuadRelief>,
    /// What [`Quad::line`] names by its place in this list, in the same way. At
    /// most [`crate::MAXIMUM_SCENE_LINES`].
    pub lines: Vec<EdgeLine>,
    /// What lies on ground, roofs and wall tops, for [`crate::QuadLight::cover`].
    /// It needs a light field, whose tiles it lies on.
    pub cover: Option<Arc<SceneCover>>,
}

/// A relief map over a quad's texture, and where the quad's light comes from.
/// A scene keeps them in a list of its own, see [`SceneTables::reliefs`].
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
}

impl SceneBundle {
    /// The list [`Quad::relief`] names entries of.
    #[must_use]
    pub fn reliefs(&self) -> &[QuadRelief] {
        &self.reliefs
    }

    /// The relief of one of this scene's quads.
    #[must_use]
    pub fn relief_of(&self, quad: &Quad) -> Option<&QuadRelief> {
        entry(&self.reliefs, quad)
    }

    /// Every texture one of this scene's quads names: its own, then its
    /// relief map.
    pub fn textures_of(&self, quad: &Quad) -> impl Iterator<Item = TextureIdentity> + use<> {
        let map = self.relief_of(quad).map(QuadRelief::texture);
        std::iter::once(quad.texture()).chain(map)
    }
}

pub fn entry<'list>(reliefs: &'list [QuadRelief], quad: &Quad) -> Option<&'list QuadRelief> {
    reliefs.get(usize::try_from(quad.relief?).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Error, Glow, Layer, Particle, ParticleRun, ParticleShape, ParticleTexture, QuadWater,
        Sampling, SceneBundle, SceneLimits, SemanticId, Sprite, Viewport,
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

    fn quad() -> Quad {
        Quad {
            relief: Some(0),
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
        reliefs: Vec<QuadRelief>,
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
        let tables = SceneTables {
            reliefs,
            ..SceneTables::default()
        };
        SceneBundle::from_tables(1, 0, viewport, [0.0; 4], tables, quads, limits)
    }

    #[test]
    fn maps_and_ways_are_checked() {
        let render = |relief| scene(vec![relief], [quad()], 1_000).map(|_| ());
        assert_eq!(render(relief()), Ok(()));
        let with = |way| QuadRelief {
            ways: [
                [[0.0; 4]; 3],
                [[0.0; 4], way, [0.0; 4]],
                [[0.0; 4]; 3],
                [[0.0; 4]; 3],
            ],
            ..relief()
        };
        assert_eq!(render(with([-8.0, 0.0, 0.0, 0.0])), Ok(()));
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
            assert_eq!(render(bad), Err(Error::InvalidValue), "{bad:?}");
            // Entries no quad names are checked too.
            let unused = scene(vec![relief(), bad], [quad()], 1_000);
            assert_eq!(unused.err(), Some(Error::InvalidValue), "{bad:?}");
        }
    }

    #[test]
    fn quads_name_entries_of_their_scenes_list() {
        let at = |place| Quad {
            relief: place,
            ..quad()
        };
        let list = |origins: &[u32]| {
            origins
                .iter()
                .map(|at| QuadRelief {
                    origin: [*at; 2],
                    ..relief()
                })
                .collect::<Vec<_>>()
        };
        // Sorting moves quads, not what they name; two share an entry and
        // one entry is unused.
        let first = Quad {
            painter_order: 3,
            ..at(Some(2))
        };
        let quads = [
            (1, first),
            (2, at(Some(0))),
            (3, at(None)),
            (4, at(Some(2))),
        ];
        let quads = quads.map(|(id, quad)| Quad {
            semantic_id: SemanticId(id),
            ..quad
        });
        let sorted = scene(list(&[5, 6, 7]), quads, 1_000).unwrap();
        assert_eq!(sorted.reliefs(), list(&[5, 6, 7]));
        let origins = sorted.quads().iter().map(|quad| {
            let relief = sorted.relief_of(quad);
            (quad.semantic_id.0, relief.map(|relief| relief.origin[0]))
        });
        assert_eq!(
            origins.collect::<Vec<_>>(),
            [(2, Some(5)), (3, None), (4, Some(7)), (1, Some(7))]
        );
        for (reliefs, place) in [(vec![], 0), (list(&[5]), 1), (list(&[5]), u32::MAX)] {
            assert_eq!(
                scene(reliefs, [at(Some(place))], 1_000).err(),
                Some(Error::InvalidValue)
            );
        }
        // Without a list there is nothing to name.
        let plain = SceneBundle::from_quads(
            1,
            0,
            sorted.viewport(),
            [0.0; 4],
            [at(Some(0))],
            SceneLimits::default(),
        );
        assert_eq!(plain.err(), Some(Error::InvalidValue));
        // The list is bounded as quads are.
        let many = |count| {
            let limits = SceneLimits {
                maximum_quads: 2,
                ..SceneLimits::default()
            };
            let tables = SceneTables {
                reliefs: vec![relief(); count],
                ..SceneTables::default()
            };
            let quads = [at(None)];
            SceneBundle::from_tables(1, 0, sorted.viewport(), [0.0; 4], tables, quads, limits)
        };
        assert!(many(2).is_ok());
        assert_eq!(many(3).err(), Some(Error::LimitExceeded));
    }

    #[test]
    fn quads_hold_only_the_places_of_their_relief_and_line() {
        assert!(std::mem::size_of::<Quad>() <= 336);
    }

    #[test]
    fn glows_spots_and_water_have_no_relief() {
        let art = Quad {
            pickable: false,
            ..quad()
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
            assert_eq!(
                scene(vec![relief()], [bad], 1_000).err(),
                Some(Error::InvalidValue)
            );
            assert!(
                scene(
                    vec![relief()],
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

    /// Particles are checked after the quads, and may not go past what the
    /// quads with their maps leave.
    #[test]
    fn maps_count_beside_the_textures_of_particles() {
        let maps = (0..4_095).map(|index| QuadRelief {
            resource_id: ResourceId(index + 2),
            ..relief()
        });
        let quads = (0_u16..4_095).map(|part| Quad {
            part,
            relief: Some(part.into()),
            ..quad()
        });
        let limits = SceneLimits::default();
        let full = scene(maps.collect(), quads, limits.maximum_raster_samples).unwrap();
        let showing = |texture: TextureIdentity| {
            let particle = Particle {
                center: [8, 8],
                half: [8, 8],
                turn: Particle::UPRIGHT,
                color: [255; 4],
                shine: 0,
                shape: ParticleShape::Spot,
            };
            let run = ParticleRun {
                quads: 0,
                count: 1,
                texture: Some(ParticleTexture {
                    resource_id: texture.0,
                    resource_revision: texture.1,
                    resource_digest: texture.2,
                }),
            };
            let with = full.clone();
            with.with_particles(vec![particle], vec![run], limits).err()
        };
        let known = full.reliefs()[9].texture();
        assert_eq!(showing(known), None);
        let new = (ResourceId(1 << 40), known.1, known.2);
        assert_eq!(showing(new), Some(Error::LimitExceeded));
    }

    #[test]
    fn maps_count_as_textures_and_samples() {
        let art = quad();
        let plain = Quad {
            relief: None,
            ..art
        };
        // The art and its map are both read at every pixel.
        let one = scene(vec![relief()], [art], 32).unwrap();
        assert_eq!(one.textures_of(&art).count(), 2);
        assert_eq!(one.textures_of(&plain).count(), 1);
        assert_eq!(
            scene(vec![relief()], [art], 31).err(),
            Some(Error::LimitExceeded)
        );
        // A map no quad names is not read.
        assert!(scene(vec![relief()], [plain], 16).is_ok());
        let many = |count: u32| {
            let maps = (0..4_096).map(|index| QuadRelief {
                resource_id: ResourceId(index + 2),
                ..relief()
            });
            let quads = (0..count).map(|index| Quad {
                semantic_id: SemanticId(index + 1),
                relief: Some(index),
                ..art
            });
            scene(maps.collect(), quads, 1 << 20)
        };
        assert!(many(4_095).is_ok());
        assert_eq!(many(4_096).err(), Some(Error::LimitExceeded));
    }
}
