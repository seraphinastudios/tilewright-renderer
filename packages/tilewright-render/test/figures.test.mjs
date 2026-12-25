// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Composed textures: what the wrapper sends and refuses, against a fake
// binding, and what browsers make of a figure with both backends.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TilewrightError, TilewrightRenderer } from '../dist/index.js';
import { launch } from './browser.mjs';
import { serve } from './server.mjs';

const texture = (id) => ({ id, revision: 1, width: 4, height: 2, digest: 'ab'.repeat(32) });
const calls = [];
const renderer = new TilewrightRenderer(
  {
    backend: 'webgl2',
    adapter: 'fake',
    maximumTextureSide: 64,
    composeTexture(...values) {
      calls.push(values);
      return 'cd'.repeat(32);
    },
  },
  'figures',
  8,
  8,
);
/** The words of the last figure sent, from `start`. */
const sent = (start, end) =>
  Array.from(new Uint32Array(calls.at(-1)[2].buffer).subarray(start, end));

test('one layer dyes a whole picture', () => {
  const made = renderer.composeTexture({
    id: 5,
    layers: [{ texture: texture(1), guide: texture(2), dyes: [{ color: 0xaa2024 }] }],
  });
  assert.deepEqual(made, { id: 5, revision: 1, width: 4, height: 2, digest: 'cd'.repeat(32) });
  assert.ok(Object.isFrozen(made));
  assert.deepEqual(calls.at(-1).slice(0, 2), [5, 1]);
  assert.equal(calls.at(-1)[2].byteLength, 51 * 4);
  assert.deepEqual(sent(0, 7), [4, 2, 1, 1, 0, 1, 0]);
  assert.deepEqual(sent(22, 24), [2, 0]);
  assert.deepEqual(sent(39), [1, 0, 0x01aa_2024, 0, 0, 0, 0, 0, 4, 2, 0, 0]);
});

test('layers send their lift, dyes and parts', () => {
  const part = { source: [1, 0], size: [2, 2], at: [3, 1] };
  const made = renderer.composeTexture({
    id: 5,
    revision: 3,
    frame: [6, 5],
    outline: 0,
    layers: [
      { texture: texture(1), parts: [part, null] },
      {
        texture: texture(2),
        lift: -2,
        dyes: [null, { color: 1, material: 'leather' }, undefined, { color: 2, material: 'metal' }],
        parts: [null, { source: [0, 0], size: [1, 1] }],
      },
    ],
  });
  assert.deepEqual([made.revision, made.width, made.height], [3, 12, 5]);
  assert.deepEqual(sent(0, 5), [6, 5, 2, 2, 0x0100_0000]);
  assert.deepEqual(sent(39, 57), [0, 0, 0, 0, 0, 0, 1, 0, 2, 2, 3, 1, 0, 0, 0, 0, 0, 0]);
  assert.deepEqual(sent(91), [
    0, 0xffff_fffe, 0, 0x0200_0001, 0, 0x0300_0002, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0,
  ]);
});

test('invalid figures are refused before they are sent', () => {
  const layer = { texture: texture(1) };
  const count = calls.length;
  for (const [code, figure] of [
    ['invalid-texture', { id: 0 }],
    ['invalid-texture', { revision: 0.5 }],
    ['invalid-figure', { layers: [] }],
    ['limit-exceeded', { layers: Array(25).fill(layer) }],
    ['invalid-argument', { frame: [0, 1] }],
    ['limit-exceeded', { frame: [65, 1] }],
    ['invalid-figure', { layers: [{ ...layer, parts: [] }] }],
    ['invalid-figure', { layers: [layer, { ...layer, parts: [null, null] }] }],
    ['invalid-argument', { outline: 0x0100_0000 }],
    ['invalid-argument', { layers: [{ ...layer, lift: 256 }] }],
    ['invalid-argument', { layers: [{ ...layer, dyes: [{ color: -1 }] }] }],
    ['invalid-argument', { layers: [{ ...layer, dyes: [{ color: 1, material: 'toString' }] }] }],
    ['invalid-argument', { layers: [{ ...layer, dyes: Array(5).fill(null) }] }],
    ['invalid-argument', { layers: [{ ...layer, parts: [{ source: [0, 0], size: [0, 1] }] }] }],
    ['invalid-argument', { layers: [{ ...layer, parts: [{ source: [-1, 0], size: [1, 1] }] }] }],
  ]) {
    assert.throws(
      () => renderer.composeTexture({ id: 5, layers: [layer], ...figure }),
      (error) => error instanceof TilewrightError && error.code === code,
      JSON.stringify(figure),
    );
  }
  assert.equal(calls.length, count);
});

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} makes and draws a figure`, { timeout: 120_000 }, async (context) => {
    const site = await serve();
    let browser;
    try {
      browser = await launch();
      const page = await browser.newPage();
      await page.goto(`${site.base}/test/figures.html?backend=${backend}`);
      const result = await page.evaluate(() => window.figuresResult);
      if (
        result.unavailable &&
        backend === 'webgpu' &&
        process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0'
      ) {
        context.skip(`no WebGPU adapter: ${result.error}`);
        return;
      }
      assert.equal(result.error, undefined, `${result.error}\n${result.stack}`);
      assert.equal(result.backend, backend);
      // The digest that `every_machine_makes_the_same_bytes` pins natively.
      const digest = 'f652eceb19fe7f14a1b46e94637467932b796c2084eb1ca67bffe3cfbd0fa5a3';
      assert.deepEqual(result.composed, { id: 30, revision: 1, width: 40, height: 18, digest });
      assert.equal(result.again, digest);
      assert.ok(result.rgbaDifference <= 1, `differs by ${result.rgbaDifference}`);
      assert.ok(result.semanticEqual && result.picked);
      assert.ok(result.guideExact, 'the guide sheet was colour corrected');
      assert.ok(result.correctedDiffers, 'the test guide no longer shows colour correction');
      assert.deepEqual(result.codes, {
        conflict: 'invalid-texture',
        outside: 'invalid-figure',
        colorAsGuide: 'invalid-figure',
        gone: 'unknown-texture',
      });
    } finally {
      await browser?.close();
      site.server.close();
    }
  });
}
