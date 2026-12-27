// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Effects among art that draws in parts: large art, and art cut at floors.

#![allow(clippy::cast_precision_loss)]

use super::{
    Anchor, HeightField, Level, Lighting, PlacedEffect, WorldObject, WorldView, compile,
    effects_placed_tests::{
        ISOMETRIC, Random, field, ground, person, placed, random_view, scene, spot, with,
    },
    repair::REPAIRED,
    retained::{RetainedWorld, WorldUpdate},
    tests::texture,
};
use std::sync::Arc;
use tilewright_scene::{PARTICLE_STEPS, Reveal, SceneLimits, SemanticId};

const ART: u32 = 900;

/// Standing art of this size with its front tile at [4, 4].
fn art(footprint: [u16; 2], [width, height]: [u32; 2]) -> WorldObject {
    let picture = texture(5, width, height);
    WorldObject {
        footprint,
        ..WorldObject::new(
            SemanticId(ART),
            footprint.map(|side| 5 - i64::from(side)),
            3,
            Anchor::Standing,
            picture,
        )
    }
}

fn among(objects: impl IntoIterator<Item = WorldObject>) -> WorldView {
    let mut view = field(ISOMETRIC);
    view.objects.extend(objects);
    view
}

/// How many quads of an object that the only particle overlaps draw before
/// it, and how many after it.
#[allow(clippy::similar_names)]
fn around(view: &WorldView, id: u32) -> [usize; 2] {
    let scene = scene(view);
    let ([run], [particle]) = (scene.particle_runs(), scene.particles()) else {
        panic!("{:?}", scene.particle_runs());
    };
    let mut counts = [0; 2];
    for (index, quad) in scene.quads().iter().enumerate() {
        let meets = (0..2).all(|axis| {
            let at = quad.positions.map(|at| f64::from(at[axis]));
            let steps = f64::from(PARTICLE_STEPS);
            let middle = f64::from(particle.center[axis]) / steps;
            let half = f64::from(particle.half[axis]) / steps;
            at.into_iter().fold(f64::MAX, f64::min) < middle + half
                && at.into_iter().fold(f64::MIN, f64::max) > middle - half
        });
        // What art has below the front edges of its footprint draws with its
        // front strip. Art that follows them has nothing there.
        let low = quad.positions.iter().all(|[x, y]| {
            let edge = 252.0 - (x - 320.0).abs() / 2.0;
            *y > edge - 1.5
        });
        // The one row of last pixels under a floor goes with the floor.
        let row = view.cut_at_floors && quad.part & 0x8000 != 0;
        let shown = quad.reveal != Reveal::Copy && meets && !low && !row;
        if quad.semantic_id.0 == id && shown {
            counts[usize::from(index >= run.quads)] += 1;
        }
    }
    counts
}

#[test]
fn a_fire_is_behind_or_before_each_strip_of_a_house() {
    let view = among([art([2, 2], [96, 110])]);
    let at = |tile: [f64; 2], size, height| {
        around(&with(&view, [placed(spot(size), tile, height)]), ART)
    };
    for size in [6.0, 40.0] {
        // Behind it, in the middle and to both sides.
        for tile in [[2.5, 2.5], [3.5, 2.5], [2.5, 3.5], [4.5, 2.5], [2.5, 4.5]] {
            let [before, after] = at(tile, size, 10.0);
            assert!(before == 0 && after > 0, "{tile:?} {size}");
        }
        // Before its front corner, and before both of its front sides, whose
        // rear ends lie behind the front corner.
        for tile in [[5.5, 5.5], [5.5, 4.5], [4.5, 5.5], [5.5, 3.7], [3.7, 5.5]] {
            let [before, after] = at(tile, size, 24.0);
            assert!(before > 0 && after == 0, "{tile:?} {size}");
        }
    }
}

