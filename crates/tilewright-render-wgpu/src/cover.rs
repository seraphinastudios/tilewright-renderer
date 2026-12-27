// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What quads with cover draw with besides others.

use crate::{Inputs, LightVertex, Vertex, light::LightTexture, relief};
use std::{
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use tilewright_render_resources::{COVER_PATTERN_SIDE, cover_pattern, cover_tones};
use tilewright_scene::{
    COVER_AREAS, CoverAmount, CoverJoints, CoverLand, CoverTile, MAXIMUM_COVER_KINDS, Quad,
    QuadLight, SceneBundle, SceneCover, TextureRect,
};

/// Follows the shared shader and the relief's in one module.
pub const SHADER: &str = concat!(
    include_str!("shader.wgsl"),
    include_str!("relief.wgsl"),
    include_str!("cover.wgsl")
);

/// What a quad is to the pipelines for cover.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Lies {
    /// They cannot draw it.
    Never,
    /// Nothing lies on it, but they draw it as the others do.
    Nothing,
    /// Something can lie on it.
    Kind,
}

impl Lies {
    fn on(quad: &Quad) -> Self {
        if quad.glow.is_some() || quad.spot || quad.water.is_some() || quad.line.is_some() {
            Self::Never
        } else if quad.light.is_some_and(|light| light.cover.kind().is_some()) {
            Self::Kind
        } else {
            Self::Nothing
        }
    }
}

/// What lies on a quad, for the frame that draws it.
pub struct CoveredQuad {
    lies: Lies,
    /// Where its rows are, if it needs any.
    rows: Option<RowsPlace>,
    /// Its art and rows, if something can lie on it.
    binding: Option<wgpu::BindGroup>,
}

impl CoveredQuad {
    /// In a scene where nothing lies.
    pub fn bare(quad: &Quad) -> Self {
        let lies = match Lies::on(quad) {
            Lies::Kind => Lies::Nothing,
            other => other,
        };
        Self {
            lies,
            rows: None,
            binding: None,
        }
    }

    pub fn new(
        device: &wgpu::Device,
        passes: &CoverPasses,
        cover: &SceneCover,
        (art, view): (&CoveredArt, &wgpu::TextureView),
        (quad, frame): (&Quad, TextureRect),
    ) -> Self {
        let lies = Lies::on(quad);
        if lies != Lies::Kind {
            return Self::bare(quad);
        }
        let rows = needs_rows(cover, quad).then(|| art.place(frame)).flatten();
        let sheet = rows.map(|rows| rows.sheet);
        Self {
            lies,
            rows,
            binding: Some(art.binding(device, passes, view, sheet)),
        }
    }

    #[allow(clippy::cast_precision_loss)] // Within a texture.
    pub fn rows_origin(&self) -> [f32; 2] {
        let origin = self.rows.map_or([0; 2], |rows| rows.origin);
        origin.map(|at| at as f32)
    }
}

/// A scene's cover, if anything lies in it. A game may keep its land all year, so
/// one whose amounts are all 0 draws as if it had none.
pub fn lying(scene: &SceneBundle) -> Option<&SceneCover> {
    let cover = scene.cover()?;
    let some = |amount: &CoverAmount| amount.least > 0 || amount.most > 0;
    let mut quads = scene.quads().iter();
    (cover.amounts.iter().any(some) && quads.any(|quad| Lies::on(quad) == Lies::Kind))
        .then_some(cover.as_ref())
}

/// What the pipelines read that a scene needs for quads with cover: those
/// without a relief map, and those with one. They are made as soon as a scene has
/// cover, so that the first of it to lie needs none.
pub fn inputs(scene: &SceneBundle) -> [Option<Inputs>; 2] {
    let relief = scene.cover().is_some() && relief::has_relief(scene);
    [
        scene.cover().map(|_| Inputs::Cover),
        relief.then_some(Inputs::CoverRelief),
    ]
}

/// How the quads of one draw call are drawn. If something can lie on one, all
/// draw with its pipeline, so that a wall and its top need no two calls.
pub struct Batch<'a> {
    /// Whether that pipeline can draw all of them.
    can: bool,
    sheet: Option<usize>,
    binding: Option<&'a wgpu::BindGroup>,
}

