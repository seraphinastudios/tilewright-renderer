// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! What the vertex shaders know of each quad.
//!
//! It lies in a texture that they read by the number of the vertex, and not in
//! vertex buffers. On WebGL2, wgpu sets every vertex attribute anew whenever the
//! pipeline changes, with five calls for each of up to fifteen, and a browser
//! that draws in another process pays for every call twice. WebGL2 has no
//! storage buffers. A record is also a third of the bytes that six vertices take.

use crate::{
    FLAG_ALIGNED, FLAG_GLOW, FLAG_HELD, FLAG_SHADED, FLAG_SPOT, FLAG_WATER, PreparedSprite,
    WgpuRenderer,
    cover::{self, CoverPasses, CoverViews},
    depth_value, effect_amount,
    light::LightTexture,
    pictures::Place,
    relief::light_of,
};
use bytemuck::{Pod, Zeroable};
use tilewright_render_api::Error;
use tilewright_render_resources::{
    SHADE_STEPS, holds_uvs, packed_shade, packed_way, shade_bounds, subpixel_position,
};
use tilewright_scene::{EdgeLine, Layer, Quad, QuadLight, QuadRelief, SceneBundle, TextureRect};

type Texel = [u32; 4];

/// Texels in a row, which every device has room for. A record of either kind
/// divides it, so none goes on in the next row. Must match `record` in the
/// shader.
const ACROSS: u32 = 2_048;
const TEXEL_BYTES: u32 = 16;
/// Textures that take turns, so that none is written while the graphics card
/// may still read it for one of the two frames before.
const TURNS: usize = 3;

/// A quad as `load` in the shader reads it, in texels of 16 bytes.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct QuadRecord {
    color: [f32; 4],
    glow_color: [f32; 4],
    screen_rect: [f32; 4],
    uv_rect: [f32; 4],
    depth: f32,
    effect: f32,
    grayscale: f32,
    /// [`FLAG_GLOW`], [`FLAG_ALIGNED`], [`FLAG_SHADED`], [`FLAG_SPOT`],
    /// [`FLAG_HELD`] and [`FLAG_WATER`], which takes over the two glow fields.
    /// A quad's line takes over the glow fields, the colour and the greyscale,
    /// and where a frame's rows lie for its cover the glow's radius. The sheet of
    /// its art is above these, from bit 8 on.
    flags: u32,
    frame: [u16; 4],
    light_tiles: [u16; 4],
    /// The ground plane's layer and the samples along a tile's side, which are
    /// 0 for a quad without light. The high bytes are [`cover::packed`].
    light_layer: [u16; 2],
    /// The first texel of its [`ReliefRecord`], if it has a relief map.
    relief: u32,
    shades: [u16; 4],
    corners: [Corner; 4],
    /// How far each corner is from the ground plane to the raised one.
    heights: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Corner {
    position: [f32; 2],
    uv: [f32; 2],
    glow_radius: [f32; 2],
    light_at: [f32; 2],
}

