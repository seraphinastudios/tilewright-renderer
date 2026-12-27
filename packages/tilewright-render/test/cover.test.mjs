// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// What a World packs of what lies on it, and what a TileWindow sends of its land
// while it walks.

import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TileWindow } from '../dist/index.js';
import { fakeWorld, texture } from './fake-world.mjs';

const invalid = { code: 'invalid-argument' };
const limit = { code: 'limit-exceeded' };
const HEAD_BYTES = 53 * 4;
const SNOW = [198, 207, 219, 211, 218, 228, 220, 226, 235, 176, 176, 178];
const none = (count) => new Array(count).fill(0);
const ground = (id, more = {}) => ({ id, tile: [id, 0], anchor: 'ground', texture, ...more });
const face = {
  texture,
  corners: [[0, 0, 9], [1, 0, 9], [1, 1, 9], [0, 1, 9]],
  uvs: [[0, 0], [1, 0], [1, 1], [0, 1]],
};
const named = (calls) => new Map(calls.map(([name, ...values]) => [name, values]));
const kindOf = (record) => new DataView(record.buffer, record.byteOffset).getUint32(52 * 4, true);
const kinds = { yard: {}, paving: { joints: 'dark', holds: 200, trodden: 9 }, roof: { joints: 'rows', soft: 0 } };
const YARD = [255, 0, 100, 0, 78, 24, 0];
const PAVING = [200, 1, 40, 122, 16, 24, 9];
const ROOF = [255, 2, 24, 126, 28, 0, 0];

test('kinds, look and amounts go in one buffer', () => {
  const { world, submit } = fakeWorld();
  world.setCoverKinds(kinds).setCover([{ least: 31, most: 204 }, { least: 1, most: 2 }]);
  const [cover, ...rest] = submit();
  assert.deepEqual(rest, []);
  assert.deepEqual([cover[0], [...cover[1]]], ['setCover', [31, 204, 1, 2, ...none(12), ...SNOW, ...YARD, ...PAVING, ...ROOF]]);
  assert.deepEqual(submit(), []);
  world.setCoverLook({ rim: '#010203', pressed: '#0A0B0C' }).setCover([]);
  world.setCoverKinds({ sand: { patchShare: 178, grainShare: 0 }, paving: {} });
  assert.deepEqual([...submit()[0][1]], [
    ...none(16), 1, 2, 3, ...SNOW.slice(3, 9), 10, 11, 12, ...YARD, ...YARD, ...ROOF, 255, 0, 178, 0, 0, 24, 0,
  ], 'a kind keeps its place');
  world.setCover(null);
  assert.deepEqual(submit(), [['removeCover']]);
  // Its kinds and colours stay for when something lies again.
  world.setCover([{ least: 7, most: 8 }]);
  assert.deepEqual([...submit()[0][1]], [
    7, 8, ...none(14), 1, 2, 3, ...SNOW.slice(3, 9), 10, 11, 12, ...YARD, ...YARD, ...ROOF, 255, 0, 178, 0, 0, 24, 0,
  ]);
  world.setCoverLook({});
  assert.deepEqual([...submit()[0][1].slice(16, 28)], SNOW);
});

test('objects carry the number of their kind', () => {
  const { world, submit } = fakeWorld();
  const flagged = { ...ground(3), anchor: 'standing', texture: undefined, faces: [face] };
  assert.throws(() => world.put(ground(1, { cover: 'yard' })), invalid, 'the kinds come first');
  world.setCoverKinds(kinds);
  world.put(ground(1, { cover: 'yard' })).put(ground(2)).put({ ...flagged, cover: 'roof' });
  const kind = () => {
    const [records] = named(submit()).get('change');
    const [each, all] = [HEAD_BYTES + 17 * 4, []];
    for (let at = 0; at < records.length && all.length < 3; at += each) all.push(kindOf(records.subarray(at)));
    return all;
  };
  assert.deepEqual(kind(), [1, 0, 3]);
  const block = { kind: 'block', heights: [9, 9, 9, 9], material: { texture, rise: 32 } };
  world.put({ id: 4, tile: [4, 0], anchor: 'standing', shapes: [block], cover: 'roof' });
  assert.equal(kindOf(named(submit()).get('change')[0]), 3, 'with shapes too');
  world.update(1, { cover: 'paving' });
  assert.deepEqual(kind(), [2]);
  world.setCoverKinds({ yard: { holds: 9 }, wall: {} }).update(1, { cover: 'yard' }).update(2, { cover: 'wall' });
  assert.deepEqual(kind(), [1, 4], 'a changed kind keeps its number');
  world.update(1, { cover: undefined });
  assert.deepEqual(kind(), [0]);
  for (const wrong of [
    { cover: 'lawn' },
    { cover: '' },
    { cover: 'yard', water: {} },
    { cover: 'yard', emissive: true },
    { cover: 'yard', anchor: 'standing' },
  ]) {
    assert.throws(() => world.put(ground(4, wrong)), invalid, JSON.stringify(wrong));
  }
});