impl<'a> Batch<'a> {
    pub fn new(first: &'a CoveredQuad) -> Self {
        Self {
            can: first.lies != Lies::Never,
            sheet: first.rows.map(|rows| rows.sheet),
            binding: first.binding.as_ref(),
        }
    }

    /// Takes in one more quad of the same art, or says that it needs a call of
    /// its own.
    pub fn take(&mut self, next: &'a CoveredQuad) -> bool {
        if next.lies == Lies::Never {
            if self.binding.is_some() {
                return false;
            }
            self.can = false;
            return true;
        }
        if next.lies == Lies::Nothing {
            return true;
        }
        let sheet = next.rows.map(|rows| rows.sheet);
        if !self.can || (self.sheet.is_some() && sheet.is_some() && self.sheet != sheet) {
            return false;
        }
        if self.binding.is_none() || (self.sheet.is_none() && sheet.is_some()) {
            self.binding = next.binding.as_ref();
        }
        self.sheet = self.sheet.or(sheet);
        true
    }

    /// What the art is bound as if something can lie on any of them.
    pub const fn binding(&self) -> Option<&'a wgpu::BindGroup> {
        self.binding
    }
}

/// Whether a quad needs the rows of its frame.
pub fn needs_rows(cover: &SceneCover, quad: &Quad) -> bool {
    quad.light
        .and_then(|light| cover.kind_of(&light))
        .is_some_and(|kind| kind.joints == CoverJoints::Rows)
}

/// A quad's cover for the high bytes of [`LightVertex::layer`]: the land's layer,
/// and then its kind and 1 in bits 0 to 3, its way in 4 and 5 and what
/// [`tilewright_scene::QuadCover::back`] says in 6 and 7. All 0 without a kind.
pub fn packed(light: &QuadLight) -> [u16; 2] {
    let cover = light.cover;
    let Some(kind) = cover.kind() else {
        return [0; 2];
    };
    let [x, y] = cover.back();
    let own = (u16::from(kind) + 1) | (cover.way() as u16) << 4 | x << 6 | y << 7;
    [u16::from(cover.layer()) << 8, own << 8]
}

const ROWS_OFFSET: wgpu::BufferAddress =
    std::mem::offset_of!(Vertex, glow_radius) as wgpu::BufferAddress;

/// Where a quad's rows lie takes the place of its glow, which it has none of.
const fn with_rows<const COUNT: usize>(shader_location: u32) -> [wgpu::VertexAttribute; COUNT] {
    let rows = wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Float32x2,
        offset: ROWS_OFFSET,
        shader_location,
    };
    let mut attributes = [rows; COUNT];
    let mut index = 0;
    while index + 1 < COUNT {
        attributes[index] = relief::ATTRIBUTES[index];
        index += 1;
    }
    attributes
}

const ATTRIBUTES: [wgpu::VertexAttribute; 9] = with_rows(11);
const RELIEF_ATTRIBUTES: [wgpu::VertexAttribute; 9] = with_rows(15);

/// The vertex buffers of the pipelines for quads with cover, with a relief map
/// or without.
pub fn layouts(relief: bool) -> Vec<Option<wgpu::VertexBufferLayout<'static>>> {
    let [_, light, ways] = relief::layouts();
    let quads = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: if relief {
            &RELIEF_ATTRIBUTES
        } else {
            &ATTRIBUTES
        },
    };
    let layouts = [quads, light, ways].map(Some);
    layouts[..if relief { 3 } else { 2 }].to_vec()
}

const _: () = assert!(std::mem::size_of::<LightVertex>() == 24);

/// What of a scene's cover is in the uniform buffer: the amounts, the view and
/// the kinds, as `Cover` in the shader has them.
type Told = [[u32; 4]; 2 + MAXIMUM_COVER_KINDS];

const fn word(bytes: [u8; 4]) -> u32 {
    u32::from_le_bytes(bytes)
}

