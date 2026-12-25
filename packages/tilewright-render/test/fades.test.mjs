// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// How Fades shows and hides the objects of a world.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { Fades } from '../dist/index.js';
import { fakeWorld, texture } from './fake-world.mjs';

const start = (options) => {
  const fake = fakeWorld();
  return { fake, world: fake.world, submit: fake.submit, fades: new Fades(fake.world, { millis: 100, ...options }) };
};
const object = (id, more = {}) => ({ id, tile: [1, 2], anchor: 'standing', texture, ...more });
const near = (value, wanted) => assert.ok(Math.abs(value - wanted) < 1e-9, `${value} is not ${wanted}`);

test('a new object appears, and one that is there only changes', () => {
  const { world, fades } = start();
  fades.show(object(1, { alpha: 0.8 }), 1000);
  assert.equal(world.get(1).alpha, 0);
  assert.equal(fades.frame(1025), true);
  near(world.get(1).alpha, 0.2);
  near(fades.part(1), 0.25);
  // Shown again it goes on, and shows its new self.
  fades.show(object(1, { alpha: 0.4, tile: [5, 5] }), 1050);
  near(world.get(1).alpha, 0.2);
  assert.deepEqual(world.get(1).tile, [5, 5]);
  assert.equal(fades.frame(1100), false);
  assert.equal(world.get(1).alpha, 0.4);
  fades.show(object(1), 1200);
  assert.deepEqual([world.get(1).alpha, fades.frame(1200)], [undefined, false]);
});

test('what goes is a picture that cannot be picked, until it is gone', () => {
  const { world, fades } = start();
  world.put(object(1));
  assert.equal(fades.hide(1, 1000), true);
  assert.equal(world.get(1).pickable, false);
  assert.equal(fades.hide(1, 1050), false, 'it goes on going');
  fades.frame(1075);
  near(world.get(1).alpha, 0.25);
  assert.equal(fades.frame(1100), false);
  assert.deepEqual([world.size, fades.part(1), fades.hide(1, 1100)], [0, 0, false]);
});

test('an object turns round from as far as it is, without a frame in between too', () => {
  const { world, fades } = start();
  fades.show(object(1), 0);
  fades.frame(60);
  fades.hide(1, 60);
  fades.frame(80);
  near(world.get(1).alpha, 0.4);
  fades.show(object(1), 90);
  near(world.get(1).alpha, 0.3);
  assert.equal(world.get(1).pickable, undefined);
  fades.hide(1, 100);
  fades.frame(100);
  near(world.get(1).alpha, 0.4);
  // Long over before anything was drawn: it begins anew.
  fades.show(object(1), 5000);
  assert.equal(world.get(1).alpha, 0);
});

test('without frames, as in a background tab, one frame settles everything', () => {
  const { world, fades } = start();
  world.put(object(1));
  fades.hide(1, 0);
  fades.show(object(2), 0);
  assert.equal(fades.frame(9000), false);
  assert.deepEqual([world.get(1), world.get(2).alpha], [undefined, 1]);
});

test('a shadow fades in few steps', () => {
  const { world, fades } = start({ shadowSteps: 2 });
  fades.show(object(1, { shadow: { height: 20, strength: 0.5 } }), 0);
  const seen = [];
  for (let now = 0; now <= 100; now += 10) {
    fades.frame(now);
    const { height, strength } = world.get(1).shadow;
    assert.equal(height, 20);
    if (seen.at(-1) !== strength) seen.push(strength);
  }
  assert.deepEqual(seen, [0, 0.25, 0.5]);
  fades.hide(1, 200);
  assert.equal(world.get(1).shadow.strength, 0.5);
  fades.frame(260);
  assert.equal(world.get(1).shadow.strength, 0.25);
});

test('other fields may change while an object fades', () => {
  const { world, fades } = start();
  fades.show(object(1), 0);
  world.update(1, { offset: [3, 4] });
  fades.frame(50);
  assert.deepEqual([world.get(1).offset, world.get(1).alpha], [[3, 4], 0.5]);
});

