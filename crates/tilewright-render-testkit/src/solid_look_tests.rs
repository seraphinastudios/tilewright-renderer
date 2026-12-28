// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{ReferenceRenderer, SolidYard, offscreen_target};
use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::{SUBPIXEL_STEPS, SmallPicture};
use tilewright_scene::{
    Bloom, LightField, SceneBundle, SolidLight, SolidLine, SolidLook, SolidMarks, SolidReading,
    SolidScene, Vignette,
};

const SIZE: [u32; 2] = [420, 300];

fn draw_in(yard: &SolidYard, solid: SolidScene, field: LightField, size: [u32; 2]) -> FrameOutput {
    draw_bundle(yard, &SolidYard::bundle(solid, field, size).unwrap()).unwrap()
}

fn draw_bundle(yard: &SolidYard, scene: &SceneBundle) -> Result<FrameOutput, Error> {
    let size = scene.viewport();
    let mut renderer = ReferenceRenderer::new(offscreen_target(size.width, size.height)).unwrap();
    renderer.render(RenderRequest {
        scene,
        resources: yard.provider(),
    })
}

fn draw(yard: &SolidYard, solid: &SolidScene) -> FrameOutput {
    draw_in(yard, solid.clone(), SolidYard::field(), SIZE)
}

/// Writes a picture to look at into the folder that `TILEWRIGHT_LOOK` names.
fn keep(name: &str, frame: &FrameOutput) {
    let Ok(folder) = std::env::var("TILEWRIGHT_LOOK") else {
        return;
    };
    let mut bytes = format!("P6 {} {} 255\n", frame.width, frame.height).into_bytes();
    bytes.extend(frame.rgba8.chunks_exact(4).flat_map(|pixel| &pixel[..3]));
    std::fs::write(format!("{folder}/{name}.ppm"), bytes).unwrap();
}

/// The yard without line, sides and spots, one sample a pixel.
fn bare(yard: &SolidYard) -> SolidScene {
    let mut solid = yard.solid();
    solid.look = SolidLook {
        light_from: solid.look.light_from,
        ..SolidLook::default()
    };
    for thing in &mut solid.things {
        thing.marks.spot = None;
    }
    solid
}

fn small(solid: &SolidScene) -> SmallPicture {
    SmallPicture::new(&solid.camera, &solid.look, SIZE[0], SIZE[1])
}

/// The place in the world that a pixel of a picture with one sample shows.
fn place(solid: &SolidScene, frame: &FrameOutput, at: usize) -> [f64; 3] {
    let at_side =
        |pixel: usize| i64::try_from(pixel).unwrap() * SUBPIXEL_STEPS + SUBPIXEL_STEPS / 2;
    let width = frame.width as usize;
    let depth = frame.solid.as_ref().unwrap().depth[at];
    small(solid)
        .view
        .place_at(at_side(at % width), at_side(at / width), depth)
}

fn pixel(frame: &FrameOutput, at: usize) -> [u8; 4] {
    frame.rgba8[at * 4..at * 4 + 4].try_into().unwrap()
}

/// The most that a channel differs between two pictures, and at how many pixels.
fn differ(one: &FrameOutput, other: &FrameOutput) -> (u8, Vec<usize>) {
    let apart = |at: usize| {
        let (one, other) = (pixel(one, at), pixel(other, at));
        let all = one
            .into_iter()
            .zip(other)
            .map(|(one, other)| one.abs_diff(other));
        all.max().unwrap_or(0)
    };
    let count = one.semantic_ids.len();
    let most = (0..count).map(apart).max().unwrap_or(0);
    (most, (0..count).filter(|at| apart(*at) > 0).collect())
}

#[test]
fn the_yard_can_be_looked_at() {
    let yard = SolidYard::new().unwrap();
    for turn in [57_344, 8_192, 24_576, 40_960] {
        for step in [1, 3] {
            let mut solid = yard.solid();
            solid.camera.turn = turn;
            solid.look.step = step;
            let frame = draw(&yard, &solid);
            keep(&format!("yard-{turn}-{step}"), &frame);
            let walls = |id: &u32| *id >= SolidYard::WALLS;
            assert!(frame.semantic_ids.contains(&SolidYard::GROUND));
            assert!(frame.semantic_ids.iter().any(walls));
        }
    }
}

