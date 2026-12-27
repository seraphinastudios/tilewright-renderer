// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The light field on the GPU, of which only the squares that changed are
//! written.

use std::sync::Arc;
use tilewright_scene::{
    LIGHT_SQUARE, LightField, LightSquare, MAXIMUM_LIGHT_LEVELS, MAXIMUM_LIGHT_SAMPLES,
    MAXIMUM_LIGHT_SIDE,
};

/// Squares that may be written though they did not change, to spare one more
/// write: each costs about as much as sending some squares.
const SPARED: usize = 4;

/// How much a texture has room for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Room {
    /// Squares along each side. What lies past the last is at the first again.
    squares: [u32; 2],
    levels: u32,
    /// Samples along each side of a tile.
    steps: u32,
}

impl Room {
    /// Enough for a field and, unless that takes more than the largest field
    /// there may be, for what comes next to it, so that a camera that moves on
    /// does not need another texture.
    fn of(field: &LightField) -> Self {
        let (steps, squares) = (field.steps(), field.squares_across());
        let most = MAXIMUM_LIGHT_SIDE / (LIGHT_SQUARE * steps);
        let tight = Self {
            squares,
            levels: field.levels(),
            steps,
        };
        let spare = Self {
            squares: squares.map(|across| {
                if across + 2 > most {
                    across
                } else {
                    across + 2
                }
            }),
            levels: (field.levels() + field.levels() / 4).min(MAXIMUM_LIGHT_LEVELS),
            steps,
        };
        if spare.samples() > MAXIMUM_LIGHT_SAMPLES as u64 {
            tight
        } else {
            spare
        }
    }

    /// Tiles along each side before it begins again.
    fn tiles(self) -> [u32; 2] {
        self.squares.map(|side| side * LIGHT_SQUARE)
    }

    /// Samples along each side of the texture. Three samples a tile may leave no
    /// room for all of the last square. Only a field that begins with a square
    /// and ends before that has so many.
    fn sides(self) -> [u32; 2] {
        self.tiles()
            .map(|side| side.min(MAXIMUM_LIGHT_SIDE / self.steps) * self.steps)
    }

    /// The texture's size.
    ///
    /// On WebGL2, wgpu makes every square texture whose layers are a multiple of
    /// 6 a cube map, which the shader cannot read as an array. Such a one gets
    /// a spare layer that no light is put in or read from. Any other has at
    /// least two layers, so it is an array as it is. The most layers a field can
    /// have, 256, are not a multiple of 6, so a spare one never passes a
    /// device's limit.
    fn size(self) -> wgpu::Extent3d {
        let [width, height] = self.sides();
        let layers = self.levels * 2;
        let cube = width == height && layers.is_multiple_of(6);
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers + u32::from(cube),
        }
    }

    /// Samples on all levels.
    fn samples(self) -> u64 {
        let [width, height] = self.sides().map(u64::from);
        width * height * 2 * u64::from(self.levels)
    }

    /// Where a field's first tile lies.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Below the divisor.
    fn place(self, field: &LightField) -> [u32; 2] {
        let (place, tiles) = (field.place(), self.tiles());
        [0, 1].map(|axis| place[axis].rem_euclid(i64::from(tiles[axis])) as u32)
    }

    /// Whether a field can be put here, and does not leave most of it empty.
    fn fits(self, field: &LightField) -> bool {
        let (across, place) = (field.squares_across(), self.place(field));
        let whole = |axis: usize| self.sides()[axis] == self.tiles()[axis] * self.steps;
        self.steps == field.steps()
            && field.levels() <= self.levels
            && (0..2).all(|axis| {
                across[axis] <= self.squares[axis]
                    && (whole(axis)
                        || (place[axis] + field.size()[axis]) * self.steps <= self.sides()[axis])
            })
            && self.samples() <= 4 * Self::of(field).samples()
    }
}

/// A texture that holds the light of the last scene. Every square of the world
/// has its own place there, so what a new field shares with the last one stays
/// where it is.
pub struct LightTexture {
    room: Room,
    field: Option<Arc<LightField>>,
    /// What was written, by level and place: what is there, whichever fields it
    /// came with. `None` where all is 0, as in a new texture.
    squares: Vec<Option<LightSquare>>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Where the last field begins, for the shader.
    place: wgpu::Buffer,
    binding: wgpu::BindGroup,
    /// Room to put together what is written.
    samples: Vec<[u16; 4]>,
}

