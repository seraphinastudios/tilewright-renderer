// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Ground that shows parts of large pictures, pixel by pixel: against a slow
//! reference that knows nothing of quads, and tiles that meet without a gap or
//! a double pixel.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use crate::{
    FakeResourceProvider, ReferenceRenderer,
    ground_pictures::covered_pictures_view,
    offscreen_target, texture_envelope, with_cover,
    world::{GRASS, PAVING, STONE, TURF},
    world_provider, world_texture,
};
use std::{collections::BTreeMap, sync::Arc};
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::for_each_quad_pixel;
use tilewright_render_world::{
    Anchor, Camera, CliffArt, CornerRule, FogField, GroundPicture, HeightField, Lighting,
    Projection, RetainedWorld, Stretch, TextureRef, Visibility, WorldObject, WorldView, compile,
};
use tilewright_scene::{
    COVER_AREAS, CoverAmount, CoverJoints, CoverKind, CoverLand, CoverLook, CoverTile, CoverWay,
    QuadCover, ResourceId, Sampling, SceneBundle, SceneCover, SceneLimits, SemanticId,
};

const ISO: Projection = Projection::Isometric {
    tile_width: 48,
    tile_height: 24,
};
const TOP_DOWN: Projection = Projection::TopDown { tile_size: 32 };
/// Tiles along a side of a land.
const SIDE: i64 = 9;

/// Dice that always fall the same way.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % sides
    }

    fn share(&mut self) -> f64 {
        self.roll(100_003) as f64 / 100_003.0
    }

    fn pick<T: Copy>(&mut self, all: &[T]) -> T {
        all[self.roll(all.len() as u64) as usize]
    }
}

/// The same view, all ground of which shows parts of one picture instead of its
/// own art. It draws with the corpus's textures.
pub(crate) fn with_pictures(mut view: WorldView) -> WorldView {
    let tile = match view.camera.projection {
        Projection::Isometric { .. } => [96, 48],
        Projection::TopDown { .. } => [32, 32],
    };
    let picture = GroundPicture::new(world_texture(TURF), tile);
    view.ground_pictures.insert(0, picture);
    let ground = view.objects.iter_mut();
    for ground in ground.filter(|object| object.anchor == Anchor::Ground) {
        ground.animation.frames.clear();
        ground.picture = Some(0);
    }
    view
}

/// A picture over this many tiles, `detail` texels to an art pixel, each texel
/// of which tells which one it is.
fn numbered(
    provider: &FakeResourceProvider,
    projection: Projection,
    id: u64,
    [across, down]: [u32; 2],
    detail: u32,
) -> GroundPicture {
    let tile = match projection {
        Projection::Isometric {
            tile_width,
            tile_height,
        } => [tile_width, tile_height],
        Projection::TopDown { tile_size } => [tile_size; 2],
    }
    .map(|side| side * detail);
    let [width, height] = [tile[0] * across, tile[1] * down];
    let texels: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| number([x, y].map(i64::from))))
        .collect();
    let (bytes, digest) = texture_envelope(width, height, &texels);
    provider.insert(ResourceId(id), 1, bytes).unwrap();
    let texture = TextureRef {
        id: ResourceId(id),
        revision: 1,
        digest,
        width,
        height,
    };
    GroundPicture::new(texture, tile)
}

/// The colour of a texel of [`numbered`].
fn number([x, y]: [i64; 2]) -> [u8; 4] {
    let high = (x >> 8) + ((y >> 8) << 4);
    [x & 255, y & 255, high, 255].map(|value| value as u8)
}

fn draw(scene: &SceneBundle, resources: &Arc<FakeResourceProvider>, smooth: bool) -> FrameOutput {
    let viewport = scene.viewport();
    let target = offscreen_target(viewport.width, viewport.height);
    let mut renderer = ReferenceRenderer::new(target).unwrap();
    renderer.set_smooth_edges(smooth);
    let resources = resources.clone();
    renderer.render(RenderRequest { scene, resources }).unwrap()
}

/// A land of `SIDE` × `SIDE` tiles from `origin` on, seen from its middle.
fn land(
    projection: Projection,
    origin: [i64; 2],
    heights: &[i32],
    pictures: BTreeMap<u16, GroundPicture>,
    kind: impl Fn([i64; 2]) -> u16,
) -> WorldView {
    let tiles = (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| [origin[0] + x, origin[1] + y]));
    let objects = (1..)
        .zip(tiles)
        .map(|(id, tile)| WorldObject::pictured(SemanticId(id), tile, 0, kind(tile)))
        .collect();
    let camera = Camera {
        projection,
        center: origin.map(|first| first as f64 + SIDE as f64 / 2.0),
        zoom: 1.0,
        width: 90,
        height: 66,
        sampling: Sampling::Nearest,
    };
    // One row more on each side, so that every corner lies between four tiles.
    let heights = HeightField {
        origin: origin.map(|first| first - 1),
        width: SIDE as u32 + 2,
        height: SIDE as u32 + 2,
        heights: heights.iter().map(|height| Some(*height)).collect(),
    };
    WorldView {
        revision: 1,
        ground_layer_ranks: 1,
        clear_color: [0.0, 0.0, 0.0, 1.0],
        stretch: Stretch {
            rule: CornerRule::Mean,
            ..Stretch::default()
        },
        heights,
        ground_pictures: pictures,
        objects,
        ..RetainedWorld::new(camera, SceneLimits::default()).view()
    }
}

