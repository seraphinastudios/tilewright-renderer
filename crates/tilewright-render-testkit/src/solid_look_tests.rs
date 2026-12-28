// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use crate::{
    ReferenceRenderer, SolidYard, digest_of,
    models::{Shapes, surface},
    offscreen_target, texture_envelope,
};
use std::sync::Arc;
use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
use tilewright_render_resources::{Finish, Model, ModelKind, SUBPIXEL_STEPS, SmallPicture};
use tilewright_scene::{
    Bloom, Layer, LightField, Quad, QuadCover, QuadLight, ResourceId, Sampling, SceneBundle,
    SceneLimits, SceneTables, SemanticId, SolidLight, SolidLine, SolidLook, SolidMarks, SolidModel,
    SolidReading, SolidScene, SolidSpot, SolidThing, Sprite, Stands, Vignette,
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
    // Dark on the ground and bright above it, so the height of each point counts.
    let planes = (0..6).flat_map(|plane| [[8_000 + plane % 2 * 24_000; 4]; 4]);
    let field = planes.map(|[light, ..]| [light, light, light, 0]).collect();
    let field = LightField::new(1, 1, 3, 2, field).unwrap();
    let shape = |hold: u16, samples: u8, step: i32| {
        let mut solid = yard.solid();
        solid
            .things
            .retain(|thing| thing.semantic_id.0 == SolidYard::PEOPLE[0]);
        solid.things[0].place = [step * 61, 0, step * 23];
        (solid.look.hold, solid.look.samples) = (hold, samples);
        let frame = draw_in(&yard, solid, field.clone(), SIZE);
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
fn a_spot_keeps_its_place_under_who_walks() {
    let yard = SolidYard::new().unwrap();
    let mut solid = yard.solid();
    let walks = |thing: &SolidThing| {
        [SolidYard::GROUND, SolidYard::PEOPLE[0]].contains(&thing.semantic_id.0)
    };
    solid.things.retain(walks);
    solid.look = SolidLook {
        hold: 256,
        ..SolidLook::default()
    };
    solid.camera.tilt = 1_500;
    // What is left of the ground around the foot, in thousandths.
    let around = |solid: &mut SolidScene, step: i32| {
        let place = [step * 61, 0, step * 23];
        solid.things[1].place = place;
        solid.things[1].marks.spot = None;
        for thing in &mut solid.things {
            thing.marks.light = SolidLight::Full;
        }
        let without = draw(&yard, solid);
        solid.things[1].marks.spot = Some(SolidSpot {
            radius: 1_400,
            strength: 256,
        });
        let with = draw(&yard, solid);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let [x, y] = small(solid)
            .screen(place, place, 256)
            .map(|at| at.round() as usize);
        let near = (y - 6..y + 6).flat_map(move |y| (x - 16..x + 16).map(move |x| [x, y]));
        let left = near.map(|[x, y]| {
            let at = y * SIZE[0] as usize + x;
            let ground = with.semantic_ids[at] == SolidYard::GROUND;
            let [all, left] = [&without, &with].map(|frame| i32::from(pixel(frame, at)[1]));
            ground.then(|| left * 1_000 / all)
        });
        left.collect::<Vec<_>>()
    };
    let first = around(&mut solid, 0);
    assert!(first.iter().flatten().any(|left| *left < 500));
    for step in 1..30 {
        for (one, other) in first.iter().zip(around(&mut solid, step)) {
            let (Some(one), Some(other)) = (one, other) else {
                continue;
            };
            assert!((one - other).abs() < 30, "{step}: {one} {other}");
        }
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
    let light = SolidLight::At {
        level: 0,
        place: [0; 2],
        floor: 0,
        tall: 1,
    };
    solid.sprites[0].marks.light = light;
    let lit = render(&solid);
    assert!(differ(&lit, &plain).0 > 50);
    solid.look.sides = SolidLook::default().sides;
    assert_eq!(render(&solid), lit);
    // Held it stands on a whole pixel, wherever it is.
    let shown = |held: bool, step: i32| {
        let mut solid = solid.clone();
        (solid.look.hold, solid.look.samples) = (256, 2);
        solid.sprites[0].place[0] += step * 37;
        solid.sprites[0].marks.held = held;
        let frame = render(&solid);
        let all = (0..frame.semantic_ids.len()).filter(|at| frame.semantic_ids[*at] != 0);
        let all: Vec<_> = all.collect();
        // From the first pixel of the first row on.
        all.iter()
            .map(|at| (at - all[0], pixel(&frame, *at)))
            .collect::<Vec<_>>()
    };
    let first = shown(true, 0);
    assert!((1..20).all(|step| shown(true, step) == first));
    assert!((1..20).any(|step| shown(false, step) != first));
    // A spot of its own, on itself: it lies there like a carpet.
    let mut carpet = solid.clone();
    carpet.sprites[0].stands = Stands::Flat;
    carpet.sprites[0].marks = SolidMarks {
        takes_spots: true,
        ..SolidMarks::default()
    };
    let bare = render(&carpet);
    carpet.sprites[0].marks.spot = Some(SolidSpot {
        radius: 2_000,
        strength: 256,
    });
    assert!(differ(&render(&carpet), &bare).0 > 50);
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
fn sides_darken_what_has_no_light() {
    let yard = SolidYard::new().unwrap();
    let mut solid = bare(&yard);
    for thing in &mut solid.things {
        thing.marks = SolidMarks::default();
    }
    solid.look.sides = [0; 6];
    let frame = draw(&yard, &solid);
    let shown = |at: &usize| frame.semantic_ids[*at] != 0;
    let mut all = (0..frame.semantic_ids.len()).filter(shown);
    assert!(all.all(|at| pixel(&frame, at)[..3] == [0; 3]));
}

#[test]
fn a_thin_wall_takes_the_light_of_the_side_that_is_seen() {
    let yard = SolidYard::new().unwrap();
    let mut shapes = Shapes::new(1);
    shapes.level();
    let side = 4_096;
    let corners = [[0, 0, 0], [side, 0, 0], [side, side, 0], [0, side, 0]];
    shapes.side(0, [0, 0, 127], 255, corners);
    let mut surface = surface(Finish::Plain, [200; 3]);
    surface.both_sides = true;
    let model = Model::make(&shapes.into_parts(ModelKind::Still, vec![surface])).unwrap();
    let name = (ResourceId(953), 1, digest_of(model.bytes()));
    let provider = yard.provider();
    provider.insert(name.0, 1, model.bytes().to_vec()).unwrap();
    let mut solid = bare(&yard);
    solid.models = vec![SolidModel {
        model: name,
        textures: vec![None],
    }];
    solid.things.truncate(1);
    // Red in `front` and blue in `back`.
    let colors = [[0, 30_000, 0, 0], [30_000, 0, 0, 0], [0, 0, 30_000, 0]];
    let field = colors.into_iter().flat_map(|color| [color; 8]).collect();
    let field = LightField::new(1, 1, 3, 2, field).unwrap();
    for (turn, channel) in [(0, 0), (32_768, 2)] {
        solid.camera.turn = turn;
        let frame = draw_in(&yard, solid.clone(), field.clone(), SIZE);
        let mut shown = (0..frame.semantic_ids.len()).filter(|at| frame.semantic_ids[*at] != 0);
        let mut color = [0, 0, 0, 255];
        color[channel] = 183;
        assert_eq!(shown.next().map(|at| pixel(&frame, at)), Some(color));
        assert!(shown.all(|at| pixel(&frame, at) == color));
    }
}

#[test]
fn a_pixel_shows_its_four_samples() {
    // The same picture twice as large has a pixel for each of them.
    let yard = SolidYard::new().unwrap();
    let mut solid = bare(&yard);
    let mut large = solid.clone();
    large.camera.scale *= 2;
    solid.look.samples = 2;
    let twice = SIZE.map(|side| side * 2);
    let (frame, large) = (
        draw(&yard, &solid),
        draw_in(&yard, large, SolidYard::field(), twice),
    );
    let [planes, samples] = [&frame, &large].map(|frame| frame.solid.as_ref().unwrap());
    let (width, mut edges) = (SIZE[0] as usize, 0);
    for at in 0..frame.semantic_ids.len() {
        let first = at / width * 2 * width * 2 + at % width * 2;
        let four = [first, first + 1, first + width * 2, first + width * 2 + 1];
        for channel in 0..4 {
            let sum: u32 = (four.iter().map(|at| u32::from(pixel(&large, *at)[channel]))).sum();
            assert_eq!(u32::from(pixel(&frame, at)[channel]), (sum + 2) / 4);
        }
        let depths = four.map(|at| samples.depth[at]);
        let nearest = four.into_iter().rev().max_by_key(|at| samples.depth[*at]);
        let nearest = nearest.unwrap();
        assert_eq!(planes.depth[at], samples.depth[nearest]);
        assert_eq!(planes.facing[at], samples.facing[nearest]);
        assert_eq!(frame.semantic_ids[at], large.semantic_ids[nearest]);
        edges += u32::from(depths.iter().max() != depths.iter().min());
    }
    assert!(edges > 1_000);
}

#[test]
fn the_line_is_as_wide_with_two_samples() {
    let yard = SolidYard::new().unwrap();
    let black = |samples: u8| {
        let mut solid = yard.solid();
        solid.look = SolidLook {
            samples,
            line: 0,
            ..bare(&yard).look
        };
        solid
            .things
            .retain(|thing| thing.semantic_id.0 == SolidYard::PEOPLE[0]);
        let frame = draw(&yard, &solid);
        let lined = |at: &usize| frame.semantic_ids[*at] != 0 && pixel(&frame, *at)[2] < 8;
        (0..frame.semantic_ids.len()).filter(lined).count()
    };
    let [one, two] = [1, 2].map(black);
    assert!(one > 60 && two * 10 > one * 8, "{one} {two}");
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

/// How often spots on surfaces jump and jump back while the camera turns by a degree a
/// picture, of 1,000: on ground, on what else looks up, and on steep sides.
fn jumps(yard: &SolidYard, calm: u16, samples: u8) -> [f64; 3] {
    const PICTURES: u16 = 14;
    let white = LightField::new(1, 1, 3, 2, vec![[32_767, 32_767, 32_767, 0]; 24]).unwrap();
    let width = SIZE[0] as usize;
    let mut counts = [[0_u32; 2]; 3];
    for start in [57_344_u16, 9_000, 25_000, 41_500] {
        let at_turn = |number: u16| {
            let mut solid = yard.solid();
            solid.camera.turn = start.wrapping_add(number * 182);
            (solid.reading.calm, solid.look.samples) = (calm, samples);
            solid
        };
        let frames: Vec<_> = (0..PICTURES)
            .map(|number| {
                let solid = at_turn(number);
                (draw_in(yard, solid.clone(), white.clone(), SIZE), solid)
            })
            .collect();
        // Spots all over the first picture, followed as long as they show.
        let mut first = bare(yard);
        first.camera = frames[0].1.camera;
        let shown = draw_in(yard, first.clone(), white.clone(), SIZE);
        for from in (0..shown.semantic_ids.len()).step_by(3) {
            let id = shown.semantic_ids[from];
            let up = shown.solid.as_ref().unwrap().facing[from][1];
            let kind = match id {
                SolidYard::GROUND => 0,
                _ if id < SolidYard::WALLS && id > SolidYard::ROCK || id == 0 => continue,
                _ => 1 + usize::from(up < 76),
            };
            #[allow(clippy::cast_possible_truncation)]
            let spot = place(&first, &shown, from).map(|part| (part * 4_096.0).round() as i32);
            let colors: Vec<_> = frames
                .iter()
                .map(|(frame, solid)| color_at(frame, solid, spot, id, width))
                .collect();
            for three in colors.windows(3) {
                let [Some(one), Some(two), Some(three)] = [three[0], three[1], three[2]] else {
                    continue;
                };
                let far = |one: [f64; 3], other: [f64; 3]| {
                    let apart = one.into_iter().zip(other);
                    apart
                        .map(|(one, other)| (one - other).abs())
                        .fold(0.0, f64::max)
                };
                counts[kind][0] += 1;
                let jumped = far(one, two) > 24.0 && far(two, three) > 24.0;
                counts[kind][1] += u32::from(jumped && far(one, three) < 12.0);
            }
        }
    }
    counts.map(|[seen, back]| {
        assert!(seen > 10_000, "{seen}");
        f64::from(back) / f64::from(seen) * 1_000.0
    })
}

/// The colour at a spot of a surface, between the four pixels around it, or `None` near
/// an edge or behind something.
fn color_at(
    frame: &FrameOutput,
    solid: &SolidScene,
    spot: [i32; 3],
    id: u32,
    width: usize,
) -> Option<[f64; 3]> {
    let there = small(solid).screen(spot, [0; 3], 0).map(|at| at - 0.5);
    let [x, y] = there.map(f64::floor);
    let [right, down] = [there[0] - x, there[1] - y];
    let inside = |at: f64, side: u32| at >= 2.0 && at < f64::from(side) - 3.0;
    if !inside(x, SIZE[0]) || !inside(y, SIZE[1]) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let at = y as usize * width + x as usize;
    let planes = frame.solid.as_ref()?;
    let around = [at, at + 1, at + width, at + width + 1];
    let wider = [at - 1, at - width, at + 2, at + 2 * width];
    let same = |other: &usize| {
        frame.semantic_ids[*other] == id && planes.facing[*other] == planes.facing[at]
    };
    if !around.iter().chain(&wider).all(same) {
        return None;
    }
    let shares = [
        (1.0 - right) * (1.0 - down),
        right * (1.0 - down),
        (1.0 - right) * down,
        right * down,
    ];
    Some([0, 1, 2].map(|part| {
        let parts = around.iter().zip(shares);
        parts
            .map(|(at, share)| f64::from(pixel(frame, *at)[part]) * share)
            .sum()
    }))
}

#[test]
fn surfaces_stay_calm_while_the_camera_turns() {
    let yard = SolidYard::new().unwrap();
    let calm = jumps(&yard, 256, 2);
    let crisp = jumps(&yard, 0, 2);
    let one = jumps(&yard, 0, 1);
    println!("of 1,000 spots jump: calm {calm:.2?}, crisp {crisp:.2?}, one sample {one:.2?}");
    assert!(calm.iter().all(|part| *part <= 2.0), "{calm:?}");
    assert!(calm.iter().sum::<f64>() < crisp.iter().sum::<f64>());
}

/// Four by four tiles, and a field whose light changes all over each of them.
#[test]
#[allow(clippy::too_many_lines)] // It builds the same ground twice.
fn flat_ground_takes_light_as_painted_ground_does() {
    const TILES: u16 = 4;
    let yard = SolidYard::new().unwrap();
    let provider = yard.provider();
    let (bytes, texture) = texture_envelope(1, 1, &[[200, 170, 140, 255]]);
    provider.insert(ResourceId(950), 1, bytes).unwrap();
    let mut shapes = Shapes::new(1);
    shapes.level();
    let side = 4_096;
    let corners = [[0, 0, side], [side, 0, side], [side, 0, 0], [0, 0, 0]];
    shapes.side(0, [0, 127, 0], 255, corners);
    let surfaces = vec![surface(Finish::Plain, [200, 170, 140])];
    let model = Model::make(&shapes.into_parts(ModelKind::Still, surfaces)).unwrap();
    let name = (ResourceId(951), 1, digest_of(model.bytes()));
    provider.insert(name.0, 1, model.bytes().to_vec()).unwrap();

    // Two samples a side for each tile: the ground plane and the raised one.
    let samples = (0..2 * 64_u16).map(|at| {
        let light = |by: u16| 6_000 + at * by % 41 * 600;
        [light(17), light(29), light(7), 0]
    });
    let field = LightField::new(TILES.into(), TILES.into(), 1, 2, samples.collect()).unwrap();
    let mut solid = yard.solid();
    solid.look = SolidLook {
        light_from: [-2; 2],
        ..SolidLook::default()
    };
    solid.models = vec![SolidModel {
        model: name,
        textures: vec![None],
    }];
    let tiles = (0..TILES).flat_map(|z| (0..TILES).map(move |x| [x, z]));
    let first = solid.things[0];
    solid.things = (1..)
        .zip(tiles.clone())
        .map(|(id, tile)| {
            let [x, z] = tile.map(|at| i32::from(at) - 2);
            SolidThing {
                semantic_id: SemanticId(id),
                model: 0,
                place: [x * 4_096, 0, z * 4_096],
                marks: SolidMarks {
                    light: SolidLight::Own {
                        ground: 0,
                        tiles: [x, z, x + 1, z + 1],
                        sides: None,
                        floor: 0,
                        tall: 4_096,
                    },
                    ..SolidMarks::default()
                },
                ..first
            }
        })
        .collect();
    let quads = (1..).zip(tiles).map(|(id, [x, z])| {
        let corners = [[x, z], [x + 1, z], [x + 1, z + 1], [x, z + 1]];
        let sprite = Quad::from(Sprite {
            semantic_id: SemanticId(id),
            resource_id: ResourceId(950),
            resource_revision: 1,
            resource_digest: texture,
            frame: None,
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
            depth: 0,
            painter_order: id,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer: Layer::World,
        });
        #[allow(clippy::cast_possible_truncation)]
        let positions = corners.map(|corner| {
            let [x, z] = corner.map(|at| (i32::from(at) - 2) * 4_096);
            small(&solid)
                .screen([x, 0, z], [0; 3], 0)
                .map(|at| at as f32)
        });
        Quad {
            positions,
            light: Some(QuadLight {
                level: 0,
                tiles: [x, z, x + 1, z + 1],
                at: corners.map(|[x, z]| [f32::from(x), f32::from(z), 0.0]),
                cover: QuadCover::NONE,
            }),
            ..sprite
        }
    });
    let quads: Vec<_> = quads.collect();
    let ours = SolidYard::bundle(solid, field.clone(), SIZE).unwrap();
    let tables = SceneTables {
        light: Some(Arc::new(field)),
        ..SceneTables::default()
    };
    let (viewport, clear) = (ours.viewport(), ours.clear_color());
    let limits = SceneLimits::default();
    let painted = SceneBundle::from_tables(1, 0, viewport, clear, tables, quads, limits).unwrap();
    let [ours, painted] = [&ours, &painted].map(|scene| draw_bundle(&yard, scene).unwrap());
    keep("flat-solid", &ours);
    keep("flat-painted", &painted);
    let mut seen = 0;
    for at in 0..ours.semantic_ids.len() {
        // Along an edge the two may round to different tiles.
        if ours.semantic_ids[at] == 0 || ours.semantic_ids[at] != painted.semantic_ids[at] {
            continue;
        }
        seen += 1;
        let pair = pixel(&ours, at).into_iter().zip(pixel(&painted, at));
        let most = pair.map(|(one, other)| one.abs_diff(other)).max().unwrap();
        assert!(
            most <= 1,
            "{at}: {:?} {:?}",
            pixel(&ours, at),
            pixel(&painted, at)
        );
    }
    let all = ours.semantic_ids.iter().filter(|id| **id != 0).count();
    assert!(seen * 100 > all * 97, "{seen} of {all}");
}

#[test]
fn the_interface_keeps_its_own_pixels() {
    let yard = SolidYard::new().unwrap();
    let mut solid = yard.solid();
    solid.look.step = 4;
    let (bytes, digest) = texture_envelope(2, 1, &[[255, 0, 255, 255], [0, 255, 0, 255]]);
    let provider = yard.provider();
    provider.insert(ResourceId(952), 1, bytes).unwrap();
    let world = SolidYard::bundle(solid, SolidYard::field(), SIZE).unwrap();
    let quad = Quad::from(Sprite {
        semantic_id: SemanticId(700),
        resource_id: ResourceId(952),
        resource_revision: 1,
        resource_digest: digest,
        frame: None,
        x: 201.0,
        y: 153.0,
        width: 2.0,
        height: 1.0,
        depth: 0,
        painter_order: 0,
        color: [1.0; 4],
        sampling: Sampling::Nearest,
        layer: Layer::Interface,
    });
    let without = draw_bundle(&yard, &world).unwrap();
    let with = world.with_overlay([quad], SceneLimits::default()).unwrap();
    let with = draw_bundle(&yard, &with).unwrap();
    let at = (153 * SIZE[0] + 201) as usize;
    assert_eq!(differ(&with, &without).1, [at, at + 1]);
    assert_eq!(pixel(&with, at), [255, 0, 255, 255]);
    assert_eq!(pixel(&with, at + 1), [0, 255, 0, 255]);
}
