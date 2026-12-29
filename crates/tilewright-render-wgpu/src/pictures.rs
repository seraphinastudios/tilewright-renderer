// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The pictures that quads and particles draw with, side by side in a few textures.
//!
//! Quads need no draw call of their own for another picture if that lies in the same
//! texture. So pictures lie in blocks: a small one, and once that is full a large one
//! instead, which has room for what a scene needs and more. If one scene needs still
//! more, there is a second. A shader reads the one texture that is bound and never
//! chooses among several, which would cost time for every pixel.
//!
//! A block never grows, and nothing is copied between textures: on WebGL2 that takes
//! many times as long as to draw a frame. What the cache forgets leaves its place to
//! others.
//!
//! Shaders read whole texels and stay inside a picture, so neighbours may touch.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};
use tilewright_render_api::Error;

/// Follows no other module, and what reads pictures follows it.
macro_rules! pictures_shader {
    ($($more:literal),+) => {
        concat!(include_str!("pictures.wgsl"), $(include_str!($more)),+)
    };
}
pub(crate) use pictures_shader;

/// How wide and high a layer is at most. Every device allows it.
const SIDE: u32 = 2_048;
/// The side and the layers of the blocks of art: 8 MiB at first, then 128 MiB, at most
/// twice. Never one layer, or a multiple of 6: on WebGL2, wgpu makes no array of those.
const ART: &[[u32; 2]] = &[[1_024, 2], [SIDE, 8], [SIDE, 8]];
/// The same for the rows of cover, with a byte for each texel: 16 MiB, then 32 more.
const ROWS: &[[u32; 2]] = &[[SIDE, 4], [SIDE, 8]];
/// So many textures are blocks, from 0 on.
const BLOCKS: u32 = 2;
/// No layer of a block is so high that [`Place::fold`] would end it.
const WHOLE: u32 = 16;

/// Where a picture lies.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Place {
    /// The texture: 0 or 1 for a block, and more for one that it has for itself.
    pub texture: u32,
    pub layer: u32,
    /// After 2 to the power of this many rows it goes on at the top of the next layer.
    pub fold: u32,
    pub origin: [u32; 2],
}

impl Place {
    /// The layer and the fold in 8 bits, as `unfold` in the shader reads them.
    pub const fn sheet(&self) -> u32 {
        self.layer | self.fold << 3
    }

    /// Its first texel as `split` in the shader reads it, with the sheet above the
    /// 16 bits of the column. Both are exact.
    #[allow(clippy::cast_precision_loss)]
    pub fn numbers(&self) -> [f32; 2] {
        let [x, y] = self.origin;
        [(x | self.sheet() << 16) as f32, y as f32]
    }

    /// The rows on whole layers and those on one more, for a picture that is so high:
    /// for each its first layer, its rows on a layer, and its layers.
    const fn parts(&self, height: u32) -> [[u32; 3]; 2] {
        let whole = height >> self.fold;
        let rest = height - (whole << self.fold);
        [
            [self.layer, 1 << self.fold, whole],
            [self.layer + whole, rest, 1],
        ]
    }
}

const fn extent([width, height]: [u32; 2], layers: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: layers,
    }
}

/// A part of a layer, as wide as that, with pictures side by side.
#[derive(Clone, Debug)]
struct Shelf {
    top: u32,
    height: u32,
    /// From where to where each picture goes, from left to right.
    taken: Vec<[u32; 2]>,
}

impl Shelf {
    /// The first gap that is wide enough: before which picture, and where it begins.
    fn gap(&self, width: u32, side: u32) -> Option<(usize, u32)> {
        let mut left = 0;
        for (at, [from, to]) in self.taken.iter().enumerate() {
            if from - left >= width {
                return Some((at, left));
            }
            left = *to;
        }
        (side - left >= width).then_some((self.taken.len(), left))
    }
}

#[derive(Clone, Debug)]
struct Layer {
    texture: u32,
    /// Which layer of that.
    at: u32,
    side: u32,
    /// From top to bottom, with nothing between them.
    shelves: Vec<Shelf>,
}