#[test]
fn a_fire_anywhere_is_on_the_right_side_of_large_art() {
    let mut random = Random(3);
    let mut counts = [0; 2];
    for _ in 0..4_000 {
        let footprint = [0, 1].map(|_| u16::try_from(1 + random.roll(4)).unwrap());
        // As wide as its footprint, with its front corner in the middle.
        let [across, down] = footprint.map(u32::from);
        let house = art(footprint, [across.max(down) * 48, 140]);
        let place = [0, 1].map(|_| f64::from(random.roll(90)) / 10.0 + 0.05);
        let [first, last] = [house.tile, [4, 4]].map(|tile| tile.map(|at| at as f64));
        // How far it is to the footprint along the way to the viewer.
        let enters = (0..2).map(|axis| first[axis] - place[axis]);
        let leaves = (0..2).map(|axis| last[axis] + 1.0 - place[axis]);
        let (enters, leaves) = (
            enters.fold(f64::MIN, f64::max),
            leaves.fold(f64::MAX, f64::min),
        );
        if enters >= leaves || (enters < 0.0 && leaves > 0.0) {
            // Beside it, or on it.
            continue;
        }
        let height = f64::from(random.roll(60));
        let fire = placed(spot(4.0), place, height);
        let floors = random.roll(2) == 0;
        let house = [house];
        let view = if floors { floored(house) } else { among(house) };
        let [before, after] = around(&with(&view, [fire]), ART);
        let shows = [before, after][usize::from(enters >= 0.0)];
        let wrong = before + after - shows;
        assert!(wrong == 0, "{footprint:?} {place:?} {height} {floors}");
        counts[usize::from(enters >= 0.0)] += shows;
    }
    assert!(counts.iter().all(|count| *count > 300), "{counts:?}");
}

#[test]
fn a_fire_on_a_table_shows_over_it_and_not_over_who_stands_beside_it() {
    for (footprint, fire, person_at) in [([1, 5], [4.5, 0.5], [5, 1]), ([5, 1], [0.5, 4.5], [1, 5])]
    {
        let table = WorldObject {
            offset_px: [if footprint[0] == 1 { 48.0 } else { -48.0 }, 0.0],
            ..art(footprint, [144, 80])
        };
        let view = among([table, person(901, person_at)]);
        for size in [6.0, 30.0] {
            let burning = |layer_rank| {
                let fire = PlacedEffect {
                    layer_rank,
                    ..placed(spot(size), fire, 4.0)
                };
                with(&view, [fire])
            };
            let [before, after] = around(&burning(4), ART);
            assert!(before > 0 && after == 0, "{footprint:?} {size}");
            assert_eq!(around(&burning(4), 901), [0, 1], "{footprint:?} {size}");
            // Under it, all of the table covers the fire.
            let [before, after] = around(&burning(2), ART);
            assert!(before == 0 && after > 0, "{footprint:?} {size}");
        }
    }
}

#[test]
fn a_fire_on_a_bed_shows_over_it_on_both_of_its_tiles() {
    let bed = WorldObject {
        underfoot: true,
        ..art([1, 2], [72, 50])
    };
    let view = among([bed]);
    for y in [3.3, 3.8, 4.3, 4.8] {
        let fire = PlacedEffect {
            layer_rank: 4,
            ..placed(spot(20.0), [4.5, y], 6.0)
        };
        let [before, after] = around(&with(&view, [fire]), ART);
        assert!(before > 0 && after == 0, "{y}");
    }
}

/// The strip that is under such a fire on the screen draws at the front of the
/// house, much further ahead than anything else that matters for the fire.
#[test]
fn a_fire_at_the_rear_of_a_huge_house_is_over_it_by_rank() {
    let mut view = among([art([30, 30], [1_440, 1_000])]);
    view.camera.center = [-20.0; 2];
    for (layer_rank, shows) in [(2, false), (4, true)] {
        let fire = PlacedEffect {
            layer_rank,
            ..placed(spot(6.0), [-24.5, -24.5], 4.0)
        };
        let [before, after] = around(&with(&view, [fire]), ART);
        assert_eq!([before > 0, after > 0], [shows, !shows], "{layer_rank}");
    }
}

/// A floor 48 px above the tiles from [3, 3] to [5, 5], which cuts what
/// stands under it.
fn floored(objects: impl IntoIterator<Item = WorldObject>) -> WorldView {
    let mut view = among(objects);
    let floor = HeightField {
        origin: [3, 3],
        width: 3,
        height: 3,
        heights: vec![Some(48); 9],
    };
    view.surfaces.insert((0, 1), Arc::new(floor));
    view.cut_at_floors = true;
    let tiles = (3..6).flat_map(|y| (3..6).map(move |x| [x, y]));
    let floors = (500..).zip(tiles).map(|(id, tile)| WorldObject {
        surface: 1,
        ..ground(id, tile)
    });
    view.objects.extend(floors);
    view
}

fn floor_id([x, y]: [u32; 2]) -> u32 {
    500 + (y - 3) * 3 + x - 3
}