/// Heights for [`land`]: these, picked at random.
fn bumps(dice: &mut Dice, of: &[i32]) -> Vec<i32> {
    (0..(SIDE + 2) * (SIDE + 2))
        .map(|_| dice.pick(of))
        .collect()
}

/// What a point of the screen shows, worked out tile by tile from the rules of
/// `GroundPicture` alone.
struct Slow<'a> {
    view: &'a WorldView,
    /// How far ground moves to lie on whole pixels at whole zooms.
    shift: [f64; 2],
    /// Where the corners of each object lie.
    corners: Vec<[[f64; 2]; 4]>,
}

type Shown = (u32, [u8; 4]);

impl<'a> Slow<'a> {
    fn new(view: &'a WorldView) -> Self {
        let mut slow = Self {
            view,
            shift: [0.0; 2],
            corners: Vec::new(),
        };
        if view.camera.zoom.fract() == 0.0 {
            // Every corner of level ground lies a whole number of pixels away
            // from this one.
            let tile = view.objects[0].tile;
            let corner = slow.corner(tile, 0.0);
            slow.shift = corner.map(|at| (at + 0.5).floor() - at);
        }
        let corners = view.objects.iter().map(|object| {
            let [x, y] = object.tile;
            let around = [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]];
            around.map(|tile| slow.corner(tile, slow.height(tile)))
        });
        slow.corners = corners.collect();
        slow
    }

    fn world(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        match self.view.camera.projection {
            Projection::Isometric {
                tile_width,
                tile_height,
            } => [
                (x - y) * f64::from(tile_width) / 2.0,
                (x + y) * f64::from(tile_height) / 2.0,
            ],
            Projection::TopDown { tile_size } => [x, y].map(|at| at * f64::from(tile_size)),
        }
    }

    fn corner(&self, tile: [i64; 2], height: f64) -> [f64; 2] {
        let camera = &self.view.camera;
        // Near the camera, so that far tiles are as exact as any.
        let middle = camera.center.map(f64::floor);
        let near = [0, 1].map(|axis| tile[axis] as f64 - middle[axis]);
        let center = [0, 1].map(|axis| camera.center[axis] - middle[axis]);
        let ([x, y], [cx, cy]) = (self.world(near), self.world(center));
        let zoom = f64::from(camera.zoom);
        [
            (x - cx) * zoom + f64::from(camera.width) / 2.0,
            (y - height - cy) * zoom + f64::from(camera.height) / 2.0,
        ]
    }

    /// The mean of the four tiles around a corner.
    fn height(&self, [x, y]: [i64; 2]) -> f64 {
        let tiles = [[x - 1, y - 1], [x, y - 1], [x - 1, y], [x, y]];
        let heights = tiles.map(|[x, y]| self.view.heights.get(x, y).unwrap());
        f64::from(heights.iter().sum::<i32>()) / 4.0
    }

    /// The texel of a picture at a point of a tile.
    fn texel(&self, object: &WorldObject, [east, south]: [f64; 2]) -> [u8; 4] {
        let picture = &self.view.ground_pictures[&object.picture.unwrap()];
        let [x, y] = object.tile;
        let iso = matches!(self.view.camera.projection, Projection::Isometric { .. });
        // In half tiles from above right, or in tiles from above.
        let (tile, at) = if iso {
            ([x - y, x + y], [east - south, east + south])
        } else {
            ([x, y], [east, south])
        };
        let halves = if iso { 2 } else { 1 };
        let size = [picture.texture.width, picture.texture.height].map(i64::from);
        let texel = [0, 1].map(|axis| {
            let step = i64::from(picture.tile[axis]) / halves;
            let into = tile[axis].rem_euclid(size[axis] / step) * step;
            let texel = (at[axis] * step as f64).floor() as i64;
            (into + texel).rem_euclid(size[axis])
        });
        number(if picture.mirrored {
            [size[0] - 1 - texel[0], texel[1]]
        } else {
            texel
        })
    }

    /// What lies at a point: the frontmost tile, which is the one drawn last.
    fn at(&self, point: [f64; 2]) -> Shown {
        // Art lies a little further up and to the left; from above as far as
        // all ground does, but for whole zooms.
        let camera = &self.view.camera;
        let above = matches!(camera.projection, Projection::TopDown { .. });
        let tie = if above && camera.zoom.fract() != 0.0 {
            1.0 / 128.0
        } else {
            1.0 / 16.0
        };
        let point = [0, 1].map(|axis| point[axis] + tie - self.shift[axis]);
        let tiles = self.view.objects.iter().zip(&self.corners);
        let mut shown = (i64::MIN, (0, [0, 0, 0, 255]));
        for (object, corners) in tiles {
            let front = object.tile[0] + object.tile[1];
            if front > shown.0
                && let Some(at) = self.within(object, corners, point)
            {
                shown = (front, (object.semantic_id.0, self.texel(object, at)));
            }
        }
        shown.1
    }

    /// Where in the tile of an object, with these corners, a point lies.
    fn within(
        &self,
        object: &WorldObject,
        corners: &[[f64; 2]; 4],
        point: [f64; 2],
    ) -> Option<[f64; 2]> {
        if matches!(self.view.camera.projection, Projection::TopDown { .. }) {
            let [first, _, last, _] = corners;
            let at = [0, 1].map(|axis| (point[axis] - first[axis]) / (last[axis] - first[axis]));
            return at.iter().all(|at| (0.0..1.0).contains(at)).then_some(at);
        }
        let beyond = |axis: usize| {
            corners.iter().all(|corner| corner[axis] < point[axis])
                || corners.iter().all(|corner| corner[axis] > point[axis])
        };
        if beyond(0) || beyond(1) {
            return None;
        }
        let bilinear = |[east, south]: [f64; 2]| {
            let weights = [
                (1.0 - east) * (1.0 - south),
                east * (1.0 - south),
                east * south,
                (1.0 - east) * south,
            ];
            [0, 1].map(|axis| {
                (0..4)
                    .map(|at| weights[at] * corners[at][axis])
                    .sum::<f64>()
            })
        };
        // The picture's lower edge runs from the left corner to the right one.
        let picture = &self.view.ground_pictures[&object.picture.unwrap()];
        let down = i64::from(2 * picture.texture.height / picture.tile[1]);
        let level = (object.tile[0] + object.tile[1] + 1).rem_euclid(down) == 0;
        // Bent ground is made of 4 × 4 cells, each of two triangles.
        for cell in 0..16 {
            let triangles = if level && cell % 4 + cell / 4 == 3 {
                [[3, 0, 1], [1, 2, 3]]
            } else {
                [[0, 1, 2], [0, 2, 3]]
            };
            let [column, row] = [cell % 4, cell / 4].map(f64::from);
            let cell = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]
                .map(|[east, south]| [(column + east) / 4.0, (row + south) / 4.0]);
            for triangle in triangles {
                let at = triangle.map(|corner| cell[corner]);
                let [a, b, c] = at.map(bilinear);
                let area = cross(a, b, c);
                if area.abs() < 1.0e-9 {
                    continue;
                }
                let weights = [
                    cross(point, b, c) / area,
                    cross(a, point, c) / area,
                    cross(a, b, point) / area,
                ];
                if weights.iter().all(|weight| *weight >= -1.0e-9) {
                    return Some([0, 1].map(|axis| {
                        (0..3)
                            .map(|corner| weights[corner] * at[corner][axis])
                            .sum()
                    }));
                }
            }
        }
        None
    }
}

fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// How many pixels of a frame show something that lies nowhere within `reach`
/// of their centre.
fn wrong(view: &WorldView, frame: &FrameOutput, reach: f64) -> usize {
    let slow = Slow::new(view);
    let width = view.camera.width as usize;
    let pixels = frame.semantic_ids.iter().zip(frame.rgba8.chunks_exact(4));
    pixels
        .enumerate()
        .filter(|(index, (id, rgba))| {
            let center = [index % width, index / width].map(|at| at as f64 + 0.5);
            let is = |shown: Shown| shown.0 == **id && shown.1 == **rgba;
            let mut steps = [0.0, -1.0, 1.0, -0.5, 0.5].iter();
            !steps.any(|down| {
                let mut steps = [0.0, -1.0, 1.0, -0.5, 0.5].iter();
                steps.any(|across| {
                    is(slow.at([center[0] + across * reach, center[1] + down * reach]))
                })
            })
        })
        .count()
}

/// Random lands, near and far, whose every pixel shows the texel that belongs
/// there.
#[test]
fn every_pixel_shows_its_part_of_a_picture() {
    let far = 1 << 39;
    let mut shown = 0;
    for (seed, projection) in (1..).zip([ISO, ISO, ISO, TOP_DOWN]) {
        let mut dice = Dice(seed * 0x9e37_79b9);
        for case in 0..10 {
            let provider = Arc::new(FakeResourceProvider::default());
            let pictures = (0..3).map(|kind| {
                let tiles = [0; 2].map(|_| dice.pick(&[1, 2, 3, 5]));
                let detail = dice.pick(&[1, 2]);
                let picture = numbered(&provider, projection, 1 + u64::from(kind), tiles, detail);
                let mirrored = dice.roll(3) == 0;
                (
                    kind,
                    GroundPicture {
                        mirrored,
                        ..picture
                    },
                )
            });
            let pictures = pictures.collect();
            let origin =
                [0; 2].map(|_| dice.pick(&[0, -5, 77, far, -far]) + dice.roll(40).cast_signed());
            // Level ground, a slope for each tile or bumps.
            let heights: &[i32] = dice.pick(&[&[0][..], &[0, 0, 0, 16], &[0, 3, 9, 14]]);
            let level = heights.len() == 1 || projection == TOP_DOWN;
            let heights = if projection == TOP_DOWN {
                bumps(&mut dice, &[0])
            } else {
                bumps(&mut dice, heights)
            };
            let mut view = land(projection, origin, &heights, pictures, |[x, y]| {
                ((x * 5 + y * 3 + x.div_euclid(4)).rem_euclid(3)) as u16
            });
            view.camera.zoom = dice.pick(&[1.0, 1.0, 2.0, 0.5, 0.71, 1.5, 1.37]);
            for axis in 0..2 {
                view.camera.center[axis] += dice.share() * 4.0 - 2.0;
            }
            view.camera.width -= dice.roll(2) as u32;
            view.camera.height -= dice.roll(2) as u32;
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let frame = draw(&scene, &provider, false);
            // Exactly, except where corners are rounded.
            let whole = view.camera.zoom.fract() == 0.0;
            let reach = if whole && level { 0.0 } else { 1.0 / 32.0 };
            let bad = wrong(&view, &frame, reach);
            assert_eq!(bad, 0, "seed {seed}, {case}: {:?} {origin:?}", view.camera);
            shown += frame.semantic_ids.iter().filter(|id| **id != 0).count();
        }
    }
    assert!(shown > 180_000, "{shown}");
}

