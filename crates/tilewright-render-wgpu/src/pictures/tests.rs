// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{ART, LAYERS, Place, SIDE, Sheets, Shelf, Shelves};
use crate::{TextureCacheEntry, WgpuRenderer, tests::open_renderer};
use std::{collections::HashMap, sync::Arc};
use tilewright_render_api::{RenderRequest, Renderer};
use tilewright_render_testkit::{
    FakeResourceProvider, atlas_provider, cover_frames_scene, cover_provider, offscreen_target,
    particles_scene, relief_provider, relief_scene,
};
use tilewright_scene::{Digest256, ResourceId, SceneBundle, TextureRect};

/// Numbers that look like chance and are the same every time.
struct Chance(u32);

impl Chance {
    fn below(&mut self, end: u32) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) % end
    }

    /// Mostly small, now and then a large sheet.
    fn size(&mut self) -> [u32; 2] {
        if self.below(12) == 0 {
            return [1_024, 700 + self.below(325)];
        }
        [20 + self.below(400), 16 + self.below(120)]
    }
}

type Placed = Vec<(Place, [u32; 2])>;

/// Adds more until something does not fit, tallest first of every `step`.
fn fill(shelves: &mut Shelves, placed: &mut Placed, chance: &mut Chance, step: usize) {
    loop {
        let mut sizes: Vec<_> = (0..step).map(|_| chance.size()).collect();
        sizes.sort_by_key(|[_, height]| std::cmp::Reverse(*height));
        for size in sizes {
            let Some(place) = shelves.put(size) else {
                return;
            };
            placed.push((place, size));
        }
    }
}

const fn area([width, height]: [u32; 2]) -> u64 {
    width as u64 * height as u64
}

fn assert_apart(placed: &Placed) {
    for (at, (place, [width, height])) in placed.iter().enumerate() {
        let [left, top] = place.origin;
        let [side, layers] = ART[(place.sheet / LAYERS) as usize];
        assert!(left + width <= side && top + height <= side && place.sheet % LAYERS < layers);
        for (other, [across, down]) in &placed[..at] {
            let [x, y] = other.origin;
            assert!(
                place.sheet != other.sheet
                    || left + width <= x
                    || x + across <= left
                    || top + height <= y
                    || y + down <= top,
                "{place:?} {other:?}"
            );
        }
    }
}

/// Also after most of them were forgotten, again and again.
#[test]
fn nothing_overlaps_and_little_is_empty() {
    let all: u64 = ART
        .iter()
        .map(|[side, layers]| area([*side; 2]) * u64::from(*layers))
        .sum();
    assert_eq!(all * 4, 232 << 20);
    for step in [1, 40] {
        let mut chance = Chance(7);
        let mut shelves = Shelves::new(ART);
        let mut placed = Placed::new();
        for round in 0..12 {
            fill(&mut shelves, &mut placed, &mut chance, step);
            assert_apart(&placed);
            let taken = placed.iter().map(|(_, size)| area(*size)).sum::<u64>();
            let least = if round == 0 { 75 } else { 40 };
            assert!(
                taken * 100 > all * least,
                "{step} {round}: {taken} of {all} texels"
            );
            placed.retain(|_| chance.below(3) == 0);
            shelves.keep(&placed);
        }
        shelves.keep(&[]);
        assert!(shelves.layers.iter().all(|layer| layer.shelves.len() == 1));
    }
}

