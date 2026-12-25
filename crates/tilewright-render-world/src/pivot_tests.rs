// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Where a pivot puts a picture, and that a followed figure stays put.

#![allow(clippy::float_cmp)]

use super::{
    Anchor, Animation, AnimationError, AnimationFrame, Camera, ContactShadow, Error, GlowEffect,
    HeightField, Lighting, MAXIMUM_PIVOT, ObjectFace, Projection, Projector, RetainedWorld, Shadow,
    Sky, SkyLight, WorldObject, WorldUpdate, WorldView, compile,
    tests::{field, ground, ground_first_view, iso_view, quads_of, reached, sunk, texture},
};
use tilewright_scene::{Quad, SceneLimits, SemanticId, TextureRect};

const FIGURE: u32 = 9;

fn figure(tile: [i64; 2], width: u32, height: u32) -> WorldObject {
    WorldObject::new(
        SemanticId(FIGURE),
        tile,
        3,
        Anchor::Standing,
        texture(2, width, height),
    )
}

/// The object with this pivot in every frame.
fn pivoted(mut object: WorldObject, pivot: Option<[f32; 2]>) -> WorldObject {
    for frame in &mut object.animation.frames {
        frame.pivot = pivot;
    }
    object
}

fn from_above(mut view: WorldView) -> WorldView {
    view.camera.projection = Projection::TopDown { tile_size: 32 };
    view
}

fn left_top(quad: &Quad) -> [f32; 2] {
    quad.positions[0]
}

#[test]
fn a_body_stays_on_its_column_through_frames_of_other_widths() {
    let walking = |pivot| {
        let mut object = figure([0, 0], 1, 1);
        object.animation = Animation::uniform(
            [33, 29, 33, 36]
                .into_iter()
                .zip(2..)
                .map(|(width, id)| texture(id, width, 48)),
            100,
            0,
        );
        object.contact = Some(ContactShadow {
            radius: 0.3,
            strength: 0.5,
        });
        object.shadow = Some(Shadow {
            height: 40.0,
            radius: 0.3,
            strength: 1.0,
        });
        let mut view = iso_view(
            vec![ground(1, [0, 0]), ground(2, [1, 0]), pivoted(object, pivot)],
            HeightField::empty(),
        );
        view.camera.width = 400;
        view.camera.height = 400;
        view.lighting = Some(Lighting {
            tile_height: 28.0,
            ..Lighting::default()
        });
        let mut sky = Sky::default();
        sky.lights[0] = Some(SkyLight {
            toward: [-1.0, 0.0, 1.0],
            next: None,
            blend: 0.0,
            color: [0.5; 3],
            softness: 0.0,
        });
        view.sky = Some(sky);
        view
    };
    // The body is 24 px from the left edge of every frame.
    let body = |view: &WorldView, clock: u64| {
        let mut view = view.clone();
        view.clock_millis = clock;
        let scene = compile(&view, SceneLimits::default()).unwrap();
        let quads = quads_of(&view, FIGURE);
        let [contact, art] = quads.as_slice() else {
            panic!("{quads:?}");
        };
        let column = left_top(art)[0] + 24.0 * view.camera.zoom;
        (column, contact.positions, scene.light().cloned())
    };
    for zoom in [1.0, 2.0, 3.0] {
        for project in [|view| view, from_above] {
            let mut steady = project(walking(Some([24.0, 48.0])));
            let mut sliding = project(walking(None));
            (steady.camera.zoom, sliding.camera.zoom) = (zoom, zoom);
            let first = body(&steady, 0);
            // The front corner of the tile, where the art is anchored, or
            // the middle of its front edge.
            assert_eq!(first.0, 200.0, "zoom {zoom}");
            for clock in [100, 200, 300] {
                assert_eq!(body(&steady, clock), first, "zoom {zoom}, clock {clock}");
            }
            assert_ne!(body(&sliding, 0).0, body(&sliding, 100).0);
            // The shadows lie where they do without a pivot.
            let (_, contact, light) = body(&sliding, 0);
            assert_eq!((contact, light), (first.1, first.2));
        }
    }
}

