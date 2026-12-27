// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! The test kit's village with what lies on it, for the browser tests and
//! `bench:weather`. The package itself has no calls for cover yet.

use super::{WebRenderer, busy, js_error};
use crate::errors::CodedError;
use tilewright_render_api::Renderer as _;
use tilewright_render_resources::{
    DEFAULT_MAXIMUM_RESOURCE_BYTES, ResourceProvider as _, ResourceRequest,
};
use tilewright_render_testkit::{
    CoverView, cover_frames_scene, cover_land_scene, cover_provider, cover_relief_scene,
    cover_world_scene, with_cover,
};
use tilewright_scene::{CoverAmount, Quad, QuadRelief, SceneBundle};
use wasm_bindgen::prelude::*;

fn invalid(error: impl std::fmt::Debug) -> JsError {
    js_error(CodedError::new("invalid-argument", format!("{error:?}")))
}

fn pair(amounts: &[u8]) -> Result<Option<[CoverAmount; 2]>, JsError> {
    match *amounts {
        [] => Ok(None),
        [least, most, least_east, most_east] => Ok(Some([
            CoverAmount { least, most },
            CoverAmount {
                least: least_east,
                most: most_east,
            },
        ])),
        _ => Err(invalid("two areas, a least and a most for each")),
    }
}

#[wasm_bindgen]
impl WebRenderer {
    /// Makes the village the current scene. `amounts` are the least and the most
    /// of its west, then of its east, or empty for a scene without cover.
    ///
    /// # Errors
    /// Throws `invalid-argument` or `busy`.
    #[wasm_bindgen(js_name = submitVillageForTest)]
    #[allow(clippy::too_many_arguments)]
    pub fn submit_village_for_test(
        &self,
        x: f64,
        y: f64,
        zoom: f32,
        night: bool,
        relief: bool,
        amounts: &[u8],
    ) -> Result<(), JsError> {
        self.ready()?;
        let (width, height) = self.size_for_test()?;
        let view = CoverView {
            center: [x, y],
            zoom,
            night,
            ..CoverView::new(width, height, pair(amounts)?)
        };
        let scene = if relief {
            cover_relief_scene(&view)
        } else {
            cover_world_scene(&view)
        };
        self.show_for_test(scene.map_err(invalid)?)
    }

    /// Makes one surface on a layer of land of some size the current scene.
    ///
    /// # Errors
    /// Throws `invalid-argument` or `busy`.
    #[wasm_bindgen(js_name = submitLandForTest)]
    pub fn submit_land_for_test(
        &self,
        across: u16,
        down: u16,
        layers: u32,
        layer: u8,
    ) -> Result<(), JsError> {
        self.ready()?;
        let (width, height) = self.size_for_test()?;
        let target = [width, height].map(|side| u16::try_from(side).unwrap_or(u16::MAX));
        let scene = cover_land_scene(target, [across, down], layers, layer);
        self.show_for_test(scene.map_err(invalid)?)
    }

    /// Makes frames of one roof side by side the current scene.
    ///
    /// # Errors
    /// Throws `invalid-argument` or `busy`.
    #[wasm_bindgen(js_name = submitFramesForTest)]
    pub fn submit_frames_for_test(&self, count: u16) -> Result<(), JsError> {
        self.ready()?;
        let (width, height) = self.size_for_test()?;
        let target = [width, height].map(|side| u16::try_from(side).unwrap_or(u16::MAX));
        let scene = cover_frames_scene(target, count);
        self.show_for_test(scene.map_err(invalid)?)
    }

    /// Changes what lies in the current scene, and nothing else of it.
    ///
    /// # Errors
    /// Throws `invalid-argument` or `busy`.
    #[wasm_bindgen(js_name = coverAmountsForTest)]
    pub fn cover_amounts_for_test(&self, amounts: &[u8]) -> Result<(), JsError> {
        self.ready()?;
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        let scene = inner.scene.as_ref().ok_or_else(|| invalid("no scene"))?;
        let cover = scene.cover().ok_or_else(|| invalid("no cover"))?;
        let mut cover = cover.as_ref().clone();
        let amounts = pair(amounts)?.ok_or_else(|| invalid("no amounts"))?;
        cover.amounts[..2].copy_from_slice(&amounts);
        let scene = with_cover(scene, cover, |_| None).map_err(invalid)?;
        inner.scene = Some(scene);
        Ok(())
    }
}

impl WebRenderer {
    fn size_for_test(&self) -> Result<(u32, u32), JsError> {
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        let target = inner.renderer()?.target();
        Ok((target.width, target.height))
    }

    fn show_for_test(&self, scene: SceneBundle) -> Result<(), JsError> {
        let provider = cover_provider().map_err(invalid)?;
        let reliefs = scene.reliefs().iter().map(QuadRelief::texture);
        for key in scene.quads().iter().map(Quad::texture).chain(reliefs) {
            let (id, revision, digest) = key;
            if self.textures.digest(id, revision).is_some() {
                continue;
            }
            let blob = provider.load(ResourceRequest {
                id,
                revision,
                digest,
                maximum_bytes: DEFAULT_MAXIMUM_RESOURCE_BYTES,
            });
            let blob = blob.map_err(invalid)?;
            let side = |at: usize| {
                let bytes = blob.bytes().get(at..at + 4)?;
                Some(u32::from_le_bytes(bytes.try_into().ok()?))
            };
            let (Some(width), Some(height)) = (side(4), side(8)) else {
                return Err(invalid("no texture"));
            };
            let texels = &blob.bytes()[12..];
            let stored = self.textures.insert(id, revision, width, height, texels);
            stored.map_err(invalid)?;
        }
        let mut inner = self.inner.try_borrow_mut().map_err(|_| busy())?;
        inner.scene = Some(scene);
        inner.world = None;
        Ok(())
    }
}