#[test]
fn a_lamp_in_a_closed_room_lights_nothing_outside() {
    let yard = SolidYard::new().unwrap();
    let mut seen = [0; 3];
    for number in 0..24_u16 {
        let mut solid = bare(&yard);
        solid.camera.turn = number * 2_731;
        solid.camera.tilt = [3_000, 4_500, 6_500][usize::from(number % 3)];
        let frame = draw(&yard, &solid);
        let facing = &frame.solid.as_ref().unwrap().facing;
        for (at, id) in frame.semantic_ids.iter().enumerate() {
            let [east, up, south] = facing[at].map(|part| f64::from(part) / 127.0);
            let [x, _, z] = place(&solid, &frame, at);
            let rock = *id == SolidYard::ROCK;
            let inside = match *id {
                SolidYard::GROUND => SolidYard::in_room([x, z]),
                id if id >= SolidYard::WALLS => {
                    up < 0.5 && SolidYard::in_room([x + east * 0.05, z + south * 0.05])
                }
                id if SolidYard::PEOPLE.contains(&id) => id == SolidYard::PEOPLE[2],
                _ if rock || *id == SolidYard::SLOPE || *id == SolidYard::PLATFORM => false,
                _ => continue,
            };
            // Ground is green and brown, and beside a wall it can be on either side.
            if *id == SolidYard::GROUND {
                let near = |part: f64| (part - part.round()).abs() < 0.01;
                if near(x) || near(z) {
                    continue;
                }
            }
            let [red, green, blue, _] = pixel(&frame, at);
            let warm = if *id == SolidYard::GROUND {
                u32::from(red) * 2 > u32::from(blue) * 5
            } else {
                assert!(green > red.min(blue), "{number} {id}: light of nowhere");
                red > blue
            };
            assert_eq!(warm, inside, "{number}: {id} at {x} {z} {:?}", facing[at]);
            seen[usize::from(rock)] += 1;
            seen[2] += usize::from(inside);
        }
    }
    assert!(seen.iter().all(|count| *count > 5_000), "{seen:?}");
}

#[test]
fn the_picture_stays_the_same_while_the_camera_moves() {
    let yard = SolidYard::new().unwrap();
    for (samples, step) in [(1, 1), (2, 1), (2, 2), (2, 3), (1, 5)] {
        let mut solid = yard.solid();
        (solid.look.samples, solid.look.step) = (samples, step);
        let shown = |solid: &SolidScene| small(solid).screen([0; 3], [0; 3], 0);
        let (first, from) = (draw(&yard, &solid), shown(&solid));
        for number in 1..12 {
            solid.camera.middle = [number * 37, number * 5, number * -83];
            let (next, now) = (draw(&yard, &solid), shown(&solid));
            let moved = [0, 1].map(|axis| {
                let moved = now[axis] - from[axis];
                assert!((moved - moved.round()).abs() < 1e-9, "{moved}");
                #[allow(clippy::cast_possible_truncation)]
                let whole = moved.round() as i32;
                whole
            });
            let mut most = 0;
            for y in 0..SIZE[1] {
                for x in 0..SIZE[0] {
                    let there = [x, y].map(u32::cast_signed);
                    let there = [there[0] + moved[0], there[1] + moved[1]].map(u32::try_from);
                    let [Ok(there_x), Ok(there_y)] = there else {
                        continue;
                    };
                    if there_x >= SIZE[0] || there_y >= SIZE[1] {
                        continue;
                    }
                    let at = |x: u32, y: u32| (y * SIZE[0] + x) as usize;
                    let (one, other) = (at(x, y), at(there_x, there_y));
                    assert_eq!(first.semantic_ids[one], next.semantic_ids[other]);
                    let pair = pixel(&first, one).into_iter().zip(pixel(&next, other));
                    most = pair
                        .map(|(one, other)| one.abs_diff(other))
                        .fold(most, u8::max);
                }
            }
            // The light rounds.
            assert!(most <= 1, "{samples} {step} {number}: {most}");
        }
    }
}

#[test]
fn who_walks_keeps_their_pixels() {
    let yard = SolidYard::new().unwrap();
    let shape = |hold: u16, samples: u8, step: i32| {
        let mut solid = yard.solid();
        solid
            .things
            .retain(|thing| thing.semantic_id.0 == SolidYard::PEOPLE[0]);
        solid.things[0].place = [step * 61, 0, step * 23];
        (solid.look.hold, solid.look.samples) = (hold, samples);
        let frame = draw(&yard, &solid);
        let shown = |at: &usize| frame.semantic_ids[*at] != 0;
        let all: Vec<_> = (0..frame.semantic_ids.len()).filter(shown).collect();
        // From the first pixel of the first row on.
        all.iter()
            .map(|at| (at - all[0], pixel(&frame, *at)))
            .collect::<Vec<_>>()
    };
    for samples in [1, 2] {
        let first = shape(256, samples, 0);
        assert!(first.len() > 300);
        assert!((1..30).all(|step| shape(256, samples, step) == first));
        assert!((1..30).any(|step| shape(0, samples, step) != first));
    }
}

