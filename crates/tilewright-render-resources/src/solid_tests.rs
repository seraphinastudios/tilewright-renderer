// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::solid::{sine_cosine, turned};
use crate::{
    MIDDLE_DEPTH, OutsidePicture, Rgba8Image, SolidCorner, SolidPicture, SolidTriangle, SolidView,
    Spot, place_on_sprite,
};
use sha2::{Digest, Sha256};
use tilewright_scene::{
    Digest256, MAXIMUM_RANK, MAXIMUM_SCALE, ResourceId, SCALE_STEPS, SemanticId, SolidArt,
    SolidCamera, SolidMarks, SolidReading, SolidSprite, Stands, TextureRect,
};

const TILE: i64 = 65_536;

/// The view of an isometric world: 24 times the square root of 2 pixels for a tile side.
const ISOMETRIC: SolidCamera = SolidCamera {
    middle: [0; 3],
    turn: 57_344,
    tilt: 3_000,
    scale: 142_359_398,
};

#[test]
#[allow(clippy::cast_precision_loss)]
fn sines_are_right_and_the_same_everywhere() {
    let mut all = Sha256::new();
    for turn in 0..=u16::MAX {
        let ways = turned(turn);
        let angle = f64::from(turn) / 65_536.0 * std::f64::consts::TAU;
        for (way, exact) in ways.into_iter().zip([angle.sin(), angle.cos()]) {
            let off = way as f64 / f64::from(1 << 30) - exact;
            assert!(off.abs() < 1e-9, "{turn}: {off}");
            all.update(way.to_le_bytes());
        }
    }
    let digest = all.finalize();
    let first = u64::from_be_bytes(*digest.first_chunk().unwrap());
    assert_eq!(first, 0x0e0d_3c63_7b98_e49e);
    let one = 1 << 30;
    assert_eq!(
        [0, 16_384, 32_768, 49_152].map(turned),
        [[0, one], [one, 0], [0, -one], [-one, 0]]
    );
    // 30 degrees: exactly a half.
    assert_eq!(sine_cosine(73_728_000 / 12)[0], one / 2);
}

#[test]
fn an_isometric_tile_is_twice_as_wide_as_high() {
    let view = SolidView::new(&ISOMETRIC, 101, 60);
    let at = |x, y, z| view.project([x * TILE, y * TILE, z * TILE]);
    let middle = at(0, 0, 0);
    let pixels = |x: i64, y: i64| (50 * 256 + x * 256, 30 * 256 + y * 256);
    assert_eq!(
        ((middle.x, middle.y), middle.depth),
        (pixels(0, 0), MIDDLE_DEPTH * 256)
    );
    for (x, z) in [(1, 0), (0, 1), (-3, 5), (90, -70), (900, 850)] {
        let corner = at(x, 0, z);
        assert_eq!(
            (corner.x, corner.y),
            pixels(24 * (x - z), 12 * (x + z)),
            "{x} {z}"
        );
    }
    // To the south-east is nearer, and so is up.
    assert!(at(1, 0, 1).depth > middle.depth && at(0, 1, 0).depth > middle.depth);
    assert_eq!(at(1, 0, -1).depth, middle.depth);
    // Straight down, one tile side up is one tile side nearer.
    let down = SolidView::new(
        &SolidCamera {
            tilt: 9_000,
            ..ISOMETRIC
        },
        8,
        8,
    );
    let near = down.project([0, TILE, 0]);
    assert_eq!((near.x, near.y), (4 * 256, 4 * 256));
    assert_eq!(near.depth, (MIDDLE_DEPTH + 16_384) * 256);
}

#[test]
fn turns_go_clockwise() {
    let north = SolidCamera {
        turn: 0,
        ..ISOMETRIC
    };
    let ways = |turn| {
        let view = SolidView::new(&SolidCamera { turn, ..north }, 0, 0);
        // Where east shows, and where north does.
        [[TILE, 0, 0], [0, 0, -TILE]].map(|place| {
            let corner = view.project(place);
            (corner.x.signum(), corner.y.signum())
        })
    };
    assert_eq!(ways(0), [(1, 0), (0, -1)]);
    // Looking east, east is ahead and north to the left.
    assert_eq!(ways(16_384), [(0, -1), (-1, 0)]);
    assert_eq!(ways(32_768), [(-1, 0), (0, 1)]);
}

