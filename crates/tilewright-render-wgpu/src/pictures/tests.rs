// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

use super::{ART, BLOCKS, Memory, Pictures, Place, ROWS, SIDE, Sheets, Shelf, Shelves};
use crate::{OUTPUT_FORMAT, TextureCacheEntry, WgpuRenderer, tests::open_renderer};
use std::{collections::HashMap, sync::Arc};
use tilewright_render_api::{FrameOutput, RenderRequest, Renderer};
use tilewright_render_testkit::{
    FakeResourceProvider, ReferenceRenderer, atlas_provider, cover_frames_scene, cover_provider,
    offscreen_target, particles_scene, relief_provider, relief_scene, texture_envelope,
};
use tilewright_scene::{
    Glow, Layer, Particle, ParticleRun, ParticleShape, ParticleTexture, Quad, QuadCover,
    QuadRelief, ResourceId, Sampling, SceneBundle, SceneLimits, SceneTables, SemanticId, Sprite,
    TextureRect, Viewport,
};

/// The blocks once the small one is outgrown.
const LARGE: &[[u32; 2]] = ART.split_first().unwrap().1;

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
        let [side, layers] = LARGE[place.texture as usize];
        assert!(left + width <= side && top + height <= side && place.layer < layers);
        for (other, [across, down]) in &placed[..at] {
            let [x, y] = other.origin;
            assert!(
                [place.texture, place.layer] != [other.texture, other.layer]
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
    let all: u64 = LARGE
        .iter()
        .map(|[side, layers]| area([*side; 2]) * u64::from(*layers))
        .sum();
    assert_eq!(all * 4, 256 << 20);
    for step in [1, 40] {
        let mut chance = Chance(7);
        let mut shelves = Shelves::new(LARGE);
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
    let origins = |shelves: &mut Shelves, sizes: &[[u32; 2]]| -> Vec<_> {
        let places = sizes.iter().map(|size| shelves.put(*size).unwrap());
        places
            .map(|place| (place.texture, place.layer, place.origin))
            .collect()
    };
    let mut shelves = Shelves::new(ART);
    // The next stands beside it, one that is half as high too, and others below.
    let placed = origins(&mut shelves, &[[1_000, 9], [9, 9], [9, 5], [9, 4], [9, 10]]);
    let expected = [[0, 0], [1_000, 0], [1_009, 0], [0, 9], [0, 13]].map(|origin| (0, 0, origin));
    assert_eq!(placed, expected);
    // Nothing follows the small block: a larger one takes its place.
    assert!(shelves.put([1_025, 9]).is_none());
    // No block is made for what it could not hold.
    let mut none = Shelves::new(ART);
    assert!(none.put([1_025, 9]).is_none() && none.open == 0);
    assert!(shelves.put([1_024, 1_024]).is_some() && shelves.put([1_024, 1_024]).is_none());
    assert_eq!(shelves.open, 1);

    let mut shelves = Shelves::new(LARGE);
    let whole = vec![[SIDE; 2]; 8];
    let placed = origins(&mut shelves, &whole);
    assert!(
        placed
            .iter()
            .zip(0..)
            .all(|(place, at)| *place == (0, at, [0; 2]))
    );
    assert_eq!(shelves.open, 1);
    assert_eq!(origins(&mut shelves, &[[SIDE, 1]]), [(1, 0, [0; 2])]);
    assert!(shelves.put([SIDE + 1, 1]).is_none() && shelves.put([1, SIDE + 1]).is_none());
    assert!(shelves.put([SIDE, SIDE - 1]).is_some());
    while shelves.put([SIDE; 2]).is_some() {}
    assert_eq!(shelves.open, 2);
}

#[test]
fn a_large_block_comes_when_the_small_one_is_too_small() {
    let outgrown = |sizes: &[[u32; 2]]| Shelves::new(ART).outgrown(sizes.iter().copied());
    assert!(!outgrown(&[[512; 2]; 8]) && outgrown(&[[512; 2]; 9]));
    // Three have fewer texels than it, but only one of them fits on each layer.
    assert!(!outgrown(&[[1_024, 600]; 2]) && outgrown(&[[1_024, 600]; 3]));
    // Those that no block takes, and a backdrop, need none.
    assert!(!outgrown(&[[SIDE + 1, SIDE]; 9]));
    assert!(!outgrown(&[[SIDE, 1_000]]) && outgrown(&[[SIDE, 1_000]; 2]));
    let large = Shelves::new(LARGE);
    assert!(!large.outgrown([[SIDE; 2]; 40].into_iter()));
}

#[test]
fn the_shader_can_read_every_place() {
    let last = |blocks: &[[u32; 2]]| blocks.iter().map(|[_, layers]| *layers).max();
    assert!(last(ART) <= Some(8) && last(ROWS) <= Some(8));
    let place = Place {
        texture: 0,
        layer: 7,
        fold: super::WHOLE,
        origin: [65_535, 65_535],
    };
    let [x, y] = place.numbers();
    let sheet = 16.0 * 8.0 + 7.0;
    assert_eq!(
        (f64::from(x), f64::from(y)),
        (sheet * 65_536.0 + 65_535.0, 65_535.0)
    );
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
    let mut from = 0;
    for part in place.parts(height) {
        let [_, rows, layers] = part;
        if rows * layers == 0 {
            continue;
        }
        encoder.copy_texture_to_buffer(
            sheets.at(place, part),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: from,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(rows),
                },
            },
            super::extent([width, rows], layers),
        );
        from += u64::from(row * rows * layers);
    }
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

/// How many textures there are for one picture each.
fn alone(sheets: &Sheets) -> usize {
    sheets
        .textures
        .keys()
        .filter(|name| **name >= BLOCKS)
        .count()
}

/// Pictures come, others go, and all that are there stay as they are.
#[test]
fn pictures_stay_as_they_are_while_others_come_and_go() {
    let Some(card) = card(16, 16) else { return };
    let (device, queue) = (&card.device, &card.queue);
    let format = wgpu::TextureFormat::R8Uint;
    let mut sheets = Sheets::new(device, "Tilewright test", format, LARGE);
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
            added.push((names.next().unwrap(), [70, SIDE + 40]));
        }
        // Then as many as it takes to fill it, for a while.
        if (20..24).contains(&step) {
            added.extend((0..14).map(|_| (names.next().unwrap(), [1_100, 1_100])));
        }
        let made = added.iter().map(|(name, size)| texels(*name, *size));
        let made: Vec<_> = made.collect();
        let given = added.iter().zip(&made);
        let given: Vec<_> = given
            .map(|((_, size), texels)| (*size, texels.as_slice()))
            .collect();
        let (places, _) = sheets.add(device, queue, &given, &Memory::default());
        let places = added.iter().zip(places);
        kept.extend(places.map(|((name, size), place)| (*name, (place, *size))));
        own = own.max(alone(&sheets));
        if step % 7 == 6 {
            kept.retain(|_, _| chance.below(3) == 0);
            sheets.keep(&kept.values().copied().collect::<Vec<_>>());
            let with_own = kept.values().filter(|(place, _)| place.texture >= BLOCKS);
            assert_eq!(with_own.count(), alone(&sheets));
        }
        if step % 5 == 0 || step % 7 == 6 {
            for (name, (place, size)) in &kept {
                let shown = read(&card, &sheets, *place, *size);
                assert!(shown == texels(*name, *size), "{step}: {name} {place:?}");
            }
        }
    }
    assert_eq!(sheets.shelves.open, LARGE.len());
    assert!(own > 4, "{own} on their own");
}