test('wrong kinds, looks and amounts are refused and leave nothing', () => {
  const { world, submit } = fakeWorld();
  for (const wrong of [
    { patchShare: 99 },
    { joints: 'dark', jointShare: 121 },
    { jointShare: 78, grainShare: 0 },
    { joints: 'toString' },
    { holds: 256 },
    { soft: 1.5 },
    { trodden: -1 },
  ]) {
    assert.throws(() => world.setCoverKinds({ yard: wrong }), invalid, JSON.stringify(wrong));
  }
  // Although no ground of it is there, and by its name.
  assert.throws(() => world.setCoverKinds({ paving: { patchShare: 99 } }), { ...invalid, message: /shares of paving/ });
  const many = (count) => Object.fromEntries(Array.from({ length: count }, (_, at) => [`kind ${at}`, {}]));
  assert.throws(() => world.setCoverKinds(many(16)), limit);
  for (const rim of ['#fff', 'white', '#1234567', 5]) {
    assert.throws(() => world.setCoverLook({ rim }), invalid, String(rim));
  }
  assert.throws(() => world.setCover([{ least: 0, most: 256 }]), invalid);
  assert.throws(() => world.setCover([{ least: 0 }]), invalid);
  assert.throws(() => world.setCover(new Array(9).fill({ least: 0, most: 1 })), limit);
  assert.deepEqual(submit(), []);
  world.setCoverKinds(many(15));
});

const place = { origin: [-3, 5], width: 2, height: 1 };

test('land has 16 numbers a tile, with what is left out filled in', () => {
  const { world, submit } = fakeWorld();
  world.setCoverLand(0, place).setCoverLand(-2, {
    ...place,
    open: [7, null],
    openAbove: [8, 9],
    areas: [1, 2, 3, 4],
    second: [10, 11, 12, 13, 0, 0, 0, 0],
    place: [20, 21, 22, 23, 0, 0, 0, 0],
    placeAbove: Uint8Array.of(30, 31, 32, 33, 0, 0, 0, 0),
  });
  const [plain, full] = submit();
  const open = [255, 255, 0, 0, 0, 0, 0, 0, ...new Array(8).fill(128)];
  assert.deepEqual([...plain.slice(0, 6), [...plain[6]]], ['setCoverLand', 0, -3, 5, 2, 1, [...open, ...open]]);
  assert.deepEqual(full.slice(1, 6), [-2, -3, 5, 2, 1]);
  const known = [7, 8, 1, 2, 10, 11, 12, 13, 20, 21, 22, 23, 30, 31, 32, 33];
  assert.deepEqual([...full[6]], [...known, 0, 0, 255, ...none(13)]);
  world.setCoverLand(0, null);
  assert.deepEqual(submit(), [['removeCoverLand', 0]]);
  for (const wrong of [
    { open: [1] },
    { open: [1, undefined] },
    { open: [1, 256] },
    { openAbove: [1, null] },
    { areas: [0, 0, 0, 8] },
    { areas: [0, 0] },
    { second: [0, 0, 0, 0] },
    { place: none(7) },
    { width: -1 },
    { origin: [Number.NaN, 0] },
  ]) {
    assert.throws(() => world.setCoverLand(0, { ...place, ...wrong }), invalid, JSON.stringify(wrong));
  }
  assert.throws(() => world.setCoverLand(0, { ...place, width: 4096, height: 4096 }), limit);
  assert.throws(() => world.setCoverLand(40_000, place), invalid);
  assert.deepEqual(submit(), []);
});

