// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

#![forbid(unsafe_code)]

mod cover;
mod finish;
mod land;
mod light;
mod particles;
mod relief;
mod smooth;

use bytemuck::{Pod, Zeroable};
use cover::{CoverPasses, CoveredArt, CoveredQuad};
use finish::{FinishFrame, FinishPasses};
use light::LightTexture;
use particles::{ParticleDraws, ParticlePasses, key_of_run};
use relief::ReliefVertex;
use smooth::{SmoothDraws, SmoothEdges};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Waker},
};
use tilewright_render_api::{
    BackendPreference, Error, FrameOutput, RecoveryMetrics, RenderRequest, Renderer,
    TargetDescriptor, TargetKind, TargetLimits,
};
use tilewright_render_resources::{
    DEFAULT_MAXIMUM_RESOURCE_BYTES, DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES,
    MAXIMUM_SCENE_TEXTURES, ResourceBlob, ResourceProvider, ResourceRequest, Rgba8Image,
    SHADE_STEPS, add_working_set_bytes, check_particle_frames, cover_rows, for_each_quad_pixel,
    frame_in_image, holds_uvs, packed_shade, relief_part, sample_quad_rgba8, shade_bounds,
    shade_quad_rgba8, subpixel_position,
};
use tilewright_scene::{
    Layer, LightField, Quad, QuadRelief, Reveal, Sampling, SceneBundle, TextureRect,
};

const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
/// The cache holds at most one scene's distinct textures.
const MAXIMUM_CACHED_TEXTURES: usize = MAXIMUM_SCENE_TEXTURES;
type TextureKey = tilewright_scene::TextureIdentity;
/// A target's format, the channels drawn, what is read and the samples a pixel.
type PipelineKey = (wgpu::TextureFormat, wgpu::ColorWrites, Inputs, u32);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdapterDescription {
    pub name: String,
    pub driver: String,
    pub backend: String,
    pub device_type: String,
    pub maximum_texture_dimension_2d: u32,
    pub maximum_buffer_size: u64,
    pub startup_micros: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PresentationDescription {
    pub width: u32,
    pub height: u32,
    pub format: String,
    pub reconfigured: bool,
    /// The surface no longer matches its configuration exactly; an owned
    /// surface is reconfigured before its next frame.
    pub suboptimal: bool,
}

pub struct WgpuRenderer {
    target: TargetDescriptor,
    instance: wgpu::Instance,
    adapter_handle: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: Pipelines,
    surface_pipelines: HashMap<wgpu::TextureFormat, Pipelines>,
    /// Pipelines for scenes with light, for quads with a relief map and for
    /// smooth edges, made when first needed.
    lit_pipelines: HashMap<PipelineKey, Pipelines>,
    /// Pipelines for scenes that show art through what covers it, made when
    /// first needed.
    marking_pipelines: HashMap<PipelineKey, MarkingPipelines>,
    /// Pipelines for quads with a line, made when first needed.
    line_pipelines: HashMap<PipelineKey, Pipelines>,
    light_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    /// Nearest and linear samplers shared by every texture's bindings.
    samplers: [wgpu::Sampler; 2],
    adapter: AdapterDescription,
    metrics: RecoveryMetrics,
    offscreen: Option<OffscreenTarget>,
    surface_depth: Option<SurfaceDepthTarget>,
    vertices: Option<VertexCache>,
    light_vertices: Option<VertexCache>,
    relief_vertices: Option<VertexCache>,
    light: Option<LightTexture>,
    /// What quads with cover draw with, made when a scene first has cover, even if
    /// nothing lies yet.
    cover: Option<CoverPasses>,
    /// Passes for scenes with bloom, a vignette or a grade, made when first needed.
    finish: Option<FinishPasses>,
    /// What particles draw with, made when a scene first has any.
    particles: Option<ParticlePasses>,
    /// The option for smooth edges.
    smooth: SmoothEdges,
    textures: HashMap<TextureKey, TextureCacheEntry>,
    texture_bytes: u64,
    /// Target bounds narrowed to what the device was created with.
    limits: TargetLimits,
    /// A surface the renderer owns, such as a browser canvas.
    owned_surface: Option<OwnedSurface>,
    /// Device loss and uncaptured GPU errors; every later frame fails once
    /// either is reported.
    health: Arc<DeviceHealth>,
    /// Command buffers submitted, so tests can tell a frame was submitted.
    #[cfg(test)]
    submissions: std::sync::atomic::AtomicU64,
}

/// What is known about the device's health. wgpu's device-lost callback, a
/// lost WebGL2 canvas context and [`LossSignal`] mark it lost. wgpu reports
/// validation and out-of-memory errors no call returned as uncaptured
/// errors. Natively and on WebGL2 they arrive during the call and would
/// otherwise panic, which in a browser traps the whole WebAssembly module;
/// browsers' WebGPU reports them later, so a later frame fails.
#[derive(Default)]
struct DeviceHealth {
    lost: AtomicBool,
    /// The first uncaptured error.
    error: Mutex<Option<String>>,
}

impl DeviceHealth {
    fn mark_lost(&self) {
        self.lost.store(true, Ordering::Release);
    }

    fn record(&self, error: &wgpu::Error) {
        if let Ok(mut recorded) = self.error.lock()
            && recorded.is_none()
        {
            *recorded = Some(error.to_string());
        }
    }

    /// [`Error::DeviceLost`] once lost, else [`Error::Internal`] once an
    /// uncaptured error left GPU objects invalid.
    fn check(&self) -> Result<(), Error> {
        if self.lost.load(Ordering::Acquire) {
            return Err(Error::DeviceLost);
        }
        let recorded = self
            .error
            .lock()
            .map_err(|_| Error::Internal("device health lock poisoned".to_owned()))?;
        match recorded.as_ref() {
            Some(error) => Err(Error::Internal(format!(
                "uncaptured GPU error; recreate the renderer: {error}"
            ))),
            None => Ok(()),
        }
    }
}

/// Marks a renderer lost from outside it. A wait in progress, such as a
/// browser readback, then ends with [`Error::DeviceLost`] at its next poll,
/// and so does every later frame. A browser owner signals it when it is
/// destroyed while a readback holds the renderer.
#[derive(Clone)]
pub struct LossSignal(Arc<DeviceHealth>);

impl LossSignal {
    pub fn mark_lost(&self) {
        self.0.mark_lost();
    }
}

impl std::fmt::Debug for LossSignal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("LossSignal").finish_non_exhaustive()
    }
}

/// A presentation surface created with the renderer, and its configuration
/// once the first frame has been presented at the current size.
struct OwnedSurface {
    surface: wgpu::Surface<'static>,
    state: SurfaceState,
    /// The browser canvas behind the surface, once watched.
    #[cfg(target_arch = "wasm32")]
    canvas: Option<OwnedCanvas>,
}

/// A browser canvas the renderer draws into.
#[cfg(target_arch = "wasm32")]
enum CanvasElement {
    Html(web_sys::HtmlCanvasElement),
    Offscreen(web_sys::OffscreenCanvas),
}

/// An owned canvas, and its WebGL2 context when wgpu draws with WebGL2.
/// wgpu reports no loss for WebGL2: its fences never signal on a lost
/// context, so a readback would wait forever. The context reports it
/// synchronously instead.
#[cfg(target_arch = "wasm32")]
struct OwnedCanvas {
    element: CanvasElement,
    webgl2: Option<js_sys::Object>,
}

#[cfg(target_arch = "wasm32")]
impl CanvasElement {
    /// The canvas's WebGL2 context. Call it only once wgpu has created the
    /// surface: on a canvas without a context it would create one, and a
    /// canvas holding a WebGPU context returns none.
    fn webgl2(&self) -> Option<js_sys::Object> {
        match self {
            Self::Html(canvas) => canvas.get_context("webgl2"),
            Self::Offscreen(canvas) => canvas.get_context("webgl2"),
        }
        .ok()
        .flatten()
    }
}

/// Whether a WebGL2 context reports itself lost.
#[cfg(target_arch = "wasm32")]
fn webgl2_lost(context: &js_sys::Object) -> bool {
    call_method(context, "isContextLost").is_some_and(|lost| lost.is_truthy())
}

#[cfg(target_arch = "wasm32")]
impl OwnedCanvas {
    fn new(element: CanvasElement) -> Self {
        let webgl2 = element.webgl2();
        Self { element, webgl2 }
    }

    fn size(&self) -> (u32, u32) {
        match &self.element {
            CanvasElement::Html(canvas) => (canvas.width(), canvas.height()),
            CanvasElement::Offscreen(canvas) => (canvas.width(), canvas.height()),
        }
    }

    fn context_lost(&self) -> bool {
        self.webgl2.as_ref().is_some_and(webgl2_lost)
    }
}

/// Calls `object[name]()`, or `None` if that throws or is not a function.
#[cfg(target_arch = "wasm32")]
fn call_method(object: &wasm_bindgen::JsValue, name: &str) -> Option<wasm_bindgen::JsValue> {
    use wasm_bindgen::{JsCast, JsValue};
    js_sys::Reflect::get(object, &JsValue::from_str(name))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?
        .call0(object)
        .ok()
}

/// Browsers keep a device and its memory until garbage collection: wgpu's
/// browser objects free nothing when dropped. A dropped renderer destroys
/// its device at once. Its canvas keeps its WebGL2 context, so a later
/// renderer can draw on the same canvas; the browser frees the context
/// with the canvas.
#[cfg(target_arch = "wasm32")]
impl Drop for WgpuRenderer {
    fn drop(&mut self) {
        self.health.mark_lost();
        self.device.destroy();
    }
}

/// Whether an owned surface's configuration can be reused.
enum SurfaceState {
    /// Never configured at the current size: on creation and after a resize,
    /// which counts its own reconfiguration.
    Unconfigured,
    Configured(wgpu::SurfaceConfiguration),
    /// The last frame was suboptimal or the surface was lost; configuring it
    /// again is a recovery and counts as a reconfiguration.
    Invalidated,
}

impl SurfaceState {
    /// The configuration to reuse at `width` × `height`, if any, leaving the
    /// state [`SurfaceState::Unconfigured`] or [`SurfaceState::Invalidated`].
    fn take_matching(&mut self, width: u32, height: u32) -> Option<wgpu::SurfaceConfiguration> {
        match std::mem::replace(self, Self::Unconfigured) {
            Self::Configured(configuration)
                if configuration.width == width && configuration.height == height =>
            {
                Some(configuration)
            }
            Self::Invalidated => {
                *self = Self::Invalidated;
                None
            }
            Self::Configured(_) | Self::Unconfigured => None,
        }
    }
}

struct OffscreenTarget {
    size: wgpu::Extent3d,
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    readback: wgpu::Buffer,
    unpadded_row: u32,
    padded_row: u32,
}

struct TextureCacheEntry {
    image: Arc<Rgba8Image>,
    view: wgpu::TextureView,
    /// The rows of its frames, and what it draws with where something can lie.
    covered: CoveredArt,
    nearest: wgpu::BindGroup,
    linear: wgpu::BindGroup,
}

#[cfg(test)]
impl TextureCacheEntry {
    /// The same art under another name.
    fn again(&self) -> Self {
        Self {
            image: self.image.clone(),
            view: self.view.clone(),
            covered: CoveredArt::default(),
            nearest: self.nearest.clone(),
            linear: self.linear.clone(),
        }
    }
}

struct SurfaceDepthTarget {
    size: wgpu::Extent3d,
    view: wgpu::TextureView,
}

/// What a scene with light or relief draws with besides any other.
struct LightBinding {
    field: wgpu::BindGroup,
    /// The field and what lies, if anything can.
    cover: Option<wgpu::BindGroup>,
    vertices: wgpu::Buffer,
    /// The vertices of the quads with a relief map, if there are any.
    relief: Option<wgpu::Buffer>,
    /// Bytes allocated for the vertices this frame.
    allocated: u64,
    /// Bytes of the field written this frame.
    uploaded: u64,
}

struct VertexCache {
    buffer: wgpu::Buffer,
    capacity: u64,
}

