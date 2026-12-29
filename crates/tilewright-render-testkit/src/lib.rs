// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

mod atlas;
mod corpus;
mod cover;
#[cfg(test)]
mod cover_ground;
mod crowd;
mod effects;
#[cfg(test)]
mod figure_worlds;
#[cfg(test)]
mod ground_first;
#[cfg(test)]
mod ground_picture_tests;
mod ground_pictures;
mod hidden_line;
mod large_art;
mod large_seams;
#[cfg(test)]
mod model_tests;
mod models;
mod particles;
#[cfg(test)]
mod pivots;
mod relief;
mod rigs;
#[cfg(test)]
mod seams;
#[cfg(test)]
mod sheet_frames;
mod smooth;
mod solid;
mod solid_cases;
mod solid_compare;
#[cfg(test)]
mod solid_look_tests;
mod solid_street;
mod solid_world;
mod solid_yard;
mod storey_cut;
mod surfaces;
mod ui;
mod world;
pub use atlas::{
    ATLAS_FRAME_SIZE, ATLAS_ID, ATLAS_SHEET, atlas_digest, atlas_provider, atlas_resource,
    atlas_scene, character_sheet,
};
pub use corpus::corpus_maximum_rgba_channel_difference;
pub use cover::{
    CoverView, cover_frames_scene, cover_land_scene, cover_probe_digest, cover_provider,
    cover_relief_scene, cover_textures, cover_world_scene, with_cover,
};
pub use crowd::{
    CROWD_ATLAS_ID, CROWD_FRAME, CROWD_LAYER_IDS, CROWD_SHEET, CROWD_TILE, CROWD_TILES_ID, Crowd,
    CrowdSheets, crowd_provider, crowd_scene, crowd_textures,
};
pub use effects::{effects_world_scene, moving_effects_world_scene};
pub use ground_pictures::{
    covered_pictures_world_scene, lit_pictures_world_scene, pictures_world_scene,
};
pub use hidden_line::{NamedScenes, hidden_line_scenes, hidden_line_world_scene};
pub use large_art::large_art_world_scene;
pub use large_seams::{SeamCase, seam_cases};
pub use models::{
    arm_model, blades_model, box_model, model_probe, model_probe_digest, sleeve_model, stairs_model,
};
pub use particles::{art_and_quad_scenes, particles_scene};
pub use relief::{
    LEVEL_MAP_ID, RELIEF_ART_ID, RELIEF_MAP_ID, digest_of, level_map, leveled, relief_art,
    relief_map, relief_provider, relief_scene, with_quads, with_reliefs,
};
pub use rigs::{Build, creature_model, glove_model, person_model};
pub use smooth::smooth_world_scene;
pub use solid_cases::{FIRST_OBJECT, FIRST_PERSON, GROUND, SolidCase, SolidCases, draw_case};
pub use solid_compare::SolidDifference;
pub use solid_street::{SolidStreet, seen_from, solid_scene};
pub use solid_world::{
    ISOMETRIC_SCALE, ISOMETRIC_TURN, isometric_camera, solid_probe_digest, solid_world,
    solid_world_provider, solid_world_scene,
};
pub use solid_yard::SolidYard;
pub use storey_cut::storey_cut_world_scene;
pub use surfaces::surfaces_world_scene;
pub use ui::{UI_ATLAS_ID, UI_SOLID_ID, UI_WORLD_ID, shared_ui_provider, shared_ui_scene};
pub use world::{
    GroundArt, bloom_world_scene, contact_world_scene, faces_world_scene, facing_world_scene,
    fog_world_scene, grade_world_scene, graded_bloom_world_scene, ground_grid_provider,
    ground_grid_scene, ground_grid_view, iso_world_scene, levels_world_scene,
    lit_show_through_world_scene, lit_water_world_scene, lit_world_scene, pivot_world_scene,
    shapes_world_scene, show_through_world_scene, sky_world_scene, storeys_world_scene,
    terrain_world_scene, top_down_world_scene, water_world_scene, world_provider, world_texture,
};

use sha2::{Digest, Sha256};
use smooth::SmoothFrame;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, RwLock},
};
use tilewright_render_api::{
    Error as RenderError, FrameOutput, RecoveryMetrics, RenderRequest, Renderer, TargetDescriptor,
    TargetKind, TargetLimits,
};
use tilewright_render_resources::{
    COVER_LEVEL, DEFAULT_MAXIMUM_RESOURCE_BYTES, Error as ResourceError, MAXIMUM_MODEL_BYTES,
    MAXIMUM_SAMPLES, MAXIMUM_SCENE_TEXTURES, Model, ResourceBlob, ResourceProvider,
    ResourceRequest, Rgba8Image, SMOOTH_SAMPLES, Surface, add_working_set_bytes, bloom_rgba8,
    cover_cell, cover_here, cover_joint, cover_quad_rgba8, cover_row_index, cover_rows, covered,
    for_each_relief_pixel, frame_in_image, glow_rgba8, grade_rgba8, light_quad_rgba8, line_rgba8,
    quad_frame, quad_texel, relief_bend, relief_lean, relief_part, sample_light, sample_quad_rgba8,
    shade_quad_rgba8, vignette_rgba8,
};
use tilewright_scene::{
    CoverJoints, CoverKind, Digest256, EdgeLine, Layer, LightField, Quad, QuadRelief, ResourceId,
    Reveal, Sampling, SceneBundle, SceneCover, SceneLimits, SemanticId, Sprite, TextureIdentity,
    TextureRect, Viewport,
};