#[test]
fn a_pivot_is_the_bottom_centre_unless_it_says_otherwise() {
    for (width, height) in [(40, 60), (33, 47)] {
        #[allow(clippy::cast_precision_loss)]
        let bottom_centre = [width as f32 / 2.0, height as f32];
        for zoom in [0.75, 1.0, 2.0, 3.3, 4.0] {
            let mut object = figure([0, 0], width, height);
            object.scale = [2.0, 0.5];
            object.offset_px = [3.3, -2.0];
            object.rotation_degrees = 20.0;
            object.glow = Some(GlowEffect {
                color: [1.0; 4],
                radius_px: 3.0,
                pulse_millis: 0,
            });
            let mut plain = iso_view(vec![object], HeightField::empty());
            plain.camera.zoom = zoom;
            for project in [|view| view, from_above] {
                let plain = project(plain.clone());
                let mut named = plain.clone();
                named.objects[0] = pivoted(named.objects[0].clone(), Some(bottom_centre));
                let [plain, named] = [plain, named].map(|view| quads_of(&view, FIGURE));
                assert_eq!(plain.len(), 2);
                if [2.0, 4.0].contains(&zoom) {
                    assert_eq!(plain, named);
                    continue;
                }
                // At other sizes the pivot is snapped instead of the corner.
                for (plain, named) in plain.iter().zip(&named) {
                    let corners = plain.positions.as_flattened().iter();
                    assert!(
                        corners
                            .zip(named.positions.as_flattened())
                            .all(|(plain, named)| (plain - named).abs() < 1.01)
                    );
                }
            }
        }
    }
}

#[test]
fn a_pivot_scales_with_the_art_and_moves_its_glow() {
    let mut object = figure([0, 0], 20, 30);
    object.scale = [2.0, 0.5];
    object.glow = Some(GlowEffect {
        color: [1.0; 4],
        radius_px: 4.0,
        pulse_millis: 0,
    });
    let corners = |pivot| {
        let mut view = iso_view(vec![pivoted(object.clone(), pivot)], HeightField::empty());
        view.camera.zoom = 2.0;
        view.camera.width = 960;
        view.camera.height = 960;
        let quads = quads_of(&view, FIGURE);
        assert_eq!(quads.len(), 2);
        [left_top(&quads[0]), left_top(&quads[1])]
    };
    let before = corners(None);
    // From (10, 30) by 7 px to the left and 4 down, outside the art.
    let after = corners(Some([17.0, 26.0]));
    let outside = corners(Some([-3.0, 50.0]));
    for (before, (after, outside)) in before.into_iter().zip(after.into_iter().zip(outside)) {
        assert_eq!(after, [before[0] - 28.0, before[1] + 4.0]);
        assert_eq!(outside, [before[0] + 52.0, before[1] - 20.0]);
    }
}

/// The texel of the untrimmed 33 × 48 art that each pixel centre along an
/// axis takes from a frame trimmed by `cut` px, as renderers work it out.
fn texels(quad: &Quad, axis: usize, cut: u32) -> Vec<(u32, u32)> {
    let (start, end) = (quad.positions[0][axis], quad.positions[2][axis]);
    #[allow(clippy::cast_precision_loss)]
    let size = ([33, 48][axis] - cut) as f32;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_precision_loss,
        clippy::cast_sign_loss
    )]
    (0..400_u32)
        .filter(|pixel| (start..end).contains(&(*pixel as f32 + 0.5)))
        .map(|pixel| {
            let along = (pixel as f32 + 0.5 - start) / (end - start);
            (pixel, (along * size).floor() as u32 + cut)
        })
        .collect()
}

