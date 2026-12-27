// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the cover harness: the test kit's village by night. Query
// parameters: backend, width, height, zoom and frames. The result is
// `window.benchResult`.

import init, * as bindings from '../wasm/full/tilewright_render_web.js';

const query = new URLSearchParams(location.search);
const number = (name) => Number(query.get(name));
const AMOUNTS = {
  nothing: [],
  'land, but nothing lies': [0, 0, 0, 0],
  thin: [31, 204, 31, 204],
  closed: [230, 255, 230, 255],
  growing: [230, 255, 230, 255],
};

async function run() {
  if (typeof bindings.WebRenderer.prototype.submitVillageForTest !== 'function') {
    throw new Error('the full bundle has no test hooks; build it with TILEWRIGHT_WEB_TEST_HOOKS=1');
  }
  await init();
  const create = () => {
    const canvas = document.createElement('canvas');
    [canvas.width, canvas.height] = [number('width'), number('height')];
    document.body.replaceChildren(canvas);
    return bindings.WebRenderer.create(canvas, canvas.width, canvas.height, query.get('backend'), undefined);
  };
  const renderer = await create();
  const submit = (amounts) =>
    renderer.submitVillageForTest(5, 5, number('zoom'), true, false, new Uint8Array(amounts));
  /** The milliseconds of a frame: the calls of it, and all until the GPU is done. */
  const frame = async () => {
    const started = performance.now();
    renderer.render();
    const drawn = performance.now();
    await renderer.finish();
    return [drawn - started, performance.now() - started];
  };
  // The frames in which a game first gets land, and in which it first snows.
  const first = {};
  submit(AMOUNTS.nothing);
  [, first.world] = await frame();
  [, first['world again']] = await frame();
  submit(AMOUNTS['land, but nothing lies']);
  [, first.land] = await frame();
  [, first['land again']] = await frame();
  renderer.coverAmountsForTest(new Uint8Array(AMOUNTS.thin));
  [, first['first to lie']] = await frame();
  [, first['more of it']] = await frame();
  const samples = {};
  for (const name of Object.keys(AMOUNTS)) {
    samples[name] = { calls: [], frame: [] };
  }
  // In turns, so that whatever else the machine does falls on all of them.
  const TURN = 20;
  for (let done = 0; done < number('frames'); done += TURN) {
    for (const [name, amounts] of Object.entries(AMOUNTS)) {
      submit(amounts);
      for (let index = -4; index < TURN; index += 1) {
        if (name === 'growing') {
          const step = (done + index + 4) % 100;
          renderer.coverAmountsForTest(new Uint8Array([100 + step, 155 + step, 100 + step, 155 + step]));
        }
        const [calls, all] = await frame();
        if (index >= 0) {
          samples[name].calls.push(calls);
          samples[name].frame.push(all);
        }
      }
    }
  }
  const result = { backend: renderer.backend, adapter: renderer.adapter, userAgent: navigator.userAgent, samples, first };
  renderer.destroy();
  return result;
}

window.benchResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
