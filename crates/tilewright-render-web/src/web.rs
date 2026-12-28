// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The `wasm-bindgen` surface. Browsers are single-threaded here: the
//! renderer lives in an `Rc<RefCell<…>>` so an asynchronous readback or
//! `finish` can own it while it waits. A shared state marks the renderer
//! busy from the moment `readFrame` or `finish` is called until it settles,
//! so every call made in the meantime fails with the `busy` code instead of
//! racing the frame, and marks it destroyed once `destroy` is called.
//! Destroying also signals the renderer lost, so a wait still in progress
//! ends at its next poll.

use crate::{
    cover::{decode_cover, decode_land, decode_land_parts},
    effects::{decode_art, decode_effect, decode_moves, decode_placed},
    errors::{CodedError, parse_digest, safe_integer},
    figures::compose_texture,
    packed::{SceneHeader, decode_scene},
    pick::pick,
    textures::WebTextures,
    world::{
        decode_ambient, decode_cutaway, decode_fog, decode_ground_picture, decode_heights,
        decode_objects, decode_sky, decode_walls,
    },
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    rc::Rc,
    sync::Arc,
};
use tilewright_render_api::{
    BackendPreference, FrameOutput, RenderRequest, Renderer, TargetDescriptor, TargetKind,
};
use tilewright_render_wgpu::{LossSignal, WgpuRenderer};
use tilewright_render_world::{
    Camera, CornerRule, Effect, EffectArt, EffectStyle, Flicker, FogStyle, Level, Light, Lighting,
    PlacedEffect, Projection, RetainedWorld, RoundFog, SlopeLight, Stretch, WorldUpdate,
};
use tilewright_scene::{
    Bloom, Digest256, Grade, ResourceId, Sampling, SceneBundle, SceneLimits, SemanticId, Viewport,
};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{HtmlCanvasElement, OffscreenCanvas};

thread_local! {
    /// The page's trap handler; see [`set_trap_handler`].
    static TRAP_HANDLER: std::cell::RefCell<Option<js_sys::Function>> =
        const { std::cell::RefCell::new(None) };
}

/// Calls `handler` with the panic message whenever this module panics,
/// just before the panic traps the module. A trap aborts mid-call: a
/// readback in progress never settles, and the module, which every renderer
/// of the bundle shares, is left in an undefined state. The TypeScript
/// wrapper uses the handler to stop every renderer of this bundle and reject
/// its waiting readbacks and creates.
#[wasm_bindgen(js_name = setTrapHandler)]
pub fn set_trap_handler(handler: js_sys::Function) {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    TRAP_HANDLER.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            *slot = Some(handler);
        }
    });
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let message = JsValue::from_str(&info.to_string());
            TRAP_HANDLER.with(|slot| {
                if let Ok(slot) = slot.try_borrow()
                    && let Some(handler) = slot.as_ref()
                {
                    let _ = handler.call1(&JsValue::NULL, &message);
                }
            });
            previous(info);
        }));
    });
}

#[cfg(feature = "test-hooks")]
mod cover_test;
#[cfg(feature = "test-hooks")]
mod solid_test;

/// Test hooks, built only with the `test-hooks` feature: the browser tests
/// make the module panic at a chosen point to check trap handling, and compare
/// the poses of models with those of a native build.
#[cfg(feature = "test-hooks")]
mod test_hooks {
    use wasm_bindgen::prelude::*;

    thread_local! {
        static PANIC_AT: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
    }

    /// Panics at the next `point` reached: `"submit"`, `"readback"` or
    /// `"create"`.
    #[wasm_bindgen(js_name = panicForTest)]
    pub fn panic_for_test(point: &str) {
        let point = match point {
            "submit" => "submit",
            "readback" => "readback",
            "create" => "create",
            _ => return,
        };
        PANIC_AT.with(|at| at.set(Some(point)));
    }

    /// The SHA-256 of poses and points of models, in hexadecimal. A test of
    /// `tilewright-render-testkit` expects the same natively.
    #[wasm_bindgen(js_name = modelProbeForTest)]
    #[must_use]
    pub fn model_probe_for_test() -> String {
        hexadecimal(&tilewright_render_testkit::model_probe_digest().0)
    }

    /// The same for the pictures of a solid world on the CPU reference.
    #[wasm_bindgen(js_name = solidProbeForTest)]
    #[must_use]
    pub fn solid_probe_for_test() -> String {
        hexadecimal(&tilewright_render_testkit::solid_probe_digest().0)
    }

    /// The same for what the rule for cover works out.
    #[wasm_bindgen(js_name = coverProbeForTest)]
    #[must_use]
    pub fn cover_probe_for_test() -> String {
        hexadecimal(&tilewright_render_testkit::cover_probe_digest().0)
    }

    fn hexadecimal(bytes: &[u8]) -> String {
        bytes
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 15])
            .filter_map(|digit| char::from_digit(u32::from(digit), 16))
            .collect()
    }

    pub(super) fn reached(point: &'static str) {
        if PANIC_AT.with(std::cell::Cell::get) == Some(point) {
            PANIC_AT.with(|at| at.set(None));
            panic!("test panic at {point}");
        }
    }
}

/// A point where the browser tests can make the module panic.
#[cfg(feature = "test-hooks")]
fn test_point(point: &'static str) {
    test_hooks::reached(point);
}

#[cfg(not(feature = "test-hooks"))]
const fn test_point(_point: &'static str) {}

fn js_error(error: impl Into<CodedError>) -> JsError {
    JsError::new(&error.into().message())
}

fn render_error(error: &tilewright_render_api::Error) -> JsError {
    js_error(CodedError::from(error))
}

fn digest_hex(digest: Digest256) -> String {
    digest
        .0
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            hex.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            hex.push(char::from(b"0123456789abcdef"[usize::from(byte & 15)]));
            hex
        })
}

fn busy() -> JsError {
    js_error(CodedError::new(
        "busy",
        "the renderer is waiting for the GPU; wait for readFrame or finish to settle",
    ))
}

fn destroyed() -> JsError {
    js_error(CodedError::new("destroyed", "the renderer was destroyed"))
}

struct Inner {
    /// `None` once destroyed: the device and its caches are released.
    renderer: Option<WgpuRenderer>,
    scene: Option<SceneBundle>,
    /// The world `scene` is the last frame of, if it is one's.
    world: Option<Rc<RefCell<RetainedWorld>>>,
}

impl Inner {
    fn renderer(&mut self) -> Result<&mut WgpuRenderer, JsError> {
        self.renderer.as_mut().ok_or_else(destroyed)
    }