/// What a quad with a relief map has besides. These follow after all quads.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ReliefRecord {
    corners: [ReliefCorner; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ReliefCorner {
    /// Per colour, as [`packed_way`] stores it.
    ways: [[i16; 4]; 3],
    /// The map's origin and its sheet, the same at every corner.
    origin: [u16; 2],
    sheet: u32,
}

const QUAD_TEXELS: usize = std::mem::size_of::<QuadRecord>() / std::mem::size_of::<Texel>();
const RELIEF_TEXELS: usize = std::mem::size_of::<ReliefRecord>() / std::mem::size_of::<Texel>();

impl ReliefRecord {
    fn of(relief: &QuadRelief, map: Place) -> Self {
        // A map's part lies inside a texture, whose sides fit 16 bits.
        let origin =
            [0, 1].map(|axis| u16::try_from(map.origin[axis] + relief.origin[axis]).unwrap_or(0));
        Self {
            corners: relief.ways.map(|ways| ReliefCorner {
                ways: ways.map(packed_way),
                origin,
                sheet: map.sheet(),
            }),
        }
    }
}

/// The rows that a scene's records take, or an error if a texture with
/// `maximum` rows cannot hold them.
pub fn rows(scene: &SceneBundle, maximum: u32) -> Result<u32, Error> {
    let bent = scene.quads().iter().filter(|quad| quad.relief.is_some());
    rows_of(scene.quads().len(), bent.count(), maximum)
}

fn rows_of(quads: usize, bent: usize, maximum: u32) -> Result<u32, Error> {
    let texels = |count: usize, each: usize| count.checked_mul(each);
    texels(quads, QUAD_TEXELS)
        .zip(texels(bent, RELIEF_TEXELS))
        .and_then(|(quads, bent)| quads.checked_add(bent))
        .and_then(|texels| u32::try_from(texels).ok())
        .map(|texels| texels.div_ceil(ACROSS).max(1))
        .filter(|rows| *rows <= maximum)
        .ok_or(Error::LimitExceeded)
}

/// The records of a scene's quads in order, then those of their relief maps.
/// With `smooth` edges, some quads hold their texture coordinates.
#[allow(clippy::cast_precision_loss)]
pub fn records(
    scene: &SceneBundle,
    prepared: &[PreparedSprite],
    smooth: bool,
) -> Result<Vec<Texel>, Error> {
    let quads = scene.quads();
    let viewport = scene.viewport();
    let across = 2.0 / viewport.width as f32;
    let down = viewport.height as f32;
    // A field has at most 4 steps.
    let steps = scene
        .light()
        .map_or(0, |field| u16::try_from(field.steps()).unwrap_or(0));
    // Only the pipelines for cover know anything of a kind.
    let lying = cover::lying(scene).is_some();
    let mut reliefs = Vec::new();
    let mut texels = Vec::with_capacity(quads.len() * QUAD_TEXELS);
    for (quad, prepared) in quads.iter().zip(prepared) {
        let line = scene.line_of(quad);
        let (glow_color, glow_radius, mut flags) =
            glow_fields(quad, line, prepared.cover.rows_origin());
        let (color, grayscale) = line.map_or((quad.color, quad.grayscale), |line| {
            (line.inner, line.light)
        });
        let snapped = Quad {
            positions: quad.positions.map(|point| point.map(subpixel_position)),
            ..*quad
        };
        let held = smooth && quad.layer != Layer::Interface && holds_uvs(quad);
        let shades = quad.shade.map(packed_shade);
        let [low, high] = if held {
            shade_bounds(shades.map(f32::from)).map(|shade| shade / SHADE_STEPS)
        } else {
            [0.0; 2]
        };
        // An aligned quad does not need its corners' texture coordinates, which
        // it gives.
        let rect = snapped.aligned_rect();
        let bounds = rect.filter(|_| held).map(|_| [low, high]);
        let (screen_rect, uv_rect) = rect.map_or(([low, high, 0.0, 0.0], [0.0; 4]), |rect| {
            flags |= FLAG_ALIGNED;
            (
                [rect.left, rect.top, rect.right, rect.bottom],
                [
                    rect.uv_min[0],
                    rect.uv_min[1],
                    rect.uv_max[0],
                    rect.uv_max[1],
                ],
            )
        });
        if held {
            flags |= FLAG_HELD;
        }
        if quad.spot {
            flags |= FLAG_SPOT;
        }
        if shades.iter().any(|shade| *shade != packed_shade(1.0)) {
            flags |= FLAG_SHADED;
        }
        let at = quad.light.map_or([[0.0; 3]; 4], |light| light.at);
        let corner = |corner: usize| {
            let [x, y] = snapped.positions[corner];
            Corner {
                position: [x.mul_add(across, -1.0), 1.0 - y * 2.0 / down],
                uv: bounds.unwrap_or(quad.uvs[corner]),
                glow_radius: glow_radius[corner],
                light_at: [at[corner][0], at[corner][1]],
            }
        };
        let relief = match scene.relief_of(quad).zip(prepared.relief) {
            Some((relief, map)) => {
                let place = quads.len() * QUAD_TEXELS + reliefs.len() * RELIEF_TEXELS;
                reliefs.push(ReliefRecord::of(relief, map));
                u32::try_from(place).map_err(|_| Error::LimitExceeded)?
            }
            None => 0,
        };
        texels.extend_from_slice(bytemuck::cast_slice(&[QuadRecord {
            color,
            glow_color,
            screen_rect,
            uv_rect,
            depth: depth_value(quad),
            effect: effect_amount(quad, scene.clock_millis()),
            grayscale,
            flags: flags | prepared.place.sheet() << 8,
            frame: halves(prepared.frame, prepared.place.origin)?,
            light_tiles: quad.light.map_or([0; 4], |light| light.tiles),
            light_layer: quad
                .light
                .map_or([0; 2], |light| light_layer(&light, steps, lying)),
            relief,
            shades,
            corners: [0, 1, 2, 3].map(corner),
            heights: at.map(|[_, _, height]| height),
        }]));
    }
    texels.extend_from_slice(bytemuck::cast_slice(&reliefs));
    Ok(texels)
}

/// A frame's origin, in art that begins at `art`, and its size. They fit 16 bits as
/// every texture's sides do.
fn halves(frame: TextureRect, [x, y]: [u32; 2]) -> Result<[u16; 4], Error> {
    let fields = [x + frame.x, y + frame.y, frame.width, frame.height].map(u16::try_from);
    let [Ok(left), Ok(top), Ok(width), Ok(height)] = fields else {
        return Err(Error::LimitExceeded);
    };
    Ok([left, top, width, height])
}

/// The ground plane's layer and the samples along a tile's side, with what lies
/// on the quad in the high bytes.
fn light_layer(light: &QuadLight, steps: u16, lying: bool) -> [u16; 2] {
    let [land, own] = if lying { cover::packed(light) } else { [0; 2] };
    [(light.level * 2) | land, steps | own]
}

/// The glow's colour and its radius at each corner, or what takes their place,
/// with the flag that says so.
const fn glow_fields(
    quad: &Quad,
    line: Option<&EdgeLine>,
    rows: [f32; 2],
) -> ([f32; 4], [[f32; 2]; 4], u32) {
    match (quad.glow, quad.water, line) {
        (Some(glow), ..) => (glow.color, [glow.radius_uv; 4], FLAG_GLOW),
        (None, None, Some(line)) => (line.color, [line.step_uv; 4], 0),
        (None, Some(water), _) => (
            [water.time, water.ripple, water.glint, 0.0],
            water.at,
            FLAG_WATER,
        ),
        (None, None, None) => ([0.0; 4], [rows; 4], 0),
    }
}

/// Textures for the records of the last frames, each bound with what else stays
/// the same for a whole frame.
pub struct RecordTextures {
    rows: u32,
    textures: [wgpu::Texture; TURNS],
    /// The bindings, once made, and the light and cover that all are for.
    bindings: [Option<wgpu::BindGroup>; TURNS],
    light: wgpu::TextureView,
    cover: CoverViews,
    next: usize,
}

impl RecordTextures {
    fn new(device: &wgpu::Device, rows: u32, light: &LightTexture, cover: &CoverViews) -> Self {
        let texture = |_| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Tilewright quad records"),
                size: extent(rows),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        Self {
            rows,
            textures: std::array::from_fn(texture),
            bindings: [const { None }; TURNS],
            light: light.view().clone(),
            cover: cover.clone(),
            next: 0,
        }
    }

    /// The cover that its bindings are for.
    #[cfg(test)]
    pub const fn cover(&self) -> &CoverViews {
        &self.cover
    }

    /// Bytes of all its textures.
    fn bytes(&self) -> u64 {
        u64::from(self.rows) * u64::from(ACROSS) * std::mem::size_of::<[Texel; TURNS]>() as u64
    }

    /// Writes a frame's records, for which there is room, into the texture whose
    /// turn it is, and returns what the frame binds.
    fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        (light, cover): (&LightTexture, &CoverViews),
        mut records: Vec<Texel>,
    ) -> Result<wgpu::BindGroup, Error> {
        if self.light != *light.view() || self.cover != *cover {
            self.light = light.view().clone();
            self.cover = cover.clone();
            self.bindings = [const { None }; TURNS];
        }
        let turn = self.next;
        self.next = (turn + 1) % TURNS;
        let texture = &self.textures[turn];
        if !records.is_empty() {
            // Whole rows take one write.
            records.resize(records.len().next_multiple_of(ACROSS as usize), [0; 4]);
            let rows =
                u32::try_from(records.len() / ACROSS as usize).map_err(|_| Error::LimitExceeded)?;
            queue.write_texture(
                texture.as_image_copy(),
                bytemuck::cast_slice(&records),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ACROSS * TEXEL_BYTES),
                    rows_per_image: Some(rows),
                },
                extent(rows),
            );
        }
        let binding = self.bindings[turn].get_or_insert_with(|| {
            let records = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let [land, pattern, told] = cover.resources();
            let resources = [
                wgpu::BindingResource::TextureView(&records),
                wgpu::BindingResource::TextureView(light.view()),
                light.place().as_entire_binding(),
                land,
                pattern,
                told,
            ];
            let entries = (0..).zip(resources);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Tilewright frame binding"),
                layout,
                entries: &entries
                    .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                    .collect::<Vec<_>>(),
            })
        });
        Ok(binding.clone())
    }
}

