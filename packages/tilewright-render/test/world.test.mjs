// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The World wrapper against a fake binding: what is sent, and what a refused
// argument leaves.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TilewrightError, TilewrightRenderer } from '../dist/index.js';

const HEAD = 53 * 4;
const FRAME = 17 * 4;
const FACE = 38 * 4 + FRAME;
const texture = { id: 7, revision: 1, digest: 'ab'.repeat(32) };
const tree = (id, more = {}) => ({ id, tile: [1, 2], anchor: 'standing', texture, ...more });

/** A world whose binding logs its calls; `fail` makes submits throw. */
function subject(options = {}, bundle = 'world') {
  const calls = [];
  const state = { calls, fail: undefined };
  const log =
    (name) =>
    (...values) =>
      calls.push([name, ...values]);
  const binding = Object.fromEntries(
    [
      'change',
      'clear',
      'discard',
      'removeGroundPicture',
      'removeSurface',
      'setAmbient',
      'setCamera',
      'setClearColor',
      'setCutAtFloors',
      'setFog',
      'setGroundPicture',
      'setGroundRanks',
      'setHeights',
      'setLevel',
      'setLighting',
      'setStretch',
      'setSurface',
      'setWalls',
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
          throw state.fail;
        }
        calls.push(['submit', clock]);
      },
    },
    bundle,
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

const failure = (code) => new Error(`${code}: refused`);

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

test('corners are linked only when asked to', () => {
  const { world, submit } = subject();
  const sent = () => submit(0).find(([name]) => name === 'setStretch');
  world.setStretch({ rule: 'max', cliffThreshold: 8, linkedCorners: true });
  assert.deepEqual(sent(), ['setStretch', true, 1, 8, true, 1]);
  world.setStretch({ cliffThreshold: 8 });
  assert.deepEqual(sent(), ['setStretch', true, 0, 8, false, 1]);
});

test('cutting at floors reaches the bindings', () => {
  const { world, submit } = subject({ cutAtFloors: true });
  const sent = () => submit(0).filter(([name]) => name === 'setCutAtFloors');
  assert.deepEqual(sent(), [['setCutAtFloors', true]]);
  assert.deepEqual(sent(), []);
  world.setCutAtFloors(true).setCutAtFloors(false);
  assert.deepEqual(sent(), [['setCutAtFloors', false]]);
  refused(() => world.setCutAtFloors(1), 'invalid-argument');
  refused(() => subject({ cutAtFloors: 'yes' }), 'invalid-argument');
});

test('surfaces reach the bindings, and objects name theirs', () => {
  const { world, submit } = subject();
  const road = { origin: [1, -2], width: 2, height: 1, values: [8, null] };
  world.setSurface(0, 1, road).setSurface(-2, 65_535, road).setSurface(-2, 7, null);
  world.put(tree(1)).put(tree(2, { surface: 1 })).put(tree(3, { level: -2, surface: 65_535 }));
  const calls = submit(0);
  const values = Int32Array.of(8, -(2 ** 31));
  assert.deepEqual(
    calls.filter(([name]) => name.endsWith('Surface')),
    [
      ['setSurface', 0, 1, 1, -2, 2, 1, values],
      ['setSurface', -2, 65_535, 1, -2, 2, 1, values],
      ['removeSurface', -2, 7],
    ],
  );
  const records = calls.find(([name]) => name === 'change')[1].slice();
  const view = new DataView(records.buffer);
  const place = (index) => {
    const at = index * (HEAD + FRAME) + 27 * 4;
    return [view.getInt16(at, true), view.getUint16(at + 2, true)];
  };
  assert.deepEqual([0, 1, 2].map(place), [[0, 0], [0, 1], [-2, 65_535]]);

  // One number on two levels is two surfaces.
  world.setSurface(0, 1, road).setSurface(-2, 1, road).put(tree(4, { level: -2, surface: 1 }));
  const later = submit(0);
  assert.deepEqual(
    later.filter(([name]) => name.endsWith('Surface')),
    [
      ['setSurface', 0, 1, 1, -2, 2, 1, values],
      ['setSurface', -2, 1, 1, -2, 2, 1, values],
    ],
  );
  const record = later.find(([name]) => name === 'change')[1].slice();
  assert.equal(new DataView(record.buffer).getUint32(27 * 4, true), 0x0001_fffe);
});