/// A picture on its own takes little more than its texels, and is an array on WebGL2.
#[test]
fn a_picture_on_its_own_takes_little_more() {
    let Some(card) = card(16, 16) else { return };
    let format = wgpu::TextureFormat::R8Uint;
    let mut sheets = Sheets::new(&card.device, "Tilewright test", format, LARGE);
    let most = card.device.limits().max_texture_dimension_2d;
    for size in [
        [most, 1],
        [1, most],
        [most, 2_049],
        [2_049, 2_049],
        [most, 300],
        [8, 100],
        [16, 95],
        [64, 383],
        [40, 9],
    ] {
        let place = sheets.alone(&card.device, size);
        let texture = sheets.texture(place.texture);
        let (layers, texels) = (texture.depth_or_array_layers(), area(size));
        let taken = area([texture.width(), texture.height()]) * u64::from(layers);
        let cubes = texture.width() == texture.height() && layers.is_multiple_of(6);
        assert!(layers > 1 && !cubes, "{size:?}");
        let more = u64::from(size[0])
            * if size[1] < 16 {
                8
            } else {
                u64::from(size[1] / 4)
            };
        assert!(
            texels <= taken && taken <= texels + more,
            "{size:?}: {taken}"
        );
        sheets.textures.clear();
    }
}

