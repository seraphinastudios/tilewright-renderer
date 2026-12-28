// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{
    LineRule, LineSample, MIDDLE_DEPTH, SUBPIXEL_STEPS, SmallPicture, SolidView, light_at_foot,
    light_at_height, light_at_place, lined_rgb, lit_rgb, side_share, spot_middle, spot_share,
};
use tilewright_scene::{
    Bloom, LOOK_STEPS, LightField, SCALE_STEPS, SolidCamera, SolidLight, SolidLine, SolidLook,
    SolidSides, SolidSpot,
};

const CAMERA: SolidCamera = SolidCamera {
    middle: [40_961, 333, -70_002],
    turn: 57_344,
    tilt: 3_000,
    scale: 48 * SCALE_STEPS,
};

fn look(samples: u8, step: u8) -> SolidLook {
    SolidLook {
        samples,
        step,
        ..SolidLook::default()
    }
}

/// Cameras from all around, at several tilts.
fn cameras() -> impl Iterator<Item = SolidCamera> {
    (0..72).map(|number| SolidCamera {
        turn: number * 911,
        tilt: [500, 3_000, 4_500, 8_500][usize::from(number) % 4],
        ..CAMERA
    })
}

#[test]
fn a_place_is_found_again_from_where_it_shows() {
    for camera in cameras() {
        let view = SolidView::new(&camera, 640, 480);
        for place in [[10.0, 0.0, -17.0], [12.5, 1.25, -16.0], [8.0, -2.0, -20.0]] {
            #[allow(clippy::cast_possible_truncation)]
            let at = view.project(place.map(|part: f64| (part * 65_536.0) as i64));
            let depth = u32::try_from(at.depth / 256).unwrap();
            for (found, part) in view.place_at(at.x, at.y, depth).into_iter().zip(place) {
                assert!((found - part).abs() < 0.000_3, "{camera:?}: {found} {part}");
            }
        }
    }
}

#[test]
fn the_small_picture_always_covers_the_target() {
    for step in 1..=16 {
        for samples in [1, 2] {
            for side in (1..70).chain([1_079, 1_080, 1_920]) {
                for east in 0..23 {
                    let camera = SolidCamera {
                        middle: [east * 179, 0, east * 53],
                        ..CAMERA
                    };
                    let mut look = look(samples, step);
                    look.line = if east % 2 == 0 { 256 } else { 165 };
                    let small = SmallPicture::new(&camera, &look, side, side);
                    // With a line there is a pixel around all that shows.
                    let edge = u32::from(look.draws_line());
                    let [first, last] = [0, side - 1].map(|at| small.pixel([at; 2]));
                    for axis in [0, 1] {
                        assert!(first[axis] >= edge && last[axis] + edge < small.size[axis]);
                    }
                    // What the camera looks at is in the middle, but for a pixel.
                    let middle = small.screen(camera.middle, camera.middle, 0);
                    for at in middle {
                        let off = at - f64::from(side / 2);
                        let most = if step == 1 { 1.01 } else { 1.0 + 1.0 / 16.0 };
                        assert!((-0.01..=most).contains(&off), "{step} {side}: {off}");
                    }
                }
            }
        }
    }
}

#[test]
fn one_sample_and_one_step_change_nothing() {
    let small = SmallPicture::new(&CAMERA, &SolidLook::default(), 641, 480);
    assert_eq!((small.size, small.shift), ([641, 480], [0; 2]));
    let plain = SolidView::new(&CAMERA, 641, 480);
    assert_eq!(small.view.camera_steps(), plain.camera_steps());
    assert_eq!(
        plain.holding([5, 6, 7], 0).camera_steps(),
        plain.camera_steps()
    );
}

#[test]
fn what_is_held_stands_on_a_whole_pixel() {
    for camera in cameras() {
        for (samples, whole) in [(1, 256), (2, 512)] {
            let small = SmallPicture::new(&camera, &look(samples, 3), 320, 200);
            for step in 0..40 {
                let place = [40_000 + step * 37, step, -70_000 + step * 91];
                let steps = |hold| small.view.holding(place, hold).steps(place, 0).unwrap();
                let [free, half, held] = [0, 128, 256].map(|hold| steps(hold).corner([0; 3]));
                assert_eq!([held.x % whole, held.y % whole], [0; 2]);
                assert_eq!(held.depth, free.depth);
                let far = (held.x - free.x).abs().max((held.y - free.y).abs());
                assert!(far <= whole / 2, "{far}");
                assert!((i64::midpoint(held.x, free.x) - half.x).abs() <= 1);
            }
        }
    }
}

