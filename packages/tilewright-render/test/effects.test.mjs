// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Effect files and effects in worlds against a fake binding: the numbers that
// are sent, and what is refused before anything is.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TilewrightError, TilewrightRenderer } from '../dist/index.js';

const texture = { id: 7, revision: 1, digest: 'ab'.repeat(32) };

function subject(options = {}) {
  const calls = [];
  const state = { calls };
  const log =
    (name) =>
    (...values) =>
      calls.push([name, ...values]);
  const names = ['discard', 'endEffects', 'moveEffects', 'removeEffect', 'setCamera', 'setEffect', 'setEffectStyle'];
  const binding = Object.fromEntries(names.map((name) => [name, log(name)]));
  const renderer = new TilewrightRenderer(
    {
      backend: 'webgl2',
      adapter: 'fake',
      maximumTextureSide: 8_192,
      createWorld: () => binding,
      submitWorld() {
        if (state.fail) {
          throw state.fail;
        }
      },
      createEffect(...values) {
        calls.push(['createEffect', ...values]);
        return { lengthMillis: undefined, longestLifeMillis: 900 };
      },
    },
    'effects',
    8,
    8,
  );
  state.renderer = renderer;
  state.world = renderer.world({ projection: { kind: 'top-down', tileSize: 16 }, ...options });
  state.submit = () => {
    calls.length = 0;
    renderer.submitWorld(state.world);
    return calls.filter(([name]) => name !== 'setCamera');
  };
  return state;
}

const least = { births: { burst: 3 }, life: [100, 200], size: [[0, 4]], color: [[0, '#01020304']] };
const file = (...emitters) => ({ format: 'tilewright.effect/1', still: 0, emitters });

const refused = (action, message) =>
  assert.throws(action, (error) => {
    assert.ok(error instanceof TilewrightError, String(error));
    assert.equal(error.code, 'invalid-argument');
    assert.match(error.message, message);
    return true;
  });

test('a file becomes the numbers the bindings read', () => {
  const { renderer, calls } = subject();
  const frames = [
    { x: 0, y: 0, width: 8, height: 8 },
    { x: 8, y: 0, width: 8, height: 8 },
    { x: 16, y: 0, width: 8, height: 8 },
  ];
  const effect = renderer.effect(
    {
      ...file(least, {
        // The emitter of `numbers_give_every_field_of_an_effect` in effects.rs.
        name: 'leaves',
        births: { per_second: 7.5, after: 20, lasts: 900 },
        life: [300, 700],
        from: { line: [1, -2, 30] },
        height: 5,
        out: [-0.5, 1.5],
        aim: { toward: [0, -1], spread: 0.25 },
        rise: [-3, 40],
        pull: 9,
        drag: 2,
        sway: { tiles: 0.5, per_second: 1.25 },
        spin: [-1, 2],
        ground: { bounce: 0.5 },
        shape: { art: 'leaf', frames: 3, millis: 50 },
        size: [[0, 7], [1, 2]],
        color: [[0, '#0a141e28']],
        shine: [[0.5, 1]],
        lit: true,
        carried: true,
      }),
      name: 'wind',
      still: 400,
    },
    { leaf: { texture, frames }, unused: { texture } },
  );
  assert.deepEqual([effect.name, effect.lengthMillis, effect.longestLifeMillis], ['wind', undefined, 900]);
  const [[, numbers, names, artNames, counts, records]] = calls;
  const first = [1, 3, 0, -1, 100, 200, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, -1, 0];
  const points = [1, 0, 4, 1, 0, 1, 2, 3, 4, 1, 0, 0];
  const second = [
    0, 7.5, 20, 900, 300, 700, 3, 1, -2, 30, 5, -0.5, 1.5, 1, 0, -1, 0.25, -3, 40, 9, 2, 0.5, 1.25, -1, 2, 2, 0.5, 4,
    3, 50, 5, 2, 0, 7, 1, 2, 1, 0, 10, 20, 30, 40, 1, 0.5, 1,
  ];
  assert.deepEqual([...numbers], [400, ...first, ...points, ...second]);
  assert.equal(names, '\nleaf');
  assert.equal(artNames, 'leaf');
  assert.deepEqual([...counts], [3]);
  const words = new Uint32Array(records.buffer);
  assert.equal(words.length, 3 * 17);
  assert.deepEqual([0, 1, 2].map((frame) => [...words.slice(frame * 17 + 4, frame * 17 + 8)]), [
    [0, 0, 8, 8],
    [8, 0, 8, 8],
    [16, 0, 8, 8],
  ]);
});