impl LightTexture {
    /// A dark texture with enough room for a field.
    pub fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, field: &LightField) -> Self {
        let room = Room::of(field);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Tilewright light field"),
            size: room.size(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..wgpu::TextureViewDescriptor::default()
        });
        let place = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Tilewright light field place"),
            size: std::mem::size_of::<[f32; 4]>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Tilewright light field binding"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: place.as_entire_binding(),
                },
            ],
        });
        let [across, down] = room.squares;
        Self {
            room,
            field: None,
            squares: vec![None; (across * down * room.levels) as usize],
            texture,
            view,
            place,
            binding,
            samples: Vec::new(),
        }
    }

    pub fn fits(&self, field: &LightField) -> bool {
        self.room.fits(field)
    }

    pub fn binding(&self) -> &wgpu::BindGroup {
        &self.binding
    }

    /// What [`Self::binding`] binds: the texture and where the field begins.
    pub const fn parts(&self) -> (&wgpu::TextureView, &wgpu::Buffer) {
        (&self.view, &self.place)
    }

    /// Writes what of a field that fits is not there yet, and returns how many
    /// bytes that took.
    #[allow(clippy::cast_precision_loss)] // Of a few thousand tiles.
    pub fn write(&mut self, queue: &wgpu::Queue, field: &Arc<LightField>) -> u64 {
        let last = self.field.replace(Arc::clone(field));
        if last.is_some_and(|last| Arc::ptr_eq(&last, field)) {
            return 0;
        }
        let ([x, y], [across, down]) = (self.room.place(field), self.room.tiles());
        let place = [x, y, across, down].map(|tiles| tiles as f32);
        queue.write_buffer(&self.place, 0, bytemuck::cast_slice(&place));
        let mut bytes = 0;
        for level in 0..field.levels() {
            let changed = self.take(field, level);
            for area in areas(&changed, self.room.squares[0] as usize) {
                bytes += self.send(queue, level, area);
            }
        }
        bytes
    }

    /// Takes over the squares of a field's level, and marks those that were not
    /// there, by their places in the texture.
    fn take(&mut self, field: &LightField, level: u32) -> Vec<bool> {
        let [across, down] = field.squares_across();
        let [columns, rows] = self.room.squares;
        let [left, top] = self.room.place(field).map(|side| side / LIGHT_SQUARE);
        let count = (across * down) as usize;
        let squares = &field.squares()[level as usize * count..][..count];
        let mut changed = vec![false; (columns * rows) as usize];
        let kept = &mut self.squares[level as usize * changed.len()..][..changed.len()];
        let places = (0..down).flat_map(|y| (0..across).map(move |x| [x, y]));
        for ([x, y], square) in places.zip(squares) {
            let place = (((top + y) % rows) * columns + (left + x) % columns) as usize;
            let same = match (&kept[place], square) {
                (Some(kept), Some(square)) => Arc::ptr_eq(kept, square),
                (kept, square) => kept.is_none() && square.is_none(),
            };
            if !same {
                kept[place].clone_from(square);
                changed[place] = true;
            }
        }
        changed
    }

    /// Writes an area of a level as it was taken over.
    fn send(&mut self, queue: &wgpu::Queue, level: u32, [from, to]: Area) -> u64 {
        let side = (LIGHT_SQUARE * self.room.steps) as usize;
        let [columns, rows] = self.room.squares.map(|side| side as usize);
        let [across, down] = [0, 1].map(|axis| (to[axis] - from[axis]) * side);
        self.samples.clear();
        self.samples.resize(2 * across * down, [0; 4]);
        for (row, column) in
            (from[1]..to[1]).flat_map(|row| (from[0]..to[0]).map(move |column| (row, column)))
        {
            let index = (level as usize * rows + row) * columns + column;
            let Some(square) = &self.squares[index] else {
                continue;
            };
            let [left, top] = [(column - from[0]) * side, (row - from[1]) * side];
            for (line, samples) in square.chunks_exact(side).enumerate() {
                let (plane, line) = (line / side, line % side);
                let first = (plane * down + top + line) * across + left;
                self.samples[first..first + side].copy_from_slice(samples);
            }
        }
        #[allow(clippy::cast_possible_truncation)] // Of a texture's few thousand texels.
        let texels = |samples: usize| samples as u32;
        let first = from.map(|squares| texels(squares * side));
        let sides = self.room.sides();
        let extent = wgpu::Extent3d {
            width: texels(across).min(sides[0] - first[0]),
            height: texels(down).min(sides[1] - first[1]),
            depth_or_array_layers: 2,
        };
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: first[0],
                    y: first[1],
                    z: level * 2,
                },
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&self.samples),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(texels(across) * 8),
                rows_per_image: Some(texels(down)),
            },
            extent,
        );
        std::mem::size_of_val(self.samples.as_slice()) as u64
    }
}

/// The first square of a rectangle, and the one after its last, along x and y.
pub type Area = [[usize; 2]; 2];