    /// Releases the device, its caches and the scene.
    fn release(&mut self) {
        self.renderer = None;
        self.scene = None;
        self.world = None;
    }
}

#[derive(Default)]
struct State {
    busy: Cell<bool>,
    destroyed: Cell<bool>,
}

/// Marks the renderer busy until dropped.
struct Busy(Rc<State>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.set(false);
    }
}

/// A renderer drawing into one canvas.
#[wasm_bindgen]
pub struct WebRenderer {
    inner: Rc<RefCell<Inner>>,
    state: Rc<State>,
    textures: Arc<WebTextures>,
    /// Ends a readback still waiting when the renderer is destroyed.
    loss: LossSignal,
    /// What every scene and world of this renderer is checked against.
    limits: SceneLimits,
    backend: String,
    adapter: String,
}

impl WebRenderer {
    /// Fails with `destroyed` or `busy` when the renderer cannot take a call.
    fn ready(&self) -> Result<(), JsError> {
        if self.state.destroyed.get() {
            return Err(destroyed());
        }
        if self.state.busy.get() {
            return Err(busy());
        }
        Ok(())
    }
}

#[wasm_bindgen]
impl WebRenderer {
    /// Creates a renderer on an `HTMLCanvasElement` or `OffscreenCanvas`
    /// whose drawing buffer is `width` × `height` pixels. `backend` is
    /// `"auto"` (WebGPU when the browser provides an adapter, else WebGL2),
    /// `"webgpu"` or `"webgl2"`; explicit choices never fall back.
    /// `maximum_raster_samples` replaces the default
    /// [`SceneLimits::maximum_raster_samples`].
    ///
    /// # Errors
    /// Rejects with `invalid-argument`, `invalid-target`,
    /// `backend-unavailable`, or `device-lost` for a canvas whose WebGL2
    /// context is lost: create the renderer on a new canvas.
    pub async fn create(
        canvas: JsValue,
        width: u32,
        height: u32,
        backend: String,
        maximum_raster_samples: Option<f64>,
    ) -> Result<WebRenderer, JsError> {
        let mut limits = SceneLimits::default();
        if let Some(samples) = maximum_raster_samples {
            limits.maximum_raster_samples =
                safe_integer(samples, "maximumRasterSamples").map_err(js_error)?;
        }
        let preference = match backend.as_str() {
            "auto" => BackendPreference::Automatic,
            "webgpu" => BackendPreference::WebGpu,
            "webgl2" => BackendPreference::WebGl2,
            _ => {
                return Err(js_error(CodedError::new(
                    "invalid-argument",
                    "backend must be \"auto\", \"webgpu\" or \"webgl2\"",
                )));
            }
        };
        test_point("create");
        let target = TargetDescriptor {
            kind: TargetKind::Embedded,
            width,
            height,
            backend: preference,
        };
        let renderer = if let Some(canvas) = canvas.dyn_ref::<HtmlCanvasElement>() {
            WgpuRenderer::with_canvas(target, canvas.clone()).await
        } else if let Some(canvas) = canvas.dyn_ref::<OffscreenCanvas>() {
            WgpuRenderer::with_offscreen_canvas(target, canvas.clone()).await
        } else {
            return Err(js_error(CodedError::new(
                "invalid-argument",
                "canvas must be an HTMLCanvasElement or OffscreenCanvas",
            )));
        }
        .map_err(|error| match error {
            tilewright_render_api::Error::DeviceLost => js_error(CodedError::new(
                "device-lost",
                "the canvas's WebGL2 context is lost; create the renderer on a new canvas",
            )),
            error => render_error(&error),
        })?;
        let backend = match renderer.adapter().backend.as_str() {
            "BrowserWebGpu" => "webgpu",
            "Gl" => "webgl2",
            other => other,
        }
        .to_owned();
        let adapter = renderer.adapter().name.clone();
        let loss = renderer.loss_signal();
        let textures =
            WebTextures::default().with_maximum_dimension(renderer.maximum_texture_dimension());
        Ok(Self {
            inner: Rc::new(RefCell::new(Inner {
                renderer: Some(renderer),
                scene: None,
                world: None,
            })),
            state: Rc::new(State::default()),
            textures: Arc::new(textures),
            loss,
            limits,
            backend,
            adapter,
        })
    }