test('ground names a picture, which is sent once', () => {
  const { world, submit } = subject();
  const cliff = { texture, frame: { x: 1, y: 2, width: 3, height: 4 } };
  const ground = { tile: [1, 2], anchor: 'ground' };
  world.setGroundPicture(0, { texture, tile: [96, 48] });
  world.setGroundPicture(65_535, { ...cliff, tile: [48, 24], tint: [2, 1, 0.5], mirrored: true });
  world.setGroundPicture(4, null);
  world.setLevel(4, { elevation: 40 });
  world.put({ ...ground, id: 1, picture: 0 }).put({ ...ground, id: 2, picture: 65_535, cliff });
  const calls = submit(0);
  const frame = (name, at = 0) => {
    const [, ...values] = calls.filter((call) => call[0] === name)[at];
    const words = new Uint32Array(values[1].slice().buffer);
    return [values[0], [words[0], words[2], ...words.slice(4, 8)], ...values.slice(2)];
  };
  assert.deepEqual(frame('setGroundPicture'), [0, [7, 1, 0, 0, 0, 0], 96, 48, 1, 1, 1, false]);
  assert.deepEqual(frame('setGroundPicture', 1), [65_535, [7, 1, 1, 2, 3, 4], 48, 24, 2, 1, 0.5, true]);
  assert.deepEqual(
    calls.find(([name]) => name === 'removeGroundPicture'),
    ['removeGroundPicture', 4],
  );
  // The number takes the place of the count of frames, of which there are none.
  const records = calls.find(([name]) => name === 'change')[1].slice();
  assert.equal(records.length, 2 * HEAD + FRAME);
  const view = new DataView(records.buffer);
  for (const [at, picture] of [[0, 0], [HEAD, 65_535]]) {
    assert.equal(view.getUint32(at + 4, true) & (1 << 16), 1 << 16);
    assert.equal(view.getUint32(at + 26 * 4, true), picture);
  }
  assert.equal(view.getUint32(2 * HEAD, true), 7, 'its cliff follows');
  world.setGroundPicture(0, { texture, tile: [48, 24] });
  assert.deepEqual(
    submit(1).map(([name]) => name),
    ['setGroundPicture', 'setCamera', 'submit'],
  );
  world.update(1, { picture: undefined, texture });
  assert.equal(new DataView(submit(2).at(-2)[1].slice().buffer).getUint32(4, true) & (1 << 16), 0);
});

test('wrong ground pictures are refused before they are staged', () => {
  const { world, submit } = subject();
  submit(0);
  const picture = { texture, tile: [96, 48] };
  const ground = { id: 1, tile: [1, 2], anchor: 'ground', picture: 3 };
  for (const wrong of [
    () => world.setGroundPicture(-1, picture),
    () => world.setGroundPicture(65_536, null),
    () => world.setGroundPicture(1.5, picture),
    () => world.setGroundPicture(1, { ...picture, tile: [96] }),
    () => world.setGroundPicture(1, { ...picture, tile: [0, 48] }),
    () => world.setGroundPicture(1, { ...picture, tile: [96, 47.5] }),
    () => world.setGroundPicture(1, { ...picture, tint: [1, 1] }),
    () => world.setGroundPicture(1, { ...picture, mirrored: 1 }),
    () => world.setGroundPicture(1, { ...picture, frame: { x: 0, y: 0, width: 0, height: 1 } }),
    () => world.put({ ...ground, picture: 65_536 }),
    () => world.put({ ...ground, picture: null }),
    () => world.put({ ...ground, anchor: 'standing' }),
    () => world.put({ ...ground, texture }),
    () => world.put({ ...ground, animation: { frames: [{ texture }] } }),
    () => world.put({ ...ground, frame: { x: 0, y: 0, width: 1, height: 1 } }),
    () => world.put({ ...ground, pivot: [1, 1] }),
  ]) {
    refused(wrong);
  }
  assert.equal(world.size, 0);
  assert.deepEqual(
    submit(1).map(([name]) => name),
    ['setCamera', 'submit'],
  );
});

test('art that is not there is refused before it is staged', () => {
  const { world } = subject();
  world.put(tree(1));
  for (const none of [null, 0, '', Number.NaN]) {
    for (const art of [{ texture: none }, { texture: undefined, animation: none }]) {
      assert.throws(() => world.put(tree(2, art)));
      assert.throws(() => world.update(1, art));
    }
  }
  assert.equal(world.size, 1);
  assert.equal(world.get(1).texture, texture);
});

