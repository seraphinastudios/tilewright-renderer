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

/**
 * How the card's frame differs from the reference's: `far` pixels by more than a
 * step, and `own` of them that do not differ where nothing lies. SwiftShader picks
 * another texel than the reference on some borders between two, cover or not.
 */
async function compared(renderer, bare) {
  const frame = await renderer.readFrame();
  const expected = renderer.renderReference();
  const [shown, truth] = [frame.rgba, expected.rgba];
  const planes = equal(frame.semanticIds, expected.semanticIds)
    && equal(frame.depth, expected.depth)
    && equal(frame.coverage, expected.coverage);
  const farAt = new Set();
  let [own, most] = [0, 0];
  for (let index = 0; index < shown.length; index += 4) {
    let off = 0;
    for (let channel = 0; channel < 4; channel += 1) {
      off = Math.max(off, Math.abs(shown[index + channel] - truth[index + channel]));
    }
    if (off > 1) {
      farAt.add(index);
    }
    if (!bare?.farAt.has(index)) {
      own += off > 1 ? 1 : 0;
      most = Math.max(most, off);
    }
  }
  return { planes, far: farAt.size, own, most, farAt, rgba: shown };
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
  const show = async (name, submit, bare) => {
    submit();
    const found = await compared(renderer, bare);
    const { planes, far, own, most } = found;
    pictures[name] = { planes, far, own, most, beside: bare !== undefined };
    return found;
  };
  const village = (zoom, night, relief, amounts) => () =>
    renderer.submitVillageForTest(8.5, 6.5, zoom, night, relief, new Uint8Array(amounts));
  const none = await show('none', village(1, false, false, []));
  const lies = {};
  for (const zoom of [1, 1.5, 2, 3]) {
    const bare = await show(`bare at ${zoom}`, village(zoom, zoom === 2, false, BARE));
    for (const [name, amounts] of Object.entries({ thin: THIN, closed: CLOSED })) {
      const found = await show(`${name} at ${zoom}`, village(zoom, zoom === 2, false, amounts), bare);
      lies[`${name} at ${zoom}`] = changed(found.rgba, bare.rgba);
    }
    if (zoom === 1) {
      lies.bare = changed(bare.rgba, none.rgba);
    }
  }
  const beside = async (name, zoom, relief) => {
    const bare = await show(`${name}, bare`, village(zoom, true, relief, BARE));
    await show(name, village(zoom, true, relief, THIN), bare);
  };
  await beside('relief', 2, true);
  const smooth = renderer.setSmoothEdges(true);
  await beside('smooth', 1.5, false);
  await beside('smooth relief', 1.5, true);
  renderer.setSmoothEdges(false);
  // WebGL2 must not take any of these for a cube map or for no array at all.
  for (const [across, down, layers] of [[1, 1, 1], [1, 1, 6], [3, 3, 6], [3, 3, 12], [5, 2, 6], [4, 4, 256]]) {
    for (const layer of [0, layers - 1]) {
      await show(`land ${across} ${down} ${layers} ${layer}`, () =>
        renderer.submitLandForTest(across, down, layers, layer), { farAt: new Set() });
    }
  }
  // More rows of one art than their sheet has room for, so that it grows.
  for (const count of [20, 264]) {
    await show(`${count} frames`, () => renderer.submitFramesForTest(count), { farAt: new Set() });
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
  return { ...result, again: changed(before.rgba, after.rgba) };
}

window.coverResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