test('every way to start, to land and to look has its number', () => {
  const { renderer, calls } = subject();
  const at = (more, from, count) => {
    calls.length = 0;
    renderer.effect(file({ ...least, ...more }), { leaf: { texture } });
    return [...calls[0][1].slice(1 + from, 1 + from + count)];
  };
  assert.deepEqual(at({ births: { per_second: 2 } }, 0, 4), [0, 2, 0, -1]);
  assert.deepEqual(at({ births: { burst: 2, after: 9 } }, 0, 4), [1, 2, 9, -1]);
  assert.deepEqual(at({ from: 'point' }, 6, 4), [0, 0, 0, 0]);
  assert.deepEqual(at({ from: { disc: 2 } }, 6, 4), [1, 2, 0, 0]);
  assert.deepEqual(at({ from: { ring: 2 } }, 6, 4), [2, 2, 0, 0]);
  assert.deepEqual(at({ from: 'between' }, 6, 4), [4, 0, 0, 0]);
  assert.deepEqual(at({ ground: 'end' }, 25, 2), [0, 0]);
  assert.deepEqual(at({ ground: 'stay' }, 25, 2), [1, 0]);
  assert.deepEqual(at({ shape: 'spot' }, 27, 3), [0, 0, -1]);
  assert.deepEqual(at({ shape: 'ring' }, 27, 3), [1, 0, -1]);
  assert.deepEqual(at({ shape: { streak: 6 } }, 27, 3), [2, 6, -1]);
  assert.deepEqual(at({ shape: 'flake' }, 27, 3), [3, 0, -1]);
  assert.deepEqual(at({ shape: { art: 'leaf', frames: 1 } }, 27, 3), [4, 1, -1]);
  assert.deepEqual(at({ flat: true }, 30, 1), [2]);
});

