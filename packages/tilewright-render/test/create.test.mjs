// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Which backends createRenderer tries, in which order and on which canvas.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TilewrightError, TilewrightRenderer, createRenderer } from '../dist/index.js';

/** A browser where the backends in `broken` fail with the given errors. */
function browser(t, broken = {}, adapter = {}) {
  const tried = [];
  t.mock.method(TilewrightRenderer, 'create', async (canvas, options) => {
    tried.push([options.backend, canvas]);
    if (broken[options.backend]) {
      throw broken[options.backend];
    }
    return { backend: options.backend, options };
  });
  const before = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', {
    configurable: true,
    value: { gpu: { requestAdapter: async () => adapter } },
  });
  t.after(() => {
    if (before) {
      Object.defineProperty(globalThis, 'navigator', before);
    } else {
      delete globalThis.navigator;
    }
  });
  let made = 0;
  return { tried, canvas: () => ({ number: (made += 1) }), made: () => made };
}

const lost = (message, code = 'device-lost') => new TilewrightError(code, message);

test('the first backend that works is used', async (t) => {
  const { tried, canvas } = browser(t);
  const made = await createRenderer(canvas, {
    width: 5,
    height: 6,
    wasm: { full: 'x' },
    maximumRasterSamples: 7,
    smoothEdges: true,
  });
  assert.equal(made.renderer.backend, 'webgpu');
  assert.deepEqual(made.renderer.options, {
    backend: 'webgpu',
    width: 5,
    height: 6,
    wasm: { full: 'x' },
    maximumRasterSamples: 7,
    smoothEdges: true,
  });
  assert.deepEqual([made.canvas.number, made.failures], [1, []]);
  assert.equal((await createRenderer(canvas, { backends: ['webgl2', 'webgpu'] })).renderer.backend, 'webgl2');
  assert.deepEqual(tried.map(([backend]) => backend), ['webgpu', 'webgl2']);
});

test('the next backend gets a new canvas, and the reason of the first is told', async (t) => {
  const error = lost('gone');
  const { tried, canvas } = browser(t, { webgpu: error });
  const made = await createRenderer(canvas);
  assert.equal(made.renderer.backend, 'webgl2');
  assert.deepEqual(tried.map(([backend, { number }]) => [backend, number]), [['webgpu', 1], ['webgl2', 2]]);
  assert.equal(made.canvas, tried[1][1]);
  assert.deepEqual(made.failures, [{ backend: 'webgpu', error }]);
});

test('a limit that is not a whole number in range is refused before anything is loaded', async () => {
  const canvas = { width: 1, height: 1 };
  for (const maximumRasterSamples of [0, -1, 1.5, 2 ** 32 + 1, NaN, Infinity, '5', null, 5n]) {
    await assert.rejects(TilewrightRenderer.create(canvas, { backend: 'webgl2', maximumRasterSamples }), {
      code: 'invalid-argument',
      message: /maximumRasterSamples/,
    });
  }
});

test('WebGPU without an adapter is passed over before anything is loaded', async (t) => {
  const { tried, canvas, made } = browser(t, {}, null);
  const { renderer, failures } = await createRenderer(canvas);
  assert.equal(renderer.backend, 'webgl2');
  assert.deepEqual([tried.length, made()], [1, 1]);
  assert.deepEqual(failures.map(({ backend, error }) => [backend, error.code]), [['webgpu', 'backend-unavailable']]);
});

test('without any that works, the first one gives the code and all give their reasons', async (t) => {
  const { canvas } = browser(t, { webgpu: lost('gone'), webgl2: new Error('backend-unavailable: none here') });
  await assert.rejects(createRenderer(canvas), (error) => {
    assert.ok(error instanceof TilewrightError);
    assert.equal(error.code, 'device-lost');
    assert.equal(error.message, 'no backend works: webgpu: gone; webgl2: none here');
    assert.deepEqual(error.cause.errors.map(({ code }) => code), ['device-lost', 'backend-unavailable']);
    return true;
  });
  await assert.rejects(createRenderer(canvas, { backends: ['webgl2'] }), { code: 'backend-unavailable' });
});

test("the caller's mistakes are not tried on another backend", async (t) => {
  const { tried, canvas } = browser(t, { webgpu: lost('width', 'invalid-argument') });
  await assert.rejects(createRenderer(canvas), { code: 'invalid-argument', message: 'width' });
  assert.equal(tried.length, 1);
  for (const backends of [[], ['webgl2', 'webgl2'], ['webgl']]) {
    await assert.rejects(createRenderer(canvas, { backends }), { code: 'invalid-argument' });
  }
  assert.equal(tried.length, 1);
});

test('a canvas is not used twice, and what making one throws is passed on', async (t) => {
  browser(t, { webgpu: lost('gone') });
  const only = {};
  await assert.rejects(createRenderer(() => only), { code: 'invalid-argument', message: /new canvas/ });
  const error = new Error('no document');
  await assert.rejects(
    createRenderer(() => {
      throw error;
    }),
    error,
  );
});