impl WgpuRenderer {
    /// Creates a native renderer for offscreen targets and borrowed window
    /// surfaces, blocking until the device is ready.
    ///
    /// # Errors
    /// Returns a typed target, adapter, or device creation error.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(target: TargetDescriptor) -> Result<Self, Error> {
        pollster::block_on(Self::new_async(target))
    }

    /// Creates a renderer for offscreen targets. In browsers this never
    /// blocks; natively, adapter and device creation run on the calling
    /// thread when the future is first polled. Browsers cannot create a
    /// WebGL2 device without a canvas; use [`WgpuRenderer::with_canvas`]
    /// there.
    ///
    /// # Errors
    /// Returns a typed target, adapter, or device creation error.
    pub async fn new_async(target: TargetDescriptor) -> Result<Self, Error> {
        Self::create(target, None, || false).await
    }

    /// Creates a renderer that owns a surface on a browser canvas and
    /// presents to it with [`WgpuRenderer::present`]. The target must be a
    /// window or embedded target; its size is the canvas's drawing-buffer
    /// size.
    ///
    /// # Errors
    /// Returns a typed target, surface, adapter, or device creation error, and
    /// [`Error::DeviceLost`] for a canvas whose WebGL2 context is lost.
    #[cfg(target_arch = "wasm32")]
    pub async fn with_canvas(
        target: TargetDescriptor,
        canvas: web_sys::HtmlCanvasElement,
    ) -> Result<Self, Error> {
        let element = CanvasElement::Html(canvas.clone());
        let mut renderer = Self::create(target, Some(wgpu::SurfaceTarget::Canvas(canvas)), || {
            element.webgl2().as_ref().is_some_and(webgl2_lost)
        })
        .await?;
        renderer.watch_canvas(element)?;
        Ok(renderer)
    }

    /// Creates a renderer that owns a surface on an `OffscreenCanvas`, as in
    /// a worker. See [`WgpuRenderer::with_canvas`].
    ///
    /// # Errors
    /// Returns a typed target, surface, adapter, or device creation error, and
    /// [`Error::DeviceLost`] for a canvas whose WebGL2 context is lost.
    #[cfg(target_arch = "wasm32")]
    pub async fn with_offscreen_canvas(
        target: TargetDescriptor,
        canvas: web_sys::OffscreenCanvas,
    ) -> Result<Self, Error> {
        let element = CanvasElement::Offscreen(canvas.clone());
        let mut renderer = Self::create(
            target,
            Some(wgpu::SurfaceTarget::OffscreenCanvas(canvas)),
            || element.webgl2().as_ref().is_some_and(webgl2_lost),
        )
        .await?;
        renderer.watch_canvas(element)?;
        Ok(renderer)
    }

    #[cfg(target_arch = "wasm32")]
    fn watch_canvas(&mut self, element: CanvasElement) -> Result<(), Error> {
        let owned = self.owned_surface.as_mut().ok_or(Error::InvalidTarget)?;
        owned.canvas = Some(OwnedCanvas::new(element));
        Ok(())
    }

    /// `context_lost` reports, once the surface exists, whether its canvas's
    /// WebGL2 context is lost. It is generic so that natively, where it is
    /// `|| false`, the future stays `Send`.
    async fn create(
        target: TargetDescriptor,
        surface: Option<wgpu::SurfaceTarget<'static>>,
        context_lost: impl Fn() -> bool,
    ) -> Result<Self, Error> {
        let startup = Stopwatch::start();
        let target = target.validate(TargetLimits::default())?;
        if surface.is_some() && target.kind == TargetKind::Offscreen {
            return Err(Error::InvalidTarget);
        }
        let (instance, surface, adapter_handle, device, queue, adapter) =
            initialize_gpu(target.backend, surface, context_lost, startup).await?;
        let health = Arc::new(DeviceHealth::default());
        let lost = Arc::clone(&health);
        device.set_device_lost_callback(move |_reason, _message| lost.mark_lost());
        let failed = Arc::clone(&health);
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| failed.record(&error)));
        let limits = TargetLimits {
            maximum_dimension: device.limits().max_texture_dimension_2d,
            ..TargetLimits::default()
        };
        let target = target.validate(limits)?;
        let smooth = SmoothEdges::new(&adapter_handle);
        let texture_layout = create_texture_layout(&device);
        let light_layout = create_light_layout(&device);
        let samplers = [
            create_sampler(&device, wgpu::FilterMode::Nearest),
            create_sampler(&device, wgpu::FilterMode::Linear),
        ];
        let pipelines = create_pipelines(
            &device,
            [&texture_layout, &light_layout, &texture_layout],
            Inputs::Plain,
            OUTPUT_FORMAT,
            wgpu::ColorWrites::ALL,
            Marks::Keep,
            1,
        );
        // wgpu-core reports pipeline-creation errors as uncaptured errors.
        health.check()?;
        Ok(Self {
            target,
            instance,
            adapter_handle,
            device,
            queue,
            pipelines,
            surface_pipelines: HashMap::new(),
            lit_pipelines: HashMap::new(),
            marking_pipelines: HashMap::new(),
            line_pipelines: HashMap::new(),
            light_layout,
            texture_layout,
            samplers,
            adapter,
            metrics: RecoveryMetrics::default(),
            offscreen: None,
            surface_depth: None,
            vertices: None,
            light_vertices: None,
            relief_vertices: None,
            light: None,
            cover: None,
            finish: None,
            particles: None,
            smooth,
            textures: HashMap::new(),
            texture_bytes: 0,
            limits,
            owned_surface: surface.map(|surface| OwnedSurface {
                surface,
                state: SurfaceState::Unconfigured,
                #[cfg(target_arch = "wasm32")]
                canvas: None,
            }),
            health,
            #[cfg(test)]
            submissions: std::sync::atomic::AtomicU64::new(0),
        })
    }

    #[must_use]
    pub fn adapter(&self) -> &AdapterDescription {
        &self.adapter
    }

    #[must_use]
    pub const fn metrics(&self) -> RecoveryMetrics {
        self.metrics
    }

    /// The largest texture side the device accepts: its 2D texture limit,
    /// which on the web is at most 8,192.
    #[must_use]
    pub const fn maximum_texture_dimension(&self) -> u32 {
        self.limits.maximum_dimension
    }

    /// Submits one frame's commands.
    fn submit(&self, encoder: wgpu::CommandEncoder) {
        self.queue.submit(Some(encoder.finish()));
        #[cfg(test)]
        self.submissions.fetch_add(1, Ordering::Relaxed);
    }

    /// A handle that marks this renderer lost from outside it; see
    /// [`LossSignal`].
    #[must_use]
    pub fn loss_signal(&self) -> LossSignal {
        LossSignal(Arc::clone(&self.health))
    }

    /// Renders the same scene/material path directly into a native surface and
    /// presents it using this renderer's existing adapter, device, and queue.
    ///
    /// # Errors
    /// Returns a typed target, surface, resource, or backend error. Timeout and
    /// occlusion are reported as unavailable frames; outdated surfaces are
    /// reconfigured and retried once.
    pub fn present_surface<'window, S>(
        &mut self,
        source: S,
        request: &RenderRequest<'_>,
    ) -> Result<PresentationDescription, Error>
    where
        S: wgpu::rwh::HasWindowHandle + wgpu::rwh::HasDisplayHandle + Send + Sync + 'window,
    {
        let started = Stopwatch::start();
        self.check_presentable(request)?;
        let surface = self
            .instance
            .create_surface(source)
            .map_err(|error| Error::Internal(error.to_string()))?;
        let configuration = self.surface_configuration(&surface)?;
        surface.configure(&self.device, &configuration);
        // Acquiring from a surface whose configuration failed panics.
        self.check_device()?;
        self.present_configured(&surface, &configuration, request, started)
    }

    /// Renders the scene into the surface this renderer owns, such as its
    /// browser canvas, and presents it. The surface is configured on first
    /// use and again after each resize.
    ///
    /// # Errors
    /// Returns [`Error::InvalidTarget`] when the renderer owns no surface or
    /// the scene does not match the target, and otherwise a typed surface,
    /// resource, or backend error as [`WgpuRenderer::present_surface`] does.
    pub fn present(
        &mut self,
        request: &RenderRequest<'_>,
    ) -> Result<PresentationDescription, Error> {
        let started = Stopwatch::start();
        self.check_presentable(request)?;
        let mut owned = self.owned_surface.take().ok_or(Error::InvalidTarget)?;
        // Configuring sets the canvas's drawing-buffer size. A size set on
        // the canvas directly no longer matches the depth target, so the
        // surface is configured again, back to the renderer's size.
        #[cfg(target_arch = "wasm32")]
        if let (SurfaceState::Configured(configuration), Some(canvas)) =
            (&owned.state, &owned.canvas)
            && canvas.size() != (configuration.width, configuration.height)
        {
            owned.state = SurfaceState::Invalidated;
        }
        let result = (|| {
            let configuration = if let Some(configuration) = owned
                .state
                .take_matching(self.target.width, self.target.height)
            {
                configuration
            } else {
                let configuration = self.surface_configuration(&owned.surface)?;
                owned.surface.configure(&self.device, &configuration);
                // Acquiring from a surface whose configuration failed panics.
                self.health.check()?;
                // Initial and resize configurations are not recoveries;
                // `resize` counts its own.
                if matches!(owned.state, SurfaceState::Invalidated) {
                    self.metrics.surface_reconfigurations += 1;
                }
                owned.state = SurfaceState::Unconfigured;
                configuration
            };
            let presented =
                self.present_configured(&owned.surface, &configuration, request, started);
            // A suboptimal or lost surface is reconfigured before the next
            // frame; any other outcome, skipped frames and scene errors
            // included, leaves the configuration valid.
            owned.state = match &presented {
                Ok(description) if description.suboptimal => SurfaceState::Invalidated,
                Err(Error::SurfaceLost) => SurfaceState::Invalidated,
                _ => SurfaceState::Configured(configuration),
            };
            presented
        })();
        self.owned_surface = Some(owned);
        // A context lost during the frame drew nothing: report it now, with
        // the canvas back in place to ask.
        self.check_device()?;
        result
    }

    /// [`Error::DeviceLost`] once the device is lost, and
    /// [`Error::Internal`] once an uncaptured GPU error was reported.
    fn check_device(&self) -> Result<(), Error> {
        #[cfg(target_arch = "wasm32")]
        if self
            .owned_surface
            .as_ref()
            .and_then(|owned| owned.canvas.as_ref())
            .is_some_and(OwnedCanvas::context_lost)
        {
            self.health.mark_lost();
        }
        self.health.check()
    }

    fn check_presentable(&self, request: &RenderRequest<'_>) -> Result<(), Error> {
        self.check_device()?;
        if !matches!(self.target.kind, TargetKind::Window | TargetKind::Embedded)
            || request.scene.viewport().width != self.target.width
            || request.scene.viewport().height != self.target.height
        {
            return Err(Error::InvalidTarget);
        }
        Ok(())
    }

    fn present_configured(
        &mut self,
        surface: &wgpu::Surface<'_>,
        configuration: &wgpu::SurfaceConfiguration,
        request: &RenderRequest<'_>,
        started: Stopwatch,
    ) -> Result<PresentationDescription, Error> {
        let acquire = |renderer: &mut Self| {
            let (frame, reconfigured, suboptimal) =
                renderer.acquire_surface_frame(surface, configuration)?;
            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            Ok(((frame, reconfigured, suboptimal), view))
        };
        let (encoder, (frame, reconfigured, suboptimal), work) =
            self.encode_presented(request, configuration.format, acquire)?;
        self.submit(encoder);
        self.queue.present(frame);
        // WebGL2 reports errors while the frame is encoded and submitted.
        self.check_device()?;
        self.record(work, started);
        Ok(PresentationDescription {
            width: self.target.width,
            height: self.target.height,
            format: format!("{:?}", configuration.format),
            reconfigured,
            suboptimal,
        })
    }

    /// Encodes a frame that ends in the view `acquire` gives, whose texture has
    /// `format`.
    fn encode_presented<Frame>(
        &mut self,
        request: &RenderRequest<'_>,
        format: wgpu::TextureFormat,
        acquire: impl FnOnce(&mut Self) -> Result<(Frame, wgpu::TextureView), Error>,
    ) -> Result<(wgpu::CommandEncoder, Frame, FrameWork), Error> {
        // The device must be able to hold the vertex stream before any
        // resource is loaded or the cache changes. The scene is prepared
        // before a frame is acquired, so a scene that fails presents nothing:
        // an acquired WebGPU canvas texture is presented even if dropped.
        self.check_vertex_stream(request.scene)?;
        let (prepared, run_uploads) =
            self.prepare_sprites(request.scene, request.resources.as_ref())?;
        self.smooth.check(format);
        let vertices = vertices(request.scene, &prepared, self.smooth.on())?;
        let pipelines = self.scene_pipelines(request.scene, format, wgpu::ColorWrites::COLOR, 1);
        let (smooth, smooth_allocated) =
            self.ensure_smooth(request.scene, format, wgpu::ColorWrites::COLOR);
        let (frame, view) = acquire(self)?;
        // Uploaded only for a frame that draws: a skipped frame submits
        // nothing, and wgpu frees staged writes only at the next submission.
        // The stream fits: `check_vertex_stream` applied the same bound.
        let (vertex_buffer, vertex_allocation_bytes) = self.ensure_vertex_buffer(&vertices)?;
        let light = self.ensure_light(request.scene)?;
        let finish = self.ensure_finish(request.scene, format, wgpu::ColorWrites::COLOR);
        let particles = self.ensure_particles(request.scene, format, wgpu::ColorWrites::COLOR)?;
        let (depth_view, depth_allocated) = self.ensure_surface_depth();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Tilewright surface frame encoder"),
            });
        // Presented frames are opaque on every backend: surface pipelines
        // never write alpha, and the clear writes 1, so a WebGL2 canvas,
        // whose context keeps alpha, composites like an opaque WebGPU one.
        let [red, green, blue, _] = request.scene.clear_color();
        encode_frame(
            &mut encoder,
            &pipelines,
            &view,
            &depth_view,
            &SceneDraws {
                vertices: &vertex_buffer,
                light: light.as_ref(),
                sprites: &prepared,
                particles: particles.as_ref(),
                smooth: smooth.as_ref(),
            },
            finish.as_ref(),
            [red, green, blue, 1.0],
        )?;
        let work = FrameWork {
            resource_requests: prepared
                .iter()
                .map(|sprite| u64::from(sprite.resource_requests))
                .sum::<u64>()
                + run_uploads.len() as u64,
            uploaded_bytes: prepared
                .iter()
                .map(|sprite| sprite.uploaded_bytes)
                .chain(run_uploads)
                .try_fold(
                    light.as_ref().map_or(0, |light| light.uploaded),
                    u64::checked_add,
                )
                .ok_or(Error::LimitExceeded)?,
            vertex_count: vertices.len() as u64,
            vertex_allocation_bytes: vertex_allocation_bytes
                + light.as_ref().map_or(0, |light| light.allocated)
                + particles.map_or(0, |particles| particles.allocated),
            target_allocation_bytes: if depth_allocated {
                u64::from(self.target.width)
                    .checked_mul(u64::from(self.target.height))
                    .and_then(|pixels| pixels.checked_mul(4))
                    .ok_or(Error::LimitExceeded)?
            } else {
                0
            } + smooth_allocated
                + finish.map_or(0, |finish| finish.frame.allocated),
            readback_bytes: 0,
        };
        Ok((encoder, frame, work))
    }

    fn surface_configuration(
        &self,
        surface: &wgpu::Surface<'_>,
    ) -> Result<wgpu::SurfaceConfiguration, Error> {
        let capabilities = surface.get_capabilities(&self.adapter_handle);
        let format = capabilities
            .formats
            .iter()
            .copied()
            .find(|format| !format.is_srgb())
            .or_else(|| capabilities.formats.first().copied())
            .ok_or_else(|| Error::BackendUnavailable("surface exposes no formats".to_owned()))?;
        let present_mode = if capabilities
            .present_modes
            .contains(&wgpu::PresentMode::Fifo)
        {
            wgpu::PresentMode::Fifo
        } else {
            *capabilities.present_modes.first().ok_or_else(|| {
                Error::BackendUnavailable("surface exposes no presentation modes".to_owned())
            })?
        };
        let alpha_mode = *capabilities.alpha_modes.first().ok_or_else(|| {
            Error::BackendUnavailable("surface exposes no alpha modes".to_owned())
        })?;
        Ok(wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: self.target.width,
            height: self.target.height,
            present_mode,
            alpha_mode,
            view_formats: Vec::new(),
            desired_maximum_frame_latency: 2,
        })
    }

    fn acquire_surface_frame(
        &mut self,
        surface: &wgpu::Surface<'_>,
        configuration: &wgpu::SurfaceConfiguration,
    ) -> Result<(wgpu::SurfaceTexture, bool, bool), Error> {
        // Returns the frame, whether the surface was reconfigured, and
        // whether it is suboptimal and should be reconfigured after this
        // frame.
        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => Ok((frame, false, false)),
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Ok((frame, false, true)),
            wgpu::CurrentSurfaceTexture::Outdated => {
                surface.configure(&self.device, configuration);
                self.metrics.surface_reconfigurations += 1;
                self.check_device()?;
                match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame) => Ok((frame, true, false)),
                    wgpu::CurrentSurfaceTexture::Suboptimal(frame) => Ok((frame, true, true)),
                    _ => Err(Error::SurfaceLost),
                }
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                self.metrics.skipped_frames += 1;
                Err(Error::SurfaceUnavailable)
            }
            wgpu::CurrentSurfaceTexture::Lost => Err(Error::SurfaceLost),
            other @ wgpu::CurrentSurfaceTexture::Validation => Err(Error::Internal(format!(
                "surface acquisition failed: {other:?}"
            ))),
        }
    }

    /// What a scene draws with into a target of `format`: the offscreen
    /// format if it writes every channel. With bloom or a grade, a surface
    /// takes only the interface, which needs no marks.
    fn scene_pipelines(
        &mut self,
        scene: &SceneBundle,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
        samples: u32,
    ) -> ScenePipelines {
        let draws_world = writes == wgpu::ColorWrites::ALL || !has_finish(scene);
        let marks = scene.reveals() && draws_world;
        let (plain, inputs) = if scene.light().is_some() {
            let plain = self.ensure_lit_pipelines(format, writes, Inputs::Lit, samples);
            (plain, Inputs::Lit)
        } else if samples > 1 {
            let plain = self.ensure_lit_pipelines(format, writes, Inputs::Plain, samples);
            (plain, Inputs::Plain)
        } else if writes == wgpu::ColorWrites::ALL {
            (self.pipelines.clone(), Inputs::Plain)
        } else {
            (self.ensure_surface_pipelines(format), Inputs::Plain)
        };
        let set = |renderer: &mut Self, inputs| PipelineSet {
            plain: renderer.ensure_lit_pipelines(format, writes, inputs, samples),
            marking: marks
                .then(|| renderer.ensure_marking_pipelines(format, writes, inputs, samples)),
        };
        ScenePipelines {
            plain: PipelineSet {
                plain,
                marking: marks
                    .then(|| self.ensure_marking_pipelines(format, writes, inputs, samples)),
            },
            relief: relief::has_relief(scene).then(|| set(self, Inputs::Relief)),
            cover: cover::inputs(scene).map(|inputs| Some(set(self, inputs?))),
            // Few scenes have any, and all others draw as if there were none.
            lines: (marks && !scene.lines().is_empty())
                .then(|| self.ensure_line_pipelines(format, writes, inputs, samples)),
        }
    }

    fn ensure_line_pipelines(
        &mut self,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
        inputs: Inputs,
        samples: u32,
    ) -> Pipelines {
        let layouts = bind_layouts(
            [&self.texture_layout, &self.light_layout],
            self.cover.as_ref(),
            inputs,
        );
        self.line_pipelines
            .entry((format, writes, inputs, samples))
            .or_insert_with(|| {
                create_pipelines(
                    &self.device,
                    layouts,
                    inputs,
                    format,
                    writes,
                    Marks::Line,
                    samples,
                )
            })
            .clone()
    }

    fn ensure_marking_pipelines(
        &mut self,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
        inputs: Inputs,
        samples: u32,
    ) -> MarkingPipelines {
        let layouts = bind_layouts(
            [&self.texture_layout, &self.light_layout],
            self.cover.as_ref(),
            inputs,
        );
        self.marking_pipelines
            .entry((format, writes, inputs, samples))
            .or_insert_with(|| {
                let create = |marks| {
                    create_pipelines(
                        &self.device,
                        layouts,
                        inputs,
                        format,
                        writes,
                        marks,
                        samples,
                    )
                };
                MarkingPipelines {
                    write: create(Marks::Write),
                    copy: create(Marks::Copy),
                }
            })
            .clone()
    }

    fn ensure_surface_pipelines(&mut self, format: wgpu::TextureFormat) -> Pipelines {
        let layouts = [
            &self.texture_layout,
            &self.light_layout,
            &self.texture_layout,
        ];
        self.surface_pipelines
            .entry(format)
            .or_insert_with(|| {
                create_pipelines(
                    &self.device,
                    layouts,
                    Inputs::Plain,
                    format,
                    wgpu::ColorWrites::COLOR,
                    Marks::Keep,
                    1,
                )
            })
            .clone()
    }

    fn ensure_lit_pipelines(
        &mut self,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
        inputs: Inputs,
        samples: u32,
    ) -> Pipelines {
        let layouts = bind_layouts(
            [&self.texture_layout, &self.light_layout],
            self.cover.as_ref(),
            inputs,
        );
        self.lit_pipelines
            .entry((format, writes, inputs, samples))
            .or_insert_with(|| {
                create_pipelines(
                    &self.device,
                    layouts,
                    inputs,
                    format,
                    writes,
                    Marks::Keep,
                    samples,
                )
            })
            .clone()
    }

    /// Puts the scene's light field and its quads' light and relief on the
    /// GPU. Only what of the field is not there yet is written, and a scene that
    /// needs none drops it, as one without cover drops the land.
    fn ensure_light(&mut self, scene: &SceneBundle) -> Result<Option<LightBinding>, Error> {
        let lying = cover::lying(scene);
        if let Some(passes) = self.cover.as_mut().filter(|_| lying.is_none()) {
            passes.rest(scene);
        }
        let Some(field) = relief::light_of(scene) else {
            self.light = None;
            return Ok(None);
        };
        let light = match self.light.take().filter(|light| light.fits(field)) {
            Some(light) => light,
            None => LightTexture::new(&self.device, &self.light_layout, field),
        };
        let light = self.light.insert(light);
        let mut uploaded = light.write(&self.queue, field);
        let binding = light.binding().clone();
        uploaded += self.cover.as_mut().map_or(0, CoverPasses::take_uploaded);
        let cover = lying.zip(self.cover.as_mut());
        let cover = cover.map(|(cover, passes)| {
            let (binding, bytes) = passes.prepare(&self.device, &self.queue, cover, light);
            uploaded += bytes;
            binding
        });
        let vertices = light_vertices(scene, field);
        let limit = self.device.limits().max_buffer_size;
        let (buffer, allocated) = fill_vertex_buffer(
            &self.device,
            &self.queue,
            &mut self.light_vertices,
            bytemuck::cast_slice(&vertices),
            limit,
        )?;
        let vertices = relief::vertices(scene);
        let (relief, relief_allocated) = if vertices.is_empty() {
            (None, 0)
        } else {
            let (buffer, allocated) = fill_vertex_buffer(
                &self.device,
                &self.queue,
                &mut self.relief_vertices,
                bytemuck::cast_slice(&vertices),
                limit,
            )?;
            (Some(buffer), allocated)
        };
        Ok(Some(LightBinding {
            field: binding,
            cover,
            vertices: buffer,
            relief,
            allocated: allocated + relief_allocated,
            uploaded,
        }))
    }

    /// What a scene's bloom, vignette and grade draw with in a frame that ends
    /// in a target of `format`. A scene without any frees their targets.
    fn ensure_finish(
        &mut self,
        scene: &SceneBundle,
        format: wgpu::TextureFormat,
        writes: wgpu::ColorWrites,
    ) -> Option<FinishDraws> {
        if !has_finish(scene) {
            if let Some(passes) = &mut self.finish {
                passes.release();
            }
            return None;
        }
        // The world is drawn into a picture of its own first.
        let samples = self.smooth.samples();
        let pipelines = self.scene_pipelines(scene, OUTPUT_FORMAT, wgpu::ColorWrites::ALL, samples);
        let size = target_extent(self.target);
        let passes = self
            .finish
            .get_or_insert_with(|| FinishPasses::new(&self.device));
        Some(FinishDraws {
            frame: passes.prepare(&self.device, &self.queue, scene, size, format, writes),
            pipelines,
            world: scene.world_quads(),
        })
    }

    fn ensure_surface_depth(&mut self) -> (wgpu::TextureView, bool) {
        let size = target_extent(self.target);
        if let Some(target) = self
            .surface_depth
            .as_ref()
            .filter(|target| target.size == size)
        {
            return (target.view.clone(), false);
        }
        let texture = create_depth_target(
            &self.device,
            size,
            "Tilewright surface depth/stencil target",
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.surface_depth = Some(SurfaceDepthTarget {
            size,
            view: view.clone(),
        });
        (view, true)
    }

    fn ensure_offscreen_target(&mut self) -> Result<bool, Error> {
        if self.offscreen.as_ref().is_some_and(|target| {
            target.size.width == self.target.width && target.size.height == self.target.height
        }) {
            return Ok(false);
        }
        let size = target_extent(self.target);
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Tilewright offscreen color target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OUTPUT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = create_depth_target(
            &self.device,
            size,
            "Tilewright offscreen depth/stencil target",
        );
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let unpadded_row = self
            .target
            .width
            .checked_mul(4)
            .ok_or(Error::LimitExceeded)?;
        let padded_row = unpadded_row
            .div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .checked_mul(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            .ok_or(Error::LimitExceeded)?;
        let readback_size = u64::from(padded_row)
            .checked_mul(u64::from(self.target.height))
            .ok_or(Error::LimitExceeded)?;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Tilewright offscreen readback"),
            size: readback_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        self.offscreen = Some(OffscreenTarget {
            size,
            color,
            color_view,
            depth_view,
            readback,
            unpadded_row,
            padded_row,
        });
        Ok(true)
    }

    /// Draws a scene into the offscreen target, returning the unsubmitted
    /// commands, the prepared quads and the frame's work counts (readback
    /// excluded).
    fn encode_offscreen(
        &mut self,
        scene: &SceneBundle,
        resources: &dyn ResourceProvider,
    ) -> Result<(wgpu::CommandEncoder, Vec<PreparedSprite>, FrameWork), Error> {
        // The device must be able to hold the vertex stream before any
        // resource is loaded or the cache changes.
        self.check_vertex_stream(scene)?;
        let (prepared, run_uploads) = self.prepare_sprites(scene, resources)?;
        let vertices = vertices(scene, &prepared, self.smooth.on())?;
        let (vertex_buffer, vertex_allocation_bytes) = self.ensure_vertex_buffer(&vertices)?;
        let light = self.ensure_light(scene)?;
        let pipelines = self.scene_pipelines(scene, OUTPUT_FORMAT, wgpu::ColorWrites::ALL, 1);
        let (smooth, smooth_allocated) =
            self.ensure_smooth(scene, OUTPUT_FORMAT, wgpu::ColorWrites::ALL);
        let finish = self.ensure_finish(scene, OUTPUT_FORMAT, wgpu::ColorWrites::ALL);
        let particles = self.ensure_particles(scene, OUTPUT_FORMAT, wgpu::ColorWrites::ALL)?;
        let allocated = self.ensure_offscreen_target()?;
        let target = self
            .offscreen
            .as_ref()
            .ok_or_else(|| Error::Internal("offscreen target missing after creation".to_owned()))?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Tilewright frame encoder"),
            });
        encode_frame(
            &mut encoder,
            &pipelines,
            &target.color_view,
            &target.depth_view,
            &SceneDraws {
                vertices: &vertex_buffer,
                light: light.as_ref(),
                sprites: &prepared,
                particles: particles.as_ref(),
                smooth: smooth.as_ref(),
            },
            finish.as_ref(),
            scene.clear_color(),
        )?;
        let uploads = || {
            let quads = prepared.iter().map(|sprite| sprite.uploaded_bytes);
            quads.chain(run_uploads.iter().copied())
        };
        let uploaded_bytes = uploads()
            .try_fold(
                light.as_ref().map_or(0, |light| light.uploaded),
                u64::checked_add,
            )
            .ok_or(Error::LimitExceeded)?;
        let pixel_count = u64::from(self.target.width) * u64::from(self.target.height);
        let work = FrameWork {
            resource_requests: prepared
                .iter()
                .map(|sprite| u64::from(sprite.resource_requests))
                .sum::<u64>()
                + run_uploads.len() as u64,
            uploaded_bytes,
            vertex_count: vertices.len() as u64,
            vertex_allocation_bytes: vertex_allocation_bytes
                + light.as_ref().map_or(0, |light| light.allocated)
                + particles.map_or(0, |particles| particles.allocated),
            target_allocation_bytes: if allocated {
                pixel_count.checked_mul(12).ok_or(Error::LimitExceeded)?
            } else {
                0
            } + smooth_allocated
                + finish.map_or(0, |finish| finish.frame.allocated),
            readback_bytes: 0,
        };
        Ok((encoder, prepared, work))
    }

    async fn render_frame(
        &mut self,
        scene: &SceneBundle,
        resources: &dyn ResourceProvider,
    ) -> Result<(Vec<u8>, SemanticPlanes, FrameWork), Error> {
        let (mut encoder, prepared, mut work) = self.encode_offscreen(scene, resources)?;
        let target = self
            .offscreen
            .as_ref()
            .ok_or_else(|| Error::Internal("offscreen target missing after creation".to_owned()))?;
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_row),
                    rows_per_image: Some(self.target.height),
                },
            },
            target.size,
        );
        self.submit(encoder);
        let slice = target.readback.slice(..);
        // If this future is dropped while the mapping is pending, the guard
        // unmaps the shared readback buffer, which cancels the mapping, so
        // the next frame finds it usable.
        let mut pending = PendingMap {
            buffer: &target.readback,
            armed: true,
        };
        let mapped = self.wait_for(Completion::mapping(&slice)).await;
        pending.armed = false;
        mapped?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|error| Error::Internal(error.to_string()))?;
        let capacity = usize::try_from(target.unpadded_row)
            .ok()
            .and_then(|row| row.checked_mul(self.target.height as usize))
            .ok_or(Error::LimitExceeded)?;
        let mut rgba = Vec::with_capacity(capacity);
        for row in mapped.chunks_exact(target.padded_row as usize) {
            rgba.extend_from_slice(&row[..target.unpadded_row as usize]);
        }
        drop(mapped);
        target.readback.unmap();
        let planes = semantic_planes(scene, &prepared)?;
        work.readback_bytes = u64::from(self.target.width)
            .checked_mul(u64::from(self.target.height))
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(Error::LimitExceeded)?;
        Ok((rgba, planes, work))
    }

    /// Draws the scene into the offscreen target and submits it, without
    /// reading it back or building picking planes: the GPU work of a
    /// presented frame, for benchmarks and warm-up. Pair it with
    /// [`WgpuRenderer::finish`] to wait for the GPU.
    ///
    /// # Errors
    /// Returns a typed target, resource, limit, or backend error.
    pub fn draw(&mut self, request: &RenderRequest<'_>) -> Result<(), Error> {
        self.check_device()?;
        if request.scene.viewport().width != self.target.width
            || request.scene.viewport().height != self.target.height
        {
            return Err(Error::InvalidTarget);
        }
        let started = Stopwatch::start();
        let (encoder, _prepared, work) =
            self.encode_offscreen(request.scene, request.resources.as_ref())?;
        self.submit(encoder);
        // WebGL2 reports errors while the frame is encoded and submitted.
        self.check_device()?;
        self.record(work, started);
        Ok(())
    }

    /// Waits until the GPU has finished every frame submitted so far,
    /// presented or offscreen. Natively this blocks in the device poll; in
    /// browsers it resolves from the event loop.
    ///
    /// # Errors
    /// Returns [`Error::Internal`] when the device cannot be polled.
    pub async fn finish(&self) -> Result<(), Error> {
        self.wait_for(Completion::submitted_work(&self.queue)).await
    }

    fn record(&mut self, work: FrameWork, started: Stopwatch) {
        self.metrics.frames_submitted += 1;
        self.metrics.resource_requests = work.resource_requests;
        self.metrics.uploaded_bytes = work.uploaded_bytes;
        self.metrics.vertex_count = work.vertex_count;
        self.metrics.vertex_allocation_bytes = work.vertex_allocation_bytes;
        self.metrics.target_allocation_bytes = work.target_allocation_bytes;
        self.metrics.readback_bytes = work.readback_bytes;
        self.metrics.frame_cpu_micros = started.elapsed_micros();
    }

    /// Waits for a GPU callback. Native devices run it while polled to
    /// completion.
    #[cfg(not(target_arch = "wasm32"))]
    async fn wait_for(&self, completion: Completion) -> Result<(), Error> {
        let polled = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        self.check_device()?;
        polled.map_err(|error| Error::Internal(error.to_string()))?;
        completion.await.or_else(|error| {
            self.check_device()?;
            Err(error)
        })
    }

    /// Waits for a GPU callback without blocking the browser: WebGPU runs it
    /// from its own event loop, and WebGL2 reports finished work only
    /// between tasks, so the device is polled once per task until it runs.
    #[cfg(target_arch = "wasm32")]
    async fn wait_for(&self, completion: Completion) -> Result<(), Error> {
        loop {
            // A lost device may never settle the mapping, or fail it.
            self.check_device()?;
            self.device
                .poll(wgpu::PollType::Poll)
                .map_err(|error| Error::Internal(error.to_string()))?;
            if let Some(result) = completion.try_take()? {
                return result.or_else(|error| {
                    self.check_device()?;
                    Err(error)
                });
            }
            next_task().await;
        }
    }

    /// Rejects a scene with a solid world, and one whose vertex stream the
    /// device cannot hold, before the stream is generated.
    fn check_vertex_stream(&self, scene: &SceneBundle) -> Result<(), Error> {
        if scene.solid().is_some() {
            return Err(Error::BackendUnavailable(
                "graphics cards cannot draw solid scenes yet".to_owned(),
            ));
        }
        let required = u64::try_from(scene.quads().len())
            .ok()
            .and_then(|quads| quads.checked_mul(6 * std::mem::size_of::<Vertex>() as u64))
            .ok_or(Error::LimitExceeded)?;
        vertex_buffer_capacity(required, self.device.limits().max_buffer_size).map(|_| ())
    }

    fn ensure_vertex_buffer(&mut self, vertices: &[Vertex]) -> Result<(wgpu::Buffer, u64), Error> {
        let limit = self.device.limits().max_buffer_size;
        fill_vertex_buffer(
            &self.device,
            &self.queue,
            &mut self.vertices,
            bytemuck::cast_slice(vertices),
            limit,
        )
    }

    /// Loads every texture a scene names. Returns what its quads draw with, and
    /// the bytes uploaded for each new texture that only particles show.
    fn prepare_sprites(
        &mut self,
        scene: &SceneBundle,
        resources: &dyn ResourceProvider,
    ) -> Result<(Vec<PreparedSprite>, Vec<u64>), Error> {
        let run_textures = || scene.particle_runs().iter().filter_map(|run| run.texture);
        let maps = scene
            .quads()
            .iter()
            .filter_map(|quad| scene.relief_of(quad));
        let distinct = runs(scene.quads())
            .map(|run| run[0].texture())
            .chain(maps.map(QuadRelief::texture))
            .chain(run_textures().map(|texture| key_of_run(&texture)))
            .collect::<HashSet<_>>();
        if distinct.len() > MAXIMUM_CACHED_TEXTURES {
            return Err(Error::LimitExceeded);
        }
        let mut staging = Staging {
            // Bytes held by cached textures this scene does not use, and by all
            // rows, which are soon made again: the most an eviction can free.
            unused_bytes: self
                .textures
                .iter()
                .map(|(key, cached)| {
                    cached.covered.bytes()
                        + if distinct.contains(key) {
                            0
                        } else {
                            cached.image.pixels().len() as u64
                        }
                })
                .sum::<u64>(),
            ..Staging::default()
        };
        // Quads are taken in scene order, exactly as the reference renders
        // them, and a quad's relief map right after its art: a texture is
        // charged to the scene's working set and, if missing, loaded at its
        // first quad, and each quad's frame is checked before the next quad
        // touches anything, so every failure arises in the reference's order
        // whatever the cache holds. Every missing texture is decoded before
        // any is uploaded, so the scene's whole working set is known and
        // bounded first.
        // Particles come first, run after run, there as here.
        let mut particles = scene.particles();
        for run in scene.particle_runs() {
            let (own, rest) = particles.split_at(run.count);
            particles = rest;
            if let Some(texture) = &run.texture {
                let key = key_of_run(texture);
                let (width, height) =
                    self.checked_size(key, None, resources, &distinct, &mut staging)?;
                check_particle_frames(own, width, height)
                    .map_err(|error| Error::Resource(error.to_string()))?;
            }
        }
        let mut frames = Vec::with_capacity(scene.quads().len());
        for run in runs(scene.quads()) {
            // The rest of a run would find what its first quad did.
            let (width, height) = self.checked_size(
                run[0].texture(),
                run[0].frame,
                resources,
                &distinct,
                &mut staging,
            )?;
            for quad in run {
                let frame = frame_in_image(quad.frame, width, height)
                    .map_err(|error| Error::Resource(error.to_string()))?;
                if let Some(relief) = scene.relief_of(quad) {
                    let part = Some(relief_part(relief, frame));
                    self.checked_frame(relief.texture(), part, resources, &distinct, &mut staging)?;
                }
                if scene
                    .cover()
                    .is_some_and(|cover| cover::needs_rows(cover, quad))
                {
                    self.charge_rows((quad.texture(), frame), &mut staging)?;
                }
                frames.push(frame);
            }
        }
        if staging.over_budget {
            // Unreachable: the working set always overflows first.
            return Err(Error::LimitExceeded);
        }
        // The entry bound works the same way.
        if texture_cache_must_evict(
            self.textures.len(),
            self.texture_bytes,
            staging.decoded.len(),
            staging.staged_bytes,
        ) {
            self.evict_unused(&distinct);
        }
        let mut rows = 0;
        let mut uploads = HashMap::with_capacity(staging.decoded.len());
        for (key, image) in staging.decoded {
            uploads.insert(key, self.upload_texture(key, image)?);
        }
        if scene.cover().is_some() {
            rows = self.ensure_rows(&staging.rows)?;
        }
        let mut sprites = self.prepared_sprites(scene, frames, &mut uploads)?;
        if let Some(first) = sprites.first_mut() {
            first.uploaded_bytes += rows;
        }
        Ok((sprites, uploads.into_values().collect()))
    }

    /// Charges the rows of a frame at its first use in the scene, right after
    /// the quad's art and relief map.
    fn charge_rows(
        &self,
        place: (TextureKey, TextureRect),
        staging: &mut Staging,
    ) -> Result<(), Error> {
        // Neighbours mostly show the same.
        if staging.last_rows == Some(place) {
            return Ok(());
        }
        staging.last_rows = Some(place);
        if !staging.rows_seen.insert(place) {
            return Ok(());
        }
        let (key, frame) = place;
        let bytes = u64::from(frame.width) * u64::from(frame.height);
        staging.working_set_bytes = add_working_set_bytes(staging.working_set_bytes, bytes)
            .map_err(|_| Error::LimitExceeded)?;
        let cached = self.textures.get(&key);
        if cached.is_none_or(|cached| cached.covered.place(frame).is_none()) {
            staging.staged_bytes += bytes;
        }
        staging.rows.push(place);
        Ok(())
    }

    /// Works out the rows of the frames that have none yet, and returns their
    /// bytes. Their textures are in the cache.
    fn ensure_rows(&mut self, rows: &[(TextureKey, TextureRect)]) -> Result<u64, Error> {
        let passes = self
            .cover
            .get_or_insert_with(|| CoverPasses::new(&self.device, &self.queue));
        // Those of one texture in their order.
        let mut frames = HashMap::<TextureKey, Vec<TextureRect>>::new();
        for (key, frame) in rows {
            frames.entry(*key).or_default().push(*frame);
        }
        let mut uploaded = 0;
        for (key, frames) in frames {
            let cached = self
                .textures
                .get_mut(&key)
                .ok_or_else(|| Error::Internal("texture cache insertion failed".to_owned()))?;
            let missing = frames
                .into_iter()
                .filter(|frame| cached.covered.place(*frame).is_none());
            let added = missing
                .map(|frame| (frame, cover_rows(cached.image.as_ref(), frame)))
                .collect::<Vec<_>>();
            if added.is_empty() {
                continue;
            }
            uploaded += added.iter().map(|(_, rows)| rows.len() as u64).sum::<u64>();
            cached.covered.add(
                &self.device,
                &self.queue,
                passes,
                &cached.view,
                added,
                self.limits.maximum_dimension,
            );
        }
        self.texture_bytes += uploaded;
        Ok(uploaded)
    }

    /// Charges a texture at its first use in the scene, staging it if it is
    /// missing, and checks a frame of it.
    fn checked_frame(
        &mut self,
        key: TextureKey,
        frame: Option<TextureRect>,
        resources: &dyn ResourceProvider,
        distinct: &HashSet<TextureKey>,
        staging: &mut Staging,
    ) -> Result<TextureRect, Error> {
        let (width, height) = self.checked_size(key, frame, resources, distinct, staging)?;
        frame_in_image(frame, width, height).map_err(|error| Error::Resource(error.to_string()))
    }

    /// The same without the check, returning the texture's size.
    fn checked_size(
        &mut self,
        key: TextureKey,
        frame: Option<TextureRect>,
        resources: &dyn ResourceProvider,
        distinct: &HashSet<TextureKey>,
        staging: &mut Staging,
    ) -> Result<(u32, u32), Error> {
        if let Some(size) = staging.size(key) {
            Ok(size)
        } else if let Some(cached) = self.textures.get(&key) {
            staging.charge_cached(key, &cached.image)?;
            Ok((cached.image.width(), cached.image.height()))
        } else {
            self.stage_texture(key, frame, resources, distinct, staging)
        }
    }

    /// Loads, checks and decodes the missing texture `key`, returning
    /// its size. As in the reference, the texture is charged to the scene's
    /// working set before its envelope is inspected, and the frame is
    /// then checked against the envelope header. Cached and staged textures
    /// share one CPU budget: a texture that would not fit beside them is
    /// decoded only after evicting cached textures the scene does not use.
    /// Eviction waits until the texture has passed every check. When even
    /// eviction leaves no room, nothing more is decoded; textures are only
    /// checked until the working set reports the overflow.
    fn stage_texture(
        &mut self,
        key: TextureKey,
        frame: Option<TextureRect>,
        resources: &dyn ResourceProvider,
        distinct: &HashSet<TextureKey>,
        staging: &mut Staging,
    ) -> Result<(u32, u32), Error> {
        let resource =
            |error: tilewright_render_resources::Error| Error::Resource(error.to_string());
        let blob = load_blob(key, resources)?;
        // An envelope holds a 12-byte header before its pixels.
        let incoming = (blob.bytes().len() as u64).saturating_sub(12);
        staging.working_set_bytes = add_working_set_bytes(staging.working_set_bytes, incoming)
            .map_err(|_| Error::LimitExceeded)?;
        let (width, height) = Rgba8Image::envelope_dimensions(
            &blob,
            self.limits.maximum_dimension,
            self.limits.maximum_pixels,
        )
        .map_err(resource)?;
        frame_in_image(frame, width, height).map_err(resource)?;
        if !staging.over_budget {
            match decode_admission(
                self.texture_bytes,
                staging.unused_bytes,
                staging.staged_bytes,
                incoming,
            ) {
                Admission::Fits => {}
                Admission::EvictUnused => {
                    self.evict_unused(distinct);
                    staging.unused_bytes = 0;
                }
                // The textures this scene names cannot all fit, so its
                // working set must pass the budget by its last texture.
                // Checking continues without decoding until it does, so the
                // first failure is still the one the reference reaches.
                Admission::Exceeds => staging.over_budget = true,
            }
        }
        if staging.over_budget {
            staging.sizes.insert(key, (width, height));
            return Ok((width, height));
        }
        let image = Arc::new(
            Rgba8Image::decode(
                &blob,
                self.limits.maximum_dimension,
                self.limits.maximum_pixels,
            )
            .map_err(resource)?,
        );
        staging.staged_bytes += image.pixels().len() as u64;
        staging.positions.insert(key, staging.decoded.len());
        staging.decoded.push((key, image));
        Ok((width, height))
    }

    /// Pairs each quad with its cached texture binding, frame, and the upload
    /// its texture caused, which the first quad naming it carries.
    fn prepared_sprites(
        &self,
        scene: &SceneBundle,
        frames: Vec<TextureRect>,
        uploads: &mut HashMap<TextureKey, u64>,
    ) -> Result<Vec<PreparedSprite>, Error> {
        let mut prepared = Vec::with_capacity(scene.quads().len());
        let mut bent = 0;
        let lying = cover::lying(scene);
        let mut frames = frames.into_iter();
        for run in runs(scene.quads()) {
            let key = run[0].texture();
            let cached = self.cached(key)?;
            // The first quad naming a newly loaded texture carries its upload.
            let mut upload = uploads.remove(&key);
            for (quad, frame) in run.iter().zip(frames.by_ref()) {
                let bind_group = match quad.sampling {
                    Sampling::Nearest => cached.nearest.clone(),
                    Sampling::Linear => cached.linear.clone(),
                };
                let mut loaded = [upload.take(), None];
                let relief = match scene.relief_of(quad) {
                    // The shader reads the map without a sampler, so either
                    // binding serves.
                    Some(relief) => {
                        let key = relief.texture();
                        loaded[1] = uploads.remove(&key);
                        bent += 1;
                        Some(Box::new(PreparedRelief {
                            key,
                            place: bent - 1,
                            binding: self.cached(key)?.nearest.clone(),
                        }))
                    }
                    None => None,
                };
                let cover = self.cover.as_ref().zip(lying).map_or_else(
                    || CoveredQuad::bare(quad),
                    |(passes, cover)| {
                        let art = (&cached.covered, &cached.view);
                        CoveredQuad::new(&self.device, passes, cover, art, (quad, frame))
                    },
                );
                prepared.push(PreparedSprite {
                    bind_group,
                    image: cached.image.clone(),
                    uploaded_bytes: loaded.iter().flatten().sum(),
                    resource_requests: loaded.map(|bytes| u8::from(bytes.is_some())).iter().sum(),
                    key,
                    relief,
                    sampling: quad.sampling,
                    marks: marks_of(quad),
                    frame,
                    cover,
                });
            }
        }
        Ok(prepared)
    }

    fn cached(&self, key: TextureKey) -> Result<&TextureCacheEntry, Error> {
        self.textures
            .get(&key)
            .ok_or_else(|| Error::Internal("texture cache insertion failed".to_owned()))
    }

    /// Drops cached textures that `used` does not name, and the rows of all.
    fn evict_unused(&mut self, used: &HashSet<TextureKey>) {
        self.textures.retain(|key, _| used.contains(key));
        for cached in self.textures.values_mut() {
            cached.covered = CoveredArt::default();
        }
        self.texture_bytes = self
            .textures
            .values()
            .map(|cached| cached.image.pixels().len() as u64)
            .sum();
    }

    fn upload_texture(&mut self, key: TextureKey, image: Arc<Rgba8Image>) -> Result<u64, Error> {
        let size = wgpu::Extent3d {
            width: image.width(),
            height: image.height(),
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Tilewright sprite texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            image.pixels(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(image.width() * 4),
                rows_per_image: Some(image.height()),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let [nearest, linear] = &self.samplers;
        let nearest = create_texture_binding(&self.device, &self.texture_layout, &view, nearest);
        let linear = create_texture_binding(&self.device, &self.texture_layout, &view, linear);
        let uploaded_bytes = image.pixels().len() as u64;
        self.texture_bytes = self
            .texture_bytes
            .checked_add(uploaded_bytes)
            .ok_or(Error::LimitExceeded)?;
        self.textures.insert(
            key,
            TextureCacheEntry {
                image,
                view,
                covered: CoveredArt::default(),
                nearest,
                linear,
            },
        );
        Ok(uploaded_bytes)
    }
}

impl Renderer for WgpuRenderer {
    fn target(&self) -> TargetDescriptor {
        self.target
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), Error> {
        self.target = TargetDescriptor {
            width,
            height,
            ..self.target
        }
        .validate(self.limits)?;
        self.metrics.surface_reconfigurations += 1;
        self.offscreen = None;
        self.surface_depth = None;
        self.smooth.release();
        if let Some(passes) = &mut self.finish {
            passes.release();
        }
        // Counted above, so the next configuration is not a recovery too.
        if let Some(owned) = &mut self.owned_surface {
            owned.state = SurfaceState::Unconfigured;
        }
        Ok(())
    }

    /// Renders offscreen and reads the frame back, blocking until it is
    /// ready. Browsers cannot block on the GPU, so on `wasm32` this returns
    /// [`Error::BackendUnavailable`]; use [`WgpuRenderer::render_async`].
    fn render(&mut self, request: RenderRequest<'_>) -> Result<FrameOutput, Error> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            pollster::block_on(self.render_async(request))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = request;
            Err(Error::BackendUnavailable(
                "browsers read frames back asynchronously; use render_async".to_owned(),
            ))
        }
    }
}

