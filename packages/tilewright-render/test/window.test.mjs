// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// What a TileWindow sends to its world, and when it does not.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TileWindow } from '../dist/index.js';
import { fakeWorld } from './fake-world.mjs';

const start = (options) => {
  const fake = fakeWorld();
  return { ...fake, fake, window: new TileWindow(fake.world, { width: 6, height: 4, step: 2, center: [3, 2], ...options }) };
};
const filled = (window, value, each = 1) => new Array(window.size * each).fill(value);

test('it moves in steps, and keeps the point well inside', () => {
  const { window } = start();
  assert.deepEqual([window.origin, window.size], [[0, 0], 24]);
  for (const center of [[1, 2], [5, 4], [3, 0], [4.9, 2.5]]) {
    assert.equal(window.follow(center), false);
  }
  assert.equal(window.follow([5.1, 2]), true);
  assert.deepEqual(window.origin, [2, 0]);
  for (let at = -50; at < 50; at += 0.7) {
    window.follow([at, -at]);
    const [left, top] = window.origin;
    assert.deepEqual([left % 2 === 0, top % 2 === 0], [true, true]);
    assert.ok(Math.abs(at - left - 3) <= 2 && Math.abs(-at - top - 2) <= 2);
  }
  // Tiles far out are as exact.
  assert.equal(window.follow([2 ** 39, 2]), true);
  assert.equal(window.origin[0], 2 ** 39 - 2);
});

test('index finds tiles in row order, and none outside', () => {
  const { window } = start({ center: [-7, 2] });
  assert.deepEqual(window.origin, [-10, 0]);
  assert.deepEqual([window.index(-10, 0), window.index(-9, 0), window.index(-10, 1), window.index(-5, 3)], [0, 1, 6, 23]);
  assert.equal(window.index(-8.5, 1.9), 7);
  assert.deepEqual([[-11, 0], [-4, 0], [-10, -1], [-10, 4], [Number.NaN, 0]].map(([x, y]) => window.index(x, y)), [-1, -1, -1, -1, -1]);
});

test('each kind is sent as the world takes it, and only if it changed', () => {
  const { window, submit } = start();
  const heights = filled(window, 0);
  heights[1] = null;
  const all = () => [
    window.setHeights(heights),
    window.setLevel(1, { elevation: 40, values: heights }),
    window.setLevel(2, { elevation: 80 }),
    window.setFog(1, filled(window, 2)),
    window.setWalls(0, { bodies: filled(window, 255), sides: filled(window, 1, 4) }),
    window.setAmbient(0, new Uint8Array(window.size * 3)),
  ];
  assert.deepEqual(all(), [true, true, true, true, true, true]);
  const calls = new Map(submit().map((call) => [call[0] === 'setLevel' ? `level ${call[1]}` : call[0], call.slice(1)]));
  assert.deepEqual(calls.get('setHeights').slice(0, 4), [0, 0, 6, 4]);
  assert.deepEqual([...calls.get('setHeights')[4].slice(0, 3)], [0, -0x8000_0000, 0]);
  assert.deepEqual(calls.get('level 1').slice(0, 6), [1, 40, 0, 0, 6, 4]);
  assert.deepEqual(calls.get('level 2').slice(0, 6), [2, 80, 0, 0, 0, 0]);
  assert.deepEqual(calls.get('setFog').slice(0, 5), [1, 0, 0, 6, 4]);
  assert.deepEqual([...calls.get('setWalls')[5].slice(0, 6)], [255, 1, 1, 1, 1, 0]);
  assert.equal(calls.get('setAmbient')[5].length, 72);
  assert.deepEqual(all(), [false, false, false, false, false, false]);
  assert.deepEqual(submit(), []);

  // The same list, filled again.
  heights[5] = 3;
  assert.deepEqual(all(), [true, true, false, false, false, false]);
  assert.equal(window.setLevel(1, { elevation: 41, values: heights }), true);
  assert.equal(window.setWalls(0, { bodies: filled(window, 255) }), true, 'its sides are gone');
  // The same values belong to other tiles; a flat level has none.
  window.follow([13, 2]);
  assert.deepEqual(all(), [true, true, false, true, true, true]);
  window.forget();
  assert.deepEqual(all(), [true, true, true, true, true, true]);
});

test('what is taken away is taken away once', () => {
  const { window, submit } = start();
  const none = () => [window.setLevel(1, null), window.setFog(0, null), window.setWalls(0, null), window.setAmbient(0, null)];
  assert.deepEqual(none(), [true, true, true, true]);
  assert.deepEqual(submit().map(([name]) => name), ['removeLevel', 'removeFog', 'removeWalls', 'removeAmbient']);
  assert.deepEqual(none(), [false, false, false, false]);
  assert.equal(window.setFog(0, filled(window, 1)), true);
  assert.equal(window.setFog(0, null), true);
});

test('an area sends its own part, as far as it lies in the window', () => {
  const { window, submit } = start();
  const tiles = Uint8Array.from({ length: 24 * 3 }, (_, at) => at);
  const area = { origin: [4, 2], width: 9, height: 1 };
  assert.equal(window.setAmbient(0, tiles, area), true);
  const [[, ...sent]] = submit();
  assert.deepEqual(sent.slice(0, 5), [0, 4, 2, 2, 1]);
  assert.deepEqual([...sent[5]], [48, 49, 50, 51, 52, 53]);
  tiles[0] = 200;
  assert.equal(window.setAmbient(0, tiles, area), false, 'a change outside the area');
  tiles[53] = 200;
  assert.equal(window.setAmbient(0, tiles, area), true);
  assert.equal(window.setAmbient(0, tiles, { ...area, height: 2 }), true);
  assert.equal(window.setAmbient(0, tiles, { origin: [40, 40], width: 2, height: 2 }), true);
  assert.equal(submit()[0].at(-1).length, 0);
});

test('a refused submit is made good by forgetting', () => {
  const { window, fake, submit } = start();
  window.setFog(0, filled(window, 1));
  fake.fail = new Error('invalid-world: refused');
  assert.throws(submit, { code: 'invalid-world' });
  fake.fail = undefined;
  window.forget();
  assert.equal(window.setFog(0, filled(window, 1)), true);
  assert.deepEqual(submit().map(([name]) => name), ['setFog']);
});

test('bad options and values are refused, and values that were refused are not remembered', () => {
  const invalid = { code: 'invalid-argument' };
  for (const options of [
    { width: 1 },
    { height: 2.5 },
    { step: 0 },
    { step: 3 },
    { center: [0, Number.NaN] },
  ]) {
    assert.throws(() => start(options), invalid, JSON.stringify(options));
  }
  assert.throws(() => start({ width: 4096, height: 4096 }), { code: 'limit-exceeded' });
  const { window } = start();
  assert.throws(() => window.follow([Number.POSITIVE_INFINITY, 0]), invalid);
  assert.throws(() => window.setFog(0, [1]), invalid);
  assert.throws(() => window.setWalls(0, { sides: filled(window, 0) }), invalid);
  assert.throws(() => window.setFog(0, filled(window, 1), { origin: [0.5, 0], width: 1, height: 1 }), invalid);
  for (let twice = 0; twice < 2; twice += 1) {
    assert.throws(() => window.setFog(0, filled(window, 3)), invalid);
    assert.throws(() => window.setAmbient(0, filled(window, 256, 3)), invalid);
    assert.throws(() => window.setHeights(filled(window, 0.5)), invalid);
    assert.throws(() => window.setLevel(0, { elevation: 1 }), invalid);
  }
});