fn told(cover: &SceneCover) -> Told {
    const { assert!(COVER_AREAS == 8) };
    let mut told = [[0; 4]; 2 + MAXIMUM_COVER_KINDS];
    let amount = |area: usize| cover.amounts[area];
    told[0] = std::array::from_fn(|pair| {
        let [one, other] = [amount(pair * 2), amount(pair * 2 + 1)];
        word([one.least, one.most, other.least, other.most])
    });
    // The pattern repeats after 512 squares, which are twice as many pixels as
    // this has 256ths of one. So numbers stay small, and never go below 0.
    let whole = i64::from(cover.cell) * 2;
    let [x, y] = cover
        .corner
        .map(|at| u32::try_from(i64::from(at).rem_euclid(whole)).unwrap_or(0));
    told[1] = [x, y, cover.cell, 0];
    for (told, kind) in told[2..].iter_mut().zip(&cover.kinds) {
        let [rim, body, deep] = cover_tones(kind, &cover.look);
        let tone = |[red, green, blue]: [u8; 3], high| word([red, green, blue, high]);
        *told = [
            word([
                kind.holds,
                kind.patch_share,
                kind.joint_share,
                kind.grain_share,
            ]),
            tone(rim, kind.soft),
            tone(
                body,
                match kind.joints {
                    CoverJoints::None => 0,
                    CoverJoints::Dark => 1,
                    CoverJoints::Rows => 2,
                },
            ),
            tone(deep, 0),
        ];
    }
    told
}

/// A tile as the shader reads it.
fn packed_tile(tile: &CoverTile) -> [u32; 4] {
    let [one, other] = tile.areas;
    [
        word(tile.second),
        word(tile.place),
        word(tile.open),
        word([one, other, 0, 0]),
    ]
}

/// The texture for land of this size.
///
/// On WebGL2, wgpu makes a texture of one layer no array, and every square one
/// whose layers are a multiple of 6 a cube map. Both get a spare layer that
/// nothing reads. The most layers there may be, 256, need none.
fn land_size([width, height]: [u32; 2], layers: u32) -> wgpu::Extent3d {
    let spare = layers == 1 || width == height && layers.is_multiple_of(6);
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: layers + u32::from(spare),
    }
}

struct Land {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// What is in it.
    from: Arc<CoverLand>,
}

/// What a scene's quads with cover draw with, whatever their art.
pub struct CoverPasses {
    /// The art and the rows of its frames.
    pub art_layout: wgpu::BindGroupLayout,
    /// The light and where what lies.
    pub light_layout: wgpu::BindGroupLayout,
    pattern: wgpu::TextureView,
    /// Rows for art without any.
    no_rows: wgpu::TextureView,
    uniform: wgpu::Buffer,
    told: Option<Told>,
    land: Option<Land>,
    /// The binding for the light texture it was made with.
    binding: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    /// Bytes written and not told yet.
    uploaded: u64,
}

fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

const fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn create_texture(
    device: &wgpu::Device,
    label: &str,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Writes a part of a texture whose texels have `bytes` bytes each.
fn write_texture(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    [x, y]: [u32; 2],
    size: wgpu::Extent3d,
    bytes: u32,
    contents: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        contents,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * bytes),
            rows_per_image: Some(size.height),
        },
        size,
    );
}