/// What is where in the blocks.
#[derive(Clone, Debug)]
struct Shelves {
    /// The first block that there is, or will be, and those that may follow.
    blocks: &'static [[u32; 2]],
    /// How many of them there are so far.
    open: usize,
    layers: Vec<Layer>,
}

impl Shelves {
    const fn new(blocks: &'static [[u32; 2]]) -> Self {
        Self {
            blocks,
            open: 0,
            layers: Vec::new(),
        }
    }

    /// Whether a larger block takes the place of the first once that is full.
    fn is_small(&self) -> bool {
        self.blocks.first().is_some_and(|[side, _]| *side < SIDE)
    }

    /// Whether these are too many for the small block, if that is the first. Those that
    /// are too large for any have no say.
    fn outgrown(&self, all: impl Iterator<Item = [u32; 2]>) -> bool {
        if !self.is_small() {
            return false;
        }
        let mut small = Self::new(self.blocks);
        small.open_next();
        let [side, layers] = self.blocks[0];
        let mut all: Vec<_> = all.filter(|size| size[0].max(size[1]) <= SIDE).collect();
        let area = all
            .iter()
            .map(|size| u64::from(size[0]) * u64::from(size[1]));
        if area.sum::<u64>() > u64::from(side * side * layers) {
            return true;
        }
        // One that is too wide for the small one, such as a backdrop, may stay alone.
        all.retain(|size| size[0].max(size[1]) <= side);
        // As they are placed.
        all.sort_by_key(|[_, height]| Reverse(*height));
        !all.into_iter().all(|size| small.put_here(size).is_some())
    }

    /// Finds room for one more, in a new block if need be.
    fn put(&mut self, size: [u32; 2]) -> Option<Place> {
        loop {
            if let Some(place) = self.put_here(size) {
                return Some(place);
            }
            let [most, _] = self.blocks.get(self.open)?;
            // Nothing follows the small one: a large one takes its place.
            if size[0].max(size[1]) > *most || self.is_small() && self.open > 0 {
                return None;
            }
            self.open_next();
        }
    }

    fn open_next(&mut self) -> bool {
        let Some([side, layers]) = self.blocks.get(self.open) else {
            return false;
        };
        let texture = u32::try_from(self.open).unwrap_or(0);
        self.layers.extend((0..*layers).map(|at| Layer {
            texture,
            at,
            side: *side,
            shelves: vec![Shelf {
                top: 0,
                height: *side,
                taken: Vec::new(),
            }],
        }));
        self.open += 1;
        true
    }

    /// There are no more blocks than these, now or later.
    fn close(&mut self, most: usize) {
        self.blocks = &self.blocks[..most];
        self.open = most;
        self.layers.retain(|layer| (layer.texture as usize) < most);
    }

    /// The layer and the shelf for one more: the lowest that has others and is at most
    /// twice as high, or else the lowest empty one.
    fn find(&self, [width, height]: [u32; 2]) -> Option<(bool, usize, usize)> {
        let mut best = None;
        for (at, layer) in self.layers.iter().enumerate() {
            for (on, shelf) in layer.shelves.iter().enumerate() {
                let empty = shelf.taken.is_empty();
                if shelf.height < height || !empty && shelf.height > height * 2 {
                    continue;
                }
                let found = (empty, shelf.height, at, on);
                if best.is_none_or(|best| found < best) && shelf.gap(width, layer.side).is_some() {
                    best = Some(found);
                }
            }
        }
        best.map(|(empty, _, at, on)| (empty, at, on))
    }

    fn put_here(&mut self, [width, height]: [u32; 2]) -> Option<Place> {
        let (empty, at, on) = self.find([width, height])?;
        let layer = &mut self.layers[at];
        let found = &mut layer.shelves[on];
        let (before, left) = found.gap(width, layer.side)?;
        found.taken.insert(before, [left, left + width]);
        let top = found.top;
        if empty && found.height > height {
            let rest = Shelf {
                top: top + height,
                height: found.height - height,
                taken: Vec::new(),
            };
            found.height = height;
            layer.shelves.insert(on + 1, rest);
        }
        Some(Place {
            texture: layer.texture,
            layer: layer.at,
            fold: WHOLE,
            origin: [left, top],
        })
    }