#[test]
fn spots_lie_on_what_takes_them() {
    let yard = SolidYard::new().unwrap();
    for turn in [57_344, 11_111, 30_000] {
        let with = |place: [i32; 3], spots: bool| {
            let mut solid = bare(&yard);
            solid.camera.turn = turn;
            for (thing, own) in solid.things.iter_mut().zip(yard.solid().things) {
                if thing.semantic_id.0 == SolidYard::PEOPLE[0] {
                    thing.place = place;
                    thing.marks.spot = own.marks.spot.filter(|_| spots);
                }
            }
            (draw(&yard, &solid), solid)
        };
        // On the ground, on the slope and on the platform, which walls and people
        // hide from some sides.
        for (foot, on) in [
            ([4_096, 0, 4_096], SolidYard::GROUND),
            ([10_240, 1_024, 10_240], SolidYard::SLOPE),
            ([-10_240, 4_096, 10_240], SolidYard::PLATFORM),
        ] {
            let (frame, solid) = with(foot, true);
            let (most, changed) = differ(&frame, &with(foot, false).0);
            let shows = most > 10 && changed.len() > 60;
            assert!(shows || turn != 57_344, "{on}: {most} {}", changed.len());
            for at in changed {
                assert_eq!(frame.semantic_ids[at], on);
                let place = place(&solid, &frame, at);
                let off = [0, 2].map(|axis| place[axis] - f64::from(foot[axis]) / 4_096.0);
                assert!(off[0].hypot(off[1]) < 1_400.0 / 4_096.0 + 0.001);
            }
        }
    }
}

#[test]
fn only_those_with_a_line_get_one() {
    let yard = SolidYard::new().unwrap();
    for number in 0..16_u16 {
        let mut solid = bare(&yard);
        solid.camera.turn = number * 4_096 + 700;
        let without = draw(&yard, &solid);
        (solid.look.line, solid.look.crease) = (165, 256);
        let (_, lined) = differ(&draw(&yard, &solid), &without);
        assert!(lined.len() > 300);
        let ids = |at: &usize| without.semantic_ids[*at];
        assert!(lined.iter().all(|at| ids(at) != SolidYard::PLANTS));
        // Flat ground has one only along its own edge.
        let inside = |at: &usize| {
            let [x, _, z] = place(&solid, &without, *at);
            x.abs() < 3.9 && z.abs() < 3.9
        };
        assert!(
            !lined
                .iter()
                .any(|at| ids(at) == SolidYard::GROUND && inside(at))
        );
        solid.look.crease = 0;
        let (_, creased) = differ(&draw(&yard, &solid), &without);
        assert!(creased.len() > lined.len());
        let person = |at: &&usize| SolidYard::PEOPLE.contains(&ids(at));
        let count = |all: &[usize]| all.iter().filter(person).count();
        assert_eq!(count(&creased), count(&lined));
    }
}

#[test]
fn sprites_have_marks_too() {
    let cases = crate::SolidStreet::new().unwrap();
    let mut scenes = (0..).map(|seed| cases.by_chance(seed));
    let mut solid = scenes.find(|solid| !solid.sprites.is_empty()).unwrap();
    let sprite = solid.sprites[0];
    solid.sprites = vec![sprite];
    solid.things.clear();
    solid.camera = crate::isometric_camera(sprite.place);
    solid.reading = SolidReading::default();
    let render = |solid: &SolidScene| {
        let bundle = SolidYard::bundle(solid.clone(), SolidYard::field(), SIZE).unwrap();
        let mut renderer = ReferenceRenderer::new(offscreen_target(SIZE[0], SIZE[1])).unwrap();
        let request = RenderRequest {
            scene: &bundle,
            resources: cases.provider(),
        };
        renderer.render(request).unwrap()
    };
    let plain = render(&solid);
    assert!(plain.semantic_ids.contains(&sprite.semantic_id.0));
    solid.look.sides = [0; 6];
    assert_eq!(render(&solid), plain);
    solid.sprites[0].marks.light = SolidLight::At {
        level: 0,
        place: [0; 2],
        floor: 0,
        tall: 1,
    };
    let (most, _) = differ(&render(&solid), &plain);
    assert!(most > 50);
    solid.sprites[0].marks = SolidMarks {
        line: SolidLine::Thing,
        ..SolidMarks::default()
    };
    solid.look.line = 0;
    assert!(differ(&render(&solid), &plain).0 > 50);
}