    /// `"webgpu"` or `"webgl2"`.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn backend(&self) -> String {
        self.backend.clone()
    }

    /// The adapter's name as the browser reports it; often empty.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn adapter(&self) -> String {
        self.adapter.clone()
    }

    /// The largest texture side this device accepts, at most 8,192.
    #[wasm_bindgen(getter, js_name = maximumTextureSide)]
    #[must_use]
    pub fn maximum_texture_side(&self) -> u32 {
        self.textures.maximum_dimension()
    }

    /// Stores `width` × `height` RGBA8 pixels (row-major, unpremultiplied)
    /// as texture `id` at `revision` and returns the SHA-256 of its envelope
    /// in hexadecimal. A stored pair never changes: the same pixels are
    /// accepted again, and different pixels need a new revision (or
    /// [`WebRenderer::remove_texture`] first).
    ///
    /// # Errors
    /// Throws `invalid-argument`, `invalid-texture` (including different
    /// pixels under a stored pair) or `limit-exceeded` (including a side
    /// above the device's limit).
    #[wasm_bindgen(js_name = uploadTexture)]
    pub fn upload_texture(
        &self,
        id: f64,
        revision: f64,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<String, JsError> {
        self.ready()?;
        let id = safe_integer(id, "id").map_err(js_error)?;
        let revision = safe_integer(revision, "revision").map_err(js_error)?;
        let digest = self
            .textures
            .insert(ResourceId(id), revision, width, height, rgba)
            .map_err(js_error)?;
        Ok(digest_hex(digest))
    }

    /// Puts a packed figure together from stored textures, stores it as
    /// texture `id` at `revision` as [`WebRenderer::upload_texture`] does, and
    /// returns its digest.
    ///
    /// # Errors
    /// Throws `invalid-argument`, `invalid-figure`, `invalid-texture`,
    /// `unknown-texture` or `limit-exceeded`.
    #[wasm_bindgen(js_name = composeTexture)]
    pub fn compose_texture(
        &self,
        id: f64,
        revision: f64,
        figure: &[u8],
    ) -> Result<String, JsError> {
        self.ready()?;
        let id = safe_integer(id, "id").map_err(js_error)?;
        let revision = safe_integer(revision, "revision").map_err(js_error)?;
        compose_texture(&self.textures, ResourceId(id), revision, figure)
            .map(digest_hex)
            .map_err(js_error)
    }

    /// Forgets an uploaded texture named by its full identity, the digest
    /// [`WebRenderer::upload_texture`] returned included; returns whether it
    /// was stored. A stale identity removes nothing. Scenes submitted later
    /// cannot name it.
    ///
    /// # Errors
    /// Throws `invalid-argument` for an identity that is not a safe integer
    /// or a digest that is not 64 lowercase hexadecimal digits.
    #[wasm_bindgen(js_name = removeTexture)]
    pub fn remove_texture(&self, id: f64, revision: f64, digest: &str) -> Result<bool, JsError> {
        self.ready()?;
        let id = safe_integer(id, "id").map_err(js_error)?;
        let revision = safe_integer(revision, "revision").map_err(js_error)?;
        let digest = parse_digest(digest).map_err(js_error)?;
        Ok(self.textures.remove(ResourceId(id), revision, digest))
    }

    /// Validates and stores the scene that [`WebRenderer::render`] and
    /// [`WebRenderer::read_frame`] draw. `clear` is four colour channels,
    /// `bloom` its threshold, strength and radius, `grade` its tint, contrast
    /// and saturation, both or either empty for none, and `quads` holds packed
    /// quad records.
    ///
    /// # Errors
    /// Throws `invalid-argument`, `invalid-scene`, `unknown-texture`,
    /// `limit-exceeded` or `busy`; the previous scene stays current.
    #[allow(clippy::too_many_arguments)]
    pub fn submit(
        &self,
        revision: f64,
        clock_millis: f64,
        width: u32,
        height: u32,
        scale_milli: u32,
        clear: &[f32],
        bloom: &[f32],
        grade: &[f32],
        quads: &[u8],
    ) -> Result<(), JsError> {
        self.ready()?;
        test_point("submit");
        let [red, green, blue, alpha] = clear else {
            return Err(js_error(CodedError::new(
                "invalid-argument",
                "clear must hold four channels",
            )));
        };
        let bloom = match bloom {
            [] => None,
            [threshold, strength, radius] => Some(Bloom {
                threshold: *threshold,
                strength: *strength,
                radius: *radius,
            }),
            _ => {
                return Err(js_error(CodedError::new(
                    "invalid-argument",
                    "bloom must hold three numbers",
                )));
            }
        };
        let grade = match grade {
            [] => None,
            [red, green, blue, contrast, saturation] => Some(Grade {
                tint: [*red, *green, *blue],
                contrast: *contrast,
                saturation: *saturation,
            }),
            _ => {
                return Err(js_error(CodedError::new(
                    "invalid-argument",
                    "grade must hold five numbers",
                )));
            }
        };
        let header = SceneHeader {
            revision: safe_integer(revision, "revision").map_err(js_error)?,
            clock_millis: safe_integer(clock_millis, "clockMillis").map_err(js_error)?,
            viewport: Viewport {
                width,
                height,
                scale_milli,
            },
            clear_color: [*red, *green, *blue, *alpha],
            bloom,
            grade,
        };
        let scene = decode_scene(header, quads, &self.textures, self.limits)
            .map_err(|error| js_error(&error))?;
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        // A scene of another size could never be drawn; the previous scene
        // stays current.
        let target = inner.renderer()?.target();
        if (width, height) != (target.width, target.height) {
            return Err(js_error(CodedError::new(
                "invalid-target",
                format!(
                    "the scene is {width} × {height} but the drawing buffer is {} × {}",
                    target.width, target.height
                ),
            )));
        }
        inner.scene = Some(scene);
        inner.world = None;
        Ok(())
    }

    /// An empty tile world drawing this renderer's textures. Its camera must
    /// be set before the first [`WebRenderer::submit_world`].
    ///
    /// # Errors
    /// Throws `busy` or `destroyed`.
    #[wasm_bindgen(js_name = createWorld)]
    pub fn create_world(&self) -> Result<WebWorld, JsError> {
        self.ready()?;
        let camera = Camera {
            projection: Projection::TopDown { tile_size: 1 },
            center: [0.0, 0.0],
            zoom: 1.0,
            width: 1,
            height: 1,
            sampling: Sampling::Nearest,
        };
        Ok(WebWorld {
            world: Rc::new(RefCell::new(RetainedWorld::new(camera, self.limits))),
            limits: self.limits,
            staged: RefCell::new(WorldUpdate::default()),
            camera: Cell::new(camera),
            staged_camera: Cell::new(camera),
            textures: self.textures.clone(),
        })
    }

    /// Checks a particle effect: its numbers and names as `decode_effect`
    /// takes them, and its pictures as `decode_art` does.
    ///
    /// # Errors
    /// Throws `invalid-argument` for an effect that breaks a rule, else
    /// `invalid-world`, `unknown-texture`, `busy` or `destroyed`.
    #[wasm_bindgen(js_name = createEffect)]
    pub fn create_effect(
        &self,
        numbers: &[f64],
        names: &str,
        art_names: &str,
        counts: &[u32],
        frames: &[u8],
    ) -> Result<WebEffect, JsError> {
        self.ready()?;
        let effect = decode_effect(numbers, names).map_err(js_error)?;
        let art = decode_art(art_names, counts, frames, &self.textures).map_err(js_error)?;
        Ok(WebEffect {
            effect: Arc::new(effect),
            art: Arc::new(art),
        })
    }

    /// Applies a world's staged changes together and makes the result the
    /// scene that [`WebRenderer::render`] and [`WebRenderer::read_frame`]
    /// draw. Whether it succeeds or not, nothing stays staged.
    ///
    /// # Errors
    /// Throws `invalid-world`, `limit-exceeded`, `invalid-argument` or
    /// `busy`; the world and the previous scene stay as they were.
    #[wasm_bindgen(js_name = submitWorld)]
    pub fn submit_world(&self, world: &WebWorld, clock_millis: f64) -> Result<(), JsError> {
        let mut update = world.staged.take();
        let camera = world.staged_camera.replace(world.camera.get());
        self.ready()?;
        test_point("submit");
        let clock_millis = safe_integer(clock_millis, "clockMillis").map_err(js_error)?;
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        let renderer = inner.renderer()?;
        let target = renderer.target();
        update.smooth_edges = Some(renderer.smooth_edges());
        let camera = Camera {
            width: target.width,
            height: target.height,
            ..camera
        };
        let scene = world
            .world
            .try_borrow_mut()
            .map_err(|_| busy())?
            .frame(update, camera, clock_millis)
            .map_err(js_error)?;
        world.camera.set(camera);
        world.staged_camera.set(camera);
        inner.scene = Some(scene);
        inner.world = Some(Rc::clone(&world.world));
        Ok(())
    }

    /// Turns smooth edges on or off and returns whether they are on now: they
    /// stay off where the browser cannot draw them. A world's shapes follow
    /// with its next submit.
    ///
    /// # Errors
    /// Throws `busy`.
    #[wasm_bindgen(js_name = setSmoothEdges)]
    pub fn set_smooth_edges(&self, on: bool) -> Result<bool, JsError> {
        self.ready()?;
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        Ok(inner.renderer()?.set_smooth_edges(on))
    }

    /// Whether smooth edges are on.
    ///
    /// # Errors
    /// Throws `busy`.
    #[wasm_bindgen(js_name = smoothEdges)]
    pub fn smooth_edges(&self) -> Result<bool, JsError> {
        self.ready()?;
        let inner = self.inner.try_borrow().map_err(|_| busy())?;
        Ok(inner
            .renderer
            .as_ref()
            .ok_or_else(destroyed)?
            .smooth_edges())
    }

    /// Draws the current scene into the canvas.
    ///
    /// # Errors
    /// Throws `invalid-target` without a scene of the canvas's size,
    /// `surface-unavailable` when the browser skipped the frame, and
    /// otherwise a resource or backend code, or `busy`.
    pub fn render(&self) -> Result<(), JsError> {
        self.ready()?;
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        let Inner {
            renderer, scene, ..
        } = &mut *inner;
        let renderer = renderer.as_mut().ok_or_else(destroyed)?;
        let scene = scene.as_ref().ok_or_else(no_scene)?;
        renderer
            .present(&RenderRequest {
                scene,
                resources: self.textures.clone(),
            })
            .map(|_| ())
            .map_err(|error| render_error(&error))
    }

    /// Resizes the drawing buffer. Submit a scene of the new size before
    /// the next render.
    ///
    /// # Errors
    /// Throws `invalid-target` for a size outside the renderer's bounds, or
    /// `busy`.
    pub fn resize(&self, width: u32, height: u32) -> Result<(), JsError> {
        self.ready()?;
        self.inner
            .try_borrow_mut()
            .map_err(|_| busy())?
            .renderer()?
            .resize(width, height)
            .map_err(|error| render_error(&error))
    }

    /// Renders the current scene offscreen and resolves with the frame's
    /// colour, semantic, depth and coverage planes. The renderer is busy
    /// from this call until the promise settles. If it is destroyed
    /// meanwhile, the promise rejects with `destroyed` and the device is
    /// released.
    #[wasm_bindgen(js_name = readFrame)]
    pub fn read_frame(&self) -> js_sys::Promise {
        if let Err(error) = self.ready() {
            return js_sys::Promise::reject(&error.into());
        }
        self.state.busy.set(true);
        let guard = Busy(Rc::clone(&self.state));
        let inner = Rc::clone(&self.inner);
        let textures = self.textures.clone();
        // The borrow is held across the readback, while the busy state
        // turns every other call away.
        #[allow(clippy::await_holding_refcell_ref)]
        wasm_bindgen_futures::future_to_promise(async move {
            let mut inner = inner.try_borrow_mut().map_err(|_| busy())?;
            // Destroyed before the readback started: nothing else matters.
            if guard.0.destroyed.get() {
                inner.release();
                return Err(destroyed().into());
            }
            let Inner {
                renderer, scene, ..
            } = &mut *inner;
            let scene = scene.as_ref().ok_or_else(no_scene)?;
            test_point("readback");
            let frame = renderer
                .as_mut()
                .ok_or_else(destroyed)?
                .render_async(RenderRequest {
                    scene,
                    resources: textures,
                })
                .await;
            if guard.0.destroyed.get() {
                inner.release();
                return Err(destroyed().into());
            }
            drop(guard);
            Ok(WebFrame::from(frame.map_err(|error| render_error(&error))?).into())
        })
    }

    /// Releases the device and every cached texture; every later call fails
    /// with `destroyed`. A readback in flight stops waiting at its next poll,
    /// rejects with `destroyed` and releases the device.
    pub fn destroy(&self) {
        self.state.destroyed.set(true);
        self.loss.mark_lost();
        self.textures.clear();
        if !self.state.busy.get()
            && let Ok(mut inner) = self.inner.try_borrow_mut()
        {
            inner.release();
        }
    }

    /// Resolves once the GPU has finished every frame submitted so far,
    /// presented or read back: frame-time measurement awaits it after
    /// `render`. Like a readback, it keeps the renderer busy until it
    /// settles.
    pub fn finish(&self) -> js_sys::Promise {
        if let Err(error) = self.ready() {
            return js_sys::Promise::reject(&error.into());
        }
        self.state.busy.set(true);
        let guard = Busy(Rc::clone(&self.state));
        let inner = Rc::clone(&self.inner);
        // The borrow is held while waiting; the busy state turns every other
        // call away.
        #[allow(clippy::await_holding_refcell_ref)]
        wasm_bindgen_futures::future_to_promise(async move {
            let mut inner = inner.try_borrow_mut().map_err(|_| busy())?;
            // Destroyed before the wait started: nothing else matters.
            if guard.0.destroyed.get() {
                inner.release();
                return Err(destroyed().into());
            }
            let finished = inner.renderer()?.finish().await;
            if guard.0.destroyed.get() {
                inner.release();
                return Err(destroyed().into());
            }
            drop(guard);
            finished.map_err(|error| render_error(&error))?;
            Ok(JsValue::UNDEFINED)
        })
    }

    /// Renders the current scene with the CPU reference renderer: the
    /// deterministic frame graphics cards match within one 8-bit step,
    /// with exact picking planes. Software renderers may differ more in a few
    /// pixels at the edges of shapes, more often with smooth edges. For
    /// conformance checks and tests.
    ///
    /// # Errors
    /// Throws `invalid-target` without a scene, a resource code, or `busy`.
    #[wasm_bindgen(js_name = renderReference)]
    pub fn render_reference(&self) -> Result<WebFrame, JsError> {
        self.ready()?;
        let inner = self.inner.try_borrow().map_err(|_| busy())?;
        let scene = inner.scene.as_ref().ok_or_else(no_scene)?;
        let renderer = inner.renderer.as_ref().ok_or_else(destroyed)?;
        let viewport = scene.viewport();
        let frame = tilewright_render_testkit::ReferenceRenderer::new(
            tilewright_render_testkit::offscreen_target(viewport.width, viewport.height),
        )
        .and_then(|mut reference| {
            reference.set_smooth_edges(renderer.smooth_edges());
            reference.render(RenderRequest {
                scene,
                resources: self.textures.clone(),
            })
        })
        .map_err(|error| render_error(&error))?;
        Ok(WebFrame::from(frame))
    }

    /// What the current scene shows at a pixel of it: the topmost pickable
    /// object's ID, then the topmost ground's object ID, tile x, tile y,
    /// level and surface. An ID of 0 means none; only a world's scene has ground.
    ///
    /// # Errors
    /// Throws `invalid-target` without a scene of the canvas's size, as
    /// `render` does, `unknown-texture` if a
    /// texture shown there has been removed, `resource`, or `busy`.
    #[allow(clippy::cast_precision_loss)]
    pub fn pick(&self, x: u32, y: u32) -> Result<Vec<f64>, JsError> {
        self.ready()?;
        let inner = self.inner.try_borrow().map_err(|_| busy())?;
        let scene = inner.scene.as_ref().ok_or_else(no_scene)?;
        let target = inner.renderer.as_ref().ok_or_else(destroyed)?.target();
        let viewport = scene.viewport();
        if (viewport.width, viewport.height) != (target.width, target.height) {
            return Err(render_error(&tilewright_render_api::Error::InvalidTarget));
        }
        let world = inner.world.as_ref().map(|world| world.borrow());
        let picked = pick(scene, world.as_deref(), &self.textures, [x, y]).map_err(js_error)?;
        let object = picked.object.map_or(0, |id| id.0);
        let (id, [tile_x, tile_y], level, surface) =
            picked.ground.map_or((0, [0; 2], 0, 0), |(id, ground)| {
                (id.0, ground.tile, ground.level, ground.surface)
            });
        Ok(vec![
            f64::from(object),
            f64::from(id),
            tile_x as f64,
            tile_y as f64,
            f64::from(level),
            f64::from(surface),
        ])
    }

    /// Work counts from the most recent frame.
    ///
    /// # Errors
    /// Throws `busy` during a readback.
    pub fn metrics(&self) -> Result<WebMetrics, JsError> {
        self.ready()?;
        let inner = self.inner.try_borrow().map_err(|_| busy())?;
        let metrics = inner.renderer.as_ref().ok_or_else(destroyed)?.metrics();
        #[allow(clippy::cast_precision_loss)]
        let number = |value: u64| value as f64;
        Ok(WebMetrics {
            frames_submitted: number(metrics.frames_submitted),
            resource_requests: number(metrics.resource_requests),
            uploaded_bytes: number(metrics.uploaded_bytes),
            vertex_count: number(metrics.vertex_count),
            vertex_allocation_bytes: number(metrics.vertex_allocation_bytes),
            skipped_frames: number(metrics.skipped_frames),
            surface_reconfigurations: number(metrics.surface_reconfigurations),
            device_recoveries: number(metrics.device_recoveries),
            target_allocation_bytes: number(metrics.target_allocation_bytes),
            readback_bytes: number(metrics.readback_bytes),
            frame_cpu_micros: number(metrics.frame_cpu_micros),
        })
    }
}