test('a contact shadow has a default size and strength', () => {
  const { world, submit } = subject();
  world.put(tree(1, { contact: {} })).put(tree(2)).put(tree(3, { contact: { radius: 0.2, strength: 1 } }));
  const records = submit(0).find(([name]) => name === 'change')[1].slice();
  const size = HEAD + FRAME;
  const floats = new Float32Array(records.buffer);
  const contact = (index) => [31, 32].map((word) => floats[(index * size) / 4 + word]);
  assert.deepEqual(contact(0), [Math.fround(0.35), 0.5]);
  assert.deepEqual(contact(1), [0, 0]);
  assert.deepEqual(contact(2), [Math.fround(0.2), 1]);
});

test('a field updated to undefined goes back to its default', () => {
  const { world, submit } = subject();
  const sent = () => submit(0).find(([name]) => name === 'change')[1].slice();
  world.put(tree(1));
  const plain = sent();
  const more = {
    frame: { x: 0, y: 0, width: 4, height: 4 },
    pivot: [1, 2],
    rank: 3,
    subLayer: -1,
    footprint: [2, 1],
    offset: [1, 2],
    z: 4,
    scale: [2, 2],
    rotation: 5,
    alpha: 0.5,
    tint: [1, 0.5, 1],
    grayscale: 0.5,
    glow: { color: [1, 1, 1, 1], radius: 2 },
    doubleDraw: true,
    pickable: false,
    level: 1,
    overhead: true,
    underfoot: true,
    emissive: true,
    shadow: { height: 20 },
    contact: {},
    showThrough: 0.5,
    hides: false,
  };
  world.update(1, more);
  assert.notDeepEqual(sent(), plain);
  world.update(1, Object.fromEntries(Object.keys(more).map((name) => [name, undefined])));
  assert.deepEqual(sent(), plain);
});

test('what others stand on is bit 13', () => {
  const { world, submit } = subject();
  const sent = () => submit(0).find(([name]) => name === 'change')[1].slice();
  const flags = () => new DataView(sent().buffer).getUint32(4, true);
  world.put(tree(1));
  const plain = flags();
  world.update(1, { underfoot: true });
  assert.equal(flags() ^ plain, 1 << 13);
});

test('pivots follow the frames, and only where one is set', () => {
  const { world, submit } = subject();
  const sent = () => submit(0).find(([name]) => name === 'change')[1].slice();
  const flags = (record) => new DataView(record.buffer).getUint32(4, true);
  world.put(tree(1, { pivot: [2.5, -3] }));
  const still = sent();
  assert.equal(still.length, HEAD + FRAME + 8);
  assert.equal(flags(still) & (1 << 12), 1 << 12);
  assert.deepEqual([...new Float32Array(still.buffer).slice(-2)], [2.5, -3]);
  world.update(1, { tile: [5, 5] });
  assert.equal(sent().length, HEAD + FRAME + 8);
  // Taken away, the record is that of an object that never had one.
  world.update(1, { tile: [1, 2], pivot: undefined });
  const without = sent();
  assert.deepEqual(without, (world.put(tree(1)), sent()));
  assert.equal(flags(without) & (1 << 12), 0);

  const corners = [[0, 1, 0], [1, 1, 0], [1, 1, 8], [0, 1, 8]];
  const face = { texture, corners, uvs: [[0, 1], [1, 1], [1, 0], [0, 0]] };
  const walking = { frames: [{ texture, millis: 5 }, { texture, millis: 5, pivot: [0, 0] }] };
  world.put({ id: 2, tile: [1, 2], anchor: 'standing', animation: walking });
  const animated = sent();
  assert.equal(animated.length, HEAD + 2 * FRAME + 16);
  assert.deepEqual([...new Float32Array(animated.buffer).slice(-4)], [Number.NaN, Number.NaN, 0, 0]);

  refused(() => world.put({ id: 3, tile: [1, 2], anchor: 'standing', animation: walking, pivot: [1, 1] }));
  refused(() => world.put({ id: 3, tile: [1, 2], anchor: 'standing', faces: [face], pivot: [1, 1] }));
  for (const pivot of [[1], [1, Number.NaN], [16_385, 0], [0, '1'], null]) {
    refused(() => world.put(tree(3, { pivot })));
  }
  refused(() => world.put(tree(3, { anchor: 'ground', pivot: [1, 1] })));
  const iso = subject({ projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 } });
  iso.world.put(tree(3, { anchor: 'ground', pivot: [1, 1] }));
  assert.equal(world.size, 2);
});

