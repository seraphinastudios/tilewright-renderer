// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The land of a scene's cover on the GPU, of which only the squares that
//! changed are written, as of the light.

use crate::light::areas;
use std::sync::Arc;
use tilewright_scene::{CoverLand, CoverSquare, CoverTile, LIGHT_SQUARE, MAXIMUM_COVER_LAYERS};

const SIDE: usize = LIGHT_SQUARE as usize;

/// How much a texture has room for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Room {
    /// Squares along each side. What lies past the last is at the first again.
    squares: [u32; 2],
    layers: u32,
}

impl Room {
    /// Enough for a land and for what comes next to it, so that a camera that
    /// moves on does not need another texture.
    fn of(land: &CoverLand) -> Self {
        let layers = land.layers();
        Self {
            squares: land.squares_across().map(|across| across + 2),
            layers: (layers + layers / 4).min(MAXIMUM_COVER_LAYERS),
        }
    }

    /// Tiles along each side before it begins again.
    fn tiles(self) -> [u32; 2] {
        self.squares.map(|side| side * LIGHT_SQUARE)
    }

    /// The texture's size.
    ///
    /// On WebGL2, wgpu makes a texture of one layer no array, and every square one
    /// whose layers are a multiple of 6 a cube map. Both get a spare layer that
    /// nothing reads. The most layers there may be, 256, need none.
    fn size(self) -> wgpu::Extent3d {
        let ([width, height], layers) = (self.tiles(), self.layers);
        let spare = layers == 1 || width == height && layers.is_multiple_of(6);
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers + u32::from(spare),
        }
    }

    fn count(self) -> u64 {
        self.squares.map(u64::from).iter().product::<u64>() * u64::from(self.layers)
    }

    /// Where a land's first tile lies.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Below the divisor.
    fn place(self, land: &CoverLand) -> [u32; 2] {
        let (place, tiles) = (land.place(), self.tiles());
        [0, 1].map(|axis| place[axis].rem_euclid(i64::from(tiles[axis])) as u32)
    }

    /// Whether a land can be put here, and does not leave most of it empty.
    fn fits(self, land: &CoverLand) -> bool {
        let across = land.squares_across();
        land.layers() <= self.layers
            && (0..2).all(|axis| across[axis] <= self.squares[axis])
            && self.count() <= 4 * Self::of(land).count()
    }
}

/// A texture that holds the land of the last scene. Every square of the world
/// has its own place there, so what a new land shares with the last one stays
/// where it is.
pub struct LandTexture {
    room: Room,
    from: Option<Arc<CoverLand>>,
    /// What was written, by layer and place. `None` where all is 0, as in a new
    /// texture.
    squares: Vec<Option<CoverSquare>>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Room to put together what is written.
    tiles: Vec<[u32; 4]>,
}

/// A tile as the shader reads it.
fn packed(tile: &CoverTile) -> [u32; 4] {
    let [one, other] = tile.areas;
    [tile.second, tile.place, tile.open, [one, other, 0, 0]].map(u32::from_le_bytes)
}

/// A texture of land, all bare, and its view.
fn create(device: &wgpu::Device, size: wgpu::Extent3d) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Tilewright cover land"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..wgpu::TextureViewDescriptor::default()
    });
    (texture, view)
}

