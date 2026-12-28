// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Solid worlds for the browser tests: the card beside the CPU reference. The package
//! itself has no calls for solid worlds yet.

use super::{Busy, WebRenderer, busy, js_error, render_error};
use crate::errors::CodedError;
use std::{rc::Rc, sync::Arc};
use tilewright_render_api::{RenderRequest, Renderer as _};
use tilewright_render_testkit::{
    FakeResourceProvider, ReferenceRenderer, SolidCase, SolidCases, SolidDifference, SolidStreet,
    offscreen_target, seen_from, solid_scene, solid_world, solid_world_provider,
};
use tilewright_render_wgpu::WgpuRenderer;
use tilewright_scene::{Grade, SceneBundle, SolidReading, SolidScene};
use wasm_bindgen::prelude::*;

type Provider = Arc<FakeResourceProvider>;

thread_local! {
    static STREET: Option<SolidStreet> = SolidStreet::new();
}

fn invalid(error: impl std::fmt::Debug) -> JsError {
    js_error(CodedError::new("invalid-argument", format!("{error:?}")))
}

/// `count` scenes of a kind.
fn scenes_of(kind: &str, count: u16) -> Option<(Vec<SolidScene>, Provider)> {
    let world = |calm, softness| {
        let mut world = solid_world().ok()?;
        world.reading = SolidReading { calm, softness };
        let scenes = (0..count).map(|number| seen_from(world.clone(), number));
        Some((scenes.collect(), solid_world_provider().ok()?))
    };
    match kind {
        "crisp" => world(0, 0),
        "between" => world(128, 100),
        "calm" => world(256, 0),
        "chance" => STREET.with(|street| {
            let street = street.as_ref()?;
            let scenes = (0..count).map(|seed| street.by_chance(seed.into()));
            Some((scenes.collect(), street.provider()))
        }),
        "pictures" | "models" => {
            let mut cases = SolidCases::new();
            let mut scenes = Vec::new();
            for case in SolidCase::all() {
                let scene = cases.scene(&case, kind == "pictures")?;
                scenes.extend((0..count).map(|number| seen_from(scene.clone(), number)));
            }
            Some((scenes, cases.provider()))
        }
        _ => None,
    }
}

async fn compare(
    card: &mut WgpuRenderer,
    kind: &str,
    count: u16,
) -> Result<SolidDifference, JsError> {
    let target = card.target();
    let (width, height) = (target.width, target.height);
    let mut reference = ReferenceRenderer::new(offscreen_target(width, height)).map_err(invalid)?;
    let (scenes, resources) = scenes_of(kind, count).ok_or_else(|| invalid("no such scenes"))?;
    let mut all = SolidDifference::default();
    for solid in scenes {
        let scene = solid_scene(solid, width, height).map_err(invalid)?;
        let request = RenderRequest {
            scene: &scene,
            resources: resources.clone(),
        };
        let truth = reference.render(request.clone());
        let shown = card.render_async(request).await;
        all.add(
            &truth.map_err(|error| render_error(&error))?,
            &shown.map_err(|error| render_error(&error))?,
        );
    }
    Ok(all)
}

fn street(
    card: &WgpuRenderer,
    people: u16,
    step: u16,
    turn: u16,
    finished: bool,
) -> Result<(SceneBundle, Provider), JsError> {
    let target = card.target();
    STREET.with(|street| {
        let street = street.as_ref().ok_or_else(|| invalid("no street"))?;
        let solid = street.scene(people, step, SolidStreet::camera(turn));
        let grade = finished.then_some(Grade {
            tint: [1.0, 0.6, 0.2],
            contrast: 1.0,
            saturation: 0.5,
        });
        let scene = solid_scene(solid, target.width, target.height)
            .and_then(|scene| scene.with_grade(grade))
            .map_err(invalid)?;
        Ok((scene, street.provider()))
    })
}

#[wasm_bindgen]
impl WebRenderer {
    /// How far pictures of a kind are from the reference's: whether that is near
    /// enough for any card, and for one that keeps 4 bits of a pixel's sides, how many
    /// of 1,000 pixels are another thing in the worst one, and the numbers in words.
    #[wasm_bindgen(js_name = compareSolidForTest)]
    pub fn compare_solid_for_test(&self, kind: String, count: u16) -> js_sys::Promise {
        if let Err(error) = self.ready() {
            return js_sys::Promise::reject(&error.into());
        }
        self.state.busy.set(true);
        let guard = Busy(Rc::clone(&self.state));
        let inner = Rc::clone(&self.inner);
        #[allow(clippy::await_holding_refcell_ref)] // As in `read_frame`.
        wasm_bindgen_futures::future_to_promise(async move {
            let mut inner = inner.try_borrow_mut().map_err(|_| busy())?;
            let all = compare(inner.renderer()?, &kind, count).await?;
            drop(guard);
            let found: [JsValue; 4] = [
                all.is_near().into(),
                all.is_near_with_4_bits().into(),
                all.worst.into(),
                all.to_string().into(),
            ];
            Ok(js_sys::Array::from_iter(found).into())
        })
    }

    /// Shows a street with so many people, whose poses go on with `step`, in
    /// other colours if it is `finished`. Returns the bytes that it sent and the poses
    /// that it made.
    ///
    /// # Errors
    /// Throws `invalid-argument`, `busy` or an error of the renderer.
    #[wasm_bindgen(js_name = showStreetForTest)]
    #[allow(clippy::cast_precision_loss)] // Far below 2^53.
    pub fn show_street_for_test(
        &self,
        people: u16,
        step: u16,
        turn: u16,
        finished: bool,
    ) -> Result<Vec<f64>, JsError> {
        self.ready()?;
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        let card = inner.renderer()?;
        let (scene, resources) = street(card, people, step, turn, finished)?;
        let request = RenderRequest {
            scene: &scene,
            resources,
        };
        card.present(&request)
            .map_err(|error| render_error(&error))?;
        let metrics = card.metrics();
        Ok(vec![
            metrics.uploaded_bytes as f64,
            metrics.poses_made as f64,
        ])
    }

    /// The same street read back, as red, green, blue and alpha.
    #[wasm_bindgen(js_name = readStreetForTest)]
    pub fn read_street_for_test(
        &self,
        people: u16,
        step: u16,
        turn: u16,
        finished: bool,
    ) -> js_sys::Promise {
        if let Err(error) = self.ready() {
            return js_sys::Promise::reject(&error.into());
        }
        self.state.busy.set(true);
        let guard = Busy(Rc::clone(&self.state));
        let inner = Rc::clone(&self.inner);
        #[allow(clippy::await_holding_refcell_ref)] // As in `read_frame`.
        wasm_bindgen_futures::future_to_promise(async move {
            let mut inner = inner.try_borrow_mut().map_err(|_| busy())?;
            let card = inner.renderer()?;
            let (scene, resources) = street(card, people, step, turn, finished)?;
            let request = RenderRequest {
                scene: &scene,
                resources,
            };
            let frame = card.render_async(request).await;
            drop(guard);
            let frame = frame.map_err(|error| render_error(&error))?;
            Ok(js_sys::Uint8Array::from(frame.rgba8.as_slice()).into())
        })
    }
}