/// Bytes the shared WGPU renderer keeps of each quad for a frame: 16 texels of
/// four numbers of 32 bits.
pub const QUAD_BYTES: u64 = 256;

/// Bytes it keeps besides of each quad with a relief map: three ways of four
/// `i16` for each corner, and the map's origin.
pub const RELIEF_BYTES: u64 = 128;
/// The decoded textures of one scene, loaded when first asked for.
pub(crate) struct Images<'a> {
    resources: &'a dyn ResourceProvider,
    loaded: HashMap<TextureIdentity, Arc<Rgba8Image>>,
    models: HashMap<TextureIdentity, Arc<Model>>,
    /// The rows of [`cover_rows`], for the frames that need them.
    rows: HashMap<(TextureIdentity, TextureRect), Arc<[u8]>>,
    bytes: u64,
}

impl<'a> Images<'a> {
    fn new(resources: &'a dyn ResourceProvider) -> Self {
        Self {
            resources,
            loaded: HashMap::new(),
            models: HashMap::new(),
            rows: HashMap::new(),
            bytes: 0,
        }
    }

    pub(crate) fn get(&mut self, key: TextureIdentity) -> Result<Arc<Rgba8Image>, RenderError> {
        if let Some(image) = self.loaded.get(&key) {
            return Ok(image.clone());
        }
        let blob = self
            .resources
            .load(ResourceRequest {
                id: key.0,
                revision: key.1,
                digest: key.2,
                maximum_bytes: DEFAULT_MAXIMUM_RESOURCE_BYTES,
            })
            .map_err(|error| RenderError::Resource(error.to_string()))?;
        charge_before_decoding(self.bytes, &blob)?;
        let image = Arc::new(
            Rgba8Image::decode(&blob, 8_192, 16_777_216)
                .map_err(|error| RenderError::Resource(error.to_string()))?,
        );
        self.bytes = add_working_set_bytes(self.bytes, image.pixels().len() as u64)
            .map_err(|_| RenderError::LimitExceeded)?;
        self.loaded.insert(key, image.clone());
        Ok(image)
    }

    /// The rows of a frame of a loaded texture, worked out once. They count as a
    /// texture of a byte for each texel does.
    fn rows(
        &mut self,
        key: TextureIdentity,
        image: &Rgba8Image,
        frame: TextureRect,
    ) -> Result<Arc<[u8]>, RenderError> {
        if let Some(rows) = self.rows.get(&(key, frame)) {
            return Ok(rows.clone());
        }
        let bytes = u64::from(frame.width) * u64::from(frame.height);
        self.bytes =
            add_working_set_bytes(self.bytes, bytes).map_err(|_| RenderError::LimitExceeded)?;
        let rows: Arc<[u8]> = cover_rows(image, frame).into();
        self.rows.insert((key, frame), rows.clone());
        Ok(rows)
    }

    /// A model file, which counts as a texture of its length does.
    pub(crate) fn model(&mut self, key: TextureIdentity) -> Result<Arc<Model>, RenderError> {
        if let Some(model) = self.models.get(&key) {
            return Ok(model.clone());
        }
        let blob = self
            .resources
            .load(ResourceRequest {
                id: key.0,
                revision: key.1,
                digest: key.2,
                maximum_bytes: MAXIMUM_MODEL_BYTES,
            })
            .map_err(resource_error)?;
        self.bytes = add_working_set_bytes(self.bytes, blob.bytes().len() as u64)
            .map_err(|_| RenderError::LimitExceeded)?;
        let model = Model::read(blob.bytes());
        let model = Arc::new(model.map_err(|error| RenderError::Resource(error.to_string()))?);
        self.models.insert(key, model.clone());
        Ok(model)
    }
}

/// Bytes the shared WGPU backend sends for each particle.
pub const PARTICLE_BYTES: u64 = 32;

#[derive(Default)]
pub struct FakeResourceProvider {
    blobs: RwLock<BTreeMap<(ResourceId, u64), Vec<u8>>>,
}

impl FakeResourceProvider {
    /// Inserts a versioned immutable blob.
    ///
    /// # Errors
    /// Returns [`ResourceError::Unavailable`] if another test poisoned the lock.
    pub fn insert(
        &self,
        id: ResourceId,
        revision: u64,
        bytes: Vec<u8>,
    ) -> Result<(), ResourceError> {
        self.blobs
            .write()
            .map_err(|_| ResourceError::Unavailable)?
            .insert((id, revision), bytes);
        Ok(())
    }
}