fn render(
    renderer: &mut impl Renderer,
    scene: &SceneBundle,
    from: &Arc<FakeResourceProvider>,
) -> FrameOutput {
    let resources = from.clone();
    renderer.render(RenderRequest { scene, resources }).unwrap()
}

fn draw(card: &mut WgpuRenderer, scene: &SceneBundle, from: &Arc<FakeResourceProvider>) -> Vec<u8> {
    render(card, scene, from).rgba8
}

/// Pictures of these sizes, each unlike the others, that show in turn, most of them
/// partly above the one before.
#[allow(clippy::cast_precision_loss)]
fn sprites(sizes: &[[u32; 2]], quads: u32) -> (Vec<Sprite>, Arc<FakeResourceProvider>) {
    let resources = Arc::new(FakeResourceProvider::default());
    let digests: Vec<_> = (0..)
        .zip(sizes)
        .map(|(name, [width, height])| {
            let texel = |at: u32| {
                let [x, y] = [at % width, at / width];
                let [r, g] = [x * 5 + name * 40, y * 3 + name * 90];
                // Without half a texel, so that cards round nothing.
                let hole = u32::from((x ^ y) & 0xc == 0);
                [r, g, y / 256 * 60 + 90, 255 - hole * 255].map(|byte| byte.to_le_bytes()[0])
            };
            let texels: Vec<_> = (0..width * height).map(texel).collect();
            let (bytes, digest) = texture_envelope(*width, *height, &texels);
            let id = ResourceId(100 + u64::from(name));
            resources.insert(id, 1, bytes).unwrap();
            digest
        })
        .collect();
    let mut chance = Chance(3);
    let count = u32::try_from(sizes.len()).unwrap();
    let sprites = (0..quads).map(|at| {
        let name = at * 7 % count;
        let [width, height] = sizes[name as usize];
        let frame = TextureRect {
            x: chance.below(width),
            y: chance.below(height),
            width: 1,
            height: 1,
        };
        // Up to the last column and row.
        let frame = TextureRect {
            width: (width - frame.x).min(48),
            height: (height - frame.y).min(48),
            ..frame
        };
        Sprite {
            semantic_id: SemanticId(at + 1),
            resource_id: ResourceId(100 + u64::from(name)),
            resource_revision: 1,
            resource_digest: digests[name as usize],
            frame: Some(frame),
            x: (chance.below(170) as f32) - 10.0,
            y: (chance.below(120) as f32) - 10.0,
            width: frame.width as f32,
            height: frame.height as f32,
            depth: 0,
            painter_order: at,
            color: [1.0; 4],
            sampling: Sampling::Nearest,
            layer: Layer::World,
        }
    });
    (sprites.collect(), resources)
}

fn many(sizes: &[[u32; 2]], quads: u32) -> (SceneBundle, Arc<FakeResourceProvider>) {
    let (sprites, resources) = sprites(sizes, quads);
    (scene_of(sprites), resources)
}

fn scene_of(sprites: Vec<Sprite>) -> SceneBundle {
    let viewport = Viewport {
        width: 192,
        height: 128,
        scale_milli: 1_000,
    };
    let clear = [0.0, 0.0, 0.0, 1.0];
    SceneBundle::new(1, 0, viewport, clear, sprites, SceneLimits::default()).unwrap()
}

/// Fails unless this is what the reference draws.
fn assert_right(shown: &[u8], scene: &SceneBundle, from: &Arc<FakeResourceProvider>) {
    let mut reference = ReferenceRenderer::new(offscreen_target(192, 128)).unwrap();
    let right = render(&mut reference, scene, from).rgba8 == shown;
    assert!(right, "another picture");
}

/// Pictures that are too large for a block, across the lines where they fold.
#[test]
fn pictures_on_their_own_look_like_the_others() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let sizes = [[2_060, 300], [300, 2_060], [2_049, 7], [60, 60], [9, 2_300]];
    let (scene, resources) = many(&sizes, 400);
    assert_right(&draw(&mut card, &scene, &resources), &scene, &resources);
    assert_eq!(alone(&card.pictures.art), 4);
}

