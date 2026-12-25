// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Figures put together from layers, in isometric worlds: over several tiles
//! and under floors they look like the uncut picture and like their layers
//! drawn one over the other. Frames lie side by side in one sheet, with their
//! pivots at the feet, and the art has double detail, as strips of figures do.

use crate::world::{GRASS, PILLAR};
use crate::{
    FakeResourceProvider, ReferenceRenderer, offscreen_target, texture_envelope, world_provider,
    world_texture,
};
use std::sync::Arc;
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::{
    Dye, DyeMaterial, Figure, FigureLayer, FigurePart, Outline, Texels, compose_figure,
};
use tilewright_render_world::{
    Anchor, Animation, AnimationFrame, AnimationMode, Camera, GlowEffect, HeightField, Level,
    Projection, RetainedWorld, TextureRef, WorldObject, WorldUpdate, WorldView, compile,
};
use tilewright_scene::{ResourceId, Sampling, SceneLimits, SemanticId, TextureRect};

const FIGURE: SemanticId = SemanticId(900);
const FIRST_TEXTURE: u32 = 900;
const SIDE: u32 = 420;
const FRAMES: u32 = 2;
const MILLIS: u32 = 100;
const ALL: [u32; 3] = [0, 1, 2];
const PIXELS: usize = (SIDE * SIDE) as usize;
const ZOOMS: [f32; 5] = [1.0, 2.0, 3.0, 1.5, 0.8];
const ART_ON_FOUR_TILES: [u32; 2] = [280, 200];
const ART_ON_ONE_TILE: [u32; 2] = [88, 190];

struct Sheet([u32; 2], Vec<u8>);

impl Texels for Sheet {
    fn width(&self) -> u32 {
        self.0[0]
    }

    fn height(&self) -> u32 {
        self.0[1]
    }

    fn pixels(&self) -> &[u8] {
        &self.1
    }
}

/// The colour and guide sheet of a layer: an ellipse for each frame, which
/// moves from the one to the other, and nearly every texel another colour. The
/// last layer is the smallest.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn sheets(size: [u32; 2], layer: u32, soft: bool) -> [Sheet; 2] {
    let [width, height] = size;
    let mut texels = [Vec::new(), Vec::new()];
    for y in 0..height {
        for x in 0..width * FRAMES {
            let (frame, x) = (x / width, x % width);
            let [across, down] = [(x, width), (y, height)]
                .map(|(at, side)| (f64::from(at) + 0.5) / f64::from(side) * 2.0 - 1.0);
            let small = f64::from(layer);
            let middle = small * 0.12 + f64::from(frame) * 0.06;
            let far = (across - middle).hypot(down) / (0.94 - 0.22 * small);
            let inside = (1.0 - far) * f64::from(width) / 4.0;
            let alpha = if soft {
                (inside * 255.0).clamp(0.0, 255.0) as u8
            } else {
                u8::from(inside > 0.0) * 255
            };
            texels[0].extend([
                (x * 7 % 256) as u8,
                (y * 5 % 256) as u8,
                ((x + y * 3 + layer * 90) % 256) as u8,
                alpha,
            ]);
            texels[1].extend([(x / 9 % 3) as u8, 128, 0, 255]);
        }
    }
    texels.map(|texels| Sheet([width * FRAMES, height], texels))
}

/// How a figure is made.
#[derive(Clone, Copy)]
struct Look {
    size: [u32; 2],
    soft: bool,
    outline: Option<Outline>,
}

