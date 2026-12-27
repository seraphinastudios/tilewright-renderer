// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the cover test: the test kit's village with what lies on it,
// beside the CPU reference, and what a change of it sends to the GPU. Query
// parameter: backend. test/smoke.test.mjs asserts on `window.coverResult`.

import init, * as bindings from '../wasm/full/tilewright_render_web.js';
import { equal } from './compare.js';

const BARE = [0, 0, 0, 0];
const THIN = [31, 204, 60, 150];
const CLOSED = [230, 255, 230, 255];

/** How the card's frame differs from the reference's, and how many pixels more than a step. */
async function compared(renderer, allowance = 1) {
  const frame = await renderer.readFrame();
  const expected = renderer.renderReference();
  const [shown, truth] = [frame.rgba, expected.rgba];
  const planes = equal(frame.semanticIds, expected.semanticIds)
    && equal(frame.depth, expected.depth)
    && equal(frame.coverage, expected.coverage);
  let [far, most] = [0, 0];
  for (let index = 0; index < shown.length; index += 4) {
    let off = 0;
    for (let channel = 0; channel < 4; channel += 1) {
      off = Math.max(off, Math.abs(shown[index + channel] - truth[index + channel]));
    }
    far += off > allowance ? 1 : 0;
    most = Math.max(most, off);
  }
  return { planes, far, most, pixels: shown.length / 4, rgba: shown };
}

/** How many pixels of two pictures differ. */
function changed(one, other) {
  let count = 0;
  for (let index = 0; index < one.length; index += 4) {
    count += [0, 1, 2].some((channel) => one[index + channel] !== other[index + channel]) ? 1 : 0;
  }
  return count;
}

async function run() {
  if (typeof bindings.WebRenderer.prototype.submitVillageForTest !== 'function') {
    return { hooks: false };
  }
  await init();
  const canvas = document.createElement('canvas');
  [canvas.width, canvas.height] = [320, 224];
  const backend = new URLSearchParams(location.search).get('backend');
  let renderer;
  try {
    renderer = await bindings.WebRenderer.create(canvas, canvas.width, canvas.height, backend, undefined);
  } catch (error) {
    return { hooks: true, unavailable: true, error: String(error) };
  }
  const pictures = {};
  const show = async (name, submit) => {
    submit();
    const { rgba, ...found } = await compared(renderer);
    pictures[name] = found;
    return rgba;
  };
  const village = (zoom, night, relief, amounts) => () =>
    renderer.submitVillageForTest(8.5, 6.5, zoom, night, relief, new Uint8Array(amounts));
  const none = await show('none', village(1, false, false, []));
  const lies = {};
  for (const zoom of [1, 1.5, 2, 3]) {
    const bare = await show(`bare at ${zoom}`, village(zoom, zoom === 2, false, BARE));
    for (const [name, amounts] of Object.entries({ thin: THIN, closed: CLOSED })) {
      const rgba = await show(`${name} at ${zoom}`, village(zoom, zoom === 2, false, amounts));
      lies[`${name} at ${zoom}`] = changed(rgba, bare);
    }
    if (zoom === 1) {
      lies.bare = changed(bare, none);
    }
  }
  await show('relief without', village(2, true, true, BARE));
  await show('relief', village(2, true, true, THIN));
  const smooth = renderer.setSmoothEdges(true);
  await show('smooth', village(1.5, true, false, THIN));
  await show('smooth relief', village(1.5, true, true, THIN));
  renderer.setSmoothEdges(false);
  // WebGL2 must not take any of these for a cube map or for no array at all.
  for (const [across, down, layers] of [[1, 1, 1], [1, 1, 6], [3, 3, 6], [3, 3, 12], [5, 2, 6], [4, 4, 256]]) {
    for (const layer of [0, layers - 1]) {
      await show(`land ${across} ${down} ${layers} ${layer}`, () =>
        renderer.submitLandForTest(across, down, layers, layer));
    }
  }
  // What each change sends.
  const sent = (submit) => {
    submit();
    renderer.render();
    return renderer.metrics().uploadedBytes;
  };
  const amounts = (next) => () => renderer.coverAmountsForTest(new Uint8Array(next));
  sent(village(1, false, false, THIN));
  const uploads = {
    rest: sent(() => {}),
    more: sent(amounts([32, 204, 60, 150])),
    moreAgain: sent(amounts([33, 204, 60, 151])),
    same: sent(amounts([33, 204, 60, 151])),
    none: sent(amounts(BARE)),
  };
  // A lost context takes everything with it; a new renderer shows it again.
  const before = await show('before the loss', village(1, false, false, THIN));
  renderer.destroy();
  const fresh = document.createElement('canvas');
  [fresh.width, fresh.height] = [canvas.width, canvas.height];
  renderer = await bindings.WebRenderer.create(fresh, fresh.width, fresh.height, backend, undefined);
  const after = await show('after the loss', village(1, false, false, THIN));
  const result = { hooks: true, backend: renderer.backend, adapter: renderer.adapter, pictures, lies, smooth, uploads };
  renderer.destroy();
  return { ...result, again: changed(before, after) };
}

window.coverResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