/// The large block takes the place of the small one, and what shows moves along.
#[test]
fn many_pictures_outgrow_the_small_block() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let few = [[512, 512]; 8];
    let more = [few.as_slice(), &[[90, 20]; 3]].concat();
    let (scene, resources) = many(&few, 100);
    assert_right(&draw(&mut card, &scene, &resources), &scene, &resources);
    let side = |card: &WgpuRenderer| card.pictures.art.texture(0).width();
    assert_eq!(
        (side(&card), card.pictures.art.textures.len()),
        (ART[0][0], 1)
    );
    // They have the same names, and so do their first ones.
    let (scene, resources) = many(&more, 300);
    let shown = render(&mut card, &scene, &resources);
    assert_right(&shown.rgba8, &scene, &resources);
    assert_eq!((side(&card), card.pictures.art.textures.len()), (SIDE, 1));
    assert_eq!(shown.metrics.resource_requests, 3);
    assert!(shown.metrics.uploaded_bytes >= 8 << 20);
    let bytes = more.iter().map(|size| area(*size) * 4).sum::<u64>();
    assert_eq!(card.texture_bytes, bytes);
    // Then nothing moves any more.
    let again = render(&mut card, &scene, &resources);
    assert_right(&again.rgba8, &scene, &resources);
    assert_eq!(again.metrics.uploaded_bytes, 0);
}

/// What moves along is counted without quads too, and in presented frames as well.
#[test]
fn particles_alone_count_what_moves() {
    let [Some(mut read), Some(mut presented)] = [(); 2].map(|()| card(192, 128)) else {
        return;
    };
    let sizes = [[1_024, 1_000], [1_024, 1_000], [700, 400]];
    let (sprites, resources) = sprites(&sizes, 3);
    let any = particles_scene(192, 128).unwrap().particles()[0];
    let shown = |card: &mut WgpuRenderer, count: usize, present: bool| {
        let run = |sprite: &Sprite| ParticleRun {
            quads: 0,
            count: 1,
            texture: Some(ParticleTexture {
                resource_id: sprite.resource_id,
                resource_revision: sprite.resource_revision,
                resource_digest: sprite.resource_digest,
            }),
        };
        let runs = sprites[..count].iter().map(run).collect();
        let art = |sprite: &Sprite| Particle {
            shape: ParticleShape::Art(sprite.frame.unwrap()),
            ..any
        };
        let particles = sprites[..count].iter().map(art).collect();
        let scene = scene_of(Vec::new());
        let scene = scene.with_particles(particles, runs, SceneLimits::default());
        let scene = scene.unwrap();
        if !present {
            let metrics = render(card, &scene, &resources).metrics;
            return (metrics.uploaded_bytes, metrics.resource_requests);
        }
        let request = RenderRequest {
            scene: &scene,
            resources: resources.clone(),
        };
        let shown = card.encode_presented(&request, OUTPUT_FORMAT, |card| {
            card.ensure_offscreen_target()?;
            Ok(((), card.offscreen.as_ref().unwrap().color_view.clone()))
        });
        let (encoder, (), work) = shown.unwrap();
        card.submit(encoder);
        (work.uploaded_bytes, work.resource_requests)
    };
    for (card, present) in [(&mut read, false), (&mut presented, true)] {
        let (_, requests) = shown(card, 2, present);
        assert_eq!(
            (card.pictures.art.texture(0).width(), requests),
            (ART[0][0], 2)
        );
        let (still, _) = shown(card, 2, present);
        let (moved, requests) = shown(card, 3, present);
        assert_eq!((card.pictures.art.texture(0).width(), requests), (SIDE, 1));
        let bytes = sizes.iter().map(|size| area(*size) * 4).sum::<u64>();
        assert!(moved >= bytes, "{moved} of {bytes}");
        assert!(still < 4_096, "{still}");
    }
}

/// A picture that is too wide for the small block does not end it.
#[test]
fn a_backdrop_leaves_the_small_block() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let (scene, resources) = many(&[[1_100, 500], [60, 60], [40, 90]], 60);
    assert_right(&draw(&mut card, &scene, &resources), &scene, &resources);
    let art = &card.pictures.art;
    assert_eq!((art.texture(0).width(), alone(art)), (ART[0][0], 1));
}