#[test]
fn a_fire_under_a_floor_that_cuts_stays_under_it_and_one_on_it_shows() {
    // Something behind the fire and something before it on the same tile, both
    // of them higher than the floor.
    let tall = |id, layer_rank| WorldObject {
        semantic_id: SemanticId(id),
        layer_rank,
        ..art([1, 1], [40, 90])
    };
    let view = floored([tall(900, 2), tall(901, 4)]);
    let at = |surface, height| {
        let fire = PlacedEffect {
            surface,
            ..placed(spot(12.0), [4.5, 4.5], height)
        };
        with(&view, [fire])
    };
    // High up, where the floor hides it.
    let high = at(0, 44.0);
    let own = floor_id([4, 4]);
    assert_eq!(around(&high, own), [0, 1]);
    // Last pixels draw before the floor: those behind the fire first.
    let scene = scene(&high);
    let run = scene.particle_runs()[0].quads;
    let last = |id| {
        let quads = scene.quads();
        let floor = quads.iter().position(|quad| quad.semantic_id.0 == own);
        let mut places = (0..floor.unwrap()).filter(|at| quads[*at].semantic_id.0 == id);
        let first = places.next().unwrap();
        (first, places.next_back().unwrap_or(first))
    };
    assert!(last(900).1 < run && last(901).0 >= run);

    // Near the ground it goes between the two.
    let low = at(0, 6.0);
    assert!(around(&low, 900)[1] == 0 && around(&low, 901)[0] == 0);
    // On the floor it covers that and all below.
    for id in [own, 900, 901] {
        assert_eq!(around(&at(1, 4.0), id)[1], 0, "{id}");
    }
}

#[test]
fn a_fire_goes_by_the_strips_of_a_house_under_a_floor() {
    let view = floored([art([2, 2], [96, 110])]);
    let at = |tile: [f64; 2], layer_rank, height| {
        let fire = PlacedEffect {
            layer_rank,
            ..placed(spot(20.0), tile, height)
        };
        around(&with(&view, [fire]), ART)
    };
    // Under it, low and right below the floor.
    for tile in [[3.5, 3.5], [4.5, 3.5], [3.5, 4.5], [4.5, 4.5]] {
        for height in [4.0, 40.0] {
            let [before, after] = at(tile, 2, height);
            // Higher up, the floor hides both.
            assert!(before == 0 && (after > 0 || height > 4.0), "{tile:?}");
        }
    }
    for tile in [[5.5, 5.5], [5.5, 3.5], [3.5, 5.5]] {
        let [before, after] = at(tile, 3, 10.0);
        assert!(before > 0 && after == 0, "{tile:?}");
    }
}

#[test]
fn who_stands_under_a_floor_changes_nothing_for_a_wide_glow_on_it() {
    let glow = |objects: Vec<WorldObject>| {
        let glow = PlacedEffect {
            surface: 1,
            ..placed(spot(90.0), [3.5, 3.5], 0.0)
        };
        let view = with(&floored(objects), [glow]);
        let floors = (500..509).map(|id| around(&view, id));
        floors.collect::<Vec<_>>()
    };
    let alone = glow(Vec::new());
    assert!(alone.iter().all(|[_, after]| *after == 0), "{alone:?}");
    let tall = art([1, 1], [40, 90]);
    let house = art([2, 2], [96, 110]);
    for below in [tall.clone(), house.clone()] {
        assert_eq!(glow(vec![below]), alone);
    }
    // Nor does who is too short to reach the floor.
    for tile in [[4, 3], [4, 4], [5, 5]] {
        for height in [20, 30, 46] {
            let below = WorldObject {
                tile,
                ..art([1, 1], [30, height])
            };
            assert_eq!(glow(vec![below]), alone, "{tile:?} {height}");
        }
    }
    // Who stands on the floor covers it.
    let upstairs = WorldObject { surface: 1, ..tall };
    assert_ne!(glow(vec![upstairs]), alone);
}