/// Frames that show parts of one picture and name one point of it put every
/// texel on the same pixels, also where a texel is not a whole number of
/// pixels wide. This reads the compiled places, before renderers round each
/// edge to 1/256 px. That can still move a row or column at zooms with many
/// decimals, such as 1.3797.
#[test]
fn trimmed_frames_hold_still_at_every_size() {
    for (zoom, scale) in [
        (1.0, 1.0),
        (3.0, 1.0),
        (1.0, 0.75),
        (1.1, 1.0),
        (1.25, 1.0),
        (1.5, 1.0),
        (1.5, 1.5),
        (2.0, 1.3),
        (0.6, 1.0),
    ] {
        for project in [|view| view, from_above] {
            for camera in 0..40 {
                let shown = |cut: u32| {
                    let mut object = figure([0, 0], 33, 48);
                    let rect = TextureRect {
                        x: cut,
                        y: cut,
                        width: 33 - cut,
                        height: 48 - cut,
                    };
                    #[allow(clippy::cast_precision_loss)]
                    let pivot = [16.0 - cut as f32, 45.5 - cut as f32];
                    object.animation.frames = vec![AnimationFrame {
                        pivot: Some(pivot),
                        ..AnimationFrame::part(texture(2, 33, 48), rect, 0)
                    }];
                    object.scale = [scale; 2];
                    let mut view = project(iso_view(vec![object], HeightField::empty()));
                    view.camera.zoom = zoom;
                    view.camera.center[0] += f64::from(camera) * 0.013;
                    (view.camera.width, view.camera.height) = (400, 400);
                    quads_of(&view, FIGURE)[0]
                };
                let whole = shown(0);
                for cut in 1..=5 {
                    let trimmed = shown(cut);
                    for axis in [0, 1] {
                        let mut expected = texels(&whole, axis, 0);
                        expected.retain(|(_, texel)| *texel >= cut);
                        assert_eq!(
                            texels(&trimmed, axis, cut),
                            expected,
                            "zoom {zoom}, scale {scale}, camera {camera}, {cut} px, axis {axis}"
                        );
                    }
                }
            }
        }
    }
}

/// Without shadows, a pivot does what an offset does: turned and scaled art
/// takes its light where it lies, also when all of it lies to one side of the
/// front corner that light bends at.
#[test]
fn a_pivot_moves_the_picture_as_an_offset_does() {
    for footprint in [[1, 1], [2, 1], [1, 3]] {
        for degrees in [0.0, 30.0] {
            for [right, down] in [[0.0, 0.0], [7.0, -4.0], [-60.0, 0.0], [90.0, 25.0]] {
                let mut object = figure([0, 0], 20, 40);
                object.footprint = footprint;
                object.rotation_degrees = degrees;
                object.scale = [2.0, 0.5];
                object.show_through = 0.5;
                let mut moved = object.clone();
                moved.offset_px = [right * 2.0, down * 0.5];
                let moved_by_pivot = pivoted(object, Some([10.0 - right, 40.0 - down]));
                let quads = |object| {
                    let mut view = iso_view(vec![object], HeightField::empty());
                    view.camera.zoom = 2.0;
                    view.camera.width = 960;
                    view.camera.height = 480;
                    view.lighting = Some(Lighting::default());
                    quads_of(&view, FIGURE)
                };
                let quads = [quads(moved), quads(moved_by_pivot)];
                assert!(!quads[0].is_empty());
                assert_eq!(quads[0], quads[1], "{footprint:?} {degrees} {right} {down}");
            }
        }
    }
}

#[test]
fn a_placed_picture_turns_around_its_own_centre() {
    let middle = |degrees: f32| {
        let mut object = pivoted(figure([0, 0], 20, 40), Some([2.0, 36.0]));
        object.rotation_degrees = degrees;
        let quad = quads_of(&iso_view(vec![object], HeightField::empty()), FIGURE)[0];
        let sum = |axis: usize| quad.positions.iter().map(|point| point[axis]).sum::<f32>();
        [sum(0) / 4.0, sum(1) / 4.0]
    };
    let upright = middle(0.0);
    assert_eq!(upright, [48.0 - 2.0 + 10.0, 44.0 - 36.0 + 20.0]);
    for degrees in [30.0, 90.0, 215.0] {
        let turned = middle(degrees);
        assert!(
            (0..2).all(|axis| (turned[axis] - upright[axis]).abs() < 1.0e-3),
            "{degrees}: {turned:?}"
        );
    }
}