const fn flat(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

impl CoverPasses {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        use wgpu::{TextureSampleType as Sample, TextureViewDimension as Shape};
        let pattern = create_texture(
            device,
            "Tilewright cover pattern",
            flat(COVER_PATTERN_SIDE, COVER_PATTERN_SIDE),
            wgpu::TextureFormat::Rg8Uint,
        );
        let texels = cover_pattern().as_flattened();
        write_texture(queue, &pattern, [0; 2], pattern.size(), 2, texels);
        // A new texture is all 0.
        let no_rows = create_texture(
            device,
            "Tilewright cover without rows",
            flat(1, 1),
            wgpu::TextureFormat::R8Uint,
        );
        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            art_layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Tilewright covered art layout"),
                entries: &[
                    texture_entry(0, Sample::Float { filterable: true }, Shape::D2),
                    texture_entry(2, Sample::Uint, Shape::D2),
                ],
            }),
            light_layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Tilewright light and cover layout"),
                entries: &[
                    texture_entry(0, Sample::Uint, Shape::D2Array),
                    uniform_entry(1),
                    texture_entry(2, Sample::Uint, Shape::D2Array),
                    texture_entry(3, Sample::Uint, Shape::D2),
                    uniform_entry(4),
                ],
            }),
            pattern: view(&pattern),
            no_rows: view(&no_rows),
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Tilewright cover"),
                size: std::mem::size_of::<Told>() as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            told: None,
            land: None,
            binding: None,
            uploaded: texels.len() as u64,
        }
    }

    /// Writes what of a scene's cover is not there yet. Returns its binding with
    /// the light, and how many bytes that took.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        cover: &SceneCover,
        light: &LightTexture,
    ) -> (wgpu::BindGroup, u64) {
        self.write_told(queue, cover);
        self.write_land(device, queue, &cover.land);
        let binding = self.binding(device, light);
        (binding, self.take_uploaded())
    }

    /// Bytes written since this was last asked, such as the pattern's.
    pub fn take_uploaded(&mut self) -> u64 {
        std::mem::take(&mut self.uploaded)
    }

    fn write_told(&mut self, queue: &wgpu::Queue, cover: &SceneCover) {
        let told = told(cover);
        let last = self.told.replace(told);
        // The amounts, the view and the kinds change at their own times.
        let mut from = 0;
        for end in [1, 2, told.len()] {
            let rows = &told[from..end];
            if last.is_none_or(|last| last[from..end] != *rows) {
                let bytes: &[u8] = bytemuck::cast_slice(rows);
                queue.write_buffer(&self.uniform, from as u64 * 16, bytes);
                self.uploaded += bytes.len() as u64;
            }
            from = end;
        }
    }

    fn write_land(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, land: &Arc<CoverLand>) {
        if self
            .land
            .as_ref()
            .is_some_and(|kept| Arc::ptr_eq(&kept.from, land))
        {
            return;
        }
        let size = land_size(land.size(), land.layers());
        let kept = self.land.take().filter(|kept| kept.texture.size() == size);
        let (texture, view) = if let Some(kept) = kept {
            (kept.texture, kept.view)
        } else {
            self.binding = None;
            let texture = create_texture(
                device,
                "Tilewright cover land",
                size,
                wgpu::TextureFormat::Rgba32Uint,
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..wgpu::TextureViewDescriptor::default()
            });
            (texture, view)
        };
        let tiles: Vec<[u32; 4]> = land.tiles().iter().map(packed_tile).collect();
        let bytes: &[u8] = bytemuck::cast_slice(&tiles);
        let written = wgpu::Extent3d {
            depth_or_array_layers: land.layers(),
            ..size
        };
        write_texture(queue, &texture, [0; 2], written, 16, bytes);
        self.uploaded += bytes.len() as u64;
        self.land = Some(Land {
            texture,
            view,
            from: Arc::clone(land),
        });
    }

    fn binding(&mut self, device: &wgpu::Device, light: &LightTexture) -> wgpu::BindGroup {
        let (view, place) = light.parts();
        if let Some((of, binding)) = &self.binding
            && of == view
        {
            return binding.clone();
        }
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        // `write_land` always leaves one.
        let land = self.land.as_ref().map_or(view, |land| &land.view);
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Tilewright light and cover binding"),
            layout: &self.light_layout,
            entries: &[
                texture(0, view),
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: place.as_entire_binding(),
                },
                texture(2, land),
                texture(3, &self.pattern),
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.uniform.as_entire_binding(),
                },
            ],
        });
        self.binding = Some((view.clone(), binding.clone()));
        binding
    }

    fn art_binding(
        &self,
        device: &wgpu::Device,
        art: &wgpu::TextureView,
        rows: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let entry = |(binding, view)| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Tilewright covered art binding"),
            layout: &self.art_layout,
            entries: &[(0, art), (2, rows)].map(entry),
        })
    }
}

/// Where the rows of a frame lie: on which sheet of its art, and at which texel.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowsPlace {
    pub sheet: usize,
    pub origin: [u32; 2],
}