test('water has defaults and takes a flow', () => {
  const { world, submit } = subject();
  world.put(tree(1, { water: {} })).put(tree(2, { water: { size: 2, flow: [1, -0.5], glint: 0 } }));
  const records = submit(0).find(([name]) => name === 'change')[1].slice();
  const floats = new Float32Array(records.buffer);
  const water = (index) => [...floats.slice(((HEAD + FRAME) / 4) * index + 33).slice(0, 6)];
  assert.deepEqual(water(0), [1, 1, 0, 0, 0.5, 0.5]);
  assert.deepEqual(water(1), [2, 1, 1, -0.5, 0.5, 0]);
  assert.throws(() => world.put(tree(3, { water: { flow: [1] } })), { code: 'invalid-argument' });
});

test('objects show through what covers them only when asked to', () => {
  const { world, submit } = subject();
  world.put(tree(1)).put(tree(2, { showThrough: 0.5 }));
  const records = submit(0).find(([name]) => name === 'change')[1].slice();
  const floats = new Float32Array(records.buffer);
  assert.deepEqual([0, 1].map((index) => floats[((HEAD + FRAME) / 4) * index + 39]), [0, 0.5]);
  refused(() => world.put(tree(3, { showThrough: Number.NaN })));
});

test('hidden lines have defaults and are zero without one', () => {
  const { world, submit } = subject();
  const color = [1, 0.5, 0.25, 1];
  const whole = { color, inner: [0, 0, 0, 0.5], width: 2, light: 0.75 };
  world.put(tree(1)).put(tree(2, { hiddenLine: { color } })).put(tree(3, { hiddenLine: whole }));
  world.put(tree(4, { hides: false }));
  const sent = () => submit(0).find(([name]) => name === 'change')[1].slice();
  const records = sent();
  const size = HEAD + FRAME;
  const line = (index) => [...new Float32Array(records.buffer, size * index + 42 * 4, 10)];
  const flags = (index) => (new DataView(records.buffer).getUint32(size * index + 4, true) >>> 14) & 3;
  assert.deepEqual(line(0), Array(10).fill(0));
  assert.deepEqual(line(1), [...color, 0, 0, 0, 0, 1, 0]);
  assert.deepEqual(line(2), [...color, 0, 0, 0, 0.5, 2, 0.75]);
  assert.deepEqual([0, 1, 2, 3].map(flags), [0, 1, 1, 2]);
  // Taken away, the record is that of an object that never had one.
  world.update(3, { hiddenLine: undefined });
  const without = sent();
  assert.deepEqual(without, (world.put(tree(3)), sent()));
});

test('wrong hidden lines are refused, and the message names the field', () => {
  const { world } = subject();
  const color = [1, 1, 1, 1];
  const refusal = (more, message) =>
    assert.throws(
      () => world.put(tree(1, more)),
      (error) =>
        error instanceof TilewrightError &&
        error.code === 'invalid-argument' &&
        message.test(error.message),
      `${message}`,
    );
  for (const bad of [-0.5, 1.5, Number.NaN, '1']) {
    refusal({ hiddenLine: { color: [1, bad, 1, 1] } }, /hiddenLine color/);
    refusal({ hiddenLine: { color, inner: [1, 1, 1, bad] } }, /hiddenLine inner/);
    refusal({ hiddenLine: { color, light: bad } }, /hiddenLine light/);
  }
  refusal({ hiddenLine: {} }, /hiddenLine color/);
  refusal({ hiddenLine: { color: [1, 1, 1] } }, /hiddenLine color/);
  for (const width of [-1, 16.5, Number.POSITIVE_INFINITY]) {
    refusal({ hiddenLine: { color, width } }, /hiddenLine width/);
  }
  const hiddenLine = { color };
  refusal({ hiddenLine, showThrough: 0.5 }, /showThrough/);
  refusal({ hiddenLine, anchor: 'ground' }, /hiddenLine/);
  refusal({ hides: false, anchor: 'ground' }, /hides/);
  refusal({ hides: 0 }, /hides/);
  refusal({ hides: null }, /hides/);
  const corners = [[0, 1, 0], [1, 1, 0], [1, 1, 8], [0, 1, 8]];
  const face = { texture, corners, uvs: [[0, 1], [1, 1], [1, 0], [0, 0]] };
  const faced = { id: 1, tile: [1, 2], anchor: 'standing', faces: [face], hiddenLine };
  assert.throws(() => world.put(faced), /hiddenLine/);
  const material = { texture, rise: 32 };
  const shapes = [{ kind: 'wall', south: 'solid', height: 48, material }];
  assert.throws(() => world.put({ ...faced, faces: undefined, shapes }), /hiddenLine/);
  assert.equal(world.size, 0);
});

