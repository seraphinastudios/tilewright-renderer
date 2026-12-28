// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The pictures that quads and particles draw with, side by side in one texture.
//!
//! Quads that read one texture need one draw call, whatever their pictures. The
//! texture has layers that fill from the top, shelf by shelf, and grows when they are
//! full. Nothing in it moves or makes room for something else until the cache forgets
//! what no scene needs. Then what is left is laid anew in a smaller texture.
//!
//! Shaders read whole texels and stay inside a picture, so neighbours may touch.

use std::{cmp::Reverse, collections::HashMap};
use tilewright_render_api::Error;

/// How wide and high layers get. Every device allows it.
const SIDE: u32 = 2_048;
/// How wide and high the first are.
const FIRST_SIDE: u32 = 256;
/// How many layers there are at most: 256 MiB of art. What finds no room in them has
/// a texture of its own, as has what is larger than a layer.
const MAXIMUM_LAYERS: u32 = 16;

/// Where a picture lies.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Place {
    /// 0 for the texture that they share, and others for those with one picture.
    pub texture: u32,
    pub layer: u32,
    pub origin: [u32; 2],
}

impl Place {
    /// Its first texel as `split` in the shader reads it, with the layer above the
    /// 16 bits of the column. Both are exact.
    #[allow(clippy::cast_precision_loss)]
    pub fn numbers(&self) -> [f32; 2] {
        let [x, y] = self.origin;
        [(x | self.layer << 16) as f32, y as f32]
    }

    const fn in_texture(self, texture: &wgpu::Texture) -> wgpu::TexelCopyTextureInfo<'_> {
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: self.origin[0],
                y: self.origin[1],
                z: self.layer,
            },
            aspect: wgpu::TextureAspect::All,
        }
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
#[derive(Clone, Copy, Debug)]
struct Shelf {
    layer: usize,
    top: u32,
    height: u32,
    /// Where the next picture goes.
    next: u32,
}

/// What is where in the shared texture, which is as large as this says.
#[derive(Clone, Debug)]
struct Shelves {
    side: u32,
    all: Vec<Shelf>,
    /// Where the next shelf of each layer goes.
    ends: Vec<u32>,
}

impl Shelves {
    /// Two layers, as wgpu makes no array of a texture with one on WebGL2.
    fn new() -> Self {
        Self {
            side: FIRST_SIDE,
            all: Vec::new(),
            ends: vec![0; 2],
        }
    }

    fn size(&self) -> wgpu::Extent3d {
        let layers = u32::try_from(self.ends.len()).unwrap_or(MAXIMUM_LAYERS);
        extent([self.side; 2], layers)
    }

    /// How many layers hold anything. They fill in order.
    fn used(&self) -> u32 {
        self.ends.iter().map(|end| u32::from(*end > 0)).sum()
    }

    /// Finds room for one more, growing if need be.
    fn put(&mut self, size: [u32; 2]) -> Option<Place> {
        if size[0].max(size[1]) > SIDE {
            return None;
        }
        loop {
            if let Some(place) = self.put_here(size) {
                return Some(place);
            }
            if !self.grow() {
                return None;
            }
        }
    }

    /// Puts one on the lowest shelf that is at most twice as high, or on a new one.
    fn put_here(&mut self, [width, height]: [u32; 2]) -> Option<Place> {
        let side = self.side;
        let suits = |shelf: &&mut Shelf| {
            (height..=height * 2).contains(&shelf.height) && shelf.next + width <= side
        };
        let found = self.all.iter_mut().filter(suits);
        let found = found.min_by_key(|shelf| shelf.height);
        let on = if let Some(found) = found {
            found
        } else {
            let layer = self.ends.iter().position(|end| end + height <= side)?;
            if width > side {
                return None;
            }
            self.all.push(Shelf {
                layer,
                top: self.ends[layer],
                height,
                next: 0,
            });
            self.ends[layer] += height;
            self.all.last_mut()?
        };
        let place = Place {
            texture: 0,
            layer: u32::try_from(on.layer).ok()?,
            origin: [on.next, on.top],
        };
        on.next += width;
        Some(place)
    }