/// The figure of some of the layers, stored as a texture of its own.
fn composed(
    resources: &Arc<FakeResourceProvider>,
    id: u32,
    look: Look,
    layers: &[u32],
) -> TextureRef {
    let art: Vec<_> = layers
        .iter()
        .map(|layer| sheets(look.size, *layer, look.soft))
        .collect();
    let parts = [0, 1].map(|frame| {
        Some(FigurePart {
            source: [frame * look.size[0], 0],
            size: look.size,
            at: [0, 0],
        })
    });
    let dye = |color, material| {
        Some(Dye {
            color,
            material,
            level: Dye::LEVEL,
        })
    };
    let layers: Vec<_> = (0_i16..)
        .zip(&art)
        .map(|(lift, [color, guide])| FigureLayer {
            color,
            guide: Some(guide),
            lift,
            dyes: [
                dye([170, 32, 36], DyeMaterial::Cloth),
                dye([38, 62, 150], DyeMaterial::Metal),
                None,
                None,
            ],
            parts: &parts,
        })
        .collect();
    let figure = compose_figure(&Figure {
        frame: look.size,
        frames: FRAMES,
        layers: &layers,
        outline: look.outline,
    })
    .unwrap();
    let [width, height] = [figure.width(), figure.height()];
    let texels: Vec<[u8; 4]> = figure.pixels().as_chunks().0.to_vec();
    let (bytes, digest) = texture_envelope(width, height, &texels);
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

/// A figure on one tile, as the browser package's library hands out a strip:
/// half as large as its art, and with its feet off the middle of its box.
#[allow(clippy::cast_precision_loss)]
fn standing(texture: TextureRef, tile: [i64; 2]) -> WorldObject {
    let [width, height] = [texture.width / FRAMES, texture.height];
    let frame = |index| AnimationFrame {
        pivot: Some([width as f32 / 2.0 - 3.5, height as f32 - 9.0]),
        ..AnimationFrame::part(
            texture,
            TextureRect {
                x: index * width,
                y: 0,
                width,
                height,
            },
            MILLIS,
        )
    };
    WorldObject {
        scale: [0.5, 0.5],
        animation: Animation {
            mode: AnimationMode::Loop,
            frames: (0..FRAMES).map(frame).collect(),
            ..Animation::still(texture)
        },
        ..WorldObject::new(FIGURE, tile, 3, Anchor::Standing, texture)
    }
}

fn camera(zoom: f32, center: [f64; 2], sampling: Sampling) -> Camera {
    Camera {
        projection: Projection::Isometric {
            tile_width: 48,
            tile_height: 24,
        },
        center,
        zoom,
        width: SIDE,
        height: SIDE,
        sampling,
    }
}

/// Floors of level 1, 50 pixels up, on `tiles`.
fn world(camera: Camera, tiles: &[[i64; 2]]) -> WorldView {
    let mut view = RetainedWorld::new(camera, SceneLimits::default()).view();
    view.revision = 1;
    view.clear_color = [1.0, 0.0, 1.0, 1.0];
    view.ground_layer_ranks = 2;
    view.cut_at_floors = true;
    let level = Level {
        elevation: 50,
        heights: HeightField::empty(),
    };
    view.levels.insert(1, Arc::new(level));
    let texture = world_texture(GRASS);
    view.objects = (1..)
        .zip(tiles)
        .map(|(id, tile)| WorldObject {
            level: 1,
            ..WorldObject::new(SemanticId(id), *tile, 1, Anchor::Ground, texture)
        })
        .collect();
    view
}

fn render(view: &WorldView, resources: &Arc<FakeResourceProvider>) -> FrameOutput {
    let scene = compile(view, SceneLimits::default()).unwrap();
    ReferenceRenderer::new(offscreen_target(SIDE, SIDE))
        .unwrap()
        .render(RenderRequest {
            scene: &scene,
            resources: resources.clone(),
        })
        .unwrap()
}

fn pixel(frame: &FrameOutput, at: usize) -> [u8; 4] {
    frame.rgba8[at * 4..][..4].try_into().unwrap()
}

/// How far the colours of two pixels lie apart, in the channel that differs most.
fn apart(one: [u8; 4], other: [u8; 4]) -> u8 {
    let channels = one.into_iter().zip(other);
    channels.map(|(a, b)| a.abs_diff(b)).max().unwrap()
}

/// Where a figure of one tile stands, and where one of several has its front.
const FRONT: [i64; 2] = [3, 3];

fn on_tiles(figure: &WorldObject, footprint: [u16; 2]) -> WorldObject {
    let tile = |axis: usize| FRONT[axis] + 1 - i64::from(footprint[axis]);
    WorldObject {
        footprint,
        tile: [tile(0), tile(1)],
        ..figure.clone()
    }
}

/// Floors over the figure and behind and beside it.
fn hall() -> Vec<[i64; 2]> {
    let tiles = (-1..8).flat_map(|y| (-1..8).map(move |x| [x, y]));
    tiles.filter(|[x, y]| x + y <= 6).collect()
}

#[test]
fn a_figure_over_several_tiles_looks_like_one_picture() {
    let resources = world_provider().unwrap();
    let look = Look {
        size: ART_ON_FOUR_TILES,
        soft: true,
        outline: Some(Outline::Shade(165)),
    };
    let plain = standing(composed(&resources, FIRST_TEXTURE, look, &ALL), FRONT);
    let shining = WorldObject {
        glow: Some(GlowEffect {
            color: [1.0, 0.8, 0.2, 0.7],
            radius_px: 8.0,
            pulse_millis: 0,
        }),
        alpha: 0.7,
        ..plain.clone()
    };
    for (whole, shines) in [(plain, false), (shining, true)] {
        for zoom in ZOOMS {
            // The edges of a halo's texels run through the middle of pixels
            // there, and rounding gives whole art now the one, now the other.
            if shines && zoom > 2.0 {
                continue;
            }
            for sampling in [Sampling::Nearest, Sampling::Linear] {
                for clock in [0, MILLIS] {
                    let mut view = world(camera(zoom, [3.237, 2.511], sampling), &[]);
                    view.clock_millis = clock.into();
                    view.objects = vec![whole.clone()];
                    let expected = render(&view, &resources);
                    for footprint in [[3, 1], [1, 3], [2, 2]] {
                        view.objects = vec![on_tiles(&whole, footprint)];
                        let parts = compile(&view, SceneLimits::default()).unwrap();
                        assert!(parts.quads().len() > 3, "in one part");
                        let actual = render(&view, &resources);
                        let what = format!("{shines} {zoom} {sampling:?} {clock} {footprint:?}");
                        let ids = expected.semantic_ids.iter().zip(&actual.semantic_ids);
                        let other = ids.filter(|(a, b)| a != b).count();
                        let most = (0..PIXELS)
                            .map(|at| apart(pixel(&expected, at), pixel(&actual, at)))
                            .max();
                        // Parts take their texels 1/128 of a pixel further on, which
                        // only smooth sampling shows, and only between texels as
                        // different as these.
                        let allowed = match sampling {
                            Sampling::Nearest => (1, 0),
                            Sampling::Linear => (10, PIXELS / 400),
                        };
                        assert!(most <= Some(allowed.0), "{what}: by {most:?}");
                        assert!(other <= allowed.1, "{what}: {other} picked otherwise");
                    }
                }
            }
        }
    }
}

#[test]
fn a_figure_under_a_floor_is_the_uncut_one_below_its_edge() {
    let resources = world_provider().unwrap();
    for (size, footprint) in [
        (ART_ON_ONE_TILE, [1, 1]),
        (ART_ON_FOUR_TILES, [1, 1]),
        (ART_ON_FOUR_TILES, [2, 2]),
        (ART_ON_FOUR_TILES, [3, 1]),
    ] {
        let look = Look {
            size,
            soft: true,
            outline: Some(Outline::Color([16, 12, 20, 255])),
        };
        let texture = composed(&resources, FIRST_TEXTURE + size[0], look, &ALL);
        let figure = on_tiles(&standing(texture, FRONT), footprint);
        for zoom in ZOOMS {
            for clock in [0, MILLIS] {
                let mut view = world(camera(zoom, [3.3, 2.9], Sampling::Nearest), &hall());
                view.clock_millis = clock.into();
                let what = format!("{size:?} on {footprint:?}, {zoom}, {clock}");
                let floors = render(&view, &resources);
                view.objects.push(figure.clone());
                let both = render(&view, &resources);
                view.objects = vec![standing(texture, FRONT)];
                let alone = render(&view, &resources);
                let side = SIDE as usize;
                let (mut shown, mut hidden) = (0, 0);
                for x in 0..side {
                    let column = (0..side).map(|y| y * side + x);
                    let edge = column.clone().rfind(|at| floors.semantic_ids[*at] != 0);
                    for at in column {
                        // Under the edge the figure, and above it none of it.
                        let expected = if edge.is_none_or(|edge| at > edge) {
                            shown += usize::from(alone.semantic_ids[at] != 0);
                            &alone
                        } else {
                            hidden += usize::from(alone.semantic_ids[at] != 0);
                            &floors
                        };
                        assert_eq!(
                            (both.semantic_ids[at], pixel(&both, at)),
                            (expected.semantic_ids[at], pixel(expected, at)),
                            "{what}: {:?}",
                            [x, at / side]
                        );
                    }
                }
                assert!(shown > 500 && hidden > 500, "{what}: {shown}, {hidden}");
            }
        }
    }
}

#[test]
fn a_figure_looks_like_its_layers_one_over_the_other() {
    let resources = world_provider().unwrap();
    let look = Look {
        size: ART_ON_FOUR_TILES,
        soft: false,
        outline: None,
    };
    let together = standing(composed(&resources, FIRST_TEXTURE, look, &ALL), FRONT);
    let layers = ALL.map(|layer| WorldObject {
        semantic_id: SemanticId(FIGURE.0 + layer),
        sub_layer: i16::try_from(layer).unwrap(),
        ..standing(
            composed(&resources, FIRST_TEXTURE + 1 + layer, look, &[layer]),
            FRONT,
        )
    });
    let body = world_texture(PILLAR);
    // Somebody behind it, beside it and in front. None is as near as the front of
    // the figure: there `sub_layer` says who is in front, and only one of the
    // layers has 0.
    let others = [[1, 2], [4, 1], [3, 4]];
    for tiles in [vec![], hall(), vec![[2, 3], [3, 2]]] {
        for zoom in ZOOMS {
            for footprint in [[1, 1], [2, 2], [3, 1]] {
                let mut view = world(camera(zoom, [3.3, 2.9], Sampling::Nearest), &tiles);
                view.objects.extend((800..).zip(others).map(|(id, tile)| {
                    WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, body)
                }));
                let mut apart = view.clone();
                view.objects.push(on_tiles(&together, footprint));
                let of_figure = layers.iter().map(|layer| on_tiles(layer, footprint));
                apart.objects.extend(of_figure);
                let [one, three] = [&view, &apart].map(|view| render(view, &resources));
                let what = format!("{} floors, {zoom}, {footprint:?}", tiles.len());
                for at in 0..PIXELS {
                    let place = [at % SIDE as usize, at / SIDE as usize];
                    assert_eq!(pixel(&one, at), pixel(&three, at), "{what}: {place:?}");
                    let id = three.semantic_ids[at].min(FIGURE.0);
                    assert_eq!(one.semantic_ids[at], id, "{what}: {place:?}");
                }
                assert!(one.semantic_ids.contains(&FIGURE.0), "{what}");
            }
        }
    }
}

