// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The pictures that quads and particles draw with, side by side in a few textures.
//!
//! Quads need no draw call of their own for another picture if all pictures are bound
//! at once. So they lie in up to five textures, the blocks, which are made one after
//! another as the room runs out. A block never grows, and nothing in it moves: on
//! WebGL2 it takes many times as long to copy one as to draw a frame. What the cache
//! forgets leaves its place to others.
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
/// The side and the layers of each block of art: 8, 32 and three times 64 MiB. Never
/// one layer, or a multiple of 6: on WebGL2, wgpu makes no array of those.
const ART: &[[u32; 2]] = &[[1_024, 2], [SIDE, 2], [SIDE, 4], [SIDE, 4], [SIDE, 4]];
/// The same for the rows of cover, with a byte for each texel: 16 MiB.
const ROWS: &[[u32; 2]] = &[[SIDE, 4]];
/// The numbers of layers that each block has for itself.
const LAYERS: u32 = 4;

/// Where a picture lies.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Place {
    /// The layer, of which each block has [`LAYERS`], and after the last block's for a
    /// texture of its own.
    pub sheet: u32,
    /// The picture's own texture, or 0 if it lies in a block.
    pub own: u32,
    pub origin: [u32; 2],
}

impl Place {
    /// Its first texel as `split` in the shader reads it, with the sheet above the
    /// 16 bits of the column. Both are exact.
    #[allow(clippy::cast_precision_loss)]
    pub fn numbers(&self) -> [f32; 2] {
        let [x, y] = self.origin;
        [(x | self.sheet << 16) as f32, y as f32]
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
    sheet: u32,
    side: u32,
    /// From top to bottom, with nothing between them.
    shelves: Vec<Shelf>,
}

/// What is where in the blocks.
#[derive(Clone, Debug)]
struct Shelves {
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

    /// Finds room for one more, in a new block if need be.
    fn put(&mut self, size: [u32; 2]) -> Option<Place> {
        if size[0].max(size[1]) > SIDE {
            return None;
        }
        loop {
            if let Some(place) = self.put_here(size) {
                return Some(place);
            }
            if !self.open_next() {
                return None;
            }
        }
    }

    fn open_next(&mut self) -> bool {
        let Some([side, layers]) = self.blocks.get(self.open) else {
            return false;
        };
        let first = u32::try_from(self.open).unwrap_or(0) * LAYERS;
        self.layers.extend((0..*layers).map(|layer| Layer {
            sheet: first + layer,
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
            sheet: layer.sheet,
            own: 0,
            origin: [left, top],
        })
    }

    /// Whether the next block should be made while there is time for it, as no
    /// picture half as wide and high as the last one's layers finds room.
    fn is_short(&self) -> bool {
        let last = self.open.checked_sub(1).map(|last| self.blocks[last][0]);
        self.open < self.blocks.len() && last.is_some_and(|side| self.find([side / 2; 2]).is_none())
    }

    /// Forgets all but these.
    fn keep(&mut self, kept: &[(Place, [u32; 2])]) {
        for layer in &mut self.layers {
            for shelf in &mut layer.shelves {
                let held = kept.iter().filter(|(place, _)| {
                    place.own == 0 && place.sheet == layer.sheet && place.origin[1] == shelf.top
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
    /// Layers of a texture with one picture.
    single: u32,
    shelves: Shelves,
    /// The blocks that there are.
    blocks: Vec<wgpu::Texture>,
    /// Those of pictures on their own, which found no room or are too large.
    own: HashMap<u32, wgpu::Texture>,
    last_own: u32,
    /// They stand for a block and for a picture's own texture that are not there.
    none: [wgpu::Texture; 2],
}

impl Sheets {
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        format: wgpu::TextureFormat,
        blocks: &'static [[u32; 2]],
        single: u32,
    ) -> Self {
        Self {
            label,
            format,
            single,
            shelves: Shelves::new(blocks),
            blocks: Vec::new(),
            own: HashMap::new(),
            last_own: 0,
            none: [2, single]
                .map(|layers| create_texture(device, label, format, extent([1; 2], layers))),
        }
    }

    /// Makes the blocks that the shelves have opened, and says if there were any.
    fn make_blocks(&mut self, device: &wgpu::Device) -> bool {
        let new = &self.shelves.blocks[self.blocks.len()..self.shelves.open];
        self.blocks.extend(new.iter().map(|[side, layers]| {
            create_texture(device, self.label, self.format, extent([*side; 2], *layers))
        }));
        !new.is_empty()
    }

    fn place(&mut self, device: &wgpu::Device, size: [u32; 2]) -> Place {
        if let Some(place) = self.shelves.put(size) {
            return place;
        }
        let texture = create_texture(device, self.label, self.format, extent(size, self.single));
        self.last_own += 1;
        self.own.insert(self.last_own, texture);
        Place {
            sheet: u32::try_from(self.shelves.blocks.len()).unwrap_or(0) * LAYERS,
            own: self.last_own,
            origin: [0; 2],
        }
    }

    /// Adds pictures, each with its size and its texels, and says if that took another
    /// block.
    fn add(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> (Vec<Place>, bool) {
        // A shelf is as high as the first on it.
        let mut order: Vec<usize> = (0..added.len()).collect();
        order.sort_by_key(|at| Reverse(added[*at].0[1]));
        let mut places = vec![Place::default(); added.len()];
        for at in order {
            places[at] = self.place(device, added[at].0);
        }
        let more = self.make_blocks(device);
        for (place, (size, texels)) in places.iter().zip(added) {
            let bytes = self.format.block_copy_size(None);
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: bytes.map(|bytes| size[0] * bytes),
                rows_per_image: Some(size[1]),
            };
            queue.write_texture(self.at(*place), texels, layout, extent(*size, 1));
        }
        (places, more)
    }

    /// Forgets all but these.
    fn keep(&mut self, kept: &[(Place, [u32; 2])]) {
        self.shelves.keep(kept);
        let own: HashSet<_> = kept.iter().map(|(place, _)| place.own).collect();
        self.own.retain(|name, _| own.contains(name));
    }

    fn block(&self, at: usize) -> &wgpu::Texture {
        self.blocks.get(at).unwrap_or(&self.none[0])
    }

    fn own(&self, name: u32) -> &wgpu::Texture {
        self.own.get(&name).unwrap_or(&self.none[1])
    }

    fn at(&self, place: Place) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture: if place.own > 0 {
                self.own(place.own)
            } else {
                self.block((place.sheet / LAYERS) as usize)
            },
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: place.origin[0],
                y: place.origin[1],
                z: place.sheet % LAYERS,
            },
            aspect: wgpu::TextureAspect::All,
        }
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
    pub layout: wgpu::BindGroupLayout,
    art: Sheets,
    rows: Sheets,
    /// By the art, the relief map and the rows with textures of their own.
    bindings: HashMap<[u32; 3], wgpu::BindGroup>,
}

impl Pictures {
    pub fn new(device: &wgpu::Device, backend: wgpu::Backend) -> Self {
        const { assert!(ART.len() == 5 && ROWS.len() == 1) };
        let entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: if binding == 7 {
                    wgpu::TextureSampleType::Uint
                } else {
                    wgpu::TextureSampleType::Float { filterable: true }
                },
                view_dimension: dimension_of(binding),
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Tilewright pictures layout"),
            entries: &[0, 1, 2, 3, 4, 5, 6, 7].map(entry),
        });
        // The shader reads rows from an array, and one layer is none there.
        let single = 1 + u32::from(backend == wgpu::Backend::Gl);
        let art = wgpu::TextureFormat::Rgba8Unorm;
        let rows = wgpu::TextureFormat::R8Uint;
        Self {
            layout,
            art: Sheets::new(device, "Tilewright pictures", art, ART, 1),
            rows: Sheets::new(device, "Tilewright cover rows", rows, ROWS, single),
            bindings: HashMap::new(),
        }
    }

    /// Whether the blocks can hold this art as well, but for what never goes there.
    pub fn has_room(&self, sizes: impl Iterator<Item = [u32; 2]>) -> bool {
        has_room(&self.art.shelves, sizes)
    }

    pub fn has_room_for_rows(&self, sizes: impl Iterator<Item = [u32; 2]>) -> bool {
        has_room(&self.rows.shelves, sizes)
    }

    /// Adds art. With none to add there is time to make the next block, which on
    /// WebGL2 takes as long as many pictures.
    pub fn add_art(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        if added.is_empty() && self.art.shelves.is_short() {
            self.art.shelves.open_next();
        }
        let (places, more) = self.art.add(device, queue, added);
        if more {
            self.bindings.clear();
        }
        places
    }

    pub fn add_rows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        let (places, more) = self.rows.add(device, queue, added);
        if more {
            self.bindings.clear();
        }
        places
    }