#[test]
fn blocks_are_made_as_the_room_runs_out() {
    let mut shelves = Shelves::new(ART);
    assert!(shelves.put([SIDE + 1, 1]).is_none() && shelves.put([1, SIDE + 1]).is_none());
    assert!(!shelves.is_short() && shelves.open == 0);
    let mut origins = |sizes: &[[u32; 2]]| -> Vec<_> {
        let places = sizes.iter().map(|size| shelves.put(*size).unwrap());
        places.map(|place| (place.sheet, place.origin)).collect()
    };
    // The next stands beside it, one that is half as high too, and others below.
    let placed = origins(&[[1_000, 9], [9, 9], [9, 5], [9, 4], [9, 10]]);
    let expected = [[0, 0], [1_000, 0], [1_009, 0], [0, 9], [0, 13]].map(|origin| (0, origin));
    assert_eq!(placed, expected);
    // One that is too wide needs the next block.
    assert_eq!(
        origins(&[[1_025, 9], [9, 9]]),
        [(4, [0, 0]), (4, [1_025, 0])]
    );
    assert_eq!(shelves.open, 2);

    // The next is due once less than half of a layer is left in one piece.
    let mut shelves = Shelves::new(ART);
    shelves.put([1_024, 1_024]).unwrap();
    shelves.put([1_024, 512]).unwrap();
    assert!(!shelves.is_short());
    shelves.put([1_024, 1]).unwrap();
    assert!(shelves.is_short());
    while shelves.open_next() {}
    while shelves.put([SIDE; 2]).is_some() {}
    assert_eq!((shelves.open, shelves.is_short()), (5, false));
}

#[test]
fn the_shader_can_read_every_place() {
    let own = u32::try_from(ART.len()).unwrap() * LAYERS;
    let shader = include_str!("../pictures.wgsl");
    for (name, value) in [("LAYERS", LAYERS), ("OWN", own)] {
        assert!(shader.contains(&format!("const {name}: i32 = {value};")));
    }
    let place = Place {
        sheet: 255,
        own: 0,
        origin: [65_535, 65_535],
    };
    let [x, y] = place.numbers();
    assert_eq!((f64::from(x), f64::from(y)), (16_777_215.0, 65_535.0));
}

fn card(width: u32, height: u32) -> Option<WgpuRenderer> {
    let made = open_renderer(offscreen_target(width, height));
    if made.is_err() {
        eprintln!("skipping GPU pictures test: no supported adapter");
    }
    made.ok()
}

/// The texels of a picture with a byte for each.
fn read(card: &WgpuRenderer, sheets: &Sheets, place: Place, [width, height]: [u32; 2]) -> Vec<u8> {
    let row = width.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = card.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = card.device.create_command_encoder(&<_>::default());
    encoder.copy_texture_to_buffer(
        sheets.at(place),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        super::extent([width, height], 1),
    );
    card.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |mapped| mapped.unwrap());
    card.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let bytes = buffer.get_mapped_range(..).unwrap();
    let rows = bytes.chunks(row as usize);
    rows.flat_map(|row| row[..width as usize].to_vec())
        .collect()
}

/// Pictures come, others go, and all that are there stay as they are.
#[test]
fn pictures_stay_as_they_are_while_others_come_and_go() {
    let Some(card) = card(16, 16) else { return };
    let (device, queue) = (&card.device, &card.queue);
    let format = wgpu::TextureFormat::R8Uint;
    let mut sheets = Sheets::new(device, "Tilewright test", format, ART, 1);
    let mut chance = Chance(11);
    let mut kept: HashMap<u32, (Place, [u32; 2])> = HashMap::new();
    let texels = |name: u32, size: [u32; 2]| {
        let mut chance = Chance(name);
        let byte = |_| u8::try_from(chance.below(256)).unwrap();
        (0..area(size)).map(byte).collect::<Vec<_>>()
    };
    let mut names = 0..;
    let mut own = 0;
    for step in 0..40 {
        let mut added: Vec<_> = (0..=chance.below(40))
            .map(|_| (names.next().unwrap(), chance.size()))
            .collect();
        if step % 9 == 5 {
            added.push((names.next().unwrap(), [SIDE + 40, 3]));
        }
        // Then as many as it takes to fill it, for a while.
        if (20..24).contains(&step) {
            added.extend((0..12).map(|_| (names.next().unwrap(), [1_100, 1_100])));
        }
        let made = added.iter().map(|(name, size)| texels(*name, *size));
        let made: Vec<_> = made.collect();
        let given = added.iter().zip(&made);
        let given: Vec<_> = given
            .map(|((_, size), texels)| (*size, texels.as_slice()))
            .collect();
        let (places, _) = sheets.add(device, queue, &given);
        let places = added.iter().zip(places);
        kept.extend(places.map(|((name, size), place)| (*name, (place, *size))));
        own = own.max(sheets.own.len());
        if step % 7 == 6 {
            kept.retain(|_, _| chance.below(3) == 0);
            sheets.keep(&kept.values().copied().collect::<Vec<_>>());
            let with_own = kept.values().filter(|(place, _)| place.own > 0);
            assert_eq!(with_own.count(), sheets.own.len());
        }
        if step % 5 == 0 || step % 7 == 6 {
            for (name, (place, size)) in &kept {
                let shown = read(&card, &sheets, *place, *size);
                assert!(shown == texels(*name, *size), "{step}: {name} {place:?}");
            }
        }
    }
    assert_eq!(sheets.blocks.len(), ART.len());
    assert!(own > 3, "{own} on their own");
}