/// A checked particle effect with its pictures, for any number of worlds.
#[wasm_bindgen]
pub struct WebEffect {
    effect: Arc<Effect>,
    art: Arc<BTreeMap<String, EffectArt>>,
}

#[wasm_bindgen]
impl WebEffect {
    /// How long it lasts, or nothing for one that goes on.
    #[wasm_bindgen(getter, js_name = lengthMillis)]
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // Two 32-bit numbers and a life.
    pub fn length_millis(&self) -> Option<f64> {
        self.effect.length_millis().map(|length| length as f64)
    }

    /// The longest any of its particles lives.
    #[wasm_bindgen(getter, js_name = longestLifeMillis)]
    #[must_use]
    pub fn longest_life_millis(&self) -> u32 {
        self.effect.longest_life_millis()
    }
}

/// A tile world kept between frames. Changes are staged here and applied
/// together by [`WebRenderer::submit_world`].
#[wasm_bindgen]
pub struct WebWorld {
    world: Rc<RefCell<RetainedWorld>>,
    staged: RefCell<WorldUpdate>,
    /// The camera of the last submitted frame.
    camera: Cell<Camera>,
    staged_camera: Cell<Camera>,
    textures: Arc<WebTextures>,
    limits: SceneLimits,
}

#[wasm_bindgen]
impl WebWorld {
    /// Drops every staged change.
    pub fn discard(&self) {
        self.staged.take();
        self.staged_camera.set(self.camera.get());
    }