impl LandTexture {
    /// The smallest land there is, for a frame in which nothing lies.
    pub fn none(device: &wgpu::Device) -> wgpu::TextureView {
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            // See `Room::size`.
            depth_or_array_layers: 2,
        };
        create(device, size).1
    }

    /// A bare texture with enough room for a land.
    pub fn new(device: &wgpu::Device, land: &CoverLand) -> Self {
        let room = Room::of(land);
        let (texture, view) = create(device, room.size());
        let [across, down] = room.squares;
        Self {
            room,
            from: None,
            squares: vec![None; (across * down * room.layers) as usize],
            texture,
            view,
            tiles: Vec::new(),
        }
    }

    pub fn fits(&self, land: &CoverLand) -> bool {
        self.room.fits(land)
    }

    pub const fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Where a land's first tile lies, and after how many tiles the texture
    /// begins again, for the shader.
    pub fn place(&self, land: &CoverLand) -> [u32; 4] {
        let ([x, y], [across, down]) = (self.room.place(land), self.room.tiles());
        [x, y, across, down]
    }

    /// Writes what of a land that fits is not there yet, and returns how many
    /// bytes that took.
    pub fn write(&mut self, queue: &wgpu::Queue, land: &Arc<CoverLand>) -> u64 {
        let last = self.from.replace(Arc::clone(land));
        if last.is_some_and(|last| Arc::ptr_eq(&last, land)) {
            return 0;
        }
        let mut bytes = 0;
        for layer in 0..land.layers() {
            let changed = self.take(land, layer);
            for area in areas(&changed, self.room.squares[0] as usize) {
                bytes += self.send(queue, layer, area);
            }
        }
        bytes
    }

    /// Takes over the squares of a land's layer, and marks those that were not
    /// there, by their places in the texture.
    fn take(&mut self, land: &CoverLand, layer: u32) -> Vec<bool> {
        let [across, down] = land.squares_across();
        let [columns, rows] = self.room.squares;
        let [left, top] = self.room.place(land).map(|side| side / LIGHT_SQUARE);
        let count = (across * down) as usize;
        let squares = &land.squares()[layer as usize * count..][..count];
        let mut changed = vec![false; (columns * rows) as usize];
        let kept = &mut self.squares[layer as usize * changed.len()..][..changed.len()];
        let places = (0..down).flat_map(|y| (0..across).map(move |x| [x, y]));
        for ([x, y], square) in places.zip(squares) {
            let place = (((top + y) % rows) * columns + (left + x) % columns) as usize;
            let same = match (&kept[place], square) {
                (Some(kept), Some(square)) => kept.shared(square),
                (kept, square) => kept.is_none() && square.is_none(),
            };
            if !same {
                kept[place].clone_from(square);
                changed[place] = true;
            }
        }
        changed
    }

    /// Writes an area of a layer as it was taken over.
    fn send(&mut self, queue: &wgpu::Queue, layer: u32, [from, to]: [[usize; 2]; 2]) -> u64 {
        let [columns, rows] = self.room.squares.map(|side| side as usize);
        let [across, down] = [0, 1].map(|axis| (to[axis] - from[axis]) * SIDE);
        self.tiles.clear();
        self.tiles.resize(across * down, [0; 4]);
        for (row, column) in
            (from[1]..to[1]).flat_map(|row| (from[0]..to[0]).map(move |column| (row, column)))
        {
            let Some(square) = &self.squares[(layer as usize * rows + row) * columns + column]
            else {
                continue;
            };
            let [left, top] = [(column - from[0]) * SIDE, (row - from[1]) * SIDE];
            for (line, tiles) in square.tiles().chunks_exact(SIDE).enumerate() {
                let into = &mut self.tiles[(top + line) * across + left..][..SIDE];
                for (into, tile) in into.iter_mut().zip(tiles) {
                    *into = packed(tile);
                }
            }
        }
        #[allow(clippy::cast_possible_truncation)] // Of a texture's few thousand texels.
        let texels = |tiles: usize| tiles as u32;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: texels(from[0] * SIDE),
                    y: texels(from[1] * SIDE),
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&self.tiles),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(texels(across) * 16),
                rows_per_image: Some(texels(down)),
            },
            wgpu::Extent3d {
                width: texels(across),
                height: texels(down),
                depth_or_array_layers: 1,
            },
        );
        std::mem::size_of_val(self.tiles.as_slice()) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn land(size: [u32; 2], layers: u32, place: [i64; 2]) -> CoverLand {
        let across = |axis: usize| {
            let first = place[axis].rem_euclid(4) + i64::from(size[axis]);
            u32::try_from(first).unwrap().div_ceil(4)
        };
        let squares = vec![None; (across(0) * across(1) * layers) as usize];
        CoverLand::from_squares(size, layers, place, squares).unwrap()
    }

    #[test]
    fn textures_are_always_arrays() {
        for layers in 1..=MAXIMUM_COVER_LAYERS {
            for size in [[1, 1], [9, 9], [5, 2]] {
                let extent = Room::of(&land(size, layers, [0; 2])).size();
                let depth = extent.depth_or_array_layers;
                assert!(depth > 1 && depth <= 256);
                assert!(extent.width != extent.height || !depth.is_multiple_of(6));
            }
        }
    }

    #[test]
    fn a_texture_stays_while_a_view_moves_and_goes_when_it_is_far_too_large() {
        let room = Room::of(&land([60, 40], 8, [-7, 3]));
        for at in -90..90 {
            assert!(room.fits(&land([60, 40], 8, [at, -at])));
        }
        assert!(!room.fits(&land([80, 40], 8, [0; 2])));
        assert!(!room.fits(&land([60, 40], 11, [0; 2])));
        assert!(!room.fits(&land([20, 20], 4, [0; 2])));
    }
}