test('parts go together in one call after the lands, and a new land drops those before it', () => {
  const { world, submit } = fakeWorld();
  const area = { origin: [-4, 0], width: 9, height: 8 };
  const part = (open, more = {}) => ({ area, ...place, open: [open, open], ...more });
  world.setCoverPart(1, part(1)).setCoverPart(0, part(2)).setCoverLand(1, place).setCoverPart(1, part(3));
  world.setCoverPart(1, part(4, { width: 1, open: [4] }));
  const [land, parts, ...rest] = submit();
  assert.deepEqual([land[0], parts[0], rest], ['setCoverLand', 'setCoverParts', []]);
  assert.deepEqual([...parts[1]], [
    0, -4, 0, 9, 8, -3, 5, 2, 1,
    1, -4, 0, 9, 8, -3, 5, 2, 1,
    1, -4, 0, 9, 8, -3, 5, 1, 1,
  ]);
  assert.deepEqual([0, 16, 32, 48, 64].map((at) => parts[2][at]), [2, 2, 3, 3, 4]);
  assert.equal(parts[2].length, 80);
  assert.deepEqual(submit(), []);
  world.setCoverPart(0, part(1)).setCoverLand(0, null);
  assert.deepEqual(submit(), [['removeCoverLand', 0]]);
  for (const origin of [[-5, 5], [4, 5], [-3, -1], [-3, 8]]) {
    assert.throws(() => world.setCoverPart(0, part(1, { origin })), invalid, String(origin));
  }
  // Of several, none is laid if one is wrong.
  assert.throws(() => world.setCoverPart(0, [part(1), part(256)]), invalid);
  assert.deepEqual(submit(), []);
  world.setCoverPart(0, [part(1), part(2)]).setCoverPart(0, []);
  const [[, , tiles]] = submit();
  assert.deepEqual([0, 16, 32, 48].map((at) => tiles[at]), [1, 1, 2, 2]);
  world.setCoverPart(0, part(1, { origin: [40, 40], width: 0, open: [] }));
  assert.equal(submit()[0][2].length, 0, 'one without tiles only names the area');
});

test('the parts of one submit hold no more tiles than a land may', () => {
  const { world, submit } = fakeWorld();
  const large = (height) => ({ origin: [0, 0], width: 2048, height });
  const part = (height) => ({ ...large(height), area: large(2048) });
  world.setCoverPart(0, part(1024)).setCoverPart(1, part(1023));
  assert.throws(() => world.setCoverPart(2, part(2)), limit);
  assert.throws(() => world.setCoverPart(2, [part(1), part(1)]), limit);
  world.setCoverPart(2, part(1));
  assert.equal(submit()[0][1].length, 3 * 9);
  // A whole land drops those of its level, and a submit all.
  world.setCoverPart(0, part(2048)).setCoverLand(0, null).setCoverPart(1, part(2048));
});

test('a refused submit drops all of it, and a busy one keeps it', () => {
  const fake = fakeWorld();
  const { world, submit } = fake;
  world.setCoverKinds({ yard: {} }).setCover([{ least: 1, most: 2 }]);
  submit();
  const change = () => {
    world.setCoverKinds({ roof: {} }).setCover([{ least: 3, most: 4 }]);
    world.setCoverPart(0, { ...place, area: place });
  };
  change();
  fake.fail = new Error('busy: reading');
  assert.throws(submit, { code: 'busy' });
  fake.fail = undefined;
  assert.deepEqual(submit().map(([name]) => name), ['setCover', 'setCoverParts']);
  world.setCoverKinds({ wall: {} });
  world.setCoverPart(0, { ...place, area: place });
  fake.fail = new Error('invalid-world: refused');
  assert.throws(submit, { code: 'invalid-world' });
  fake.fail = undefined;
  assert.deepEqual(submit(), []);
  assert.throws(() => world.put(ground(1, { cover: 'wall' })), invalid);
  world.setCoverKinds({ post: {} }).put(ground(1, { cover: 'post' }));
  const calls = named(submit());
  assert.equal(calls.get('setCover')[0].length, 28 + 3 * 7);
  assert.equal(kindOf(calls.get('change')[0]), 3);
});