/// A field of 4 x 3 tiles whose samples say where they are: the level and plane, the
/// column and the row, and nothing for greyscale.
fn field() -> LightField {
    let (width, height, levels, steps) = (4, 3, 3, 3);
    let mut samples = Vec::new();
    for plane in 0..levels * 2 {
        for row in 0..height * steps {
            for column in 0..width * steps {
                let of = |value: u32| u16::try_from(value * 1_000).unwrap();
                samples.push([of(plane), of(column), of(row), 0]);
            }
        }
    }
    LightField::new(width, height, levels, steps, samples).unwrap()
}

/// The plane, column and row of a light of [`field`].
fn found(light: [f32; 4]) -> [f32; 3] {
    [0, 1, 2].map(|part| light[part] * 32_767.0 / 1_000.0)
}

fn near(one: [f32; 3], other: [f32; 3]) -> bool {
    one.iter()
        .zip(other)
        .all(|(one, other)| (one - other).abs() < 0.03)
}

const WALL: SolidLight = SolidLight::Own {
    ground: 0,
    tiles: [11, -4, 12, -3],
    sides: Some(SolidSides {
        front: 1,
        back: 2,
        out: 0,
    }),
    floor: 0,
    tall: 4_096,
};

#[test]
fn a_wall_takes_the_light_in_front_of_it() {
    let field = field();
    let look = SolidLook {
        light_from: [10, -5],
        ..SolidLook::default()
    };
    // The tile in the middle, whose first corner is 11 east and -4 south. Half a tile
    // along each side, on the ground.
    let at = |x: f64, z: f64, facing| {
        light_at_place(&field, &look, WALL, [10.0 + x, 0.0, -5.0 + z], facing).map(found)
    };
    let sides = [
        // South: the first row of the tile below, in `front`.
        ([1.5, 2.0], [0.0, 0.0, 1.0], [2.0, 4.0, 6.0]),
        // East: the last row of the tile to the right.
        ([2.0, 1.5], [1.0, 0.0, 0.0], [2.0, 7.0, 5.0]),
        // North and west, in `back`.
        ([1.5, 1.0], [0.0, 0.0, -1.0], [4.0, 4.0, 0.0]),
        ([1.0, 1.5], [-1.0, 0.0, 0.0], [4.0, 1.0, 5.0]),
    ];
    for ([x, z], facing, expected) in sides {
        for off in [-0.000_4, 0.0, 0.000_4] {
            let there = at(x + off, z + off, facing).unwrap();
            assert!(near(there, expected), "{facing:?}: {there:?}");
        }
        // Leaning by 30 degrees it is still a wall.
        let leaning = facing.map(|part: f64| part * 0.866);
        let there = at(x, z, [leaning[0], 0.5, leaning[2]]).unwrap();
        assert!(near(there, expected), "{facing:?}: {there:?}");
        // What looks up takes that of its own place.
        let there = at(1.5, 1.5, [0.0, 1.0, 0.0]).unwrap();
        assert!(near(there, [0.0, 4.0, 4.0]), "{there:?}");
    }
    // At its two ends it never takes that in front of the next wall.
    let ends = [(0.999_6, 0.0), (1.0, 0.0), (1.999_6, 2.0), (2.000_4, 2.0)];
    for (along, sample) in ends {
        for ([x, z], facing, [layer, middle, row]) in sides {
            let there = if facing[0].abs() > 0.5 {
                at(x, along, facing)
            } else {
                at(along, z, facing)
            };
            let expected = [layer, middle - 1.0 + sample, row];
            assert!(
                near(there.unwrap(), expected),
                "{facing:?} {along}: {there:?}"
            );
        }
    }
    // Its top never takes that beside it.
    for x in [0.999, 1.0, 1.999, 2.0, 2.001] {
        let there = at(x, 1.5, [0.0, 1.0, 0.0]).unwrap();
        assert!(
            near(there, [0.0, if x < 1.5 { 3.0 } else { 5.0 }, 4.0]),
            "{there:?}"
        );
    }
    // Just between two sides it is one of the two, whatever the last digit.
    let way = std::f64::consts::FRAC_1_SQRT_2;
    let both = [1e-9, -1e-9].map(|off| at(2.0, 2.0, [way + off, 0.0, way - off]));
    assert_eq!(both[0], both[1]);
}

