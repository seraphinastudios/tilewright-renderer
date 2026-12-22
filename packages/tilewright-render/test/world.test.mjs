// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The World wrapper against a fake binding: what is sent, and what a refused
// argument leaves.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TilewrightError, TilewrightRenderer } from '../dist/index.js';

const HEAD = 28 * 4;
const FRAME = 17 * 4;
const texture = { id: 7, revision: 1, digest: 'ab'.repeat(32) };
const tree = (id, more = {}) => ({ id, tile: [1, 2], anchor: 'standing', texture, ...more });

/** A world whose binding logs its calls; `fail` makes submits throw. */
function subject(options = {}) {
  const calls = [];
  const state = { calls, fail: false };
  const log =
    (name) =>
    (...values) =>
      calls.push([name, ...values]);
  const binding = Object.fromEntries(
    [
      'change',
      'clear',
      'discard',
      'setCamera',
      'setClearColor',
      'setGroundRanks',
      'setHeights',
      'setStretch',
    ].map((name) => [name, log(name)]),
  );
  const renderer = new TilewrightRenderer(
    {
      backend: 'webgl2',
      adapter: 'fake',
      maximumTextureSide: 8_192,
      createWorld: () => binding,
      submitWorld(_world, clock) {
        if (state.fail) {
          throw Object.assign(new Error('refused'), { name: 'invalid-world' });
        }
        calls.push(['submit', clock]);
      },
    },
    'world',
    8,
    8,
  );
  state.renderer = renderer;
  state.world = renderer.world({ projection: { kind: 'top-down', tileSize: 16 }, ...options });
  state.submit = (clockMillis) => {
    calls.length = 0;
    renderer.submitWorld(state.world, { clockMillis });
    return calls.slice();
  };
  return state;
}

const refused = (action, code = 'invalid-argument') =>
  assert.throws(action, (error) => error instanceof TilewrightError && error.code === code);

test('a submit sends each changed object once, then nothing but the camera', () => {
  const { world, submit } = subject({ groundRanks: 2 });
  world.put(tree(1)).put(tree(2)).update(1, { tile: [3, 4] }).update(1, { rank: 5 });
  world.put(tree(3));
  assert.equal(world.remove(3), true);
  assert.equal(world.remove(3), false);
  assert.equal(world.size, 2);
  const calls = submit(40);
  assert.deepEqual(
    calls.map(([name]) => name),
    ['setGroundRanks', 'setCamera', 'change', 'submit'],
  );
  const [, records, removed] = calls[2];
  assert.equal(records.length, 2 * (HEAD + FRAME));
  assert.deepEqual([...removed], [3]);
  const view = new DataView(records.buffer);
  assert.equal(view.getUint32(0, true), 1);
  assert.equal(view.getUint16(8, true), 5);
  assert.deepEqual([view.getFloat64(24, true), view.getFloat64(32, true)], [3, 4]);
  assert.deepEqual(
    submit(41).map(([name]) => name),
    ['setCamera', 'submit'],
  );
});

test('a refused submit drops its changes', () => {
  const state = subject();
  const { world, submit, renderer, calls } = state;
  world.put(tree(1)).put(tree(2));
  submit(0);
  state.fail = true;
  world.clear().put(tree(9)).setCamera({ center: [5, 5] });
  assert.equal(world.size, 1);
  assert.throws(() => renderer.submitWorld(world));
  assert.equal(calls.at(-1)[0], 'discard');
  assert.equal(world.size, 2);
  assert.equal(world.get(9), undefined);
  assert.deepEqual(world.get(1).tile, [1, 2]);
  state.fail = false;
  assert.deepEqual(submit(1), [
    ['setCamera', 16, 0, 0, 0, 1, false],
    ['submit', 1],
  ]);
});

test('clearing counts and sends only what follows it', () => {
  const { world, submit } = subject();
  world.put(tree(1)).put(tree(2));
  submit(0);
  world.remove(1);
  world.clear();
  assert.equal(world.size, 0);
  assert.equal(world.remove(2), false);
  world.put(tree(2));
  assert.equal(world.size, 1);
  assert.deepEqual(
    submit(1).map(([name]) => name),
    ['setCamera', 'clear', 'change', 'submit'],
  );
  assert.equal(world.size, 1);
  assert.equal(world.get(1), undefined);
});

test('arguments are checked before they are staged', () => {
  const { world, renderer } = subject();
  for (const object of [
    tree(0),
    tree(1.5),
    tree(1, { texture: undefined }),
    tree(1, { animation: { frames: [{ texture }] } }),
    tree(1, { anchor: 'floating' }),
    tree(1, { rank: 65_536 }),
    tree(1, { subLayer: -32_769 }),
    tree(1, { footprint: [0, 1] }),
    tree(1, { z: 0.5 }),
    tree(1, { tile: [Number.NaN, 0] }),
    tree(1, { offset: [1] }),
    tree(1, { rotation: Number.POSITIVE_INFINITY }),
    tree(1, { texture: undefined, animation: { frames: [{ texture }], mode: 'toString' } }),
  ]) {
    refused(() => world.put(object));
  }
  const many = Array.from({ length: 1_025 }, () => ({ texture }));
  refused(
    () => world.put(tree(1, { texture: undefined, animation: { frames: many } })),
    'limit-exceeded',
  );
  assert.equal(world.size, 0);
  refused(() => world.update(1, { rank: 1 }));
  refused(() => world.setCamera({ center: [0, Number.NaN] }));
  refused(() => world.setCamera({ center: [0, 0], sampling: 'cubic' }));
  refused(() => world.setProjection({ kind: 'isometric', tileWidth: 48, tileHeight: 0 }));
  refused(() => world.setHeights({ origin: [0, 0], width: 2, height: 2, values: [0, 0, 0] }));
  refused(() => world.setHeights({ origin: [0, 0], width: 1, height: 1, values: [0.5] }));
  refused(() => world.put(tree(1, { level: 32_768 })));
  refused(() => world.setLevel(0, { elevation: 0 }));
  refused(() => world.setLevel(1, { elevation: 0.5 }));
  refused(() => world.setFog(0, { origin: [0, 0], width: 1, height: 1, tiles: [3] }));
  refused(() => world.setCutaway({ tile: [0, 0], opacity: Number.NaN }));
  refused(() => world.setStretch({ rule: 'median' }));
  refused(() => renderer.submitWorld(world, { clockMillis: -1 }));
  refused(() => renderer.submitWorld(subject().world));
});