/** What the renderer makes of the calls: the tiles of each level's land. */
function follower() {
  const lands = new Map();
  const lay = (land, bytes, [x, y, width, height]) => {
    for (let at = 0; at < width * height; at += 1) {
      land.set(`${x + (at % width)} ${y + Math.floor(at / width)}`, bytes.slice(at * 16, at * 16 + 16).join());
    }
    return land;
  };
  const inside = ([x, y, width, height]) => ([key]) => {
    const [column, row] = key.split(' ').map(Number);
    return column >= x && row >= y && column < x + width && row < y + height;
  };
  return {
    lands,
    take(calls) {
      let bytes = 0;
      for (const [name, ...values] of calls) {
        if (name === 'setCoverLand') {
          lands.set(values[0], lay(new Map(), values[5], values.slice(1, 5)));
          bytes += values[5].length;
        } else if (name === 'removeCoverLand') {
          lands.delete(values[0]);
        } else if (name === 'setCoverParts') {
          let from = 0;
          for (let head = 0; head < values[0].length; head += 9) {
            const [level, ...places] = values[0].slice(head, head + 9);
            const count = places[6] * places[7] * 16;
            const kept = new Map([...lands.get(level)].filter(inside(places.slice(0, 4))));
            lands.set(level, lay(kept, values[1].slice(from, from + count), places.slice(4)));
            from += count;
          }
          assert.equal(from, values[1].length);
          bytes += from;
        }
      }
      return bytes;
    },
  };
}

const sorted = (land) => [...land].sort(([one], [other]) => (one < other ? -1 : 1));
const mapped = new Map();
let seed = 7;
const random = (count) => {
  seed = (seed * 48_271) % 2_147_483_647;
  return seed % count;
};
/** A map without end whose tiles change now and then. */
const tileOf = (x, y) => {
  const key = `${x} ${y}`;
  if (!mapped.has(key)) mapped.set(key, random(9) === 0 ? null : random(256));
  return mapped.get(key);
};
const listsOf = (window) => {
  const [left, top] = window.origin;
  const at = (tile) => [left + (tile % window.width), top + Math.floor(tile / window.width)];
  const open = Array.from({ length: window.size }, (_, tile) => tileOf(...at(tile)));
  return { open, second: open.flatMap((value) => [1, 2, 3, 4].map((corner) => (value ?? 0) >> corner)) };
};

test('a window that walks sends the edges and what changed, and the land is as if sent whole', () => {
  const options = { width: 24, height: 20, step: 4, center: [0, 0] };
  const [walks, whole] = [fakeWorld(), fakeWorld()];
  const [window, all] = [walks, whole].map(({ world }) => new TileWindow(world, options));
  const [seen, wanted] = [follower(), follower()];
  let center = [0, 0];
  let [least, most] = [Infinity, 0];
  const ways = [[0, 0], [5, 0], [0, 5], [5, 5], [-5, 5], [-9, -5], [0, 0], [5, -5], [200, 0], [-5, 0], [0, -30], [1, 1]];
  for (let step = 0; step < 60; step += 1) {
    const [x, y] = ways[step % ways.length];
    center = [center[0] + x, center[1] + y];
    window.follow(center);
    all.follow(center);
    const changed = Array.from({ length: random(3) }, () => ({
      origin: [center[0] - 16 + random(32), center[1] - 14 + random(28)],
      width: 1 + random(3),
      height: 1 + random(2),
    }));
    for (const { origin, width, height } of changed) {
      for (let at = 0; at < width * height; at += 1) {
        mapped.set(`${origin[0] + (at % width)} ${origin[1] + Math.floor(at / width)}`, random(200));
      }
    }
    window.setCoverLand(0, listsOf(window), step === 0 ? undefined : changed);
    assert.equal(all.setCoverLand(0, listsOf(all)), true);
    const sent = seen.take(walks.submit());
    assert.equal(wanted.take(whole.submit()), 480 * 16);
    assert.deepEqual(sorted(seen.lands.get(0)), sorted(wanted.lands.get(0)), `step ${step}`);
    if (sent > 0) [least, most] = [Math.min(least, sent), Math.max(most, sent)];
  }
  assert.deepEqual([least < 200, most], [true, 480 * 16]);
});