impl ResourceProvider for FakeResourceProvider {
    fn load(&self, request: ResourceRequest) -> Result<ResourceBlob, ResourceError> {
        request.validate()?;
        let bytes = self
            .blobs
            .read()
            .map_err(|_| ResourceError::Unavailable)?
            .get(&(request.id, request.revision))
            .cloned()
            .ok_or(ResourceError::NotFound)?;
        ResourceBlob::for_request(request, bytes)
    }
}

/// Deterministic software reference used by contract tests. It is intentionally
/// simple: sprites are solid, half-open rectangles in logical pixel space.
pub struct ReferenceRenderer {
    target: TargetDescriptor,
    /// Where the samples of a pixel lie, if edges are smooth.
    samples: Vec<[i64; 2]>,
}

/// Programmable renderer double for consumer lifecycle and failure tests.
pub struct FakeRenderer {
    target: TargetDescriptor,
    responses: VecDeque<Result<FrameOutput, RenderError>>,
    rendered_revisions: Vec<u64>,
}

impl FakeRenderer {
    /// Creates a fake with an explicit validated target.
    ///
    /// # Errors
    /// Returns a target error when the descriptor exceeds default limits.
    pub fn new(target: TargetDescriptor) -> Result<Self, RenderError> {
        Ok(Self {
            target: target.validate(TargetLimits::default())?,
            responses: VecDeque::new(),
            rendered_revisions: Vec::new(),
        })
    }

    pub fn push_response(&mut self, response: Result<FrameOutput, RenderError>) {
        self.responses.push_back(response);
    }

    #[must_use]
    pub fn rendered_revisions(&self) -> &[u64] {
        &self.rendered_revisions
    }
}

impl Renderer for FakeRenderer {
    fn target(&self) -> TargetDescriptor {
        self.target
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        self.target = TargetDescriptor {
            width,
            height,
            ..self.target
        }
        .validate(TargetLimits::default())?;
        Ok(())
    }

    fn render(&mut self, request: RenderRequest<'_>) -> Result<FrameOutput, RenderError> {
        self.rendered_revisions.push(request.scene.revision());
        self.responses.pop_front().unwrap_or_else(|| {
            Err(RenderError::Internal(
                "fake response queue is empty".to_owned(),
            ))
        })
    }
}

impl ReferenceRenderer {
    /// Creates a bounded renderer-neutral reference target.
    ///
    /// # Errors
    /// Returns a target error when the descriptor is invalid.
    pub fn new(target: TargetDescriptor) -> Result<Self, RenderError> {
        Ok(Self {
            target: target.validate(TargetLimits::default())?,
            samples: Vec::new(),
        })
    }

    /// Draws the world with the four samples a pixel of a renderer whose
    /// option for smooth edges is on. The semantic, depth and coverage planes
    /// stay those of pixel centres.
    pub fn set_smooth_edges(&mut self, on: bool) {
        self.set_samples(if on { &SMOOTH_SAMPLES } else { &[] });
    }

    /// Draws the world with these samples a pixel, at most 256, as
    /// [`SMOOTH_SAMPLES`] lists them; with none, as without smooth edges.
    pub fn set_samples(&mut self, samples: &[[i64; 2]]) {
        self.samples = samples[..samples.len().min(MAXIMUM_SAMPLES)].to_vec();
    }
}

impl Renderer for ReferenceRenderer {
    fn target(&self) -> TargetDescriptor {
        self.target
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), RenderError> {
        self.target = TargetDescriptor {
            width,
            height,
            ..self.target
        }
        .validate(TargetLimits::default())?;
        Ok(())
    }