test('faces are packed after the art, with what they leave out filled in', () => {
  const { world, submit } = subject();
  const other = { id: 8, revision: 2, digest: 'cd'.repeat(32) };
  // prettier-ignore
  const corners = [[0, 1, 0], [1, 1, 2], [1, 1, 48], [0, 1, 46]];
  // prettier-ignore
  const uvs = [[0, 1], [1, 0.5], [1, 0], [0, 0.25]];
  const face = { texture: other, corners, uvs };
  // prettier-ignore
  const normals = [[1, 0, 0], [0, 1, 0], [0, 0, 1], [-1, 0, 0]];
  const wall = (id, faces, more) => ({ id, tile: [1, 2], anchor: 'standing', faces, ...more });
  const frame = { x: 1, y: 2, width: 3, height: 4 };
  world.put(
    wall(1, [
      { ...face, normal: [0, 1, 0] },
      { ...face, frame, normals, shade: [0, 0.5, 1, 2], alpha: 0.5, lightTile: [-1, 8], wallTop: true },
    ]),
  );
  const records = submit(0).find(([name]) => name === 'change')[1].slice();
  const [floats, words] = [new Float32Array(records.buffer), new Uint32Array(records.buffer)];
  assert.equal(records.length, HEAD + FRAME + 2 * FACE);
  assert.equal(words[40], 2);
  // The object's own art, which is not drawn, is that of its first face.
  assert.deepEqual([...words.slice(HEAD / 4, HEAD / 4 + 3)], [8, 0, 2]);
  const [first, second] = [0, 1].map((index) => (HEAD + FRAME + index * FACE) / 4);
  const numbers = (from, count) => [...floats.slice(from, from + count)];
  assert.deepEqual(numbers(first, 20), [...corners.flat(), ...uvs.flat()]);
  assert.deepEqual(numbers(first + 20, 12), [0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 1, 0]);
  assert.deepEqual(numbers(first + 32, 5), [1, 1, 1, 1, 1]);
  assert.equal(words[first + 37], 0);
  assert.deepEqual(numbers(second + 20, 12), normals.flat());
  assert.deepEqual(numbers(second + 32, 5), [0, 0.5, 1, 2, 0.5]);
  assert.equal(words[second + 37], 0x0108ff);
  assert.deepEqual([...words.slice(second + 38, second + 47)], [8, 0, 2, 0, 1, 2, 3, 4, 0]);
  assert.equal(records.at(-1), 0xcd);
  world.put(wall(1, [{ ...face, wallTop: 'south' }, { ...face, wallTop: 'east' }]));
  const tops = submit(0).find(([name]) => name === 'change')[1];
  assert.deepEqual([0, 1].map((index) => tops[HEAD + FRAME + index * FACE + 37 * 4 + 2]), [1, 2]);

  for (const faces of [
    [{ ...face, corners: corners.slice(1) }],
    [{ ...face, uvs: [...uvs, [0, 0]] }],
    [{ ...face, normal: [0, 1] }],
    [{ ...face, normal: [0, 1, 0], normals }],
    [{ ...face, shade: [1] }],
    [{ ...face, alpha: Number.NaN }],
    [{ ...face, lightTile: [9, 0] }],
    [{ ...face, wallTop: 'north' }],
    [],
  ]) {
    refused(() => world.put(wall(2, faces)));
  }
  refused(() => world.put(wall(2, [face], { texture })));
  refused(() => world.put(wall(2, [face], { frame })));
  assert.throws(() => world.put(wall(2, new Array(1025).fill(face))), { code: 'limit-exceeded' });
});

