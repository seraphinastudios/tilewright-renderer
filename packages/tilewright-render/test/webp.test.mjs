// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Sheets as WebP without loss.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { decodeSheet } from '../dist/index.js';
import { KEPT, badFiles, goodFiles, kept, resultOf, texelsOf } from './webp-files.mjs';
import { Bits, chance, fileOf, part, webpOf } from './webp.mjs';

test('a WebP gives exactly the texels it was made from', async () => {
  for (const { name, width, height, rgba, file } of goodFiles()) {
    const made = await decodeSheet(file);
    assert.deepEqual(made, { width, height, rgba }, name);
  }
});

test('any mix of what the format can do gives the same texels', async () => {
  for (let seed = 0; seed < 300; seed += 1) {
    const random = chance(seed);
    const [width, height] = [1 + random(40), 1 + random(30)];
    const colors = [undefined, 2, 4, 16, 256][random(5)];
    const rgba = texelsOf(width, height, colors, seed);
    const changes = ['guess', 'cross', 'green']
      .map((change) => [random(1_000), change])
      .sort(([a], [b]) => a - b)
      .map(([, change]) => change)
      .slice(random(4));
    const picture = {
      width,
      height,
      rgba,
      seed,
      changes: colors && random(2) === 0 ? ['index', ...changes] : changes,
      cacheBits: random(3) === 0 ? 0 : 1 + random(11),
      blockBits: random(2) === 0 ? 0 : 2 + random(4),
      uses: random(2) === 0,
    };
    assert.deepEqual(await decodeSheet(webpOf(picture)), { width, height, rgba }, `seed ${seed}`);
  }
});

test('a WebP is told by its first bytes, wherever they lie', async () => {
  const [width, height] = [6, 5];
  const rgba = texelsOf(width, height, undefined, 5);
  const file = webpOf({ width, height, rgba });
  const larger = new Uint8Array([0, 0, 0, ...file, 1, 2]);
  assert.deepEqual(await decodeSheet(larger.subarray(3)), { width, height, rgba });
  assert.deepEqual(await decodeSheet(file.buffer), { width, height, rgba });
  for (const start of ['RIFF', 'RIFF\0\0\0\0WAVE']) {
    await assert.rejects(decodeSheet(new Uint8Array(Buffer.from(start))), { code: 'invalid-figure' });
  }
});

test('the kept files are the ones made here, and give what they gave', async () => {
  assert.deepEqual(await kept(), JSON.parse(readFileSync(KEPT, 'utf8')));
});

test('a bad file gives an error of a known kind, or a picture', async () => {
  const results = new Map();
  for (const { name, file } of badFiles()) {
    const result = await resultOf(file);
    assert.match(result, /^(invalid-figure|limit-exceeded|[0-9a-f]{64})$/, name);
    results.set(name, result);
  }
  for (const [name, result] of results) {
    if (/^too |^file \d without/.test(name)) {
      assert.equal(result, name.startsWith('too ') ? 'limit-exceeded' : 'invalid-figure', name);
    } else if (!/ turned$| without its end/.test(name)) {
      assert.equal(result, 'invalid-figure', name);
    }
  }
  const message = async (name) => {
    const { file } = badFiles().find((bad) => bad.name === name);
    return decodeSheet(file).then(() => '', (error) => error.message);
  };
  assert.match(await message('a picture with loss'), /without loss/);
  assert.match(await message('an animation'), /animated/);
});

test('codes that need too much room are refused', async () => {
  // Valid, in half a megabyte: 16,384 groups of five codes, whose tables would take
  // over 100 MB.
  const [side, groups] = [512, 16_384];
  const bits = new Bits();
  bits.put(0x2f, 8);
  bits.put(side - 1, 14);
  bits.put(side - 1, 14);
  // No changes, no cache, groups for blocks of 4 × 4.
  bits.put(1, 6);
  bits.put(1, 1);
  bits.put(0, 3);
  // Their numbers: 256 values of 8 bits each for red and green.
  bits.put(0, 1);
  const order = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
  const code = (lengthOf, more) => {
    bits.put(0, 1);
    bits.put(15, 4);
    order.forEach((value) => bits.put(lengthOf(value), 3));
    more();
  };
  const upTurned = (value, count) => {
    for (let bit = count - 1; bit >= 0; bit -= 1) {
      bits.put(value >> bit, 1);
    }
  };
  for (const zeros of [24, 0]) {
    code(
      (value) => Number(value === 8 || value === 18),
      () => {
        bits.put(0, 1);
        bits.put(0, 256);
        if (zeros > 0) {
          bits.put(1, 1);
          bits.put(zeros - 11, 7);
        }
      },
    );
  }
  for (const value of [0, 255, 0]) {
    bits.put(0b101, 3);
    bits.put(value, 8);
  }
  for (let group = 0; group < groups; group += 1) {
    upTurned(group & 255, 8);
    upTurned(group >> 8, 8);
  }
  for (let table = 0; table < groups * 5; table += 1) {
    // Codes of 1 to 15 bits, and one more of 15.
    code(
      (value) => (value < 16 ? 4 : 0),
      () => {
        bits.put(1, 1);
        bits.put(1, 3);
        bits.put(14, 4);
        for (let length = 1; length <= 16; length += 1) {
          upTurned(Math.min(length, 15), 4);
        }
      },
    );
  }
  bits.put(0, 32);
  await assert.rejects(decodeSheet(fileOf([part('VP8L', bits.bytes)])), {
    code: 'limit-exceeded',
    message: /too many codes/,
  });
});

test('the page gets turns while many sheets are decoded', async () => {
  const side = 256;
  const rgba = new Uint8Array(side * side * 4).map((_, at) => (at * 7) >> (at & 3));
  const file = webpOf({ width: side, height: side, rgba, changes: ['guess', 'green'] });
  let turns = 0;
  let going = true;
  const others = () => {
    turns += 1;
    if (going) {
      setImmediate(others);
    }
  };
  await decodeSheet(file);
  setImmediate(others);
  const start = performance.now();
  const sheets = await Promise.all(Array.from({ length: 40 }, () => decodeSheet(file)));
  const took = performance.now() - start;
  going = false;
  assert.ok(sheets.every((sheet) => Buffer.compare(sheet.rgba, rgba) === 0));
  // A turn about every 4 ms; a slow machine may take longer for a piece.
  assert.ok(turns >= Math.min(20, took / 40), `${turns} turns in ${took} ms`);
});