#[test]
fn a_kept_world_shows_a_figure_as_a_fresh_one() {
    let resources = world_provider().unwrap();
    let looks = [ART_ON_ONE_TILE, ART_ON_FOUR_TILES].map(|size| Look {
        size,
        soft: true,
        outline: None,
    });
    let [small, large] = [0, 1].map(|index: usize| {
        let id = FIRST_TEXTURE + u32::try_from(index).unwrap();
        standing(composed(&resources, id, looks[index], &ALL), FRONT)
    });
    let start = camera(1.5, [3.3, 2.9], Sampling::Nearest);
    let mut kept = RetainedWorld::new(start, SceneLimits::default());
    let hall = world(start, &hall());
    let mut hall = WorldUpdate {
        ground_layer_ranks: Some(hall.ground_layer_ranks),
        cut_at_floors: Some(hall.cut_at_floors),
        levels: hall
            .levels
            .into_iter()
            .map(|(level, field)| (level, Some(field)))
            .collect(),
        objects: hall
            .objects
            .into_iter()
            .map(|object| (object.semantic_id, Some(object)))
            .collect(),
        ..WorldUpdate::default()
    };
    // It comes in, turns, which gives it another strip, walks out and grows.
    let steps = [
        Some(on_tiles(&small, [1, 1])),
        Some(on_tiles(&large, [1, 1])),
        Some(on_tiles(&large, [2, 2])),
        Some(on_tiles(&small, [2, 2])),
        Some(WorldObject {
            tile: [4, 3],
            ..small.clone()
        }),
        Some(on_tiles(&large, [1, 3])),
        None,
        Some(on_tiles(&large, [3, 1])),
    ];
    let mut before = None;
    for (step, figure) in steps.into_iter().enumerate() {
        let mut update = std::mem::take(&mut hall);
        let shows = figure.is_some();
        match figure {
            Some(figure) => update.put(figure),
            None => update.remove(FIGURE),
        }
        for (clock, center) in [(0, [3.3, 2.9]), (100, [3.3, 2.9]), (100, [2.1, 3.4])] {
            let camera = Camera { center, ..start };
            let update = std::mem::take(&mut update);
            let scene = kept.frame(update, camera, clock).unwrap();
            let fresh = compile(&kept.view(), SceneLimits::default()).unwrap();
            assert_eq!(scene, fresh, "step {step}, {clock}, {center:?}");
            // Where only floors remain, the clock changes nothing.
            let quads = scene.quads().to_vec();
            let same = before.as_ref() == Some(&quads);
            assert!(!shows || !same, "step {step}, {clock}, {center:?}");
            before = Some(quads);
        }
    }
}