test('a window names the land of an area, and sends nothing if nothing changed', () => {
  const fake = fakeWorld();
  const window = new TileWindow(fake.world, { width: 6, height: 4, step: 2, center: [3, 2] });
  const lists = { open: Array.from({ length: 24 }, (_, at) => at) };
  const seen = follower();
  const tiles = () => {
    seen.take(fake.submit());
    return sorted(seen.lands.get(1)).map(([key, bytes]) => [key, Number.parseInt(bytes, 10)]);
  };
  const area = { origin: [1, 1], width: 2, height: 2 };
  assert.equal(window.setCoverLand(1, lists, [], area), true, 'the first time');
  assert.deepEqual(tiles(), [['1 1', 7], ['1 2', 13], ['2 1', 8], ['2 2', 14]]);
  assert.equal(window.setCoverLand(1, lists, [], area), false);
  assert.equal(window.setCoverLand(1, lists, [{ origin: [0, 0], width: 1, height: 1 }], area), false, 'beside the area');
  assert.equal(window.setCoverLand(1, lists, [], { ...area, width: 1 }), true, 'a smaller area');
  assert.deepEqual(tiles(), [['1 1', 7], ['1 2', 13]]);
  assert.equal(window.setCoverLand(1, lists, undefined, { ...area, width: 1 }), true, 'all of it');
  assert.equal(window.setCoverLand(1, null), true);
  assert.equal(window.setCoverLand(1, null), false);
  assert.deepEqual(fake.submit(), [['removeCoverLand', 1]]);
  assert.equal(window.setCoverLand(1, lists, []), true, 'after it was taken away');
  assert.equal(fake.submit()[0][0], 'setCoverLand');
  assert.throws(() => window.setCoverLand(1, { open: [1] }, []), invalid);
  assert.throws(() => window.setCoverLand(1, lists, [{ origin: [0.5, 0], width: 1, height: 1 }]), invalid);
  // What was refused is not remembered.
  window.follow([13, 2]);
  assert.throws(() => window.setCoverLand(1, { open: new Array(24).fill(-1) }, []), invalid);
  assert.equal(window.setCoverLand(1, lists, []), true);
});

test('a window whose step has a wrong number in one of its edges sends none of them', () => {
  const fake = fakeWorld();
  const window = new TileWindow(fake.world, { width: 12, height: 12, step: 2, center: [6, 6] });
  const open = new Array(144).fill(9);
  window.setCoverLand(0, { open });
  fake.submit();
  // New rows go first, then new columns: a wrong number in one of these, and of those.
  window.follow([10, 10]);
  assert.deepEqual(window.origin, [4, 4]);
  for (const wrong of [11, 132]) {
    assert.throws(() => window.setCoverLand(0, { open: open.with(wrong, 256) }, []), invalid);
    assert.deepEqual(fake.submit(), []);
  }
  window.follow([6, 6]);
  assert.equal(window.setCoverLand(0, { open }, []), false, 'all of it is there still');
});

test('after a refused submit a window sends its land whole', () => {
  const fake = fakeWorld();
  const window = new TileWindow(fake.world, { width: 6, height: 4, step: 2, center: [3, 2] });
  const lists = { open: new Array(24).fill(9) };
  const names = () => fake.submit().map(([name]) => name);
  window.setCoverLand(0, lists);
  names();
  window.follow([5.5, 2]);
  assert.equal(window.setCoverLand(0, lists, []), true);
  fake.fail = new Error('invalid-world: refused');
  assert.throws(names, { code: 'invalid-world' });
  fake.fail = undefined;
  window.forget();
  assert.equal(window.setCoverLand(0, lists, []), true);
  assert.deepEqual(names(), ['setCoverLand']);
  window.forget();
  assert.deepEqual(names(), ['removeCoverLand']);
});
