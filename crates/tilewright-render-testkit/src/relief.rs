// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! A procedural wall and knob with a relief map, and a scene of them. Every
//! texel is generated from constants; no game or third-party art is involved.

use crate::FakeResourceProvider;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tilewright_render_resources::{
    Error as ResourceError, HeightRelief, RELIEF_LEVEL, Rgba8Image, relief_from_heights,
};
use tilewright_scene::{
    Digest256, Layer, LightField, Quad, QuadCover, QuadLight, QuadRelief, ResourceId, Reveal,
    Sampling, SceneBundle, SceneLimits, SceneTables, SemanticId, Sprite, TextureRect, Viewport,
};

/// Resource identity of the art: a frame of blocks and one of a round knob.
pub const RELIEF_ART_ID: ResourceId = ResourceId(401);
/// Resource identity of the art's relief map.
pub const RELIEF_MAP_ID: ResourceId = ResourceId(402);
/// Resource identity of a level map of the same size.
pub const LEVEL_MAP_ID: ResourceId = ResourceId(403);

const FRAME: u32 = 16;
/// The map has a border, so its parts lie elsewhere than the art's frames.
const BORDER: [u32; 2] = [8, 4];
const MAP: [u32; 2] = [FRAME * 2 + BORDER[0] * 2, FRAME + BORDER[1] * 2];

/// The height of the art in texels, or `None` where it is clear.
fn height(x: i32, y: i32) -> Option<f32> {
    if x < 16 {
        // Blocks 8 texels wide and 4 high in a running bond, with joints.
        let shift = if y.rem_euclid(8) < 4 { 0 } else { 4 };
        let joint = y.rem_euclid(4) == 3 || (x + shift).rem_euclid(8) == 7;
        return Some(if joint { 0.0 } else { 1.0 });
    }
    #[allow(clippy::cast_precision_loss)]
    let [across, down] = [x - 24, y - 8].map(|from| from as f32 + 0.5);
    let left = 56.0 - across * across - down * down;
    (left > 0.0).then(|| left.sqrt())
}

#[allow(clippy::cast_possible_wrap)]
fn heights() -> Vec<f32> {
    (0..MAP[1])
        .flat_map(|y| (0..MAP[0]).map(move |x| [x, y]))
        .map(|[x, y]| {
            let [x, y] = [x as i32 - BORDER[0] as i32, y as i32 - BORDER[1] as i32];
            let inside = (0..32).contains(&x) && (0..16).contains(&y);
            inside.then(|| height(x, y)).flatten().unwrap_or(0.0)
        })
        .collect()
}

pub(crate) fn envelope(
    width: u32,
    height: u32,
    texels: impl IntoIterator<Item = [u8; 4]>,
) -> Vec<u8> {
    let mut bytes = b"ATX1".to_vec();
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend(texels.into_iter().flatten());
    bytes
}

/// The art as an `ATX1` texture envelope: two frames of 16 × 16 texels.
#[must_use]
#[allow(clippy::cast_possible_wrap)]
pub fn relief_art() -> Vec<u8> {
    let texel = |x: u32, y: u32| match height(x as i32, y as i32) {
        None => [0; 4],
        Some(_) if x >= FRAME => [200, 120, 60, 255],
        Some(joint) if joint <= 0.0 => [70, 66, 60, 255],
        Some(_) => [150, 144, 132, 255],
    };
    let texels = (0..FRAME).flat_map(|y| (0..FRAME * 2).map(move |x| texel(x, y)));
    envelope(FRAME * 2, FRAME, texels)
}

/// The art's relief map as an `ATX1` texture envelope of 48 × 24 texels. Its
/// first 8 columns and 4 rows belong to no art.
///
/// # Errors
/// Returns an error of [`relief_from_heights`], which this never gets.
pub fn relief_map() -> Result<Vec<u8>, ResourceError> {
    relief_from_heights(&heights(), MAP[0], MAP[1], HeightRelief::default())
        .map(|map| Rgba8Image::envelope(&map))
}

/// A map as large as [`relief_map`] that is level everywhere.
#[must_use]
pub fn level_map() -> Vec<u8> {
    let count = (MAP[0] * MAP[1]) as usize;
    envelope(
        MAP[0],
        MAP[1],
        vec![[RELIEF_LEVEL, RELIEF_LEVEL, 0, 255]; count],
    )
}

/// The digest that names a texture envelope.
#[must_use]
pub fn digest_of(bytes: &[u8]) -> Digest256 {
    Digest256(Sha256::digest(bytes).into())
}