impl WgpuRenderer {
    /// Renders offscreen and reads the frame back: the same frame
    /// [`Renderer::render`] produces, on every platform. In browsers it
    /// never blocks. Natively it blocks the calling thread until the GPU has
    /// finished, so async runtimes should run it on a blocking thread.
    ///
    /// # Errors
    /// Returns a typed target, resource, limit, or backend error.
    pub async fn render_async(&mut self, request: RenderRequest<'_>) -> Result<FrameOutput, Error> {
        self.check_device()?;
        if request.scene.viewport().width != self.target.width
            || request.scene.viewport().height != self.target.height
        {
            return Err(Error::InvalidTarget);
        }
        let started = Stopwatch::start();
        let (rgba8, (semantic_ids, depth, coverage), work) = self
            .render_frame(request.scene, request.resources.as_ref())
            .await?;
        self.record(work, started);
        let output = FrameOutput {
            width: self.target.width,
            height: self.target.height,
            rgba8,
            semantic_ids,
            depth,
            coverage,
            solid: None,
            metrics: self.metrics,
        };
        output.validate()?;
        Ok(output)
    }
}

type GpuInitialization = (
    wgpu::Instance,
    Option<wgpu::Surface<'static>>,
    wgpu::Adapter,
    wgpu::Device,
    wgpu::Queue,
    AdapterDescription,
);

/// The wgpu backends a preference allows. `Automatic` means Vulkan or
/// Direct3D 12 natively, and WebGPU or WebGL2 in browsers. Vulkan needs
/// `vulkan_loader` (see [`vulkan_loader_installed`]): without it,
/// `Automatic` uses Direct3D 12 alone and `Vulkan` is unavailable.
fn preferred_backends(
    preference: BackendPreference,
    vulkan_loader: bool,
) -> Result<wgpu::Backends, Error> {
    let vulkan = if vulkan_loader {
        wgpu::Backends::VULKAN
    } else {
        wgpu::Backends::empty()
    };
    Ok(match preference {
        BackendPreference::Automatic if cfg!(target_arch = "wasm32") => {
            wgpu::Backends::BROWSER_WEBGPU | wgpu::Backends::GL
        }
        BackendPreference::Automatic => vulkan | wgpu::Backends::DX12,
        BackendPreference::Vulkan if !vulkan_loader => {
            return Err(Error::BackendUnavailable(format!(
                "no vulkan-1.dll in the Windows system directory for requested {preference:?} backend policy"
            )));
        }
        BackendPreference::Vulkan => wgpu::Backends::VULKAN,
        BackendPreference::Direct3D12 => wgpu::Backends::DX12,
        BackendPreference::WebGpu => wgpu::Backends::BROWSER_WEBGPU,
        BackendPreference::WebGl2 => wgpu::Backends::GL,
    })
}

/// Whether wgpu may load the Vulkan loader. On Windows it loads
/// `vulkan-1.dll` by bare name, and when the system directory has no copy
/// the search goes on into the current directory, so Vulkan is used only
/// when `%SystemRoot%\System32` holds the loader, as every Vulkan runtime
/// installs it. Other platforms' loaders do not search the current
/// directory, and Apple platforms have no Vulkan backend here.
fn vulkan_loader_installed() -> bool {
    !cfg!(windows)
        || std::env::var_os("SystemRoot").is_some_and(|root| {
            std::path::Path::new(&root)
                .join("System32")
                .join("vulkan-1.dll")
                .is_file()
        })
}