/// Rows of the frames of one texture, packed on sheets, each with a binding that
/// holds the art as well. Nothing on them ever moves.
#[derive(Default)]
pub struct CoveredArt {
    places: HashMap<TextureRect, RowsPlace>,
    sheets: Vec<Sheet>,
    /// The binding for quads without rows, while there is no sheet.
    bare: OnceLock<wgpu::BindGroup>,
    bytes: u64,
}

struct Sheet {
    shelves: Shelves,
    texture: wgpu::Texture,
    binding: wgpu::BindGroup,
}

/// Rectangles side by side on shelves, one above the other.
#[derive(Clone, Copy, Debug)]
struct Shelves {
    size: [u32; 2],
    /// Where the next goes, and the end of its shelf.
    next: [u32; 2],
    end: u32,
}

impl Shelves {
    fn put(&mut self, [width, height]: [u32; 2]) -> Option<[u32; 2]> {
        let mut at = self.next;
        if at[0] + width > self.size[0] {
            at = [0, self.end];
        }
        if at[0] + width > self.size[0] || at[1] + height > self.size[1] {
            return None;
        }
        self.end = self.end.max(at[1] + height);
        self.next = [at[0] + width, at[1]];
        Some(at)
    }
}

/// A sheet this much larger than its first frame leaves room for others.
const SHEET_SIDE: u32 = 256;

impl CoveredArt {
    /// Bytes of all rows here.
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn place(&self, frame: TextureRect) -> Option<RowsPlace> {
        self.places.get(&frame).copied()
    }

    /// The binding with a sheet of rows, or for quads that need none.
    pub fn binding(
        &self,
        device: &wgpu::Device,
        passes: &CoverPasses,
        art: &wgpu::TextureView,
        sheet: Option<usize>,
    ) -> wgpu::BindGroup {
        if let Some(sheet) = self.sheets.get(sheet.unwrap_or(0)) {
            return sheet.binding.clone();
        }
        self.bare
            .get_or_init(|| passes.art_binding(device, art, &passes.no_rows))
            .clone()
    }

    /// Adds the rows of a frame, which lies in a texture no larger than `limit`.
    pub fn add(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        passes: &CoverPasses,
        art: &wgpu::TextureView,
        (frame, rows): (TextureRect, &[u8]),
        limit: u32,
    ) {
        let size = [frame.width, frame.height];
        let last = self.sheets.last_mut();
        let origin = last.and_then(|sheet| sheet.shelves.put(size));
        let origin = origin.unwrap_or_else(|| {
            // Each sheet is larger than the last, so there are few of them.
            let sheets = u32::try_from(self.sheets.len()).unwrap_or(5).min(5);
            let most = (SHEET_SIDE << sheets).min(limit);
            let sides = size.map(|own| own.max(most.min(own.saturating_mul(8))));
            let texture = create_texture(
                device,
                "Tilewright cover rows",
                flat(sides[0], sides[1]),
                wgpu::TextureFormat::R8Uint,
            );
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut shelves = Shelves {
                size: sides,
                next: [0; 2],
                end: 0,
            };
            let origin = shelves.put(size).unwrap_or_default();
            self.sheets.push(Sheet {
                shelves,
                texture,
                binding: passes.art_binding(device, art, &view),
            });
            origin
        });
        let sheet = self.sheets.len() - 1;
        let texture = &self.sheets[sheet].texture;
        write_texture(queue, texture, origin, flat(size[0], size[1]), 1, rows);
        self.places.insert(frame, RowsPlace { sheet, origin });
        self.bytes += rows.len() as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::{CoveredArt, Shelves, land_size};
    use crate::WgpuRenderer;
    use std::sync::Arc;
    use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        CoverView, FakeResourceProvider, ReferenceRenderer, contact_world_scene, cover_provider,
        cover_world_scene, digest_of, lit_show_through_world_scene, lit_water_world_scene,
        lit_world_scene, offscreen_target, sky_world_scene, texture_envelope, with_cover,
        with_quads, world_provider,
    };
    use tilewright_scene::{
        COVER_AREAS, CoverAmount, CoverJoints, CoverKind, CoverLand, CoverLook, CoverTile,
        CoverWay, EdgeLine, LightField, MAXIMUM_COVER_LAYERS, Quad, QuadCover, QuadLight,
        QuadRelief, ResourceId, Reveal, Sampling, SceneBundle, SceneCover, SceneLimits,
        SceneTables, TextureRect,
    };

