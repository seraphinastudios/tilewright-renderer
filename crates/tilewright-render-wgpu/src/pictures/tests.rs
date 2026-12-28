// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{MAXIMUM_LAYERS, Place, SIDE, Sheets, Shelves, no_rows, texture_of};
use crate::{WgpuRenderer, tests::open_renderer};
use std::collections::HashMap;
use tilewright_render_api::{RenderRequest, Renderer};
use tilewright_render_testkit::{offscreen_target, relief_provider, relief_scene};
use tilewright_scene::{Digest256, ResourceId};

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

/// Fills them until nothing more fits, tallest first of every `step`.
fn filled(chance: &mut Chance, step: usize) -> (Shelves, Placed) {
    let mut shelves = Shelves::new();
    let mut placed = Vec::new();
    loop {
        let mut sizes: Vec<_> = (0..step).map(|_| chance.size()).collect();
        sizes.sort_by_key(|[_, height]| std::cmp::Reverse(*height));
        for size in sizes {
            let Some(place) = shelves.put(size) else {
                return (shelves, placed);
            };
            placed.push((place, size));
        }
    }
}

const fn area([width, height]: [u32; 2]) -> u64 {
    width as u64 * height as u64
}

#[test]
fn nothing_overlaps_and_little_is_empty() {
    let mut chance = Chance(7);
    for step in [1, 40] {
        let (shelves, placed) = filled(&mut chance, step);
        let size = shelves.size();
        assert_eq!(
            (size.width, size.depth_or_array_layers),
            (SIDE, MAXIMUM_LAYERS)
        );
        for (at, (place, [width, height])) in placed.iter().enumerate() {
            let [left, top] = place.origin;
            assert!(left + width <= SIDE && top + height <= SIDE);
            for (other, [across, down]) in &placed[..at] {
                let [x, y] = other.origin;
                assert!(
                    place.layer != other.layer
                        || left + width <= x
                        || x + across <= left
                        || top + height <= y
                        || y + down <= top,
                    "{place:?} {other:?}"
                );
            }
        }
        let taken = placed.iter().map(|(_, size)| area(*size)).sum::<u64>();
        let all = area([SIDE, SIDE]) * u64::from(MAXIMUM_LAYERS);
        assert!(taken * 4 > all * 3, "{step}: {taken} of {all} texels");
    }
}

#[test]
fn it_grows_to_what_every_device_makes_an_array_of() {
    let mut shelves = Shelves::new();
    assert_eq!(shelves.used(), 0);
    let mut sizes = Vec::new();
    loop {
        let size = shelves.size();
        sizes.push((size.width, size.depth_or_array_layers));
        // One that is too large for its layers makes them larger at once.
        if !shelves.grow() {
            break;
        }
    }
    let layers = [2, 3, 4, 5, 7, 8, 10, 13, 16].map(|layers| (SIDE, layers));
    assert_eq!(sizes[..3], [(256, 2), (512, 2), (1_024, 2)]);
    assert_eq!(sizes[3..], layers);

    let mut shelves = Shelves::new();
    assert!(shelves.put([SIDE + 1, 1]).is_none() && shelves.put([1, SIDE + 1]).is_none());
    assert_eq!(shelves.size().width, 256);
    assert_eq!(shelves.put([1_025, 1]).unwrap().origin, [0; 2]);
    assert_eq!(shelves.size().width, SIDE);
    // The next stands beside it, one twice as high too, and a higher one below.
    let places = [[9, 1], [9, 2], [9, 3]].map(|size| shelves.put(size).unwrap());
    let origins = places.map(|place| (place.layer, place.origin));
    let expected = [(0, [1_025, 0]), (0, [0, 1]), (0, [0, 3])];
    assert_eq!(origins, expected);
    assert_eq!(shelves.used(), 1);
}

#[test]
fn the_shader_can_read_every_place() {
    let place = Place {
        texture: 0,
        layer: 255,
        origin: [65_535, 65_535],
    };
    let [x, y] = place.numbers();
    assert_eq!((f64::from(x), f64::from(y)), (16_777_215.0, 65_535.0));
}

