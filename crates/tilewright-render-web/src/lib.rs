// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

//! Browser bindings for the Tilewright renderer: WebGPU, with WebGL2 where
//! WebGPU is unavailable, through `wasm-bindgen`. The TypeScript package in
//! `packages/tilewright-render` wraps these bindings; see `docs/WEB.md`.
//!
//! Pages upload decoded RGBA8 textures into a [`textures::WebTextures`]
//! store and submit scenes as [`packed`] quad records, or keep a tile world
//! and submit [`world`] changes. The store and the record decoders build on
//! every target so they are tested natively; the
//! bindings themselves exist only on `wasm32`.

#![forbid(unsafe_code)]

pub mod cover;
pub mod effects;
pub mod errors;
pub mod figures;
pub mod packed;
pub mod pick;
pub mod shapes;
pub mod textures;
pub mod world;

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
pub use web::{WebEffect, WebFrame, WebMetrics, WebRenderer, WebWorld, set_trap_handler};