    /// Forgets all but these.
    fn keep(&mut self, kept: &[(Place, [u32; 2])]) {
        for layer in &mut self.layers {
            for shelf in &mut layer.shelves {
                let held = kept.iter().filter(|(place, _)| {
                    [place.texture, place.layer, place.origin[1]]
                        == [layer.texture, layer.at, shelf.top]
                });
                let held = held.map(|(place, size)| [place.origin[0], place.origin[0] + size[0]]);
                shelf.taken = held.collect();
                shelf.taken.sort_unstable();
            }
            // Empty ones beside each other become one.
            layer.shelves.dedup_by(|next, shelf| {
                let both = shelf.taken.is_empty() && next.taken.is_empty();
                shelf.height += if both { next.height } else { 0 };
                both
            });
        }
    }
}

/// Pictures of one format.
struct Sheets {
    label: &'static str,
    format: wgpu::TextureFormat,
    shelves: Shelves,
    /// The blocks that there are, and those of pictures on their own, which found no
    /// room or are too large.
    textures: HashMap<u32, wgpu::Texture>,
    last: u32,
    /// It stands for a texture that is not there.
    none: wgpu::Texture,
}

impl Sheets {
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        format: wgpu::TextureFormat,
        blocks: &'static [[u32; 2]],
    ) -> Self {
        Self {
            label,
            format,
            shelves: Shelves::new(blocks),
            textures: HashMap::new(),
            last: BLOCKS - 1,
            none: create_texture(device, label, format, extent([1; 2], 2)),
        }
    }

    /// Makes the blocks that the shelves have opened. If the card has no memory for
    /// one, there are no more, and what lies there needs another place.
    fn make_blocks(&mut self, device: &wgpu::Device, memory: &Memory) {
        for texture in 0..BLOCKS {
            let at = texture as usize;
            if at >= self.shelves.open || self.textures.contains_key(&texture) {
                continue;
            }
            let [side, layers] = self.shelves.blocks[at];
            let whole = extent([side; 2], layers);
            memory.expect_block();
            let block = create_texture(device, self.label, self.format, whole);
            if memory.ran_out() {
                block.destroy();
                self.shelves.close(at);
            } else {
                self.textures.insert(texture, block);
            }
        }
    }

    /// Gives a picture a texture of its own. That is folded, as WebGL2 has no array
    /// with one layer, and a second whole one would take as much again.
    fn alone(&mut self, device: &wgpu::Device, [width, height]: [u32; 2]) -> Place {
        self.last += 1;
        let place = Place {
            texture: self.last,
            layer: 0,
            fold: height.ilog2().saturating_sub(3),
            origin: [0; 2],
        };
        let high = 1 << place.fold;
        let mut layers = height.div_ceil(high).max(2);
        // See `ART`: with square layers, those would be cube maps.
        layers += u32::from(width == high && layers.is_multiple_of(6));
        let size = extent([width, high], layers);
        let texture = create_texture(device, self.label, self.format, size);
        self.textures.insert(self.last, texture);
        place
    }

    /// Adds pictures, each with its size and its texels, and says if that took another
    /// block.
    fn add(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
        memory: &Memory,
    ) -> (Vec<Place>, bool) {
        // A shelf is as high as the first on it.
        let mut order: Vec<usize> = (0..added.len()).collect();
        order.sort_by_key(|at| Reverse(added[*at].0[1]));
        let mut places = vec![None; added.len()];
        for at in order {
            places[at] = self.shelves.put(added[at].0);
        }
        let before = self.textures.len();
        self.make_blocks(device, memory);
        let more = self.textures.len() > before;
        let places = places.iter().zip(added).map(|(place, (size, texels))| {
            let there = place.filter(|place| self.textures.contains_key(&place.texture));
            let place = there.unwrap_or_else(|| self.alone(device, *size));
            self.write(queue, place, *size, texels);
            place
        });
        (places.collect(), more)
    }

    fn write(&self, queue: &wgpu::Queue, place: Place, size: [u32; 2], texels: &[u8]) {
        let row = size[0] * self.format.block_copy_size(None).unwrap_or(0);
        let mut from = 0;
        for part in place.parts(size[1]) {
            let [_, rows, layers] = part;
            if rows * layers == 0 {
                continue;
            }
            let layout = wgpu::TexelCopyBufferLayout {
                offset: from,
                bytes_per_row: Some(row),
                rows_per_image: Some(rows),
            };
            let size = extent([size[0], rows], layers);
            queue.write_texture(self.at(place, part), texels, layout, size);
            from += u64::from(row) * u64::from(rows * layers);
        }
    }

    /// Forgets all but these.
    fn keep(&mut self, kept: &[(Place, [u32; 2])]) {
        self.shelves.keep(kept);
        let used: HashSet<_> = kept.iter().map(|(place, _)| place.texture).collect();
        self.textures
            .retain(|name, _| *name < BLOCKS || used.contains(name));
    }

    fn texture(&self, name: u32) -> &wgpu::Texture {
        self.textures.get(&name).unwrap_or(&self.none)
    }

    fn at(&self, place: Place, [layer, ..]: [u32; 3]) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture: self.texture(place.texture),
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: place.origin[0],
                y: place.origin[1],
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        }
    }
}