    /// Forgets all art but this, and all rows.
    pub fn keep(&mut self, kept: &[(Place, [u32; 2])]) {
        self.art.keep(kept);
        self.forget_rows();
    }

    pub fn forget_rows(&mut self) {
        self.rows.keep(&[]);
        self.bindings.clear();
    }

    /// Makes the binding with these textures of single pictures, unless it is there.
    pub fn bind(&mut self, device: &wgpu::Device, own: [u32; 3]) {
        self.bindings.entry(own).or_insert_with(|| {
            let [art, map, rows] = own;
            let rows = if rows > 0 {
                self.rows.own(rows)
            } else {
                self.rows.block(0)
            };
            let blocks = (0..ART.len()).map(|at| self.art.block(at));
            let textures = blocks.chain([self.art.own(art), self.art.own(map), rows]);
            let views = (0..).zip(textures).map(|(binding, texture)| {
                let view = texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(dimension_of(binding)),
                    ..wgpu::TextureViewDescriptor::default()
                });
                (binding, view)
            });
            let views: Vec<_> = views.collect();
            let entries: Vec<_> = views
                .iter()
                .map(|(binding, view)| wgpu::BindGroupEntry {
                    binding: *binding,
                    resource: wgpu::BindingResource::TextureView(view),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Tilewright pictures binding"),
                layout: &self.layout,
                entries: &entries,
            })
        });
    }

    /// The binding that [`Self::bind`] made.
    pub fn binding(&self, own: [u32; 3]) -> Result<&wgpu::BindGroup, Error> {
        let binding = self.bindings.get(&own);
        binding.ok_or_else(|| Error::Internal("pictures not bound".to_owned()))
    }
}

/// What each binding of the pictures' group is: art and a relief map on their own are
/// no arrays.
const fn dimension_of(binding: u32) -> wgpu::TextureViewDimension {
    match binding {
        5 | 6 => wgpu::TextureViewDimension::D2,
        _ => wgpu::TextureViewDimension::D2Array,
    }
}

fn has_room(shelves: &Shelves, sizes: impl Iterator<Item = [u32; 2]>) -> bool {
    let mut sizes: Vec<_> = sizes
        .filter(|[width, height]| *width.max(height) <= SIDE)
        .collect();
    if sizes.is_empty() {
        return true;
    }
    // As they are placed.
    sizes.sort_by_key(|[_, height]| Reverse(*height));
    let mut shelves = shelves.clone();
    sizes.into_iter().all(|size| shelves.put(size).is_some())
}

#[cfg(test)]
mod tests;