/// The instance options: wgpu's own defaults and `WGPU_*` environment
/// variables, except that Direct3D 12 compiles shaders with FXC
/// (`d3dcompiler_47.dll`, part of Windows) unless `WGPU_DX12_COMPILER`
/// names another compiler. wgpu's default would load `dxcompiler.dll` by
/// bare name, and Windows' search order can then find it in the current
/// directory.
fn instance_descriptor() -> wgpu::InstanceDescriptor {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    descriptor.with_env()
}

async fn initialize_gpu(
    preference: BackendPreference,
    surface: Option<wgpu::SurfaceTarget<'static>>,
    context_lost: impl Fn() -> bool,
    startup: Stopwatch,
) -> Result<GpuInitialization, Error> {
    let mut descriptor = instance_descriptor();
    descriptor.backends &= preferred_backends(preference, vulkan_loader_installed())?;
    if descriptor.backends.is_empty() {
        return Err(Error::BackendUnavailable(format!(
            "no backend enabled for requested {preference:?} backend policy"
        )));
    }
    // A browser canvas takes either a WebGPU or a WebGL2 context, never
    // both, so WebGPU support is settled before the surface exists.
    let instance = if descriptor.backends.contains(wgpu::Backends::BROWSER_WEBGPU) {
        wgpu::util::new_instance_with_webgpu_detection(descriptor).await
    } else {
        wgpu::Instance::new(descriptor)
    };
    let surface = surface
        .map(|target| instance.create_surface(target))
        .transpose()
        .map_err(|error| {
            Error::BackendUnavailable(format!(
                "no surface for requested {preference:?} backend policy: {error}"
            ))
        })?;
    // wgpu's WebGL2 adapter panics on a canvas whose context is lost, as
    // after the browser dropped it.
    if context_lost() {
        return Err(Error::DeviceLost);
    }
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: surface.as_ref(),
            apply_limit_buckets: false,
        })
        .await
        .map_err(|error| {
            Error::BackendUnavailable(format!(
                "no adapter for requested {preference:?} backend policy: {error}"
            ))
        })?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("Tilewright renderer device"),
            required_features: wgpu::Features::empty(),
            required_limits: device_limits(&adapter),
            memory_hints: wgpu::MemoryHints::Performance,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            trace: wgpu::Trace::Off,
        })
        .await
        .map_err(|error| {
            Error::BackendUnavailable(format!(
                "no device for requested {preference:?} backend policy: {error}"
            ))
        })?;
    let info = adapter.get_info();
    let description = AdapterDescription {
        name: info.name,
        driver: info.driver,
        backend: format!("{:?}", info.backend),
        device_type: format!("{:?}", info.device_type),
        maximum_texture_dimension_2d: adapter.limits().max_texture_dimension_2d,
        maximum_buffer_size: adapter.limits().max_buffer_size,
        startup_micros: startup.elapsed_micros(),
    };
    Ok((instance, surface, adapter, device, queue, description))
}

/// Downlevel limits keep the device portable (WebGL2's own downlevel set
/// on a GL adapter); only the texture dimension is raised to what the
/// adapter offers, up to the API's own target bound.
fn device_limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let base = if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::downlevel_defaults()
    };
    wgpu::Limits {
        max_texture_dimension_2d: adapter
            .limits()
            .max_texture_dimension_2d
            .min(TargetLimits::default().maximum_dimension),
        ..base
    }
}

/// Measures metric durations. `std` has no clock on
/// `wasm32-unknown-unknown`, so durations there are reported as zero; the
/// web package measures frame time with the browser's own clock.
#[derive(Clone, Copy)]
struct Stopwatch {
    #[cfg(not(target_arch = "wasm32"))]
    started: std::time::Instant,
}

impl Stopwatch {
    fn start() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            started: std::time::Instant::now(),
        }
    }

    #[allow(clippy::unused_self)]
    fn elapsed_micros(self) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            u64::try_from(self.started.elapsed().as_micros()).unwrap_or(u64::MAX)
        }
        #[cfg(target_arch = "wasm32")]
        {
            0
        }
    }
}

/// Unmaps a buffer whose mapping is still pending when dropped while armed.
struct PendingMap<'a> {
    buffer: &'a wgpu::Buffer,
    armed: bool,
}

impl Drop for PendingMap<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.buffer.unmap();
        }
    }
}

/// Resolves when a GPU callback reports completion: a buffer mapping, or
/// all submitted work. Native devices run callbacks while polled; browsers
/// run them from their event loop.
struct Completion {
    state: Arc<Mutex<CompletionState>>,
}

#[derive(Default)]
struct CompletionState {
    result: Option<Result<(), Error>>,
    waker: Option<Waker>,
}

impl Completion {
    /// A completion and the callback that settles it.
    fn new() -> (Self, impl FnOnce(Result<(), Error>) + Send + 'static) {
        let state = Arc::new(Mutex::new(CompletionState::default()));
        let callback_state = Arc::clone(&state);
        let settle = move |result| {
            // A poisoned lock means a panicking waiter; nothing is left to wake.
            if let Ok(mut state) = callback_state.lock() {
                state.result = Some(result);
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            }
        };
        (Self { state }, settle)
    }

    /// Settles when the slice is mapped for reading.
    fn mapping(slice: &wgpu::BufferSlice<'_>) -> Self {
        let (completion, settle) = Self::new();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            settle(result.map_err(|error| Error::Internal(error.to_string())));
        });
        completion
    }

    /// Settles when every submission so far has finished on the GPU.
    fn submitted_work(queue: &wgpu::Queue) -> Self {
        let (completion, settle) = Self::new();
        queue.on_submitted_work_done(move || settle(Ok(())));
        completion
    }

    /// The result once settled.
    #[cfg(target_arch = "wasm32")]
    fn try_take(&self) -> Result<Option<Result<(), Error>>, Error> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| Error::Internal("completion state lock poisoned".to_owned()))?;
        Ok(state.result.take())
    }
}

/// Schedules browser tasks through one `MessageChannel`, whose messages
/// browsers never delay, unlike nested `setTimeout` calls, which they clamp
/// to 4 ms. One channel serves every wait: each posted message resolves
/// the oldest waiting promise, so no port is created or left open per wait.
#[cfg(target_arch = "wasm32")]
struct TaskScheduler {
    sender: wasm_bindgen::JsValue,
    post: js_sys::Function,
    waiting: std::rc::Rc<std::cell::RefCell<std::collections::VecDeque<js_sys::Function>>>,
    _receiver: wasm_bindgen::JsValue,
    _handler: wasm_bindgen::closure::Closure<dyn FnMut()>,
}

#[cfg(target_arch = "wasm32")]
impl TaskScheduler {
    fn new() -> Option<Self> {
        use wasm_bindgen::{JsCast, JsValue, closure::Closure};
        let property = |target: &JsValue, name: &str| {
            js_sys::Reflect::get(target, &JsValue::from_str(name)).ok()
        };
        let constructor = property(&js_sys::global(), "MessageChannel")?
            .dyn_into::<js_sys::Function>()
            .ok()?;
        let channel = js_sys::Reflect::construct(&constructor, &js_sys::Array::new()).ok()?;
        let receiver = property(&channel, "port1")?;
        let sender = property(&channel, "port2")?;
        let post = property(&sender, "postMessage")?
            .dyn_into::<js_sys::Function>()
            .ok()?;
        let waiting = std::rc::Rc::new(std::cell::RefCell::new(std::collections::VecDeque::<
            js_sys::Function,
        >::new()));
        let queue = std::rc::Rc::clone(&waiting);
        let handler = Closure::<dyn FnMut()>::new(move || {
            let next = queue.borrow_mut().pop_front();
            if let Some(resolve) = next {
                let _ = resolve.call0(&JsValue::UNDEFINED);
            }
        });
        js_sys::Reflect::set(&receiver, &JsValue::from_str("onmessage"), handler.as_ref()).ok()?;
        Some(Self {
            sender,
            post,
            waiting,
            _receiver: receiver,
            _handler: handler,
        })
    }

    /// Resolves `resolve` in a later task; false if the message could not
    /// be posted.
    fn schedule(&self, resolve: &js_sys::Function) -> bool {
        self.waiting.borrow_mut().push_back(resolve.clone());
        if self
            .post
            .call1(&self.sender, &wasm_bindgen::JsValue::UNDEFINED)
            .is_ok()
        {
            return true;
        }
        self.waiting.borrow_mut().pop_back();
        false
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static TASKS: Option<TaskScheduler> = TaskScheduler::new();
}

/// Resolves in the browser's next task, through the shared message channel,
/// or `setTimeout` where there is none.
#[cfg(target_arch = "wasm32")]
async fn next_task() {
    use wasm_bindgen::{JsCast, JsValue};
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        if TASKS.with(|tasks| tasks.as_ref().is_some_and(|tasks| tasks.schedule(&resolve))) {
            return;
        }
        let global = js_sys::global();
        let scheduled = js_sys::Reflect::get(&global, &JsValue::from_str("setTimeout"))
            .ok()
            .and_then(|function| function.dyn_into::<js_sys::Function>().ok())
            .is_some_and(|set_timeout| {
                set_timeout
                    .call2(&global, &resolve, &JsValue::from(0))
                    .is_ok()
            });
        if !scheduled {
            let _ = resolve.call0(&JsValue::UNDEFINED);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

impl Future for Completion {
    type Output = Result<(), Error>;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let Ok(mut state) = self.state.lock() else {
            return Poll::Ready(Err(Error::Internal(
                "completion state lock poisoned".to_owned(),
            )));
        };
        if let Some(result) = state.result.take() {
            Poll::Ready(result)
        } else {
            state.waker = Some(context.waker().clone());
            Poll::Pending
        }
    }
}

fn create_texture_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Tilewright sprite texture layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    })
}

fn create_light_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("Tilewright light field layout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ],
    })
}

fn create_sampler(device: &wgpu::Device, filter: wgpu::FilterMode) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("Tilewright sprite sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

/// One texture with one of the shared samplers.
fn create_texture_binding(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Tilewright sprite texture binding"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn target_extent(target: TargetDescriptor) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: target.width,
        height: target.height,
        depth_or_array_layers: 1,
    }
}

fn create_depth_target(device: &wgpu::Device, size: wgpu::Extent3d, label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// The scene pipelines for one target format: one per sampling mode. Whole textures and atlas frames use the same texel path.
#[derive(Clone)]
struct Pipelines {
    nearest: wgpu::RenderPipeline,
    linear: wgpu::RenderPipeline,
}

impl Pipelines {
    const fn get(&self, sampling: Sampling) -> &wgpu::RenderPipeline {
        match sampling {
            Sampling::Nearest => &self.nearest,
            Sampling::Linear => &self.linear,
        }
    }
}

/// How a pipeline treats the marks of [`Reveal`], which are in the stencil:
/// 1 where art that may show through is in sight, else 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Marks {
    /// Leaves them alone.
    Keep,
    /// Writes the stencil reference wherever it draws.
    Write,
    /// Draws only where the stencil differs from the reference, and writes it.
    Copy,
    /// The same with a shader that draws the lines of a quad.
    Line,
}

/// How a quad treats the marks, and its stencil reference.
fn marks_of(quad: &Quad) -> (Marks, u32) {
    if quad.leaves_marks() {
        return (Marks::Keep, 0);
    }
    match quad.reveal {
        Reveal::None => (Marks::Write, 0),
        Reveal::Seen => (Marks::Write, 1),
        Reveal::Copy if quad.line.is_some() => (Marks::Line, 1),
        Reveal::Copy => (Marks::Copy, 1),
        Reveal::Aside => (Marks::Keep, 0),
    }
}

#[derive(Clone)]
struct MarkingPipelines {
    write: Pipelines,
    copy: Pipelines,
}

/// Lines along the edge of art, as [`tilewright_scene::EdgeLine`] says.
const LINE_SHADER: &str = concat!(include_str!("shader.wgsl"), include_str!("line.wgsl"));

/// Without `marking`, marks do not matter.
struct PipelineSet {
    plain: Pipelines,
    marking: Option<MarkingPipelines>,
}

/// What one scene draws with: quads without a relief map, and those with one.
struct ScenePipelines {
    plain: PipelineSet,
    relief: Option<PipelineSet>,
    /// For quads with a line, which have no relief.
    lines: Option<Pipelines>,
    /// For quads on which something can lie, without a relief map and with one.
    cover: [Option<PipelineSet>; 2],
}

impl ScenePipelines {
    /// Those that treat marks one way, for quads that have a relief map or not, and
    /// on which something can lie or not.
    fn of(&self, marks: Marks, [relief, covered]: [bool; 2]) -> Result<&Pipelines, Error> {
        let missing = |what: &str| Error::Internal(format!("{what} pipelines missing"));
        let set = match &self.relief {
            _ if covered => self.cover[usize::from(relief)]
                .as_ref()
                .ok_or_else(|| missing("cover"))?,
            Some(set) if relief => set,
            _ => &self.plain,
        };
        Ok(match (&set.marking, marks) {
            (None, _) | (_, Marks::Keep) => &set.plain,
            (Some(marking), Marks::Write) => &marking.write,
            (Some(marking), Marks::Copy) => &marking.copy,
            (Some(_), Marks::Line) => self.lines.as_ref().ok_or_else(|| missing("line"))?,
        })
    }
}

/// What a pipeline reads for each quad.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum Inputs {
    /// Its texture.
    Plain,
    /// Its texture and the light field.
    Lit,
    /// Its texture, the light field and its relief map.
    Relief,
    /// Its texture, the light field and what lies on it.
    Cover,
    /// All of these.
    CoverRelief,
}

/// The bindings of a quad's art, of the light and of its relief map.
fn bind_layouts<'a>(
    [texture, light]: [&'a wgpu::BindGroupLayout; 2],
    cover: Option<&'a CoverPasses>,
    inputs: Inputs,
) -> [&'a wgpu::BindGroupLayout; 3] {
    match (inputs, cover) {
        (Inputs::Cover | Inputs::CoverRelief, Some(cover)) => {
            [&cover.art_layout, &cover.light_layout, texture]
        }
        _ => [texture, light, texture],
    }
}

/// The scene pipelines for one output format. Offscreen targets write
/// every channel; presented surfaces write colour only.
#[allow(clippy::too_many_arguments)]
fn create_pipelines(
    device: &wgpu::Device,
    layouts: [&wgpu::BindGroupLayout; 3],
    inputs: Inputs,
    format: wgpu::TextureFormat,
    writes: wgpu::ColorWrites,
    marks: Marks,
    samples: u32,
) -> Pipelines {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Tilewright sprite shader"),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(match inputs {
            _ if marks == Marks::Line => LINE_SHADER,
            Inputs::Relief => relief::SHADER,
            Inputs::Cover | Inputs::CoverRelief => cover::SHADER,
            _ => include_str!("shader.wgsl"),
        })),
    });
    let layouts = layouts.map(Some);
    let layouts = match inputs {
        Inputs::Plain => &layouts[..1],
        Inputs::Lit | Inputs::Cover => &layouts[..2],
        Inputs::Relief | Inputs::CoverRelief => &layouts[..],
    };
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Tilewright sprite pipeline layout"),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    let target = wgpu::ColorTargetState {
        format,
        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
        write_mask: writes,
    };
    let create = |sampling| {
        create_pipeline(
            device, &shader, &layout, &target, sampling, inputs, marks, samples,
        )
    };
    Pipelines {
        nearest: create(Sampling::Nearest),
        linear: create(Sampling::Linear),
    }
}

#[allow(clippy::too_many_arguments)]
fn create_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    target: &wgpu::ColorTargetState,
    sampling: Sampling,
    inputs: Inputs,
    marks: Marks,
    samples: u32,
) -> wgpu::RenderPipeline {
    let (vertex_entry, fragment_entry, buffers) = match inputs {
        Inputs::Plain => ("vertex_main", "fragment_main", vec![Some(Vertex::layout())]),
        Inputs::Lit => (
            "vertex_lit",
            "fragment_lit",
            vec![Some(Vertex::layout()), Some(LightVertex::layout())],
        ),
        Inputs::Relief => (
            "vertex_relief",
            "fragment_relief",
            relief::layouts().map(Some).to_vec(),
        ),
        Inputs::Cover => ("vertex_cover", "fragment_cover", cover::layouts(false)),
        Inputs::CoverRelief => (
            "vertex_cover_relief",
            "fragment_cover_relief",
            cover::layouts(true),
        ),
    };
    let fragment_entry = match (marks, inputs) {
        (Marks::Line, Inputs::Plain) => "fragment_line",
        (Marks::Line, _) => "fragment_lit_line",
        _ => fragment_entry,
    };
    let switch = |on: bool| if on { 1.0 } else { 0.0 };
    let constants = [
        ("NEAREST", switch(sampling == Sampling::Nearest)),
        ("MARKS", switch(marks != Marks::Keep)),
    ];
    let stencil = if marks == Marks::Keep {
        wgpu::StencilState::default()
    } else {
        let face = wgpu::StencilFaceState {
            compare: if matches!(marks, Marks::Copy | Marks::Line) {
                wgpu::CompareFunction::NotEqual
            } else {
                wgpu::CompareFunction::Always
            },
            pass_op: wgpu::StencilOperation::Replace,
            ..wgpu::StencilFaceState::IGNORE
        };
        wgpu::StencilState {
            front: face,
            back: face,
            read_mask: 1,
            write_mask: 1,
        }
    };
    let compilation_options = wgpu::PipelineCompilationOptions {
        constants: &constants,
        ..wgpu::PipelineCompilationOptions::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Tilewright sprite pipeline"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            compilation_options: compilation_options.clone(),
            buffers: &buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            compilation_options,
            targets: &[Some(target.clone())],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
            stencil,
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..wgpu::MultisampleState::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

/// The quads of one frame and what they draw with.
struct SceneDraws<'a> {
    vertices: &'a wgpu::Buffer,
    light: Option<&'a LightBinding>,
    sprites: &'a [PreparedSprite],
    particles: Option<&'a ParticleDraws>,
    /// Where the world is drawn first, if edges are smooth.
    smooth: Option<&'a SmoothDraws>,
}

/// Whether anything changes the finished world of a scene.
fn has_finish(scene: &SceneBundle) -> bool {
    scene.bloom().is_some() || scene.vignette().is_some() || scene.grade().is_some()
}

/// One frame's bloom, vignette and grade.
struct FinishDraws {
    frame: FinishFrame,
    /// Draws the world for the finish to read.
    pipelines: ScenePipelines,
    /// How many quads, from the first, are the world.
    world: usize,
}

/// Draws a scene over `clear`. With bloom, a vignette or a grade, its world is
/// drawn into a target of its own first, and the interface over the result.
fn encode_frame(
    encoder: &mut wgpu::CommandEncoder,
    pipelines: &ScenePipelines,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    draws: &SceneDraws<'_>,
    finish: Option<&FinishDraws>,
    clear: [f32; 4],
) -> Result<(), Error> {
    let count = draws.sprites.len();
    let Some(finish) = finish else {
        if let Some(smooth) = draws.smooth {
            return smooth.encode(encoder, pipelines, color_view, depth_view, draws, clear);
        }
        let mut pass = begin_scene_pass(encoder, color_view, depth_view, clear);
        return draws.encode_world(&mut pass, pipelines, 0..count);
    };
    {
        let world = &finish.frame.world;
        let mut pass = match draws.smooth {
            Some(smooth) => smooth.begin_world(encoder, world, clear),
            None => begin_scene_pass(encoder, world, depth_view, clear),
        };
        draws.encode_world(&mut pass, &finish.pipelines, 0..finish.world)?;
    }
    finish.frame.encode_blocks(encoder);
    let mut pass = begin_scene_pass(encoder, color_view, depth_view, clear);
    finish.frame.draw(&mut pass);
    draws.encode(&mut pass, pipelines, finish.world..count)
}

fn begin_scene_pass<'encoder>(
    encoder: &'encoder mut wgpu::CommandEncoder,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    clear: [f32; 4],
) -> wgpu::RenderPass<'encoder> {
    let load = wgpu::LoadOp::Clear(clear_color(clear));
    begin_pass(encoder, [color_view, depth_view], None, load)
}

fn clear_color([red, green, blue, alpha]: [f32; 4]) -> wgpu::Color {
    wgpu::Color {
        r: f64::from(red),
        g: f64::from(green),
        b: f64::from(blue),
        a: f64::from(alpha),
    }
}

/// Begins a pass over a colour and a depth target, with fresh depth and marks.
/// Targets of several samples keep nothing but their mean, in `resolve`.
fn begin_pass<'encoder>(
    encoder: &'encoder mut wgpu::CommandEncoder,
    [color_view, depth_view]: [&wgpu::TextureView; 2],
    resolve: Option<&wgpu::TextureView>,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPass<'encoder> {
    let store = if resolve.is_some() {
        wgpu::StoreOp::Discard
    } else {
        wgpu::StoreOp::Store
    };
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Tilewright scene pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: color_view,
            depth_slice: None,
            resolve_target: resolve,
            ops: wgpu::Operations { load, store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0.0),
                store,
            }),
            stencil_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0),
                store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

