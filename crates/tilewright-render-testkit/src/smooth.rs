// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Smooth edges in the reference renderer, and a scene to look at them.

use crate::{
    QuadArt, blend,
    world::{compiled, shapes_world_view},
};
use tilewright_render_resources::{Rgba8Image, draw_particle_rgba8, for_each_smooth_pixel};
use tilewright_scene::{Particle, Reveal, SceneBundle};

/// The world of one frame, one picture and one set of marks a sample.
pub struct SmoothFrame<'a> {
    places: &'a [[i64; 2]],
    samples: Vec<(Vec<u8>, Vec<bool>)>,
}

impl<'a> SmoothFrame<'a> {
    pub fn new(places: &'a [[i64; 2]], clear: [u8; 4], pixels: usize) -> Self {
        let samples = places
            .iter()
            .map(|_| (clear.repeat(pixels), vec![false; pixels]))
            .collect();
        Self { places, samples }
    }

    /// Draws a quad into every sample it covers. Each keeps marks of its own,
    /// as a stencil does.
    pub fn draw(&mut self, art: &QuadArt<'_>, [width, height]: [u32; 2]) {
        if self.places.is_empty() {
            return;
        }
        let quad = art.quad;
        let relief = art.relief.map(|(relief, ..)| relief);
        let visit =
            |index: usize, covered: tilewright_render_resources::CoveredSamples, u, v, surface| {
                let place = u32::try_from(index).unwrap_or(u32::MAX);
                let pixel = [place % width, place / width];
                let Some(source) = art.drawn(pixel, u, v, surface) else {
                    return;
                };
                let samples = self.samples.iter_mut().enumerate();
                for (_, (rgba8, marks)) in samples.filter(|(sample, _)| covered.holds(*sample)) {
                    if !quad.leaves_marks() {
                        if marks[index] && quad.reveal == Reveal::Copy {
                            continue;
                        }
                        marks[index] = quad.reveal != Reveal::None;
                    }
                    blend(&mut rgba8[index * 4..index * 4 + 4], source);
                }
            };
        for_each_smooth_pixel(quad, relief, self.places, width, height, visit);
    }

    /// Draws a particle into every sample. It is worked out at pixel centres,
    /// and what it is drawn on reaches two pixels past it, so that no sample
    /// near its edge goes without.
    pub fn draw_particle(
        &mut self,
        particle: &Particle,
        image: Option<&Rgba8Image>,
        [width, height]: [u32; 2],
    ) {
        for (rgba8, _) in &mut self.samples {
            draw_particle_rgba8(rgba8, width, height, particle, image);
        }
    }

    /// Replaces a picture by the mean of the samples, if edges are smooth.
    pub fn resolve(&self, rgba8: &mut [u8]) {
        let Ok(count @ 1..) = u32::try_from(self.samples.len()) else {
            return;
        };
        for (index, value) in rgba8.iter_mut().enumerate() {
            let sum: u32 = self
                .samples
                .iter()
                .map(|(rgba8, _)| u32::from(rgba8[index]))
                .sum();
            *value = u8::try_from((sum + count / 2) / count).unwrap_or(u8::MAX);
        }
    }

    /// Bytes of colour, depth and marks the samples take on a GPU.
    pub fn allocated(&self) -> u64 {
        self.samples
            .iter()
            .map(|(rgba8, _)| rgba8.len() as u64 * 2)
            .sum()
    }
}

/// [`crate::shapes_world_scene`] at a zoom, compiled for smooth edges or not.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
pub fn smooth_world_scene(
    width: u32,
    height: u32,
    zoom: f32,
    smooth_edges: bool,
) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut view = shapes_world_view(width, height)?;
    view.camera.zoom = zoom;
    view.smooth_edges = smooth_edges;
    compiled(&view)
}

#[cfg(test)]
mod tests {
    use crate::{
        FakeResourceProvider, GroundArt, ReferenceRenderer, offscreen_target, world_provider,
        world_texture,
    };
    use std::sync::Arc;
    use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
    use tilewright_render_resources::SMOOTH_SAMPLES;
    use tilewright_render_world::{
        Anchor, BlockShape, Camera, HeightField, Material, Projection, RetainedWorld, Shape,
        ShapeArt, ShapePlace, WallShape, WallSide, WorldObject, WorldView, compile, shape_faces,
    };
    use tilewright_scene::{Sampling, SceneBundle, SceneLimits, SemanticId, TextureRect};

    const ISO: Projection = Projection::Isometric {
        tile_width: 48,
        tile_height: 24,
    };

    fn draw(scene: &SceneBundle, samples: &[[i64; 2]]) -> FrameOutput {
        draw_from(world_provider().unwrap(), scene, samples)
    }