/// The corners of the quads of a ground tile whose art is `parts` of a 48 × 23
/// picture, each with its left edge and width.
fn laid(parts: &[(u32, u32)], heights: HeightField, zoom: f32) -> Vec<[[f32; 2]; 4]> {
    let objects = parts.iter().zip(1..).map(|((left, width), id)| {
        let mut object = ground(id, [0, 0]);
        let rect = TextureRect {
            x: *left,
            y: 0,
            width: *width,
            height: 23,
        };
        #[allow(clippy::cast_precision_loss)]
        let pivot = [24.0 - *left as f32, 23.0];
        object.animation.frames = vec![AnimationFrame {
            pivot: Some(pivot),
            ..AnimationFrame::part(texture(1, 48, 23), rect, 0)
        }];
        object
    });
    let mut view = iso_view(objects.collect(), heights);
    view.camera.zoom = zoom;
    view.camera.width = 640;
    view.camera.height = 640;
    compile(&view, SceneLimits::default())
        .unwrap()
        .quads()
        .iter()
        .map(|quad| quad.positions)
        .collect()
}

#[test]
fn narrow_ground_art_lies_where_its_pivot_says() {
    for zoom in [1.0, 1.5, 3.0] {
        // Flat: two parts of the art fill the place of the whole.
        let flat = HeightField::empty;
        let whole = laid(&[(0, 48)], flat(), zoom);
        let parts = laid(&[(0, 14), (14, 34)], flat(), zoom);
        assert_eq!((whole.len(), parts.len()), (1, 2));
        assert_eq!(parts[0][0], whole[0][0]);
        assert_eq!(parts[0][1], parts[1][0]);
        assert_eq!(parts[1][2], whole[0][2]);
        // Without a pivot it would be in the middle.
        let mut plain = ground(1, [0, 0]);
        plain.animation = Animation::still(texture(1, 14, 23));
        let mut view = iso_view(vec![plain], flat());
        view.camera.zoom = zoom;
        view.camera.width = 640;
        view.camera.height = 640;
        assert_ne!(quads_of(&view, 1)[0].positions[0], whole[0][0]);

        // Bent: halves of the art meet the corners of the whole's mesh.
        let bent = || field([0, 0], 2, 2, &[Some(0), Some(9), Some(4), Some(2)]);
        let whole = laid(&[(0, 48)], bent(), zoom);
        let halves = laid(&[(0, 24), (24, 24)], bent(), zoom);
        assert_eq!((whole.len(), halves.len()), (16, 32));
        for corner in whole.iter().flatten() {
            assert!(
                halves.iter().flatten().any(|other| {
                    (0..2).all(|axis| (corner[axis] - other[axis]).abs() < 1.0e-3)
                }),
                "zoom {zoom}: {corner:?}"
            );
        }
    }
}