/// Quads keep their order when their pictures lie in several textures.
#[test]
fn pictures_in_both_blocks_keep_their_order() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let sizes: Vec<_> = (0..40).map(|at| [40 + at, 100 - at]).collect();
    let (scene, resources) = many(&sizes, 500);
    let first = draw(&mut card, &scene, &resources);
    assert_right(&first, &scene, &resources);
    outgrow(&mut card);
    // Room for a third of them in each block.
    let shelves = &mut card.pictures.art.shelves;
    while shelves.open_next() {}
    crowd(shelves);
    for at in [3, 12] {
        let layer = &mut shelves.layers[at];
        layer.shelves[0].height -= 100;
        layer.shelves.push(Shelf {
            top: SIDE - 100,
            height: 100,
            taken: vec![[0, SIDE - 800]],
        });
    }
    let next = draw(&mut card, &scene, &resources);
    assert!(next == first, "another picture");
    let mut lie = [0; 3];
    for cached in card.textures.values() {
        lie[cached.place.texture.min(BLOCKS) as usize] += 1;
    }
    assert!(lie.iter().all(|count| *count > 9), "{lie:?}");
}

/// Forgets all, and leaves room on one layer only, or on none. That begins further down
/// on each, as the other layers still have the texels that lay there.
fn only(shelves: &mut Shelves, free: Option<usize>) {
    while shelves.open_next() {}
    shelves.keep(&[]);
    crowd(shelves);
    if let Some(at) = free {
        let height = 1 + 40 * u32::try_from(at).unwrap();
        let layer = &mut shelves.layers[at];
        layer.shelves[0].height = height;
        layer.shelves.push(Shelf {
            top: height,
            height: layer.side - height,
            taken: Vec::new(),
        });
    }
}

/// Leaves no room on the layers that there are.
fn crowd(shelves: &mut Shelves) {
    for layer in &mut shelves.layers {
        for shelf in &mut layer.shelves {
            shelf.taken = vec![[0, layer.side]];
        }
    }
}

fn forget(card: &mut WgpuRenderer) {
    card.textures.clear();
    card.texture_bytes = 0;
    card.pictures.keep(&[]);
    // They would hold textures that are gone.
    assert!(card.pictures.beside.is_empty() && card.pictures.arts.is_empty());
}

/// Goes on with the large block, with nothing in it.
fn outgrow(card: &mut WgpuRenderer) {
    forget(card);
    card.pictures.outgrow();
}

/// Art, relief maps and the art of particles, on each layer of each block and in
/// textures of their own.
#[test]
fn every_layer_shows_what_lies_on_it() {
    let relief = (relief_scene(192, 128), relief_provider());
    let particles = (particles_scene(192, 128), atlas_provider());
    for (scene, resources) in [relief, particles] {
        let Some(mut card) = card(192, 128) else {
            return;
        };
        let (scene, resources) = (scene.unwrap(), resources.unwrap());
        let first = draw(&mut card, &scene, &resources);
        for (layers, large) in [(2, false), (16, true)] {
            if large {
                outgrow(&mut card);
            }
            for free in (0..layers).map(Some).chain([None]) {
                forget(&mut card);
                let shelves = &mut card.pictures.art.shelves;
                if large {
                    only(shelves, free);
                } else {
                    // Nothing follows it.
                    shelves.close(1);
                    only(shelves, free);
                    shelves.blocks = ART;
                }
                assert_eq!(shelves.layers.len(), layers);
                let place = free.map(|at| (shelves.layers[at].texture, shelves.layers[at].at));
                assert!(draw(&mut card, &scene, &resources) == first, "{free:?}");
                let mut places = card.textures.values().map(|cached| cached.place);
                assert!(places.all(|found| match place {
                    Some(place) => (found.texture, found.layer) == place,
                    None => found.texture >= BLOCKS,
                }));
            }
        }
    }
}