    /// Stages removing every object, those staged so far included.
    pub fn clear(&self) {
        let mut staged = self.staged.borrow_mut();
        staged.clear = true;
        staged.objects.clear();
    }

    /// Stages packed object records and the IDs of objects to remove.
    ///
    /// # Errors
    /// Throws `invalid-world`, `unknown-texture` or `limit-exceeded`.
    pub fn change(&self, records: &[u8], removed: &[u32]) -> Result<(), JsError> {
        let objects = decode_objects(records, &self.textures, self.limits).map_err(js_error)?;
        let mut staged = self.staged.borrow_mut();
        for id in removed {
            staged.remove(SemanticId(*id));
        }
        for object in objects {
            staged.put(object);
        }
        Ok(())
    }

    /// Stages the height field: row-major heights, `i32::MIN` for tiles
    /// without ground.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setHeights)]
    pub fn set_heights(
        &self,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        heights: &[i32],
    ) -> Result<(), JsError> {
        self.staged.borrow_mut().heights =
            Some(decode_heights([x, y], width, height, heights).map_err(js_error)?);
        Ok(())
    }

    /// Stages a level other than 0: its elevation, and its heights as
    /// [`Self::set_heights`] takes them.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setLevel)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_level(
        &self,
        level: i16,
        elevation: i32,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        heights: &[i32],
    ) -> Result<(), JsError> {
        let heights = decode_heights([x, y], width, height, heights).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .levels
            .insert(level, Some(Arc::new(Level { elevation, heights })));
        Ok(())
    }

    /// Stages removing a level.
    #[wasm_bindgen(js_name = removeLevel)]
    pub fn remove_level(&self, level: i16) {
        self.staged.borrow_mut().levels.insert(level, None);
    }

    /// Stages a further surface of a level, by its number from 1 up: its
    /// heights as [`Self::set_heights`] takes them.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setSurface)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_surface(
        &self,
        level: i16,
        surface: u16,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        heights: &[i32],
    ) -> Result<(), JsError> {
        let heights = decode_heights([x, y], width, height, heights).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .surfaces
            .insert((level, surface), Some(Arc::new(heights)));
        Ok(())
    }

    /// Stages removing a further surface of a level.
    #[wasm_bindgen(js_name = removeSurface)]
    pub fn remove_surface(&self, level: i16, surface: u16) {
        self.staged
            .borrow_mut()
            .surfaces
            .insert((level, surface), None);
    }

    /// Stages a ground picture under a number of its own: its art as a packed
    /// frame, the size of a tile in it, its tint and whether it is mirrored.
    ///
    /// # Errors
    /// Throws `invalid-world` or `unknown-texture`.
    #[wasm_bindgen(js_name = setGroundPicture)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_ground_picture(
        &self,
        number: u16,
        frame: &[u8],
        tile_width: u32,
        tile_height: u32,
        red: f32,
        green: f32,
        blue: f32,
        mirrored: bool,
    ) -> Result<(), JsError> {
        let (tile, tint) = ([tile_width, tile_height], [red, green, blue]);
        let picture =
            decode_ground_picture(frame, tile, tint, mirrored, &self.textures).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .ground_pictures
            .insert(number, Some(picture));
        Ok(())
    }

    /// Stages removing a ground picture.
    #[wasm_bindgen(js_name = removeGroundPicture)]
    pub fn remove_ground_picture(&self, number: u16) {
        self.staged
            .borrow_mut()
            .ground_pictures
            .insert(number, None);
    }

    /// Stages a level's fog: row-major tiles, 0 unseen, 1 remembered and 2
    /// visible.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setFog)]
    pub fn set_fog(
        &self,
        level: i16,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        tiles: &[u8],
    ) -> Result<(), JsError> {
        let fog = decode_fog([x, y], width, height, tiles).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .fog
            .insert(level, Some(Arc::new(fog)));
        Ok(())
    }

    /// Stages clearing a level's fog.
    #[wasm_bindgen(js_name = removeFog)]
    pub fn remove_fog(&self, level: i16) {
        self.staged.borrow_mut().fog.insert(level, None);
    }

    /// Stages how remembered tiles look.
    #[wasm_bindgen(js_name = setFogStyle)]
    pub fn set_fog_style(&self, red: f32, green: f32, blue: f32, grayscale: f32) {
        self.staged.borrow_mut().fog_style = Some(FogStyle {
            tint: [red, green, blue],
            grayscale,
        });
    }

    /// Stages opening whatever covers a tile.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setCutaway)]
    pub fn set_cutaway(&self, x: f64, y: f64, level: i16, opacity: f32) -> Result<(), JsError> {
        let cutaway = decode_cutaway([x, y], level, opacity).map_err(js_error)?;
        self.staged.borrow_mut().cutaway = Some(Some(cutaway));
        Ok(())
    }

    /// Stages closing the cutaway.
    #[wasm_bindgen(js_name = removeCutaway)]
    pub fn remove_cutaway(&self) {
        self.staged.borrow_mut().cutaway = Some(None);
    }

    /// Stages slope shading: its strength, and where the light comes from.
    #[wasm_bindgen(js_name = setSlopeLight)]
    pub fn set_slope_light(&self, strength: f32, x: f32, y: f32, up: f32) {
        self.staged.borrow_mut().slope_light = Some(SlopeLight {
            strength,
            toward: [x, y, up],
        });
    }

    /// Stages the light: the ambient colour, the samples a tile side, how
    /// much lights fade above the ground and by which height, the height of a
    /// tile or 0, the brightest a channel gets, and whether faces take no light
    /// from behind them.
    #[wasm_bindgen(js_name = setLighting)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_lighting(
        &self,
        red: f32,
        green: f32,
        blue: f32,
        steps: u32,
        fade: f32,
        fade_height: f32,
        tile_height: f32,
        maximum: f32,
        facing: bool,
    ) {
        self.staged.borrow_mut().lighting = Some(Some(Lighting {
            ambient: [red, green, blue],
            steps,
            fade,
            fade_height,
            tile_height,
            maximum,
            facing,
        }));
    }

    /// Stages turning the light off, so art shows as it was drawn.
    #[wasm_bindgen(js_name = removeLighting)]
    pub fn remove_lighting(&self) {
        self.staged.borrow_mut().lighting = Some(None);
    }

    /// Stages the sky: the light of all of it, the height of the highest
    /// walls, and 12 numbers a light, which `decode_sky` lists.
    ///
    /// # Errors
    /// Throws `invalid-world` or `limit-exceeded`.
    #[wasm_bindgen(js_name = setSky)]
    pub fn set_sky(
        &self,
        red: f32,
        green: f32,
        blue: f32,
        wall_height: f32,
        lights: &[f32],
    ) -> Result<(), JsError> {
        let sky = decode_sky([red, green, blue], wall_height, lights).map_err(js_error)?;
        self.staged.borrow_mut().sky = Some(Some(sky));
        Ok(())
    }

    /// Stages taking the sky away.
    #[wasm_bindgen(js_name = removeSky)]
    pub fn remove_sky(&self) {
        self.staged.borrow_mut().sky = Some(None);
    }

    /// Stages the bloom; its values are checked with the frame.
    #[wasm_bindgen(js_name = setBloom)]
    pub fn set_bloom(&self, threshold: f32, strength: f32, radius: f32) {
        self.staged.borrow_mut().bloom = Some(Some(Bloom {
            threshold,
            strength,
            radius,
        }));
    }

    /// Stages turning the bloom off.
    #[wasm_bindgen(js_name = removeBloom)]
    pub fn remove_bloom(&self) {
        self.staged.borrow_mut().bloom = Some(None);
    }

    /// Stages a change of colour; its values are checked with the frame.
    #[wasm_bindgen(js_name = setGrade)]
    pub fn set_grade(&self, red: f32, green: f32, blue: f32, contrast: f32, saturation: f32) {
        self.staged.borrow_mut().grade = Some(Some(Grade {
            tint: [red, green, blue],
            contrast,
            saturation,
        }));
    }

    /// Stages turning the change of colour off.
    #[wasm_bindgen(js_name = removeGrade)]
    pub fn remove_grade(&self) {
        self.staged.borrow_mut().grade = Some(None);
    }

    /// Stages fog around a clearing; its values are checked with the frame.
    #[wasm_bindgen(js_name = setRoundFog)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_round_fog(
        &self,
        x: f64,
        y: f64,
        clear: f32,
        reach: f32,
        red: f32,
        green: f32,
        blue: f32,
        grayscale: f32,
    ) {
        self.staged.borrow_mut().round_fog = Some(Some(RoundFog {
            center: [x, y],
            clear,
            reach,
            tint: [red, green, blue],
            grayscale,
        }));
    }

    /// Stages turning the fog around a clearing off.
    #[wasm_bindgen(js_name = removeRoundFog)]
    pub fn remove_round_fog(&self) {
        self.staged.borrow_mut().round_fog = Some(None);
    }

    /// Stages a light. One whose `flicker_millis` is 0 is steady.
    #[wasm_bindgen(js_name = setLight)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_light(
        &self,
        id: u32,
        x: f64,
        y: f64,
        level: i16,
        height: f32,
        radius: f32,
        red: f32,
        green: f32,
        blue: f32,
        softness: f32,
        flicker_depth: f32,
        flicker_millis: u32,
    ) {
        self.staged.borrow_mut().lights.insert(
            id,
            Some(Light {
                position: [x, y],
                level,
                height,
                radius,
                color: [red, green, blue],
                softness,
                flicker: (flicker_millis > 0).then_some(Flicker {
                    depth: flicker_depth,
                    millis: flicker_millis,
                }),
            }),
        );
    }

    /// Stages removing a light.
    #[wasm_bindgen(js_name = removeLight)]
    pub fn remove_light(&self, id: u32) {
        self.staged.borrow_mut().lights.insert(id, None);
    }

    /// Stages a particle effect under a number of its own. `place` and the
    /// times are as `decode_placed` takes them.
    ///
    /// # Errors
    /// Throws `invalid-world` or `invalid-argument`.
    #[wasm_bindgen(js_name = setEffect)]
    #[allow(clippy::too_many_arguments)]
    pub fn set_effect(
        &self,
        id: u32,
        effect: &WebEffect,
        place: &[f64],
        level: i16,
        surface: u16,
        overhead: bool,
        over: bool,
        rank: u16,
        sub_layer: i16,
        start_millis: f64,
        end_millis: f64,
        seed: f64,
        importance: u8,
    ) -> Result<(), JsError> {
        let times = [start_millis, end_millis, seed];
        let (effect, art) = (effect.effect.clone(), effect.art.clone());
        let placed = PlacedEffect {
            level,
            surface,
            overhead,
            over,
            layer_rank: rank,
            sub_layer,
            importance,
            ..decode_placed(effect, art, place, times).map_err(js_error)?
        };
        self.staged
            .borrow_mut()
            .effects
            .insert(id, Some(Arc::new(placed)));
        Ok(())
    }

    /// Stages taking an effect away at once.
    #[wasm_bindgen(js_name = removeEffect)]
    pub fn remove_effect(&self, id: u32) {
        self.staged.borrow_mut().effects.insert(id, None);
    }

    /// Stages steps of effects, as `decode_moves` reads them.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = moveEffects)]
    pub fn move_effects(&self, moves: &[f64]) -> Result<(), JsError> {
        let moves = decode_moves(moves).map_err(js_error)?;
        self.staged.borrow_mut().effect_moves.extend(moves);
        Ok(())
    }

    /// Stages the ends of effects that then go by themselves: the clock for
    /// each ID.
    ///
    /// # Errors
    /// Throws `invalid-argument`.
    #[wasm_bindgen(js_name = endEffects)]
    pub fn end_effects(&self, ids: &[u32], clocks: &[f64]) -> Result<(), JsError> {
        let mut staged = self.staged.borrow_mut();
        for (id, clock) in ids.iter().zip(clocks) {
            let clock = safe_integer(*clock, "clockMillis").map_err(js_error)?;
            staged.effect_ends.insert(*id, clock);
        }
        Ok(())
    }

    /// Stages how much of every effect shows, and whether it stands still.
    #[wasm_bindgen(js_name = setEffectStyle)]
    pub fn set_effect_style(&self, amount: f64, still: bool) {
        self.staged.borrow_mut().effect_style = Some(EffectStyle { amount, still });
    }

    /// Stages what stops light on a level, 6 bytes a tile: the body, the
    /// sides towards lower y, higher x, higher y and lower x, and the floor;
    /// or 7, with how far a round body reaches.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setWalls)]
    pub fn set_walls(
        &self,
        level: i16,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        tiles: &[u8],
    ) -> Result<(), JsError> {
        let walls = decode_walls([x, y], width, height, tiles).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .walls
            .insert(level, Some(Arc::new(walls)));
        Ok(())
    }

    /// Stages removing a level's walls.
    #[wasm_bindgen(js_name = removeWalls)]
    pub fn remove_walls(&self, level: i16) {
        self.staged.borrow_mut().walls.insert(level, None);
    }

    /// Stages what lies on the world: the least and the most of its 8 areas, the
    /// 4 colours it has, and 7 bytes for each kind of surface.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setCover)]
    pub fn set_cover(&self, cover: &[u8]) -> Result<(), JsError> {
        let cover = decode_cover(cover).map_err(js_error)?;
        self.staged.borrow_mut().cover = Some(Some(cover));
        Ok(())
    }

    /// Stages that nothing lies on the world.
    #[wasm_bindgen(js_name = removeCover)]
    pub fn remove_cover(&self) {
        self.staged.borrow_mut().cover = Some(None);
    }

    /// Stages where something can lie on a level, 16 bytes a tile.
    ///
    /// # Errors
    /// Throws `invalid-world` or `limit-exceeded`.
    #[wasm_bindgen(js_name = setCoverLand)]
    pub fn set_cover_land(
        &self,
        level: i16,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        tiles: &[u8],
    ) -> Result<(), JsError> {
        let land = decode_land([x, y], width, height, tiles).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .land
            .insert(level, Some(Arc::new(land)));
        Ok(())
    }

    /// Stages that nothing can lie on a level.
    #[wasm_bindgen(js_name = removeCoverLand)]
    pub fn remove_cover_land(&self, level: i16) {
        self.staged.borrow_mut().land.insert(level, None);
    }

    /// Stages parts of the levels' land, which come after all whole ones: 9
    /// numbers for each, and the tiles of all of them.
    ///
    /// # Errors
    /// Throws `invalid-world` or `limit-exceeded`.
    #[wasm_bindgen(js_name = setCoverParts)]
    pub fn set_cover_parts(&self, heads: &[f64], tiles: &[u8]) -> Result<(), JsError> {
        let parts = decode_land_parts(heads, tiles).map_err(js_error)?;
        self.staged.borrow_mut().land_parts.extend(parts);
        Ok(())
    }

    /// Stages how much ambient light reaches a level's tiles, 3 bytes each.
    ///
    /// # Errors
    /// Throws `invalid-world`.
    #[wasm_bindgen(js_name = setAmbient)]
    pub fn set_ambient(
        &self,
        level: i16,
        x: f64,
        y: f64,
        width: u32,
        height: u32,
        tiles: &[u8],
    ) -> Result<(), JsError> {
        let ambient = decode_ambient([x, y], width, height, tiles).map_err(js_error)?;
        self.staged
            .borrow_mut()
            .ambient
            .insert(level, Some(Arc::new(ambient)));
        Ok(())
    }

    /// Stages letting all ambient light reach a level again.
    #[wasm_bindgen(js_name = removeAmbient)]
    pub fn remove_ambient(&self, level: i16) {
        self.staged.borrow_mut().ambient.insert(level, None);
    }

    /// Stages terrain stretching. `rule` is 0 for the mean, 1 for the
    /// highest and 2 for the lowest neighbour; a negative `cliff` means no
    /// cliff threshold. `linked` joins corners by linked neighbours.
    #[wasm_bindgen(js_name = setStretch)]
    pub fn set_stretch(
        &self,
        enabled: bool,
        rule: u32,
        cliff: i32,
        linked: bool,
        pixels_per_unit: f32,
    ) {
        self.staged.borrow_mut().stretch = Some(Stretch {
            enabled,
            rule: match rule {
                1 => CornerRule::Max,
                2 => CornerRule::Min,
                _ => CornerRule::Mean,
            },
            cliff_threshold: (cliff >= 0).then_some(cliff),
            linked_corners: linked,
            pixels_per_unit,
        });
    }

    /// Stages the number of ground layer ranks top-down views draw first.
    #[wasm_bindgen(js_name = setGroundRanks)]
    pub fn set_ground_ranks(&self, ranks: u16) {
        self.staged.borrow_mut().ground_layer_ranks = Some(ranks);
    }

    /// Stages whether floors cut off what stands under them.
    #[wasm_bindgen(js_name = setCutAtFloors)]
    pub fn set_cut_at_floors(&self, on: bool) {
        self.staged.borrow_mut().cut_at_floors = Some(on);
    }

    /// Stages the background colour.
    #[wasm_bindgen(js_name = setClearColor)]
    pub fn set_clear_color(&self, red: f32, green: f32, blue: f32, alpha: f32) {
        self.staged.borrow_mut().clear_color = Some([red, green, blue, alpha]);
    }

    /// Stages the camera. A `tile_height` of 0 is a top-down view of square
    /// tiles; any other is isometric.
    #[wasm_bindgen(js_name = setCamera)]
    pub fn set_camera(
        &self,
        tile_width: u32,
        tile_height: u32,
        x: f64,
        y: f64,
        zoom: f32,
        linear: bool,
    ) {
        self.staged_camera.set(Camera {
            projection: if tile_height == 0 {
                Projection::TopDown {
                    tile_size: tile_width,
                }
            } else {
                Projection::Isometric {
                    tile_width,
                    tile_height,
                }
            },
            center: [x, y],
            zoom,
            sampling: if linear {
                Sampling::Linear
            } else {
                Sampling::Nearest
            },
            ..self.staged_camera.get()
        });
    }

    /// The number of objects in the last submitted frame.
    #[wasm_bindgen(getter, js_name = objectCount)]
    #[must_use]
    pub fn object_count(&self) -> usize {
        self.world.borrow().len()
    }
}