/// Every pixel in the middle of a land belongs to exactly one quad, whatever
/// the ground does, and no quad reaches out of its picture.
#[test]
fn tiles_meet_without_a_gap_or_a_double_pixel() {
    let provider = FakeResourceProvider::default();
    let picture = numbered(&provider, ISO, 1, [2, 2], 1);
    let mut dice = Dice(5);
    // Too low to fold over itself.
    let bent = bumps(&mut dice, &[0, 0, 1, 2, 5]);
    let level = bumps(&mut dice, &[0]);
    let centers = [[4.5, 4.5], [4.13, 4.81], [4.0, 5.0], [4.250_000_000_1, 4.5]];
    for heights in [level, bent] {
        let pictures = BTreeMap::from([(0, picture)]);
        let mut view = land(ISO, [0, 0], &heights, pictures, |_| 0);
        for zoom in (25_u16..=300).step_by(5).chain([33, 67, 99, 101]) {
            for center in centers {
                view.camera.zoom = f32::from(zoom) / 100.0;
                view.camera.center = center;
                // Less than the land, however small it is.
                let side = (100.0 * view.camera.zoom) as u32;
                view.camera.width = side.clamp(1, 90);
                view.camera.height = (side / 2).clamp(1, 66);
                let scene = compile(&view, SceneLimits::default()).unwrap();
                let (width, height) = (view.camera.width, view.camera.height);
                let mut counts = vec![0_u8; (width * height) as usize];
                for quad in scene.quads() {
                    for_each_quad_pixel(quad, width, height, |_, _, index, u, v, _| {
                        assert!([u, v].iter().all(|at| (0.0..=1.0).contains(at)));
                        counts[index] += 1;
                    });
                }
                let bad = counts.iter().filter(|count| **count != 1).count();
                assert_eq!(bad, 0, "zoom {zoom} at {center:?}");
            }
        }
    }
}