/// Whether a browser ended a context or a device soon after a block was made, as Chrome
/// does if there is no memory. Later renderers in the page make none, until it is loaded
/// again. The page keeps the mark, as each bundle is a module of its own, and after a loss
/// pages go on with the other one.
#[cfg(target_arch = "wasm32")]
pub mod no_blocks {
    use wasm_bindgen::JsValue;

    fn name() -> JsValue {
        js_sys::Symbol::for_("tilewright-render: no memory for blocks of pictures").into()
    }

    pub fn mark() {
        // Without it the next renderer tries again.
        let _ = js_sys::Reflect::set(&js_sys::global(), &name(), &JsValue::TRUE);
    }

    pub fn marked() -> bool {
        js_sys::Reflect::has(&js_sys::global(), &name()).unwrap_or(false)
    }
}

/// Tells if the card had no memory for a block. Only WebGL2 leaves that unsaid:
/// elsewhere it is an uncaptured error, after which the renderer has to be made anew.
#[derive(Default)]
pub struct Memory {
    #[cfg(target_arch = "wasm32")]
    health: std::sync::Arc<crate::DeviceHealth>,
    /// The canvas's context, if it draws with WebGL2.
    #[cfg(target_arch = "wasm32")]
    pub webgl2: Option<js_sys::Object>,
    #[cfg(test)]
    pub full: bool,
}

impl Memory {
    #[cfg_attr(not(target_arch = "wasm32"), expect(clippy::unused_self))]
    fn expect_block(&self) {
        #[cfg(target_arch = "wasm32")]
        {
            let suspect = &self.health.suspect;
            suspect.store(120, std::sync::atomic::Ordering::Relaxed);
            // An error from before is not the block's.
            if let Some(webgl2) = &self.webgl2 {
                crate::webgl2_out_of_memory(webgl2);
            }
        }
    }

    #[cfg_attr(not(any(test, target_arch = "wasm32")), expect(clippy::unused_self))]
    fn ran_out(&self) -> bool {
        #[cfg(target_arch = "wasm32")]
        if let Some(webgl2) = &self.webgl2 {
            return crate::webgl2_out_of_memory(webgl2);
        }
        #[cfg(test)]
        return self.full;
        #[cfg(not(test))]
        false
    }
}

