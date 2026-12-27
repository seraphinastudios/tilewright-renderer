// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What quads with cover draw with besides others.

use crate::{Inputs, Vertex, land::LandTexture, light::LightTexture, relief};
use std::{
    cmp::Reverse,
    collections::HashMap,
    sync::{Arc, OnceLock},
};
use tilewright_render_resources::{COVER_PATTERN_SIDE, cover_pattern, cover_tones};
use tilewright_scene::{
    COVER_AREAS, CoverAmount, CoverJoints, CoverLand, MAXIMUM_COVER_KINDS, Quad, QuadLight,
    SceneBundle, SceneCover, TextureRect,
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
    /// Its art and rows for these pipelines, if anything lies in the scene.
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
        if lies == Lies::Never {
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
    /// Whether something can lie on any of them.
    lies: bool,
    sheet: Option<usize>,
    binding: Option<&'a wgpu::BindGroup>,
}

impl<'a> Batch<'a> {
    pub fn new(first: &'a CoveredQuad) -> Self {
        Self {
            can: first.lies != Lies::Never,
            lies: first.lies == Lies::Kind,
            sheet: first.rows.map(|rows| rows.sheet),
            binding: first.binding.as_ref(),
        }
    }

    /// Takes in one more quad of the same art, or says that it needs a call of
    /// its own.
    pub fn take(&mut self, next: &'a CoveredQuad) -> bool {
        if next.lies == Lies::Never {
            if self.lies {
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
        if !self.lies || (self.sheet.is_none() && sheet.is_some()) {
            self.binding = next.binding.as_ref();
        }
        self.lies = true;
        self.sheet = self.sheet.or(sheet);
        true
    }

    /// Whether something can lie on any of them.
    pub const fn lies(&self) -> bool {
        self.lies
    }

    /// What the art is bound as for the pipelines for cover, if they draw them:
    /// where something can lie, or `between` two calls where it can. To change
    /// the pipeline and the light's binding twice costs more than the longer
    /// shader does on one call.
    pub fn binding(&self, between: bool) -> Option<&'a wgpu::BindGroup> {
        self.binding.filter(|_| self.lies || between && self.can)
    }
}

/// Whether a quad needs the rows of its frame.
pub fn needs_rows(cover: &SceneCover, quad: &Quad) -> bool {
    quad.light
        .and_then(|light| cover.kind_of(&light))
        .is_some_and(|kind| kind.joints == CoverJoints::Rows)
}

/// A quad's cover for the high bytes of [`crate::LightVertex::layer`]: the land's layer,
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

/// What of a scene's cover is in the uniform buffer: the amounts, the view, where
/// the land lies in its texture and the kinds, as `Cover` in the shader has them.
type Told = [[u32; 4]; 3 + MAXIMUM_COVER_KINDS];

const fn word(bytes: [u8; 4]) -> u32 {
    u32::from_le_bytes(bytes)
}

fn told(cover: &SceneCover, place: [u32; 4]) -> Told {
    const { assert!(COVER_AREAS == 8) };
    let mut told = [[0; 4]; 3 + MAXIMUM_COVER_KINDS];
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
    told[2] = place;
    for (told, kind) in told[3..].iter_mut().zip(&cover.kinds) {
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
    land: Option<LandTexture>,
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
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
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
        let place = self.write_land(device, queue, &cover.land);
        self.write_told(queue, &told(cover, place));
        let binding = self.binding(device, light);
        (binding, self.take_uploaded())
    }

    /// Lets go of what a scene in which nothing lies does not need: the light, and
    /// the land too unless the scene has cover.
    pub fn rest(&mut self, scene: &SceneBundle) {
        self.binding = None;
        if scene.cover().is_none() {
            self.land = None;
        }
    }

    /// Bytes written since this was last asked, such as the pattern's.
    pub fn take_uploaded(&mut self) -> u64 {
        std::mem::take(&mut self.uploaded)
    }

    fn write_told(&mut self, queue: &wgpu::Queue, told: &Told) {
        let last = self.told.replace(*told);
        // The amounts, the view, the place and the kinds change at their own times.
        let mut from = 0;
        for end in [1, 2, 3, told.len()] {
            let rows = &told[from..end];
            if last.is_none_or(|last| last[from..end] != *rows) {
                let bytes: &[u8] = bytemuck::cast_slice(rows);
                queue.write_buffer(&self.uniform, from as u64 * 16, bytes);
                self.uploaded += bytes.len() as u64;
            }
            from = end;
        }
    }

    /// Returns where the land lies in its texture.
    fn write_land(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        land: &Arc<CoverLand>,
    ) -> [u32; 4] {
        let kept = self.land.take().filter(|kept| kept.fits(land));
        let mut texture = kept.unwrap_or_else(|| {
            self.binding = None;
            LandTexture::new(device, land)
        });
        self.uploaded += texture.write(queue, land);
        let place = texture.place(land);
        self.land = Some(texture);
        place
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
        let land = self.land.as_ref().map_or(view, LandTexture::view);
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

/// Rows of the frames of one texture, packed on a sheet with a binding that holds
/// the art as well. Quads on different sheets cannot share a draw call, so a full
/// sheet grows. Another follows only one that is as high as the device allows, or
/// where one would be large and mostly empty. Nothing on them ever moves.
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

/// How wide a sheet grows, unless a frame is wider. Every device allows it.
const SHEET_WIDTH: u32 = 1_024;

const fn area([width, height]: [u32; 2]) -> u64 {
    width as u64 * height as u64
}

impl Shelves {
    /// Just large enough for one.
    const fn of(size: [u32; 2]) -> Self {
        Self {
            size,
            next: [size[0], 0],
            end: size[1],
        }
    }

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

    /// These with one more, on a sheet that is as much larger as that takes, at
    /// most `limit` high and of `most` texels.
    fn with(mut self, size: [u32; 2], limit: u32, most: u64) -> Option<(Self, [u32; 2])> {
        // First to the right, so that a shelf is full before another begins.
        let wide = (self.next[0] + size[0]).next_power_of_two();
        self.size[0] = self.size[0].max(wide.min(SHEET_WIDTH)).max(size[0]);
        loop {
            if let Some(at) = self.put(size) {
                return (area(self.size) <= most).then_some((self, at));
            }
            if self.size[1] >= limit {
                return None;
            }
            self.size[1] = (self.size[1] * 2).min(limit);
        }
    }
}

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

    /// Adds the rows of frames that have none here, in a texture no larger than
    /// `limit`. They all get their places first, so that a sheet grows once at most.
    ///
    /// A sheet grows only while all of them together take no more memory than the
    /// art, or than eight times the rows if that is more. So long and thin frames
    /// cannot fill the card with nothing.
    pub fn add(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        passes: &CoverPasses,
        art: &wgpu::TextureView,
        mut added: Vec<(TextureRect, Vec<u8>)>,
        limit: u32,
    ) {
        // A shelf is as high as the highest on it.
        added.sort_by_key(|(frame, _)| Reverse(frame.height));
        let image = art.texture();
        let art_bytes = 4 * area([image.width(), image.height()]);
        // Only the last sheet takes more, so all before it stay as they are.
        let kept = self.sheets.len().saturating_sub(1);
        let full = self.sheets[..kept].iter();
        let mut full = full.map(|sheet| area(sheet.shelves.size)).sum::<u64>();
        let mut sheets: Vec<Shelves> = Vec::new();
        sheets.extend(self.sheets.last().map(|sheet| sheet.shelves));
        for (frame, rows) in &added {
            self.bytes += rows.len() as u64;
            let most = art_bytes.max(8 * self.bytes).saturating_sub(full);
            let size = [frame.width, frame.height];
            let last = sheets.pop();
            let more = last.and_then(|last| last.with(size, limit, most));
            let (shelves, origin) = more.unwrap_or_else(|| {
                full += last.map_or(0, |last| area(last.size));
                sheets.extend(last);
                (Shelves::of(size), [0; 2])
            });
            sheets.push(shelves);
            let sheet = kept + sheets.len() - 1;
            self.places.insert(*frame, RowsPlace { sheet, origin });
        }
        let mut last = self.sheets.drain(kept..).next();
        for shelves in sheets {
            let sheet = Sheet::new(device, queue, (passes, art), shelves, last.take());
            self.sheets.push(sheet);
        }
        for (frame, rows) in &added {
            let RowsPlace { sheet, origin } = self.places[frame];
            let size = flat(frame.width, frame.height);
            write_texture(queue, &self.sheets[sheet].texture, origin, size, 1, rows);
        }
    }
}

impl Sheet {
    /// One of the shelves' size, with all that `old` holds.
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (passes, art): (&CoverPasses, &wgpu::TextureView),
        shelves: Shelves,
        old: Option<Self>,
    ) -> Self {
        let old = match old {
            Some(old) if old.shelves.size == shelves.size => return Self { shelves, ..old },
            old => old,
        };
        let texture = create_texture(
            device,
            "Tilewright cover rows",
            flat(shelves.size[0], shelves.size[1]),
            wgpu::TextureFormat::R8Uint,
        );
        if let Some(old) = old {
            // What was written before comes before this, and what is written from
            // now on after it.
            let mut encoder = device.create_command_encoder(&<_>::default());
            let (from, to) = (old.texture.as_image_copy(), texture.as_image_copy());
            encoder.copy_texture_to_texture(from, to, old.texture.size());
            queue.submit([encoder.finish()]);
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            shelves,
            binding: passes.art_binding(device, art, &view),
            texture,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// How often a scene's quads went on with another pipeline, for tests.
    pub static CHANGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::{COVER_PATTERN_SIDE, Lies, Shelves, area, inputs, lying};
    use crate::WgpuRenderer;
    use std::sync::Arc;
    use tilewright_render_api::{Error, FrameOutput, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        CoverView, FakeResourceProvider, ReferenceRenderer, cover_frames_scene, cover_land_scene,
        cover_provider, cover_relief_scene, cover_world_scene, covered_pictures_world_scene,
        digest_of, facing_world_scene, lit_pictures_world_scene, lit_show_through_world_scene,
        lit_water_world_scene, lit_world_scene, offscreen_target, sky_world_scene,
        storeys_world_scene, texture_envelope, with_cover, world_provider,
    };
    use tilewright_scene::{
        Bloom, COVER_AREAS, CoverAmount, CoverJoints, CoverKind, CoverLand, CoverLook, CoverSquare,
        CoverTile, CoverWay, EdgeLine, LightField, LinePlace, MAXIMUM_COVER_LAYERS, Quad,
        QuadCover, QuadLight, QuadRelief, ResourceId, Reveal, Sampling, SceneBundle, SceneCover,
        SceneLimits, SceneTables, SemanticId, TextureRect,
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
            let tiles: Vec<_> = tiles.collect();
            let mut signed = |end: u32| {
                i32::try_from(self.below(end * 2)).unwrap() - i32::try_from(end).unwrap()
            };
            let corner = [signed(1 << 22), signed(1 << 22)];
            SceneCover {
                land: Arc::new(CoverLand::new(width, height, 3, &tiles).unwrap()),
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

    fn line_of(quad: &Quad) -> Quad {
        Quad {
            line: LinePlace::new(0),
            reveal: Reveal::Copy,
            color: [1.0; 4],
            shade: [1.0; 4],
            grayscale: 0.0,
            pickable: false,
            ..*quad
        }
    }

    /// The scene with every quad changed and a line that they can have.
    fn lined(scene: &SceneBundle, change: impl FnMut(Quad) -> Quad) -> SceneBundle {
        let line = EdgeLine {
            color: [0.9, 0.95, 1.0, 0.8],
            inner: [0.1, 0.1, 0.2, 0.5],
            step_uv: [0.05, 0.03],
            light: 0.5,
        };
        rebuilt(
            scene,
            SceneTables {
                light: scene.light().cloned(),
                reliefs: scene.reliefs().to_vec(),
                lines: vec![line],
                cover: scene.cover().cloned(),
            },
            scene.quads().iter().copied().map(change),
        )
    }

    fn rebuilt(
        scene: &SceneBundle,
        tables: SceneTables,
        quads: impl IntoIterator<Item = Quad>,
    ) -> SceneBundle {
        SceneBundle::from_tables(
            scene.revision(),
            scene.clock_millis(),
            scene.viewport(),
            scene.clear_color(),
            tables,
            quads,
            SceneLimits::default(),
        )
        .unwrap()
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

    /// By how much two pictures differ at most.
    fn furthest(one: &[u8], other: &[u8]) -> u8 {
        let pairs = one.iter().zip(other);
        pairs
            .map(|(one, other)| one.abs_diff(*other))
            .max()
            .unwrap()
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
        /// Those as far off with nothing lying there: a point of the map or the
        /// art that is on the border of two texels.
        before: usize,
    }

    impl Found {
        fn add(&mut self, next: &Self) {
            self.pixels += next.pixels;
            self.lie += next.lie;
            self.other += next.other;
            self.far += next.far;
            self.before += next.before;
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
        let planes = |frame: &FrameOutput| {
            let mut frame = frame.clone();
            frame.rgba8.clear();
            (frame.semantic_ids, frame.depth, frame.coverage)
        };
        let agree = planes(&cards[0]) == planes(&truths[0]);
        assert!(agree, "a plane differs");
        let mut bare = None;
        let mut found = Found::default();
        for start in (0..cards[0].rgba8.len()).step_by(4) {
            let pixel =
                |frame: &FrameOutput| <[u8; 4]>::try_from(&frame.rgba8[start..][..4]).unwrap();
            let apart = |one: &FrameOutput, other: &FrameOutput| {
                let pairs = pixel(one).into_iter().zip(pixel(other));
                pairs.map(|(one, other)| one.abs_diff(other)).max().unwrap()
            };
            let own = |frames: &[FrameOutput; 3]| apart(&frames[1], &frames[2]);
            let (shown, truth) = (own(&cards), own(&truths));
            // With smooth edges, in a part of the pixel.
            let other = shown.min(truth) == 0 && shown.max(truth) > allowance * 2;
            let off = (0..3)
                .map(|index| apart(&cards[index], &truths[index]))
                .max()
                .unwrap();
            found.pixels += 1;
            found.lie += usize::from(truth != 0);
            if !other && off <= allowance {
                found.most = found.most.max(off);
                continue;
            }
            let [shown, truth] = bare.get_or_insert_with(|| {
                let bare = changed(scene, |cover| cover.amounts = [BARE; COVER_AREAS]);
                [
                    draw(&mut card, &bare, resources),
                    draw(&mut reference, &bare, resources),
                ]
            });
            if apart(shown, truth) > allowance {
                found.before += 1;
                continue;
            }
            found.other += usize::from(other);
            found.far += usize::from(!other);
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
            night: step.is_multiple_of(3),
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

    #[test]
    fn relief_and_bloom_match_the_reference_under_what_lies() {
        let resources = cover_provider().unwrap();
        for (night, smooth) in [(false, false), (true, false), (true, true)] {
            let view = CoverView {
                zoom: 2.0,
                night,
                ..CoverView::new(480, 320, Some([CoverView::THIN, HALF]))
            };
            let scene = cover_relief_scene(&view).unwrap();
            for sampling in [Sampling::Nearest, Sampling::Linear] {
                let scene = lined(&scene, |quad| Quad { sampling, ..quad });
                let allowance = 1 + u8::from(sampling == Sampling::Linear);
                let Some(found) = compare(&scene, &resources, smooth, allowance) else {
                    return;
                };
                eprintln!("night {night} smooth {smooth} {sampling:?}: {found:?}");
                // Linear art can be a step off by itself, and where joints are
                // dark, a step can decide whether something lies.
                let steps = [0, 40][usize::from(sampling == Sampling::Linear)];
                assert!(found.other + found.far <= steps, "{found:?}");
                assert!(found.lie > 30_000 && found.before <= 4, "{found:?}");
            }
        }
        // `compare` builds its scenes anew, without bloom.
        let scene = village(2.0, 0, [CoverView::THIN; 2]);
        let scene = scene
            .with_bloom(Some(Bloom {
                threshold: 0.6,
                strength: 0.8,
                radius: 12.0,
            }))
            .unwrap();
        let Some(mut card) = renderer(&scene) else {
            return;
        };
        let mut reference = ReferenceRenderer::new(card.target()).unwrap();
        let shown = draw(&mut card, &scene, &resources).rgba8;
        let expected = draw(&mut reference, &scene, &resources).rgba8;
        assert!(furthest(&shown, &expected) <= 1);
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
            ("storeys", storeys_world_scene(256, 192)),
            ("facing", facing_world_scene(256, 192)),
            ("sky", sky_world_scene(256, 192)),
        ] {
            let scene = scene.unwrap();
            let bent = rebuilt(
                &scene,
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
            );
            for (scene, bent) in [(scene, false), (bent, true)] {
                for sampling in [Sampling::Nearest, Sampling::Linear] {
                    let mut all = Found::default();
                    for step in 0..4 {
                        let scene = lined(&scene, |quad| {
                            // Some are the lines of a person behind the others.
                            let plain = quad.relief.is_none()
                                && quad.glow.is_none()
                                && !quad.spot
                                && quad.water.is_none();
                            let quad = Quad { sampling, ..quad };
                            if plain && chance.below(6) == 0 {
                                line_of(&quad)
                            } else {
                                quad
                            }
                        });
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
                    assert_eq!((all.other, all.far), (0, 0), "{name} {bent} {all:?}");
                    assert!(all.before <= 2, "{name} {bent} {all:?}");
                }
            }
        }
    }

    /// Ground that shows parts of large pictures: flat, bent and under water, and
    /// a bridge over it.
    #[test]
    fn what_lies_on_ground_pictures_matches_the_reference() {
        let resources = world_provider().unwrap();
        let scene = lit_pictures_world_scene(256, 192).unwrap();
        let mut chance = Chance(11);
        for sampling in [Sampling::Nearest, Sampling::Linear] {
            let scene = lined(&scene, |quad| Quad { sampling, ..quad });
            let mut all = Found::default();
            for step in 0..4 {
                let scene = chance.covered(&scene);
                let allowance = 1 + u8::from(sampling == Sampling::Linear);
                let Some(found) = compare(&scene, &resources, step % 2 == 1, allowance) else {
                    return;
                };
                all.add(&found);
            }
            eprintln!("{sampling:?}: {all:?}");
            assert!(all.lie > 20_000, "{all:?}");
            assert_eq!((all.other, all.far, all.before), (0, 0, 0), "{all:?}");
        }
    }

    /// The same as the world compiler covers it, with pictures brighter than white and
    /// turned ones.
    #[test]
    fn what_a_world_lays_on_ground_pictures_matches_the_reference() {
        let resources = world_provider().unwrap();
        for most in [0, 90, 170, 255] {
            let scene = covered_pictures_world_scene(400, 300, most).unwrap();
            assert!(scene.quads().iter().any(|quad| quad.color[0] > 1.0));
            for sampling in [Sampling::Nearest, Sampling::Linear] {
                let scene = lined(&scene, |quad| Quad { sampling, ..quad });
                let allowance = 1 + u8::from(sampling == Sampling::Linear);
                for smooth in [false, true] {
                    let Some(found) = compare(&scene, &resources, smooth, allowance) else {
                        return;
                    };
                    assert!(most == 0 || found.lie > 5_000, "{most} {found:?}");
                    let wrong = (found.other, found.far, found.before);
                    assert_eq!(wrong, (0, 0, 0), "{most} {sampling:?} {smooth}: {found:?}");
                }
            }
        }
    }

    fn metrics(card: &mut WgpuRenderer, scene: &SceneBundle, from: &Resources) -> [u64; 2] {
        let metrics = draw(card, scene, from).metrics;
        [metrics.resource_requests, metrics.uploaded_bytes]
    }

    fn changed(scene: &SceneBundle, change: impl FnOnce(&mut SceneCover)) -> SceneBundle {
        let mut cover = scene.cover().unwrap().as_ref().clone();
        change(&mut cover);
        with_cover(scene, cover, |_| None).unwrap()
    }

    #[test]
    fn only_what_changed_is_sent() {
        let resources = cover_provider().unwrap();
        let thin = village(2.0, 1, [CoverView::THIN; 2]);
        let Some(mut card) = renderer(&thin) else {
            return;
        };
        let bare = changed(&thin, |cover| cover.amounts = [BARE; COVER_AREAS]);
        // The rows are the reference's too. Beside them it sends the pattern, but
        // of land and amounts nothing while nothing lies.
        let light = 8 * thin.light().unwrap().samples().len() as u64;
        let pattern = u64::from(COVER_PATTERN_SIDE).pow(2) * 2;
        let mut reference = ReferenceRenderer::new(card.target()).unwrap();
        let [requests, bytes] = metrics(&mut card, &bare, &resources);
        let expected = draw(&mut reference, &bare, &resources).metrics;
        assert_eq!(requests, expected.resource_requests);
        assert_eq!(bytes, expected.uploaded_bytes + light + pattern);
        assert_eq!(metrics(&mut card, &bare, &resources), [0; 2]);
        // The first of it to lie brings the land, 16 bytes a tile of whole squares,
        // and all else.
        let square = 16 * 16;
        let land = thin.cover().unwrap().land.squares().len() as u64 * square;
        let all = 16 + 16 + 16 + 15 * 16;
        assert_eq!(metrics(&mut card, &thin, &resources), [0, land + all]);
        assert_eq!(metrics(&mut card, &thin, &resources), [0; 2]);
        // While it grows, the amounts, and nothing when it rests.
        for least in 10..14 {
            let more = changed(&thin, |cover| {
                cover.amounts[0] = CoverAmount { least, most: 90 }
            });
            assert_eq!(metrics(&mut card, &more, &resources), [0, 16]);
            assert_eq!(metrics(&mut card, &more, &resources), [0; 2]);
        }
        assert_eq!(metrics(&mut card, &thin, &resources), [0, 16]);
        let moved = changed(&thin, |cover| cover.corner[0] += 7);
        assert_eq!(metrics(&mut card, &moved, &resources), [0, 16]);
        assert_eq!(metrics(&mut card, &thin, &resources), [0, 16]);
        // Another land that shares its squares sends nothing, and one with another
        // tile the square of that.
        let again = changed(&thin, |cover| {
            cover.land = Arc::new(CoverLand::clone(&cover.land));
        });
        assert_eq!(metrics(&mut card, &again, &resources), [0; 2]);
        let again = changed(&thin, |cover| {
            let land = &cover.land;
            let mut squares = land.squares().to_vec();
            let mut tiles = *squares[3].as_ref().unwrap().tiles();
            tiles[5].open = [77; 4];
            squares[3] = CoverSquare::new(tiles);
            let (size, place) = (land.size(), land.place());
            let land = CoverLand::from_squares(size, land.layers(), place, squares);
            cover.land = Arc::new(land.unwrap());
        });
        assert_eq!(metrics(&mut card, &again, &resources), [0, square]);
        assert_eq!(metrics(&mut card, &again, &resources), [0; 2]);
        // A pause without any changes nothing.
        assert_eq!(metrics(&mut card, &bare, &resources), [0; 2]);
        assert_eq!(metrics(&mut card, &again, &resources), [0; 2]);
    }

    /// A view that walks, with land that lies in the texture around its edges,
    /// shows what one shows whose land begins at the texture's first texel.
    #[test]
    fn land_that_walks_is_read_where_it_was_written() {
        let resources = cover_provider().unwrap();
        let thin = village(2.0, 1, [CoverView::THIN; 2]);
        let (Some(mut walks), Some(mut stands)) = (renderer(&thin), renderer(&thin)) else {
            return;
        };
        let size = thin.light().unwrap().size();
        // What the world has at a tile, wherever the view is.
        let tile = |layer: u32, [x, y]: [i64; 2]| {
            let number = (x * 71 + y * 113 + i64::from(layer) * 37).rem_euclid(251);
            let number = u8::try_from(number).unwrap();
            if (x.div_euclid(4) + y.div_euclid(4)) % 7 == 0 {
                return CoverTile::default();
            }
            CoverTile {
                areas: [number % 8, number % 3],
                second: [number; 4],
                place: [255 - number; 4],
                open: [number | 128; 4],
            }
        };
        let mut squares = std::collections::HashMap::new();
        let mut land = |place: [i64; 2], layers: u32| {
            let first = place.map(|side| side.div_euclid(4));
            let end = [0, 1].map(|axis| (place[axis] + i64::from(size[axis]) - 1).div_euclid(4));
            let mut own = Vec::new();
            for layer in 0..layers {
                for (y, x) in
                    (first[1]..=end[1]).flat_map(|y| (first[0]..=end[0]).map(move |x| (y, x)))
                {
                    let square = squares.entry((layer, x, y)).or_insert_with(|| {
                        CoverSquare::new(std::array::from_fn(|at| {
                            let at = i64::try_from(at).unwrap();
                            tile(layer, [x * 4 + at % 4, y * 4 + at / 4])
                        }))
                        .filter(|square| *square.tiles() != [CoverTile::default(); 16])
                    });
                    own.push(square.clone());
                }
            }
            CoverLand::from_squares(size, layers, place, own).unwrap()
        };
        let layers = thin.cover().unwrap().land.layers();
        let mut place = [-9_i64, 5];
        let mut most = 0;
        for step in 0..70_i64 {
            // Along both sides, back, and a jump; and levels come and go.
            match step {
                0..25 => place[0] += 1,
                25..45 => place = [place[0] - 1, place[1] + 3],
                45 => place = [-7_000_001, 12_345],
                _ => place[1] -= 2,
            }
            let layers = layers + u32::from(step % 9 == 8);
            let walk = land(place, layers);
            let tiles: Vec<_> = (0..layers)
                .flat_map(|layer| (0..size[1]).map(move |y| (layer, y)))
                .flat_map(|(layer, y)| (0..size[0]).map(move |x| (layer, [x, y])))
                .map(|(layer, [x, y])| {
                    tile(layer, [place[0] + i64::from(x), place[1] + i64::from(y)])
                })
                .collect();
            let stand = CoverLand::new(size[0], size[1], layers, &tiles).unwrap();
            let all = walk.squares().len() as u64 * 256;
            let [walk, stand] =
                [walk, stand].map(|land| changed(&thin, |cover| cover.land = Arc::new(land)));
            let shown = draw(&mut walks, &walk, &resources);
            let wanted = draw(&mut stands, &stand, &resources);
            assert!(shown.rgba8 == wanted.rgba8, "{step}");
            if (1..45).contains(&step)
                && layers == thin.cover().unwrap().land.layers()
                && step % 9 != 0
            {
                most = most.max(shown.metrics.uploaded_bytes * 100 / all);
            }
        }
        // A step brings an edge or two, not the land.
        assert!(most < 60, "{most}");
    }

    #[test]
    fn land_on_which_nothing_lies_draws_as_none_does() {
        let resources = cover_provider().unwrap();
        let thin = village(2.0, 1, [CoverView::THIN; 2]);
        let bare = changed(&thin, |cover| cover.amounts = [BARE; COVER_AREAS]);
        let none = rebuilt(
            &thin,
            SceneTables {
                light: thin.light().cloned(),
                ..SceneTables::default()
            },
            thin.quads().iter().map(|quad| Quad {
                light: quad.light.map(|light| QuadLight {
                    cover: QuadCover::NONE,
                    ..light
                }),
                ..*quad
            }),
        );
        let Some(mut card) = renderer(&thin) else {
            return;
        };
        // Its quads go to the pipelines that they go to without any.
        assert!(lying(&bare).is_none() && lying(&none).is_none());
        // But those for cover are made with the land, and little is enough.
        assert!(inputs(&bare)[0].is_some() && inputs(&none)[0].is_none());
        let little = changed(&bare, |cover| cover.amounts[7].most = 1);
        assert!(lying(&little).is_some());
        let shows = |card: &mut WgpuRenderer, scene, picture: &[u8]| {
            draw(card, scene, &resources).rgba8 == picture
        };
        let without = draw(&mut card, &none, &resources).rgba8;
        assert!(shows(&mut card, &bare, &without));
        assert!(!shows(&mut card, &thin, &without));
        assert!(shows(&mut card, &bare, &without));
    }

    #[test]
    fn things_without_cover_between_others_do_not_change_the_pipeline() {
        let resources = cover_provider().unwrap();
        let thin = village(2.0, 1, [CoverView::THIN; 2]);
        let bare = changed(&thin, |cover| cover.amounts = [BARE; COVER_AREAS]);
        let Some(mut card) = renderer(&thin) else {
            return;
        };
        let mut changes = |scene| {
            super::CHANGES.set(0);
            draw(&mut card, scene, &resources);
            super::CHANGES.get()
        };
        let [without, with] = [&bare, &thin].map(&mut changes);
        // Quads that draw one after another, on which something can lie or not.
        let lies = |quad: &Quad| Lies::on(quad) == Lies::Kind;
        let turns = thin.quads().windows(2);
        let turns = turns.filter(|two| lies(&two[0]) != lies(&two[1])).count();
        assert!(turns > 12, "{turns} turns");
        assert!(with <= without + 4, "{with} changes, {without} without");
    }

    #[test]
    fn a_new_device_and_an_emptied_cache_show_it_again() {
        let resources = cover_provider().unwrap();
        let scene = village(1.0, 1, [CoverView::THIN; 2]);
        let Some(mut card) = renderer(&scene) else {
            return;
        };
        let first = draw(&mut card, &scene, &resources);
        let kept = card.texture_bytes;
        let used = scene.quads().iter().map(Quad::texture).collect();
        card.evict_unused(&used);
        let rows = kept - card.texture_bytes;
        assert!(rows > 0);
        let next = draw(&mut card, &scene, &resources);
        let same = |next: &FrameOutput| next.rgba8 == first.rgba8;
        assert!(same(&next));
        assert_eq!(
            (next.metrics.uploaded_bytes, card.texture_bytes),
            (rows, kept)
        );
        card.evict_unused(&std::collections::HashSet::new());
        assert!(same(&draw(&mut card, &scene, &resources)));
        assert_eq!(card.texture_bytes, kept);
        card.device.destroy();
        let scene = &scene;
        let request = RenderRequest {
            scene,
            resources: resources.clone(),
        };
        assert_eq!(card.render(request).err(), Some(Error::DeviceLost));
        let mut card = renderer(scene).unwrap();
        assert!(same(&draw(&mut card, scene, &resources)));
    }

    #[test]
    fn land_of_every_size_is_read() {
        let resources = cover_provider().unwrap();
        for (size, layers) in [
            ([1, 1], 1),
            ([1, 1], 6),
            ([3, 3], 6),
            ([3, 3], 12),
            ([5, 2], 6),
            ([2, 5], 7),
            ([4, 4], MAXIMUM_COVER_LAYERS),
        ] {
            for layer in [0, layers - 1] {
                let at = u8::try_from(layer).unwrap();
                let scene = cover_land_scene([480, 320], size, layers, at).unwrap();
                let Some(found) = compare(&scene, &resources, false, 1) else {
                    return;
                };
                assert_eq!(
                    (found.other, found.far),
                    (0, 0),
                    "{size:?} {layers}: {found:?}"
                );
                assert!(found.lie > 1_000, "{size:?} {layers} {layer}: {found:?}");
            }
        }
    }

    /// Sixteen large textures leave 128 KiB for rows. What comes first fails, and
    /// rows that are no longer needed make room.
    #[test]
    fn rows_are_charged_where_the_reference_charges_them() {
        let (bytes, digest) = texture_envelope(2_047, 2_048, &vec![[9, 8, 7, 255]; 2_047 * 2_048]);
        let resources = FakeResourceProvider::default();
        for id in 1..=16 {
            resources.insert(ResourceId(id), 1, bytes.clone()).unwrap();
        }
        let resources = Arc::new(resources);
        let village = village(1.0, 1, [HALF; 2]);
        let quad = |id, [x, width, height]: [u32; 3], kind| Quad {
            resource_id: ResourceId(id),
            resource_revision: 1,
            resource_digest: digest,
            frame: Some(TextureRect {
                x,
                y: 0,
                width,
                height,
            }),
            light: village.quads()[0].light.map(|light| QuadLight {
                cover: kind,
                ..light
            }),
            ..village.quads()[0]
        };
        let roof = QuadCover::new(3, 0, CoverWay::Flat).unwrap();
        let bent = |quad| Quad {
            relief: Some(0),
            ..quad
        };
        // Its part for the frame ends outside.
        let relief = QuadRelief {
            resource_id: ResourceId(3),
            resource_revision: 1,
            resource_digest: digest,
            origin: [2_000, 0],
            ways: [[[0.0, 0.0, 1.0, 1.0]; 3]; 4],
        };
        let mut card = None;
        for (large, more, refused) in [
            (16, vec![quad(16, [0, 512, 256], roof)], None),
            // The same frame again costs nothing.
            (16, vec![quad(16, [0, 512, 256], roof); 2], None),
            (16, vec![quad(16, [0, 512, 257], roof)], Some("limit")),
            // A relief map comes before the rows.
            (16, vec![bent(quad(16, [0, 512, 257], roof))], Some("frame")),
            (
                16,
                vec![
                    quad(16, [0, 512, 256], roof),
                    quad(3, [9, 1, 1], roof),
                    quad(4, [4_000, 1, 1], roof),
                ],
                Some("limit"),
            ),
            (
                16,
                vec![
                    quad(16, [0, 512, 256], roof),
                    quad(4, [4_000, 1, 1], roof),
                    quad(3, [9, 1, 1], roof),
                ],
                Some("frame"),
            ),
            (15, vec![quad(1, [0, 2_000, 2_000], roof)], None),
            (16, vec![], None),
        ] {
            let large = (1..=large).map(|id| quad(id, [0, 1, 1], QuadCover::NONE));
            let quads = large.chain(more).zip(0..);
            let quads = quads.map(|(quad, painter_order)| Quad {
                painter_order,
                semantic_id: SemanticId(painter_order + 1),
                ..quad
            });
            let tables = SceneTables {
                light: village.light().cloned(),
                cover: village.cover().cloned(),
                reliefs: vec![relief],
                ..SceneTables::default()
            };
            let scene = &rebuilt(&village, tables, quads);
            let card = match &mut card {
                Some(card) => card,
                none => {
                    let Some(made) = renderer(scene) else {
                        return;
                    };
                    none.insert(made)
                }
            };
            let request = || RenderRequest {
                scene,
                resources: resources.clone(),
            };
            let mut reference = ReferenceRenderer::new(card.target()).unwrap();
            let expected = reference.render(request()).err();
            match (&expected, refused) {
                (None, None)
                | (Some(Error::LimitExceeded), Some("limit"))
                | (Some(Error::Resource(_)), Some("frame")) => {}
                other => panic!("{other:?}"),
            }
            assert_eq!(card.render(request()).err(), expected);
        }
    }

    #[test]
    fn rows_on_a_sheet_never_overlap() {
        let mut chance = Chance(3);
        let mut shelves = Shelves {
            size: [256, 200],
            next: [0; 2],
            end: 0,
        };
        let mut taken = vec![false; 256 * 200];
        let mut found = 0;
        while let Some([left, top]) = shelves.put([1 + chance.below(60), 1]) {
            assert!(top < 200 && !taken[(top * 256 + left) as usize]);
            taken[(top * 256 + left) as usize] = true;
            found += 1;
        }
        assert!(found > 700, "{found}");
        // Of any height.
        let mut shelves = Shelves {
            size: [256, 200],
            next: [0; 2],
            end: 0,
        };
        let mut taken = vec![false; 256 * 200];
        for _ in 0..60 {
            let [width, height] = [1 + chance.below(60), 1 + chance.below(60)];
            let Some([left, top]) = shelves.put([width, height]) else {
                continue;
            };
            assert!(left + width <= 256 && top + height <= 200);
            for y in top..top + height {
                for x in left..left + width {
                    assert!(!std::mem::replace(&mut taken[(y * 256 + x) as usize], true));
                }
            }
        }
        assert!(taken.iter().filter(|taken| **taken).count() > 15_000);
        assert_eq!(shelves.put([257, 1]), None);
        // It grows to the right until it is wide enough, and then down to the limit.
        let grown = |shelves: Shelves, size| {
            let grown = shelves.with(size, 500, 1_024 * 500);
            grown.map(|(shelves, at)| (shelves.size, at))
        };
        let one = Shelves::of([300, 40]);
        assert_eq!(grown(one, [300, 30]), Some(([1_024, 40], [300, 0])));
        let wide = Shelves::of([1_024, 260]);
        assert_eq!(grown(wide, [9, 200]), Some(([1_024, 500], [0, 260])));
        assert_eq!(grown(wide, [9, 241]), None);
        // But not to more than it may have.
        let thin = |most| Shelves::of([200, 4]).with([4, 100], 500, most);
        assert_eq!(thin(256 * 128).unwrap().0.size, [256, 128]);
        assert!(thin(256 * 128 - 1).is_none());
    }

    /// Frames of one art, all with rows of their own. They stay on one sheet, on
    /// which quads can share a draw call, unless the device allows none so high.
    #[test]
    fn many_frames_of_one_art_have_their_own_rows() {
        let resources = cover_provider().unwrap();
        for limit in [None, Some(64)] {
            let Some(mut card) = renderer(&cover_frames_scene([480, 320], 1).unwrap()) else {
                return;
            };
            if let Some(limit) = limit {
                card.limits.maximum_dimension = limit;
            }
            // Some fit where the last ones left room, for others it grows.
            for count in [1, 30, 31, 33, 200, 201, 384] {
                let scene = cover_frames_scene([480, 320], count).unwrap();
                let mut reference = ReferenceRenderer::new(card.target()).unwrap();
                let shown = draw(&mut card, &scene, &resources).rgba8;
                let expected = draw(&mut reference, &scene, &resources).rgba8;
                assert!(furthest(&shown, &expected) <= 1, "{limit:?} {count}");
                let bare = changed(&scene, |cover| cover.amounts = [BARE; COVER_AREAS]);
                assert!(furthest(&shown, &draw(&mut card, &bare, &resources).rgba8) > 9);
                let mut sheets = card.textures.values().map(|entry| &entry.covered.sheets);
                let sheets = sheets.find(|sheets| !sheets.is_empty()).unwrap();
                assert_eq!(sheets.len() > 1, limit.is_some() && count > 50, "{count}");
                let kept = card.textures.values().map(|entry| {
                    let rows = entry.covered.places.keys();
                    let rows = rows.map(|frame| area([frame.width, frame.height]));
                    entry.image.pixels().len() as u64 + rows.sum::<u64>()
                });
                assert_eq!(kept.sum::<u64>(), card.texture_bytes, "{count}");
            }
        }
    }

    /// Tiles, ridges and verges from one large texture share a sheet as well, many
    /// at once or a few more in each scene. Frames of a texel's width cannot, but take little.
    #[test]
    fn frames_of_other_shapes_share_a_sheet_and_leave_little_empty() {
        let mut chance = Chance(5);
        let noise = (0..512 * 512).map(|_| [chance.byte(), 90, 90, 255]);
        let (bytes, digest) = texture_envelope(512, 512, &noise.collect::<Vec<_>>());
        let resources = FakeResourceProvider::default();
        resources.insert(ResourceId(1), 1, bytes).unwrap();
        let resources = Arc::new(resources);
        let base = cover_frames_scene([480, 320], 1).unwrap();
        // Up to 16 texels of each to a side, as large as they are.
        let scene = |frames: &[TextureRect]| {
            let quads = frames.iter().zip(0_u16..).map(|(frame, index)| {
                let [x, y] = [index % 30, index / 30 % 20].map(|at| f32::from(at) * 16.0);
                let all =
                    [frame.width, frame.height].map(|side| f32::from(u16::try_from(side).unwrap()));
                let corners = [[0.0, 0.0], [16.0, 0.0], [16.0, 16.0], [0.0, 16.0]];
                let corners =
                    corners.map(|[right, down]: [f32; 2]| [right.min(all[0]), down.min(all[1])]);
                Quad {
                    resource_id: ResourceId(1),
                    resource_digest: digest,
                    frame: Some(*frame),
                    positions: corners.map(|[right, down]| [x + right, y + down]),
                    uvs: corners.map(|[right, down]| [right / all[0], down / all[1]]),
                    painter_order: index.into(),
                    semantic_id: SemanticId(u32::from(index) + 1),
                    ..base.quads()[0]
                }
            });
            let tables = SceneTables {
                light: base.light().cloned(),
                cover: base.cover().cloned(),
                ..SceneTables::default()
            };
            rebuilt(&base, tables, quads)
        };
        let mut frames = |count: u32, sizes: &[[u32; 2]]| {
            let frames = (0..count).map(|index| {
                let [width, height] = sizes[index as usize % sizes.len()];
                TextureRect {
                    x: chance.below(513 - width),
                    y: chance.below(513 - height),
                    width,
                    height,
                }
            });
            frames.collect::<Vec<_>>()
        };
        let roof = frames(64, &[[256, 16], [64, 64], [32, 256], [64, 64]]);
        let few = roof[..24].to_vec();
        let thin = frames(600, &[[1, 256], [255, 1]]);
        for (frames, step, alone) in [(roof, 64, true), (few, 3, true), (thin, 60, false)] {
            let Some(mut card) = renderer(&base) else {
                return;
            };
            for count in (step..=frames.len()).step_by(step) {
                let scene = scene(&frames[..count]);
                let mut reference = ReferenceRenderer::new(card.target()).unwrap();
                let shown = draw(&mut card, &scene, &resources).rgba8;
                let expected = draw(&mut reference, &scene, &resources).rgba8;
                assert!(furthest(&shown, &expected) <= 1, "{count}");
                let covered = &card.textures.values().next().unwrap().covered;
                let sizes = covered.sheets.iter().map(|sheet| sheet.shelves.size);
                let taken = sizes.map(area).sum::<u64>();
                assert!(!alone || covered.sheets.len() == 1, "{count}");
                let most = (4 * 512 * 512).max(8 * covered.bytes);
                assert!(taken <= most + covered.bytes, "{count}: {taken}");
            }
        }
    }

    /// One renderer whose light and land become others, of which each may or may
    /// not need a new texture.
    #[test]
    fn other_light_and_land_take_the_place_of_the_last() {
        let resources = cover_provider().unwrap();
        let scenes = [[5, 4], [9, 4]].map(|size| cover_land_scene([480, 320], size, 3, 1).unwrap());
        let [small, large] = &scenes;
        let Some(mut card) = renderer(small) else {
            return;
        };
        for (scene, levels, steps, value) in [
            (small, 1, 2, 32_767),
            (small, 9, 2, 9_000),
            (small, 1, 4, 20_000),
            (large, 1, 4, 15_000),
            (small, 1, 2, 5_000),
            (large, 1, 2, 30_000),
        ] {
            let [width, height] = scene.light().unwrap().size();
            let samples = (width * height * steps * steps * 2 * levels) as usize;
            let samples = vec![[value, value, value, 0]; samples];
            let light = LightField::new(width, height, levels, steps, samples).unwrap();
            let tables = SceneTables {
                light: Some(Arc::new(light)),
                cover: scene.cover().cloned(),
                ..SceneTables::default()
            };
            let scene = rebuilt(scene, tables, scene.quads().iter().copied());
            let mut reference = ReferenceRenderer::new(card.target()).unwrap();
            let shown = draw(&mut card, &scene, &resources).rgba8;
            let expected = draw(&mut reference, &scene, &resources).rgba8;
            let off = furthest(&shown, &expected);
            assert!(off <= 1, "{width} {levels} {steps}: {off}");
        }
        // Without anything that lies it keeps no light, and without cover no land.
        let mut kept = |scene: &SceneBundle| {
            draw(&mut card, scene, &resources);
            let passes = card.cover.as_ref().unwrap();
            [passes.binding.is_some(), passes.land.is_some()]
        };
        let bare = changed(small, |cover| cover.amounts = [BARE; COVER_AREAS]);
        let quads = small.quads().iter().map(|quad| Quad {
            light: None,
            ..*quad
        });
        let none = rebuilt(small, SceneTables::default(), quads);
        assert_eq!(kept(small), [true; 2]);
        assert_eq!(kept(&bare), [false, true]);
        assert_eq!(kept(&none), [false; 2]);
    }
}