/// A floor over the whole field, of a level of its own or a deck of this one.
fn roofed(objects: impl IntoIterator<Item = WorldObject>, height: i32, level: bool) -> WorldView {
    let mut view = among(objects);
    if level {
        let floor = Level {
            elevation: height,
            heights: HeightField::empty(),
        };
        view.levels.insert(1, Arc::new(floor));
    } else {
        let deck = HeightField {
            origin: [0, 0],
            width: 9,
            height: 9,
            heights: vec![Some(height); 81],
        };
        view.surfaces.insert((0, 1), Arc::new(deck));
    }
    view.cut_at_floors = true;
    let tiles = (0..9).flat_map(|y| (0..9).map(move |x| [x, y]));
    let floors = (500..).zip(tiles).map(|(id, tile)| WorldObject {
        level: i16::from(level),
        surface: u16::from(!level),
        ..ground(id, tile)
    });
    view.objects.extend(floors);
    view
}

#[test]
fn who_is_downstairs_changes_nothing_for_a_glow_upstairs() {
    for (level, height) in [(true, 64), (true, 96), (false, 48), (false, 64)] {
        for size in [40.0, 60.0, 90.0, 120.0] {
            let over = |below: Option<WorldObject>| {
                let glow = PlacedEffect {
                    level: i16::from(level),
                    surface: u16::from(!level),
                    ..placed(spot(size), [3.5, 3.5], 0.0)
                };
                let view = with(&roofed(below, height, level), [glow]);
                let over = (500..581).filter(|id| around(&view, *id)[1] > 0);
                over.count()
            };
            assert_eq!(over(None), 0);
            for (tile, picture) in [
                ([4, 3], [30, 20]),
                ([4, 3], [30, 46]),
                ([4, 4], [30, 46]),
                ([4, 4], [40, 90]),
                ([4, 3], [40, 200]),
                ([5, 5], [30, 46]),
            ] {
                let below = WorldObject {
                    tile,
                    ..art([1, 1], picture)
                };
                let over = over(Some(below));
                assert_eq!(over, 0, "{level} {height} {size} {tile:?} {picture:?}");
            }
        }
    }
}

/// Where the only run of particles draws, and all draws of the art.
fn run_and_art(view: &WorldView) -> (usize, Vec<usize>) {
    let scene = scene(view);
    let quads = scene.quads().iter().enumerate();
    let own = quads.filter(|(_, quad)| quad.semantic_id.0 == ART);
    (
        scene.particle_runs()[0].quads,
        own.map(|(index, _)| index).collect(),
    )
}

#[test]
fn a_wide_glow_is_behind_the_last_pixels_of_who_stands_before_it() {
    let glow = placed(spot(30.0), [3.5, 3.5], 0.0);
    for tile in [[4, 3], [3, 4]] {
        let person = WorldObject {
            tile,
            ..art([1, 1], [40, 90])
        };
        let (run, person) = run_and_art(&with(&roofed([person], 48, true), [glow.clone()]));
        assert!(run <= person[0], "{tile:?}: {run} {person:?}");
    }
}

#[test]
fn a_wide_glow_on_a_bed_covers_the_last_pixels_of_that() {
    for (footprint, tile) in [([1, 2], [4.5, 3.5]), ([2, 1], [3.5, 4.5])] {
        let bed = WorldObject {
            underfoot: true,
            ..art(footprint, [72, 50])
        };
        let glow = PlacedEffect {
            layer_rank: 4,
            ..placed(spot(40.0), tile, 0.0)
        };
        let scene = scene(&with(&floored([bed]), [glow]));
        let last = scene
            .quads()
            .iter()
            .rposition(|quad| quad.semantic_id.0 == ART && quad.part & 0x8000 != 0);
        let run = scene.particle_runs()[0].quads;
        assert!(last.unwrap() < run, "{footprint:?}: {last:?} {run}");
    }
}

#[test]
fn a_wide_glow_on_a_floor_is_behind_art_that_is_only_partly_under_it() {
    for (footprint, tile) in [([1, 2], [4, 2]), ([2, 1], [2, 4])] {
        let below = WorldObject {
            tile,
            ..art(footprint, [40, 90])
        };
        let glow = PlacedEffect {
            surface: 1,
            ..placed(spot(40.0), [3.5, 3.5], 0.0)
        };
        let (run, art) = run_and_art(&with(&floored([below]), [glow]));
        assert!(run <= *art.last().unwrap(), "{footprint:?}: {run} {art:?}");
    }
}