/// Half-transparent ground of one colour is that one colour all over: each
/// sample of each pixel takes one tile, and none takes the background.
#[test]
fn smooth_edges_meet_too() {
    let provider = Arc::new(FakeResourceProvider::default());
    let (bytes, digest) = texture_envelope(96, 48, &vec![[255; 4]; 96 * 48]);
    provider.insert(ResourceId(1), 1, bytes).unwrap();
    let texture = TextureRef {
        id: ResourceId(1),
        revision: 1,
        digest,
        width: 96,
        height: 48,
    };
    let mut dice = Dice(6);
    let bent = bumps(&mut dice, &[0, 0, 1, 2, 5]);
    let level = bumps(&mut dice, &[0]);
    for (projection, heights) in [(ISO, &level), (ISO, &bent), (TOP_DOWN, &level)] {
        let pictures = BTreeMap::from([(0, GroundPicture::new(texture, [48, 24]))]);
        let mut view = land(projection, [0, 0], heights, pictures, |_| 0);
        for object in &mut view.objects {
            object.alpha = 0.5;
        }
        view.smooth_edges = true;
        for zoom in [1.0, 2.0, 3.0, 0.5, 0.71, 1.1, 1.37, 2.5] {
            for _ in 0..4 {
                view.camera.zoom = zoom;
                view.camera.center = [0; 2].map(|_| 4.0 + dice.share());
                view.camera.width = ((100.0 * zoom) as u32).min(90);
                view.camera.height = ((50.0 * zoom) as u32).min(66);
                let scene = compile(&view, SceneLimits::default()).unwrap();
                let frame = draw(&scene, &provider, true);
                let first = &frame.rgba8[..4];
                assert!(first[0] > 100 && first[0] < 150, "{first:?}");
                let same = frame.rgba8.chunks_exact(4).all(|pixel| pixel == first);
                assert!(same, "zoom {zoom} at {:?}", view.camera.center);
            }
        }
    }
}

/// A camera that moves by whole pixels moves the picture of the ground and
/// changes nothing in it.
#[test]
fn ground_stands_still_while_the_camera_moves() {
    let provider = Arc::new(FakeResourceProvider::default());
    let pictures: BTreeMap<_, _> = [([3, 2], 2), ([1, 5], 1)]
        .into_iter()
        .enumerate()
        .map(|(kind, (tiles, detail))| {
            let picture = numbered(&provider, ISO, 1 + kind as u64, tiles, detail);
            (kind as u16, picture)
        })
        .collect();
    let mut dice = Dice(9);
    let heights = bumps(&mut dice, &[0, 0, 3, 9]);
    let kind = |[x, y]: [i64; 2]| (x + y * 3).rem_euclid(2) as u16;
    // The last puts corners right between two of the places they may take.
    for zoom in [1.0, 2.0, 0.5, 1.5, 0.71, 1.37, 1.0 + 2.0 / 1_024.0] {
        let mut view = land(ISO, [-4, 3], &heights, pictures.clone(), kind);
        view.camera.zoom = zoom;
        view.camera = view.camera.on_whole_pixels();
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let before = draw(&scene, &provider, false);
        let corners: BTreeMap<_, _> = scene
            .quads()
            .iter()
            .map(|quad| ((quad.semantic_id, quad.part), quad.positions))
            .collect();
        for step in 1..5_i64 {
            let [right, down] = [step * 3 - 7, 5 - step * 2];
            // As far in tiles as these pixels are.
            let [x, y] = [right as f64 / 24.0, down as f64 / 12.0].map(|at| at / f64::from(zoom));
            let mut moved = view.clone();
            moved.camera.center[0] += f64::midpoint(x, y);
            moved.camera.center[1] += f64::midpoint(-x, y);
            moved.camera = moved.camera.on_whole_pixels();
            let scene = compile(&moved, SceneLimits::default()).unwrap();
            let mut met = 0;
            for quad in scene.quads() {
                let Some(old) = corners.get(&(quad.semantic_id, quad.part)) else {
                    continue;
                };
                let now = quad
                    .positions
                    .map(|[x, y]| [x + right as f32, y + down as f32]);
                assert_eq!(now, *old, "zoom {zoom}, step {step}");
                met += 1;
            }
            assert!(met > 50, "{met}");
            let after = draw(&scene, &provider, false);
            let [width, height] = [view.camera.width, view.camera.height].map(i64::from);
            let mut compared = 0;
            for y in 0..height {
                for x in 0..width {
                    let from = [x + right, y + down];
                    if (0..width).contains(&from[0]) && (0..height).contains(&from[1]) {
                        let [old, new] = [from, [x, y]].map(|[x, y]| (y * width + x) as usize * 4);
                        let same = before.rgba8[old..old + 4] == after.rgba8[new..new + 4];
                        assert!(same, "zoom {zoom}, step {step}: {x}, {y}");
                        compared += 1;
                    }
                }
            }
            assert!(compared > 4_000, "{compared}");
        }
    }
}