    #[allow(clippy::too_many_lines)] // One frame, step by step.
    fn render(&mut self, request: RenderRequest<'_>) -> Result<FrameOutput, RenderError> {
        if request.scene.viewport().width != self.target.width
            || request.scene.viewport().height != self.target.height
        {
            return Err(RenderError::InvalidTarget);
        }
        let pixel_count = pixel_count(self.target.width, self.target.height)?;
        let clear = color_to_rgba8(request.scene.clear_color());
        let mut output = FrameOutput {
            width: self.target.width,
            height: self.target.height,
            rgba8: clear.repeat(pixel_count),
            semantic_ids: vec![0; pixel_count],
            depth: vec![i16::MIN; pixel_count],
            coverage: vec![0; pixel_count],
            solid: None,
            metrics: RecoveryMetrics::default(),
        };
        // The same per-scene texture bound as every other renderer, checked
        // before any resource is loaded.
        if request.scene.textures().len() > MAXIMUM_SCENE_TEXTURES {
            return Err(RenderError::LimitExceeded);
        }
        let mut images = Images::new(request.resources.as_ref());
        // The textures of particles are loaded and checked before any quad's.
        let runs = particles::prepare(request.scene, &mut images)?;
        let mut runs = runs.iter().peekable();
        let world = request.scene.world_quads();
        if let Some(solid) = request.scene.solid() {
            let most = SceneLimits::default().maximum_raster_samples;
            // It is finished before it is made larger.
            solid::draw(request.scene, solid, &mut images, &mut output, most)?;
        }
        // Where art that may show through what covers it is in sight.
        let mut marks = vec![false; pixel_count];
        // A solid world has samples of its own, and no quads that need more.
        let samples = match request.scene.solid() {
            Some(_) => &[],
            None => self.samples.as_slice(),
        };
        let mut smooth = SmoothFrame::new(samples, clear, pixel_count);
        for (index, quad) in request.scene.quads().iter().enumerate() {
            particles::draw_before(index, &mut runs, &mut output, &mut smooth);
            if index == world {
                smooth.resolve(&mut output.rgba8);
                finish_painted(&mut output, request.scene);
            }
            let image = images.get(quad.texture())?;
            let frame = quad_frame(quad, &image).map_err(resource_error)?;
            // A quad's map is loaded and checked right after its art.
            let relief = request.scene.relief_of(quad).map(|relief| {
                let map = images.get(relief.texture())?;
                let part = Some(relief_part(relief, frame));
                let part =
                    frame_in_image(part, map.width(), map.height()).map_err(resource_error)?;
                Ok::<_, RenderError>((relief, map, part))
            });
            let relief = relief.transpose()?;
            let cover = quad.light.zip(request.scene.cover());
            let cover = cover.and_then(|(light, cover)| Some((cover, cover.kind_of(&light)?)));
            let cover = cover.map(|(cover, kind)| {
                let rows = (kind.joints == CoverJoints::Rows)
                    .then(|| images.rows(quad.texture(), &image, frame));
                let rows = rows.transpose()?;
                Ok::<_, RenderError>(QuadLies { cover, kind, rows })
            });
            let cover = cover.transpose()?;
            let art = QuadArt {
                quad,
                image: &image,
                frame,
                relief: relief
                    .as_ref()
                    .map(|(relief, map, part)| (*relief, map.as_ref(), *part)),
                line: request.scene.line_of(quad),
                cover,
                field: request.scene.light().map(Arc::as_ref),
                clock_millis: request.scene.clock_millis(),
            };
            raster_quad(&mut output, &mut marks, &art);
            if index < world {
                smooth.draw(&art, [self.target.width, self.target.height]);
            }
        }
        particles::draw_before(
            request.scene.quads().len(),
            &mut runs,
            &mut output,
            &mut smooth,
        );
        if world == request.scene.quads().len() {
            smooth.resolve(&mut output.rgba8);
            finish_painted(&mut output, request.scene);
        }
        output.metrics.frames_submitted = 1;
        output.metrics.resource_requests = (images.loaded.len() + images.models.len()) as u64;
        output.metrics.uploaded_bytes = images.bytes;
        output.metrics.vertex_count = (request.scene.quads().len() as u64) * 6;
        let quads = request.scene.quads();
        let bent = quads.iter().filter(|quad| quad.relief.is_some()).count() as u64;
        output.metrics.vertex_allocation_bytes = quads.len() as u64 * QUAD_BYTES
            + bent * RELIEF_BYTES
            + request.scene.particles().len() as u64 * PARTICLE_BYTES;
        output.metrics.target_allocation_bytes = (pixel_count as u64) * 11 + smooth.allocated();
        output.validate()?;
        Ok(output)
    }
}

#[allow(clippy::needless_pass_by_value)] // For `map_err`.
fn resource_error(error: ResourceError) -> RenderError {
    RenderError::Resource(error.to_string())
}

/// Finishes a painted world. A solid one is finished already.
fn finish_painted(output: &mut FrameOutput, scene: &SceneBundle) {
    if scene.solid().is_none() {
        finish(
            &mut output.rgba8,
            output.width,
            scene,
            scene.bloom(),
            scene.vignette(),
        );
    }
}

/// Adds the scene's bloom, if any, and the vignette to what is drawn so far, then
/// grades it.
fn finish(
    rgba8: &mut [u8],
    width: u32,
    scene: &SceneBundle,
    bloom: Option<tilewright_scene::Bloom>,
    vignette: Option<tilewright_scene::Vignette>,
) {
    let height = u32::try_from(rgba8.len() / 4 / (width as usize).max(1)).unwrap_or(0);
    if let Some(bloom) = bloom {
        bloom_rgba8(rgba8, width, height, &bloom);
    }
    if let Some(vignette) = vignette {
        vignette_rgba8(rgba8, width, &vignette);
    }
    if let Some(grade) = scene.grade() {
        grade_rgba8(rgba8, &grade);
    }
}

/// Charges a blob's pixel payload (the envelope after its 12-byte header)
/// to the working set before any pixels are decoded.
fn charge_before_decoding(uploaded_bytes: u64, blob: &ResourceBlob) -> Result<(), RenderError> {
    let payload = (blob.bytes().len() as u64).saturating_sub(12);
    add_working_set_bytes(uploaded_bytes, payload)
        .map(|_| ())
        .map_err(|_| RenderError::LimitExceeded)
}

fn pixel_count(width: u32, height: u32) -> Result<usize, RenderError> {
    usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or(RenderError::LimitExceeded)
}