#[test]
fn a_flat_slope_takes_one_light() {
    // Of all slopes of whole numbers this one is nearest to the limit in plain sight. A
    // graphics card is off by one in ten millions.
    let field = field();
    for facing in [[0.0, 0.6, 0.8], [0.8, 0.6, 0.0], [-0.48, 0.6, 0.64]] {
        for off in [-5e-7, 0.0, 5e-7] {
            let facing = [facing[0], facing[1] + off, facing[2]];
            let look = SolidLook::default();
            let light = light_at_place(&field, &look, WALL, [0.5; 3], facing).unwrap();
            assert!(found(light)[0] > 1.9, "{facing:?} {off}");
        }
    }
}

#[test]
fn a_piece_starts_at_its_floor() {
    let SolidLight::Own { ground, tiles, .. } = WALL else {
        unreachable!()
    };
    let light = SolidLight::Own {
        ground,
        tiles,
        sides: None,
        floor: 4_096,
        tall: 8_192,
    };
    for (height, plane) in [(0.0, 0.0), (1.0, 0.0), (2.0, 0.5), (3.0, 1.0), (4.0, 1.0)] {
        let place = [11.5, height, -3.5];
        let up = [0.0, 1.0, 0.0];
        let light = light_at_place(&field(), &SolidLook::default(), light, place, up);
        assert!((found(light.unwrap())[0] - plane).abs() < 0.03, "{height}");
    }
}

#[test]
fn rock_further_in_looks_further_out() {
    let field = field();
    let look = SolidLook::default();
    let rock = |out| SolidLight::Own {
        ground: 0,
        tiles: [1, 1, 2, 2],
        sides: Some(SolidSides {
            front: 1,
            back: 2,
            out,
        }),
        floor: 0,
        tall: 4_096,
    };
    // Points of a round rock in the tile in the middle, up to 0.4 inside its edge.
    for turn in (0..360).step_by(5) {
        let (south, east) = f64::from(turn).to_radians().sin_cos();
        for reach in [0.1, 0.3, 0.5, 0.6] {
            let place = [1.5 + east * reach, 0.2, 1.5 + south * reach];
            let facing = [east, 0.0, south];
            let light = light_at_place(&field, &look, rock(2_048), place, facing).unwrap();
            let [layer, column, row] = found(light);
            let beside = if east.abs() > south.abs() + 1.0 / 64.0 {
                [
                    if east > 0.0 { 6.0..=8.03 } else { -0.03..=2.03 },
                    4.97..=5.03,
                ]
            } else {
                let row = if south > 0.0 { 6.0 } else { 0.0 };
                [2.97..=5.03, row - 0.03..=row + 0.03]
            };
            let ahead = if east.abs() > south.abs() {
                east
            } else {
                south
            } > 0.0;
            let about = if ahead { 2.0..=3.0 } else { 4.0..=5.0 };
            assert!(about.contains(&layer), "{turn}: {layer}");
            assert!(beside[0].contains(&column), "{turn} {reach}: {column}");
            assert!(beside[1].contains(&row), "{turn} {reach}: {row}");
        }
    }
}

#[test]
fn a_thing_takes_all_its_light_from_one_tile() {
    let field = field();
    let light = |place| SolidLight::At {
        level: 1,
        place,
        floor: 4_096,
        tall: 8_192,
    };
    let look = SolidLook::default();
    let at = |place| light_at_foot(&field, &look, light(place)).unwrap();
    // A quarter into the second tile, and on its edges.
    let (planes, heights) = at([5_120, 6_144]);
    assert_eq!(heights.map(f64::to_bits), [1.0_f64, 3.0].map(f64::to_bits));
    assert!(near(found(planes[0]), [2.0, 3.5, 4.0]));
    assert!(near(found(planes[1]), [3.0, 3.5, 4.0]));
    for (height, plane) in [(0.0, 2.0), (1.0, 2.0), (2.0, 2.5), (3.0, 3.0), (9.0, 3.0)] {
        let light = light_at_height(planes, heights, height);
        assert!(near(found(light), [plane, 3.5, 4.0]), "{height}");
    }
    assert!(near(found(at([4_096, 4_096]).0[0]), [2.0, 3.0, 3.0]));
    // Outside the field it is that of its edge.
    assert!(near(found(at([-9_000, 99_000]).0[0]), [2.0, 0.0, 8.0]));
    assert_eq!(light_at_foot(&field, &look, WALL), None);
    assert_eq!(
        light_at_place(&field, &look, light([0; 2]), [0.0; 3], [0.0, 1.0, 0.0]),
        None
    );
}