test('an object can take over from another, or do without a fade', () => {
  const { world, fades } = start();
  fades.show(object(1), 0);
  fades.frame(30);
  fades.show(object(2), 30, fades.remove(1));
  near(world.get(2).alpha, 0.3);
  assert.equal(world.get(1), undefined);
  fades.show(object(3), 30, 1);
  assert.equal(world.get(3).alpha, undefined);
  assert.deepEqual([fades.remove(3), fades.remove(3)], [1, 0]);
});

test('ghosts can be removed at once, without what appears', () => {
  const { world, fades } = start();
  for (const id of [1, 2]) world.put(object(id, { level: id }));
  fades.show(object(3, { level: 1 }), 0);
  fades.hide(1, 0);
  fades.hide(2, 0);
  fades.removeGhosts(({ level }) => level === 1);
  assert.deepEqual([1, 2, 3].map((id) => world.get(id) !== undefined), [false, true, true]);
  fades.removeGhosts();
  assert.deepEqual([world.size, world.get(3) !== undefined], [1, true]);
});

test('objects removed behind its back are forgotten', () => {
  const { world, fades } = start();
  fades.show(object(1), 0).show(object(2), 0);
  fades.frame(50);
  world.remove(1);
  fades.frame(60);
  assert.equal(world.size, 1);
  world.clear();
  fades.clear();
  fades.show(object(2), 60);
  assert.equal(world.get(2).alpha, 0);
  world.clear();
  fades.show(object(2), 90);
  assert.equal(world.get(2).alpha, 0, 'it is a new one');
});

test('without a time to fade, everything happens at once', () => {
  const { world, fades } = start({ millis: 0 });
  fades.show(object(1), 0);
  assert.equal(world.get(1).alpha, undefined);
  assert.equal(fades.hide(1, 0), true);
  assert.deepEqual([world.size, fades.frame(0)], [0, false]);
});

test('bad options, times and objects are refused, and leave no fade', () => {
  const invalid = { code: 'invalid-argument' };
  for (const options of [{ millis: -1 }, { millis: Number.NaN }, { shadowSteps: 0 }, { shadowSteps: 1.5 }]) {
    assert.throws(() => start(options), invalid);
  }
  const { world, fades } = start();
  assert.throws(() => fades.show(object(1), Number.NaN), invalid);
  assert.throws(() => fades.show(object(1), 0, 2), invalid);
  assert.throws(() => fades.show(object(1, { anchor: 'flying' }), 0), invalid);
  assert.deepEqual([world.size, fades.frame(0)], [0, false]);
  assert.throws(() => fades.frame(undefined), invalid);
});

test('an object drawn twice is drawn once while it is faded', () => {
  const { world, fades } = start();
  const twice = () => world.get(1).doubleDraw === true;
  const tree = object(1, { doubleDraw: true });
  const check = () => assert.ok(!twice() || (world.get(1).alpha ?? 1) === 1);
  fades.show(tree, 0);
  assert.equal(twice(), false);
  fades.frame(50);
  assert.equal(twice(), false);
  fades.frame(100);
  assert.deepEqual([twice(), world.get(1).alpha], [true, 1]);
  fades.hide(1, 200);
  check();
  fades.frame(250);
  assert.equal(twice(), false);
  // Back, away and back again on the way.
  fades.show(tree, 250);
  assert.equal(twice(), false);
  fades.hide(1, 270);
  fades.frame(280);
  assert.equal(twice(), false);
  fades.show(tree, 280);
  fades.frame(400);
  assert.equal(twice(), true);
  // Hidden and shown before anything faded.
  fades.hide(1, 500);
  fades.show(tree, 500);
  assert.deepEqual([twice(), world.get(1).pickable], [true, undefined]);
  // One that is not drawn twice stays so.
  fades.show(object(2), 500);
  fades.frame(700);
  assert.ok(!world.get(2).doubleDraw);
});