/// A provider holding the art, its map and the level map.
///
/// # Errors
/// Returns a provider availability error if its internal lock is poisoned.
pub fn relief_provider() -> Result<Arc<FakeResourceProvider>, ResourceError> {
    let provider = Arc::new(FakeResourceProvider::default());
    provider.insert(RELIEF_ART_ID, 1, relief_art())?;
    provider.insert(RELIEF_MAP_ID, 1, relief_map()?)?;
    provider.insert(LEVEL_MAP_ID, 1, level_map())?;
    Ok(provider)
}

/// The scene with the level map in place of every relief map.
///
/// # Errors
/// Returns a scene validation error, which this never gets.
pub fn leveled(scene: &SceneBundle) -> Result<SceneBundle, tilewright_scene::Error> {
    let resource_digest = digest_of(&level_map());
    with_reliefs(scene, |relief| QuadRelief {
        resource_id: LEVEL_MAP_ID,
        resource_digest,
        ..relief
    })
}

/// The scene with every quad changed. It keeps its light and reliefs but no
/// bloom, vignette or grade.
///
/// # Errors
/// Returns a scene validation error for a quad that is not valid.
pub fn with_quads(
    scene: &SceneBundle,
    change: impl FnMut(Quad) -> Quad,
) -> Result<SceneBundle, tilewright_scene::Error> {
    rebuilt(scene, change, |relief| relief)
}

/// The scene with every relief changed, as [`with_quads`] changes quads.
///
/// # Errors
/// Returns a scene validation error for a relief that is not valid.
pub fn with_reliefs(
    scene: &SceneBundle,
    change: impl FnMut(QuadRelief) -> QuadRelief,
) -> Result<SceneBundle, tilewright_scene::Error> {
    rebuilt(scene, |quad| quad, change)
}

fn rebuilt(
    scene: &SceneBundle,
    quad: impl FnMut(Quad) -> Quad,
    relief: impl FnMut(QuadRelief) -> QuadRelief,
) -> Result<SceneBundle, tilewright_scene::Error> {
    SceneBundle::from_tables(
        scene.revision(),
        scene.clock_millis(),
        scene.viewport(),
        scene.clear_color(),
        SceneTables {
            light: scene.light().cloned(),
            reliefs: scene.reliefs().iter().copied().map(relief).collect(),
            lines: scene.lines().to_vec(),
            cover: scene.cover().cloned(),
        },
        scene.quads().iter().copied().map(quad),
        SceneLimits::default(),
    )
}

/// Pixels a tile of the scene is wide and high.
const TILE: f32 = 32.0;

/// Ways to a lamp at `lamp`: x and y in pixels, and tiles out of the
/// picture. The quad must not be mirrored or turned.
fn ways(positions: [[f32; 2]; 4], [x, y, out]: [f32; 3], share: f32) -> [[[f32; 4]; 3]; 4] {
    positions.map(|[left, top]| [[(x - left) / TILE, (top - y) / TILE, out, share]; 3])
}

