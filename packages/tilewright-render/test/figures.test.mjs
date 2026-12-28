// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Composed textures: what the wrapper sends and refuses, against a fake
// binding, and what browsers make of a figure with both backends.

import assert from 'node:assert/strict';
import { randomBytes } from 'node:crypto';
import { test } from 'node:test';
import { deflateSync } from 'node:zlib';
import { TilewrightError, TilewrightRenderer, decodeSheet } from '../dist/index.js';
import { launch } from './browser.mjs';
import { START, chunk, pngOf } from './png.mjs';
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

/** Eight-bit samples in which every filter has something to predict. */
const samples = (count) => Uint8Array.from({ length: count }, (_, at) => (at * at * 7 + at * 30) & 255);

test('a sheet is decoded to exactly the numbers in its file', async () => {
  const [width, height] = [13, 11];
  const count = width * height;
  const texels = (texel) => Uint8Array.from({ length: count * 4 }, (_, at) => texel(at >> 2)[at & 3]);
  const [grey, two, three, four] = [1, 2, 3, 4].map((channels) => samples(count * channels));
  const palette = samples(17 * 3);
  const entry = (value) => [...palette.subarray(value * 3, value * 3 + 3), [9, 200][value] ?? 255];
  const cases = [
    // Also the colour of clear and faint texels.
    [{ type: 6, data: four }, four],
    [{ type: 2, data: three }, texels((at) => [...three.subarray(at * 3, at * 3 + 3), 255])],
    [
      { type: 2, data: three, clear: [0, three[3], 0, three[4], 0, three[5]] },
      texels((at) => {
        const color = three.subarray(at * 3, at * 3 + 3);
        return [...color, color.every((value, c) => value === three[3 + c]) ? 0 : 255];
      }),
    ],
    [{ type: 4, data: two }, texels((at) => [two[at * 2], two[at * 2], two[at * 2], two[at * 2 + 1]])],
    [{ type: 0, data: grey }, texels((at) => [grey[at], grey[at], grey[at], 255])],
    [
      { type: 0, data: grey, clear: [0, grey[5]] },
      texels((at) => [grey[at], grey[at], grey[at], grey[at] === grey[5] ? 0 : 255]),
    ],
    [
      { type: 3, data: grey.map((value) => value % 17), palette, clear: [9, 200] },
      texels((at) => entry(grey[at] % 17)),
    ],
  ];
  for (const depth of [1, 2, 4]) {
    const most = 2 ** depth - 1;
    const values = grey.map((value) => value & most);
    cases.push(
      [
        { type: 3, depth, data: values, palette: palette.subarray(0, (most + 1) * 3), clear: [9, 200] },
        texels((at) => entry(values[at])),
      ],
      [
        { type: 0, depth, data: values },
        texels((at) => [...Array(3).fill((values[at] * 255) / most), 255]),
      ],
    );
  }
  for (const [picture, rgba] of cases) {
    for (const filter of [0, 1, 2, 3, 4, (y) => y % 5]) {
      const made = await decodeSheet(pngOf({ width, height, filter, ...picture }));
      assert.deepEqual(made, { width, height, rgba }, `type ${picture.type}, ${picture.depth ?? 8} bits, filter ${filter}`);
    }
  }
});

test('a sheet needs nothing but its pixels, and those whole', async () => {
  const [width, height] = [5, 3];
  const data = samples(width * height * 4);
  const extras = ['iCCP', 'gAMA', 'cHRM', 'cICP', 'sRGB', 'tEXt'].map((type) => chunk(type, [7]));
  const png = pngOf({ width, height, type: 6, data, extras });
  const expected = { width, height, rgba: data };
  // A part of a larger buffer will do as well, and what follows the end.
  const larger = new Uint8Array([0, 0, 0, ...png, 1, 2]);
  assert.deepEqual(await decodeSheet(larger.subarray(3)), expected);
  assert.deepEqual(await decodeSheet(png.buffer), expected);
  // Pixel data in several chunks.
  const split = pngOf({ width, height, type: 6, data, pieces: 4 });
  assert.deepEqual(await decodeSheet(split), expected);

  const refused = (bytes, code = 'invalid-figure') =>
    assert.rejects(decodeSheet(new Uint8Array(bytes)), { code });
  await refused([]);
  await refused([71, 73, 70, 56, 57, 97, 0, 0, 0, 0]);
  await refused(START);
  await refused([...START, ...chunk('IEND', [])]);
  await refused(png.subarray(0, -12));
  // One wrong bit anywhere, also in what is left out.
  const damaged = (type, offset) => {
    const bytes = Buffer.from(png);
    bytes[bytes.indexOf(type) + offset] ^= 1;
    return bytes;
  };
  for (const type of ['iCCP', 'IHDR', 'IDAT']) {
    await refused(damaged(type, 4));
    await refused(damaged(type, -1));
  }
  await refused(damaged('IEND', 7));
  // A name turned into that of an optional chunk, which would be left out.
  const renamed = Buffer.from(png);
  renamed[renamed.indexOf('IDAT')] ^= 32;
  await refused(renamed);
  await refused([...START, 255, 255, 255, 255, ...Buffer.from('IDAT'), 0, 0, 0, 0]);

  // Right checksums do not help a badly written file.
  const written = (change) => refused(pngOf({ width, height, type: 6, data, ...change }));
  await written({ extras: [chunk('ABCD', [])] });
  await written({ filter: 5 });
  await written({ data: samples(width * height * 4 - width * 4) });
  await written({ data: samples(width * height * 4 + width * 4) });
  await written({ stream: Buffer.from([1, 2, 3, 4]) });
  await written({ pieces: 0 });
  await written({ interlace: 1 });
  await written({ depth: 16 });
  await written({ depth: 4 });
  await written({ type: 5 });
  await written({ type: 3 });
  await written({ type: 3, data: samples(15).map((value) => value & 1), palette: [1, 2, 3] });
  // A palette of broken entries, even if none of them is used.
  for (const length of [1, 2, 4, 5, 7]) {
    await written({ type: 3, data: new Uint8Array(15), palette: samples(length) });
  }
  await refused(pngOf({ width: 0, height: 1, type: 6, data: [] }));
  await refused(pngOf({ width: 1, height: 0, type: 6, data: [] }));
  // Nothing is inflated of a picture that is too large.
  await refused(pngOf({ width: 8_193, height: 1, type: 6, data: [] }), 'limit-exceeded');
  await refused(pngOf({ width: 4_096, height: 4_096, type: 6, data: [] }), 'limit-exceeded');
});