/// Art 16 px high is cut into rows of 4 px where it bends, so a pivot 4 px
/// higher puts each row where the next one was.
#[test]
fn ground_art_lies_as_low_as_its_pivot_says() {
    for zoom in [1.0, 1.5, 3.0] {
        for heights in [[0; 4], [0, 9, 4, 2]] {
            let quads = |down: f32| {
                let mut tile = ground(1, [0, 0]);
                tile.animation = Animation::still(texture(1, 48, 16));
                let heights = field([0, 0], 2, 2, &heights.map(Some));
                let mut view = iso_view(vec![pivoted(tile, Some([24.0, down]))], heights);
                view.camera.zoom = zoom;
                (view.camera.width, view.camera.height) = (640, 640);
                quads_of(&view, 1)
            };
            let (low, lower) = (quads(16.0), quads(12.0));
            let pairs: Vec<_> = if heights == [0; 4] {
                assert_eq!((low.len(), lower.len()), (1, 1));
                let mut moved = low[0].positions;
                for corner in &mut moved {
                    corner[1] += 4.0 * zoom;
                }
                vec![(lower[0].positions, moved)]
            } else {
                assert_eq!((low.len(), lower.len()), (16, 16));
                let next = low[4..].iter().map(|quad| quad.positions);
                lower.iter().map(|quad| quad.positions).zip(next).collect()
            };
            for (is, should) in pairs {
                assert!(
                    is.as_flattened()
                        .iter()
                        .zip(should.as_flattened())
                        .all(|(is, should)| (is - should).abs() < 1.0e-3),
                    "zoom {zoom}: {is:?}, {should:?}"
                );
            }
        }
    }
}

/// Frames of one size are checked each by itself if their pivots differ.
#[test]
fn a_frame_whose_pivot_reaches_too_far_is_refused_at_every_clock() {
    let compiled = |pivots: &[f32], clock_millis| {
        let mut tile = ground(1, [0, 0]);
        tile.animation = Animation::uniform(pivots.iter().map(|_| texture(1, 48, 23)), 100, 0);
        for (frame, across) in tile.animation.frames.iter_mut().zip(pivots) {
            frame.pivot = Some([*across, 23.0]);
        }
        let heights = field([0, 0], 2, 2, &[Some(0), Some(9), Some(4), Some(2)]);
        let mut view = iso_view(vec![tile], heights);
        view.clock_millis = clock_millis;
        view.camera.zoom = 8.0;
        let limits = SceneLimits {
            maximum_dimension: 1_024,
            ..SceneLimits::default()
        };
        compile(&view, limits).map(|_| ())
    };
    for clock in [0, 100] {
        assert_eq!(compiled(&[24.0, 20.0], clock), Ok(()));
        assert_eq!(
            compiled(&[24.0, MAXIMUM_PIVOT], clock),
            Err(Error::InvalidValue)
        );
    }
}

/// Light bends at the front corner of several tiles, so the art is cut there,
/// and the wider side counts towards the largest span.
#[test]
fn the_sides_of_lit_art_are_as_wide_as_its_pivot_makes_them() {
    let compiled = |across: f32| {
        let mut object = pivoted(figure([0, 0], 1_000, 40), Some([across, 40.0]));
        object.footprint = [1, 3];
        #[allow(clippy::cast_precision_loss)]
        let widest = SceneLimits::default().maximum_dimension as f32;
        object.scale = [widest * 0.0015, 1.0];
        let mut view = iso_view(vec![object], HeightField::empty());
        view.lighting = Some(Lighting::default());
        compile(&view, SceneLimits::default()).map(|_| ())
    };
    assert_eq!(compiled(500.0), Ok(()));
    assert_eq!(compiled(0.0), Err(Error::InvalidValue));
    assert_eq!(compiled(1_000.0), Err(Error::InvalidValue));
}