fn no_scene() -> JsError {
    js_error(CodedError::new(
        "invalid-target",
        "no scene has been submitted",
    ))
}

/// One frame read back: RGBA8 colour and the exact picking planes.
#[wasm_bindgen]
pub struct WebFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    semantic_ids: Vec<u32>,
    depth: Vec<i16>,
    coverage: Vec<u8>,
}

impl From<FrameOutput> for WebFrame {
    fn from(frame: FrameOutput) -> Self {
        Self {
            width: frame.width,
            height: frame.height,
            rgba: frame.rgba8,
            semantic_ids: frame.semantic_ids,
            depth: frame.depth,
            coverage: frame.coverage,
        }
    }
}

#[wasm_bindgen]
impl WebFrame {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Row-major RGBA8 pixels.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn rgba(&self) -> Vec<u8> {
        self.rgba.clone()
    }

    /// The semantic ID of the topmost pickable quad per pixel; 0 for none.
    #[wasm_bindgen(getter, js_name = semanticIds)]
    #[must_use]
    pub fn semantic_ids(&self) -> Vec<u32> {
        self.semantic_ids.clone()
    }

    /// The depth of that quad; −32,768 for none.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn depth(&self) -> Vec<i16> {
        self.depth.clone()
    }

    /// That quad's alpha coverage.
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn coverage(&self) -> Vec<u8> {
        self.coverage.clone()
    }
}