fn draw(card: &mut WgpuRenderer, scene: &SceneBundle, from: &Arc<FakeResourceProvider>) -> Vec<u8> {
    let resources = from.clone();
    card.render(RenderRequest { scene, resources })
        .unwrap()
        .rgba8
}

/// Forgets all, and leaves room on one layer only, or on none. That begins further down
/// on each, as the other layers still have the texels that lay there.
fn only(shelves: &mut Shelves, sheet: Option<u32>) {
    while shelves.open_next() {}
    shelves.keep(&[]);
    for layer in &mut shelves.layers {
        let taken = vec![[0, layer.side]];
        if Some(layer.sheet) == sheet {
            let height = 1 + 40 * layer.sheet;
            layer.shelves[0].top = height;
            layer.shelves[0].height -= height;
            layer.shelves.insert(
                0,
                Shelf {
                    top: 0,
                    height,
                    taken,
                },
            );
        } else {
            layer.shelves[0].taken = taken;
        }
    }
}

fn forget_rows(card: &mut WgpuRenderer) {
    for cached in card.textures.values_mut() {
        card.texture_bytes -= cached.bytes()[1];
        cached.rows.clear();
    }
    card.pictures.forget_rows();
}

/// Art, relief maps and the art of particles, on each layer of each block and in
/// textures of their own.
#[test]
fn every_layer_shows_what_lies_on_it() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let mut every = Shelves::new(ART);
    while every.open_next() {}
    let sheets: Vec<_> = every.layers.iter().map(|layer| layer.sheet).collect();
    assert_eq!(sheets.len(), 16);
    let relief = (relief_scene(192, 128), relief_provider());
    let particles = (particles_scene(192, 128), atlas_provider());
    for (scene, resources) in [relief, particles] {
        let (scene, resources) = (scene.unwrap(), resources.unwrap());
        let first = draw(&mut card, &scene, &resources);
        for sheet in sheets.iter().copied().map(Some).chain([None]) {
            card.textures.clear();
            card.texture_bytes = 0;
            card.pictures.keep(&[]);
            only(&mut card.pictures.art.shelves, sheet);
            assert!(draw(&mut card, &scene, &resources) == first, "{sheet:?}");
            let mut places = card.textures.values().map(|cached| cached.place);
            assert!(places.all(|place| match sheet {
                Some(sheet) => place.sheet == sheet && place.own == 0,
                None => place.own > 0,
            }));
        }
    }
}