#[test]
fn a_fire_on_a_table_stays_under_the_floor_that_covers_it() {
    let mut random = Random(11);
    for height in [48_u32, 96] {
        for footprint in [[1, 1], [2, 1], [1, 3], [2, 2], [3, 3]] {
            let [across, down] = footprint.map(u32::from);
            let table = WorldObject {
                offset_px: [(down as f32 - across as f32) * 12.0, 0.0],
                ..art(footprint, [(across + down) * 24, (across + down) * 12 + 20])
            };
            let view = roofed([table], i32::try_from(height).unwrap(), false);
            for _ in 0..60 {
                let part = |side: u16| f64::from(side) * f64::from(random.roll(1_000)) / 1_000.0;
                let tile = footprint.map(part).map(|back| 4.999 - back);
                let up = 20 + random.roll(height - 24);
                // The way to the viewer goes up a tile's height each tile.
                let ahead = f64::from(height - up) / 24.0;
                let [x, y] = tile.map(|at| (at + ahead).floor());
                if x > 8.0 || y > 8.0 {
                    continue;
                }
                let fire = PlacedEffect {
                    layer_rank: 4,
                    ..placed(spot(8.0), tile, up.into())
                };
                let scene = scene(&with(&view, [fire]));
                let mut quads = scene.quads().iter();
                let floor = quads.position(|quad| {
                    let id = f64::from(quad.semantic_id.0);
                    (id - (500.0 + y * 9.0 + x)).abs() < 0.5
                });
                let run = scene.particle_runs()[0].quads;
                assert!(
                    run <= floor.unwrap(),
                    "{height} {footprint:?} {tile:?} {up}"
                );
            }
        }
    }
}

#[test]
fn a_small_fire_goes_past_no_strip_that_it_does_not_touch() {
    for side in [0, 1] {
        let mut footprint = [1, 1];
        footprint[side] = 5;
        let table = WorldObject {
            offset_px: [if side == 0 { -48.0 } else { 48.0 }, 0.0],
            ..art(footprint, [144, 80])
        };
        for back in 0..5 {
            let mut tile = [4, 4];
            tile[side] -= back;
            let mut beside = tile;
            beside[1 - side] += 1;
            // In the half of its tile that is nearer to them.
            let mut place = tile.map(|at| at as f64 + 0.5);
            place[side] -= 0.2;
            place[1 - side] += 0.2;
            let fire = PlacedEffect {
                layer_rank: 4,
                ..placed(spot(4.0), place, 22.0)
            };
            let view = with(&among([table.clone(), person(901, beside)]), [fire]);
            assert_eq!(around(&view, 901), [0, 1], "{side} {back}");
            assert_eq!(around(&view, ART)[1], 0, "{side} {back}");
        }
    }
}

#[test]
fn copies_that_show_through_draw_after_all_fires() {
    let mut house = art([2, 2], [96, 110]);
    house.show_through = 0.5;
    let fires = [[2.5, 2.5], [5.5, 5.5]].map(|tile| placed(spot(20.0), tile, 10.0));
    let scene = scene(&with(&among([house]), fires));
    let quads = scene.quads();
    let copies = quads.iter().position(|quad| quad.reveal == Reveal::Copy);
    let runs = scene.particle_runs();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|run| run.quads <= copies.unwrap()));
}

#[test]
fn a_world_of_pieces_at_its_limits_takes_no_harm_from_effects() {
    let mut view = floored([art([2, 2], [96, 110])]);
    view.lighting = Some(Lighting::default());
    // The least of each limit that this world fits in.
    let fits = |view: &WorldView, limits| compile(view, limits).is_ok();
    let least = |set: fn(&mut SceneLimits, u32)| {
        let (mut low, mut high) = (0_u32, 1 << 27);
        while low + 1 < high {
            let middle = u32::midpoint(low, high);
            let mut limits = SceneLimits::default();
            set(&mut limits, middle);
            if fits(&view, limits) {
                high = middle;
            } else {
                low = middle;
            }
        }
        let mut limits = SceneLimits::default();
        set(&mut limits, high);
        limits
    };
    let quads = least(|limits, most| limits.maximum_quads = most as usize);
    let samples = least(|limits, most| limits.maximum_raster_samples = most.into());
    let mut emitter = spot(20.0);
    emitter.lit = true;
    let fires = [[2.5, 2.5], [5.5, 5.5], [4.5, 1.5]];
    let burning = with(&view, fires.map(|tile| placed(emitter.clone(), tile, 10.0)));
    let plain = scene(&view);
    let compiled = compile(&burning, quads).unwrap();
    assert_eq!(compiled.particles().len(), 3);
    assert_eq!(compiled.quads(), plain.quads());
    // What the pieces take leaves room for some of them or none.
    let mut shown = Vec::new();
    for room in [0, 500, 5_000] {
        let compiled = compile(
            &burning,
            SceneLimits {
                maximum_raster_samples: samples.maximum_raster_samples + room,
                ..samples
            },
        );
        let compiled = compiled.unwrap();
        assert_eq!(compiled.quads(), plain.quads());
        shown.push(compiled.particles().len());
    }
    assert!(shown.is_sorted() && shown[2] == 3, "{shown:?}");
}