const fn extent(rows: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: ACROSS,
        height: rows,
        depth_or_array_layers: 1,
    }
}

/// The first bind group of every pipeline that draws quads or particles: what stays the same
/// for a whole frame. wgpu binds a group again after any before it changes, so
/// what changes with each draw comes after this one. All pipelines share the
/// layout, those too that do not read all of it, so that none binds it again.
pub fn create_frame_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let numbers = |view_dimension| wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Uint,
        view_dimension,
        multisampled: false,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let flat = numbers(wgpu::TextureViewDimension::D2);
    let layers = numbers(wgpu::TextureViewDimension::D2Array);
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Tilewright frame layout"),
        entries: &[
            entry(0, wgpu::ShaderStages::VERTEX, flat),
            // The light, and where it begins with the view's size for particles.
            entry(1, wgpu::ShaderStages::FRAGMENT, layers),
            entry(2, wgpu::ShaderStages::VERTEX_FRAGMENT, uniform),
            // The land, the pattern and the numbers of what lies.
            entry(3, wgpu::ShaderStages::FRAGMENT, layers),
            entry(4, wgpu::ShaderStages::FRAGMENT, flat),
            entry(5, wgpu::ShaderStages::FRAGMENT, uniform),
        ],
    })
}

/// What all draws of a frame's quads share.
pub struct FrameBinding {
    pub group: wgpu::BindGroup,
    /// Bytes allocated for the records this frame.
    pub allocated: u64,
    /// Bytes of the light field and the cover written this frame.
    pub uploaded: u64,
}