test('a file that is not an effect is refused with the field', () => {
  const { renderer, calls } = subject();
  const emitter = (more, message) => refused(() => renderer.effect(file(least, { ...least, ...more })), message);
  refused(() => renderer.effect(null), /^effect: /);
  refused(() => renderer.effect({ ...file(least), format: 'tilewright.effect/2' }), /^format: /);
  refused(() => renderer.effect({ ...file(least), light: {} }), /^light: is not a field/);
  refused(() => renderer.effect({ format: 'tilewright.effect/1' }), /^emitters: /);
  refused(() => renderer.effect({ ...file(least), still: -1 }), /^still: /);
  refused(() => renderer.effect({ format: 'tilewright.effect/1', emitters: [least] }), /^still: /);
  refused(() => renderer.effect({ ...file(least), still: null }), /^still: /);
  emitter({ colour: [] }, /^emitters\[1\]\.colour: is not a field/);
  emitter({ births: { per_second: 1, burst: 1 } }, /^emitters\[1\]\.births: /);
  emitter({ births: { burst: 1, lasts: 5 } }, /^emitters\[1\]\.births\.lasts: is not a field/);
  emitter({ births: undefined }, /^emitters\[1\]\.births: /);
  emitter({ life: [1.5, 200] }, /^emitters\[1\]\.life: must be a whole number from 0 to 4294967295$/);
  emitter({ life: 100 }, /^emitters\[1\]\.life: /);
  emitter({ from: 'area' }, /^emitters\[1\]\.from: must be one of point, between, disc, ring, line$/);
  emitter({ out: [0, '1'] }, /^emitters\[1\]\.out: /);
  emitter({ aim: { toward: [1, 0] } }, /^emitters\[1\]\.aim: /);
  emitter({ size: [[0, 1, 2]] }, /^emitters\[1\]\.size: /);
  emitter({ size: undefined }, /^emitters\[1\]\.size: /);
  emitter({ color: [[0, '#fff']] }, /^emitters\[1\]\.color: /);
  emitter({ lit: 1 }, /^emitters\[1\]\.lit: /);
  emitter({ shape: { art: 'leaf', frames: 1 } }, /^emitters\[1\]\.shape: art leaf has no picture$/);
  emitter({ shape: { art: 'toString', frames: 1 } }, /^emitters\[1\]\.shape: /);
  emitter({ ground: 'halt' }, /^emitters\[1\]\.ground: must be one of end, stay, bounce$/);
  emitter({ shape: 'star' }, /^emitters\[1\]\.shape: must be one of spot, ring, flake, streak, art$/);
  // `null` is not the same as left out, whatever the field.
  for (const field of ['lit', 'flat', 'carried', 'shine', 'height', 'out', 'aim', 'name']) {
    emitter({ [field]: null }, new RegExp(`^emitters\\[1\\]\\.${field}: `));
  }
  emitter({ name: 5 }, /^emitters\[1\]\.name: must be a text$/);
  emitter({ births: { burst: 1, after: null } }, /^emitters\[1\]\.births: /);
  emitter({ shape: { art: 'a\nb', frames: 1 } }, /^emitters\[1\]\.shape: /);
  // JSON has no holes in lists, but a page can make them.
  emitter({ life: [, 200] }, /^emitters\[1\]\.life: must be a whole number/);
  emitter({ out: new Array(2) }, /^emitters\[1\]\.out: /);
  emitter({ from: { line: [1, , 3] } }, /^emitters\[1\]\.from/);
  emitter({ size: [, [0, 4]] }, /^emitters\[1\]\.size: a point is/);
  emitter({ color: new Array(1) }, /^emitters\[1\]\.color: a point is/);
  refused(() => renderer.effect({ ...file(), emitters: [, least] }), /^emitters\[0\]: /);
  assert.deepEqual(calls, []);
});

test('art without a picture is refused by its name', () => {
  const { renderer, calls } = subject();
  const leaf = file({ ...least, shape: { art: 'leaf', frames: 2 } });
  const given = (art, message) => refused(() => renderer.effect(leaf, art), message);
  for (const picture of [undefined, null, {}, { texture: undefined }, { texture: null }, 'leaf']) {
    given({ leaf: picture }, /^emitters\[0\]\.shape: art leaf has no picture$/);
  }
  given({ leaf: { texture } }, /^emitters\[0\]\.shape: art leaf has 1 of 2 frames$/);
  given({ leaf: { texture, frames: null } }, /^emitters\[0\]\.shape: the frames of art leaf must be a list$/);
  const frame = { x: 0, y: 0, width: 8, height: 8 };
  for (const missing of [undefined, null, 0, 'a']) {
    const frames = [frame, missing];
    given({ leaf: { texture, frames } }, /^emitters\[0\]\.shape: frame 1 of art leaf must be an object$/);
  }
  given({ leaf: { texture, frames: [frame, , frame] } }, /frame 1 of art leaf must be an object$/);
  given(null, /^art: /);
  assert.deepEqual(calls, []);
});

test('an effect of another renderer is refused', () => {
  const [one, other] = [subject(), subject()];
  const effect = other.renderer.effect(file(least));
  refused(() => one.world.setEffect(1, { effect, position: [0, 0] }), /^effect: the effect belongs to another renderer$/);
  other.world.setEffect(1, { effect, position: [0, 0] });
  other.renderer.world({ projection: { kind: 'top-down', tileSize: 16 } }).setEffect(1, { effect, position: [0, 0] });
  assert.deepEqual(one.submit(), []);
});