/// The scene: relief at one lamp and at lamps of three colours, near and far,
/// on straight, mirrored, slanted and magnified quads, with and without a
/// light field, shade, tint and greyscale, and shown through a cover. The
/// viewport must be at least 192 × 128.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
#[allow(clippy::too_many_lines)] // A list.
pub fn relief_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    if width < 192 || height < 128 {
        return Err(tilewright_scene::Error::InvalidValue);
    }
    let art = digest_of(&relief_art());
    let map = digest_of(&relief_map().map_err(|_| tilewright_scene::Error::InvalidValue)?);
    // Each quad's relief goes into the list; two quads share one.
    let mut reliefs = Vec::new();
    let mut quad =
        |semantic: u32, frame: u32, [x, y, side]: [f32; 3], lamp: [f32; 3], share: f32| {
            let quad = Quad::from(Sprite {
                semantic_id: SemanticId(semantic),
                resource_id: RELIEF_ART_ID,
                resource_revision: 1,
                resource_digest: art,
                frame: Some(TextureRect {
                    x: frame * FRAME,
                    y: 0,
                    width: FRAME,
                    height: FRAME,
                }),
                x,
                y,
                width: side,
                height: side,
                depth: 0,
                painter_order: semantic,
                color: [1.0; 4],
                sampling: Sampling::Nearest,
                layer: Layer::World,
            });
            reliefs.push(QuadRelief {
                resource_id: RELIEF_MAP_ID,
                resource_revision: 1,
                resource_digest: map,
                origin: [BORDER[0] + frame * FRAME, BORDER[1]],
                ways: ways(quad.positions, lamp, share),
            });
            Quad {
                relief: Some(semantic - 1),
                ..quad
            }
        };
    let light = |tiles: f32| {
        Some(QuadLight {
            level: 0,
            tiles: [0, 0, 2, 1],
            at: [[0.0, 0.0], [tiles, 0.0], [tiles, 1.0], [0.0, 1.0]].map(|[x, y]| [x, y, 0.0]),
            cover: QuadCover::NONE,
        })
    };
    let near = quad(1, 0, [8.0, 8.0, 32.0], [24.0, 24.0, 0.5], 1.0);
    let mirrored = {
        let quad = quad(2, 0, [48.0, 8.0, 32.0], [40.0, 24.0, 1.0], 1.0);
        let [first, second, third, fourth] = quad.uvs;
        Quad {
            uvs: [second, first, fourth, third],
            ..quad
        }
    };
    let magnified = Quad {
        sampling: Sampling::Linear,
        ..quad(3, 1, [88.0, 8.0, 64.0], [80.0, 0.0, 1.0], 1.5)
    };
    let slanted = {
        let quad = quad(4, 0, [8.0, 56.0, 32.0], [0.0, 56.0, 1.0], 0.75);
        // No pixel centre lies on the line between two texels.
        Quad {
            positions: [
                [8.375, 48.25],
                [44.375, 60.25],
                [44.375, 92.25],
                [8.375, 80.25],
            ],
            ..quad
        }
    };
    // Red from the left, green from the right and blue from above.
    let colored = {
        let quad = quad(5, 1, [48.0, 48.0, 32.0], [0.0; 3], 1.0);
        Quad {
            light: light(2.0),
            color: [1.0, 0.75, 0.5, 1.0],
            grayscale: 0.25,
            shade: [1.0, 0.5, 0.5, 1.0],
            ..quad
        }
    };
    // Lit without relief and relief without light, side by side. The list
    // keeps an entry that no quad names.
    let plain = Quad {
        light: light(1.0),
        relief: None,
        ..quad(6, 0, [160.0, 8.0, 32.0], [0.0; 3], 0.0)
    };
    let unlit = quad(7, 0, [160.0, 40.0, 32.0], [192.0, 40.0, 0.25], 2.0);
    let hidden = Quad {
        reveal: Reveal::Seen,
        ..quad(8, 1, [96.0, 80.0, 32.0], [96.0, 80.0, 0.5], 1.0)
    };
    let cover = quad(9, 0, [112.0, 80.0, 32.0], [96.0, 80.0, 0.5], 1.0);
    let copy = Quad {
        semantic_id: SemanticId(10),
        painter_order: 10,
        color: [1.0, 1.0, 1.0, 0.5],
        reveal: Reveal::Copy,
        pickable: false,
        ..hidden
    };
    // The art's right is the picture's left.
    for [right, ..] in reliefs[1].ways.iter_mut().flatten() {
        *right = -*right;
    }
    reliefs[4].ways = [[
        [-1.0, 0.0, 0.25, 1.0],
        [1.0, 0.0, 0.25, 1.0],
        [0.0, 1.0, 0.25, 0.5],
    ]; 4];
    let steps = [32_767, 16_384, 8_192, 24_576];
    let samples = (0..16).map(|index: usize| {
        let step = |shift: usize| steps[(index + shift) % 4];
        [step(0), step(1), step(2), 0]
    });
    SceneBundle::from_tables(
        1,
        375,
        Viewport {
            width,
            height,
            scale_milli: 1_000,
        },
        [0.05, 0.06, 0.08, 1.0],
        SceneTables {
            light: Some(Arc::new(LightField::new(2, 1, 1, 2, samples.collect())?)),
            reliefs,
            ..SceneTables::default()
        },
        [
            near, mirrored, magnified, slanted, colored, plain, unlit, hidden, cover, copy,
        ],
        SceneLimits::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        LIGHT_VERTEX_BYTES, PARTICLE_BYTES, RELIEF_VERTEX_BYTES, ReferenceRenderer, VERTEX_BYTES,
    };
    use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::{NormalRelief, relief_from_normals};
    use tilewright_scene::{Particle, ParticleRun, ParticleShape};

    fn render(
        scene: &SceneBundle,
        resources: Arc<FakeResourceProvider>,
    ) -> Result<FrameOutput, Error> {
        let viewport = scene.viewport();
        ReferenceRenderer::new(crate::offscreen_target(viewport.width, viewport.height))?
            .render(RenderRequest { scene, resources })
    }

    fn picture(scene: &SceneBundle) -> FrameOutput {
        render(scene, relief_provider().unwrap()).unwrap()
    }

    /// The scene's quad with this ID alone, without light.
    fn alone(id: u32) -> SceneBundle {
        let scene = relief_scene(192, 128).unwrap();
        let quads = scene
            .quads()
            .iter()
            .filter(|quad| quad.semantic_id.0 == id)
            .copied();
        SceneBundle::from_tables(
            1,
            0,
            scene.viewport(),
            [0.0; 4],
            SceneTables {
                reliefs: scene.reliefs().to_vec(),
                ..SceneTables::default()
            },
            quads,
            SceneLimits::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_level_map_changes_no_byte() {
        let scene = relief_scene(192, 128).unwrap();
        let bent = picture(&scene);
        let level = picture(&leveled(&scene).unwrap());
        let none = with_quads(&scene, |quad| Quad {
            relief: None,
            ..quad
        });
        let none = picture(&none.unwrap());
        assert_eq!(level.rgba8, none.rgba8);
        assert_ne!(bent.rgba8, none.rgba8);
        // Relief moves nothing: the picking planes stay.
        assert_eq!(bent.semantic_ids, none.semantic_ids);
        assert_eq!(bent.coverage, none.coverage);
        assert_eq!(bent.depth, none.depth);
    }

    #[test]
    fn a_mirrored_wall_lit_from_the_left_is_a_plain_one_lit_from_the_right() {
        let way = |right: f32| [[[right, 0.25, 0.5, 1.0]; 3]; 4];
        let with = |uvs: Option<[[f32; 2]; 4]>, right| {
            let scene = with_quads(&alone(1), |quad| Quad {
                uvs: uvs.unwrap_or(quad.uvs),
                ..quad
            });
            with_reliefs(&scene.unwrap(), |relief| QuadRelief {
                ways: way(right),
                ..relief
            })
            .map(|scene| picture(&scene).rgba8)
            .unwrap()
        };
        let mirror = Some([[1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [1.0, 1.0]]);
        let row = |pixels: &[u8], y: usize| {
            let start = (y * 192 + 8) * 4;
            pixels[start..start + 32 * 4]
                .chunks_exact(4)
                .map(<[u8]>::to_vec)
                .collect::<Vec<_>>()
        };
        // The picture's left is the mirrored art's right.
        let plain = with(None, 1.0);
        let mirrored = with(mirror, 1.0);
        for y in 8..40 {
            let mut flipped = row(&mirrored, y);
            flipped.reverse();
            assert_eq!(flipped, row(&plain, y), "row {y}");
        }
        assert_ne!(with(None, -1.0), plain);
    }

    #[test]
    fn maps_are_loaded_counted_and_checked_as_textures_are() {
        let scene = relief_scene(192, 128).unwrap();
        let frame = picture(&scene);
        assert_eq!(frame.metrics.resource_requests, 2);
        assert_eq!(frame.metrics.uploaded_bytes, (32 * 16 + 48 * 24) * 4);
        assert_eq!(
            frame.metrics.vertex_allocation_bytes,
            10 * 6 * (VERTEX_BYTES + LIGHT_VERTEX_BYTES) + 9 * 6 * RELIEF_VERTEX_BYTES
        );
        let spot = Particle {
            center: [60, 60],
            half: [60, 60],
            turn: Particle::UPRIGHT,
            color: [255; 4],
            shine: 0,
            shape: ParticleShape::Spot,
        };
        let run = ParticleRun {
            quads: 1,
            count: 1,
            texture: None,
        };
        let with = scene
            .clone()
            .with_particles(vec![spot], vec![run], SceneLimits::default());
        assert_eq!(
            picture(&with.unwrap()).metrics.vertex_allocation_bytes,
            frame.metrics.vertex_allocation_bytes + PARTICLE_BYTES
        );
        let unlit = picture(&alone(1));
        assert_eq!(
            unlit.metrics.vertex_allocation_bytes,
            6 * (VERTEX_BYTES + LIGHT_VERTEX_BYTES + RELIEF_VERTEX_BYTES)
        );

        let without = Arc::new(FakeResourceProvider::default());
        without.insert(RELIEF_ART_ID, 1, relief_art()).unwrap();
        assert!(matches!(render(&scene, without), Err(Error::Resource(_))));
        let outside = |origin| {
            let scene = with_reliefs(&alone(1), |relief| QuadRelief { origin, ..relief });
            render(&scene.unwrap(), relief_provider().unwrap())
        };
        assert!(outside([32, 8]).is_ok());
        for origin in [[33, 8], [32, 9], [8_191, 0]] {
            assert!(
                matches!(outside(origin), Err(Error::Resource(message)) if message.contains("Frame"))
            );
        }
    }

    const BALL: u32 = 32;

    /// How far outside the ball a texel's middle is, and the way there.
    fn from_ball(x: u32, y: u32) -> (f32, [f32; 2]) {
        #[allow(clippy::cast_precision_loss)]
        let [across, down] = [x, y].map(|at| at as f32 + 0.5 - 16.0);
        let far = across.hypot(down).max(0.01);
        (far - 11.0, [across / far, down / far])
    }

    /// A ball's normals as another tool draws them. Its outline is hard, or
    /// soft over 3 texels, whose normals are those of the ball's rim.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn ball(soft: bool) -> (Vec<u8>, Vec<u8>) {
        let (mut art, mut normals) = (Vec::new(), Vec::new());
        for y in 0..BALL {
            for x in 0..BALL {
                let (outside, [across, down]) = from_ball(x, y);
                let alpha = if soft {
                    ((1.5 - outside) / 3.0).clamp(0.0, 1.0)
                } else {
                    f32::from(u8::from(outside <= 0.0))
                };
                let lean = ((outside + 11.0) / 11.0).min(1.0);
                let normal = [across * lean, -down * lean, (1.0 - lean * lean).sqrt()];
                let alpha = (alpha * 255.0).round() as u8;
                art.push([200, 200, 200, alpha]);
                normals.extend(normal.map(|part| (part * 127.5 + 127.5) as u8));
                normals.push(alpha);
            }
        }
        (envelope(BALL, BALL, art), normals)
    }

    /// Away from the lamp, art drawn larger gets darker up to its outline.
    #[test]
    fn the_shadow_side_has_no_light_rim() {
        for soft in [false, true] {
            let (art, normals) = ball(soft);
            let map = relief_from_normals(&normals, BALL, BALL, NormalRelief::default())
                .unwrap()
                .envelope();
            // From the left, from the upper left and from the viewer.
            for lamp in [[-1.0, 0.0, 0.25], [-1.0, 1.0, 0.25], [0.0, 0.0, 1.0]] {
                let base = relief_scene(192, 128).unwrap();
                let quad = Quad {
                    resource_id: ResourceId(1),
                    resource_digest: digest_of(&art),
                    frame: None,
                    positions: [[0.0, 0.0], [192.0, 0.0], [192.0, 192.0], [0.0, 192.0]],
                    sampling: Sampling::Linear,
                    ..base.quads()[0]
                };
                let relief = QuadRelief {
                    resource_id: ResourceId(2),
                    resource_digest: digest_of(&map),
                    origin: [0; 2],
                    ways: [[[lamp[0], lamp[1], lamp[2], 1.0]; 3]; 4],
                    ..base.reliefs()[0]
                };
                let viewport = Viewport {
                    width: 192,
                    height: 192,
                    scale_milli: 1_000,
                };
                let tables = SceneTables {
                    reliefs: vec![relief],
                    ..SceneTables::default()
                };
                let black = [0.0, 0.0, 0.0, 1.0];
                let limits = SceneLimits::default();
                let scene = SceneBundle::from_tables(1, 0, viewport, black, tables, [quad], limits);
                let resources = Arc::new(FakeResourceProvider::default());
                resources.insert(ResourceId(1), 1, art.clone()).unwrap();
                resources.insert(ResourceId(2), 1, map.clone()).unwrap();
                let frame = render(&scene.unwrap(), resources).unwrap();
                // Rays from the middle, up to 45 degrees around the way away
                // from the lamp, or all around for one in front.
                for step in 0..64_u8 {
                    let angle = f32::from(step) * std::f32::consts::TAU / 64.0;
                    let way = [angle.cos(), -angle.sin()];
                    let toward = (way[0] * lamp[0] + way[1] * lamp[1]) / lamp[0].hypot(lamp[1]);
                    // Not a number for the lamp in front.
                    if toward > -0.7 {
                        continue;
                    }
                    let mut darkest = u8::MAX;
                    for far in 0..96_u8 {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let [x, y] =
                            [way[0], -way[1]].map(|part| (96.0 + part * f32::from(far)) as usize);
                        let red = frame.rgba8[(y * 192 + x) * 4];
                        assert!(
                            red <= darkest.saturating_add(2),
                            "soft {soft}, lamp {lamp:?}, angle {angle}, {far} out: {red} after {darkest}"
                        );
                        darkest = darkest.min(red);
                    }
                }
            }
        }
    }
}