fn create_texture(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    size: wgpu::Extent3d,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// All pictures, and what lies on them: for quads with cover the rows of a frame
/// are a picture too, with a byte for each texel.
pub struct Pictures {
    /// Of relief maps and rows, and of the art, which changes most and so comes last.
    pub layouts: [wgpu::BindGroupLayout; 2],
    art: Sheets,
    rows: Sheets,
    /// By the textures of the relief map and the rows.
    beside: HashMap<[u32; 2], wgpu::BindGroup>,
    /// By the texture of the art.
    arts: HashMap<u32, wgpu::BindGroup>,
    pub memory: Memory,
}

impl Pictures {
    pub fn new(device: &wgpu::Device) -> Self {
        let entry = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let art = entry(0, wgpu::TextureSampleType::Float { filterable: true });
        let rows = entry(1, wgpu::TextureSampleType::Uint);
        let layouts = [&[art, rows][..], &[art]].map(|entries| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Tilewright pictures layout"),
                entries,
            })
        });
        let art = wgpu::TextureFormat::Rgba8Unorm;
        let rows = wgpu::TextureFormat::R8Uint;
        Self {
            layouts,
            art: Sheets::new(device, "Tilewright pictures", art, ART),
            rows: Sheets::new(device, "Tilewright cover rows", rows, ROWS),
            beside: HashMap::new(),
            arts: HashMap::new(),
            memory: Memory::default(),
        }
    }

    /// Lets the renderer's health know of new blocks, and makes none if they ended an
    /// earlier renderer.
    #[cfg(target_arch = "wasm32")]
    pub fn watched_by(mut self, health: &std::sync::Arc<crate::DeviceHealth>) -> Self {
        self.memory.health = std::sync::Arc::clone(health);
        if no_blocks::marked() {
            self.art.shelves.close(0);
            self.rows.shelves.close(0);
        }
        self
    }

    /// Whether the large block has to take the place of the small one. `all` are the
    /// pictures that are there and the new ones.
    pub fn outgrown(&self, all: impl Iterator<Item = [u32; 2]>) -> bool {
        self.art.shelves.outgrown(all)
    }

    /// Forgets all pictures and goes on with the large block.
    pub fn outgrow(&mut self) {
        self.keep(&[]);
        self.art.shelves = Shelves::new(&self.art.shelves.blocks[1..]);
        if let Some(small) = self.art.textures.remove(&0) {
            // Browsers would keep it for a while.
            small.destroy();
        }
    }

    pub fn add_art(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        let (places, more) = self.art.add(device, queue, added, &self.memory);
        if more {
            self.unbind();
        }
        places
    }

    pub fn add_rows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        let (places, more) = self.rows.add(device, queue, added, &self.memory);
        if more {
            self.unbind();
        }
        places
    }

    /// Forgets all art but this, and all rows.
    pub fn keep(&mut self, kept: &[(Place, [u32; 2])]) {
        self.art.keep(kept);
        self.rows.keep(&[]);
        self.unbind();
    }

    fn unbind(&mut self) {
        self.beside.clear();
        self.arts.clear();
    }

    /// Makes the bindings with the textures of art, a relief map and rows, unless they
    /// are there.
    pub fn bind(&mut self, device: &wgpu::Device, [art, map, rows]: [u32; 3]) {
        let make = |layout: usize, textures: &[&wgpu::Texture]| {
            let views = textures.iter().map(|texture| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..wgpu::TextureViewDescriptor::default()
                })
            });
            let views = views.collect::<Vec<_>>();
            let entry = |(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Tilewright pictures binding"),
                layout: &self.layouts[layout],
                entries: &(0..).zip(&views).map(entry).collect::<Vec<_>>(),
            })
        };
        let beside = || make(0, &[self.art.texture(map), self.rows.texture(rows)]);
        self.beside.entry([map, rows]).or_insert_with(beside);
        let alone = || make(1, &[self.art.texture(art)]);
        self.arts.entry(art).or_insert_with(alone);
    }

    /// The binding with the textures of a relief map and rows that [`Self::bind`] made.
    pub fn beside(&self, textures: [u32; 2]) -> Result<&wgpu::BindGroup, Error> {
        self.beside.get(&textures).ok_or_else(not_bound)
    }

    /// The binding with a texture of art that [`Self::bind`] made.
    pub fn art(&self, texture: u32) -> Result<&wgpu::BindGroup, Error> {
        self.arts.get(&texture).ok_or_else(not_bound)
    }
}

fn not_bound() -> Error {
    Error::Internal("pictures not bound".to_owned())
}

#[cfg(test)]
thread_local! {
    /// How often relief maps and rows were bound, for tests.
    pub static CHANGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests;