    fn draw_from(
        resources: Arc<FakeResourceProvider>,
        scene: &SceneBundle,
        samples: &[[i64; 2]],
    ) -> FrameOutput {
        let viewport = scene.viewport();
        let mut renderer =
            ReferenceRenderer::new(offscreen_target(viewport.width, viewport.height)).unwrap();
        renderer.set_samples(samples);
        renderer.render(RenderRequest { scene, resources }).unwrap()
    }

    /// 256 samples in a square, 16 pixel parts apart.
    fn many() -> Vec<[i64; 2]> {
        (0..256)
            .map(|index| [index % 16 * 16 + 8, index / 16 * 16 + 8])
            .collect()
    }

    /// Opaque walls on these tiles, with a south and an east side or not.
    fn walls(tiles: &[([i64; 2], [bool; 2], f32)], zoom: f32, center: [f64; 2]) -> WorldView {
        let camera = Camera {
            projection: ISO,
            center,
            zoom,
            width: 128,
            height: 96,
            sampling: Sampling::Nearest,
        };
        let art = ShapeArt {
            texture: world_texture(106),
            rect: None,
        };
        let side = |there| {
            if there {
                WallSide::Solid
            } else {
                WallSide::Open
            }
        };
        let objects = (1..).zip(tiles).map(|(id, (tile, sides, thickness))| {
            let wall = Shape::Wall(WallShape {
                south: side(sides[0]),
                east: side(sides[1]),
                height: 21.0,
                base: 0.0,
                thickness: *thickness,
                material: Material {
                    south: art,
                    east: art,
                    top: art,
                    tiles: [1.0, 1.0],
                    rise: 16.0,
                },
                coping: None,
                soften: 0.0,
            });
            let place = ShapePlace {
                tile: *tile,
                projection: ISO,
            };
            WorldObject {
                faces: shape_faces(&place, &[wall]).unwrap(),
                ..WorldObject::new(SemanticId(id), *tile, 3, Anchor::Standing, art.texture)
            }
        });
        WorldView {
            revision: 1,
            objects: objects.collect(),
            ..RetainedWorld::new(camera, SceneLimits::default()).view()
        }
    }

    /// How much of each pixel the walls cover, of 255.
    fn covered(view: &mut WorldView, samples: &[[i64; 2]]) -> Vec<u8> {
        view.clear_color = [0.0; 4];
        let scene = compile(view, SceneLimits::default()).unwrap();
        let drawn = draw(&scene, samples).rgba8;
        drawn.chunks_exact(4).map(|pixel| pixel[3]).collect()
    }

    /// The mean miss at the pixels an edge passes, against 256 samples.
    fn miss(view: &mut WorldView, samples: &[[i64; 2]]) -> f64 {
        let (drawn, exact) = (covered(view, samples), covered(view, &many()));
        let edges = drawn.iter().zip(&exact);
        let edges = edges.filter(|(_, exact)| (1..255).contains(*exact));
        let (count, sum) = edges.fold((0.0, 0.0), |(count, sum), (drawn, exact)| {
            (count + 1.0, sum + f64::from(drawn.abs_diff(*exact)))
        });
        sum / count
    }

    #[test]
    fn edges_are_smooth_whichever_way_they_fall() {
        // A south side falls to the right, an east side to the left.
        for sides in [[true, false], [false, true]] {
            let run = |step: i64| if sides[0] { [step, 3] } else { [3, step] };
            let tiles: Vec<_> = (2..5).map(|step| (run(step), sides, 0.25)).collect();
            for zoom in [1.0, 1.5, 2.0, 3.0] {
                let mut view = walls(&tiles, zoom, [3.5, 3.5]);
                let hard = miss(&mut view, &[]);
                let low = miss(&mut view, &SMOOTH_SAMPLES);
                view.smooth_edges = true;
                let smooth = miss(&mut view, &SMOOTH_SAMPLES);
                println!("{sides:?} at zoom {zoom}: {hard:.1}, {low:.1}, {smooth:.1}");
                assert!(smooth < 0.25 * hard, "{sides:?} at zoom {zoom}: {smooth}");
                if sides[0] && zoom.fract() == 0.0 {
                    // What the quarter pixel is for: these stay stepped.
                    assert!(low > 0.75 * hard, "at zoom {zoom}: {low}");
                }
            }
        }
    }

    #[test]
    fn straight_top_down_walls_stay_sharp() {
        for zoom in [1.0, 2.0, 3.0] {
            let tiles = [([2, 2], [true, true], 0.25), ([3, 3], [true, false], 0.5)];
            let mut view = walls(&tiles, zoom, [3.0, 3.0]);
            view.camera.projection = Projection::TopDown { tile_size: 32 };
            let hard = covered(&mut view, &[]);
            view.smooth_edges = true;
            assert!(hard.contains(&255));
            assert_eq!(hard, covered(&mut view, &SMOOTH_SAMPLES), "zoom {zoom}");
        }
    }

