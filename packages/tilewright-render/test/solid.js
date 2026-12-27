// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the test of solid worlds: many scenes beside the CPU reference, and
// what a change of one sends to the card. The page shows what it finds, so that it can
// be opened on a phone too. Query parameters: backend, and share, a divisor for the
// number of pictures. test/smoke.test.mjs asserts on `window.solidResult`.

import init, * as bindings from '../wasm/full/tilewright_render_web.js';
import { canvasPixels } from './compare.js';

const query = new URLSearchParams(location.search);
const show = (line) => {
  document.querySelector('#found').textContent += `${line}\n`;
};

/** How many bits of a pixel's sides the card keeps, or null where nobody tells. */
function subpixelBits(backend) {
  if (backend !== 'webgl2') {
    return null;
  }
  const context = document.createElement('canvas').getContext('webgl2');
  const bits = context.getParameter(context.SUBPIXEL_BITS);
  context.getExtension('WEBGL_lose_context')?.loseContext();
  return bits;
}

/** Pixels whose colours differ. */
function different(one, other) {
  let count = 0;
  for (let index = 0; index < one.length; index += 4) {
    count += [0, 1, 2].some((channel) => one[index + channel] !== other[index + channel]) ? 1 : 0;
  }
  return count;
}

async function run() {
  if (typeof bindings.WebRenderer.prototype.compareSolidForTest !== 'function') {
    return { hooks: false };
  }
  await init();
  const backend = query.get('backend') ?? 'webgl2';
  const create = async () => {
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [240, 160];
    const renderer = await bindings.WebRenderer.create(canvas, canvas.width, canvas.height, backend, undefined);
    return { canvas, renderer };
  };
  let made;
  try {
    made = await create();
  } catch (error) {
    return { hooks: true, unavailable: true, error: String(error) };
  }
  const { canvas, renderer } = made;
  const bits = subpixelBits(backend);
  show(`${renderer.backend}, ${renderer.adapter}, bits of a pixel's sides: ${bits ?? 'not told'}`);
  const draw = (people, step, turn) => {
    const [bytes, poses] = renderer.showStreetForTest(people, step, turn, false);
    return { bytes, poses };
  };
  const sent = {
    all: draw(20, 0, 0),
    rest: draw(20, 0, 0),
    camera: draw(20, 0, 9_000),
    people: draw(20, 1, 9_000),
  };
  for (let step = 2; step < 64; step += 1) {
    draw(20, step, 9_000);
  }
  sent.again = draw(20, 64, 9_000);
  const shown = canvasPixels(canvas);
  const read = await renderer.readStreetForTest(20, 64, 9_000, false);
  const presented = different(shown, read);
  renderer.showStreetForTest(20, 64, 9_000, true);
  const finished = canvasPixels(canvas);
  const finishedRead = await renderer.readStreetForTest(20, 64, 9_000, true);
  const finish = { presented: different(finished, finishedRead), changed: different(finished, shown) };
  const found = {};
  const share = Number(query.get('share') ?? 1);
  // The two of `pictures` and `models` are for each of the ten cases.
  for (const [kind, count] of [['crisp', 200], ['between', 40], ['calm', 200], ['chance', 200], ['pictures', 24], ['models', 24]]) {
    const [near, near4, worst, text] = await renderer.compareSolidForTest(kind, Math.ceil(count / share));
    // Scenes made by chance have surfaces seen from their edge.
    const limited = near4 && (kind === 'chance' || worst <= 6);
    found[kind] = { near, near4: limited, text };
    show(`${kind}: ${near ? 'good' : limited ? 'good for 4 bits' : 'BAD'}: ${text}`);
  }
  renderer.destroy();
  // Everything was on that card; the next one gets it again.
  const next = await create();
  const afterLoss = different(read, await next.renderer.readStreetForTest(20, 64, 9_000, false));
  next.renderer.destroy();
  const result = { hooks: true, backend: renderer.backend, adapter: renderer.adapter, bits, found, sent, presented, finish, afterLoss };
  show(`shown and read back differ at ${presented} pixels, after a loss at ${afterLoss}`);
  return result;
}

window.solidResult = run().catch((error) => {
  show(String(error));
  return { error: String(error), stack: error?.stack };
});