#[test]
fn pivots_that_cannot_apply_are_refused() {
    let compiled = |view: &WorldView| compile(view, SceneLimits::default()).map(|_| ());
    let refused = Err(Error::InvalidValue);
    let stands = |pivot| {
        iso_view(
            vec![pivoted(figure([0, 0], 8, 8), Some(pivot))],
            HeightField::empty(),
        )
    };
    assert_eq!(compiled(&stands([MAXIMUM_PIVOT, -MAXIMUM_PIVOT])), Ok(()));
    for pivot in [
        [f32::NAN, 0.0],
        [0.0, f32::INFINITY],
        [0.0, MAXIMUM_PIVOT + 1.0],
    ] {
        let view = stands(pivot);
        assert_eq!(compiled(&view), refused, "{pivot:?}");
        let error = view.objects[0]
            .animation
            .validate(SceneLimits::default())
            .unwrap_err();
        assert_eq!(error, AnimationError::InvalidPivot { frame: 0 });
        assert!(error.to_string().starts_with("frames[0]: pivot"), "{error}");
    }
    // Ground takes one where it lies on its tile unstretched only.
    let tile = pivoted(ground(1, [0, 0]), Some([20.0, 23.0]));
    let view = iso_view(vec![tile], HeightField::empty());
    assert_eq!(compiled(&view), Ok(()));
    assert_eq!(compiled(&from_above(view)), refused);
    // Faces are drawn instead of the picture.
    let mut wall = figure([0, 0], 8, 8);
    wall.faces = vec![ObjectFace {
        texture: texture(2, 8, 8),
        rect: None,
        corners: [
            [0.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, 8.0],
            [0.0, 1.0, 8.0],
        ],
        uvs: [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
        normals: [[0.0; 3]; 4],
        shade: [1.0; 4],
        alpha: 1.0,
        light_tile: [0, 0],
        wall_top: false,
        corner_light: false,
        tint: [1.0; 3],
        limit: 2.0,
        side: None,
    }];
    let mut view = iso_view(vec![wall.clone()], HeightField::empty());
    assert_eq!(compiled(&view), Ok(()));
    view.objects = vec![pivoted(wall, Some([4.0, 8.0]))];
    assert_eq!(compiled(&view), refused);
}

#[test]
fn a_pivot_moves_what_ground_reaches() {
    let first = |pivots: [f32; 2]| {
        let mut tile = ground(1, [1, 0]);
        tile.animation = Animation::uniform([texture(1, 48, 23); 2], 100, 0);
        for (frame, across) in tile.animation.frames.iter_mut().zip(pivots) {
            frame.pivot = Some([across, 23.0]);
        }
        let view = ground_first_view(
            vec![sunk(20, 40), tile, ground(2, [2, -1]), ground(3, [-1, 2])],
            HeightField::empty(),
        );
        Projector::new(&view, SceneLimits::default())
            .ground_first(&view, &view.objects.iter().collect::<Vec<_>>())[1..]
            .to_vec()
    };
    assert_eq!(first([24.0, 24.0]), [false, true, true]);
    // To either side, in any frame. The furthest counts for all ground.
    for pivots in [[64.0, 24.0], [24.0, 64.0], [24.0, -16.0]] {
        assert_eq!(first(pivots), [false, false, false], "{pivots:?}");
    }
}

#[test]
fn a_pivot_moves_what_art_reaches() {
    let flat = HeightField::empty;
    // Its middle lies 40 px to either side, as with an offset.
    let moved = |aside: f32| pivoted(sunk(20, 40), Some([10.0 - aside, 40.0]));
    assert_eq!(
        reached(moved(0.0), 1.0, flat()),
        reached(sunk(20, 40), 1.0, flat())
    );
    assert_eq!(reached(moved(40.0), 1.0, flat())[1..], [false, false, true]);
    assert_eq!(reached(moved(-40.0), 1.0, flat())[1..], [true, true, false]);
    // Any frame counts, whichever shows.
    let mut both = moved(40.0);
    both.animation.frames.extend(moved(-40.0).animation.frames);
    assert_eq!(reached(both, 1.0, flat())[1..], [false, false, false]);
    // Its shadow stays, and still reaches the tile beside it.
    let mut shaded = moved(-40.0);
    shaded.contact = Some(ContactShadow {
        radius: 0.5,
        strength: 1.0,
    });
    assert_eq!(reached(shaded, 1.0, flat())[1..], [false, true, false]);
}

#[test]
fn setting_changing_and_removing_a_pivot_equals_sending_the_object_anew() {
    let camera = Camera {
        width: 320,
        height: 240,
        ..iso_view(Vec::new(), HeightField::empty()).camera
    };
    let filled = |pivot| {
        let mut update = WorldUpdate::default();
        for (id, tile) in (1..).zip((-2..3).flat_map(|x| (-2..3).map(move |y| [x, y]))) {
            update.put(ground(id + 100, tile));
        }
        let mut figure = pivoted(sunk(20, 40), pivot);
        figure.semantic_id = SemanticId(FIGURE);
        update.put(figure);
        update
    };
    let mut world = RetainedWorld::new(camera, SceneLimits::default());
    world.frame(filled(None), camera, 0).unwrap();
    let mut seen = Vec::new();
    for pivot in [Some([50.0, 40.0]), Some([-30.0, 30.0]), None] {
        let mut update = WorldUpdate::default();
        let mut figure = world.object(SemanticId(FIGURE)).unwrap().clone();
        figure.animation.frames[0].pivot = pivot;
        update.put(figure);
        let kept = world.frame(update, camera, 0).unwrap();
        let mut fresh = RetainedWorld::new(camera, SceneLimits::default());
        let fresh = fresh.frame(filled(pivot), camera, 0).unwrap();
        assert_eq!(kept.quads(), fresh.quads(), "{pivot:?}");
        assert_eq!(
            kept.quads(),
            compile(&world.view(), SceneLimits::default())
                .unwrap()
                .quads()
        );
        seen.push(kept.quads().to_vec());
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2]);
}