test('shapes are packed last, with what they leave out filled in', () => {
  const { world, submit } = subject({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
  });
  const material = { texture, rise: 32 };
  const thing = (id, shapes, more) => ({ id, tile: [1, 2], anchor: 'standing', shapes, ...more });
  const records = (action) => {
    action();
    const bytes = submit(0).find(([name]) => name === 'change')[1].slice();
    return { floats: new Float32Array(bytes.buffer), words: new Uint32Array(bytes.buffer) };
  };
  const start = (HEAD + FRAME) / 4;
  const wall = { kind: 'wall', south: 'solid', height: 48, material };
  const MATERIAL = 3 + (3 * FRAME) / 4;
  let { floats, words } = records(() => world.put(thing(1, [wall])));
  assert.equal(words.length, start + 1 + 8 + MATERIAL);
  assert.deepEqual([words[40], words[41]], [0, 1]);
  assert.deepEqual([words[HEAD / 4], words[start]], [7, 48 | (24 << 16)]);
  assert.equal(words[start + 1], 1);
  assert.deepEqual([...floats.slice(start + 2, start + 6)], [48, 0, 0.25, Math.fround(0.24)]);
  assert.deepEqual([...words.slice(start + 6, start + 9)], [0, 2, 0]);
  assert.deepEqual([...floats.slice(start + 9, start + 12)], [1, 1, 32]);
  assert.deepEqual([0, 1, 2].map((art) => words[start + 12 + (art * FRAME) / 4]), [7, 7, 7]);

  // Another projection builds them anew, and leaves other objects alone.
  world.put(tree(2));
  submit(0);
  ({ words } = records(() => world.setProjection({ kind: 'top-down', tileSize: 32 })));
  assert.deepEqual([words.length, words[0], words[start]], [start + 1 + 8 + MATERIAL, 1, 32]);
  assert.equal(world.size, 2);
  // The same one again sends nothing.
  world.setProjection({ kind: 'top-down', tileSize: 32 });
  assert.equal(submit(0).some(([name]) => name === 'change'), false);
  // One that is removed stays away.
  world.remove(1);
  ({ words } = records(() => world.setProjection({ kind: 'top-down', tileSize: 16 })));
  assert.deepEqual([words.length, world.size], [0, 1]);

  const opening = { span: [0, 1], heights: [0, 9] };
  const block = { kind: 'block', heights: [1, 1, 1, 1], material };
  const eave = { kind: 'eave', side: 'south', over: 0.25, material };
  const mound = { kind: 'mound', steps: 1, heights: new Array(16).fill(1), texture, repeat: [9, 9] };
  records(() => world.put(thing(3, [{ ...wall, east: opening }, block, eave, mound])));
  for (const shape of [
    { ...wall, south: 'closed' },
    { ...wall, height: undefined },
    { ...wall, material: { texture } },
    { ...wall, material: { ...material, tiles: [1] } },
    { ...wall, east: { ...opening, span: [0] } },
    { ...wall, east: { ...opening, frame: { material, width: Number.NaN } } },
    { ...block, heights: [1, 1, 1] },
    { ...eave, side: 'up' },
    { ...eave, over: undefined },
    { ...mound, steps: 9 },
    { ...mound, steps: 2 },
    { ...mound, shades: [1] },
    { kind: 'cone', material },
  ]) {
    refused(() => world.put(thing(4, [shape])));
  }
  refused(() => world.put(thing(4, [])));
  refused(() => world.put(thing(4, [wall], { texture })));
  const panes = new Array(5).fill({ material });
  refused(() => world.put(thing(4, [{ ...wall, south: { ...opening, panes } }])), 'limit-exceeded');
  refused(() => world.put(thing(4, new Array(1025).fill(wall))), 'limit-exceeded');
});

test('light in front of faces only is asked for, and must be a boolean', () => {
  const { world, submit } = subject();
  const sent = () => submit(0).find(([name]) => name === 'setLighting');
  world.setLighting({ maximum: 2 });
  assert.deepEqual(sent(), ['setLighting', 1, 1, 1, 4, 0.5, 96, 0, 2, false]);
  world.setLighting({ facing: true });
  assert.deepEqual(sent(), ['setLighting', 1, 1, 1, 4, 0.5, 96, 0, 1.25, true]);
  refused(() => world.setLighting({ facing: 1 }));
  assert.equal(sent(), undefined);
});

test('a refused submit drops its changes', () => {
  const state = subject();
  const { world, submit, renderer, calls } = state;
  world.put(tree(1)).put(tree(2));
  submit(0);
  state.fail = failure('invalid-world');
  world.clear().put(tree(9)).setCamera({ center: [5, 5] });
  assert.equal(world.size, 1);
  assert.throws(() => renderer.submitWorld(world));
  assert.equal(calls.at(-1)[0], 'discard');
  assert.equal(world.size, 2);
  assert.equal(world.get(9), undefined);
  assert.deepEqual(world.get(1).tile, [1, 2]);
  state.fail = undefined;
  assert.deepEqual(submit(1), [
    ['setCamera', 16, 0, 0, 0, 1, false],
    ['submit', 1],
  ]);
});

test('a world keeps the settings it was made with until a submit sends them', () => {
  const state = subject({ clearColor: [1, 0, 0, 1], stretch: { enabled: false }, groundRanks: 3 });
  const { world, submit, renderer } = state;
  state.fail = failure('unknown-texture');
  world.put(tree(1)).setGroundRanks(5);
  assert.throws(() => renderer.submitWorld(world));
  state.fail = undefined;
  assert.deepEqual(submit(0), [
    ['setClearColor', 1, 0, 0, 1],
    ['setStretch', false, 0, -1, false, 1],
    ['setGroundRanks', 3],
    ['setCamera', 16, 0, 0, 0, 1, false],
    ['submit', 0],
  ]);
  // Sent once: a later refusal does not send them again.
  state.fail = failure('invalid-world');
  assert.throws(() => renderer.submitWorld(world));
  state.fail = undefined;
  assert.equal(submit(1).length, 2);
});