#[test]
fn a_moving_camera_keeps_every_pixel() {
    let places = [[TILE / 3, 700, 5_000], [-90_000, TILE, 123_456]];
    let view = |x: i32| {
        let camera = SolidCamera {
            middle: [x, 0, 77],
            turn: 12_345,
            ..ISOMETRIC
        };
        let view = SolidView::new(&camera, 64, 64);
        places.map(|place| view.project(place))
    };
    let first = view(0);
    for x in 1..600 {
        let [one, other] = view(x);
        let way = |to: SolidCorner, from: SolidCorner| {
            [to.x - from.x, to.y - from.y, to.depth - from.depth]
        };
        // Whole pixels and whole steps of depth.
        let moved = way(one, first[0]);
        assert_eq!(moved, moved.map(|by| by / 256 * 256), "{x}");
        assert_eq!(way(other, first[1]), moved);
    }
}

/// Where a place shows, worked out with numbers that cannot overflow.
fn exactly(steps: &crate::SolidSteps, own: [i32; 3]) -> [i128; 3] {
    std::array::from_fn(|axis| {
        let along = steps.ways[axis].iter().zip(own);
        let sum: i128 = along
            .map(|(way, own)| i128::from(*way) * i128::from(own))
            .sum();
        (i128::from(steps.start[axis]) + sum) >> [28, 28, 24][axis]
    })
}