#[test]
fn a_look_that_changes_nothing_is_none() {
    let yard = SolidYard::new().unwrap();
    let mut solid = bare(&yard);
    for thing in &mut solid.things {
        thing.marks = SolidMarks::default();
    }
    assert!(solid.is_plain());
    let plain = draw(&yard, &solid);
    // White light, and no brighter or darker side.
    let white = LightField::new(1, 1, 3, 2, vec![[32_767, 32_767, 32_767, 0]; 24]).unwrap();
    let mut lit = bare(&yard);
    for thing in &mut lit.things {
        thing.marks.held = false;
    }
    assert!(!lit.is_plain());
    let lit = draw_in(&yard, lit, white, SIZE);
    assert_eq!(lit, plain);
}

#[test]
fn four_equal_samples_are_one() {
    // Crisp, a texel of a sprite or of ground is as wide as a pixel only in the view of
    // its art. Inside one, all four samples are the same.
    let yard = SolidYard::new().unwrap();
    let mut solid = bare(&yard);
    solid
        .things
        .retain(|thing| SolidYard::PEOPLE.contains(&thing.semantic_id.0));
    let one = draw(&yard, &solid);
    solid.look.samples = 2;
    let two = draw(&yard, &solid);
    let (_, changed) = differ(&one, &two);
    let shown = one.semantic_ids.iter().filter(|id| **id != 0).count();
    // Only along edges.
    assert!(!changed.is_empty() && changed.len() * 4 < shown);
    let width = SIZE[0] as usize;
    for at in changed {
        let around = [at - 1, at + 1, at - width, at + width].map(|at| one.semantic_ids[at]);
        let facing = &one.solid.as_ref().unwrap().facing;
        let turns = [at - 1, at + 1, at - width, at + width].map(|there| facing[there]);
        let same = around.iter().all(|id| *id == one.semantic_ids[at])
            && turns.iter().all(|turn| *turn == facing[at]);
        assert!(!same, "{at}");
    }
}

#[test]
fn finishes_count_pixels_of_the_target() {
    let yard = SolidYard::new().unwrap();
    let vignette = Vignette {
        center: [200.0, 140.0],
        radius: [120.0, 60.0],
        clear: 0.99,
        tint: [0.0; 3],
        grayscale: 0.0,
    };
    for step in [1, 2, 5] {
        let mut solid = yard.solid();
        solid.look.step = step;
        solid.camera.middle = [123, 0, 777];
        let bundle = SolidYard::bundle(solid, SolidYard::field(), SIZE).unwrap();
        let bundle = bundle.with_vignette(Some(vignette)).unwrap();
        let frame = draw_bundle(&yard, &bundle).unwrap();
        for at in 0..frame.semantic_ids.len() {
            let width = SIZE[0] as usize;
            #[allow(clippy::cast_precision_loss)]
            let [x, y] = [at % width, at / width].map(|part| part as f64);
            let away = ((x - 200.0) / 120.0).hypot((y - 140.0) / 60.0);
            let dark = pixel(&frame, at)[..3] == [0; 3];
            let slack = f64::from(step) * 1.5 / 60.0 + 0.02;
            assert!(away < 1.0 + slack || dark, "{step}: {x} {y}");
            if frame.semantic_ids[at] != 0 {
                assert!(away > 0.97 - slack || !dark, "{step}: {x} {y}");
            }
        }
        let bloom = Bloom {
            threshold: 0.2,
            strength: 1.0,
            radius: 8.0,
        };
        let bright = draw_bundle(&yard, &bundle.with_bloom(Some(bloom)).unwrap()).unwrap();
        assert!(differ(&bright, &frame).1.len() > 100);
    }
}

#[test]
fn enlarged_pixels_are_squares() {
    let yard = SolidYard::new().unwrap();
    let mut solid = yard.solid();
    solid.look.step = 4;
    solid.camera.middle = [1_000, 0, 300];
    let shift = small(&solid).shift;
    let frame = draw(&yard, &solid);
    let planes = frame.solid.as_ref().unwrap();
    let first = |at: u32, axis: usize| ((at + shift[axis]) / 4 * 4).saturating_sub(shift[axis]);
    for y in 0..SIZE[1] {
        for x in 0..SIZE[0] {
            let at = (y * SIZE[0] + x) as usize;
            let from = (first(y, 1) * SIZE[0] + first(x, 0)) as usize;
            assert_eq!(pixel(&frame, at), pixel(&frame, from));
            assert_eq!(frame.semantic_ids[at], frame.semantic_ids[from]);
            assert_eq!(planes.depth[at], planes.depth[from]);
        }
    }
}