test('a ghost that the renderer refuses goes at once, and the submit is made without it', () => {
  const { fake, world, submit, fades } = start();
  world.put(object(1, { anchor: 'ground' })).put(object(2)).put(object(3));
  submit();
  fades.hide(1, 0);
  fades.show(object(4), 0);
  fades.frame(50);
  submit();
  // Its tile loses its ground: refused as long as object 1 is there.
  world.setHeights({ origin: [1, 2], width: 1, height: 1, values: [null] });
  let tries = 0;
  fake.fail = (calls) => {
    tries += 1;
    const [, , removed] = calls.findLast(([name]) => name === 'change') ?? [];
    return removed?.includes(1) ? undefined : new Error('invalid-world: no ground');
  };
  fades.frame(60);
  const calls = submit();
  assert.equal(tries, 2);
  assert.equal(calls.filter(([name]) => name === 'setHeights').length, 2, 'the heights are sent again');
  assert.deepEqual([1, 2, 3, 4].map((id) => world.get(id) !== undefined), [false, true, true, true]);
  assert.equal(world.size, 3);
  near(world.get(4).alpha, 0.6);
  fake.fail = undefined;
  assert.equal(fades.frame(100), false);
  assert.equal(world.size, 3);
  // Shown again it is an ordinary object.
  fades.show(object(1), 200);
  fades.frame(300);
  fake.fail = () => ((tries += 1), new Error('invalid-world: something else'));
  tries = 0;
  assert.throws(submit, { code: 'invalid-world' });
  assert.equal(tries, 1);
});

test('a refusal that is not about ghosts drops the changes as ever', () => {
  const { fake, world, submit, fades } = start();
  let tries = 0;
  world.put(object(1)).put(object(2));
  submit();
  fake.fail = () => ((tries += 1), new Error('invalid-world: bad'));
  world.update(2, { tile: [9, 9] });
  assert.throws(submit, { code: 'invalid-world' });
  assert.equal(tries, 1, 'without ghosts there is nothing else to try');
  fades.hide(1, 0);
  world.update(2, { tile: [9, 9] });
  assert.throws(submit, { code: 'invalid-world' });
  assert.equal(tries, 3);
  assert.deepEqual([world.size, world.get(1).pickable, world.get(2).tile], [2, undefined, [1, 2]]);
  // Busy keeps everything, the ghost too.
  fades.clear();
  fades.hide(1, 0);
  fake.fail = () => ((tries += 1), new Error('busy: a readback'));
  assert.throws(submit, { code: 'busy' });
  assert.deepEqual([tries, world.get(1).pickable], [4, false]);
});

test('an object has its own alpha when it goes, and fades as long as the defaults say', () => {
  const { world } = fakeWorld();
  const fades = new Fades(world);
  world.put(object(1, { alpha: 0.4, shadow: { height: 9 } }));
  fades.hide(1, 0);
  assert.equal(world.get(1).alpha, 0.4);
  const strengths = [];
  for (const now of [50, 125, 200, 249]) {
    assert.equal(fades.frame(now), true);
    near(world.get(1).alpha, 0.4 * (1 - now / 250));
    strengths.push(world.get(1).shadow.strength ?? 1);
  }
  assert.deepEqual(strengths, [1, 0.5, 0.25, 0.25]);
  assert.equal(fades.frame(250), false);
  assert.equal(world.size, 0);
});

test('an object that goes before a frame saw it whole is not drawn twice again', () => {
  const { fake, world, submit, fades } = start({ millis: 250 });
  // As the renderer does: art drawn twice must be opaque.
  fake.fail = () => {
    const { doubleDraw, alpha = 1 } = world.get(1) ?? {};
    return doubleDraw && alpha < 1 ? new Error('invalid-world: translucent') : undefined;
  };
  world.put(object(2));
  fades.show(object(1, { doubleDraw: true }), 0);
  fades.frame(240);
  submit();
  fades.hide(1, 256);
  fades.hide(2, 256);
  for (const now of [256, 272]) {
    fades.frame(now);
    assert.equal(world.get(1).doubleDraw, false);
    submit();
  }
  near(world.get(1).alpha, 1 - 16 / 250);
  near(world.get(2).alpha, 1 - 16 / 250);
});