/// Where the border of two texels runs through the middle of a pixel, each
/// backend may show another one.
#[test]
fn no_texel_ends_in_the_middle_of_a_pixel() {
    let scene = crate::pictures_world_scene(256, 192).unwrap();
    let sizes = [(TURF, [384.0, 192.0]), (PAVING, [96.0, 48.0])];
    let mut samples = 0;
    for quad in scene.quads() {
        let size = sizes
            .iter()
            .find(|size| ResourceId(size.0) == quad.resource_id);
        let Some((_, size)) = size else { continue };
        for corners in [[0, 1, 2], [0, 2, 3]] {
            let at = corners.map(|corner| quad.positions[corner].map(f64::from));
            let uvs = corners.map(|corner| quad.uvs[corner].map(f64::from));
            let [low, high] = [f64::min, f64::max]
                .map(|most| [0, 1].map(|axis| at.iter().map(|at| at[axis]).reduce(most).unwrap()));
            for y in low[1].floor() as i64..high[1].ceil() as i64 {
                for x in low[0].floor() as i64..high[0].ceil() as i64 {
                    let pixel = [x as f64 + 0.5, y as f64 + 0.5];
                    let area = |from: [f64; 2], to: [f64; 2], at: [f64; 2]| {
                        (to[0] - from[0]) * (at[1] - from[1])
                            - (to[1] - from[1]) * (at[0] - from[0])
                    };
                    let whole = area(at[0], at[1], at[2]);
                    let share = [0, 1, 2].map(|corner| {
                        area(at[(corner + 1) % 3], at[(corner + 2) % 3], pixel) / whole
                    });
                    if whole == 0.0 || share.iter().any(|share| *share < 0.0) {
                        continue;
                    }
                    samples += 1;
                    for axis in [0, 1] {
                        let uv: f64 = share
                            .iter()
                            .zip(uvs)
                            .map(|(share, uv)| share * uv[axis])
                            .sum();
                        let texel = uv * size[axis];
                        let off = (texel - texel.round()).abs();
                        assert!(off > 2.0e-5, "{:?} at {pixel:?}: {texel}", quad.semantic_id);
                    }
                }
            }
        }
    }
    assert!(samples > 40_000, "{samples}");
}

/// A land of pictures with these heights and a cliff wherever they fall.
fn with_cliffs(heights: &[i32]) -> WorldView {
    let mut view = with_pictures(land(ISO, [0, 0], heights, BTreeMap::new(), |_| 0));
    view.stretch.cliff_threshold = Some(12);
    for object in &mut view.objects {
        object.cliff = Some(CliffArt {
            texture: world_texture(STONE),
            rect: None,
        });
    }
    view
}

/// Lays ground with art of its own, which the cliffs then hang from, over the
/// picture of some tiles. The picture fills the gaps between the steps of that
/// art and the edge of the next tile's picture.
fn with_own_art(mut view: WorldView, on: impl Fn([i64; 2]) -> bool) -> WorldView {
    view.ground_layer_ranks = 2;
    let under = view.objects.iter_mut().filter(|object| on(object.tile));
    let over: Vec<_> = under
        .map(|under| {
            let id = SemanticId(under.semantic_id.0 + 1_000);
            let art = world_texture(GRASS);
            WorldObject {
                cliff: under.cliff.take(),
                ..WorldObject::new(id, under.tile, 1, Anchor::Ground, art)
            }
        })
        .collect();
    view.objects.extend(over);
    view
}

/// Asserts that nothing of the background shows, and counts the quads of cliffs.
fn covers_the_background(view: &mut WorldView, provider: &Arc<FakeResourceProvider>) -> usize {
    let mut cliffs = 0;
    // What shows of the background is in its colour.
    let [black, white] = [0.0, 1.0].map(|clear| {
        view.clear_color = [clear, clear, clear, 1.0];
        let scene = compile(view, SceneLimits::default()).unwrap();
        let quads = scene.quads().iter();
        cliffs += quads
            .filter(|quad| quad.resource_id == ResourceId(STONE))
            .count();
        draw(&scene, provider, view.smooth_edges)
    });
    let same = black.rgba8 == white.rgba8;
    assert!(same, "{:?}", view.camera);
    cliffs
}

/// Cliffs hang from the ground above them, reach the one below and meet each
/// other. So do those of a picture and those of ground with art of its own.
#[test]
fn cliffs_leave_no_gap_beside_the_ground() {
    let provider = world_provider().unwrap();
    let mut dice = Dice(12);
    let pictures = with_cliffs(&bumps(&mut dice, &[0, 0, 1, 20, 22, 36]));
    let both = with_own_art(pictures.clone(), |[x, y]| (x + y) % 2 == 0);
    let mut cliffs = 0;
    for mut view in [pictures, both] {
        for zoom in [1.0, 2.0, 0.5, 0.75, 1.1, 1.5, 1.37] {
            view.camera.zoom = zoom;
            view.camera.width = (60.0 * zoom) as u32;
            view.camera.height = (40.0 * zoom) as u32;
            for step in 0..30 {
                view.camera.center = [0; 2].map(|_| 3.5 + 1.5 * dice.share());
                view.smooth_edges = step % 2 == 0;
                cliffs += covers_the_background(&mut view, &provider);
            }
        }
    }
    assert!(cliffs > 4_000, "{cliffs}");
}

