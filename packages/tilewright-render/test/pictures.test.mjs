// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The outline of a picture, and the check of a PNG before it is decoded.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { MAXIMUM_TEXTURE_SIDE, checkPng, outline } from '../dist/index.js';

/** A picture from rows of alpha: `#` is opaque, `+` half and `.` clear. */
function picture(...rows) {
  const alpha = { '#': 255, '+': 128, '-': 127, '.': 0 };
  return {
    width: rows[0].length,
    height: rows.length,
    rgba: Uint8Array.from([...rows.join('')].flatMap((each) => [9, 9, 9, alpha[each]])),
  };
}
/** An outline as rows, a letter for each colour's red. */
const rows = ({ width, height, rgba }, letters) =>
  Array.from({ length: height }, (_, y) =>
    Array.from({ length: width }, (_, x) => letters[rgba.slice((y * width + x) * 4, (y * width + x) * 4 + 4).join()] ?? '?').join(''),
  );

test('one white line goes around a picture and into its holes', () => {
  const made = outline(picture('###', '#.#', '##+', '..-'));
  assert.deepEqual([made.width, made.height, made.edge], [5, 6, 1]);
  assert.deepEqual(rows(made, { '0,0,0,0': '.', '255,255,255,255': 'w' }), ['.www.', 'w...w', 'w.w.w', 'w...w', '.www.', '.....']);
});

test('lines lie around each other, as wide as they are asked for', () => {
  const lines = [{ color: [1, 0, 0, 1] }, { color: [0, 0, 1, 0.5], width: 2 }];
  const made = outline(picture('#'), { lines });
  assert.equal(made.edge, 3);
  assert.deepEqual(rows(made, { '0,0,0,0': '.', '255,0,0,255': 'r', '0,0,255,128': 'b' }), [
    '...b...',
    '..bbb..',
    '.bbrbb.',
    'bbr.rbb',
    '.bbrbb.',
    '..bbb..',
    '...b...',
  ]);
});

test('what counts as the picture can be chosen; nothing has no outline', () => {
  const drawn = (made) => made.rgba.some((value) => value !== 0);
  assert.equal(drawn(outline(picture('-'))), false);
  assert.equal(drawn(outline(picture('-'), { minimumAlpha: 1 })), true);
  assert.equal(drawn(outline(picture('.'), { minimumAlpha: 1 })), false);
});

test('an outline refuses bad pictures, bad lines and sizes no texture has', () => {
  const dot = picture('#');
  assert.throws(() => outline({ ...dot, width: 2 }), { code: 'invalid-texture' });
  assert.throws(() => outline({ width: 0, height: 0, rgba: new Uint8Array() }), { code: 'invalid-texture' });
  const color = [1, 1, 1, 1];
  for (const options of [
    { lines: [] },
    { lines: [{ color: [1, 1, 1] }] },
    { lines: [{ color: [1, 1, 1, 255] }] },
    { lines: [{ color, width: 0 }] },
    { minimumAlpha: 0 },
  ]) {
    assert.throws(() => outline(dot, options), { code: 'invalid-argument' });
  }
  assert.throws(() => outline(dot, { lines: [{ color, width: 4096 }] }), { code: 'limit-exceeded' });
  const wide = { width: MAXIMUM_TEXTURE_SIDE, height: 1, rgba: new Uint8Array(MAXIMUM_TEXTURE_SIDE * 4) };
  assert.throws(() => outline(wide), { code: 'limit-exceeded' });
});

/** The start of a PNG that states a size. */
function head(width, height) {
  const bytes = new Uint8Array(40);
  bytes.set([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]);
  const view = new DataView(bytes.buffer);
  view.setUint32(16, width);
  view.setUint32(20, height);
  return bytes;
}

test('a PNG tells its size, however its bytes come', async () => {
  const bytes = head(300, 20);
  const shifted = new Uint8Array(50);
  shifted.set(bytes, 7);
  for (const png of [bytes, bytes.buffer, new Blob([bytes]), shifted.subarray(7, 47), new DataView(bytes.buffer)]) {
    assert.deepEqual(await checkPng(png), { width: 300, height: 20 });
  }
});

test('what is no PNG, or claims a size of no use, is refused', async () => {
  const invalid = { code: 'invalid-texture' };
  await assert.rejects(checkPng(new Blob(['GIF89a, or anything else as long'])), invalid);
  await assert.rejects(checkPng(head(1, 1).subarray(0, 23)), invalid);
  await assert.rejects(checkPng(new Uint8Array()), invalid);
  for (const at of [0, 7, 11, 12]) {
    const bytes = head(1, 1);
    bytes[at] ^= 1;
    await assert.rejects(checkPng(bytes), invalid, `byte ${at}`);
  }
  await assert.rejects(checkPng(head(0, 5)), invalid);
  const large = { code: 'limit-exceeded' };
  await assert.rejects(checkPng(head(0xffff_ffff, 1)), large);
  await assert.rejects(checkPng(head(8192, 8192)), large);
  assert.deepEqual(await checkPng(head(64, 65), { maximumSide: 65 }), { width: 64, height: 65 });
  await assert.rejects(checkPng(head(64, 65), { maximumSide: 64 }), large);
  // A side that is given is the limit, whatever a texture holds.
  assert.deepEqual(await checkPng(head(2048, 2048), { maximumSide: 2048 }), { width: 2048, height: 2048 });
  await assert.rejects(checkPng(head(2048, 2048)), large);
  await assert.rejects(checkPng(head(5, 0), { maximumSide: 9 }), invalid);
  for (const maximumSide of [0, 1.5, MAXIMUM_TEXTURE_SIDE + 1]) {
    await assert.rejects(checkPng(head(1, 1), { maximumSide }), { code: 'invalid-argument' });
  }
});