/// Rows on each layer, some of them in textures of their own, and those of frames that
/// show no longer, which make room.
#[test]
fn rows_look_the_same_wherever_they_lie() {
    let scene = cover_frames_scene([480, 320], 200).unwrap();
    let Some(mut card) = card(480, 320) else {
        return;
    };
    let resources = cover_provider().unwrap();
    let first = draw(&mut card, &scene, &resources);
    let places = |card: &WgpuRenderer| -> Vec<Place> {
        let rows = card
            .textures
            .values()
            .flat_map(|cached| cached.rows.values());
        rows.copied().collect()
    };
    let rows = places(&card).len();
    for sheet in 0..LAYERS {
        forget_rows(&mut card);
        only(&mut card.pictures.rows.shelves, Some(sheet));
        assert!(draw(&mut card, &scene, &resources) == first, "{sheet}");
        assert!(
            places(&card)
                .iter()
                .all(|place| place.sheet == sheet && place.own == 0)
        );
    }

    // A shelf has room for a few.
    let little = |card: &mut WgpuRenderer| {
        forget_rows(card);
        only(&mut card.pictures.rows.shelves, None);
        let shelves = &mut card.pictures.rows.shelves.layers[1].shelves;
        shelves[0].top = 32;
        shelves[0].height -= 32;
        let taken = vec![[0, SIDE - 300]];
        shelves.insert(
            0,
            Shelf {
                top: 0,
                height: 32,
                taken,
            },
        );
    };
    little(&mut card);
    assert!(
        draw(&mut card, &scene, &resources) == first,
        "another picture"
    );
    let own = places(&card).iter().filter(|place| place.own > 0).count();
    assert!(own > rows / 2 && own < rows, "{own} of {rows}");
    assert_eq!(card.pictures.rows.own.len(), own);

    // The same, but one that takes more than twice as much is of a frame long gone.
    little(&mut card);
    let frame = TextureRect {
        x: 0,
        y: 0,
        width: SIDE,
        height: SIDE,
    };
    let cached = card.textures.values_mut().next().unwrap();
    cached.rows.insert(frame, Place::default());
    card.texture_bytes += area([SIDE; 2]);
    assert!(
        draw(&mut card, &scene, &resources) == first,
        "another picture"
    );
    assert_eq!(places(&card).len(), rows);
    assert!(places(&card).iter().all(|place| place.own == 0));
    assert!(card.pictures.rows.own.is_empty());
    let bytes = card.textures.values().flat_map(TextureCacheEntry::bytes);
    assert_eq!(bytes.sum::<u64>(), card.texture_bytes);
}

/// What no scene needs goes when the blocks are full, and the scene stays the same.
/// A small one needs no more than the first block.
#[test]
fn what_no_scene_needs_makes_room() {
    let scene = relief_scene(192, 128).unwrap();
    let viewport = scene.viewport();
    let Some(mut card) = card(viewport.width, viewport.height) else {
        return;
    };
    let resources = relief_provider().unwrap();
    let draw = |card: &mut WgpuRenderer| draw(card, &scene, &resources);
    let first = draw(&mut card);
    draw(&mut card);
    assert_eq!(
        (
            card.pictures.art.blocks.len(),
            card.pictures.rows.blocks.len()
        ),
        (1, 0)
    );
    // Art and a relief map are forgotten, and others that nothing needs take up all.
    let quad = scene.quads().iter().find(|quad| quad.relief.is_some());
    let quad = quad.unwrap();
    let names = [quad.texture(), scene.relief_of(quad).unwrap().texture()];
    let mut large = Vec::new();
    for name in names {
        let entry = card.textures.remove(&name).unwrap();
        card.texture_bytes -= entry.image.pixels().len() as u64;
        large.push(entry);
    }
    let shelves = &mut card.pictures.art.shelves;
    while shelves.open_next() {}
    for layer in &mut shelves.layers {
        for shelf in &mut layer.shelves {
            shelf.taken = vec![[0, layer.side]];
        }
    }
    let next = draw(&mut card);
    assert!(next == first, "another picture");
    // Nothing would have been gained, so they have textures of their own.
    let own = |card: &WgpuRenderer| names.map(|name| card.textures[&name].place.own);
    assert!(own(&card).iter().all(|own| *own > 0));
    assert_eq!(card.pictures.art.blocks.len(), ART.len());

    let unused = (ResourceId(9), 1, Digest256([9; 32]));
    let entry = card.textures.remove(&names[0]).unwrap();
    card.textures.insert(unused, entry);
    let next = draw(&mut card);
    assert!(next == first, "another picture");
    assert!(!card.textures.contains_key(&unused));
    assert!(own(&card)[0] == 0 && own(&card)[1] > 0);
    assert_eq!(card.pictures.art.own.len(), 1);
}