test('a sheet that holds more than it says is given up early', async (context) => {
  const [given, taken] = [[], []];
  const counting = (counts) =>
    new TransformStream({
      transform(piece, controller) {
        counts.push(piece.length);
        controller.enqueue(piece);
      },
    });
  const Whole = globalThis.DecompressionStream;
  globalThis.DecompressionStream = class {
    constructor(format) {
      const count = counting(given);
      this.writable = count.writable;
      this.readable = count.readable.pipeThrough(new Whole(format)).pipeThrough(counting(taken));
    }
  };
  context.after(() => {
    globalThis.DecompressionStream = Whole;
  });
  const stream = deflateSync(randomBytes(4_000_000));
  const png = pngOf({ width: 16, height: 16, type: 6, data: [], stream });
  await assert.rejects(decodeSheet(png), { code: 'invalid-figure', message: /more than its pixels/ });
  assert.ok(Math.max(...given) <= 4_096, `${Math.max(...given)} bytes at a time`);
  // How much of the file is read ahead differs, but little of it comes out.
  const all = taken.reduce((sum, length) => sum + length, 0);
  assert.ok(all < 1_000_000, `${all} bytes came out`);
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
      const [unlined, digest, shaded] = [
        '61326c32bdc69a9f770df45b7d6a681b17252eb5888238ed47c3c518e6f692a9',
        '03ffaa08c1d5972dd21bb7310a1554efb6f9fa2163fc9bfe07920358c774c912',
        'b5a834de50eb1fdb6fdb9da9f74fa161ad1e3f9f08627b21bbce41b18630b716',
      ];
      assert.deepEqual(result.composed, { id: 30, revision: 1, width: 40, height: 18, digest });
      assert.equal(result.again, digest);
      assert.equal(result.shaded, shaded);
      assert.equal(result.unlined, unlined);
      // The same figure without a soft texel.
      assert.deepEqual(result.hard, [
        '425f27fdbaac4c1100613404015195282b9ec8e0f4c37358ab4b4f094884ca31',
        '72deb6380ab9947dfbd33f0c0c9e255b29d1deda843a39bd02cc4dc8860ab10c',
        'ad7698a17110c53126513ca6ec61bd56b35733e00d35279e345fb38b31b95e50',
      ]);
      assert.ok(result.rgbaDifference <= 1, `differs by ${result.rgbaDifference}`);
      assert.ok(result.semanticEqual && result.picked);
      // An ordinary decode has to change the values, or this shows nothing.
      const sheet = { exact: true, ordinary: false };
      assert.deepEqual(result.sheets, { gamma: sheet, profile: sheet, soft: sheet });
      assert.ok(result.browsersOwn, 'decodes what the browser wrote');
      assert.deepEqual(result.webps.unlike, []);
      assert.ok(result.webps.files > 100, `only ${result.webps.files} WebP files`);
      // A strip cut to what shows looks as if it were not.
      const { drawn, ...file } = result.file;
      assert.deepEqual(file, { compared: 90, smaller: true, unlike: [] });
      assert.ok(drawn >= 90 * 4, `only ${drawn} people drawn`);
      // Effects find the hand of a figure, and show a picture made for one.
      const { point, plain, before, behind, over } = result.effects;
      const body = [20, 60, 160];
      assert.deepEqual(point, { x: 5.5, y: -10.5, front: true });
      assert.deepEqual([plain.hand, plain.aside], [body, [0, 0, 0]]);
      assert.deepEqual([behind.hand, behind.aside], [body, body]);
      assert.deepEqual(before.aside, body);
      assert.ok(before.hand.every((channel, index) => channel > body[index] + 60), `${before.hand}`);
      // Over everything, whatever its layer.
      assert.deepEqual([over.hand, over.aside], [before.hand, body]);
      for (const { difference } of [plain, before, behind, over]) {
        assert.ok(difference <= 1, `differs by ${difference}`);
      }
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