/// What can lie on a quad.
struct QuadLies<'a> {
    cover: &'a SceneCover,
    kind: &'a CoverKind,
    /// The rows of the quad's frame, if its kind asks for them.
    rows: Option<Arc<[u8]>>,
}

/// One quad and what it is drawn with.
struct QuadArt<'a> {
    quad: &'a Quad,
    image: &'a Rgba8Image,
    frame: TextureRect,
    relief: Option<(&'a QuadRelief, &'a Rgba8Image, TextureRect)>,
    line: Option<&'a EdgeLine>,
    cover: Option<QuadLies<'a>>,
    field: Option<&'a LightField>,
    clock_millis: u64,
}

impl QuadArt<'_> {
    /// What it draws at a texture coordinate: its colour and what its corners
    /// give there, or `None` for nothing, which leaves marks alone.
    fn drawn(&self, pixel: [u32; 2], u: f32, v: f32, surface: Surface) -> Option<[u8; 4]> {
        let Some(line) = self.line else {
            let color = self.color(pixel, u, v, surface);
            return (color[3] != 0).then_some(color);
        };
        let light = self
            .quad
            .light
            .zip(self.field)
            .map_or([1.0, 1.0, 1.0, 0.0], |(light, field)| {
                sample_light(field, &light, surface.light)
            });
        line_rgba8(
            self.image,
            self.frame,
            u,
            v,
            line,
            light,
            self.quad.sampling,
        )
    }

    /// The colour of what lies on the quad at a pixel, if anything does.
    fn lies(&self, pixel: [u32; 2], u: f32, v: f32, surface: &Surface) -> Option<[u8; 3]> {
        let QuadLies { cover, kind, rows } = self.cover.as_ref()?;
        let light = self.quad.light?;
        let here = cover_here(cover, &light, surface.light);
        let joint = match (kind.joints, rows) {
            (CoverJoints::Rows, Some(rows)) => rows[cover_row_index(self.frame, u, v)],
            (CoverJoints::Dark, _) => {
                let sampling = self.quad.sampling;
                cover_joint(sample_quad_rgba8(self.image, self.frame, u, v, sampling))
            }
            _ => 0,
        };
        let way = light.cover.way();
        let cell = cover_cell(cover, pixel);
        covered(joint, cell, way, COVER_LEVEL, here, kind, &cover.look)
    }

    fn color(&self, pixel: [u32; 2], u: f32, v: f32, surface: Surface) -> [u8; 4] {
        let (quad, image, frame) = (self.quad, self.image, self.frame);
        if let Some(glow) = quad.glow {
            return glow_rgba8(image, frame, u, v, &glow, quad.sampling);
        }
        let texel = quad_texel(image, frame, u, v, quad, &surface);
        let mut light = quad
            .light
            .zip(self.field)
            .map(|(light, field)| sample_light(field, &light, surface.light));
        if let Some((_, map, part)) = self.relief {
            let point = relief_lean(map, part, u, v, quad.sampling);
            let bend = relief_bend(point, surface.ways);
            let light = light.get_or_insert([1.0, 1.0, 1.0, 0.0]);
            for (light, bend) in light.iter_mut().zip(bend) {
                *light *= bend;
            }
        }
        if let Some(color) = self.lies(pixel, u, v, &surface) {
            let light = light.unwrap_or([1.0, 1.0, 1.0, 0.0]);
            let shade = surface.shade;
            return cover_quad_rgba8(color, texel, quad, shade, light, self.clock_millis);
        }
        match light {
            Some(light) => light_quad_rgba8(texel, quad, surface.shade, light, self.clock_millis),
            None => shade_quad_rgba8(texel, quad, surface.shade, self.clock_millis),
        }
    }
}

fn raster_quad(output: &mut FrameOutput, marks: &mut [bool], art: &QuadArt<'_>) {
    let quad = art.quad;
    for_each_relief_pixel(
        quad,
        art.relief.map(|(relief, ..)| relief),
        output.width,
        output.height,
        |x, y, index, u, v, surface| {
            if let Some(source) = art.drawn([x, y], u, v, surface) {
                if !quad.leaves_marks() {
                    if marks[index] && quad.reveal == Reveal::Copy {
                        return;
                    }
                    marks[index] = quad.reveal != Reveal::None;
                }
                blend(&mut output.rgba8[index * 4..index * 4 + 4], source);
                if quad.pickable {
                    output.semantic_ids[index] = quad.semantic_id.0;
                    output.depth[index] = quad.depth;
                    output.coverage[index] = source[3];
                }
            }
        },
    );
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn color_to_rgba8(color: [f32; 4]) -> [u8; 4] {
    color.map(|channel| (channel.mul_add(255.0, 0.5)).floor() as u8)
}

fn blend(destination: &mut [u8], source: [u8; 4]) {
    let alpha = u32::from(source[3]);
    let inverse = 255 - alpha;
    for channel in 0..3 {
        destination[channel] = u8::try_from(
            (u32::from(source[channel]) * alpha + u32::from(destination[channel]) * inverse + 127)
                / 255,
        )
        .expect("8-bit blend channel remains in range");
    }
    destination[3] = u8::try_from(alpha + (u32::from(destination[3]) * inverse + 127) / 255)
        .expect("8-bit alpha remains in range");
}

/// Wraps row-major RGBA8 pixels in the `ATX1` texture envelope and returns
/// the envelope with its SHA-256 digest.
#[must_use]
pub fn texture_envelope(width: u32, height: u32, pixels: &[[u8; 4]]) -> (Vec<u8>, Digest256) {
    let mut bytes = Vec::with_capacity(12 + pixels.len() * 4);
    bytes.extend_from_slice(b"ATX1");
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    for pixel in pixels {
        bytes.extend_from_slice(pixel);
    }
    let digest = Digest256(Sha256::digest(&bytes).into());
    (bytes, digest)
}

#[must_use]
pub fn synthetic_digest() -> Digest256 {
    Digest256(Sha256::digest(synthetic_resource()).into())
}

#[must_use]
pub fn synthetic_resource() -> &'static [u8] {
    b"ATX1\x02\x00\x00\x00\x02\x00\x00\x00\xff\xff\xff\xff\xff\x40\x20\xff\x20\xff\x80\xc0\x20\x60\xff\x40"
}

