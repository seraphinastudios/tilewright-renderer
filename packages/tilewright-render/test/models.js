// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the model test: works out many poses, the pictures of a
// solid world and what cover does, in WebAssembly and returns their digests. test/smoke.test.mjs asserts on `window.modelsResult`.

import init, * as bindings from '../wasm/full/tilewright_render_web.js';

async function run() {
  if (typeof bindings.modelProbeForTest !== 'function') {
    return { hooks: false };
  }
  await init();
  return {
    hooks: true,
    probe: bindings.modelProbeForTest(),
    solid: bindings.solidProbeForTest(),
    cover: bindings.coverProbeForTest(),
  };
}

window.modelsResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