test('a busy renderer keeps the changes for the next submit', () => {
  const state = subject();
  const { world, submit, renderer, calls } = state;
  world.put(tree(1));
  submit(0);
  state.fail = failure('busy');
  world.clear().put(tree(2)).setCamera({ center: [3, 4] }).setGroundRanks(1);
  refused(() => renderer.submitWorld(world), 'busy');
  assert.equal(calls.at(-1)[0], 'discard');
  assert.equal(world.size, 1);
  assert.equal(world.get(1), undefined);
  state.fail = undefined;
  assert.deepEqual(
    submit(1).map(([name]) => name),
    ['setGroundRanks', 'setCamera', 'clear', 'change', 'submit'],
  );
});

test('a trap in a submit stops the bundle without touching the world again', () => {
  const state = subject({}, 'world trap');
  const { world, renderer, calls } = state;
  state.fail = new WebAssembly.RuntimeError('unreachable');
  world.put(tree(1));
  refused(() => renderer.submitWorld(world), 'internal');
  assert.notEqual(calls.at(-1)[0], 'discard');
  state.fail = undefined;
  refused(() => renderer.submitWorld(world), 'internal');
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
    tree(1, { tile: [0.5, 0] }),
    tree(1, { tile: [0, 2 ** 40 + 1] }),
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
  refused(() => world.put(tree(1, { surface: -1 })));
  refused(() => world.put(tree(1, { surface: 65_536 })));
  refused(() => world.setSurface(0, 0, null));
  refused(() => world.setSurface(0.5, 1, null));
  refused(() => world.setSurface(0, 1, { origin: [0, 0], width: 2, height: 1, values: [0] }));
  refused(() => world.setSlopeLight({ strength: Number.NaN }));
  refused(() => world.put(tree(1, { cliff: { texture: { id: 0 } } })));
  refused(() => world.setLevel(0, { elevation: 0 }));
  refused(() => world.setLevel(1, { elevation: 0.5 }));
  refused(() => world.setFog(0, { origin: [0, 0], width: 1, height: 1, tiles: [3] }));
  refused(() => world.setCutaway({ tile: [0, 0], opacity: Number.NaN }));
  refused(() => world.setRoundFog({ center: [0, 0], clear: 1 }));
  refused(() => world.setRoundFog({ center: [0, 0], clear: 1, reach: 2, tint: [1, 1] }));
  refused(() => world.setStretch({ rule: 'median' }));
  refused(() => world.setStretch({ linkedCorners: 1 }));
  refused(() => renderer.submitWorld(world, { clockMillis: -1 }));
  refused(() => renderer.submitWorld(subject().world));
});

test('every number of a grid is checked, whatever holds it', () => {
  const place = { origin: [0, 0], width: 1, height: 1 };
  const wrong = [-1, 256, 0.5, Number.NaN, Number.POSITIVE_INFINITY, 2 ** 32, '1', 1n, true, {}];
  const { world, calls } = subject();
  for (const value of wrong) {
    refused(() => world.setFog(0, { ...place, tiles: [value] }));
    refused(() => world.setAmbient(0, { ...place, tiles: [0, 255, value] }));
    refused(() => world.setWalls(0, { ...place, bodies: [value] }));
    refused(() => world.setWalls(0, { ...place, sides: [0, 0, 0, value] }));
    refused(() => world.setWalls(0, { ...place, floors: [value] }));
    refused(() => world.setWalls(0, { ...place, bodies: [255], rounds: [value] }));
  }
  // A round body reaches no further than 8, and each tile has its number.
  for (const rounds of [[9], [255], Uint8Array.of(9), [], [6, 6]]) {
    refused(() => world.setWalls(0, { ...place, bodies: [255], rounds }));
  }
  for (const value of [undefined, null]) {
    refused(() => world.setFog(0, { ...place, tiles: [value] }));
    refused(() => world.setAmbient(0, { ...place, tiles: [0, value, 0] }));
  }
  refused(() => world.setFog(0, { ...place, tiles: Uint8Array.of(3) }));
  for (const value of [undefined, 0.5, Number.NaN, -(2 ** 31), 2 ** 31, '1', 1n, true]) {
    refused(() => world.setHeights({ ...place, values: [value] }));
  }
  refused(() => world.setHeights({ ...place, values: Int32Array.of(-(2 ** 31)) }));
  assert.deepEqual(calls, []);
});