#[test]
fn light_and_sides_multiply_the_stored_colour() {
    assert_eq!(
        lit_rgb([200, 100, 51], [1.0, 1.0, 1.0, 0.0], 1.0),
        [200, 100, 51]
    );
    assert_eq!(
        lit_rgb([200, 100, 50], [0.5, 1.5, 9.0, 0.0], 1.0),
        [100, 150, 255]
    );
    assert_eq!(
        lit_rgb([200, 100, 50], [1.0, 1.0, 1.0, 0.0], 0.5),
        [100, 50, 25]
    );
    let [red, green, blue] = lit_rgb([200, 100, 50], [1.0, 1.0, 1.0, 1.0], 1.0);
    assert!(red == green && green == blue && red == 124, "{red}");
    let sides = [10, 256, 30, 40, 50, 60];
    #[allow(clippy::cast_possible_truncation)]
    let share = |facing| (side_share(sides, facing) * 256.0).round() as i32;
    assert_eq!(share([1.0, 0.0, 0.0]), 10);
    assert_eq!(share([0.0, 1.0, 0.0]), 256);
    assert_eq!(share([0.0, 0.0, 1.0]), 30);
    assert_eq!(share([-1.0, 0.0, 0.0]), 40);
    assert_eq!(share([0.0, -1.0, 0.0]), 50);
    assert_eq!(share([-0.6, 0.0, -0.8]), 53);
    // Where the facings of a surface cancel out.
    assert_eq!(share([0.0; 3]), 256);
}

#[test]
fn a_spot_fades_and_ends() {
    let spot = SolidSpot {
        radius: 2_048,
        strength: 128,
    };
    let share = |east, up, south| spot_share(spot, [east, up, south]);
    assert!((share(0.0, 0.0, 0.0) - 0.5).abs() < 1e-9);
    // Up and down as around: nothing hangs on whether ground is just within reach.
    assert!((share(0.0, 0.4, 0.0) - share(0.0, 0.0, -0.4)).abs() < 1e-9);
    assert!(share(0.0, -0.499_9, 0.0) > 0.999_9);
    assert!(share(0.1, 0.0, 0.0) > share(0.0, 0.0, 0.0));
    assert!((share(0.3, 0.0, 0.4) - 1.0).abs() < 1e-9);
    assert!((share(0.0, -0.6, 0.0) - 1.0).abs() < 1e-9);
}

#[test]
#[allow(clippy::cast_possible_truncation)]
fn a_spot_goes_with_the_foot() {
    for camera in cameras().filter(|camera| camera.tilt > 600) {
        for samples in [1, 2] {
            let view = SmallPicture::new(&camera, &look(samples, 1), 320, 200).view;
            for step in 0..40 {
                let place = [40_000 + step * 37, step, -70_000 + step * 91];
                let foot = place.map(|part| f64::from(part) / 4_096.0);
                for (free, foot) in spot_middle(&view, place, 0).into_iter().zip(foot) {
                    assert!((free - foot).abs() < 1e-12);
                }
                // On the ground, and there under the pixel on which the foot is held.
                let middle = spot_middle(&view, place, 256);
                assert!((middle[1] - foot[1]).abs() < 1e-9);
                let shown = view.project(middle.map(|part| (part * 65_536.0).round() as i64));
                let held = view.holding(place, 256).steps(place, 0).unwrap();
                let held = held.corner([0; 3]);
                let off = (shown.x - held.x).abs().max((shown.y - held.y).abs());
                assert!(off <= 1, "{camera:?}: {off}");
            }
        }
    }
}

/// What a plane through the camera's middle shows at pixels around the picture's.
fn plane(view: &SolidView, facing: [i8; 3], line: SolidLine, at: [i32; 2]) -> LineSample {
    plane_at(view, 48, facing, line, at)
}

/// The same with so many pixels for a tile side.
fn plane_at(
    view: &SolidView,
    scale: u32,
    facing: [i8; 3],
    line: SolidLine,
    [x, y]: [i32; 2],
) -> LineSample {
    let ways = view.directions();
    let toward = |way: [f64; 3]| -> f64 {
        way.iter()
            .zip(facing)
            .map(|(way, part)| way * f64::from(part))
            .sum()
    };
    let [right, down, near] = ways.map(toward);
    let nearer = -(right * f64::from(x) + down * f64::from(y)) / f64::from(scale) / near;
    #[allow(clippy::cast_possible_truncation)]
    let depth = MIDDLE_DEPTH + (nearer * 16_384.0) as i64;
    LineSample {
        line,
        depth: u32::try_from(depth).unwrap(),
        facing,
    }
}