/// Few rectangles that cover the marked squares of a level, given how many there
/// are in a row, and not many others.
pub fn areas(marked: &[bool], columns: usize) -> Vec<Area> {
    let count = |[from, to]: Area| (to[0] - from[0]) * (to[1] - from[1]);
    let mut areas: Vec<Area> = Vec::new();
    let mut add = |area: Area| {
        // The one it fits best with, if they leave few others between them.
        let joined = areas.iter_mut().map(|other| {
            let both = [
                [0, 1].map(|axis| other[0][axis].min(area[0][axis])),
                [0, 1].map(|axis| other[1][axis].max(area[1][axis])),
            ];
            let more = count(both).saturating_sub(count(*other) + count(area));
            (more, both, other)
        });
        match joined.min_by_key(|(more, ..)| *more) {
            Some((more, both, other)) if more <= SPARED => *other = both,
            _ => areas.push(area),
        }
    };
    for (row, marked) in marked.chunks_exact(columns).enumerate() {
        let mut column = 0;
        for run in marked.chunk_by(|one, next| one == next) {
            if run[0] {
                add([[column, row], [column + run.len(), row + 1]]);
            }
            column += run.len();
        }
    }
    areas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(size: [u32; 2], levels: u32, steps: u32, place: [i64; 2]) -> LightField {
        let dark = LightField::new(size[0], size[1], levels, steps, {
            vec![[0; 4]; (size[0] * size[1] * 2 * levels * steps * steps) as usize]
        });
        if place == [0; 2] {
            return dark.unwrap();
        }
        let across = [0, 1].map(|axis| {
            let first = u32::try_from(place[axis].rem_euclid(4)).unwrap();
            (first + size[axis]).div_ceil(4)
        });
        let count = (across[0] * across[1] * levels) as usize;
        LightField::from_squares(size, levels, steps, place, vec![None; count]).unwrap()
    }

    #[test]
    fn textures_are_never_cube_maps_and_fit_every_device() {
        let limits = wgpu::Limits::downlevel_webgl2_defaults();
        for levels in 1..=MAXIMUM_LIGHT_LEVELS {
            for (size, steps) in [([40, 40], 4), ([40, 24], 2), ([682, 1], 3), ([512, 8], 4)] {
                if size[0] * size[1] * 2 * levels * steps * steps > 1 << 22 {
                    continue;
                }
                let field = field(size, levels, steps, [0; 2]);
                let room = Room::of(&field);
                let texture = room.size();
                let layers = texture.depth_or_array_layers;
                assert!(texture.width != texture.height || !layers.is_multiple_of(6));
                assert!((levels * 2..=limits.max_texture_array_layers).contains(&layers));
                let sides = [texture.width, texture.height];
                for axis in 0..2 {
                    assert!(sides[axis] <= limits.max_texture_dimension_2d);
                    assert!(sides[axis] >= size[axis] * steps, "{texture:?}");
                }
                assert!(room.fits(&field));
            }
        }
    }

    #[test]
    fn a_texture_stays_while_a_view_moves_and_goes_when_it_is_far_too_large() {
        let room = Room::of(&field([76, 80], 5, 4, [100, -100]));
        for x in 0..200 {
            for size in [[76, 80], [80, 84], [84, 80]] {
                assert!(room.fits(&field(size, 5, 4, [x * 4, x * -8])));
            }
        }
        assert!(!room.fits(&field([92, 80], 5, 4, [0; 2])));
        // Its tiles do not begin with a square, so they lie on one more.
        assert!(room.fits(&field([84, 80], 5, 4, [0; 2])));
        assert!(!room.fits(&field([84, 80], 5, 4, [1, 0])));
        assert!(!room.fits(&field([76, 80], 7, 4, [0; 2])));
        assert!(!room.fits(&field([76, 80], 5, 3, [0; 2])));
        assert!(!room.fits(&field([20, 20], 5, 4, [0; 2])));
        // The largest field gets no more than it needs.
        let room = Room::of(&field([128, 128], 8, 4, [0; 2]));
        assert_eq!(room.samples(), MAXIMUM_LIGHT_SAMPLES as u64);
        // One that has no room for all of its last square has no other side.
        let room = Room::of(&field([682, 4], 1, 3, [0; 2]));
        assert_eq!(room.sides()[0], 2_046);
        assert!(room.fits(&field([680, 4], 1, 3, [684, 0])));
        assert!(!room.fits(&field([680, 4], 1, 3, [4, 0])));
    }

    #[test]
    fn areas_cover_what_is_marked_and_little_else() {
        let mut bits = 7_u64;
        for one_in in [1, 2, 5, 30] {
            for columns in [1, 7, 21] {
                let marked: Vec<bool> = (0..columns * 9)
                    .map(|_| {
                        bits ^= bits << 13;
                        bits ^= bits >> 7;
                        bits ^= bits << 17;
                        bits.is_multiple_of(one_in)
                    })
                    .collect();
                let areas = areas(&marked, columns);
                let mut covered = vec![false; marked.len()];
                for [from, to] in &areas {
                    assert!(from[0] < to[0] && to[0] <= columns && from[1] < to[1] && to[1] <= 9);
                    for row in from[1]..to[1] {
                        covered[row * columns..][from[0]..to[0]].fill(true);
                    }
                }
                assert!(
                    marked
                        .iter()
                        .zip(&covered)
                        .all(|(marked, covered)| covered >= marked)
                );
                let count = |marks: &[bool]| marks.iter().filter(|mark| **mark).count();
                // Each run of a row joins one area, with a few others at most.
                assert!(count(&covered) <= count(&marked) * (1 + SPARED));
                assert!(areas.len() <= count(&marked));
                if one_in == 1 {
                    assert_eq!(areas, [[[0, 0], [columns, 9]]]);
                }
            }
        }
        assert!(areas(&[false; 12], 4).is_empty());
    }
}