test('a height just below the ground is on it', () => {
  const { renderer, world, submit } = subject();
  const effect = renderer.effect(file(least));
  world.setEffect(1, { effect, position: [1, 2], height: -1e-12, to: { position: [3, 4], height: -0.9 } });
  world.setEffect(2, { effect, position: [2 ** 40, -(2 ** 40)], height: 4_096 });
  const places = submit().map(([, , , place]) => [...place]);
  assert.deepEqual(places, [
    [1, 2, 0, 3, 4, 0],
    [2 ** 40, -(2 ** 40), 4_096],
  ]);
});

test('effects are sent once, replaced and taken away', () => {
  const { renderer, world, submit } = subject({ effectStyle: { amount: 0.5 } });
  const effect = renderer.effect(file(least));
  world.setEffect(3, { effect, position: [1.5, 2.5] });
  world.setEffect(4, {
    effect,
    position: [1, 2],
    height: 8,
    to: { position: [3, 4], height: 9 },
    level: -1,
    surface: 2,
    overhead: true,
    over: true,
    rank: 5,
    subLayer: -6,
    startMillis: 100,
    endMillis: 200,
    seed: 11,
    importance: 7,
  });
  const [style, one, two] = submit();
  assert.deepEqual(style, ['setEffectStyle', 0.5, false]);
  const plain = ([name, id, binding, place, ...rest]) => [name, id, binding.longestLifeMillis, [...place], ...rest];
  assert.deepEqual(plain(one), ['setEffect', 3, 900, [1.5, 2.5, 0], 0, 0, false, false, 0, 0, 0, -1, 3, 0]);
  assert.deepEqual(plain(two), ['setEffect', 4, 900, [1, 2, 8, 3, 4, 9], -1, 2, true, true, 5, -6, 100, 200, 11, 7]);
  assert.deepEqual(submit(), []);
  world.setEffect(3, { effect, position: [9, 9] }).setEffect(3, null).setEffectStyle({ still: true });
  assert.deepEqual(submit(), [
    ['removeEffect', 3],
    ['setEffectStyle', 1, true],
  ]);
});

test('an effect waits while the renderer is busy and goes when it is refused', () => {
  const state = subject();
  const { renderer, world, submit } = state;
  world.setEffect(1, { effect: renderer.effect(file(least)), position: [0, 0] });
  state.fail = new Error('busy: reading back');
  assert.throws(submit);
  state.fail = undefined;
  assert.equal(submit().length, 1);
  world.setEffect(1, null);
  state.fail = new Error('invalid-world: no');
  assert.throws(submit);
  state.fail = undefined;
  assert.deepEqual(submit(), []);
});

test('moves of a frame are one call and one step for each effect', () => {
  const state = subject();
  const { renderer, world, submit } = state;
  const effect = renderer.effect(file(least));
  world.setEffect(1, { effect, position: [0, 0] }).setEffect(2, { effect, position: [0, 0] });
  submit();
  const plain = (calls) => calls.map(([name, ...values]) => [name, ...values.map((value) => [...value])]);
  const no = Number.NaN;
  world.moveEffect(1, { position: [1.5, 2.5] });
  world.moveEffect(2, { position: [1, 1], height: 5, to: { position: [2, 3] }, level: -1, surface: 4, jump: true });
  // Clocks may be dates, which need more than 32 bits.
  const end = 1_700_000_000_900;
  world.moveEffect(2, { position: [3, 4], level: 2, subLayer: -7 }).endEffect(2, end).endEffect(2, end + 50);
  const sent = [
    ['moveEffects', [1, 1.5, 2.5, no, no, no, no, no, no, no, 0, 2, 3, 4, 5, 2, 3, 0, 2, 0, -7, 1]],
    ['endEffects', [2], [end]],
  ];
  // They wait while the renderer is busy.
  state.fail = new Error('busy: reading back');
  assert.throws(submit);
  state.fail = undefined;
  assert.deepEqual(plain(submit()), sent);
  assert.deepEqual(submit(), []);

  // A new effect knows nothing of earlier steps, and a refusal drops them.
  world.moveEffect(1, { position: [1, 1] }).endEffect(1, 5).setEffect(1, null);
  assert.deepEqual(submit(), [['removeEffect', 1]]);
  world.moveEffect(2, { position: [1, 1] }).endEffect(2, 5);
  state.fail = new Error('invalid-world: no');
  assert.throws(submit);
  state.fail = undefined;
  assert.deepEqual(submit(), []);
});