/// A fire over every tile of ground, on every level and surface.
fn burning(random: &mut Random) -> WorldView {
    let mut view = random_view(random, ISOMETRIC);
    let ground = |object: &&WorldObject| object.anchor == Anchor::Ground;
    let fires: Vec<_> = view
        .objects
        .iter()
        .filter(ground)
        .map(|object| {
            let within = object.tile.map(|at| at as f64 + 0.5);
            let size = 4.0 + f64::from(random.roll(40));
            PlacedEffect {
                level: object.level,
                surface: object.surface,
                layer_rank: 3,
                ..placed(spot(size), within, f64::from(random.roll(30)))
            }
        })
        .collect();
    view.effects = (0..).zip(fires.into_iter().map(Arc::new)).collect();
    view
}

#[test]
fn fires_keep_their_places_while_people_walk() {
    let limits = SceneLimits::default();
    let before = REPAIRED.get();
    let mut steps = 0;
    for seed in 0..40 {
        let mut random = Random(seed);
        let view = burning(&mut random);
        let mut world = RetainedWorld::new(view.camera, limits);
        let mut update = WorldUpdate {
            heights: Some(view.heights),
            stretch: Some(view.stretch),
            cut_at_floors: Some(true),
            ground_layer_ranks: Some(view.ground_layer_ranks),
            ..WorldUpdate::default()
        };
        let levels = view.levels.into_iter();
        update.levels = levels.map(|(level, one)| (level, Some(one))).collect();
        let surfaces = view.surfaces.into_iter();
        update.surfaces = surfaces.map(|(key, one)| (key, Some(one))).collect();
        let effects = view.effects.iter();
        update.effects = effects.map(|(id, one)| (*id, Some(one.clone()))).collect();
        let people = view.objects.iter();
        let people: Vec<_> = people
            .filter(|object| object.anchor == Anchor::Standing && !object.overhead)
            .cloned()
            .collect();
        for object in view.objects {
            update.put(object);
        }
        world.frame(update, view.camera, 0).unwrap();
        for step in 0..60 {
            let mut update = WorldUpdate::default();
            let effects = u32::try_from(view.effects.len()).unwrap();
            let id = random.roll(effects);
            let fire = PlacedEffect {
                start_millis: 0,
                layer_rank: u16::try_from(random.roll(5)).unwrap(),
                ..(*view.effects[&random.roll(effects)]).clone()
            };
            update.effects = [(id, (random.roll(3) > 0).then(|| Arc::new(fire)))].into();
            // Effects alone neither make an order anew nor repair it.
            let walks = random.roll(4) > 0;
            if walks {
                let known = &people[random.roll(u32::try_from(people.len()).unwrap()) as usize];
                update.put(WorldObject {
                    tile: [0; 2].map(|_| i64::from(random.roll(8))),
                    offset_px: [0; 2].map(|_| random.roll(32) as f32 - 16.0),
                    ..known.clone()
                });
                steps += 1;
            }
            let order = world.order_place();
            let kept = world.frame(update, view.camera, 0).unwrap();
            assert!(kept.particles().len() > 10);
            assert!(kept == scene(&world.view()), "{seed}, {step}");
            world.assert_order("fires");
            assert!(walks || world.order_place() == order, "{seed}, {step}");
        }
    }
    assert_eq!(REPAIRED.get() - before, steps);
}

/// Everything of a view, as the first update of a kept world.
fn all_of(view: WorldView) -> WorldUpdate {
    let mut update = WorldUpdate {
        heights: Some(view.heights),
        stretch: Some(view.stretch),
        cut_at_floors: Some(view.cut_at_floors),
        ground_layer_ranks: Some(view.ground_layer_ranks),
        ..WorldUpdate::default()
    };
    let levels = view.levels.into_iter();
    update.levels = levels.map(|(level, one)| (level, Some(one))).collect();
    let surfaces = view.surfaces.into_iter();
    update.surfaces = surfaces.map(|(key, one)| (key, Some(one))).collect();
    let effects = view.effects.into_iter();
    update.effects = effects.map(|(id, one)| (id, Some(one))).collect();
    for object in view.objects {
        update.put(object);
    }
    update
}