test('grids reach the bindings as they were given', () => {
  for (const of of [(values) => values, (values) => Uint8Array.from(values)]) {
    const { renderer, world, calls } = subject();
    const place = { origin: [3, -4], width: 2, height: 1 };
    world.setCamera({ center: [0, 0] });
    world.setFog(0, { ...place, tiles: of([0, 2]) });
    world.setAmbient(0, { ...place, tiles: of([0, 1, 2, 253, 254, 255]) });
    world.setWalls(0, { ...place, bodies: of([1, 255]), sides: of([2, 3, 4, 5, 6, 7, 8, 9]), floors: of([10, 11]) });
    world.setWalls(1, { ...place, sides: of([2, 3, 4, 5, 6, 7, 8, 9]) });
    world.setWalls(2, { ...place, bodies: of([255, 1]), rounds: of([8, 0]) });
    world.setHeights({ ...place, values: [null, 2 ** 31 - 1] });
    renderer.submitWorld(world);
    const last = (name, level) => {
      const call = calls.find(([called, first]) => called === name && (level === undefined || first === level));
      return Array.from(call.at(-1));
    };
    assert.deepEqual(last('setFog'), [0, 2]);
    assert.deepEqual(last('setAmbient'), [0, 1, 2, 253, 254, 255]);
    assert.deepEqual(last('setWalls', 0), [1, 2, 3, 4, 5, 10, 255, 6, 7, 8, 9, 11]);
    assert.deepEqual(last('setWalls', 1), [0, 2, 3, 4, 5, 0, 0, 6, 7, 8, 9, 0]);
    assert.deepEqual(last('setWalls', 2), [255, 0, 0, 0, 0, 0, 8, 1, 0, 0, 0, 0, 0, 0]);
    assert.deepEqual(last('setHeights'), [-(2 ** 31), 2 ** 31 - 1]);
  }
});

test('a camera moves onto whole pixels', () => {
  const iso = { kind: 'isometric', tileWidth: 48, tileHeight: 24 };
  const pixels = {
    isometric: ([u, v], { tileWidth, tileHeight }) => [((u - v) * tileWidth) / 2, ((u + v) * tileHeight) / 2],
    'top-down': ([u, v], { tileSize }) => [u * tileSize, v * tileSize],
  };
  for (const projection of [iso, { ...iso, tileWidth: 31, tileHeight: 17 }, { kind: 'top-down', tileSize: 33 }]) {
    const { world } = subject({ projection });
    for (const zoom of [undefined, 1, 2, 1.1, 0.7, 8]) {
      const scale = Math.fround(zoom ?? 1);
      for (const center of [[0, 0], [17.013, 20.4], [-3.77, 900.123], [1_000_000.3, -2_000_000.7]]) {
        const camera = world.onWholePixels({ center, zoom, sampling: 'linear' });
        assert.deepEqual([camera.zoom, camera.sampling], [zoom, 'linear']);
        const [before, after] = [center, camera.center].map((at) =>
          pixels[projection.kind](at, projection).map((value) => value * scale),
        );
        for (const axis of [0, 1]) {
          assert.ok(Math.abs(after[axis] - before[axis]) < 0.501);
          // What the renderer takes for rounding near the origin.
          assert.ok(Math.abs(after[axis] - Math.round(after[axis])) < 1e-6);
        }
        world.setCamera(camera);
      }
    }
  }
  const { world } = subject({ projection: iso });
  assert.throws(() => world.onWholePixels({ center: [0, 0], zoom: Number.NaN }));
  assert.deepEqual(world.onWholePixels({ center: [1, 2], zoom: 0 }).center, [1, 2]);
  // A walk along a row of the screen that lies between two pixels stays on it.
  for (const [zoom, height, start] of [[1.5, 5, 10], [0.5, 5, 10], [2.5, 7, 84]]) {
    const up = height / 24;
    const rows = Array.from({ length: 241 }, (_, frame) => {
      const { center: [u, v] } = world.onWholePixels({ center: [frame / 60 + 0.5 - up, start - frame / 60 + 0.5 - up], zoom });
      return Math.round((u + v) * 12 * zoom);
    });
    assert.equal(new Set(rows).size, 1);
  }
  // Upwards on both sides of the origin, as in the renderer.
  const small = subject({ projection: { kind: 'top-down', tileSize: 1 } }).world;
  assert.deepEqual(small.onWholePixels({ center: [-2.5, 2.5] }).center, [-2, 3]);
});