/// Work counts from the most recent frame.
#[wasm_bindgen]
#[derive(Clone, Copy)]
pub struct WebMetrics {
    #[wasm_bindgen(js_name = framesSubmitted)]
    pub frames_submitted: f64,
    #[wasm_bindgen(js_name = resourceRequests)]
    pub resource_requests: f64,
    #[wasm_bindgen(js_name = uploadedBytes)]
    pub uploaded_bytes: f64,
    #[wasm_bindgen(js_name = vertexCount)]
    pub vertex_count: f64,
    #[wasm_bindgen(js_name = vertexAllocationBytes)]
    pub vertex_allocation_bytes: f64,
    #[wasm_bindgen(js_name = skippedFrames)]
    pub skipped_frames: f64,
    #[wasm_bindgen(js_name = surfaceReconfigurations)]
    pub surface_reconfigurations: f64,
    #[wasm_bindgen(js_name = deviceRecoveries)]
    pub device_recoveries: f64,
    #[wasm_bindgen(js_name = targetAllocationBytes)]
    pub target_allocation_bytes: f64,
    #[wasm_bindgen(js_name = readbackBytes)]
    pub readback_bytes: f64,
    /// Zero in browsers, where Rust has no clock.
    #[wasm_bindgen(js_name = frameCpuMicros)]
    pub frame_cpu_micros: f64,
}