    /// Makes room, first with larger layers and then with a quarter more of them,
    /// unless there are too many. On WebGL2, wgpu makes a cube map of a square
    /// texture whose layers are a multiple of 6.
    fn grow(&mut self) -> bool {
        if self.side < SIDE {
            self.side *= 2;
            return true;
        }
        let layers = self.ends.len();
        let more = layers + (layers / 4).max(1);
        let more = more + usize::from(more.is_multiple_of(6));
        if more > MAXIMUM_LAYERS as usize {
            return false;
        }
        self.ends.resize(more, 0);
        true
    }
}

/// What still has to be copied from textures that are no longer in use: the pictures
/// with a texture of their own, and from where to where each goes with its size.
type Moves = (Vec<wgpu::Texture>, Vec<(Place, Place, [u32; 2])>);

/// Pictures of one format.
struct Sheets {
    label: &'static str,
    format: wgpu::TextureFormat,
    /// Layers of a texture with one picture.
    single: u32,
    shelves: Shelves,
    shared: wgpu::Texture,
    /// The layers of `shared` that hold anything.
    written: u32,
    /// Those of pictures on their own.
    own: Vec<wgpu::Texture>,
    moves: Option<Moves>,
}

impl Sheets {
    fn new(
        device: &wgpu::Device,
        label: &'static str,
        format: wgpu::TextureFormat,
        single: u32,
    ) -> Self {
        // As small as can be until there is anything.
        let size = extent([1; 2], 2);
        Self {
            label,
            format,
            single,
            shelves: Shelves::new(),
            shared: create_texture(device, label, format, size),
            written: 0,
            own: Vec::new(),
            moves: None,
        }
    }

    fn place(&mut self, device: &wgpu::Device, size: [u32; 2]) -> Place {
        if let Some(place) = self.shelves.put(size) {
            return place;
        }
        let size = extent(size, self.single);
        self.own
            .push(create_texture(device, self.label, self.format, size));
        Place {
            texture: u32::try_from(self.own.len()).unwrap_or(u32::MAX),
            ..Place::default()
        }
    }

    /// Adds pictures, each with its size and its texels.
    fn add(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        // A shelf is as high as the highest on it.
        let mut order: Vec<usize> = (0..added.len()).collect();
        order.sort_by_key(|at| Reverse(added[*at].0[1]));
        let mut places = vec![Place::default(); added.len()];
        for at in order {
            places[at] = self.place(device, added[at].0);
        }
        // Once all have their places, so that the texture grows once at most.
        self.settle(device, queue);
        for (place, (size, texels)) in places.iter().zip(added) {
            let texture = texture_of(&self.shared, &self.own, *place);
            let layout = wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: self
                    .format
                    .block_copy_size(None)
                    .map(|bytes| size[0] * bytes),
                rows_per_image: Some(size[1]),
            };
            queue.write_texture(place.in_texture(texture), texels, layout, extent(*size, 1));
        }
        places
    }

    /// Forgets all but these, and lays them anew.
    fn keep(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut kept: Vec<(&mut Place, [u32; 2])>,
    ) {
        // Nothing moves twice at once.
        self.settle(device, queue);
        self.shelves = Shelves::new();
        let own = std::mem::take(&mut self.own);
        kept.sort_by_key(|(_, [_, height])| Reverse(*height));
        let moves = kept.into_iter().map(|(place, size)| {
            let from = std::mem::replace(place, self.place(device, size));
            (from, *place, size)
        });
        let moves = moves.collect();
        self.moves = Some((own, moves));
    }

    /// Makes the texture as large as the shelves, with all that is still in use. What
    /// was written before is in it, and what is written from now on comes after.
    fn settle(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let size = self.shelves.size();
        let used = self.shelves.used();
        let moves = self.moves.take();
        if moves.is_none() && (used == 0 || size == self.shared.size()) {
            self.written = used;
            return;
        }
        let shared = create_texture(device, self.label, self.format, size);
        let old = std::mem::replace(&mut self.shared, shared);
        let mut encoder = device.create_command_encoder(&<_>::default());
        if let Some((own, moves)) = moves {
            for (from, to, size) in moves {
                encoder.copy_texture_to_texture(
                    from.in_texture(texture_of(&old, &own, from)),
                    to.in_texture(texture_of(&self.shared, &self.own, to)),
                    extent(size, 1),
                );
            }
        } else if self.written > 0 {
            encoder.copy_texture_to_texture(
                old.as_image_copy(),
                self.shared.as_image_copy(),
                extent([old.width(), old.height()], self.written),
            );
        }
        queue.submit([encoder.finish()]);
        self.written = used;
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

/// The texture of a place, which is always there.
fn texture_of<'a>(
    shared: &'a wgpu::Texture,
    own: &'a [wgpu::Texture],
    place: Place,
) -> &'a wgpu::Texture {
    let own = (place.texture as usize)
        .checked_sub(1)
        .and_then(|at| own.get(at));
    own.unwrap_or(shared)
}