    /// Where walls meet nothing behind them shows, but for tips of real gaps,
    /// which even 256 samples a pixel see a little of.
    #[test]
    fn smooth_edges_open_no_seams() {
        let mut state = 7_u64;
        let mut random = |choices: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % choices
        };
        let (mut inner, mut doubtful) = (0, 0);
        for map in 0..16_u8 {
            let thickness = [0.25, 0.5, 1.0][usize::try_from(random(3)).unwrap()];
            let mut tiles = Vec::new();
            for slot in 0..49 {
                // Runs and corners, some with a piece missing.
                let sides = [random(4) > 0, random(4) > 0];
                if sides != [false; 2] {
                    tiles.push(([slot % 7, slot / 7], sides, thickness));
                }
            }
            let zoom = [1.0, 1.5, 2.0, 3.0][usize::from(map % 4)];
            let part = |random: u64| 3.0 + f64::from(u32::try_from(random).unwrap()) / 97.0;
            let mut view = walls(&tiles, zoom, [part(random(97)), part(random(97))]);
            view.smooth_edges = true;
            let exact = covered(&mut view, &many());
            for (drawn, exact) in covered(&mut view, &SMOOTH_SAMPLES).iter().zip(exact) {
                if exact >= 247 {
                    inner += 1;
                    assert!(exact < 255 || *drawn == 255, "a seam on map {map}");
                    doubtful += u32::from(*drawn < 255);
                }
            }
        }
        assert!(inner > 100_000);
        assert!(doubtful <= 1, "{doubtful} of {inner}");
    }

    /// Below zoom 1 the foot that hides where a side meets the ground is thin.
    #[test]
    fn the_quarter_pixel_opens_no_seam_at_the_foot() {
        for (tile_width, tile_height, zoom) in
            [(48, 24, 0.5), (48, 24, 0.75), (64, 32, 0.5), (64, 32, 0.75)]
        {
            let projection = Projection::Isometric {
                tile_width,
                tile_height,
            };
            let [mut plain, mut raised] = [0, 0];
            for step in 0..8_u8 {
                let across = f64::from(step) / 97.0;
                let camera = Camera {
                    projection,
                    center: [1.0 + across, 1.02 - across / 3.0],
                    zoom,
                    width: 200,
                    height: 160,
                    sampling: Sampling::Nearest,
                };
                let mut view = crate::ground_grid_view(camera, GroundArt::Diamond).unwrap();
                view.clear_color = [0.0; 4];
                // Four blocks of one height, and no ground under them.
                let inside = |tile: [i64; 2]| tile.iter().all(|at| (0..2).contains(at));
                view.objects.retain(|object| !inside(object.tile));
                let texture = view.objects[0].animation.frames[0].texture;
                let art = ShapeArt {
                    texture,
                    rect: Some(TextureRect {
                        x: tile_width / 2,
                        y: tile_height / 2,
                        width: 1,
                        height: 1,
                    }),
                };
                for (id, tile) in (9_001..).zip([[0, 0], [1, 0], [0, 1], [1, 1]]) {
                    let side = |axis: usize| [if tile[axis] == 0 { 16.0 } else { 0.0 }; 2];
                    let block = Shape::Block(BlockShape {
                        heights: [16.0; 4],
                        south: side(1),
                        east: side(0),
                        base: 0.0,
                        material: Material {
                            south: art,
                            east: art,
                            top: art,
                            tiles: [1.0, 1.0],
                            rise: 16.0,
                        },
                        sides: None,
                        shades: [1.0; 4],
                    });
                    let place = ShapePlace { tile, projection };
                    view.objects.push(WorldObject {
                        faces: shape_faces(&place, &[block]).unwrap(),
                        ..WorldObject::new(SemanticId(id), tile, 3, Anchor::Standing, texture)
                    });
                }
                for (count, smooth_edges) in [(&mut plain, false), (&mut raised, true)] {
                    view.smooth_edges = smooth_edges;
                    let scene = compile(&view, SceneLimits::default()).unwrap();
                    let resources =
                        crate::ground_grid_provider(projection, GroundArt::Diamond).unwrap();
                    let drawn = draw_from(resources, &scene, &SMOOTH_SAMPLES).rgba8;
                    *count += drawn.chunks_exact(4).filter(|pixel| pixel[3] < 255).count();
                }
            }
            println!("{tile_width} at zoom {zoom}: {plain} and {raised}");
            assert!(raised <= plain, "{raised} pixels, not {plain}, at {zoom}");
        }
    }

    /// A closed surface of blocks: a ramp down to a lower row, whose own tiles
    /// lie higher, or steps whose sides lie wholly below their tile's ground.
    #[test]
    fn the_quarter_pixel_opens_no_seam_below_the_ground() {
        let art = ShapeArt {
            texture: world_texture(106),
            rect: None,
        };
        for (steps, zoom) in [(false, 0.5), (false, 0.75), (true, 0.5), (true, 0.75)] {
            let mut view = walls(&[], zoom, [2.0, 2.0]);
            view.stretch.enabled = false;
            // The ground of a row, and the heights of a tile's corners.
            let own = |y: i64| if !steps && y >= 2 { 8 } else { 0 };
            let tops = |x: i64, y: i64| {
                let edge = |y| if y >= 3 { 8.0 } else { 0.0 };
                if steps {
                    [[0.0, -8.0, -24.0][usize::try_from((x + 2 * y).rem_euclid(3)).unwrap()]; 4]
                } else {
                    [edge(y), edge(y), edge(y + 1), edge(y + 1)]
                }
            };
            let tiles = (-10..18_i64).flat_map(|y| (-10..18_i64).map(move |x| [x, y]));
            view.heights = HeightField {
                origin: [-10, -10],
                width: 28,
                height: 28,
                heights: tiles.clone().map(|[_, y]| Some(own(y))).collect(),
            };
            view.objects = (1..)
                .zip(tiles)
                .map(|(id, [x, y])| {
                    let up = if own(y) == 0 { 0.0 } else { 8.0 };
                    let [here, south, east] =
                        [tops(x, y), tops(x, y + 1), tops(x + 1, y)].map(|at| at.map(|z| z - up));
                    let block = Shape::Block(BlockShape {
                        heights: here,
                        south: [south[0], south[1]],
                        east: [east[0], east[3]],
                        base: 0.0,
                        material: Material {
                            south: art,
                            east: art,
                            top: art,
                            tiles: [1.0, 1.0],
                            rise: 16.0,
                        },
                        sides: None,
                        shades: [1.0; 4],
                    });
                    let place = ShapePlace {
                        tile: [x, y],
                        projection: ISO,
                    };
                    WorldObject {
                        faces: shape_faces(&place, &[block]).unwrap(),
                        ..WorldObject::new(SemanticId(id), [x, y], 3, Anchor::Standing, art.texture)
                    }
                })
                .collect();
            view.smooth_edges = true;
            let drawn = covered(&mut view, &SMOOTH_SAMPLES);
            let open = drawn.iter().filter(|covered| **covered < 255).count();
            assert_eq!(open, 0, "steps {steps} at zoom {zoom}");
        }
    }

    /// Art of tiles that follow the ground is read at pixel centres, but their
    /// edges cut between them.
    #[test]
    fn bent_ground_has_no_holes_far_out() {
        let resources = crate::ground_grid_provider(ISO, GroundArt::Diamond).unwrap();
        for (zoom, highest) in [(0.5, 12), (0.3, 30), (0.6, 30), (1.0, 12)] {
            let camera = Camera {
                projection: ISO,
                center: [0.3, 0.7],
                zoom,
                width: 160,
                height: 120,
                sampling: Sampling::Nearest,
            };
            let mut view = crate::ground_grid_view(camera, GroundArt::Diamond).unwrap();
            view.clear_color = [0.0; 4];
            let mut state = 5_u32;
            let heights = (0..160 * 160).map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                Some(i32::try_from((state >> 16) % highest).unwrap())
            });
            view.heights = HeightField {
                origin: [-80, -80],
                width: 160,
                height: 160,
                heights: heights.collect(),
            };
            view.smooth_edges = true;
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let clear = |samples| {
                let drawn = draw_from(resources.clone(), &scene, samples).rgba8;
                drawn.chunks_exact(4).filter(|pixel| pixel[3] < 255).count()
            };
            assert_eq!([clear(&[]), clear(&SMOOTH_SAMPLES)], [0, 0], "at {zoom}");
        }
    }

    #[test]
    fn planes_and_the_interface_do_not_change() {
        for zoom in [1.0, 1.5] {
            let scene = super::smooth_world_scene(128, 96, zoom, true).unwrap();
            let (hard, smooth) = (draw(&scene, &[]), draw(&scene, &SMOOTH_SAMPLES));
            assert_ne!(hard.rgba8, smooth.rgba8);
            assert_eq!(hard.semantic_ids, smooth.semantic_ids);
            assert_eq!(hard.depth, smooth.depth);
            assert_eq!(hard.coverage, smooth.coverage);
        }
        let scene = crate::with_quads(&crate::synthetic_scene(31, 17).unwrap(), |quad| {
            tilewright_scene::Quad {
                layer: tilewright_scene::Layer::Interface,
                ..quad
            }
        });
        let scene = scene.unwrap();
        let drawn =
            |samples| draw_from(crate::synthetic_provider().unwrap(), &scene, samples).rgba8;
        assert_eq!(drawn(&[]), drawn(&SMOOTH_SAMPLES));
    }
}