    type Resources = Arc<FakeResourceProvider>;

    const HALF: CoverAmount = CoverAmount {
        least: 60,
        most: 150,
    };
    const BARE: CoverAmount = CoverAmount { least: 0, most: 0 };

    /// Numbers that look like chance, the same ones in every run.
    struct Chance(u64);

    impl Chance {
        fn below(&mut self, end: u32) -> u32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            u32::try_from((self.0 >> 33) % u64::from(end)).unwrap()
        }

        fn byte(&mut self) -> u8 {
            u8::try_from(self.below(256)).unwrap()
        }

        fn four(&mut self) -> [u8; 4] {
            [0; 4].map(|_| self.byte())
        }

        fn way(&mut self) -> CoverWay {
            [
                CoverWay::Round,
                CoverWay::Flat,
                CoverWay::Rising,
                CoverWay::Falling,
            ][self.below(4) as usize]
        }

        fn kind(&mut self) -> CoverKind {
            let joints =
                [CoverJoints::None, CoverJoints::Dark, CoverJoints::Rows][self.below(3) as usize];
            let patch_share = u8::try_from(self.below(100)).unwrap();
            let joint_share = if joints == CoverJoints::None {
                0
            } else {
                u8::try_from(self.below(79)).unwrap()
            };
            CoverKind {
                holds: 160 + self.byte() % 96,
                joints,
                patch_share,
                joint_share,
                grain_share: 178 - patch_share - joint_share,
                soft: self.byte() % 60,
                trodden: self.byte(),
            }
        }

        fn cover(&mut self, light: &LightField) -> SceneCover {
            let [width, height] = light.size();
            let tiles = (0..width * height * 3).map(|_| CoverTile {
                areas: [0; 2].map(|_| self.byte() % 8),
                second: self.four(),
                place: self.four(),
                open: self.four().map(|open| open | 128),
            });
            let tiles = tiles.collect();
            let mut signed = |end: u32| {
                i32::try_from(self.below(end * 2)).unwrap() - i32::try_from(end).unwrap()
            };
            let corner = [signed(1 << 22), signed(1 << 22)];
            SceneCover {
                land: Arc::new(CoverLand::new(width, height, 3, tiles).unwrap()),
                amounts: [0; COVER_AREAS].map(|_| CoverAmount {
                    least: self.byte(),
                    most: self.byte(),
                }),
                kinds: (0..15).map(|_| self.kind()).collect(),
                look: CoverLook::default(),
                corner,
                cell: 256 + self.below(1_000),
            }
        }