/// Two faces side by side in one wall, one of a picture and one of ground with
/// art of its own, meet wherever in a pixel their common side lies.
#[test]
fn a_wall_of_two_kinds_of_ground_has_no_gap() {
    let provider = world_provider().unwrap();
    let row = (SIDE + 2) as usize;
    let heights: Vec<_> = (0..row * row)
        .map(|at| if at / row <= 5 { 40 } else { 0 })
        .collect();
    for picture_first in [true, false] {
        let mut view = with_own_art(with_cliffs(&heights), |[x, _]| (x < 4) != picture_first);
        view.camera.zoom = 1.5;
        for smooth in [false, true] {
            view.smooth_edges = smooth;
            for step in 0..16 {
                // This many sixteenths of a pixel to the right.
                let right = f64::from(step) / 16.0 / (48.0 * 1.5);
                view.camera.center = [3.5 + right, 4.5 - right];
                assert!(covers_the_background(&mut view, &provider) > 0);
            }
        }
    }
}

/// At the right edge of a wide picture as well, each pixel shows its texel.
#[test]
fn wide_pictures_show_the_right_texels_at_their_edges() {
    let provider = Arc::new(FakeResourceProvider::default());
    let picture = numbered(&provider, ISO, 1, [42, 1], 2);
    assert_eq!(picture.texture.width, 4_032);
    // In the middle of the view, its edge runs through the tiles at x - y = 84.
    let origin = [38, -46];
    for mirrored in [false, true] {
        let pictures = BTreeMap::from([(
            0,
            GroundPicture {
                mirrored,
                ..picture
            },
        )]);
        let heights = [0; ((SIDE + 2) * (SIDE + 2)) as usize];
        let mut view = land(ISO, origin, &heights, pictures, |_| 0);
        for zoom in [1.0, 2.0, 3.0, 5.0, 8.0] {
            view.camera.zoom = zoom;
            let scene = compile(&view, SceneLimits::default()).unwrap();
            let frame = draw(&scene, &provider, false);
            assert_eq!(wrong(&view, &frame, 0.0), 0, "zoom {zoom}, {mirrored}");
        }
    }
}

/// Where something lies in a scene whose ground takes it: what changes with its
/// colour.
fn lies(
    scene: &SceneBundle,
    provider: &Arc<FakeResourceProvider>,
    seed: u64,
    amount: CoverAmount,
) -> (FrameOutput, Vec<bool>) {
    let light = scene.light().unwrap();
    let [width, height] = light.size();
    let tiles = (0..width * height).map(|at| {
        // The same for a tile of the world in any light field.
        let [x, y] = [at % width, at / width].map(i64::from);
        let [x, y] = [light.place()[0] + x, light.place()[1] + y];
        let mut dice = Dice(seed ^ (((x + 500) * 1_000 + y + 501) as u64) << 24);
        CoverTile {
            areas: [0; 2],
            second: [0; 4],
            place: [0; 4].map(|_| dice.roll(256) as u8),
            open: [255; 4],
        }
    });
    let tiles: Vec<_> = tiles.collect();
    let land = CoverLand::new(width, height, 1, &tiles).unwrap();
    let land = Arc::new(land);
    let frames = [[255, 0, 0], [0, 0, 255]].map(|tone| {
        let cover = SceneCover {
            land: Arc::clone(&land),
            amounts: [amount; COVER_AREAS],
            kinds: vec![CoverKind {
                holds: 255,
                joints: CoverJoints::None,
                patch_share: 100,
                joint_share: 0,
                grain_share: 78,
                soft: 24,
                trodden: 0,
            }],
            look: CoverLook {
                rim: tone,
                body: tone,
                deep: tone,
                pressed: tone,
            },
            corner: [37, -112],
            cell: 256,
        };
        let covered = with_cover(scene, cover, |_| QuadCover::new(0, 0, CoverWay::Round));
        draw(&covered.unwrap(), provider, false)
    });
    let pixels = frames[0].rgba8.chunks(4).zip(frames[1].rgba8.chunks(4));
    let lies = pixels.map(|(red, blue)| red != blue).collect();
    let [frame, _] = frames;
    (frame, lies)
}