/// Rows on each layer with art on another, and some of them in textures of their own.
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
    outgrow(&mut card);
    for at in 0..12 {
        forget(&mut card);
        only(&mut card.pictures.rows.shelves, Some(at));
        only(&mut card.pictures.art.shelves, Some(15 - at));
        assert!(draw(&mut card, &scene, &resources) == first, "{at}");
        let on = |sheets: &Sheets, at: usize| {
            let layer = &sheets.shelves.layers[at];
            (layer.texture, layer.at)
        };
        let [rows, art] = [on(&card.pictures.rows, at), on(&card.pictures.art, 15 - at)];
        assert!(
            places(&card)
                .iter()
                .all(|place| (place.texture, place.layer) == rows)
        );
        let mut all = card.textures.values().map(|cached| cached.place);
        assert!(all.all(|place| (place.texture, place.layer) == art));
    }

    // A shelf has room for a few.
    forget(&mut card);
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
    assert!(
        draw(&mut card, &scene, &resources) == first,
        "another picture"
    );
    let own = places(&card)
        .iter()
        .filter(|place| place.texture >= BLOCKS)
        .count();
    assert!(own > rows / 2 && own < rows, "{own} of {rows}");
    assert_eq!(alone(&card.pictures.rows), own);

    let bytes = card.textures.values().flat_map(TextureCacheEntry::bytes);
    assert_eq!(bytes.sum::<u64>(), card.texture_bytes);
}

/// Cover comes to art that showed without it before.
#[test]
fn rows_show_once_they_are_there() {
    let scene = cover_frames_scene([480, 320], 200).unwrap();
    let resources = cover_provider().unwrap();
    let [Some(mut card), Some(mut other)] = [(); 2].map(|()| card(480, 320)) else {
        return;
    };
    let mut quads = scene.quads().to_vec();
    for light in quads.iter_mut().filter_map(|quad| quad.light.as_mut()) {
        light.cover = QuadCover::NONE;
    }
    let tables = SceneTables {
        light: scene.light().cloned(),
        ..SceneTables::default()
    };
    let limits = SceneLimits::default();
    let bare = SceneBundle::from_tables(1, 0, scene.viewport(), [0.0; 4], tables, quads, limits);
    let bare = bare.unwrap();
    let shown = draw(&mut card, &bare, &resources);
    assert!(card.pictures.rows.textures.is_empty());
    let right = draw(&mut other, &scene, &resources);
    assert!(shown != right, "the same picture");
    assert!(
        draw(&mut card, &scene, &resources) == right,
        "another picture"
    );
}

/// Once the blocks are full, what comes gets textures of its own, and nothing goes. A
/// small scene needs no more than the first block.
#[test]
fn full_blocks_leave_out_nothing() {
    let scene = relief_scene(192, 128).unwrap();
    let viewport = scene.viewport();
    let Some(mut card) = card(viewport.width, viewport.height) else {
        return;
    };
    let resources = relief_provider().unwrap();
    let draw = |card: &mut WgpuRenderer| draw(card, &scene, &resources);
    let first = draw(&mut card);
    draw(&mut card);
    let art = &card.pictures.art;
    assert_eq!((art.texture(0).width(), art.textures.len()), (ART[0][0], 1));
    assert!(card.pictures.rows.textures.is_empty());
    outgrow(&mut card);
    assert!(draw(&mut card) == first, "another picture");
    // Art and a relief map are forgotten, and the blocks are full of others.
    let quad = scene.quads().iter().find(|quad| quad.relief.is_some());
    let quad = quad.unwrap();
    let names = [quad.texture(), scene.relief_of(quad).unwrap().texture()];
    for name in names {
        let entry = card.textures.remove(&name).unwrap();
        card.texture_bytes -= entry.image.pixels().len() as u64;
    }
    let shelves = &mut card.pictures.art.shelves;
    while shelves.open_next() {}
    crowd(shelves);
    let next = draw(&mut card);
    assert!(next == first, "another picture");
    let own = |card: &WgpuRenderer| names.map(|name| card.textures[&name].place.texture >= BLOCKS);
    assert_eq!(own(&card), [true; 2]);
    assert_eq!(alone(&card.pictures.art), 2);
}

/// Scenes that take turns, and pictures that show one after another, are sent once, also
/// if they fill more than a block.
#[test]
fn what_shows_again_and_again_is_sent_once() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    // One of these fits on each layer of a large block, and a small one holds none.
    let sizes = [[1_030, 1_030]; 18];
    let (sprites, resources) = sprites(&sizes, 18);
    let turns: Vec<_> = sprites
        .into_iter()
        .map(|sprite| scene_of(vec![sprite]))
        .collect();
    let mut sent = Vec::new();
    for round in 0..4 {
        for scene in &turns {
            let metrics = render(&mut card, scene, &resources).metrics;
            // What came while the small block served may come once more.
            if round > 1 {
                sent.push(metrics.resource_requests);
            }
        }
    }
    assert!(sent.iter().all(|requests| *requests == 0), "{sent:?}");
    assert_eq!(card.pictures.art.shelves.open, 2);
}