fn card() -> Option<WgpuRenderer> {
    let made = open_renderer(offscreen_target(16, 16));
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
        place.in_texture(texture_of(&sheets.shared, &sheets.own, place)),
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

/// Pictures come, others go, and all that are there stay as they are: while the
/// texture grows, when it is laid anew, and when it is full.
#[test]
fn pictures_stay_as_they_are_while_others_come_and_go() {
    let Some(card) = card() else { return };
    let (device, queue) = (&card.device, &card.queue);
    let mut sheets = no_rows(device, 1);
    let mut chance = Chance(11);
    let mut kept: HashMap<u32, (Place, [u32; 2])> = HashMap::new();
    let texels = |name: u32, size: [u32; 2]| {
        let mut chance = Chance(name);
        let byte = |_| u8::try_from(chance.below(256)).unwrap();
        (0..area(size)).map(byte).collect::<Vec<_>>()
    };
    let mut names = 0..;
    let mut most = 0;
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
        let places = sheets.add(device, queue, &given);
        kept.extend(
            added
                .iter()
                .zip(places)
                .map(|((name, size), place)| (*name, (place, *size))),
        );
        most = most.max(sheets.shared.depth_or_array_layers());
        own = own.max(sheets.own.len());
        if step % 7 == 6 {
            kept.retain(|_, _| chance.below(3) == 0);
            let left = kept.values_mut().map(|(place, size)| (place, *size));
            let left = left.collect();
            sheets.keep(device, queue, left);
            // Now and then twice, with nothing in between.
            if step % 2 == 0 {
                kept.retain(|_, _| chance.below(3) > 0);
                let left = kept.values_mut().map(|(place, size)| (place, *size));
                let left = left.collect();
                sheets.keep(device, queue, left);
            }
            sheets.add(device, queue, &[]);
            assert!(sheets.shared.depth_or_array_layers() <= most);
        }
        if step % 5 == 0 || step % 7 == 6 {
            for (name, (place, size)) in &kept {
                let shown = read(&card, &sheets, *place, *size);
                assert!(shown == texels(*name, *size), "{step}: {name} {place:?}");
            }
        }
    }
    assert_eq!(most, MAXIMUM_LAYERS);
    assert!(own > 3, "{own} on their own");
}

/// A full texture is laid anew if that makes room, and the scene stays the same.
#[test]
fn what_no_scene_needs_makes_room() {
    let scene = relief_scene(192, 128).unwrap();
    let viewport = scene.viewport();
    let Ok(mut card) = open_renderer(offscreen_target(viewport.width, viewport.height)) else {
        eprintln!("skipping GPU pictures test: no supported adapter");
        return;
    };
    let resources = relief_provider().unwrap();
    let draw = |card: &mut WgpuRenderer| {
        let request = RenderRequest {
            scene: &scene,
            resources: resources.clone(),
        };
        card.render(request).unwrap()
    };
    let first = draw(&mut card);
    let size = card.pictures.art.shared.size();
    // One of its pictures is forgotten, and others that it does not need take up all.
    let art = scene.quads()[0].texture();
    let entry = card.textures.remove(&art).unwrap();
    card.texture_bytes -= entry.image.pixels().len() as u64;
    let like_it = crate::size_of(&entry.image);
    while card.pictures.art.shelves.put(like_it).is_some() {}
    let next = draw(&mut card);
    assert_eq!(next.rgba8, first.rgba8);
    // Nothing would have been gained, so it has a texture of its own.
    assert_eq!(card.textures[&art].place.texture, 1);
    assert_eq!(
        card.pictures.art.shared.depth_or_array_layers(),
        MAXIMUM_LAYERS
    );

    let unused = (ResourceId(9), 1, Digest256([9; 32]));
    let entry = card.textures.remove(&art).unwrap();
    card.textures.insert(unused, entry);
    let next = draw(&mut card);
    assert_eq!(next.rgba8, first.rgba8);
    assert!(!card.textures.contains_key(&unused));
    assert_eq!(card.textures[&art].place.texture, 0);
    assert_eq!(card.pictures.art.shared.size(), size);
    assert!(card.pictures.art.own.is_empty());
}