#[test]
fn things_at_the_limits_of_a_scene_lie_where_they_should() {
    // The farthest place, the largest scale, and a point as far out as the coarsest
    // grid allows.
    let far = [i32::MIN, 0, i32::MAX];
    let reach = 128 * 65_536;
    let points = [-reach, 0, reach - 1];
    let every =
        |parts: [i32; 3]| (0..27).map(move |at| [parts[at % 3], parts[at / 3 % 3], parts[at / 9]]);
    let mut seen = 0;
    for turn in [0, 5_000, 8_192, 16_384, 57_344] {
        for (tilt, scale) in [(0, MAXIMUM_SCALE), (3_000, u32::MAX), (9_000, 1)] {
            for middle in every(far) {
                let view = SolidView::new(
                    &SolidCamera {
                        middle,
                        turn,
                        tilt,
                        scale,
                    },
                    8_192,
                    8_192,
                );
                // Beside the camera everything shows, wherever that is.
                let near = middle.map(|part| part.saturating_add(9).saturating_sub(18));
                let steps = view.steps(near, turn.wrapping_mul(3)).unwrap();
                for own in every(points) {
                    let corner = steps.corner(own);
                    let depth = corner.depth - MIDDLE_DEPTH * 256;
                    let found = [corner.x, corner.y, depth].map(i128::from);
                    assert_eq!(found, exactly(&steps, own));
                    // Within reach of a card's 32 bits, and of what is drawn.
                    assert!(found.iter().all(|part| part.abs() < 1 << 30));
                }
                // The other end of the world is not in the picture.
                let other = middle.map(|part| if part < 0 { i32::MAX } else { i32::MIN });
                if scale > 1 {
                    assert_eq!(view.steps(other, 0), Err(OutsidePicture));
                }
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 5 * 3 * 27);
}

#[test]
fn a_corner_between_two_subpixels_goes_right_and_down() {
    // A step of a place is half a subpixel here.
    let camera = SolidCamera {
        turn: 0,
        tilt: 0,
        scale: 128 * SCALE_STEPS,
        ..ISOMETRIC
    };
    let steps = SolidView::new(&camera, 0, 0).steps([0; 3], 0).unwrap();
    let halves = [(-3, -1), (-2, -1), (-1, 0), (0, 0), (1, 1), (2, 1), (3, 2)];
    for (half, whole) in halves {
        assert_eq!(steps.corner([half, 0, 0]).x, whole);
        assert_eq!(steps.corner([0, -half, 0]).y, whole);
    }
}

#[test]
fn a_thing_is_outside_only_where_nothing_of_it_shows() {
    let camera = SolidCamera {
        turn: 0,
        tilt: 0,
        scale: MAXIMUM_SCALE,
        ..ISOMETRIC
    };
    let view = SolidView::new(&camera, 0, 0);
    // From here on `steps` gives nothing: 2 to the power of 30 subpixels to the right,
    // or 4,096 tile sides of depth. Points reach 128 tile sides from there.
    for (axis, last) in [(0, 8_192 * 4_096 - 4), (2, 4_096 * 4_096 - 1)] {
        for way in [-1, 1] {
            let mut place = [0; 3];
            place[axis] = way * last;
            let steps = view.steps(place, 0).unwrap();
            for own in [-128 * 65_536, 128 * 65_536] {
                let corner = steps.corner([own, 0, own]);
                if axis == 0 {
                    let beside = [corner, SolidCorner { y: 9, ..corner }];
                    let first = SolidCorner {
                        x: 0,
                        y: 0,
                        ..corner
                    };
                    assert!(SolidTriangle::new([beside[0], beside[1], first]).is_none());
                } else {
                    assert!(!(1..2 * MIDDLE_DEPTH * 256).contains(&corner.depth));
                }
            }
            place[axis] = way * (last + 8);
            assert_eq!(view.steps(place, 0), Err(OutsidePicture));
        }
    }
}

fn corner(x: i64, y: i64, depth: i64) -> SolidCorner {
    SolidCorner {
        x,
        y,
        depth: (MIDDLE_DEPTH + depth) * 256,
    }
}

#[test]
fn neighbours_share_no_pixel_and_leave_none_out() {
    // A fan around a point that is a pixel's middle, with corners on others.
    let middle = corner(8 * 256 + 128, 8 * 256 + 128, 0);
    let around = [
        (128, 128),
        (2_000, 40),
        (4_224, 128),
        (4_100, 2_176),
        (4_224, 4_224),
        (2_176, 4_224),
        (128, 4_000),
        (30, 2_176),
    ]
    .map(|(x, y)| corner(x, y, 0));
    let mut hits = [0_u8; 256];
    for (at, from) in around.into_iter().enumerate() {
        let to = around[(at + 1) % around.len()];
        for corners in [[middle, from, to], [to, middle, from]] {
            let triangle = SolidTriangle::new(corners).unwrap();
            assert!(!triangle.front());
            triangle.for_each_pixel(16, 16, |pixel| {
                hits[(pixel.y * 16 + pixel.x) as usize] += 1;
                assert!((pixel.weights.iter().sum::<f64>() - 1.0).abs() < 1e-12);
            });
        }
    }
    // Twice, as each triangle came twice.
    for y in 1..15 {
        for x in 1..15 {
            assert_eq!(hits[y * 16 + x], 2, "{x} {y}");
        }
    }
    assert!(SolidTriangle::new([middle; 3]).is_none());
    assert!(SolidTriangle::new([middle, around[0], corner(1 << 30, 0, 0)]).is_none());
    // One whose corners are a million pixels away covers all of the picture.
    let far = 1 << 28;
    let corners = [(-far, -far), (far, -far), (0, far)].map(|(x, y)| corner(x, y, 0));
    let mut covered = 0;
    let triangle = SolidTriangle::new(corners).unwrap();
    triangle.for_each_pixel(16, 16, |_| covered += 1);
    assert_eq!(covered, 256);
}

#[test]
#[allow(clippy::float_cmp)]
fn depth_and_weights_follow_the_corners() {
    // In a plane: 2 steps nearer a pixel to the right, 3 further away a pixel down.
    let plane = |x: i64, y: i64| corner(x * 256 + 128, y * 256 + 128, 2 * x - 3 * y);
    let corners = [plane(0, 9), plane(9, 9), plane(0, 0)];
    let triangle = SolidTriangle::new(corners).unwrap();
    assert!(triangle.front());
    let mut seen = 0;
    triangle.for_each_pixel(16, 16, |pixel| {
        seen += 1;
        let (x, y) = (i64::from(pixel.x), i64::from(pixel.y));
        assert_eq!(i64::from(pixel.depth), MIDDLE_DEPTH + 2 * x - 3 * y);
        let across = pixel.weights[1] * 9.0;
        assert!((across - f64::from(pixel.x)).abs() < 1e-9);
    });
    assert!(seen > 30);
    assert_eq!(triangle.slope([-27.0, -9.0, 0.0]), [2.0, -3.0]);
    // Too near and too far away.
    for off in [-MIDDLE_DEPTH, MIDDLE_DEPTH] {
        let away = corners.map(|corner| SolidCorner {
            depth: corner.depth + off * 256,
            ..corner
        });
        let triangle = SolidTriangle::new(away).unwrap();
        triangle.for_each_pixel(16, 16, |pixel| {
            let depth = i64::from(pixel.depth);
            assert!(depth > 0 && depth < 2 * MIDDLE_DEPTH, "{depth}");
        });
    }
}

#[test]
fn the_spot_is_the_ellipse_of_a_pixel() {
    let near = |one: f64, other: f64| (one - other).abs() < 1e-12;
    // On ground seen from 30 degrees above, whichever way it is turned.
    for turn in 0..64 {
        let [sine, cosine] = turned(turn * 1_024).map(|way| {
            #[allow(clippy::cast_precision_loss)]
            let way = way as f64;
            way / f64::from(1 << 30)
        });
        let spot = Spot::new([cosine, sine], [-2.0 * sine, 2.0 * cosine]);
        assert!((spot.length - 2.0).abs() < 1e-8 && (spot.width - 1.0).abs() < 1e-8);
        let [x, y] = spot.long;
        assert!((x * cosine + y * sine).abs() < 1e-7, "{turn}");
        // The samples reach as far as the spot is longer than wide.
        assert!((x.hypot(y) - 3.0_f64.sqrt()).abs() < 1e-7, "{turn}");
    }
    let round = Spot::new([0.0, 3.0], [3.0, 0.0]);
    assert!(near(round.length, 3.0) && near(round.width, 3.0));
    // It has no longer side, whatever the last digits of its numbers say.
    for off in [0.0, 1e-7, -1e-7] {
        let round = Spot::new([3.0 + off, off], [0.0, 3.0]);
        assert!(round.long.iter().all(|part| part.abs() < 0.01), "{round:?}");
    }
    let line = Spot::new([1.0, 1.0], [1.0, 1.0]);
    assert!(near(line.width, 0.0) && near(line.length, 2.0));
    let nothing = Spot::new([0.0; 2], [0.0; 2]);
    assert_eq!((nothing.length, nothing.width), (0.0, 0.0));
}

fn picture(width: u32, height: u32, texels: &[[u8; 4]]) -> Rgba8Image {
    Rgba8Image {
        width,
        height,
        pixels: texels.concat(),
    }
}

fn round(texel: [f64; 4]) -> [i64; 4] {
    #[allow(clippy::cast_possible_truncation)]
    texel.map(|value| value.round() as i64)
}

const CRISP: SolidReading = SolidReading {
    calm: 0,
    softness: 0,
};
const CALM: SolidReading = SolidReading {
    calm: 256,
    softness: 0,
};

/// A spot as long and wide as this many texels.
fn even(texels: f64) -> Spot {
    Spot::new([texels, 0.0], [0.0, texels])
}

#[test]
fn crisp_pixels_show_one_texel_of_the_nearest_size() {
    let texels: Vec<_> = (0..16_u8).map(|at| [at * 10, 0, 0, 255]).collect();
    let image = picture(4, 4, &texels);
    let repeats = SolidPicture::new(&image, false, true);
    let ends = SolidPicture::new(&image, false, false);
    assert_eq!(repeats.bytes(), (16 + 4 + 1) * 4);
    let red = |picture: &SolidPicture, at, texels| round(picture.read(at, &even(texels), CRISP))[0];
    assert_eq!(red(&repeats, [0.3, 0.8], 1.0), 130);
    assert_eq!(red(&repeats, [1.3, -0.2], 1.0), 130);
    assert_eq!(red(&ends, [1.3, -0.2], 1.0), 30);
    // The mean of 0, 10, 40 and 50, from about halfway between two sizes on.
    assert_eq!(red(&repeats, [0.3, 0.3], 1.44), 50);
    assert_eq!(red(&repeats, [0.3, 0.3], 1.46), 25);
    assert_eq!(red(&repeats, [0.3, 0.3], 1_000.0), 75);
    // A place on the border of two texels shows the second one, however it was
    // rounded, and the last place of a picture its last texel.
    for border in [0.5_f64, 0.5_f64.next_down()] {
        assert_eq!(red(&ends, [border, 0.0], 1.0), 20);
        assert_eq!(red(&ends, [0.0, border], 1.0), 80);
    }
    // One that repeats begins anew there, and not a hundredth of a texel before.
    let last = 65_535.0 / 65_536.0;
    assert_eq!(red(&ends, [last, 0.0], 1.0), 30);
    assert_eq!(red(&repeats, [last, 0.0], 1.0), 0);
    assert_eq!(red(&repeats, [1.0 - 0.01 / 4.0, 0.0], 1.0), 30);
    // Numbers as coarse as a graphics card's make no difference.
    for off in [-0.000_9, 0.0, 0.000_9] {
        assert_eq!(red(&ends, [(2.0 + off) / 4.0, 0.0], 1.0), 20);
    }
}

#[test]
fn a_picture_one_texel_wide_gets_smaller_too() {
    let rows = [0, 100, 200, 240].map(|red| [red, 0, 0, 255]);
    for (width, height) in [(1, 4), (4, 1)] {
        let picture = SolidPicture::new(&picture(width, height, &rows), false, false);
        assert_eq!(picture.bytes(), (4 + 2 + 1) * 4);
        let red = |at: f64, texels| round(picture.read([at; 2], &even(texels), CRISP))[0];
        assert_eq!(
            [red(0.2, 2.0), red(0.8, 2.0), red(0.2, 4.0)],
            [50, 220, 135]
        );
    }
}

#[test]
fn calm_pixels_show_the_mean_of_their_spot() {
    // Columns of black and white.
    let texels: Vec<_> = (0..64_u8).map(|at| [at % 2 * 255, 80, 0, 255]).collect();
    let picture = SolidPicture::new(&picture(8, 8, &texels), false, true);
    let read = |x: f64, spot: &Spot, reading| round(picture.read([x, 0.5], spot, reading));
    // A soft sample in the middle of a texel is that texel.
    let point = Spot::new([0.0; 2], [0.0; 2]);
    assert_eq!(read(0.1875, &point, CALM), [255, 80, 0, 255]);
    assert_eq!(read(0.125, &point, CALM), [128, 80, 0, 255]);
    // Over four columns they even out, also where the spot is only that long
    // and not wide at all.
    for x in 0..16 {
        let x = f64::from(x) / 64.0;
        let across = Spot::new([4.0, 0.0], [0.0; 2]);
        assert_eq!(read(x, &across, CALM), [128, 80, 0, 255]);
    }
    // Along the columns nothing evens out.
    let along = Spot::new([0.5, 0.0], [0.0, 4.0]);
    assert_eq!(read(0.1875, &along, CALM), [255, 80, 0, 255]);
    // One size smaller does, and halfway to calm is halfway between the two.
    let softer = SolidReading {
        calm: 256,
        softness: 256,
    };
    assert_eq!(read(0.1875, &along, softer), [128, 80, 0, 255]);
    // Two sizes smaller, four texels are one, so that the white ones reach here.
    let halves: Vec<_> = (0..64_u8).map(|at| [at % 8 / 4 * 255, 0, 0, 255]).collect();
    let halves = SolidPicture::new(&self::picture(8, 8, &halves), false, false);
    let shown = |softness| {
        let reading = SolidReading {
            calm: 256,
            softness,
        };
        round(halves.read([0.375, 0.5], &point, reading))[0]
    };
    assert_eq!([shown(0), shown(256), shown(512)], [0, 0, 64]);
    let between = SolidReading {
        calm: 128,
        softness: 256,
    };
    let crisp = Spot::new([1.0, 0.0], [0.0, 1.0]);
    assert_eq!(read(0.1875, &crisp, between), [192, 80, 0, 255]);
}

#[test]
fn holes_give_no_colour() {
    let green = [0, 255, 0, 0];
    let image = picture(2, 2, &[[200, 0, 0, 255], green, green, green]);
    let read = |cut_out, reading, texels| {
        let picture = SolidPicture::new(&image, cut_out, true);
        round(picture.read([0.25, 0.25], &even(texels), reading))
    };
    assert_eq!(read(true, CRISP, 2.0), [200, 0, 0, 64]);
    assert_eq!(read(true, CALM, 2.0), [200, 0, 0, 64]);
    // Without holes the alpha does not count.
    assert_eq!(read(false, CRISP, 2.0), [50, 191, 0, 255]);
    let clear = picture(1, 1, &[green]);
    let clear = SolidPicture::new(&clear, true, false).read([0.5; 2], &even(1.0), CALM);
    assert_eq!(round(clear), [0; 4]);
}

#[test]
fn a_frame_is_a_picture_of_its_own() {
    // Two frames of 2 x 2 texels in a sheet of 5 x 3, around them another colour.
    let around = [9, 9, 9, 255];
    let [one, two] = [[200, 0, 0, 255], [0, 100, 0, 255]];
    let mut texels = [around; 15];
    for (x, y) in [(1, 1), (2, 1), (1, 2), (2, 2)] {
        texels[y * 5 + x] = one;
        texels[y * 5 + x + 2] = two;
    }
    let sheet = picture(5, 3, &texels);
    let frame = |x, width| TextureRect {
        x,
        y: 1,
        width,
        height: 2,
    };
    for (x, color) in [(1, one), (3, two)] {
        let own = SolidPicture::of_frame(&sheet, frame(x, 2)).unwrap();
        assert_eq!(own.bytes(), (4 + 1) * 4);
        // Also past its edges, and in its smallest size.
        for at in [[0.5, 0.5], [0.01, 0.99], [-0.5, 1.5]] {
            for (reading, texels) in [(CRISP, 1.0), (CALM, 1.0), (CRISP, 8.0), (CALM, 8.0)] {
                assert_eq!(
                    round(own.read(at, &even(texels), reading)),
                    color.map(i64::from)
                );
            }
        }
    }
    // Past an edge of both together is the one that is there.
    let both = SolidPicture::of_frame(&sheet, frame(1, 4)).unwrap();
    for (x, color) in [(-0.1, one), (1.1, two)] {
        let shown = round(both.read([x, 0.5], &even(1.0), CRISP));
        assert_eq!(shown, color.map(i64::from));
    }
    let outside = SolidPicture::of_frame(&sheet, frame(4, 2)).err();
    assert_eq!(outside, Some(crate::Error::FrameOutOfBounds));
}

#[test]
fn loot_keeps_its_look_in_the_plane_of_a_table() {
    let art = SolidArt::ISOMETRIC;
    let view = SolidView::new(&ISOMETRIC, 64, 64);
    let shown = |place: [i32; 3]| view.project(place.map(|part| i64::from(part) * 16));
    let foot = [500, 0, 2_048];
    let loot = [-700, 3_000, -300];
    // South, east, north, and the way to the viewer.
    for (side, axis) in [(32_768, 2), (16_384, 0), (0, 2), (24_576, 3)] {
        let there = place_on_sprite(art, loot, foot, side).unwrap();
        let (before, after) = (shown(loot), shown(there));
        assert!(
            (before.x - after.x).abs() <= 6 && (before.y - after.y).abs() <= 6,
            "{side}"
        );
        if axis < 3 {
            assert_eq!(there[axis], foot[axis], "{side}");
        } else {
            assert!((there[0] + there[2] - foot[0] - foot[2]).abs() <= 1);
        }
        // What is in the plane stays there.
        assert_eq!(
            place_on_sprite(art, there, foot, side),
            Some(there),
            "{side}"
        );
    }
    // Just as near to edge-on as a scene allows, whatever the rounding, and one step on.
    let turned = SolidArt { turn: 5, ..art };
    assert!(place_on_sprite(turned, loot, foot, 51_205).is_some());
    assert_eq!(place_on_sprite(turned, loot, foot, 51_204), None);
    // Art that no scene may have.
    for tilt in [499, 8_501, 9_000] {
        let art = SolidArt { tilt, ..art };
        assert_eq!(place_on_sprite(art, loot, foot, 32_768), None);
    }
    // Edge-on, and far too far away.
    assert_eq!(place_on_sprite(art, loot, foot, 40_960), None);
    assert_eq!(place_on_sprite(art, [i32::MAX, 0, 0], foot, 32_768), None);
}

#[test]
fn the_ends_of_all_ranges_have_room() {
    let ends = |end: i32| [[end, 1, 1], [1, end, 1], [1, 1, end], [end; 3]];
    let places: Vec<_> = [i32::MIN, i32::MAX].into_iter().flat_map(ends).collect();
    let arts = [500, 8_500].map(|tilt| [SCALE_STEPS, MAXIMUM_SCALE].map(|scale| (tilt, scale)));
    let cameras = [0, 1, 9_000].map(|tilt| [1, MAXIMUM_SCALE].map(|scale| (tilt, scale)));
    let side = 16_384;
    for (tilt, scale) in arts.into_iter().flatten() {
        // Sides that are nearly edge-on reach furthest.
        let art = SolidArt {
            turn: 32_768,
            tilt,
            scale,
        };
        let stands = [
            Stands::Free { back: 2_047 },
            Stands::Along {
                side: 14_336,
                back: 2_047,
            },
            Stands::OnWall { side: 51_200 },
            Stands::Flat,
        ];
        for (tilt, scale) in cameras.into_iter().flatten() {
            for (at, stands) in (0_usize..).zip(stands.iter().cycle()).take(32) {
                let camera = SolidCamera {
                    middle: places[places.len() - 1 - at / 4],
                    turn: 8_000,
                    tilt,
                    scale,
                };
                for foot in [[-side, -side], [side, side], [-side, side], [side, -side]] {
                    let sprite = SolidSprite {
                        semantic_id: SemanticId(1),
                        part: 0,
                        texture: (ResourceId(1), 1, Digest256([1; 32])),
                        frame: TextureRect::whole(16_384, 16_384),
                        foot,
                        place: places[at / 4],
                        stands: *stands,
                        rank: MAXIMUM_RANK,
                        marks: SolidMarks::default(),
                    };
                    // Whatever has no room stops this test here.
                    for board in SolidView::new(&camera, 64, 64).boards(&sprite, art) {
                        let [a, b, c, _] = board.corners;
                        if let Some(triangle) = SolidTriangle::new([a, b, c]) {
                            triangle.for_each_pixel(64, 64, |_| ());
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[allow(clippy::float_cmp)]
fn ranks_and_steps_back_are_depth_alone() {
    let sprite = |stands, rank| SolidSprite {
        semantic_id: SemanticId(1),
        part: 0,
        texture: (ResourceId(1), 1, Digest256([1; 32])),
        frame: TextureRect::whole(24, 40),
        foot: [12, 30],
        place: [100, 200, -300],
        stands,
        rank,
        marks: SolidMarks::default(),
    };
    let boards = |tilt, stands, rank| -> Vec<_> {
        let view = SolidView::new(&SolidCamera { tilt, ..ISOMETRIC }, 64, 64);
        view.boards(&sprite(stands, rank), SolidArt::ISOMETRIC)
            .collect()
    };
    let rank = 64 * 256;
    for stands in [
        Stands::Free { back: 0 },
        Stands::Along {
            side: 32_768,
            back: 0,
        },
        Stands::OnWall { side: 16_384 },
        Stands::Flat,
    ] {
        let (low, high) = (boards(3_000, stands, 0), boards(3_000, stands, 3));
        for (low, high) in low.iter().zip(&high) {
            for (low, high) in low.corners.iter().zip(high.corners) {
                assert_eq!(
                    high,
                    SolidCorner {
                        depth: low.depth + 3 * rank,
                        ..*low
                    }
                );
            }
        }
        assert_eq!(low[0].both_sides, !matches!(stands, Stands::OnWall { .. }));
    }
    let [near, far] = [0, 1_024].map(|back| boards(3_000, Stands::Free { back }, 0));
    // A quarter of a tile side back, and the ground as a third board.
    assert_eq!((near.len(), far.len()), (2, 3));
    for (near, far) in near[0].corners.iter().zip(far[0].corners) {
        assert_eq!(
            far,
            SolidCorner {
                depth: near.depth - 4_096 * 256,
                ..*near
            }
        );
    }
    // At the foot, the ground is as near as the board was.
    for corner in [0, 1] {
        assert_eq!(far[1].corners[corner], near[0].corners[corner]);
    }
    assert_eq!(far[1].facing, [0.0, 1.0, 0.0]);
    // Nobody sees ground from the side.
    assert_eq!(boards(0, Stands::Free { back: 1_024 }, 0).len(), 2);
    // One that stands along a side can always reach below its foot.
    let along = Stands::Along {
        side: 32_768,
        back: 0,
    };
    assert_eq!([0, 3_000].map(|tilt| boards(tilt, along, 0).len()), [1, 2]);
    assert_eq!(boards(3_000, along, 0)[1].facing, [0.0, 1.0, 0.0]);
}