/// Neighbours, and particles between them, with art or relief maps in different textures
/// of their own.
#[test]
fn neighbours_show_their_own_art_and_map() {
    let scene = relief_scene(192, 128).unwrap();
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let resources = relief_provider().unwrap();
    draw(&mut card, &scene, &resources);
    let quad = scene.quads()[0];
    let relief = *scene.relief_of(&quad).unwrap();
    // Each is there a second time, the other way round.
    let [art, map] = [quad.texture(), relief.texture()].map(|name| {
        let image = &card.textures[&name].image;
        let (texels, _) = image.pixels().as_chunks();
        let texels: Vec<_> = texels.iter().rev().copied().collect();
        let (bytes, digest) = texture_envelope(image.width(), image.height(), &texels);
        let id = ResourceId(900 + name.0.0);
        resources.insert(id, 1, bytes).unwrap();
        (id, digest)
    });
    let reliefs = [false, false, true, true, false].map(|other| {
        let own = (relief.resource_id, relief.resource_digest);
        let (resource_id, resource_digest) = if other { map } else { own };
        QuadRelief {
            resource_id,
            resource_digest,
            ..relief
        }
    });
    // First one of the two changes from quad to quad, and at last both.
    let places: [[u8; 2]; 5] = [[8, 8], [48, 8], [88, 8], [128, 8], [8, 48]];
    let quads = [false, true, true, false, true].into_iter().zip(places);
    let quads = (0..).zip(quads).map(|(at, (other, place))| {
        let [x, y] = place.map(|along| f32::from(along) - 8.0);
        let name = at + 1;
        let own = (quad.resource_id, quad.resource_digest);
        let (resource_id, resource_digest) = if other { art } else { own };
        Quad {
            resource_id,
            resource_digest,
            semantic_id: SemanticId(name),
            painter_order: name,
            positions: quad.positions.map(|[left, top]| [left + x, top + y]),
            relief: Some(at),
            ..quad
        }
    });
    let tables = SceneTables {
        reliefs: reliefs.to_vec(),
        ..SceneTables::default()
    };
    let limits = SceneLimits::default();
    let scene = SceneBundle::from_tables(1, 0, scene.viewport(), [0.0; 4], tables, quads, limits);
    // The first particle comes between quads with the same map, and has the art of the
    // second. The next comes between quads with the same art, and has the other.
    let particles = [60, 100].map(|x| Particle {
        center: [x * 8, 100 * 8],
        half: [64; 2],
        turn: Particle::UPRIGHT,
        color: [255; 4],
        shine: 0,
        shape: ParticleShape::Art(TextureRect::whole(8, 8)),
    });
    let own = (quad.resource_id, quad.resource_digest);
    let runs = [(1, art), (2, own)].map(|(quads, (resource_id, resource_digest))| ParticleRun {
        quads,
        count: 1,
        texture: Some(ParticleTexture {
            resource_id,
            resource_revision: quad.resource_revision,
            resource_digest,
        }),
    });
    let scene = scene
        .unwrap()
        .with_particles(particles.to_vec(), runs.to_vec(), limits);
    let scene = scene.unwrap();
    forget(&mut card);
    let first = draw(&mut card, &scene, &resources);
    let part = |at: usize| -> Vec<_> {
        let [x, y] = places[at].map(usize::from);
        let rows = first.chunks_exact(192 * 4).skip(y).take(32);
        rows.flat_map(|row| &row[x * 4..][..32 * 4]).collect()
    };
    assert!((1..4).all(|at| (0..at).all(|other| part(at) != part(other))));
    assert_eq!(part(4), part(1));
    outgrow(&mut card);
    only(&mut card.pictures.art.shelves, None);
    let next = draw(&mut card, &scene, &resources);
    assert_eq!(alone(&card.pictures.art), 4);
    assert!(next == first, "another picture");
}