/// A figure walks and the camera follows it, over windows of even and odd
/// sizes. Its edge often lies exactly between two pixels, but for the rounding
/// of its offset to `f32` and of the camera's sums.
#[test]
fn a_followed_figure_keeps_its_pixels() {
    let mut ties = 0;
    for project in [|view| view, from_above] {
        for zoom in [1.0, 2.0, 3.0, 8.0] {
            for (width, height) in [(400, 300), (401, 300), (400, 301), (401, 301)] {
                for art in [33, 36] {
                    let mut view = project(iso_view(
                        vec![figure([103, -58], art, 48)],
                        HeightField::empty(),
                    ));
                    (view.camera.zoom, view.camera.width, view.camera.height) =
                        (zoom, width, height);
                    let mut first = None;
                    for step in 0..600 {
                        let [east, south] = [0.37, 0.93].map(|way| f64::from(step) / 599.0 * way);
                        #[allow(clippy::cast_possible_truncation)]
                        let offset = match view.camera.projection {
                            Projection::Isometric { .. } => {
                                [(east - south) * 24.0, (east + south) * 12.0]
                            }
                            Projection::TopDown { .. } => [east * 32.0, south * 32.0],
                        }
                        .map(|value| value as f32);
                        view.objects[0].offset_px = offset;
                        view.camera.center = [103.5 + east, -57.5 + south];
                        let place = quads_of(&view, FIGURE)[0].positions;
                        let first = *first.get_or_insert(place);
                        assert_eq!(
                            place, first,
                            "zoom {zoom}, {width} × {height}, art {art}, step {step}"
                        );
                    }
                    ties += 1;
                }
            }
        }
    }
    assert_eq!(ties, 64);
}

#[test]
fn ground_keeps_its_rows_while_the_camera_moves_sideways() {
    for (zoom, height) in [(1.0, 300), (2.0, 301), (3.0, 300)] {
        let mut view = iso_view(vec![ground(1, [1_007, 5])], HeightField::empty());
        (view.camera.zoom, view.camera.height) = (zoom, height);
        view.camera.width = 640;
        let mut rows = std::collections::BTreeSet::new();
        for step in 0..600 {
            let aside = f64::from(step) / 599.0 * 0.73;
            view.camera.center = [1_006.1 + aside, 5.4 - aside];
            let quad = quads_of(&view, 1)[0];
            rows.insert(quad.positions[0][1].to_bits());
        }
        assert_eq!(rows.len(), 1, "zoom {zoom}, height {height}");
    }
}