/// Creates a provider containing every resource used by synthetic scenes.
///
/// # Errors
/// Returns a provider availability error if its internal test lock is poisoned.
pub fn synthetic_provider() -> Result<Arc<FakeResourceProvider>, ResourceError> {
    let provider = Arc::new(FakeResourceProvider::default());
    provider.insert(ResourceId(1), 1, synthetic_resource().to_vec())?;
    Ok(provider)
}

/// Builds the repository-owned visual contract scene at an explicit size.
///
/// # Errors
/// Returns a scene validation error for dimensions outside scene bounds.
#[must_use = "synthetic scene construction can fail"]
#[allow(clippy::cast_precision_loss)]
pub fn synthetic_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    SceneBundle::new(
        1,
        375,
        Viewport {
            width,
            height,
            scale_milli: 1_000,
        },
        [0.02, 0.03, 0.05, 1.0],
        [
            Sprite {
                semantic_id: SemanticId(1),
                resource_id: ResourceId(1),
                resource_revision: 1,
                resource_digest: synthetic_digest(),
                frame: None,
                x: 1.0,
                y: 1.0,
                width: (width / 2).max(1) as f32,
                height: (height / 2).max(1) as f32,
                depth: 0,
                painter_order: 0,
                color: [0.85, 0.12, 0.18, 1.0],
                sampling: Sampling::Nearest,
                layer: Layer::World,
            },
            Sprite {
                semantic_id: SemanticId(2),
                resource_id: ResourceId(1),
                resource_revision: 1,
                resource_digest: synthetic_digest(),
                frame: None,
                x: (width / 3) as f32,
                y: (height / 3) as f32,
                width: (width / 2).max(1) as f32,
                height: (height / 2).max(1) as f32,
                depth: 1,
                painter_order: 1,
                color: [0.1, 0.55, 0.95, 0.75],
                sampling: Sampling::Linear,
                layer: Layer::Effect,
            },
            Sprite {
                semantic_id: SemanticId(3),
                resource_id: ResourceId(1),
                resource_revision: 1,
                resource_digest: synthetic_digest(),
                frame: None,
                x: -1.25,
                y: height.saturating_sub(3) as f32,
                width: width.saturating_add(2) as f32,
                height: 2.5,
                depth: 0,
                painter_order: 0,
                color: [0.95, 0.95, 0.75, 0.8],
                sampling: Sampling::Nearest,
                layer: Layer::Interface,
            },
        ],
        SceneLimits::default(),
    )
}

/// Builds a bounded high-density batching and allocation scenario.
///
/// # Errors
/// Returns a scene validation error if requested dimensions cannot contain the
/// fixed 1,024-sprite scenario.
#[allow(clippy::cast_precision_loss)]
pub fn dense_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    let mut sprites = Vec::with_capacity(1_024);
    for index in 0..1_024_u32 {
        let column = index % 32;
        let row = index / 32;
        let depth = i16::try_from(index % 17).map_err(|_| tilewright_scene::Error::InvalidValue)?;
        sprites.push(Sprite {
            semantic_id: SemanticId(index + 1),
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: synthetic_digest(),
            frame: None,
            x: (column * 4) as f32,
            y: (row * 4) as f32,
            width: 4.0,
            height: 4.0,
            depth,
            painter_order: index,
            color: [0.55, 0.7, 0.9, 0.9],
            sampling: if index % 2 == 0 {
                Sampling::Nearest
            } else {
                Sampling::Linear
            },
            layer: if index % 11 == 0 {
                Layer::Effect
            } else {
                Layer::World
            },
        });
    }
    SceneBundle::new(
        2,
        375,
        Viewport {
            width,
            height,
            scale_milli: 1_000,
        },
        [0.01, 0.01, 0.02, 1.0],
        sprites,
        SceneLimits::default(),
    )
}