/// Effects that move, end and go with their level or surface touch the kept
/// draw order as little as others, whether people walk meanwhile or not.
#[test]
#[allow(clippy::too_many_lines)] // One kind of change after another.
fn moving_fires_keep_their_places_while_people_walk() {
    let limits = SceneLimits::default();
    let before = REPAIRED.get();
    let (mut repairs, mut moves, mut forgotten) = (0, 0, 0);
    for seed in 0..10 {
        let mut random = Random(seed);
        let mut view = random_view(&mut random, ISOMETRIC);
        view.effects.clear();
        let mut world = RetainedWorld::new(view.camera, limits);
        world.frame(all_of(view.clone()), view.camera, 0).unwrap();
        let mut clock = 3_000;
        // The upper level or the deck, while it is away.
        let mut away: Option<(i16, u16)> = None;
        for step in 0..60 {
            clock += u64::from(random.roll(60));
            let mut update = WorldUpdate::default();
            let on = |object: &&WorldObject, place| (object.level, object.surface) == place;
            let changes = random.roll(10) == 0;
            let mut goes = None;
            let back = away.filter(|_| changes);
            if let Some(place) = back {
                away = None;
                match place {
                    (level, 0) => drop(
                        update
                            .levels
                            .insert(level, view.levels.get(&level).cloned()),
                    ),
                    _ => drop(
                        update
                            .surfaces
                            .insert(place, view.surfaces.get(&place).cloned()),
                    ),
                }
                for object in view.objects.iter().filter(|object| on(object, place)) {
                    update.put(object.clone());
                }
            } else if changes {
                let place = [(1, 0), (0, 1)][random.roll(2) as usize];
                match place {
                    (level, 0) => drop(update.levels.insert(level, None)),
                    _ => drop(update.surfaces.insert(place, None)),
                }
                for object in view.objects.iter().filter(|object| on(object, place)) {
                    update.remove(object.semantic_id);
                }
                (goes, away) = (Some(place), Some(place));
            }
            for _ in 0..random.roll(8) {
                let id = random.roll(16);
                let mut to = random.step();
                if to.level == Some(1) && away == Some((1, 0)) {
                    to.level = None;
                }
                if goes.is_none() {
                    moves += usize::from(world.view().effects.contains_key(&id));
                    update.effect_moves.insert(id, to);
                }
            }
            if random.roll(3) == 0 {
                update.effect_ends.insert(random.roll(16), clock);
            }
            let id = random.roll(16);
            let fire = PlacedEffect {
                start_millis: clock - u64::from(random.roll(1_000)),
                end_millis: None,
                ..random.effect()
            };
            if away != Some((fire.level, fire.surface)) {
                update.effects.insert(id, Some(Arc::new(fire)));
            }
            for (id, effect) in world.view().effects {
                if goes == Some((effect.level, effect.surface)) && !update.effects.contains_key(&id)
                {
                    update.effect_ends.insert(id, clock);
                    forgotten += 1;
                }
            }
            let walks = !changes && random.roll(4) > 0;
            if walks {
                let people = world
                    .view()
                    .objects
                    .into_iter()
                    .filter(|object| object.anchor == Anchor::Standing && !object.overhead);
                let people: Vec<_> = people.collect();
                let known = &people[random.roll(u32::try_from(people.len()).unwrap()) as usize];
                update.put(WorldObject {
                    tile: [0; 2].map(|_| i64::from(random.roll(8))),
                    offset_px: [0; 2].map(|_| random.roll(32) as f32 - 16.0),
                    ..known.clone()
                });
                repairs += 1;
            }
            let order = world.order_place();
            let kept = world.frame(update, view.camera, clock).unwrap();
            assert!(kept == scene(&world.view()), "{seed}, {step}");
            world.assert_order("moving fires");
            assert!(
                walks || changes || world.order_place() == order,
                "{seed}, {step}"
            );
            let effects = world.view().effects;
            let mut left = effects.values().map(|one| (one.level, one.surface));
            assert!(left.all(|place| goes != Some(place)), "{seed}, {step}");
        }
    }
    assert_eq!(REPAIRED.get() - before, repairs);
    assert!(moves > 1_000 && forgotten > 50, "{moves} {forgotten}");
}
