// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The corpus world with art over several tiles.

use crate::world::{GRASS, PILLAR, SAND, STONE, compiled};
use crate::world_texture;
use tilewright_render_world::{
    Anchor, Camera, ContactShadow, GlowEffect, Projection, RetainedWorld, WorldObject, WorldView,
};
use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId};

/// Blocks three tiles long and a glowing one of 2 × 2, with pillars before,
/// behind and beside their rear tiles, a low one with pillars on it, and a
/// picture of 3 × 2 tiles as ground on a slope.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn large_art_world_scene(
    width: u32,
    height: u32,
) -> Result<SceneBundle, tilewright_scene::Error> {
    compiled(&large_art_world_view(width, height))
}

pub(crate) fn large_art_world_view(width: u32, height: u32) -> WorldView {
    let object = |id, tile, rank, anchor, texture| {
        WorldObject::new(SemanticId(id), tile, rank, anchor, world_texture(texture))
    };
    let pillar = |id, tile| object(id, tile, 4, Anchor::Standing, PILLAR);
    let block = |id, tile, footprint: [u16; 2], scale| WorldObject {
        footprint,
        scale,
        ..object(id, tile, 3, Anchor::Standing, STONE)
    };
    let lawn = (0..8).flat_map(|y| (0..8).map(move |x| [x, y]));
    let mut objects: Vec<_> = (1..)
        .zip(lawn)
        .map(|(id, tile)| object(id, tile, 0, Anchor::Ground, GRASS))
        .collect();
    objects.extend([
        WorldObject {
            footprint: [3, 2],
            ..object(100, [4, 4], 1, Anchor::Ground, SAND)
        },
        WorldObject {
            offset_px: [-24.0, 0.0],
            ..block(101, [1, 1], [3, 1], [2.0, 1.5])
        },
        WorldObject {
            offset_px: [24.0, 0.0],
            rotation_degrees: 10.0,
            ..block(102, [0, 3], [1, 3], [2.0, 1.5])
        },
        WorldObject {
            contact: Some(ContactShadow {
                radius: 1.0,
                strength: 0.75,
            }),
            glow: Some(GlowEffect {
                color: [1.0, 0.75, 0.25, 0.5],
                radius_px: 6.0,
                pulse_millis: 0,
            }),
            ..block(103, [5, 1], [2, 2], [2.0, 2.0])
        },
        WorldObject {
            underfoot: true,
            offset_px: [12.0, 0.0],
            ..block(104, [3, 5], [1, 2], [1.5, 0.75])
        },
        pillar(110, [1, 2]),
        pillar(111, [2, 0]),
        pillar(112, [1, 3]),
        pillar(113, [5, 3]),
        pillar(114, [3, 5]),
        pillar(115, [4, 4]),
        pillar(116, [6, 5]),
    ]);
    let camera = Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center: [3.5, 3.0],
        zoom: 1.0,
        width,
        height,
        sampling: Sampling::Nearest,
    };
    WorldView {
        revision: 1,
        clear_color: [0.05, 0.05, 0.08, 1.0],
        ground_layer_ranks: 2,
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
mod tests {
    use crate::world::GRASS;
    use crate::{
        FakeResourceProvider, ReferenceRenderer, offscreen_target, texture_envelope,
        world_provider, world_texture,
    };
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_world::{
        Anchor, Camera, ContactShadow, CornerRule, GlowEffect, HeightField, Projection,
        RetainedWorld, TextureRef, WorldObject, WorldView, compile,
    };
    use tilewright_scene::{ResourceId, Sampling, SceneLimits, SemanticId};

    const ART: u32 = 900;
    const BODY: u32 = 901;
    const ZOOMS: [f32; 6] = [1.0, 1.5, 2.0, 3.0, 0.8, 1.3];

    fn render(view: &WorldView, resources: &Arc<FakeResourceProvider>) -> FrameOutput {
        let scene = compile(view, SceneLimits::default()).unwrap();
        ReferenceRenderer::new(offscreen_target(view.camera.width, view.camera.height))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: resources.clone(),
            })
            .unwrap()
    }

    fn picture(
        resources: &Arc<FakeResourceProvider>,
        id: u32,
        [width, height]: [u32; 2],
        pixel: impl Fn(u32, u32) -> [u8; 4],
    ) -> TextureRef {
        let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        let pixels: Vec<_> = places.map(|(x, y)| pixel(x, y)).collect();
        let (bytes, digest) = texture_envelope(width, height, &pixels);
        let id = ResourceId(id.into());
        resources.insert(id, 1, bytes).unwrap();
        TextureRef {
            id,
            revision: 1,
            digest,
            width,
            height,
        }
    }

    fn empty(zoom: f32, center: [f64; 2]) -> WorldView {
        let camera = Camera {
            projection: Projection::Isometric {
                tile_width: 48,
                tile_height: 24,
            },
            center,
            zoom,
            width: 420,
            height: 360,
            sampling: Sampling::Nearest,
        };
        WorldView {
            revision: 1,
            clear_color: [1.0, 0.0, 1.0, 1.0],
            ground_layer_ranks: 2,
            ..RetainedWorld::new(camera, SceneLimits::default()).view()
        }
    }

    /// Every pixel its own colour, with a soft rim.
    fn soft(resources: &Arc<FakeResourceProvider>, size: [u32; 2]) -> TextureRef {
        picture(resources, ART, size, |x, y| {
            let edge = x.min(size[0] - 1 - x).min(y).min(size[1] - 1 - y);
            let alpha = (edge * 40).min(255) as u8;
            [
                (x * 5 % 256) as u8,
                (y * 7 % 256) as u8,
                ((x + y) % 7 * 30) as u8,
                alpha,
            ]
        })
    }

    #[test]
    fn strips_look_like_one_picture() {
        let resources = world_provider().unwrap();
        let texture = soft(&resources, [150, 110]);
        let whole = WorldObject {
            tile: [2, 2],
            ..WorldObject::new(SemanticId(ART), [2, 2], 3, Anchor::Standing, texture)
        };
        let changes: [fn(&mut WorldObject); 6] = [
            |_| {},
            |art| art.offset_px = [7.3, -4.6],
            |art| art.scale = [1.3, 0.8],
            |art| art.rotation_degrees = 25.0,
            |art| {
                art.animation.frames[0].pivot = Some([60.5, 97.25]);
                art.show_through = 0.5;
            },
            |art| {
                art.alpha = 0.6;
                art.glow = Some(GlowEffect {
                    color: [1.0, 0.8, 0.2, 0.7],
                    radius_px: 9.0,
                    pulse_millis: 0,
                });
            },
        ];
        for (case, change) in changes.into_iter().enumerate() {
            for zoom in ZOOMS {
                for center in [[2.0, 1.6], [2.237, 1.511]] {
                    for (footprint, underfoot) in [
                        ([3, 1], false),
                        ([1, 3], false),
                        ([2, 3], false),
                        ([2, 2], true),
                    ] {
                        let mut art = whole.clone();
                        change(&mut art);
                        let mut view = empty(zoom, center);
                        view.objects = vec![art.clone()];
                        let expected = render(&view, &resources);
                        art.underfoot = underfoot;
                        art.footprint = footprint;
                        art.tile = footprint.map(|side: u16| 3 - i64::from(side));
                        view.objects = vec![art];
                        let quads = compile(&view, SceneLimits::default())
                            .unwrap()
                            .quads()
                            .len();
                        assert!(quads > 2);
                        let actual = render(&view, &resources);
                        let like = |at: usize, other: usize| {
                            let [a, b] = [(&actual, at), (&expected, other)].map(|(frame, at)| {
                                (frame.semantic_ids[at], &frame.rgba8[at * 4..][..4])
                            });
                            // Halos and turned art are worked out from other corners.
                            a.0 == b.0 && a.1.iter().zip(b.1).all(|(a, b)| a.abs_diff(*b) <= 1)
                        };
                        let off: Vec<_> = (0..420 * 360).filter(|at| !like(*at, *at)).collect();
                        let what = format!("{case} {zoom} {center:?} {footprint:?}: {}", off.len());
                        // Where the edge of a texel runs through the middle of
                        // pixels, rounding gives whole art now the one, now the
                        // other. The strips always take the later.
                        assert!(off.is_empty() || case > 0 || zoom.fract() != 0.0, "{what}");
                        assert!(off.len() < 420 * 360 / 50, "{what}");
                        if case == 3 {
                            // Turned texels: a few pixels on their edges.
                            assert!(off.len() < 100, "{what}");
                            continue;
                        }
                        for at in off {
                            let near = [
                                at - 421,
                                at - 420,
                                at - 419,
                                at - 1,
                                at + 1,
                                at + 419,
                                at + 420,
                                at + 421,
                            ];
                            assert!(
                                near.into_iter().any(|near| like(at, near)),
                                "{what}, at {at}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_contact_shadow_stays_one_spot() {
        let resources = world_provider().unwrap();
        let clear = picture(&resources, ART, [90, 90], |_, _| [0; 4]);
        for zoom in ZOOMS {
            let mut view = empty(zoom, [2.0, 2.0]);
            let shadow = |footprint: [u16; 2], tile, texture| WorldObject {
                footprint,
                contact: Some(ContactShadow {
                    radius: 1.0,
                    strength: 0.8,
                }),
                ..WorldObject::new(SemanticId(ART), tile, 3, Anchor::Standing, texture)
            };
            view.objects = vec![shadow([2, 2], [1, 1], clear)];
            let strips = render(&view, &resources);
            // From the middle out it only gets lighter, the same to both sides.
            let row = 180_usize;
            let red = |x: usize| strips.rgba8[(row * 420 + x) * 4];
            let middle = 210;
            assert!(red(middle) < 80, "{zoom}");
            for x in middle..400 {
                assert!(red(x) <= red(x + 1), "{zoom} {x}");
                assert!(red(x).abs_diff(red(2 * middle - 1 - x)) <= 2, "{zoom} {x}");
            }
        }
    }

    #[test]
    fn who_is_in_front_shows() {
        let resources = world_provider().unwrap();
        for (footprint, aside) in [([3, 1], -24.0), ([1, 3], 24.0), ([2, 2], 0.0)] {
            let [a, b] = footprint.map(u32::from);
            let size = [24 * (a + b), 12 * (a + b) + 30];
            let block = picture(&resources, ART, size, |x, y| {
                // The outline of a box 30 high over the footprint.
                let across = f64::from(x) + 0.5 - f64::from(24 * b);
                let down = f64::from(y) + 0.5;
                let back = across.abs() / 2.0;
                let front = f64::from(12 * (a + b))
                    - ((across - f64::from(24 * a) + f64::from(24 * b)).abs()) / 2.0
                    + 30.0;
                if down >= back && down <= front {
                    [90, 90, 200, 255]
                } else {
                    [0; 4]
                }
            });
            let body = picture(&resources, BODY, [16, 40], |_, _| [200, 60, 40, 255]);
            for zoom in [1.0, 2.0, 1.5] {
                for x in -1..=3 {
                    for y in -1..=3 {
                        let [w, h] = footprint.map(i64::from);
                        if (0..w).contains(&x) && (0..h).contains(&y) {
                            continue;
                        }
                        // Beside it, one in front of one of its two sides, or behind.
                        let front = (x >= w && y > -1) || (y >= h && x > -1);
                        let mut view = empty(zoom, [1.5, 1.0]);
                        let art = WorldObject {
                            footprint,
                            offset_px: [aside, 0.0],
                            ..WorldObject::new(SemanticId(ART), [0, 0], 3, Anchor::Standing, block)
                        };
                        let person =
                            WorldObject::new(SemanticId(BODY), [x, y], 3, Anchor::Standing, body);
                        view.objects = vec![person.clone()];
                        let alone = render(&view, &resources);
                        view.objects = vec![art.clone()];
                        let only = render(&view, &resources);
                        view.objects = vec![art, person];
                        let both = render(&view, &resources);
                        for at in 0..both.semantic_ids.len() {
                            if alone.semantic_ids[at] == BODY && only.semantic_ids[at] == ART {
                                let expected = if front { BODY } else { ART };
                                assert_eq!(
                                    both.semantic_ids[at],
                                    expected,
                                    "{footprint:?} {zoom} {x} {y}: {} {}",
                                    at % 420,
                                    at / 420
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn large_ground_shows_all_its_art_under_everybody() {
        let resources = world_provider().unwrap();
        // The outline of 4 × 3 tiles in steps of two pixels, as pixel art has.
        let floor = picture(&resources, ART, [168, 84], |x, y| {
            let (x, y) = (f64::from(x / 2) + 0.5, f64::from(y) + 0.5);
            let inside = (x - 36.0).abs() <= y && y <= 84.0 - (x - 48.0).abs();
            if inside {
                [(x as u8) * 2, y as u8 * 3, 60, 255]
            } else {
                [0; 4]
            }
        });
        let body = picture(&resources, BODY, [16, 40], |_, _| [200, 60, 40, 255]);
        let ground = WorldObject {
            footprint: [4, 3],
            ..WorldObject::new(SemanticId(ART), [0, 0], 0, Anchor::Ground, floor)
        };
        for zoom in ZOOMS {
            for center in [[2.0, 1.5], [2.21, 1.37]] {
                let mut view = empty(zoom, center);
                // On the front corner of the outline, not under its middle.
                let mut ground = ground.clone();
                ground.animation.frames[0].pivot = Some([96.0, 84.0]);
                view.objects = vec![ground.clone()];
                let flat = render(&view, &resources);
                // The same picture, standing on the front tile.
                let mut upright = ground.clone();
                (upright.anchor, upright.footprint, upright.tile) =
                    (Anchor::Standing, [1, 1], [3, 2]);
                view.objects = vec![upright];
                let whole = render(&view, &resources);
                let count = |frame: &FrameOutput| {
                    frame.semantic_ids.iter().filter(|id| **id == ART).count()
                };
                assert!(count(&flat).abs_diff(count(&whole)) * 50 < count(&whole));
                // No hole within: each row and column runs on.
                holes(&flat, &format!("{zoom} {center:?}"));
                for tile in [[0, 0], [2, 1], [3, 2], [0, 2], [3, 0]] {
                    let person =
                        WorldObject::new(SemanticId(BODY), tile, 3, Anchor::Standing, body);
                    // Lawn covers what floor does: at some zooms the last pixels
                    // of the feet.
                    let lawn = (-1..5).flat_map(|y| (-1..6).map(move |x| [x, y]));
                    let lawn = (1..).zip(lawn).map(|(id, tile)| {
                        let grass = world_texture(GRASS);
                        WorldObject::new(SemanticId(id), tile, 0, Anchor::Ground, grass)
                    });
                    view.objects = lawn.chain([person]).collect();
                    let alone = render(&view, &resources);
                    let mut floor = ground.clone();
                    floor.layer_rank = 1;
                    view.objects.push(floor);
                    let both = render(&view, &resources);
                    let bodies = |frame: &FrameOutput| {
                        frame
                            .semantic_ids
                            .iter()
                            .map(|id| *id == BODY)
                            .collect::<Vec<_>>()
                    };
                    // At some zooms, the floor in front takes the lowest row of
                    // art pixels up to two of them from the front corner.
                    let (alone, both) = (bodies(&alone), bodies(&both));
                    let lost: Vec<_> = (0..alone.len())
                        .filter(|at| alone[*at] != both[*at])
                        .collect();
                    let pixel = zoom.max(1.0).ceil() as usize;
                    if let (Some(first), Some(last)) = (lost.first(), lost.last()) {
                        let body = |row: usize| alone[row * 420..][..420].contains(&true);
                        assert!(!body(last / 420 + pixel), "{zoom} {tile:?}");
                        assert!(last / 420 - first / 420 < pixel, "{zoom} {tile:?}");
                        assert!(
                            lost.len() <= 4 * pixel * pixel,
                            "{zoom} {tile:?}: {}",
                            lost.len()
                        );
                    }
                }
                // On slopes too.
                view.objects = vec![ground];
                view.stretch.linked_corners = true;
                view.stretch.rule = CornerRule::Max;
                view.stretch.cliff_threshold = Some(12);
                view.heights = HeightField {
                    origin: [0, 0],
                    width: 4,
                    height: 3,
                    heights: (0..12).map(|at| Some(at % 4 * 6 + at / 4 * 3)).collect(),
                };
                holes(
                    &render(&view, &resources),
                    &format!("bent {zoom} {center:?}"),
                );
            }
        }
    }

    /// No crack or hole: a pixel without art with art close to all sides.
    fn holes(frame: &FrameOutput, case: &str) {
        let art = |x: usize, y: usize| frame.semantic_ids[y * 420 + x] == ART;
        for y in 2..358 {
            for x in 2..418 {
                let beside = |[a, b]: [i64; 2]| {
                    (1..=2).any(|far| {
                        let at = |from: usize, way: i64| {
                            usize::try_from(i64::try_from(from).unwrap() + way * far).unwrap()
                        };
                        art(at(x, a), at(y, b))
                    })
                };
                let around = [[-1, 0], [1, 0], [0, -1], [0, 1]];
                let hole = !art(x, y) && around.into_iter().all(beside);
                assert!(!hole, "{case}: {x} {y}");
            }
        }
    }
}