        /// The scene with land, kinds and amounts of chance, on whichever quads can
        /// have them.
        fn covered(&mut self, scene: &SceneBundle) -> SceneBundle {
            let cover = self.cover(scene.light().unwrap());
            let chance = std::cell::RefCell::new(self);
            with_cover(scene, cover, |quad| {
                let mut chance = chance.borrow_mut();
                let light = quad.light?;
                let bare = quad.water.is_some()
                    || quad.spot
                    || quad.line.is_some()
                    || quad.glow.is_some()
                    || quad.layer == tilewright_scene::Layer::Interface;
                if bare || chance.below(5) == 0 {
                    return Some(QuadCover::NONE);
                }
                let kind = u8::try_from(chance.below(15)).unwrap();
                let layer = u8::try_from(chance.below(3)).unwrap();
                let own = QuadCover::new(kind, layer, chance.way())?;
                let back = [0, 1].map(|axis| light.tiles[axis] > 0 && chance.below(3) == 0);
                Some(own.behind(back))
            })
            .unwrap()
        }
    }

    fn renderer(scene: &SceneBundle) -> Option<WgpuRenderer> {
        let viewport = scene.viewport();
        let renderer = WgpuRenderer::new(offscreen_target(viewport.width, viewport.height));
        if renderer.is_err() {
            eprintln!("skipping GPU comparison: no supported adapter");
        }
        renderer.ok()
    }

    fn draw(renderer: &mut impl Renderer, scene: &SceneBundle, from: &Resources) -> FrameOutput {
        let resources = from.clone();
        renderer.render(RenderRequest { scene, resources }).unwrap()
    }

    /// What a comparison with the reference found.
    #[derive(Debug, Default)]
    struct Found {
        pixels: usize,
        /// Those on which something lies in the reference.
        lie: usize,
        /// Those that the reference covers and the card does not, or the other way.
        other: usize,
        /// Those further off than the allowance among all others, and how far.
        far: usize,
        most: u8,
    }

    impl Found {
        fn add(&mut self, next: &Self) {
            self.pixels += next.pixels;
            self.lie += next.lie;
            self.other += next.other;
            self.far += next.far;
            self.most = self.most.max(next.most);
        }
    }

    /// Draws a scene on the card and with the reference, which must agree on the
    /// identity planes. What is covered shows by what changes with its colour.
    fn compare(
        scene: &SceneBundle,
        resources: &Resources,
        smooth: bool,
        allowance: u8,
    ) -> Option<Found> {
        let mut card = renderer(scene)?;
        assert_eq!(card.set_smooth_edges(smooth), smooth);
        let mut reference = ReferenceRenderer::new(card.target()).unwrap();
        reference.set_smooth_edges(smooth);
        let toned = |tone: [u8; 3]| {
            let cover = SceneCover {
                look: CoverLook {
                    rim: tone,
                    body: tone,
                    deep: tone,
                    pressed: tone,
                },
                ..scene.cover().unwrap().as_ref().clone()
            };
            with_cover(scene, cover, |_| None).unwrap()
        };
        let scenes = [scene.clone(), toned([255, 0, 0]), toned([0, 0, 255])];
        let cards = scenes
            .each_ref()
            .map(|scene| draw(&mut card, scene, resources));
        let truths = scenes
            .each_ref()
            .map(|scene| draw(&mut reference, scene, resources));
        assert!(cards[0].semantic_ids == truths[0].semantic_ids);
        assert!(cards[0].depth == truths[0].depth && cards[0].coverage == truths[0].coverage);
        let mut found = Found::default();
        for start in (0..cards[0].rgba8.len()).step_by(4) {
            let pixel =
                |frame: &FrameOutput| <[u8; 4]>::try_from(&frame.rgba8[start..][..4]).unwrap();
            // With smooth edges, in a part of the pixel.
            let red = |frames: &[FrameOutput; 3]| {
                let [one, other] = [&frames[1], &frames[2]].map(pixel);
                i32::from(one[0]) - i32::from(other[0])
            };
            let (card, truth) = (red(&cards), red(&truths));
            found.pixels += 1;
            found.lie += usize::from(truth != 0);
            if (card - truth).abs() > i32::from(allowance) * 2 {
                found.other += 1;
                continue;
            }
            let [card, truth] = [&cards[0], &truths[0]].map(pixel);
            let off = card
                .iter()
                .zip(truth)
                .map(|(one, other)| one.abs_diff(other));
            let off = off.max().unwrap();
            found.far += usize::from(off > allowance);
            found.most = found.most.max(off);
        }
        Some(found)
    }

    /// The village from a camera on whole pixels, as the pattern needs it.
    fn village(zoom: f32, step: u32, amounts: [CoverAmount; 2]) -> SceneBundle {
        let part = |salt: u32| f64::from((step * salt + 7) % 101) / 101.0;
        let [x, y] = [4.0 + 9.0 * part(37), 3.0 + 8.0 * part(59)];
        let pixel = f64::from(zoom);
        let across = ((x - y) * 24.0 * pixel).round() / pixel / 24.0;
        let down = ((x + y) * 12.0 * pixel).round() / pixel / 12.0;
        let view = CoverView {
            center: [f64::midpoint(across, down), f64::midpoint(down, -across)],
            zoom,
            night: step % 3 == 0,
            ..CoverView::new(480, 320, Some(amounts))
        };
        cover_world_scene(&view).unwrap()
    }

    #[test]
    fn the_village_matches_the_reference_at_every_zoom() {
        let resources = cover_provider().unwrap();
        for zoom in [1.0, 1.5, 2.0, 3.0] {
            for smooth in [false, true] {
                let mut all = Found::default();
                for (step, amounts) in [
                    (0, [CoverView::THIN, HALF]),
                    (1, [HALF, CoverView::CLOSED]),
                    (2, [CoverView::THIN, BARE]),
                    (3, [CoverView::CLOSED; 2]),
                ] {
                    let scene = village(zoom, step, amounts);
                    let Some(found) = compare(&scene, &resources, smooth, 1) else {
                        return;
                    };
                    all.add(&found);
                }
                eprintln!("zoom {zoom} smooth {smooth}: {all:?}");
                assert!(all.lie > 100_000, "{all:?}");
                assert_eq!(
                    (all.other, all.far),
                    (0, 0),
                    "zoom {zoom} {smooth}: {all:?}"
                );
            }
        }
    }

    /// Every kind of world with land and kinds of chance: water and spots beside
    /// what lies, people behind roofs, floors that fade, quads that take the light
    /// of another tile, and all once more with relief.
    #[test]
    fn worlds_of_chance_match_the_reference() {
        let resources = world_provider().unwrap();
        let side = 128_u32;
        let heights: Vec<_> = (0..side * side)
            .map(|index| f32::from(u8::try_from(index * 37 % 101 / 25).unwrap()))
            .collect();
        let look = tilewright_render_resources::HeightRelief::default();
        let map = tilewright_render_resources::relief_from_heights(&heights, side, side, look);
        let map = map.unwrap().envelope();
        let relief = QuadRelief {
            resource_id: ResourceId(900),
            resource_revision: 1,
            resource_digest: digest_of(&map),
            origin: [3, 5],
            ways: [[
                [-2.0, 1.0, 1.0, 1.0],
                [0.0, 1.0, 0.5, 0.5],
                [0.0, 0.0, 1.0, 2.0],
            ]; 4],
        };
        resources.insert(ResourceId(900), 1, map).unwrap();
        let mut chance = Chance(7);
        for (name, scene) in [
            ("lit", lit_world_scene(224, 160)),
            ("through", lit_show_through_world_scene(224, 160)),
            ("water", lit_water_world_scene(224, 160)),
            ("contact", contact_world_scene(224, 160)),
            ("sky", sky_world_scene(256, 192)),
        ] {
            let scene = scene.unwrap();
            let bent = SceneBundle::from_tables(
                1,
                scene.clock_millis(),
                scene.viewport(),
                scene.clear_color(),
                SceneTables {
                    light: scene.light().cloned(),
                    reliefs: vec![relief],
                    lines: scene.lines().to_vec(),
                    cover: None,
                },
                scene.quads().iter().zip(0..).map(|(quad, index)| {
                    let plain = quad.glow.is_none() && !quad.spot && quad.water.is_none();
                    Quad {
                        relief: (plain && index % 3 != 0).then_some(0),
                        ..*quad
                    }
                }),
                SceneLimits::default(),
            );
            for (scene, bent) in [(scene, false), (bent.unwrap(), true)] {
                for sampling in [Sampling::Nearest, Sampling::Linear] {
                    let mut all = Found::default();
                    for step in 0..4 {
                        let scene = with_quads(&scene, |quad| Quad { sampling, ..quad }).unwrap();
                        let scene = chance.covered(&scene);
                        let allowance = 1 + u8::from(sampling == Sampling::Linear);
                        let found = compare(&scene, &resources, step % 2 == 1, allowance);
                        let Some(found) = found else {
                            return;
                        };
                        all.add(&found);
                    }
                    eprintln!("{name} bent {bent} {sampling:?}: {all:?}");
                    assert!(all.lie > 1_000, "{name} {bent}: {all:?}");
                    assert_eq!(
                        (all.other, all.far),
                        (0, 0),
                        "{name} {bent} {sampling:?} {all:?}"
                    );
                }
            }
        }
    }
}