impl WgpuRenderer {
    /// Puts a scene's light field, its cover and [`records`] on the graphics card.
    /// Only what of the field and the cover is not there yet is written.
    pub(crate) fn ensure_frame(
        &mut self,
        scene: &SceneBundle,
        records: Vec<Texel>,
    ) -> Result<FrameBinding, Error> {
        let field = light_of(scene)
            .ok_or_else(|| Error::Internal("no light field for scenes without one".to_owned()))?;
        let light = match self.light.take().filter(|light| light.fits(field)) {
            Some(light) => light,
            None => LightTexture::new(&self.device, field),
        };
        let light = self.light.insert(light);
        let mut uploaded = light.write(&self.queue, field);
        let cover = match (&mut self.cover, cover::lying(scene)) {
            (Some(passes), Some(cover)) => passes.prepare(&self.device, &self.queue, cover),
            (Some(passes), None) => {
                passes.rest(scene);
                self.no_cover.clone()
            }
            (None, _) => self.no_cover.clone(),
        };
        uploaded += self.cover.as_mut().map_or(0, CoverPasses::take_uploaded);
        let rows = rows(scene, self.limits.maximum_dimension)?;
        let kept = self.records.take().filter(|kept| kept.rows >= rows);
        let (textures, allocated) = if let Some(kept) = kept {
            (kept, 0)
        } else {
            let rows = rows.next_power_of_two().min(self.limits.maximum_dimension);
            let made = RecordTextures::new(&self.device, rows, light, &cover);
            let bytes = made.bytes();
            (made, bytes)
        };
        let group = self.records.insert(textures).write(
            &self.device,
            &self.queue,
            &self.frame_layout,
            (light, &cover),
            records,
        )?;
        Ok(FrameBinding {
            group,
            allocated,
            uploaded,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{ACROSS, QUAD_TEXELS, RELIEF_TEXELS, rows_of};
    use tilewright_render_testkit::{QUAD_BYTES, RELIEF_BYTES};
    use tilewright_scene::SceneLimits;

    #[test]
    fn records_fill_whole_texels_and_never_go_on_in_the_next_row() {
        // The shader counts in these.
        assert_eq!((QUAD_TEXELS, RELIEF_TEXELS), (16, 8));
        assert_eq!((QUAD_TEXELS * 16) as u64, QUAD_BYTES);
        assert_eq!((RELIEF_TEXELS * 16) as u64, RELIEF_BYTES);
        assert!((ACROSS as usize).is_multiple_of(QUAD_TEXELS));
        assert!(include_str!("shader.wgsl").contains("const QUAD_TEXELS: u32 = 16u;"));
    }

    #[test]
    fn the_largest_scene_fits_every_device() {
        let most = SceneLimits::default().maximum_quads;
        let sides = wgpu::Limits::downlevel_webgl2_defaults().max_texture_dimension_2d;
        assert!(rows_of(most, most, sides).is_ok());
        assert_eq!(rows_of(0, 0, sides), Ok(1));
        assert_eq!(rows_of(128, 0, sides), Ok(1));
        assert_eq!(rows_of(128, 1, sides), Ok(2));
        assert_eq!(rows_of(sides as usize * 128, 0, sides), Ok(sides));
        assert!(rows_of(sides as usize * 128, 1, sides).is_err());
        assert!(rows_of(usize::MAX, 1, sides).is_err());
    }
}