impl SceneDraws<'_> {
    /// Draws the first quads with every particle between them; no particle
    /// comes after the world.
    fn encode_world(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipelines: &ScenePipelines,
        range: std::ops::Range<usize>,
    ) -> Result<(), Error> {
        let mut start = range.start;
        if let Some(particles) = self.particles {
            for (run, quads) in particles.places().enumerate() {
                if quads > start {
                    self.encode(pass, pipelines, start..quads)?;
                    start = quads;
                }
                particles.draw(pass, run);
            }
        }
        self.encode(pass, pipelines, start..range.end)
    }

    /// Draws a range of the quads.
    fn encode(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipelines: &ScenePipelines,
        range: std::ops::Range<usize>,
    ) -> Result<(), Error> {
        if let Some(light) = self.light {
            pass.set_bind_group(1, &light.field, &[]);
        }
        let sprites = &self.sprites[..range.end];
        // Without copies nothing reads the marks, so no quad writes them.
        let marks_of = |sprite: &PreparedSprite| match pipelines.plain.marking {
            Some(_) => sprite.marks,
            None => (Marks::Keep, 0),
        };
        let same_map =
            |one: &PreparedSprite, other: &PreparedSprite| match (&one.relief, &other.relief) {
                (None, None) => true,
                (Some(one), Some(other)) => one.key == other.key,
                _ => false,
            };
        // Consecutive quads that sample the same texture and relief map the
        // same way share one draw call; order is unchanged.
        let mut current = None;
        let mut start = range.start;
        // Whether the first two vertex buffers are bound from their start.
        let mut whole = false;
        // Which binding of the light is in place.
        let mut lit_as_covered = false;
        let batch = |start: usize| {
            let mut end = start + 1;
            let mut covers = cover::Batch::new(&sprites[start].cover);
            while end < sprites.len()
                && sprites[end].key == sprites[start].key
                && same_map(&sprites[end], &sprites[start])
                && sprites[end].sampling == sprites[start].sampling
                && marks_of(&sprites[end]) == marks_of(&sprites[start])
                && covers.take(&sprites[end].cover)
            {
                end += 1;
            }
            (end, covers)
        };
        let mut next = (start < sprites.len()).then(|| batch(start));
        while let Some((end, covers)) = next {
            next = (end < sprites.len()).then(|| batch(end));
            let between = lit_as_covered && next.as_ref().is_some_and(|(_, next)| next.lies());
            let (marks, mark) = marks_of(&sprites[start]);
            let sampling = sprites[start].sampling;
            let relief = sprites[start].relief.as_ref();
            let covered = covers.binding(between);
            let state = (sampling, marks, mark, relief.is_some(), covered.is_some());
            if current != Some(state) {
                #[cfg(test)]
                cover::CHANGES.set(cover::CHANGES.get() + 1);
                let set = pipelines.of(marks, [relief.is_some(), covered.is_some()])?;
                pass.set_pipeline(set.get(sampling));
                if marks != Marks::Keep {
                    pass.set_stencil_reference(mark);
                }
                current = Some(state);
            }
            if let Some(light) = self.light
                && covered.is_some() != lit_as_covered
            {
                lit_as_covered = covered.is_some();
                let cover = light.cover.as_ref().filter(|_| lit_as_covered);
                pass.set_bind_group(1, cover.unwrap_or(&light.field), &[]);
            }
            pass.set_bind_group(0, covered.unwrap_or(&sprites[start].bind_group), &[]);
            if let Some(map) = relief {
                // Relief vertices lie at other places than the quads' own, so
                // all three buffers are bound from this batch on.
                let light = self
                    .light
                    .and_then(|light| Some((light, light.relief.as_ref()?)));
                let Some((light, ways)) = light else {
                    return Err(Error::Internal("relief vertices missing".to_owned()));
                };
                pass.set_vertex_buffer(0, self.vertices.slice(bytes_before::<Vertex>(start)..));
                pass.set_vertex_buffer(
                    1,
                    light.vertices.slice(bytes_before::<LightVertex>(start)..),
                );
                pass.set_vertex_buffer(2, ways.slice(bytes_before::<ReliefVertex>(map.place)..));
                pass.set_bind_group(2, &map.binding, &[]);
                pass.draw(0..vertex_index(end - start)?, 0..1);
                whole = false;
            } else {
                if !whole {
                    pass.set_vertex_buffer(0, self.vertices.slice(..));
                    if let Some(light) = self.light {
                        pass.set_vertex_buffer(1, light.vertices.slice(..));
                    }
                    whole = true;
                }
                pass.draw(vertex_index(start)?..vertex_index(end)?, 0..1);
            }
            start = end;
        }
        Ok(())
    }
}

/// The first vertex of the quad at `quad`.
fn vertex_index(quad: usize) -> Result<u32, Error> {
    u32::try_from(quad)
        .ok()
        .and_then(|quad| quad.checked_mul(6))
        .ok_or(Error::LimitExceeded)
}

/// Bytes of the `V` vertices of `quads` quads.
const fn bytes_before<V>(quads: usize) -> wgpu::BufferAddress {
    (quads * 6 * std::mem::size_of::<V>()) as wgpu::BufferAddress
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    position: [f32; 3],
    color: [f32; 4],
    uv: [f32; 2],
    effect: f32,
    grayscale: f32,
    glow_color: [f32; 4],
    glow_radius: [f32; 2],
    /// [`FLAG_GLOW`], [`FLAG_ALIGNED`], [`FLAG_SHADED`], [`FLAG_SPOT`] and
    /// [`FLAG_WATER`], which takes over the two glow fields; the corner's shade fills the high half.
    /// A quad's line takes over the glow fields, the colour and the greyscale.
    flags: u32,
    /// The sampled frame's texel x, y, width and height.
    frame: [u16; 4],
    /// Snapped physical bounds and UV endpoints for the reference's aligned
    /// rectangle path. Other quads keep hardware-interpolated UVs.
    screen_rect: [f32; 4],
    uv_rect: [f32; 4],
}

/// The quad draws only its glow halo.
const FLAG_GLOW: u32 = 1;
const FLAG_ALIGNED: u32 = 2;
const FLAG_SHADED: u32 = 4;
const FLAG_SPOT: u32 = 8;
const FLAG_WATER: u32 = 16;
/// With several samples a pixel, the quad holds its texture coordinates
/// within its art, as [`holds_uvs`] says.
const FLAG_HELD: u32 = 32;

impl Vertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 11] = wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x4, 2 => Float32x2, 3 => Float32,
        4 => Float32, 5 => Float32x4, 6 => Float32x2, 7 => Uint32,
        8 => Uint16x4, 9 => Float32x4, 10 => Float32x4
    ];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

/// The relief map of a sprite.
struct PreparedRelief {
    key: TextureKey,
    /// How many quads before it have one too: only those have relief vertices.
    place: usize,
    binding: wgpu::BindGroup,
}

struct PreparedSprite {
    bind_group: wgpu::BindGroup,
    image: Arc<Rgba8Image>,
    uploaded_bytes: u64,
    /// How many textures that were.
    resource_requests: u8,
    key: TextureKey,
    /// Boxed, as scenes have many sprites and few with relief.
    relief: Option<Box<PreparedRelief>>,
    sampling: Sampling,
    /// How it treats the marks, and the mark it leaves.
    marks: (Marks, u32),
    /// The quad's frame, checked against its texture.
    frame: TextureRect,
    cover: CoveredQuad,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct FrameWork {
    resource_requests: u64,
    uploaded_bytes: u64,
    vertex_count: u64,
    vertex_allocation_bytes: u64,
    target_allocation_bytes: u64,
    readback_bytes: u64,
}

#[allow(clippy::cast_precision_loss)]
fn vertices(
    scene: &SceneBundle,
    prepared: &[PreparedSprite],
    smooth: bool,
) -> Result<Vec<Vertex>, Error> {
    let viewport = scene.viewport();
    let mut output = Vec::with_capacity(scene.quads().len().saturating_mul(6));
    for (quad, prepared) in scene.quads().iter().zip(prepared) {
        let z = depth_value(quad);
        let effect = effect_amount(quad, scene.clock_millis());
        let line = scene.line_of(quad);
        let (glow_color, glow_radius, mut flags) = match (quad.glow, quad.water, line) {
            (Some(glow), ..) => (glow.color, [glow.radius_uv; 4], FLAG_GLOW),
            (None, None, Some(line)) => (line.color, [line.step_uv; 4], 0),
            (None, Some(water), _) => (
                [water.time, water.ripple, water.glint, 0.0],
                water.at,
                FLAG_WATER,
            ),
            (None, None, None) => ([0.0; 4], [prepared.cover.rows_origin(); 4], 0),
        };
        let (color, grayscale) = line.map_or((quad.color, quad.grayscale), |line| {
            (line.inner, line.light)
        });
        // Frames lie inside textures no larger than the device's 2D limit,
        // which never exceeds 16 bits.
        let frame = [
            prepared.frame.x,
            prepared.frame.y,
            prepared.frame.width,
            prepared.frame.height,
        ]
        .map(u16::try_from);
        let [Ok(left), Ok(top), Ok(width), Ok(height)] = frame else {
            return Err(Error::LimitExceeded);
        };
        let frame = [left, top, width, height];
        let snapped = Quad {
            positions: quad.positions.map(|point| point.map(subpixel_position)),
            ..*quad
        };
        let held = smooth && quad.layer != Layer::Interface && holds_uvs(quad);
        let shades = quad.shade.map(packed_shade);
        // Only held quads need them, and finding them for all costs time.
        let [low, high] = if held {
            shade_bounds(shades.map(f32::from)).map(|shade| shade / SHADE_STEPS)
        } else {
            [0.0; 2]
        };
        // They go in the rectangle's place, or beside one in that of the texture
        // coordinates, which it gives.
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
        let shades = shades.map(u32::from);
        if shades
            .iter()
            .any(|shade| *shade != u32::from(packed_shade(1.0)))
        {
            flags |= FLAG_SHADED;
        }
        let vertex = |corner: usize| {
            let [x, y] = snapped.positions[corner];
            Vertex {
                position: [
                    x.mul_add(2.0 / viewport.width as f32, -1.0),
                    1.0 - y * 2.0 / viewport.height as f32,
                    z,
                ],
                color,
                uv: bounds.unwrap_or(quad.uvs[corner]),
                effect,
                grayscale,
                glow_color,
                glow_radius: glow_radius[corner],
                flags: flags | (shades[corner] << 16),
                frame,
                screen_rect,
                uv_rect,
            }
        };
        output.extend_from_slice(&[
            vertex(0),
            vertex(1),
            vertex(2),
            vertex(0),
            vertex(2),
            vertex(3),
        ]);
    }
    Ok(output)
}

/// What a lit scene's vertices carry besides [`Vertex`], in the same order.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LightVertex {
    at: [f32; 3],
    tiles: [u16; 4],
    /// The ground plane's layer and the samples along a tile's side, which
    /// are 0 for a quad without light. The high bytes are [`cover::packed`].
    layer: [u16; 2],
}

impl LightVertex {
    const ATTRIBUTES: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![11 => Float32x3, 12 => Uint16x4, 13 => Uint16x2];

    fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBUTES,
        }
    }
}

fn light_vertices(scene: &SceneBundle, field: &LightField) -> Vec<LightVertex> {
    // A field has at most 4 steps.
    let steps = u16::try_from(field.steps()).unwrap_or(0);
    // The other pipelines know nothing of a kind.
    let lying = cover::lying(scene).is_some();
    scene
        .quads()
        .iter()
        .flat_map(|quad| {
            [0, 1, 2, 0, 2, 3].map(|corner| {
                quad.light.map_or_else(LightVertex::zeroed, |light| {
                    let [land, own] = if lying { cover::packed(&light) } else { [0; 2] };
                    LightVertex {
                        at: light.at[corner],
                        tiles: light.tiles,
                        layer: [(light.level * 2) | land, steps | own],
                    }
                })
            })
        })
        .collect()
}

/// Writes `contents` into the cached vertex buffer, first replacing it if it
/// is too small. Returns the buffer and the bytes allocated for it.
fn fill_vertex_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    cache: &mut Option<VertexCache>,
    contents: &[u8],
    limit: u64,
) -> Result<(wgpu::Buffer, u64), Error> {
    let required = u64::try_from(contents.len().max(4)).map_err(|_| Error::LimitExceeded)?;
    let kept = cache.take().filter(|cache| cache.capacity >= required);
    let (cached, allocated) = if let Some(kept) = kept {
        (kept, 0)
    } else {
        let capacity = vertex_buffer_capacity(required, limit)?;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Tilewright shared frame vertices"),
            size: capacity,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (VertexCache { buffer, capacity }, capacity)
    };
    if !contents.is_empty() {
        queue.write_buffer(&cached.buffer, 0, contents);
    }
    let buffer = cached.buffer.clone();
    *cache = Some(cached);
    Ok((buffer, allocated))
}

/// The quads in runs that show the same texture, which is looked up once for
/// each: telling two alike is much cheaper than hashing their digests.
fn runs(quads: &[Quad]) -> impl Iterator<Item = &[Quad]> {
    quads.chunk_by(|quad, next| quad.texture() == next.texture())
}

/// Missing textures decoded for one scene, before any is uploaded, and the
/// byte counts that bound them.
#[derive(Default)]
struct Staging {
    decoded: Vec<(TextureKey, Arc<Rgba8Image>)>,
    positions: HashMap<TextureKey, usize>,
    /// Cached textures already charged to the working set.
    charged: HashSet<TextureKey>,
    /// Set once the scene's textures cannot all fit; later textures are
    /// checked but not decoded.
    over_budget: bool,
    /// Sizes of the textures checked after that.
    sizes: HashMap<TextureKey, (u32, u32)>,
    /// The frames that need rows, in the order they were charged.
    rows: Vec<(TextureKey, TextureRect)>,
    rows_seen: HashSet<(TextureKey, TextureRect)>,
    last_rows: Option<(TextureKey, TextureRect)>,
    working_set_bytes: u64,
    staged_bytes: u64,
    unused_bytes: u64,
}

impl Staging {
    /// The size of a texture this scene has already staged or checked.
    fn size(&self, key: TextureKey) -> Option<(u32, u32)> {
        self.positions
            .get(&key)
            .map(|index| {
                let image = &self.decoded[*index].1;
                (image.width(), image.height())
            })
            .or_else(|| self.sizes.get(&key).copied())
    }

    /// Charges a cached texture to the working set at its first quad.
    fn charge_cached(&mut self, key: TextureKey, image: &Rgba8Image) -> Result<(), Error> {
        if self.charged.insert(key) {
            self.working_set_bytes =
                add_working_set_bytes(self.working_set_bytes, image.pixels().len() as u64)
                    .map_err(|_| Error::LimitExceeded)?;
        }
        Ok(())
    }
}

/// Whether decoding `incoming` more bytes beside `cached` and `staged` ones
/// would pass the CPU texture budget.
fn decoding_needs_room(cached: u64, staged: u64, incoming: u64) -> bool {
    cached.saturating_add(staged).saturating_add(incoming)
        > DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES
}

#[derive(Debug, Eq, PartialEq)]
enum Admission {
    Fits,
    EvictUnused,
    Exceeds,
}

/// Whether a texture of `incoming` decoded bytes fits beside the `cached`
/// and `staged` ones, fits once the `unused` cached bytes are evicted, or
/// cannot fit at all.
fn decode_admission(cached: u64, unused: u64, staged: u64, incoming: u64) -> Admission {
    if !decoding_needs_room(cached, staged, incoming) {
        Admission::Fits
    } else if unused > 0 && !decoding_needs_room(cached.saturating_sub(unused), staged, incoming) {
        Admission::EvictUnused
    } else {
        Admission::Exceeds
    }
}

fn load_blob(key: TextureKey, resources: &dyn ResourceProvider) -> Result<ResourceBlob, Error> {
    resources
        .load(ResourceRequest {
            id: key.0,
            revision: key.1,
            digest: key.2,
            maximum_bytes: DEFAULT_MAXIMUM_RESOURCE_BYTES,
        })
        .map_err(|error| Error::Resource(error.to_string()))
}

/// Bytes to allocate for a vertex stream of `required` bytes: the next power
/// of two, capped at the device's largest buffer (kept 4-byte aligned).
/// Streams larger than that buffer are rejected.
fn vertex_buffer_capacity(required: u64, maximum: u64) -> Result<u64, Error> {
    let maximum = maximum & !3;
    if required > maximum {
        return Err(Error::LimitExceeded);
    }
    Ok(required
        .checked_next_power_of_two()
        .map_or(maximum, |capacity| capacity.min(maximum)))
}

/// Whether admitting `missing` textures of `missing_bytes` to a cache that
/// holds `cached` textures of `cached_bytes` would exceed its entry or byte
/// bound, so textures the next scene does not use must be evicted first.
fn texture_cache_must_evict(
    cached: usize,
    cached_bytes: u64,
    missing: usize,
    missing_bytes: u64,
) -> bool {
    cached.saturating_add(missing) > MAXIMUM_CACHED_TEXTURES
        || cached_bytes.saturating_add(missing_bytes) > DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES
}

fn depth_value(quad: &Quad) -> f32 {
    let layer = match quad.layer {
        Layer::World => 0.0,
        Layer::Effect => 1.0,
        Layer::Interface => 2.0,
    };
    let depth = (f32::from(quad.depth) - f32::from(i16::MIN)) / f32::from(u16::MAX);
    (layer + depth) / 3.0
}

#[allow(clippy::cast_precision_loss)]
fn effect_amount(quad: &Quad, clock_millis: u64) -> f32 {
    if quad.layer == Layer::Effect {
        (clock_millis % 1_000) as f32 / 1_000.0 * 0.15
    } else {
        0.0
    }
}

type SemanticPlanes = (Vec<u32>, Vec<i16>, Vec<u8>);

fn semantic_planes(
    scene: &SceneBundle,
    prepared: &[PreparedSprite],
) -> Result<SemanticPlanes, Error> {
    let viewport = scene.viewport();
    let pixels = (viewport.width as usize)
        .checked_mul(viewport.height as usize)
        .ok_or(Error::LimitExceeded)?;
    let mut semantic = vec![0; pixels];
    let mut depth = vec![i16::MIN; pixels];
    let mut coverage = vec![0; pixels];
    for (quad, prepared) in scene.quads().iter().zip(prepared) {
        // Scene validation rejects pickable glow quads, so `pickable` alone
        // selects the quads that mark these planes, as in the reference.
        if !quad.pickable {
            continue;
        }
        mark_quad(
            viewport.width,
            viewport.height,
            quad,
            &mut semantic,
            &mut depth,
            &mut coverage,
            &prepared.image,
            prepared.frame,
        );
    }
    Ok((semantic, depth, coverage))
}