/// What lies on ground takes no notice of its pictures: it closes over them and
/// their edges, and a thin layer lies as on art of its own.
#[test]
fn what_lies_on_pictures_lies_as_on_other_ground() {
    let provider = world_provider().unwrap();
    let mut dice = Dice(21);
    let [mut same, mut thin, mut other] = [0; 3];
    for round in 0..40 {
        let heights = bumps(&mut dice, &[0, 0, 0, 3, 8]);
        let mut pictured = with_pictures(land(ISO, [-3, 4], &heights, BTreeMap::new(), |_| 0));
        pictured.lighting = Some(Lighting::default());
        pictured.camera.center = pictured.camera.center.map(|at| at + dice.share());
        pictured.camera.zoom = [1.0, 2.0, 3.0][round % 3];
        pictured.camera = pictured.camera.on_whole_pixels();
        let mut own = pictured.clone();
        for ground in &mut own.objects {
            let art = world_texture(GRASS);
            *ground = WorldObject::new(ground.semantic_id, ground.tile, 0, Anchor::Ground, art);
        }
        let scenes = [pictured, own].map(|view| compile(&view, SceneLimits::default()).unwrap());
        let closed = CoverAmount {
            least: 179,
            most: 255,
        };
        let (frame, covered) = lies(&scenes[0], &provider, 1, closed);
        let ground = frame.semantic_ids.iter().map(|id| *id != 0);
        assert!(ground.eq(covered), "{round}");
        let amount = CoverAmount {
            least: 20,
            most: 160,
        };
        let seed = 1 + dice.roll(1 << 20);
        let [(frame, covered), (own, expected)] = scenes
            .each_ref()
            .map(|scene| lies(scene, &provider, seed, amount));
        for at in 0..covered.len() {
            // Along its edges, art of its own ends in steps.
            if frame.semantic_ids[at] == own.semantic_ids[at] {
                same += 1;
                thin += usize::from(covered[at]);
                other += usize::from(covered[at] != expected[at]);
            }
        }
    }
    assert!(same > 150_000 && thin > 40_000, "{same} {thin}");
    // The two take the place on a tile from quads of another shape, and round it to
    // a 64th: a pixel between two of them can go either way.
    assert!(other * 500 < same, "{other} of {same}");
}

/// What the world compiler lays on pictures takes no notice of their tint, which
/// may be more than white, nor of which way they are turned: only the ground that
/// still shows does, and it looks as it does where nothing can lie.
#[test]
fn a_compiled_world_lays_the_same_on_every_picture() {
    let provider = world_provider().unwrap();
    let show = |view: &WorldView| {
        let scene = compile(view, SceneLimits::default()).unwrap();
        draw(&scene, &provider, false)
    };
    for lit in [true, false] {
        for fog in [false, true] {
            let view = |most, change: &dyn Fn(&mut GroundPicture)| {
                let mut view = covered_pictures_view(400, 300, most);
                if !lit {
                    view.lighting = None;
                    // Without light, shade alone says how bright slopes are.
                    view.slope_light.strength = 1.0;
                }
                if fog {
                    let known = |at: usize| match at % 10 {
                        0..3 => Visibility::Visible,
                        3..9 => Visibility::Remembered,
                        _ => Visibility::Unseen,
                    };
                    let seen = FogField {
                        origin: [0, 0],
                        width: 10,
                        height: 10,
                        tiles: (0..100).map(known).collect(),
                    };
                    view.fog.insert(0, Arc::new(seen));
                }
                view.ground_pictures.values_mut().for_each(change);
                view
            };
            let what = format!("light {lit}, fog {fog}");
            // Closed, it looks the same whatever is under it, but for the water.
            let closed = |change: &dyn Fn(&mut GroundPicture)| {
                let mut view = view(255, change);
                for amount in &mut view.cover.as_mut().unwrap().amounts {
                    amount.least = 255;
                }
                show(&view).rgba8
            };
            let water: Vec<u32> = view(255, &|_| {})
                .objects
                .iter()
                .filter(|object| object.water.is_some())
                .map(|object| object.semantic_id.0)
                .collect();
            let frame = show(&view(255, &|_| {}));
            let plain = closed(&|picture| picture.tint = [1.0; 3]);
            for other in [
                closed(&|picture| picture.tint = [2.0, 1.5, 1.0]),
                closed(&|picture| picture.tint = [0.5; 3]),
                closed(&|picture| picture.mirrored ^= true),
            ] {
                let mut same = 0;
                for (at, id) in frame.semantic_ids.iter().enumerate() {
                    // All but what shows under the bridge.
                    let ground = *id < 300 && !water.contains(id) && *id > 0;
                    if ground {
                        let own = |frame: &[u8]| [0, 1, 2].map(|part| frame[at * 4 + part]);
                        same += usize::from(own(&plain) == own(&other));
                    }
                }
                let all = frame
                    .semantic_ids
                    .iter()
                    .filter(|id| (1..300).contains(*id) && !water.contains(id));
                let all = all.count();
                assert!(
                    all > 20_000 && same * 100 > all * 93,
                    "{what}: {same} of {all}"
                );
            }
            // With none there, ground of a kind looks as that without.
            let none = view(0, &|picture| picture.tint = [1.25, 1.0, 0.5]);
            let bare = WorldView {
                cover: None,
                ..none.clone()
            };
            let [with, without] = [&none, &bare].map(|view| show(view).rgba8);
            let far = with.iter().zip(&without).map(|(a, b)| a.abs_diff(*b));
            assert!(far.max().unwrap() <= 1, "{what}");
        }
    }
}
