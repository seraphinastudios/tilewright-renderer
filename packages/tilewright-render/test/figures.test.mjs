// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Composed textures: what the wrapper sends and refuses, against a fake
// binding, and what browsers make of a figure with both backends.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { crc32 } from 'node:zlib';
import { TilewrightError, TilewrightRenderer, decodeGuide } from '../dist/index.js';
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
  assert.equal(calls.at(-1)[2].byteLength, 52 * 4);
  assert.deepEqual(sent(0, 7), [4, 2, 1, 1, 0, 1, 0]);
  assert.deepEqual(sent(22, 24), [2, 0]);
  assert.deepEqual(sent(39), [1, 0, 0x01aa_2024, 0, 0, 0, 128, 0, 0, 4, 2, 0, 0]);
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
        dyes: [
          null,
          { color: 1, material: 'leather', level: 62 },
          undefined,
          { color: 2, material: 'metal', level: 255 },
        ],
        parts: [null, { source: [0, 0], size: [1, 1] }],
      },
    ],
  });
  assert.deepEqual([made.revision, made.width, made.height], [3, 12, 5]);
  assert.deepEqual(sent(0, 5), [6, 5, 2, 2, 0x0100_0000]);
  assert.deepEqual(sent(39, 58), [0, 0, 0, 0, 0, 0, 0, 1, 0, 2, 2, 3, 1, 0, 0, 0, 0, 0, 0]);
  assert.deepEqual(sent(92), [
    0, 0xffff_fffe, 0, 0x0200_0001, 0, 0x0300_0002, 0xff00_3e00, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 0,
  ]);
});

test('an outline is one colour or a shade', () => {
  const figure = { id: 5, layers: [{ texture: texture(1) }] };
  for (const [outline, word] of [
    [undefined, 0],
    [0x100c14, 0x0110_0c14],
    [{ shade: 165 }, 0x0200_00a5],
  ]) {
    renderer.composeTexture({ ...figure, outline });
    assert.deepEqual(sent(4, 5), [word]);
  }
});

test('invalid figures are refused before they are sent', () => {
  const layer = { texture: texture(1) };
  const count = calls.length;
  for (const [code, figure] of [
    ['invalid-texture', { id: 0 }],
    ['invalid-texture', { revision: 0.5 }],
    ['invalid-figure', { layers: [] }],
    ['limit-exceeded', { layers: Array(33).fill(layer) }],
    ['invalid-argument', { frame: [0, 1] }],
    ['limit-exceeded', { frame: [65, 1] }],
    ['invalid-figure', { layers: [{ ...layer, parts: [] }] }],
    ['invalid-figure', { layers: [layer, { ...layer, parts: [null, null] }] }],
    ['invalid-argument', { outline: 0x0100_0000 }],
    ['invalid-argument', { outline: 'shade' }],
    ['invalid-argument', { outline: { shade: 0 } }],
    ['invalid-argument', { outline: { shade: 256 } }],
    ['invalid-argument', { outline: { shade: 0.5 } }],
    ['invalid-argument', { layers: [{ ...layer, dyes: [{ color: 1, level: 0 }] }] }],
    ['invalid-argument', { layers: [{ ...layer, dyes: [{ color: 1, level: 256 }] }] }],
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

test('a guide sheet is decoded from what its pixels need', async (context) => {
  const chunk = (type, ...data) => {
    const body = Buffer.from([...Buffer.from(type), ...data]);
    const checksum = Buffer.alloc(4);
    checksum.writeUInt32BE(crc32(body));
    return [0, 0, 0, data.length, ...body, ...checksum];
  };
  const start = [137, 80, 78, 71, 13, 10, 26, 10];
  const colors = ['iCCP', 'gAMA', 'cHRM', 'cICP', 'sRGB', 'tEXt'].flatMap((type) => chunk(type, 7));
  const pixels = [chunk('PLTE', 5, 5, 5), chunk('tRNS', 9), chunk('IDAT', 8), chunk('IEND')].flat();
  const decoded = [];
  const before = globalThis.createImageBitmap;
  context.after(() => {
    globalThis.createImageBitmap = before;
  });
  globalThis.createImageBitmap = async (blob, options) => {
    decoded.push(options, [...new Uint8Array(await blob.arrayBuffer())]);
    return 'image';
  };
  const png = new Uint8Array([...start, ...colors, ...pixels, 1, 2]);
  assert.equal(await decodeGuide(png), 'image');
  // A part of a larger buffer will do as well.
  const shifted = new Uint8Array([0, 0, 0, ...png]);
  assert.equal(await decodeGuide(shifted.subarray(3)), 'image');
  assert.equal(await decodeGuide(png.buffer), 'image');
  const options = { colorSpaceConversion: 'none', premultiplyAlpha: 'none' };
  const plain = [...start, ...pixels];
  assert.deepEqual(decoded, [options, plain, options, plain, options, plain]);

  const refused = (bytes) =>
    assert.rejects(decodeGuide(new Uint8Array(bytes)), { code: 'invalid-figure' });
  await refused([]);
  await refused([71, 73, 70, 56, 57, 97, 0, 0, 0, 0]);
  await refused(start);
  await refused([...start, ...colors]);
  // One wrong bit anywhere, also in what is left out.
  const damaged = (type, offset) => {
    const bytes = Buffer.from(png);
    bytes[bytes.indexOf(type) + offset] ^= 1;
    return bytes;
  };
  for (const type of ['iCCP', 'PLTE', 'tRNS', 'IDAT']) {
    await refused(damaged(type, 4));
    await refused(damaged(type, -1));
  }
  await refused(damaged('IEND', 7));
  // A name turned into that of an optional chunk, which would be left out.
  const renamed = Buffer.from(png);
  renamed[renamed.indexOf('IDAT')] ^= 32;
  await refused(renamed);
  await refused([...start, 255, 255, 255, 255, ...Buffer.from('IDAT'), 0, 0, 0, 0]);
  globalThis.createImageBitmap = async () => {
    throw new Error('broken');
  };
  await assert.rejects(decodeGuide(png), { code: 'resource' });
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
      // The digests that `every_machine_makes_the_same_bytes` pins natively.
      const digest = '9de23986ddf67b016fdefef7756558088312bc7136a0ef13ef956b6d3f1b02db';
      assert.deepEqual(result.composed, { id: 30, revision: 1, width: 40, height: 18, digest });
      assert.equal(result.again, digest);
      const shaded = '9cfdc550a1f052f31dc3edbbb89e3514e8d3c5baa833e43755e9d62732a597fc';
      assert.equal(result.shaded, shaded);
      const unlined = '54db2cec9870752946236cfbed1b1968e2727fd5250f2e844638ee04179a1c0c';
      assert.equal(result.unlined, unlined);
      assert.ok(result.rgbaDifference <= 1, `differs by ${result.rgbaDifference}`);
      assert.ok(result.semanticEqual && result.picked);
      // An ordinary decode has to change the values, or this shows nothing.
      const guide = { exact: true, ordinary: false };
      assert.deepEqual(result.guides, { gamma: guide, profile: guide });
      assert.deepEqual(result.codes, {
        damaged: 'invalid-figure',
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