/// All pictures, and what lies on them: for quads with cover the rows of a frame
/// are a picture too, with a byte for each texel.
pub struct Pictures {
    pub layout: wgpu::BindGroupLayout,
    art: Sheets,
    rows: Sheets,
    /// By the textures of the art and of the rows.
    bindings: HashMap<[u32; 2], wgpu::BindGroup>,
}

impl Pictures {
    pub fn new(device: &wgpu::Device, backend: wgpu::Backend) -> Self {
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
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Tilewright pictures layout"),
            entries: &[
                entry(0, wgpu::TextureSampleType::Float { filterable: true }),
                entry(1, wgpu::TextureSampleType::Uint),
            ],
        });
        // One layer is no array there.
        let single = 1 + u32::from(backend == wgpu::Backend::Gl);
        Self {
            layout,
            art: Sheets::new(
                device,
                "Tilewright pictures",
                wgpu::TextureFormat::Rgba8Unorm,
                single,
            ),
            rows: no_rows(device, single),
            bindings: HashMap::new(),
        }
    }

    /// Whether the shared texture can hold these as well, but for those that never
    /// go there.
    pub fn has_room(&self, sizes: impl Iterator<Item = [u32; 2]>) -> bool {
        let mut shelves = self.art.shelves.clone();
        let mut sizes = sizes.filter(|[width, height]| *width.max(height) <= SIDE);
        sizes.all(|size| shelves.put(size).is_some())
    }

    /// Adds art, and brings what [`Self::keep`] left to where it now lies.
    pub fn add_art(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        if added.is_empty() && self.art.moves.is_none() {
            return Vec::new();
        }
        self.bindings.clear();
        self.art.add(device, queue, added)
    }

    pub fn add_rows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        added: &[([u32; 2], &[u8])],
    ) -> Vec<Place> {
        self.bindings.clear();
        self.rows.add(device, queue, added)
    }

    /// Forgets all art but this, which gets other places, and all rows. The art is
    /// where they say after the next [`Self::add_art`].
    pub fn keep(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        kept: Vec<(&mut Place, [u32; 2])>,
    ) {
        self.art.keep(device, queue, kept);
        self.forget_rows(device);
    }

    pub fn forget_rows(&mut self, device: &wgpu::Device) {
        self.rows = no_rows(device, self.rows.single);
        self.bindings.clear();
    }

    /// Makes the binding with a texture of art and one of rows, unless it is there.
    pub fn bind(&mut self, device: &wgpu::Device, textures: [u32; 2]) {
        self.bindings.entry(textures).or_insert_with(|| {
            let views =
                [(&self.art, textures[0]), (&self.rows, textures[1])].map(|(sheets, texture)| {
                    let place = Place {
                        texture,
                        ..Place::default()
                    };
                    let texture = texture_of(&sheets.shared, &sheets.own, place);
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..wgpu::TextureViewDescriptor::default()
                    })
                });
            let entry = |(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Tilewright pictures binding"),
                layout: &self.layout,
                entries: &[(0, &views[0]), (1, &views[1])].map(entry),
            })
        });
    }

    /// The binding that [`Self::bind`] made.
    pub fn binding(&self, textures: [u32; 2]) -> Result<&wgpu::BindGroup, Error> {
        let binding = self.bindings.get(&textures);
        binding.ok_or_else(|| Error::Internal("pictures not bound".to_owned()))
    }
}

fn no_rows(device: &wgpu::Device, single: u32) -> Sheets {
    let format = wgpu::TextureFormat::R8Uint;
    Sheets::new(device, "Tilewright cover rows", format, single)
}

#[cfg(test)]
mod tests;