/// Builds a synthetic structural/tall/multipart/fog/cutaway/UI contract scene.
///
/// # Errors
/// Returns a scene validation error for dimensions below the fixture contract.
pub fn structural_scene(width: u32, height: u32) -> Result<SceneBundle, tilewright_scene::Error> {
    if width < 32 || height < 32 {
        return Err(tilewright_scene::Error::InvalidValue);
    }
    let digest = synthetic_digest();
    SceneBundle::new(
        3,
        375,
        Viewport {
            width,
            height,
            scale_milli: 1_500,
        },
        [0.04, 0.05, 0.08, 1.0],
        [
            fixture_sprite(1, [3.0, 20.0, 26.0, 5.0], -2, 0, Layer::World, digest),
            fixture_sprite(2, [8.0, 7.0, 5.0, 20.0], -1, 1, Layer::World, digest),
            fixture_sprite(3, [13.0, 11.0, 5.0, 16.0], 0, 2, Layer::World, digest),
            fixture_sprite(4, [18.0, 15.0, 5.0, 12.0], 1, 3, Layer::World, digest),
            fixture_sprite(5, [23.0, 19.0, 5.0, 8.0], 2, 4, Layer::World, digest),
            Sprite {
                color: [0.35, 0.55, 0.8, 0.28],
                sampling: Sampling::Linear,
                ..fixture_sprite(6, [-2.0, 9.5, 36.0, 14.0], 3, 0, Layer::Effect, digest)
            },
            Sprite {
                color: [1.0, 0.92, 0.55, 0.65],
                ..fixture_sprite(7, [10.0, 4.0, 12.0, 6.0], 4, 1, Layer::Effect, digest)
            },
            Sprite {
                color: [0.12, 0.15, 0.2, 0.92],
                ..fixture_sprite(8, [0.0, 27.0, 32.0, 5.0], 0, 0, Layer::Interface, digest)
            },
            Sprite {
                color: [0.95, 0.95, 0.9, 1.0],
                ..fixture_sprite(9, [35.0, 26.0, 2.0, 6.0], 1, 1, Layer::Interface, digest)
            },
            Sprite {
                color: [0.95, 0.95, 0.9, 1.0],
                ..fixture_sprite(10, [41.0, 26.0, 2.0, 6.0], 1, 2, Layer::Interface, digest)
            },
            Sprite {
                color: [0.95, 0.95, 0.9, 1.0],
                ..fixture_sprite(11, [35.0, 28.0, 8.0, 2.0], 1, 3, Layer::Interface, digest)
            },
        ],
        SceneLimits::default(),
    )
}

fn fixture_sprite(
    semantic_id: u32,
    bounds: [f32; 4],
    depth: i16,
    painter_order: u32,
    layer: Layer,
    digest: Digest256,
) -> Sprite {
    Sprite {
        semantic_id: SemanticId(semantic_id),
        resource_id: ResourceId(1),
        resource_revision: 1,
        resource_digest: digest,
        frame: None,
        x: bounds[0],
        y: bounds[1],
        width: bounds[2],
        height: bounds[3],
        depth,
        painter_order,
        color: [0.85, 0.75, 0.6, 1.0],
        sampling: Sampling::Nearest,
        layer,
    }
}