const AROUND: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, -1], [0, 1]];

#[test]
fn slanted_ground_has_no_line() {
    let look = SolidLook {
        line: 165,
        crease: 215,
        ..SolidLook::default()
    };
    // Far away a pixel is wider than any limit of the line.
    for (camera, scale) in cameras().flat_map(|camera| [4, 12, 48].map(|scale| (camera, scale))) {
        let camera = SolidCamera {
            scale: scale * SCALE_STEPS,
            ..camera
        };
        let view = SolidView::new(&camera, 64, 64);
        let rule = LineRule::new(&camera, &look, &view);
        for facing in [[0, 127, 0], [63, 110, 0], [-40, 100, 66]] {
            let toward: f64 = (view.directions()[2].iter().zip(facing))
                .map(|(way, part)| way * f64::from(part))
                .sum();
            if toward < 0.06 * 127.0 {
                continue;
            }
            for line in [SolidLine::Thing, SolidLine::Map] {
                let there = |at| plane_at(&view, scale, facing, line, at);
                let left = rule.left(there([0; 2]), AROUND.map(|at| Some(there(at))));
                assert_eq!(left, LOOK_STEPS, "{camera:?} {facing:?}");
            }
        }
    }
}

#[test]
fn the_line_is_on_what_is_in_front() {
    let look = SolidLook {
        line: 165,
        crease: 215,
        ..SolidLook::default()
    };
    let view = SolidView::new(&CAMERA, 64, 64);
    let rule = LineRule::new(&CAMERA, &look, &view);
    let ground = |line| plane(&view, [0, 127, 0], line, [0; 2]);
    // How far away the last neighbour is, in hundredths of a tile side.
    let left = |line, away: u32| {
        let mut there = AROUND.map(|at| Some(plane(&view, [0, 127, 0], line, at)));
        there[3].as_mut().unwrap().depth -= away * 164;
        rule.left(ground(line), there)
    };
    let all = [SolidLine::None, SolidLine::Thing, SolidLine::Map];
    // The plane is slanted by 30 degrees, so half of the way counts.
    assert_eq!(all.map(|line| left(line, 0)), [256; 3]);
    assert_eq!(all.map(|line| left(line, 25)), [256, 165, 256]);
    assert_eq!(all.map(|line| left(line, 50)), [256, 165, 165]);
    // Nothing is further than anything, and outside the picture is no neighbour.
    let empty = [Some(LineSample::default()); 4];
    assert_eq!(rule.left(ground(SolidLine::Thing), empty), 165);
    assert_eq!(rule.left(ground(SolidLine::Map), [None; 4]), 256);
    // Where the ground meets a wall, from one side only.
    let map = SolidLine::Map;
    let (floor, wall) = (ground(map), plane(&view, [0, 0, 127], map, [0; 2]));
    assert_eq!(rule.left(floor, [Some(wall), None, None, None]), 215);
    assert_eq!(rule.left(floor, [None, Some(wall), None, None]), 256);
    let thing = LineSample {
        line: SolidLine::Thing,
        ..wall
    };
    assert_eq!(rule.left(floor, [Some(thing), None, None, None]), 256);
    assert_eq!(lined_rgb([255, 100, 0], 165), [164, 64, 0]);
    assert_eq!(lined_rgb([255, 100, 1], 256), [255, 100, 1]);
}

#[test]
fn bloom_counts_pixels_of_the_target() {
    let bloom = Bloom {
        threshold: 0.2,
        strength: 1.0,
        radius: 8.0,
    };
    let small = SmallPicture::new(&CAMERA, &look(1, 4), 320, 200);
    let radius = 2.0;
    assert_eq!(small.bloom(bloom), Bloom { radius, ..bloom });
}

#[test]
#[allow(clippy::cast_precision_loss)]
fn a_sample_is_as_wide_as_its_share_of_a_pixel() {
    let one = SmallPicture::new(&CAMERA, &look(1, 2), 320, 200);
    let two = SmallPicture::new(&CAMERA, &look(2, 2), 320, 200);
    assert_eq!((one.size, one.shift), (two.size, two.shift));
    for place in [[41_000, 0, -70_000], [39_000, 4_096, -71_234]] {
        let [one, two] = [one, two].map(|small| small.screen(place, place, 0));
        for (one, two) in one.into_iter().zip(two) {
            assert!(
                (one - two).abs() < 4.0 / SUBPIXEL_STEPS as f64,
                "{one} {two}"
            );
        }
    }
}