/// Particles whose art is in another texture than that of the quads around them.
#[test]
fn particles_show_their_own_art() {
    let scene = particles_scene(192, 128).unwrap();
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let resources = atlas_provider().unwrap();
    let same = draw(&mut card, &scene, &resources);
    let mut runs = scene.particle_runs().to_vec();
    let texture = runs.iter_mut().find_map(|run| run.texture.as_mut());
    let texture = texture.unwrap();
    let name = (
        texture.resource_id,
        texture.resource_revision,
        texture.resource_digest,
    );
    let image = &card.textures[&name].image;
    let (texels, _) = image.pixels().as_chunks();
    let texels: Vec<_> = texels.iter().rev().copied().collect();
    let (bytes, digest) = texture_envelope(image.width(), image.height(), &texels);
    texture.resource_id = ResourceId(900);
    texture.resource_digest = digest;
    resources
        .insert(texture.resource_id, texture.resource_revision, bytes)
        .unwrap();
    let particles = scene.particles().to_vec();
    let scene = scene.with_particles(particles, runs, SceneLimits::default());
    let scene = scene.unwrap();
    let first = draw(&mut card, &scene, &resources);
    assert!(first != same, "the same picture");
    outgrow(&mut card);
    only(&mut card.pictures.art.shelves, None);
    let next = draw(&mut card, &scene, &resources);
    assert_eq!(alone(&card.pictures.art), 2);
    assert!(next == first, "another picture");
}

/// A picture with one opaque texel glows in as many pixels as the shader reads for each.
#[test]
fn every_read_of_a_glow_shows() {
    let Some(mut card) = card(192, 128) else {
        return;
    };
    let mut texels = vec![[0; 4]; 64 * 64];
    texels[32 * 64 + 32] = [255; 4];
    // One that is nearly opaque does not end the reads: the pixel there reads the other
    // one next.
    texels[32 * 64 + 12] = [255, 255, 255, 254];
    let (bytes, digest) = texture_envelope(64, 64, &texels);
    let (mut sprites, resources) = sprites(&[[64, 64]], 1);
    let id = ResourceId(900);
    resources.insert(id, 1, bytes).unwrap();
    // A pixel for each texel, all inside the view.
    sprites[0] = Sprite {
        resource_id: id,
        resource_digest: digest,
        frame: None,
        x: 40.0,
        y: 30.0,
        width: 64.0,
        height: 64.0,
        ..sprites[0]
    };
    let scene = scene_of(sprites);
    let quad = Quad {
        pickable: false,
        glow: Some(Glow {
            color: [1.0; 4],
            // 20 texels, and 10 for the half ones.
            radius_uv: [20.0 / 64.0; 2],
        }),
        ..scene.quads()[0]
    };
    let limits = SceneLimits::default();
    let clear = [0.0, 0.0, 0.0, 1.0];
    let scene = SceneBundle::from_quads(1, 0, scene.viewport(), clear, [quad], limits).unwrap();
    let shown = draw(&mut card, &scene, &resources);
    let (pixels, _) = shown.as_chunks::<4>();
    let lit = pixels.iter().filter(|pixel| pixel[0] == 255).count();
    assert_eq!(lit, 33);
    assert_right(&shown, &scene, &resources);
}

/// If the card has no memory for a block, pictures have textures of their own, and
/// blocks that are there stay.
#[test]
fn a_block_that_cannot_be_made_is_not_needed() {
    let art = (relief_scene(480, 320), relief_provider());
    let rows = (cover_frames_scene([480, 320], 200), cover_provider());
    for (scene, resources) in [art, rows] {
        let (scene, resources) = (scene.unwrap(), resources.unwrap());
        // Without the small one, the large one, and the second.
        for refused in 0..3 {
            let Some(mut card) = card(480, 320) else {
                return;
            };
            let first = draw(&mut card, &scene, &resources);
            if refused == 0 {
                card.pictures = Pictures::new(&card.device);
            }
            if refused > 0 {
                outgrow(&mut card);
            }
            if refused == 2 {
                draw(&mut card, &scene, &resources);
            }
            for full in [true, false] {
                // Also later, when there would be memory.
                card.pictures.memory.full = full;
                forget(&mut card);
                crowd(&mut card.pictures.art.shelves);
                assert!(draw(&mut card, &scene, &resources) == first, "{refused}");
                let mut places = card.textures.values().map(|cached| cached.place);
                assert!(places.all(|place| place.texture >= BLOCKS));
                let blocks = card.pictures.art.textures.len() - alone(&card.pictures.art);
                assert_eq!(blocks, usize::from(refused == 2));
            }
        }
    }
}