#[must_use]
pub const fn offscreen_target(width: u32, height: u32) -> TargetDescriptor {
    TargetDescriptor {
        kind: TargetKind::Offscreen,
        width,
        height,
        backend: tilewright_render_api::BackendPreference::Automatic,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        FakeRenderer, FakeResourceProvider, ReferenceRenderer, offscreen_target,
        synthetic_provider, synthetic_scene,
    };
    use sha2::{Digest, Sha256};
    use std::sync::Arc;
    use tilewright_render_api::{Error, RenderRequest, Renderer};
    use tilewright_render_resources::{
        Error as ResourceError, ResourceBlob, ResourceProvider, ResourceRequest,
    };
    use tilewright_scene::{Digest256, ResourceId, SceneBundle, SceneLimits};

    struct FailingProvider(ResourceError);

    impl ResourceProvider for FailingProvider {
        fn load(&self, _request: ResourceRequest) -> Result<ResourceBlob, ResourceError> {
            Err(self.0)
        }
    }

    #[test]
    fn scenes_naming_too_many_textures_never_reach_a_renderer() {
        use tilewright_scene::{Layer, Quad, Sampling, SemanticId, Viewport};
        let quads = |count: u32| {
            (0..count).map(|index| Quad {
                semantic_id: SemanticId(index + 1),
                part: 0,
                resource_id: ResourceId(u64::from(index) + 1),
                resource_revision: 1,
                resource_digest: Digest256([1; 32]),
                frame: None,
                positions: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                depth: 0,
                painter_order: index,
                color: [1.0; 4],
                grayscale: 0.0,
                glow: None,
                shade: [1.0; 4],
                light: None,
                spot: false,
                water: None,
                relief: None,
                reveal: tilewright_scene::Reveal::None,
                line: None,
                pickable: true,
                sampling: Sampling::Nearest,
                layer: Layer::World,
            })
        };
        let viewport = Viewport {
            width: 4,
            height: 4,
            scale_milli: 1_000,
        };
        // The scene contract itself enforces the bound the renderers share.
        assert_eq!(
            SceneBundle::from_quads(
                1,
                0,
                viewport,
                [0.0; 4],
                quads(4_097),
                SceneLimits::default()
            ),
            Err(tilewright_scene::Error::LimitExceeded)
        );
        // At the bound, the reference requests each texture once (here the
        // provider refuses the first).
        let scene = SceneBundle::from_quads(
            1,
            0,
            viewport,
            [0.0; 4],
            quads(4_096),
            SceneLimits::default(),
        )
        .unwrap();
        let result = ReferenceRenderer::new(offscreen_target(4, 4))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: Arc::new(FailingProvider(ResourceError::NotFound)),
            });
        assert!(matches!(result, Err(Error::Resource(_))));
    }

    #[test]
    fn the_working_set_is_charged_before_decoding() {
        use tilewright_render_resources::DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES as BUDGET;
        // A 2 × 2 envelope carries 16 bytes of pixels after its header.
        let bytes = super::synthetic_resource().to_vec();
        let blob = ResourceBlob::for_request(
            ResourceRequest {
                id: ResourceId(1),
                revision: 1,
                digest: Digest256(Sha256::digest(&bytes).into()),
                maximum_bytes: bytes.len(),
            },
            bytes,
        )
        .unwrap();
        assert!(super::charge_before_decoding(BUDGET - 16, &blob).is_ok());
        assert_eq!(
            super::charge_before_decoding(BUDGET - 15, &blob),
            Err(Error::LimitExceeded)
        );
    }

    #[test]
    fn reference_output_is_exact_and_repeatable() {
        let scene = synthetic_scene(16, 16).unwrap();
        let request = RenderRequest {
            scene: &scene,
            resources: synthetic_provider().unwrap(),
        };
        let first = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(request.clone())
            .unwrap();
        let second = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(request)
            .unwrap();
        assert_eq!(first, second);
        assert!(first.semantic_ids.contains(&1));
        assert!(first.semantic_ids.contains(&2));
    }

    #[test]
    fn missing_and_digest_mismatched_resources_fail_closed() {
        let scene = synthetic_scene(16, 16).unwrap();
        let missing = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: Arc::new(FakeResourceProvider::default()),
            })
            .unwrap_err();
        assert!(matches!(missing, Error::Resource(message) if message.contains("NotFound")));

        let provider = Arc::new(FakeResourceProvider::default());
        provider
            .insert(ResourceId(1), 1, b"wrong bytes".to_vec())
            .unwrap();
        let mismatch = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: provider,
            })
            .unwrap_err();
        assert!(matches!(mismatch, Error::Resource(message) if message.contains("DigestMismatch")));

        let corrupt_bytes = b"not-an-atx1-texture".to_vec();
        let digest = Digest256(Sha256::digest(&corrupt_bytes).into());
        let mut quads = scene.quads().to_vec();
        for quad in &mut quads {
            quad.resource_digest = digest;
        }
        let corrupt_scene = SceneBundle::from_quads(
            scene.revision(),
            scene.clock_millis(),
            scene.viewport(),
            scene.clear_color(),
            quads,
            SceneLimits::default(),
        )
        .unwrap();
        let corrupt_provider = Arc::new(FakeResourceProvider::default());
        corrupt_provider
            .insert(ResourceId(1), 1, corrupt_bytes)
            .unwrap();
        let corrupt = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(RenderRequest {
                scene: &corrupt_scene,
                resources: corrupt_provider,
            })
            .unwrap_err();
        assert!(matches!(corrupt, Error::Resource(message) if message.contains("InvalidFormat")));

        let oversized = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(RenderRequest {
                scene: &scene,
                resources: Arc::new(FailingProvider(ResourceError::LimitExceeded)),
            })
            .unwrap_err();
        assert!(matches!(oversized, Error::Resource(message) if message.contains("LimitExceeded")));
    }

    #[test]
    fn programmable_fake_records_requests_and_failures() {
        let scene = synthetic_scene(4, 4).unwrap();
        let request = RenderRequest {
            scene: &scene,
            resources: synthetic_provider().unwrap(),
        };
        let recovered = ReferenceRenderer::new(offscreen_target(4, 4))
            .unwrap()
            .render(request.clone())
            .unwrap();
        let mut fake = FakeRenderer::new(offscreen_target(4, 4)).unwrap();
        fake.push_response(Err(Error::SurfaceUnavailable));
        fake.push_response(Err(Error::SurfaceLost));
        fake.push_response(Err(Error::DeviceLost));
        fake.push_response(Ok(recovered.clone()));
        assert_eq!(fake.render(request.clone()), Err(Error::SurfaceUnavailable));
        assert_eq!(fake.render(request.clone()), Err(Error::SurfaceLost));
        assert_eq!(fake.render(request.clone()), Err(Error::DeviceLost));
        assert_eq!(fake.render(request), Ok(recovered));
        assert_eq!(fake.rendered_revisions(), [1, 1, 1, 1]);
    }
}