test('a bad place or style changes nothing', () => {
  const { renderer, world, submit } = subject();
  const effect = renderer.effect(file(least));
  const place = (more, message) => refused(() => world.setEffect(1, { effect, position: [0, 0], ...more }), message);
  refused(() => world.setEffect(-1, null), /effect id/);
  place({ effect: file(least) }, /^effect: /);
  place({ position: [0] }, /position/);
  place({ position: [Number.NaN, 0] }, /position/);
  place({ position: [1e300, 0] }, /^effect position: /);
  place({ height: '1' }, /height/);
  place({ height: -1 }, /^effect height: must be from 0 to 4096$/);
  place({ height: 4_097 }, /^effect height: /);
  place({ to: { position: 3 } }, /to position/);
  place({ to: { position: [0, -1e13] } }, /^to position: /);
  place({ to: { position: [0, 0], height: -5 } }, /^to height: /);
  place({ to: null }, /^to: /);
  refused(() => world.setEffect(1, undefined), /^effect: must be an object, or null/);
  place({ level: 40_000 }, /level/);
  place({ surface: -1 }, /surface/);
  place({ rank: 1.5 }, /rank/);
  place({ overhead: 'yes' }, /overhead/);
  place({ over: 1 }, /^over\b/);
  place({ startMillis: -1 }, /startMillis/);
  place({ endMillis: 0.5 }, /endMillis/);
  place({ position: new Array(2) }, /^effect position: /);
  place({ position: [, 4] }, /^effect position: /);
  place({ to: { position: [4, ,] } }, /^to position: /);
  // Only undefined is left out.
  const more = ['level', 'surface', 'overhead', 'over', 'rank', 'subLayer'];
  more.push('startMillis', 'endMillis', 'seed', 'importance');
  for (const field of more) {
    place({ [field]: null }, new RegExp(`^${field}\\b`));
  }
  place({ importance: 256 }, /importance/);
  const move = (more, message) => refused(() => world.moveEffect(1, { position: [0, 0], ...more }), message);
  refused(() => world.moveEffect(-1, { position: [0, 0] }), /effect id/);
  refused(() => world.moveEffect(1, null), /^move: must be an object$/);
  move({ position: [0, Number.NaN] }, /^move position: /);
  move({ height: 4_097 }, /^move height: /);
  move({ height: null }, /^move height: /);
  move({ to: { position: [0] } }, /^to position: /);
  move({ level: 0.5 }, /level/);
  move({ surface: -1 }, /surface/);
  move({ level: 0, surface: null }, /surface/);
  move({ subLayer: null }, /subLayer/);
  move({ jump: 1 }, /jump/);
  refused(() => world.endEffect(-1, 5), /effect id/);
  refused(() => world.endEffect(1, -1), /clockMillis/);
  refused(() => world.endEffect(1), /clockMillis/);
  refused(() => world.setEffectStyle({ amount: 1.1 }), /amount/);
  refused(() => world.setEffectStyle({ still: 'yes' }), /still/);
  refused(() => world.setEffectStyle({ amount: null }), /^amount: /);
  refused(() => world.setEffectStyle({ still: null }), /^still: /);
  for (const style of [null, undefined, 5]) {
    refused(() => world.setEffectStyle(style), /^effectStyle: must be an object$/);
  }
  refused(() => subject({ effectStyle: null }), /^effectStyle: must be an object$/);
  assert.deepEqual(submit(), []);
  const nothing = Object.fromEntries(more.map((field) => [field, undefined]));
  world.setEffect(1, { effect, position: [0, 0], ...nothing }).setEffectStyle({ amount: undefined });
  const [, , , , ...sent] = submit().find(([name]) => name === 'setEffect');
  assert.deepEqual(sent, [0, 0, false, false, 0, 0, 0, -1, 1, 0]);
});