#[allow(clippy::too_many_arguments)]
fn mark_quad(
    width: u32,
    height: u32,
    quad: &Quad,
    semantic: &mut [u32],
    depth: &mut [i16],
    coverage: &mut [u8],
    image: &Rgba8Image,
    frame: TextureRect,
) {
    for_each_quad_pixel(quad, width, height, |_x, _y, index, u, v, _| {
        let alpha = shade_quad_rgba8(
            sample_quad_rgba8(image, frame, u, v, quad.sampling).map(f32::from),
            quad,
            1.0,
            0,
        )[3];
        if alpha != 0 {
            semantic[index] = quad.semantic_id.0;
            depth[index] = quad.depth;
            coverage[index] = alpha;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::WgpuRenderer;
    use tilewright_render_api::{Error, RenderRequest, Renderer};
    use tilewright_render_testkit::{
        ReferenceRenderer, atlas_provider, atlas_scene, bloom_world_scene, contact_world_scene,
        effects_world_scene, fog_world_scene, grade_world_scene, graded_bloom_world_scene,
        hidden_line_scenes, hidden_line_world_scene, iso_world_scene, large_art_world_scene,
        levels_world_scene, lit_show_through_world_scene, lit_water_world_scene, lit_world_scene,
        moving_effects_world_scene, offscreen_target, pictures_world_scene, pivot_world_scene,
        show_through_world_scene, sky_world_scene, solid_world_provider, solid_world_scene,
        storey_cut_world_scene, storeys_world_scene, surfaces_world_scene, synthetic_provider,
        synthetic_scene, terrain_world_scene, top_down_world_scene, water_world_scene,
        world_provider,
    };

    /// Renders a scene on the GPU and the reference, requiring exact
    /// semantic, depth and coverage planes and RGBA within one step.
    pub(crate) fn assert_matches_reference(
        scene: &tilewright_scene::SceneBundle,
        resources: &std::sync::Arc<tilewright_render_testkit::FakeResourceProvider>,
    ) -> Option<tilewright_render_api::FrameOutput> {
        assert_matches_reference_with_allowance(scene, resources, 1)
    }

    pub(crate) fn assert_matches_reference_with_allowance(
        scene: &tilewright_scene::SceneBundle,
        resources: &std::sync::Arc<tilewright_render_testkit::FakeResourceProvider>,
        allowance: u8,
    ) -> Option<tilewright_render_api::FrameOutput> {
        let viewport = scene.viewport();
        let target = offscreen_target(viewport.width, viewport.height);
        let Ok(mut renderer) = WgpuRenderer::new(target) else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return None;
        };
        let request = RenderRequest {
            scene,
            resources: resources.clone(),
        };
        let frame = renderer.render(request.clone()).unwrap();
        let reference = ReferenceRenderer::new(target)
            .unwrap()
            .render(request)
            .unwrap();
        assert_eq!(frame.semantic_ids, reference.semantic_ids);
        assert_eq!(frame.depth, reference.depth);
        assert_eq!(frame.coverage, reference.coverage);
        let (index, difference) = frame
            .rgba8
            .iter()
            .zip(&reference.rgba8)
            .map(|(actual, expected)| actual.abs_diff(*expected))
            .enumerate()
            .max_by_key(|(_, difference)| *difference)
            .unwrap_or((0, 0));
        assert!(
            difference <= allowance,
            "{}x{} scene differs from the reference by {difference} (allowance {allowance}) at byte {index}: GPU={}, reference={}",
            viewport.width,
            viewport.height,
            frame.rgba8[index],
            reference.rgba8[index],
        );
        Some(frame)
    }

    #[test]
    fn atlas_frames_match_the_reference_when_a_gpu_adapter_is_available() {
        let scene = atlas_scene(112, 64).unwrap();
        let Some(frame) = assert_matches_reference(&scene, &atlas_provider().unwrap()) else {
            return;
        };
        // One atlas texture is requested once for every layer and tile.
        assert_eq!(frame.metrics.resource_requests, 1);
        assert_eq!(frame.metrics.uploaded_bytes, 64 * 64 * 4);
    }

    #[test]
    fn frames_outside_their_texture_fail_before_any_upload() {
        use tilewright_scene::{SceneBundle, SceneLimits, TextureRect};
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(112, 64)) else {
            eprintln!("skipping GPU frame test: no supported adapter");
            return;
        };
        let scene = atlas_scene(112, 64).unwrap();
        let mut quads = scene.quads().to_vec();
        quads[3].frame = Some(TextureRect {
            x: 63,
            y: 63,
            width: 2,
            height: 1,
        });
        let outside = SceneBundle::from_quads(
            scene.revision(),
            scene.clock_millis(),
            scene.viewport(),
            scene.clear_color(),
            quads,
            SceneLimits::default(),
        )
        .unwrap();
        let error = renderer
            .render(RenderRequest {
                scene: &outside,
                resources: atlas_provider().unwrap(),
            })
            .unwrap_err();
        assert!(
            matches!(&error, tilewright_render_api::Error::Resource(message) if message.contains("FrameOutOfBounds")),
            "{error:?}"
        );
        assert!(renderer.textures.is_empty());
        // The valid scene still renders on the same renderer.
        let frame = renderer
            .render(RenderRequest {
                scene: &scene,
                resources: atlas_provider().unwrap(),
            })
            .unwrap();
        assert_eq!(frame.metrics.resource_requests, 1);
    }

    #[test]
    fn oversized_vertex_streams_fail_before_loading_resources() {
        use tilewright_render_resources::{
            Error as ResourceError, ResourceBlob, ResourceProvider, ResourceRequest,
        };
        use tilewright_scene::{
            Digest256, Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId,
            Viewport,
        };
        struct Refusing;
        impl ResourceProvider for Refusing {
            fn load(&self, _request: ResourceRequest) -> Result<ResourceBlob, ResourceError> {
                Err(ResourceError::NotFound)
            }
        }
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(4, 4)) else {
            eprintln!("skipping GPU vertex limit test: no supported adapter");
            return;
        };
        // One quad more than the vertex buffer limit holds.
        let quad_bytes = 6 * u32::try_from(std::mem::size_of::<super::Vertex>()).unwrap();
        let count = (256_u32 << 20) / quad_bytes + 1;
        let quads = (0..count).map(|index| Quad {
            semantic_id: SemanticId(index + 1),
            part: 0,
            resource_id: ResourceId(1),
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
        });
        let viewport = Viewport {
            width: 4,
            height: 4,
            scale_milli: 1_000,
        };
        let limits = SceneLimits {
            maximum_quads: usize::MAX,
            maximum_raster_samples: u64::MAX,
            ..SceneLimits::default()
        };
        let scene = SceneBundle::from_quads(1, 0, viewport, [0.0; 4], quads, limits).unwrap();
        // The refusing provider would fail any load; the limit comes first.
        let result = renderer.render(RenderRequest {
            scene: &scene,
            resources: std::sync::Arc::new(Refusing),
        });
        assert_eq!(
            result.err(),
            Some(tilewright_render_api::Error::LimitExceeded)
        );
    }

    #[test]
    fn vertex_buffers_stay_within_the_device_buffer_limit() {
        use super::vertex_buffer_capacity;
        let limit = 256 << 20;
        // The current vertex stream must fit before any resources load.
        let quad_bytes = 6 * std::mem::size_of::<super::Vertex>() as u64;
        assert!(vertex_buffer_capacity(600_000 * quad_bytes, limit).is_err());
        // Rounding up to a power of two never passes the device limit.
        assert_eq!(vertex_buffer_capacity(150 << 20, limit), Ok(limit));
        assert_eq!(vertex_buffer_capacity(100 << 20, limit), Ok(128 << 20));
        assert_eq!(vertex_buffer_capacity(504, limit), Ok(512));
        assert_eq!(vertex_buffer_capacity(limit, limit + 3), Ok(limit));
    }

    #[test]
    fn texture_cache_evicts_before_exceeding_either_bound() {
        use super::{
            DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES as BYTES, MAXIMUM_CACHED_TEXTURES as CAP,
            texture_cache_must_evict,
        };
        assert!(!texture_cache_must_evict(10, 1 << 20, 10, 1 << 20));
        assert!(!texture_cache_must_evict(CAP - 1, 0, 1, 0));
        assert!(texture_cache_must_evict(CAP, 0, 1, 0));
        assert!(!texture_cache_must_evict(1, BYTES - 1, 1, 1));
        assert!(texture_cache_must_evict(1, BYTES - 1, 1, 2));
        assert!(texture_cache_must_evict(1, u64::MAX, 1, 1));
    }

    #[test]
    fn staged_decodes_share_the_budget_with_the_cache() {
        use super::{
            Admission, DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES as BYTES, decode_admission,
            decoding_needs_room,
        };
        // A nearly full cache must make room before a disjoint scene decodes
        // its own nearly full working set.
        assert!(decoding_needs_room(BYTES - 1, 0, 16));
        assert!(decoding_needs_room(BYTES / 2, BYTES / 2, 1));
        assert!(!decoding_needs_room(BYTES / 2, BYTES / 4, BYTES / 4));
        assert!(decoding_needs_room(u64::MAX, 1, 1));
        assert_eq!(decode_admission(BYTES / 2, 0, 0, 16), Admission::Fits);
        assert_eq!(
            decode_admission(BYTES - 8, BYTES - 8, 0, 16),
            Admission::EvictUnused
        );
        // When the scene reuses every cached texture, eviction frees nothing
        // and the texture is refused before it is decoded.
        assert_eq!(decode_admission(BYTES - 8, 0, 0, 16), Admission::Exceeds);
        assert_eq!(decode_admission(BYTES - 8, 4, 0, 16), Admission::Exceeds);
    }

    /// Adds as many textures as the cache may hold, which no scene uses, so
    /// the next frame evicts. There must be one to copy.
    pub(crate) fn fill_texture_cache(renderer: &mut WgpuRenderer) {
        let unused = renderer
            .textures
            .values()
            .next()
            .map(super::TextureCacheEntry::again);
        let entry = unused.unwrap();
        for index in 0..super::MAXIMUM_CACHED_TEXTURES as u64 {
            renderer.textures.insert(
                (
                    tilewright_scene::ResourceId(1_000 + index),
                    1,
                    tilewright_scene::Digest256([9; 32]),
                ),
                entry.again(),
            );
        }
    }

    #[test]
    fn scenes_reuse_and_evict_cached_textures_by_working_set() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(16, 16)) else {
            eprintln!("skipping GPU cache test: no supported adapter");
            return;
        };
        let scene = synthetic_scene(16, 16).unwrap();
        let render = |renderer: &mut WgpuRenderer| {
            renderer
                .render(RenderRequest {
                    scene: &scene,
                    resources: synthetic_provider().unwrap(),
                })
                .unwrap()
                .metrics
        };
        assert_eq!(render(&mut renderer).resource_requests, 1);
        assert_eq!(render(&mut renderer).resource_requests, 0);
        // A full cache of unused textures is evicted, but the scene's own
        // texture stays cached and is not requested again.
        fill_texture_cache(&mut renderer);
        assert_eq!(render(&mut renderer).resource_requests, 0);
        assert!(renderer.textures.len() <= super::MAXIMUM_CACHED_TEXTURES);
    }

    /// Nothing about a texture is remembered from one frame to the next but
    /// what the cache holds under its whole identity, digest included.
    #[test]
    fn a_texture_stored_again_under_its_number_shows_in_every_run() {
        use tilewright_render_testkit::{FakeResourceProvider, texture_envelope};
        use tilewright_scene::ResourceId;
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(4, 4)) else {
            eprintln!("skipping GPU cache test: no supported adapter");
            return;
        };
        let first = Large::new().quad(1, 0);
        let mut draw = |second: [u8; 4]| {
            let provider = FakeResourceProvider::default();
            let stored: [(Vec<u8>, _); 2] =
                [[250, 0, 0, 255], second].map(|color| texture_envelope(1, 1, &[color]));
            let digests = stored.each_ref().map(|(_, digest)| *digest);
            for (revision, (bytes, _)) in (1..).zip(stored) {
                provider.insert(ResourceId(1), revision, bytes).unwrap();
            }
            // A pixel each, of the revisions 1, 1, 2, 2 and so on down the rows.
            let quads = (0..16_u16).map(|at| {
                let texture = usize::from(at / 2 % 2);
                let [x, y] = [at % 4, at / 4].map(f32::from);
                tilewright_scene::Quad {
                    semantic_id: tilewright_scene::SemanticId(u32::from(at) + 1),
                    painter_order: at.into(),
                    resource_revision: texture as u64 + 1,
                    resource_digest: digests[texture],
                    frame: None,
                    positions: [[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]],
                    uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    ..first
                }
            });
            let frame = renderer
                .render(RenderRequest {
                    scene: &tiny_scene(quads.collect()),
                    resources: std::sync::Arc::new(provider),
                })
                .unwrap();
            for (at, pixel) in frame.rgba8.chunks_exact(4).enumerate() {
                let expected = if at / 2 % 2 == 0 {
                    [250, 0, 0, 255]
                } else {
                    second
                };
                assert_eq!(pixel, expected, "{at}");
            }
            (frame.metrics.resource_requests, renderer.textures.len())
        };
        assert_eq!(draw([0, 240, 0, 255]), (2, 2));
        assert_eq!(draw([0, 240, 0, 255]), (0, 2));
        // Removed and stored again with other pixels.
        assert_eq!(draw([0, 0, 230, 255]), (1, 3));
        assert_eq!(draw([0, 240, 0, 255]), (0, 3));
    }

    #[test]
    fn a_quad_beside_one_of_almost_the_same_texture_needs_its_own() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(4, 4)) else {
            eprintln!("skipping GPU texture test: no supported adapter");
            return;
        };
        let (bytes, digest) = tilewright_render_testkit::texture_envelope(1, 1, &[[9, 9, 9, 255]]);
        let provider = tilewright_render_testkit::FakeResourceProvider::default();
        let id = tilewright_scene::ResourceId(1);
        provider.insert(id, 1, bytes).unwrap();
        let provider = std::sync::Arc::new(provider);
        let stored = tilewright_scene::Quad {
            resource_digest: digest,
            ..Large::new().quad(1, 0)
        };
        let next = tilewright_scene::Quad {
            part: 1,
            painter_order: 2,
            ..stored
        };
        let mut draw = |next| {
            let scene = tiny_scene(vec![stored, next]);
            let resources = provider.clone();
            renderer.render(RenderRequest {
                scene: &scene,
                resources,
            })
        };
        assert!(draw(next).is_ok());
        for other in [
            tilewright_scene::Quad {
                resource_revision: 2,
                ..next
            },
            tilewright_scene::Quad {
                resource_digest: tilewright_scene::Digest256([1; 32]),
                ..next
            },
        ] {
            let refused = draw(other);
            assert!(matches!(
                refused,
                Err(tilewright_render_api::Error::Resource(_))
            ));
        }
    }

    #[test]
    fn neighbours_that_share_a_texture_leave_their_own_marks() {
        use tilewright_scene::{Quad, Reveal};
        let (bytes, digest) = tilewright_render_testkit::texture_envelope(1, 1, &[[9, 9, 9, 255]]);
        let provider = tilewright_render_testkit::FakeResourceProvider::default();
        let id = tilewright_scene::ResourceId(1);
        provider.insert(id, 1, bytes).unwrap();
        let first = Large::new().quad(1, 0);
        // A copy shows on what covers its original, and not on the original.
        let quads = [Reveal::Seen, Reveal::None, Reveal::Copy].into_iter();
        let quads = (0_u16..).zip(quads).map(|(at, reveal)| {
            let right = [4.0, 2.0, 4.0][usize::from(at)];
            Quad {
                part: at,
                painter_order: at.into(),
                resource_digest: digest,
                positions: [[0.0, 0.0], [right, 0.0], [right, 4.0], [0.0, 4.0]],
                color: [1.0, 1.0, 1.0, 0.5],
                pickable: false,
                reveal,
                ..first
            }
        });
        assert_matches_reference(&tiny_scene(quads.collect()), &std::sync::Arc::new(provider));
    }

    #[test]
    fn lost_devices_fail_with_device_lost() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(16, 16)) else {
            eprintln!("skipping GPU device-loss test: no supported adapter");
            return;
        };
        let scene = synthetic_scene(16, 16).unwrap();
        let request = RenderRequest {
            scene: &scene,
            resources: synthetic_provider().unwrap(),
        };
        renderer.render(request.clone()).unwrap();
        renderer.device.destroy();
        assert_eq!(
            renderer.render(request).err(),
            Some(tilewright_render_api::Error::DeviceLost)
        );
    }

    #[test]
    fn vertex_layout_matches_the_reference_accounting() {
        assert_eq!(
            std::mem::size_of::<super::Vertex>() as u64,
            tilewright_render_testkit::VERTEX_BYTES
        );
        let limits = wgpu::Limits::downlevel_webgl2_defaults();
        assert!(super::Vertex::ATTRIBUTES.len() <= limits.max_vertex_attributes as usize);
        assert!(
            std::mem::size_of::<super::Vertex>() <= limits.max_vertex_buffer_array_stride as usize
        );
        // The ten user varyings contain 27 scalar components; no storage
        // buffers, float64, or additional inter-stage locations are needed.
        assert!(10 <= limits.max_inter_stage_shader_variables);
        assert_eq!(
            std::mem::size_of::<super::LightVertex>() as u64,
            tilewright_render_testkit::LIGHT_VERTEX_BYTES
        );
        assert_eq!(
            std::mem::size_of::<super::ReliefVertex>() as u64,
            tilewright_render_testkit::RELIEF_VERTEX_BYTES
        );
        // Quads with a relief map read 15 attributes and pass 13 values on.
        let attributes = super::relief::layouts()
            .iter()
            .map(|layout| layout.attributes.len())
            .sum::<usize>();
        assert_eq!(attributes, 15);
        assert!(attributes <= limits.max_vertex_attributes as usize);
        assert!(13 <= limits.max_inter_stage_shader_variables);
        assert!(3 <= limits.max_bind_groups && 3 <= limits.max_vertex_buffers);
    }

    #[test]
    fn exact_pixel_edges_nearest_ties_and_byte_rounding_match_the_reference() {
        use tilewright_render_testkit::{shared_ui_provider, shared_ui_scene, structural_scene};
        // Whole-texture nearest v=.5 at (28,22), plus staged filtered/tinted
        // colors formerly differing by two channels in the unaligned target.
        assert_matches_reference_with_allowance(
            &structural_scene(48, 48).unwrap(),
            &synthetic_provider().unwrap(),
            tilewright_render_testkit::corpus_maximum_rgba_channel_difference("structural-fog-ui"),
        );
        assert_matches_reference(
            &synthetic_scene(31, 17).unwrap(),
            &synthetic_provider().unwrap(),
        );
        // Real font frames have ink exactly at included top pixel centers,
        // including (250,134) at 1.25 DPI and (370,82) at 1.5 DPI. The same
        // fixtures exercise cropped glyphs and arbitrary filter fractions.
        for (name, width, height) in [
            ("shared-ui-dpi-125", 400, 240),
            ("shared-ui-dpi-150", 480, 288),
        ] {
            assert_matches_reference_with_allowance(
                &shared_ui_scene(width, height).unwrap(),
                &shared_ui_provider().unwrap(),
                tilewright_render_testkit::corpus_maximum_rgba_channel_difference(name),
            );
        }
    }

    #[test]
    fn aligned_flips_and_outside_frame_coordinates_match_the_reference() {
        use tilewright_scene::{SceneBundle, SceneLimits, TextureRect, Viewport};
        let original = synthetic_scene(31, 17).unwrap();
        for flipped in [false, true] {
            let mut quads = original.quads().to_vec();
            for (index, quad) in quads.iter_mut().enumerate() {
                // A smaller frame exercises clamping, while coordinates
                // outside 0..1 must remain transparent rather than smeared.
                quad.frame = Some(TextureRect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 2,
                });
                let (left, right) = if flipped {
                    (1.25, -0.25)
                } else {
                    (-0.25, 1.25)
                };
                quad.uvs = [[left, 1.25], [right, 1.25], [right, -0.25], [left, -0.25]];
                quad.positions = [[1.5, 1.5], [27.5, 1.5], [27.5, 16.5], [1.5, 16.5]];
                quad.painter_order = u32::try_from(index).unwrap();
            }
            let scene = SceneBundle::from_quads(
                1,
                375,
                Viewport {
                    width: 31,
                    height: 17,
                    scale_milli: 1000,
                },
                original.clear_color(),
                quads,
                SceneLimits::default(),
            )
            .unwrap();
            assert_matches_reference(&scene, &synthetic_provider().unwrap());
        }
    }

    #[test]
    fn solid_scenes_are_refused_when_a_gpu_adapter_is_available() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(16, 16)) else {
            eprintln!("skipping the refusal test: no supported adapter");
            return;
        };
        let error = renderer
            .render(RenderRequest {
                scene: &solid_world_scene(0, 16, 16).unwrap(),
                resources: solid_world_provider().unwrap(),
            })
            .unwrap_err();
        assert!(matches!(error, Error::BackendUnavailable(_)), "{error:?}");
    }

    #[test]
    fn renders_offscreen_when_a_gpu_adapter_is_available() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(16, 16)) else {
            eprintln!("skipping GPU smoke test: no supported adapter");
            return;
        };
        let scene = synthetic_scene(16, 16).unwrap();
        let request = RenderRequest {
            scene: &scene,
            resources: synthetic_provider().unwrap(),
        };
        let frame = renderer.render(request.clone()).unwrap();
        let reference = ReferenceRenderer::new(offscreen_target(16, 16))
            .unwrap()
            .render(request)
            .unwrap();
        assert_eq!(frame.rgba8.len(), 16 * 16 * 4);
        assert!(frame.rgba8.windows(4).any(|pixel| pixel != [5, 8, 13, 255]));
        assert_eq!(frame.semantic_ids, reference.semantic_ids);
        assert_eq!(frame.depth, reference.depth);
        assert_eq!(frame.coverage, reference.coverage);
        let (maximum_index, maximum_channel_difference) = frame
            .rgba8
            .iter()
            .zip(reference.rgba8.iter())
            .enumerate()
            .map(|(index, (actual, expected))| (index, actual.abs_diff(*expected)))
            .max_by_key(|(_, difference)| *difference)
            .unwrap();
        assert!(
            maximum_channel_difference <= 1,
            "maximum RGBA difference: {maximum_channel_difference} at byte {maximum_index}; GPU={}, reference={}",
            frame.rgba8[maximum_index],
            reference.rgba8[maximum_index],
        );
        assert_eq!(frame.metrics.frames_submitted, 1);
        assert_eq!(frame.metrics.resource_requests, 1);
        assert_eq!(frame.metrics.uploaded_bytes, 16);
        assert_eq!(frame.metrics.vertex_count, 18);
        assert_eq!(frame.metrics.vertex_allocation_bytes, 2_048);
        assert_eq!(frame.metrics.target_allocation_bytes, 16 * 16 * 12);

        let reused = renderer
            .render(RenderRequest {
                scene: &scene,
                resources: synthetic_provider().unwrap(),
            })
            .unwrap();
        assert_eq!(reused.metrics.frames_submitted, 2);
        assert_eq!(reused.metrics.target_allocation_bytes, 0);
        assert_eq!(reused.metrics.vertex_allocation_bytes, 0);
        assert_eq!(reused.metrics.resource_requests, 0);
        assert_eq!(reused.metrics.uploaded_bytes, 0);

        renderer.resize(31, 17).unwrap();
        let resized_scene = synthetic_scene(31, 17).unwrap();
        let resized = renderer
            .render(RenderRequest {
                scene: &resized_scene,
                resources: synthetic_provider().unwrap(),
            })
            .unwrap();
        assert_eq!(resized.metrics.frames_submitted, 3);
        assert_eq!(resized.metrics.surface_reconfigurations, 1);
        assert_eq!(resized.metrics.vertex_allocation_bytes, 0);

        for _ in 0..3 {
            let mut recreated = WgpuRenderer::new(offscreen_target(8, 8)).unwrap();
            let recreated_scene = synthetic_scene(8, 8).unwrap();
            recreated
                .render(RenderRequest {
                    scene: &recreated_scene,
                    resources: synthetic_provider().unwrap(),
                })
                .unwrap();
        }
    }

    /// A renderer holding only the atlas in its cache, a scene of the given
    /// quads, and a quad on the uncached synthetic texture with a frame
    /// outside it.
    fn cached_atlas_case() -> Option<(
        WgpuRenderer,
        impl Fn(Vec<tilewright_scene::Quad>) -> tilewright_scene::SceneBundle,
        tilewright_scene::Quad,
    )> {
        use tilewright_render_testkit::synthetic_digest;
        use tilewright_scene::{
            Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId, TextureRect,
            Viewport,
        };
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(112, 64)) else {
            eprintln!("skipping GPU frame-order test: no supported adapter");
            return None;
        };
        renderer
            .render(RenderRequest {
                scene: &atlas_scene(112, 64).unwrap(),
                resources: atlas_provider().unwrap(),
            })
            .unwrap();
        let rebuild = |quads: Vec<Quad>| {
            let viewport = Viewport {
                width: 112,
                height: 64,
                scale_milli: 1_000,
            };
            SceneBundle::from_quads(9, 0, viewport, [0.0; 4], quads, SceneLimits::default())
                .unwrap()
        };
        let outside = Quad {
            semantic_id: SemanticId(900),
            part: 0,
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: synthetic_digest(),
            frame: Some(TextureRect {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            }),
            positions: [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
            uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            depth: 0,
            painter_order: 0,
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
        };
        Some((renderer, rebuild, outside))
    }

    fn is_out_of_bounds(
        result: Result<tilewright_render_api::FrameOutput, tilewright_render_api::Error>,
    ) -> bool {
        matches!(result, Err(tilewright_render_api::Error::Resource(message)) if message.contains("FrameOutOfBounds"))
    }

    #[test]
    fn cached_frames_are_checked_before_any_texture_loads() {
        use tilewright_render_resources::{
            Error as ResourceError, ResourceBlob, ResourceProvider, ResourceRequest,
        };
        use tilewright_scene::{Quad, TextureRect};
        struct Refusing;
        impl ResourceProvider for Refusing {
            fn load(&self, _request: ResourceRequest) -> Result<ResourceBlob, ResourceError> {
                Err(ResourceError::NotFound)
            }
        }
        let Some((mut renderer, rebuild, outside)) = cached_atlas_case() else {
            return;
        };
        // A bad frame on the cached atlas fails before the scene's missing
        // texture is requested, which the provider would refuse.
        let mut quads = atlas_scene(112, 64).unwrap().quads().to_vec();
        quads[0].frame = Some(TextureRect {
            x: 60,
            y: 60,
            width: 8,
            height: 1,
        });
        quads.push(Quad {
            frame: None,
            ..outside
        });
        assert!(is_out_of_bounds(renderer.render(RenderRequest {
            scene: &rebuild(quads),
            resources: std::sync::Arc::new(Refusing),
        })));
    }

    #[test]
    fn missing_frames_are_checked_before_their_texture_evicts() {
        use tilewright_render_resources::DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES;
        use tilewright_scene::{Quad, TextureRect};
        let Some((mut renderer, rebuild, outside)) = cached_atlas_case() else {
            return;
        };
        // A bad frame on a missing texture fails from its envelope header,
        // before a nearly full cache evicts the unused atlas to admit it.
        let bytes = renderer.texture_bytes;
        renderer.texture_bytes = DEFAULT_MAXIMUM_TEXTURE_WORKING_SET_BYTES - 8;
        assert!(is_out_of_bounds(renderer.render(RenderRequest {
            scene: &rebuild(vec![outside]),
            resources: synthetic_provider().unwrap(),
        })));
        assert_eq!(renderer.textures.len(), 1);
        renderer.texture_bytes = bytes;
        // The same texture with a fitting frame loads beside the atlas.
        let fitting = Quad {
            frame: Some(TextureRect {
                x: 1,
                y: 0,
                width: 1,
                height: 2,
            }),
            ..outside
        };
        let frame = renderer
            .render(RenderRequest {
                scene: &rebuild(vec![fitting]),
                resources: synthetic_provider().unwrap(),
            })
            .unwrap();
        assert_eq!(frame.metrics.resource_requests, 1);
        assert_eq!(renderer.textures.len(), 2);
    }

    #[test]
    fn coordinates_just_outside_a_distant_frame_stay_transparent() {
        use tilewright_render_testkit::{FakeResourceProvider, texture_envelope};
        use tilewright_scene::{
            Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId, TextureRect,
            Viewport,
        };
        // A one-texel red frame halfway along an 8,192-texel green row:
        // mapped onto the texture, a coordinate 0.0001 before the frame
        // rounds onto its edge, yet it must stay transparent as in the
        // reference.
        let row: Vec<[u8; 4]> = (0..8_192)
            .map(|texel| {
                if texel == 4_096 {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 255]
                }
            })
            .collect();
        let (bytes, digest) = texture_envelope(8_192, 1, &row);
        let provider = std::sync::Arc::new(FakeResourceProvider::default());
        provider.insert(ResourceId(5), 1, bytes).unwrap();
        // Pixel centres sample u = -0.0001, 0.2499, 0.4999 and 0.7499.
        let quad = |id: u32, top: f32, sampling| Quad {
            semantic_id: SemanticId(id),
            part: 0,
            resource_id: ResourceId(5),
            resource_revision: 1,
            resource_digest: digest,
            frame: Some(TextureRect {
                x: 4_096,
                y: 0,
                width: 1,
                height: 1,
            }),
            positions: [[0.0, top], [4.0, top], [4.0, top + 2.0], [0.0, top + 2.0]],
            uvs: [[-0.1251, 0.0], [0.8749, 0.0], [0.8749, 1.0], [-0.1251, 1.0]],
            depth: 0,
            painter_order: id,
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
            sampling,
            layer: Layer::World,
        };
        let scene = SceneBundle::from_quads(
            1,
            0,
            Viewport {
                width: 4,
                height: 4,
                scale_milli: 1_000,
            },
            [0.0, 0.0, 0.0, 1.0],
            [
                quad(1, 0.0, Sampling::Nearest),
                quad(2, 2.0, Sampling::Linear),
            ],
            SceneLimits::default(),
        )
        .unwrap();
        let Some(frame) = assert_matches_reference(&scene, &provider) else {
            return;
        };
        for row in 0..4 {
            assert_eq!(frame.semantic_ids[row * 4], 0, "row {row}");
            assert_eq!(&frame.rgba8[row * 16..row * 16 + 4], [0, 0, 0, 255]);
            assert_eq!(&frame.rgba8[row * 16 + 4..row * 16 + 8], [255, 0, 0, 255]);
        }
    }

    /// Serves one 2,047 × 2,048 texture, just under one 16 MiB request, under
    /// every identity, counting loads. Sixteen fit the 256 MiB working set.
    struct Large {
        bytes: Vec<u8>,
        digest: tilewright_scene::Digest256,
        loads: std::sync::atomic::AtomicUsize,
    }

    impl Large {
        fn new() -> std::sync::Arc<Self> {
            let pixels = vec![[0, 0, 0, 255]; 2_047 * 2_048];
            let (bytes, digest) =
                tilewright_render_testkit::texture_envelope(2_047, 2_048, &pixels);
            assert!(bytes.len() <= tilewright_render_resources::DEFAULT_MAXIMUM_RESOURCE_BYTES);
            std::sync::Arc::new(Self {
                bytes,
                digest,
                loads: std::sync::atomic::AtomicUsize::new(0),
            })
        }

        fn loads(&self) -> usize {
            self.loads.load(std::sync::atomic::Ordering::Relaxed)
        }

        /// A quad on texture `id` with a one-texel frame at `x`.
        fn quad(&self, id: u64, x: u32) -> tilewright_scene::Quad {
            tilewright_scene::Quad {
                semantic_id: tilewright_scene::SemanticId(u32::try_from(id).unwrap()),
                part: 0,
                resource_id: tilewright_scene::ResourceId(id),
                resource_revision: 1,
                resource_digest: self.digest,
                frame: Some(tilewright_scene::TextureRect {
                    x,
                    y: 0,
                    width: 1,
                    height: 1,
                }),
                positions: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                uvs: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                depth: 0,
                painter_order: u32::try_from(id).unwrap(),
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
                sampling: tilewright_scene::Sampling::Nearest,
                layer: tilewright_scene::Layer::World,
            }
        }
    }

    impl tilewright_render_resources::ResourceProvider for Large {
        fn load(
            &self,
            request: tilewright_render_resources::ResourceRequest,
        ) -> Result<tilewright_render_resources::ResourceBlob, tilewright_render_resources::Error>
        {
            self.loads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tilewright_render_resources::ResourceBlob::for_request(request, self.bytes.clone())
        }
    }

    fn tiny_scene(quads: Vec<tilewright_scene::Quad>) -> tilewright_scene::SceneBundle {
        let viewport = tilewright_scene::Viewport {
            width: 4,
            height: 4,
            scale_milli: 1_000,
        };
        tilewright_scene::SceneBundle::from_quads(
            1,
            0,
            viewport,
            [0.0; 4],
            quads,
            tilewright_scene::SceneLimits::default(),
        )
        .unwrap()
    }

    /// The error a fresh reference renderer reaches for the same scene.
    fn reference_error(
        scene: &tilewright_scene::SceneBundle,
        resources: std::sync::Arc<Large>,
    ) -> Option<tilewright_render_api::Error> {
        ReferenceRenderer::new(offscreen_target(4, 4))
            .unwrap()
            .render(RenderRequest { scene, resources })
            .err()
    }

    #[test]
    fn loading_stops_at_the_working_set_bound_before_frames_are_checked() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(4, 4)) else {
            eprintln!("skipping GPU working-set test: no supported adapter");
            return;
        };
        let provider = Large::new();
        // Forty textures need about 640 MiB. The seventeenth crosses the
        // budget and also has a frame outside its texture; as in the
        // reference, the budget is checked first.
        let scene = tiny_scene(
            (1..=40)
                .map(|id| provider.quad(id, if id == 17 { 4_000 } else { 0 }))
                .collect(),
        );
        let result = renderer.render(RenderRequest {
            scene: &scene,
            resources: provider.clone(),
        });
        assert_eq!(
            result.err(),
            Some(tilewright_render_api::Error::LimitExceeded)
        );
        assert_eq!(provider.loads(), 17);
        assert!(renderer.textures.is_empty());
        assert_eq!(
            reference_error(&scene, Large::new()),
            Some(tilewright_render_api::Error::LimitExceeded)
        );
    }

    #[test]
    fn cached_textures_are_charged_at_their_first_quad() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(4, 4)) else {
            eprintln!("skipping GPU working-set test: no supported adapter");
            return;
        };
        let provider = Large::new();
        renderer
            .render(RenderRequest {
                scene: &tiny_scene(vec![provider.quad(1, 0)]),
                resources: provider.clone(),
            })
            .unwrap();
        // Cache fifteen more identities of the same pixels: the whole budget.
        let cached = renderer
            .textures
            .values()
            .next()
            .map(super::TextureCacheEntry::again);
        let entry = cached.unwrap();
        for id in 2..=16 {
            renderer.textures.insert(
                (tilewright_scene::ResourceId(id), 1, provider.digest),
                entry.again(),
            );
        }
        renderer.texture_bytes = entry.image.pixels().len() as u64 * 16;
        // The first quad names a new texture with a bad frame; the cached
        // textures come later. The reference reaches the bad frame first, and
        // so must the renderer, however full its cache.
        let mut quads = vec![tilewright_scene::Quad {
            painter_order: 0,
            ..provider.quad(100, 4_000)
        }];
        quads.extend((1..=16).map(|id| provider.quad(id, 0)));
        let scene = tiny_scene(quads);
        let result = renderer.render(RenderRequest {
            scene: &scene,
            resources: provider.clone(),
        });
        let expected = reference_error(&scene, Large::new());
        assert!(
            matches!(&expected, Some(tilewright_render_api::Error::Resource(message)) if message.contains("FrameOutOfBounds")),
            "{expected:?}"
        );
        assert_eq!(result.err(), expected);
        assert_eq!(renderer.textures.len(), 16);
    }

    #[test]
    fn nearest_frames_pick_texels_in_frame_space() {
        use tilewright_render_testkit::{FakeResourceProvider, texture_envelope};
        use tilewright_scene::{
            Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId, TextureRect,
            Viewport,
        };
        // A two-texel frame from texel 1 of a three-texel row. At
        // u = 0.49999997 the reference picks the frame's first texel (opaque
        // red); mapped onto the texture first, the coordinate rounds to 2/3
        // and lands on the transparent third texel.
        let (bytes, digest) =
            texture_envelope(3, 1, &[[0, 255, 0, 255], [255, 0, 0, 255], [0, 0, 255, 0]]);
        let provider = std::sync::Arc::new(FakeResourceProvider::default());
        provider.insert(ResourceId(6), 1, bytes).unwrap();
        let u = 0.499_999_97_f32;
        let quad = Quad {
            semantic_id: SemanticId(1),
            part: 0,
            resource_id: ResourceId(6),
            resource_revision: 1,
            resource_digest: digest,
            frame: Some(TextureRect {
                x: 1,
                y: 0,
                width: 2,
                height: 1,
            }),
            positions: [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
            uvs: [[u, 0.5]; 4],
            depth: 0,
            painter_order: 0,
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
        };
        let scene = SceneBundle::from_quads(
            1,
            0,
            Viewport {
                width: 4,
                height: 4,
                scale_milli: 1_000,
            },
            [0.0, 0.0, 0.0, 1.0],
            [quad],
            SceneLimits::default(),
        )
        .unwrap();
        let Some(frame) = assert_matches_reference(&scene, &provider) else {
            return;
        };
        assert!(frame.semantic_ids.iter().all(|id| *id == 1));
        assert!(
            frame
                .rgba8
                .chunks_exact(4)
                .all(|pixel| pixel == [255, 0, 0, 255])
        );
    }

    #[test]
    fn drawn_frames_skip_readback_and_finish_on_the_gpu() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(112, 64)) else {
            eprintln!("skipping GPU draw test: no supported adapter");
            return;
        };
        let scene = atlas_scene(112, 64).unwrap();
        let request = RenderRequest {
            scene: &scene,
            resources: atlas_provider().unwrap(),
        };
        renderer.draw(&request).unwrap();
        // The frame was submitted, not only encoded.
        assert_eq!(
            renderer
                .submissions
                .load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        pollster::block_on(renderer.finish()).unwrap();
        // Finishing waited for the submitted frame: nothing is in flight.
        assert!(
            renderer
                .device
                .poll(wgpu::PollType::Poll)
                .unwrap()
                .is_queue_empty()
        );
        let metrics = renderer.metrics();
        assert_eq!(metrics.frames_submitted, 1);
        assert_eq!(metrics.resource_requests, 1);
        assert_eq!(metrics.readback_bytes, 0);
        assert_eq!(metrics.vertex_count, 34 * 6);
        // A finished renderer waits for nothing, and a later readback still
        // matches the reference.
        pollster::block_on(renderer.finish()).unwrap();
        let frame = renderer.render(request.clone()).unwrap();
        assert_eq!(frame.metrics.frames_submitted, 2);
        assert_eq!(frame.metrics.resource_requests, 0);
        let reference = ReferenceRenderer::new(offscreen_target(112, 64))
            .unwrap()
            .render(request)
            .unwrap();
        assert_eq!(frame.semantic_ids, reference.semantic_ids);
        // A scene of another size is refused.
        let small = atlas_scene(120, 64).unwrap();
        assert_eq!(
            renderer.draw(&RenderRequest {
                scene: &small,
                resources: atlas_provider().unwrap(),
            }),
            Err(tilewright_render_api::Error::InvalidTarget)
        );
    }

    #[test]
    fn world_scenes_match_the_reference_when_a_gpu_adapter_is_available() {
        for scene in [
            iso_world_scene(192, 128).unwrap(),
            top_down_world_scene(96, 64).unwrap(),
            levels_world_scene(224, 160).unwrap(),
            terrain_world_scene(224, 192).unwrap(),
            surfaces_world_scene(288, 224).unwrap(),
            pictures_world_scene(256, 192).unwrap(),
            effects_world_scene(288, 224).unwrap(),
            moving_effects_world_scene(288, 224).unwrap(),
            large_art_world_scene(320, 224).unwrap(),
            storey_cut_world_scene(256, 192).unwrap(),
            lit_world_scene(256, 192).unwrap(),
            storeys_world_scene(256, 192).unwrap(),
            sky_world_scene(256, 192).unwrap(),
            contact_world_scene(192, 128).unwrap(),
            pivot_world_scene(256, 192).unwrap(),
            bloom_world_scene(255, 190).unwrap(),
            water_world_scene(192, 128).unwrap(),
            lit_water_world_scene(255, 190).unwrap(),
            show_through_world_scene(224, 160).unwrap(),
            hidden_line_world_scene(224, 160).unwrap(),
            grade_world_scene(256, 192).unwrap(),
            fog_world_scene(256, 192).unwrap(),
        ] {
            if assert_matches_reference(&scene, &world_provider().unwrap()).is_none() {
                return;
            }
        }
    }

    #[test]
    fn hidden_lines_match_the_reference_when_a_gpu_adapter_is_available() {
        let (resources, scenes) = hidden_line_scenes().unwrap();
        for (name, scene) in scenes {
            println!("{name}");
            if assert_matches_reference(&scene, &resources).is_none() {
                return;
            }
        }
    }

    #[test]
    fn large_art_has_no_seams_when_a_gpu_adapter_is_available() {
        for smooth_edges in [false, true] {
            let (resources, cases) = tilewright_render_testkit::seam_cases(smooth_edges);
            let viewport = cases[0].scene.viewport();
            let target = offscreen_target(viewport.width, viewport.height);
            let Ok(mut renderer) = WgpuRenderer::new(target) else {
                eprintln!("skipping GPU seams: no supported adapter");
                return;
            };
            assert_eq!(renderer.set_smooth_edges(smooth_edges), smooth_edges);
            let mut render = |scene| {
                let resources = resources.clone();
                renderer.render(RenderRequest { scene, resources }).unwrap()
            };
            for case in &cases {
                case.check(&render(&case.scene), &render(&case.outline))
                    .unwrap();
            }
        }
    }

    #[test]
    fn bloom_matches_the_reference_at_any_size_and_under_an_interface() {
        let bloom = |threshold, strength, radius| tilewright_scene::Bloom {
            threshold,
            strength,
            radius,
        };
        for (size, bloom) in [
            ([1, 1], bloom(0.0, 2.0, 128.0)),
            ([3, 70], bloom(0.1, 1.5, 40.0)),
            ([97, 61], bloom(0.3, 1.0, 13.5)),
            ([64, 64], bloom(0.0, 0.5, 0.0)),
        ] {
            let scene = synthetic_scene(size[0], size[1]).unwrap();
            let count = scene.quads().len();
            assert!(count > 1);
            for interface in [0, 1, count] {
                let mut quads = scene.quads().to_vec();
                for (index, quad) in quads.iter_mut().rev().enumerate() {
                    quad.layer = if index < interface {
                        tilewright_scene::Layer::Interface
                    } else {
                        tilewright_scene::Layer::World
                    };
                }
                let scene = tilewright_scene::SceneBundle::from_quads(
                    1,
                    375,
                    scene.viewport(),
                    [0.6, 0.3, 0.1, 0.5],
                    quads,
                    tilewright_scene::SceneLimits::default(),
                )
                .and_then(|scene| scene.with_bloom(Some(bloom)))
                .unwrap();
                assert_eq!(scene.world_quads(), count - interface);
                // One step from the picture, and up to the strength from its bloom.
                let allowance = if bloom.strength > 1.0 { 3 } else { 2 };
                let resources = synthetic_provider().unwrap();
                if assert_matches_reference_with_allowance(&scene, &resources, allowance).is_none()
                {
                    return;
                }
            }
        }
    }

    /// The marks start anew in every frame, in light and in bloom's own target.
    #[test]
    fn one_renderer_shows_art_through_others_in_turn() {
        let target = offscreen_target(255, 190);
        let Ok(mut renderer) = WgpuRenderer::new(target) else {
            return;
        };
        let lit = lit_show_through_world_scene(255, 190).unwrap();
        let day = show_through_world_scene(255, 190).unwrap();
        assert!(lit.reveals() && day.reveals());
        let plain = levels_world_scene(255, 190).unwrap();
        for scene in [&day, &lit, &plain, &day, &day, &lit] {
            let request = RenderRequest {
                scene,
                resources: world_provider().unwrap(),
            };
            let frame = renderer.render(request.clone()).unwrap();
            let reference = ReferenceRenderer::new(target)
                .unwrap()
                .render(request)
                .unwrap();
            assert_eq!(frame.semantic_ids, reference.semantic_ids);
            let difference = frame
                .rgba8
                .iter()
                .zip(&reference.rgba8)
                .map(|(actual, expected)| actual.abs_diff(*expected))
                .max();
            let allowed = if scene.bloom().is_some() { 2 } else { 1 };
            assert!(difference <= Some(allowed), "{difference:?}");
        }
    }

    #[test]
    fn a_grade_matches_the_reference_with_and_without_bloom() {
        let bright = graded_bloom_world_scene(255, 190).unwrap();
        let plain = bright.clone().with_bloom(None).unwrap();
        let same = bright
            .clone()
            .with_grade(Some(tilewright_scene::Grade::default()))
            .unwrap();
        // This grade makes a step of difference in the picture up to 3.
        for (scene, allowed) in [(bright, 4), (plain, 3), (same, 1)] {
            let resources = world_provider().unwrap();
            if assert_matches_reference_with_allowance(&scene, &resources, allowed).is_none() {
                return;
            }
        }
    }

    #[test]
    fn a_grade_gives_the_exact_values_of_the_reference_from_the_same_picture() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(255, 190)) else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        let bright = bloom_world_scene(255, 190).unwrap();
        let dull = bright.clone().with_bloom(None).unwrap();
        for scene in [bright, dull] {
            let mut draw = |scene: &tilewright_scene::SceneBundle| {
                let request = RenderRequest {
                    scene,
                    resources: world_provider().unwrap(),
                };
                renderer.render(request).unwrap()
            };
            let plain = draw(&scene);
            for tint in [[1.0; 3], [2.0; 3], [0.0, 1.0, 2.0], [0.33, 1.7, 0.91]] {
                for (contrast, saturation) in [(0.0, 1.0), (0.37, 2.0), (1.0, 0.61), (2.0, 0.0)] {
                    let grade = tilewright_scene::Grade {
                        tint,
                        contrast,
                        saturation,
                    };
                    let graded = draw(&scene.clone().with_grade(Some(grade)).unwrap());
                    let mut wanted = plain.rgba8.clone();
                    tilewright_render_resources::grade_rgba8(&mut wanted, &grade);
                    assert!(wanted == graded.rgba8, "{grade:?}");
                    assert_eq!(plain.semantic_ids, graded.semantic_ids);
                }
            }
        }
    }

    #[test]
    fn a_vignette_gives_the_exact_values_of_the_reference_from_the_same_picture() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(255, 190)) else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        let bright = bloom_world_scene(255, 190).unwrap();
        let dull = bright.clone().with_bloom(None).unwrap();
        let grade = graded_bloom_world_scene(255, 190).unwrap().grade();
        for scene in [bright, dull] {
            let mut draw = |scene: &tilewright_scene::SceneBundle| {
                let request = RenderRequest {
                    scene,
                    resources: world_provider().unwrap(),
                };
                renderer.render(request).unwrap()
            };
            let plain = draw(&scene);
            for (center, radius) in [
                ([127.5, 95.0], [120.0, 60.0]),
                ([-31.7, 200.3], [262_144.0, 90.4]),
                ([90.06, 12.9], [1.0, 333.3]),
                ([-1_048_576.0, 1_048_576.0], [262_144.0; 2]),
            ] {
                for (clear, grayscale) in [(0.0, 0.0), (0.61, 0.7), (1.0, 1.0)] {
                    let vignette = tilewright_scene::Vignette {
                        center,
                        radius,
                        clear,
                        tint: [0.35, 0.0, 1.0],
                        grayscale,
                    };
                    let drawn = draw(&scene.clone().with_vignette(Some(vignette)).unwrap());
                    let mut wanted = plain.rgba8.clone();
                    tilewright_render_resources::vignette_rgba8(&mut wanted, 255, &vignette);
                    assert!(wanted == drawn.rgba8, "{vignette:?}");
                    assert_eq!(plain.semantic_ids, drawn.semantic_ids);
                    let graded = scene
                        .clone()
                        .with_vignette(Some(vignette))
                        .and_then(|scene| scene.with_grade(grade))
                        .unwrap();
                    tilewright_render_resources::grade_rgba8(&mut wanted, &grade.unwrap());
                    assert!(wanted == draw(&graded).rgba8, "graded after {vignette:?}");
                }
            }
        }
    }

    #[test]
    fn one_renderer_draws_scenes_with_and_without_bloom_in_turn() {
        let target = offscreen_target(255, 190);
        let Ok(mut renderer) = WgpuRenderer::new(target) else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        let bright = bloom_world_scene(255, 190).unwrap();
        let plain = bright.clone().with_bloom(None).unwrap();
        let mut draw = |scene| {
            let request = RenderRequest {
                scene,
                resources: world_provider().unwrap(),
            };
            renderer.render(request).unwrap()
        };
        let [first, without, again, kept] = [&bright, &plain, &bright, &bright].map(&mut draw);
        assert_ne!(first.rgba8, without.rgba8);
        assert_eq!(first.semantic_ids, without.semantic_ids);
        assert_eq!(first.rgba8, again.rgba8);
        assert_eq!(first.rgba8, kept.rgba8);
        // The picture's own target, and two of 64 × 48 blocks.
        let targets = 255 * 190 * 4 + 2 * 64 * 48 * 8;
        assert_eq!(
            first.metrics.target_allocation_bytes,
            255 * 190 * 12 + targets
        );
        assert_eq!(without.metrics.target_allocation_bytes, 0);
        assert_eq!(again.metrics.target_allocation_bytes, targets);
        assert_eq!(kept.metrics.target_allocation_bytes, 0);
    }

    #[test]
    fn bloom_and_grades_follow_new_values_and_new_sizes() {
        let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(255, 190)) else {
            eprintln!("skipping GPU comparison: no supported adapter");
            return;
        };
        let wide = bloom_world_scene(255, 190).unwrap();
        let faint = tilewright_scene::Bloom {
            strength: 0.2,
            radius: 5.0,
            ..wide.bloom().unwrap()
        };
        let faint = wide.clone().with_bloom(Some(faint)).unwrap();
        let small = bloom_world_scene(130, 170).unwrap();
        let pale = tilewright_scene::Grade {
            saturation: 0.2,
            ..Default::default()
        };
        let pale = faint.clone().with_grade(Some(pale)).unwrap();
        let grey = pale.clone().with_bloom(None).unwrap();
        for scene in [&wide, &faint, &pale, &grey, &small, &wide] {
            let request = RenderRequest {
                scene,
                resources: world_provider().unwrap(),
            };
            let size = scene.viewport();
            if (renderer.target().width, renderer.target().height) != (size.width, size.height) {
                renderer.resize(size.width, size.height).unwrap();
            }
            let expected = ReferenceRenderer::new(offscreen_target(size.width, size.height))
                .unwrap()
                .render(request.clone())
                .unwrap();
            let shown = renderer.render(request).unwrap();
            let most = shown.rgba8.iter().zip(&expected.rgba8);
            assert!(most.map(|(a, b)| a.abs_diff(*b)).max().unwrap() <= 2);
        }
    }

    #[test]
    fn tile_borders_on_pixel_centres_take_the_same_light_everywhere() {
        // Every second tile is dark, and the border between two tiles falls
        // on the centres of a column of pixels.
        let samples = (0..2 * 2 * 16)
            .map(|index| {
                let light = if index % 4 < 2 { 0 } else { 32_767 };
                [light, light, light, 0]
            })
            .collect();
        let field = tilewright_scene::LightField::new(8, 1, 1, 2, samples).unwrap();
        let scene = lit_world_scene(256, 192).unwrap();
        let mut quad = *scene
            .quads()
            .iter()
            .find(|quad| quad.light.is_some() && quad.glow.is_none())
            .unwrap();
        quad.positions = [[8.5, 4.0], [112.5, 4.0], [112.5, 60.0], [8.5, 60.0]];
        quad.light = Some(tilewright_scene::QuadLight {
            level: 0,
            tiles: [0, 0, 8, 1],
            at: [
                [0.0, 0.5, 0.0],
                [8.0, 0.5, 0.0],
                [8.0, 0.5, 0.0],
                [0.0, 0.5, 0.0],
            ],
            cover: tilewright_scene::QuadCover::NONE,
        });
        let scene = tilewright_scene::SceneBundle::from_lit_quads(
            1,
            0,
            scene.viewport(),
            scene.clear_color(),
            Some(std::sync::Arc::new(field)),
            vec![quad],
            tilewright_scene::SceneLimits::default(),
        )
        .unwrap();
        assert_matches_reference(&scene, &world_provider().unwrap());
    }

    /// A view of 6 by 5 tiles somewhere in a world, which lights each square of
    /// 4 by 4 tiles in its own way, or leaves it dark.
    fn field_at(
        world: &mut std::collections::HashMap<[i64; 3], Option<tilewright_scene::LightSquare>>,
        random: &mut impl FnMut(u64) -> u64,
        place: [i64; 2],
        [size, levels, steps]: [u32; 3],
    ) -> tilewright_scene::LightField {
        let size = [size, size + 1];
        let mut squares = Vec::new();
        for level in 0..i64::from(levels) {
            let ends = [0, 1].map(|axis| (place[axis] + i64::from(size[axis]) - 1).div_euclid(4));
            for y in place[1].div_euclid(4)..=ends[1] {
                for x in place[0].div_euclid(4)..=ends[0] {
                    let square = world.entry([level, x, y]).or_insert_with(|| {
                        let mut sample =
                            || [0; 4].map(|_: u16| u16::try_from(random(40_000)).unwrap());
                        let count = 2 * 16 * steps * steps;
                        (sample()[0] > 8_000).then(|| (0..count).map(|_| sample()).collect())
                    });
                    squares.push(square.clone());
                }
            }
        }
        tilewright_scene::LightField::from_squares(size, levels, steps, place, squares).unwrap()
    }

    /// All of a field over 120 by 100 pixels, its levels below one another.
    fn scene_lit_by(field: tilewright_scene::LightField) -> tilewright_scene::SceneBundle {
        let lit = lit_world_scene(120, 100).unwrap();
        let plain = lit.quads().iter().find(|quad| quad.light.is_some());
        let size = field.size().map(|side| u16::try_from(side).unwrap());
        let (ends, levels) = (size.map(f32::from), field.levels());
        let quads = (0..levels).map(|level| {
            let [top, bottom] = [level, level + 1]
                .map(|level| f32::from(u16::try_from(level * 100 / levels).unwrap()));
            tilewright_scene::Quad {
                semantic_id: tilewright_scene::SemanticId(level + 1),
                painter_order: level,
                positions: [[0.0, top], [120.0, top], [120.0, bottom], [0.0, bottom]],
                light: Some(tilewright_scene::QuadLight {
                    level: u16::try_from(level).unwrap(),
                    tiles: [0, 0, size[0], size[1]],
                    at: [
                        [0.0, 0.0, 0.0],
                        [ends[0], 0.0, 0.3],
                        [ends[0], ends[1], 1.0],
                        [0.0, ends[1], 0.7],
                    ],
                    cover: tilewright_scene::QuadCover::NONE,
                }),
                ..*plain.unwrap()
            }
        });
        let quads = quads.collect::<Vec<_>>();
        tilewright_scene::SceneBundle::from_lit_quads(
            1,
            0,
            lit.viewport(),
            lit.clear_color(),
            Some(std::sync::Arc::new(field)),
            quads,
            tilewright_scene::SceneLimits::default(),
        )
        .unwrap()
    }

    #[test]
    fn a_field_whose_last_square_does_not_fit_matches_the_reference() {
        // 682 tiles of 3 samples lie on 171 squares, but 2,052 samples are more
        // than any texture has along a side.
        let samples = (0..682 * 3 * 3 * 2_u32)
            .map(|index| [1, 7, 11, 13].map(|by| u16::try_from(index * by * 97 % 40_000).unwrap()));
        let field = tilewright_scene::LightField::new(682, 1, 1, 3, samples.collect()).unwrap();
        assert_matches_reference(&scene_lit_by(field), &world_provider().unwrap());
    }

    #[test]
    #[allow(clippy::too_many_lines)] // One walk.
    fn light_that_moves_leaves_nothing_behind_on_the_gpu() {
        let target = offscreen_target(120, 100);
        let (Ok(mut kept), Ok(mut fresh)) = (WgpuRenderer::new(target), WgpuRenderer::new(target))
        else {
            return;
        };
        let mut reference = ReferenceRenderer::new(target).unwrap();
        let mut bits = 0x9e37_79b9_u64;
        let mut random = |sides: u64| {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            (bits >> 11) % sides
        };
        let unlit = terrain_world_scene(120, 100).unwrap();
        let mut place = [-7, 3];
        let mut form = [9, 2, 2];
        let mut world = std::collections::HashMap::new();
        let mut bytes = [0; 2];
        for step in 0..60 {
            // Where a camera goes, by steps and by leaps.
            let far = [1, 1, 1, 9][usize::try_from(random(4)).unwrap()];
            for side in &mut place {
                *side += (i64::try_from(random(3)).unwrap() - 1) * far;
            }
            match random(8) {
                0 => {
                    form = [
                        [9, 14, 30][usize::try_from(random(3)).unwrap()],
                        [1, 2, 3, 6][usize::try_from(random(4)).unwrap()],
                        form[2],
                    ];
                }
                // Another world, or light of another kind.
                1 => {
                    world.clear();
                    form[2] = 2 + u32::try_from(random(3)).unwrap();
                }
                // Some of it changes, also where nobody looks.
                2 | 3 => world.retain(|_, _| random(5) > 0),
                _ => {}
            }
            let mut draw = |place: [i64; 2]| {
                let field = field_at(&mut world, &mut random, place, form);
                scene_lit_by(field)
            };
            let ahead = [place[0] + 2, place[1] - 3];
            let [given_up, unseen, scene] = [ahead, ahead, place].map(&mut draw);
            let request = |scene| RenderRequest {
                scene,
                resources: world_provider().unwrap(),
            };
            match step % 6 {
                // A frame that is given up once its light is written, one that
                // nobody waits for, and one without light.
                1 => {
                    let resources = world_provider().unwrap();
                    drop(kept.encode_offscreen(&given_up, &*resources).unwrap());
                }
                3 => assert!(kept.draw(&request(&unseen)).is_ok()),
                5 => drop(kept.render(request(&unlit)).unwrap()),
                _ => {}
            }
            let shown = kept.render(request(&scene)).unwrap();
            // This one has just let go of all light.
            fresh.render(request(&unlit)).unwrap();
            let anew = fresh.render(request(&scene)).unwrap();
            assert!(shown.rgba8 == anew.rgba8, "step {step}");
            for (bytes, frame) in bytes.iter_mut().zip([&shown, &anew]) {
                *bytes += frame.metrics.uploaded_bytes;
            }
            let expected = reference.render(request(&scene)).unwrap();
            let most = shown.rgba8.iter().zip(&expected.rgba8);
            let most = most.map(|(a, b)| a.abs_diff(*b)).max();
            assert!(most <= Some(1), "step {step}: {most:?}");
        }
        assert!(bytes[0] * 3 < bytes[1] * 2, "{bytes:?}");
    }

    #[test]
    fn one_renderer_draws_lit_and_unlit_scenes_in_turn() {
        // The light field's texture and vertices are kept between scenes.
        let target = offscreen_target(256, 192);
        let Ok(mut renderer) = WgpuRenderer::new(target) else {
            return;
        };
        let lit = lit_world_scene(256, 192).unwrap();
        // The same field again, then another of its size, then none.
        let divided = |scene: &tilewright_scene::SceneBundle, scale: u16| {
            let field = scene.light().unwrap();
            let samples = field.samples().iter();
            let field = tilewright_scene::LightField::new(
                field.size()[0],
                field.size()[1],
                field.levels(),
                field.steps(),
                samples
                    .map(|sample| sample.map(|value| value / scale))
                    .collect(),
            )
            .unwrap();
            tilewright_scene::SceneBundle::from_lit_quads(
                scene.revision(),
                scene.clock_millis(),
                scene.viewport(),
                scene.clear_color(),
                Some(std::sync::Arc::new(field)),
                scene.quads().to_vec(),
                tilewright_scene::SceneLimits::default(),
            )
            .unwrap()
        };
        let dimmed = divided(&lit, 2);
        let unlit = terrain_world_scene(256, 192).unwrap();
        for scene in [&lit, &lit, &dimmed, &unlit, &lit] {
            let request = RenderRequest {
                scene,
                resources: world_provider().unwrap(),
            };
            let frame = renderer.render(request.clone()).unwrap();
            let reference = ReferenceRenderer::new(target)
                .unwrap()
                .render(request)
                .unwrap();
            assert_eq!(frame.semantic_ids, reference.semantic_ids);
            let difference = frame
                .rgba8
                .iter()
                .zip(&reference.rgba8)
                .map(|(actual, expected)| actual.abs_diff(*expected))
                .max();
            assert!(difference <= Some(1), "{difference:?}");
        }
    }

    #[test]
    fn skewed_edges_through_pixel_centres_match_the_reference_coverage() {
        use tilewright_render_testkit::synthetic_digest;
        use tilewright_scene::{
            Layer, Quad, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId, Viewport,
        };
        // Pixel centres lie exactly on every edge of these skewed quads; the
        // GPU's top-left rule must colour the same pixels the shared
        // rasteriser marks. Inset texture coordinates keep edge samples
        // inside the texture.
        let vertical = Quad {
            semantic_id: SemanticId(1),
            part: 0,
            resource_id: ResourceId(1),
            resource_revision: 1,
            resource_digest: synthetic_digest(),
            frame: None,
            positions: [[0.5, 0.0], [3.5, 1.0], [3.5, 6.0], [0.5, 5.0]],
            uvs: [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75], [0.25, 0.75]],
            depth: 0,
            painter_order: 0,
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
        };
        let horizontal = Quad {
            semantic_id: SemanticId(2),
            positions: [[4.0, 0.5], [7.0, 0.5], [8.0, 4.5], [5.0, 4.5]],
            ..vertical
        };
        let scene = SceneBundle::from_quads(
            1,
            0,
            Viewport {
                width: 8,
                height: 8,
                scale_milli: 1_000,
            },
            [0.0, 0.0, 0.0, 1.0],
            [vertical, horizontal],
            SceneLimits::default(),
        )
        .unwrap();
        let target = offscreen_target(8, 8);
        let Ok(mut renderer) = WgpuRenderer::new(target) else {
            eprintln!("skipping GPU edge test: no supported adapter");
            return;
        };
        let request = RenderRequest {
            scene: &scene,
            resources: synthetic_provider().unwrap(),
        };
        let frame = renderer.render(request.clone()).unwrap();
        let reference = ReferenceRenderer::new(target)
            .unwrap()
            .render(request)
            .unwrap();
        let coloured = |rgba8: &[u8]| -> Vec<bool> {
            rgba8
                .chunks_exact(4)
                .map(|pixel| pixel[..3] != [0, 0, 0])
                .collect()
        };
        assert_eq!(coloured(&frame.rgba8), coloured(&reference.rgba8));
        assert_eq!(
            coloured(&frame.rgba8),
            frame
                .semantic_ids
                .iter()
                .map(|id| *id != 0)
                .collect::<Vec<_>>()
        );
        assert_eq!(frame.semantic_ids, reference.semantic_ids);
    }

    #[test]
    fn native_creation_futures_are_send() {
        fn assert_send<T: Send>(_: &T) {}
        assert_send(&WgpuRenderer::new_async(offscreen_target(1, 1)));
    }

    #[test]
    fn owned_surfaces_reuse_only_a_valid_configuration_of_the_target_size() {
        use super::SurfaceState;
        let configuration = |width, height| wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8Unorm,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: Vec::new(),
            desired_maximum_frame_latency: 2,
        };
        let mut state = SurfaceState::Configured(configuration(8, 4));
        assert_eq!(
            state.take_matching(8, 4).map(|c| (c.width, c.height)),
            Some((8, 4))
        );
        assert!(matches!(state, SurfaceState::Unconfigured));
        // Another size is configured afresh, which is not a recovery.
        let mut state = SurfaceState::Configured(configuration(8, 4));
        assert!(state.take_matching(9, 4).is_none());
        assert!(matches!(state, SurfaceState::Unconfigured));
        // An invalidated surface stays marked until it is configured again,
        // so that configuration counts as a reconfiguration.
        let mut state = SurfaceState::Invalidated;
        assert!(state.take_matching(8, 4).is_none());
        assert!(matches!(state, SurfaceState::Invalidated));
    }

    #[test]
    fn dx12_shader_compiler_is_fxc_unless_the_environment_names_one() {
        let selected = super::instance_descriptor()
            .backend_options
            .dx12
            .shader_compiler;
        let expected = wgpu::Dx12Compiler::from_env().unwrap_or(wgpu::Dx12Compiler::Fxc);
        assert_eq!(format!("{selected:?}"), format!("{expected:?}"));
    }

    /// Changing the environment is unsafe, so the test above reruns in child
    /// processes with `WGPU_DX12_COMPILER` unset, invalid, and set.
    #[test]
    fn an_explicit_dx12_compiler_variable_overrides_the_fxc_default() {
        const CHILD: &str = "tests::dx12_shader_compiler_is_fxc_unless_the_environment_names_one";
        for value in [None, Some("unknown"), Some("auto"), Some("dxc")] {
            let mut child = std::process::Command::new(std::env::current_exe().unwrap());
            child.args([CHILD, "--exact", "--test-threads=1"]);
            match value {
                Some(value) => child.env("WGPU_DX12_COMPILER", value),
                None => child.env_remove("WGPU_DX12_COMPILER"),
            };
            let output = child.output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains(" 1 passed;"),
                "WGPU_DX12_COMPILER={value:?}: {stdout}{}",
                String::from_utf8_lossy(&output.stderr),
            );
        }
    }

    #[test]
    fn vulkan_is_requested_only_with_its_system_loader() {
        use super::{preferred_backends, vulkan_loader_installed};
        use tilewright_render_api::{BackendPreference, Error};
        use wgpu::Backends;
        assert_eq!(
            preferred_backends(BackendPreference::Automatic, true),
            Ok(Backends::VULKAN | Backends::DX12)
        );
        assert_eq!(
            preferred_backends(BackendPreference::Automatic, false),
            Ok(Backends::DX12)
        );
        assert_eq!(
            preferred_backends(BackendPreference::Vulkan, true),
            Ok(Backends::VULKAN)
        );
        assert!(matches!(
            preferred_backends(BackendPreference::Vulkan, false),
            Err(Error::BackendUnavailable(message)) if message.contains("vulkan-1.dll")
        ));
        for loader in [true, false] {
            assert_eq!(
                preferred_backends(BackendPreference::Direct3D12, loader),
                Ok(Backends::DX12)
            );
        }
        // Only Windows searches the current directory for the loader.
        assert!(cfg!(windows) || vulkan_loader_installed());
    }

    #[test]
    fn shader_is_valid_portable_wgsl() {
        for source in [
            include_str!("shader.wgsl"),
            super::relief::SHADER,
            super::LINE_SHADER,
            super::cover::SHADER,
        ] {
            let module = naga::front::wgsl::parse_str(source).unwrap();
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::empty(),
            )
            .validate(&module)
            .unwrap();
        }
    }

    /// Whatever else a scene draws, only lines get their shader.
    #[test]
    fn only_scenes_with_lines_make_pipelines_for_them() {
        let resources = world_provider().unwrap();
        for (scene, lines) in [
            (show_through_world_scene(224, 160).unwrap(), 0),
            (lit_show_through_world_scene(224, 160).unwrap(), 0),
            (hidden_line_world_scene(224, 160).unwrap(), 1),
        ] {
            let Ok(mut renderer) = WgpuRenderer::new(offscreen_target(224, 160)) else {
                eprintln!("skipping GPU pipeline test: no supported adapter");
                return;
            };
            let resources = resources.clone();
            renderer
                .render(RenderRequest {
                    scene: &scene,
                    resources,
                })
                .unwrap();
            assert_eq!(renderer.line_pipelines.len(), lines);
        }
    }
}
