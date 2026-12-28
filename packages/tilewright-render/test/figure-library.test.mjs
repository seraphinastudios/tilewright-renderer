// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Figure files, how a look becomes layers, and what the library makes and
// forgets within its limits, against a fake renderer and clock. The browser
// half is in test/figures.test.mjs.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { inflateSync } from 'node:zlib';
import { readFigureFile, readFigurePart, resolveLook } from '../dist/figure-file.js';
import { FigureLibrary, TilewrightError, checkFigureFile } from '../dist/index.js';
import { pngOf } from './png.mjs';

const coded = (code) => (error) => error instanceof TilewrightError && error.code === code;
const facings = (entry) => Array(8).fill([entry]);
const worn = (place, more = {}) => ({
  place,
  areas: ['cloth'],
  art: { human: { frames: { stand: facings([0, 0, 0, 2, 2, 1, 1]) } } },
  ...more,
});

/** Art of one frame with a point named `tip`. */
const pointed = (sheet, tip) => ({
  frames: { stand: facings([sheet, 0, 0, 2, 2, 1, 1]) },
  points: { tip: { stand: facings(tip) } },
});

const pngOfSide = (side) => pngOf({ width: side, height: 16, type: 6, data: new Uint8Array(side * 64) });
const PNG = pngOfSide(16);
const blobOf = (bytes) => ({ arrayBuffer: async () => new Uint8Array(bytes).buffer });

const file = () => ({
  format: 'tilewright.figure/1',
  frame: [8, 10],
  feet: [4, 9.5],
  sheets: [
    { size: [16, 16], color: 'a.png', guide: 'a.guide.png' },
    { size: [16, 16], color: 'ring.png' },
  ],
  actions: { stand: { millis: [500] }, wave: { millis: [100, 200], mode: 'once' } },
  rest: 'stand',
  places: [
    { name: 'back', lift: [3, 0, -3, -3, -3, 0, 3, 3] },
    { name: 'hair', lift: 1 },
    { name: 'head', lift: 2, plain: 'cap' },
    { name: 'light' },
    { name: 'shield' },
    { name: 'weapon' },
    { name: 'left_ring' },
    { name: 'right_ring' },
  ],
  bodies: {
    man: {
      build: 'human',
      areas: ['leather'],
      art: {
        frames: { stand: facings([0, 0, 0, 4, 8, 2, 1]) },
        points: { hand: { stand: facings([1, 5, 1]) }, eyes: { stand: facings([4, 2, 1]) } },
      },
    },
    // Waves, and shows only when it faces the viewer.
    ox: {
      build: 'cow',
      areas: [],
      art: {
        frames: {
          stand: facings(null).with(3, [[0, 0, 0, 4, 8, 2, 1]]),
          wave: Array(8).fill([[0, 0, 0, 4, 8, 2, 1], null]),
        },
        points: { hand: { stand: facings([2, 2, 0]) } },
      },
    },
  },
  shapes: {
    cap: worn('head'),
    helmet: worn('head', { takes: ['hair'] }),
    braid: worn('hair'),
    sword: worn('weapon'),
    sword_two_hands: worn('weapon', { takes: ['shield', 'light'] }),
    round_shield: worn('shield', { takes: ['light'], instead: 'round_shield_back' }),
    round_shield_back: worn('back'),
    lamp: worn('light', { instead: 'lamp_belt' }),
    lamp_belt: worn('back'),
    horns: worn('head', { art: { cow: {} } }),
    club: worn('weapon', { art: { human: pointed(0, [7, 7, 0]) } }),
    left_ring: worn('left_ring', { art: { human: pointed(1, [2, 3, 1]) } }),
    right_ring: worn('right_ring', { art: { human: pointed(1, [6, 3, 0]) } }),
    torch: worn('light', { instead: 'torch_belt', art: { human: pointed(0, [1, 1, 1]) } }),
    torch_belt: worn('back', { art: { human: pointed(0, [3, 8, 0]) } }),
  },
});

const layers = (...shapes) =>
  resolveLook(readFigureFile(file()), {
    body: 'man',
    parts: shapes.map((shape) => (typeof shape === 'string' ? { shape } : shape)),
  })
    .slice(1)
    .map(({ name }) => name);

test('the example of docs/FIGURES.md is a figure file', async () => {
  const text = await readFile(new URL('../../../docs/FIGURES.md', import.meta.url), 'utf8');
  const example = JSON.parse(/```json\n([^]*?)```/.exec(text)[1]);
  const read = readFigureFile(example);
  const helmet = read.shapes.get('helmet').art.get('human');
  assert.deepEqual(helmet.frames.get('stand')[1], [
    { sheet: 0, source: [12, 0], size: [12, 14], at: [22, 9] },
  ]);
  assert.deepEqual(helmet.frames.get('stand')[2], [null]);
  assert.deepEqual(helmet.points.get('crest').get('stand')[0], [{ x: 28, y: 9.5, front: true }]);
  assert.deepEqual(read.places[3].lift, [0, 1, 1, 1, 1, 1, 0, 0]);
  const layers = (...parts) =>
    resolveLook(read, { body: 'human_male', parts: parts.map((shape) => ({ shape })) });
  assert.deepEqual(layers('hood').map(({ name }) => name), ['human_male', 'bare_legs', 'hood']);
});

test('a malformed figure file is refused', () => {
  assert.doesNotThrow(() => readFigureFile(file()));
  const stand = (entry) => (f) => (f.shapes.cap.art.human.frames.stand = entry);
  for (const change of [
    (f) => (f.format = 'tilewright.figure/2'),
    (f) => (f.more = 1),
    (f) => (f.frame = [0, 4]),
    (f) => (f.feet = [1]),
    (f) => (f.feet = [Number.NaN, 1]),
    (f) => (f.sheets[0].size = [8_193, 1]),
    (f) => (f.sheets[0].color = ''),
    (f) => (f.sheets[0].guide = null),
    (f) => (f.actions.stand.millis = []),
    (f) => (f.actions.stand.millis = [0]),
    (f) => (f.actions.stand.mode = 'toString'),
    (f) => (f.actions['Bad Name'] = { millis: [1] }),
    (f) => (f.places[0].lift = [1, 2]),
    (f) => (f.places[0].lift = 256),
    (f) => (f.places[1].name = 'back'),
    (f) => (f.places[2].plain = 'constructor'),
    (f) => (f.bodies = []),
    (f) => (f.bodies.man.areas = ['wood']),
    (f) => (f.bodies.man.areas = [{ level: 62 }]),
    (f) => (f.bodies.man.areas = [{ material: 'cloth', level: 0 }]),
    (f) => (f.bodies.man.areas = [{ material: 'cloth', level: 256 }]),
    (f) => (f.bodies.man.areas = [{ material: 'cloth', color: 1 }]),
    (f) => (f.bodies.man.areas = [null]),
    (f) => (f.bodies.man.wears = ['crown']),
    // Known, but not on this build.
    (f) => (f.bodies.man.wears = ['horns']),
    (f) => (f.bodies.man.wears = Array(33).fill('cap')),
    (f) => (f.pixels = 0),
    (f) => (f.pixels = 1.5),
    (f) => (f.pixels = 5),
    (f) => (f.sheets[0].relief = 1),
    (f) => (f.sheets = Array(4_097).fill(f.sheets[0])),
    (f) => (f.bodies.man.art = {}),
    (f) => delete f.rest,
    (f) => (f.rest = 'run'),
    // Not every body waves.
    (f) => (f.rest = 'wave'),
    (f) => (f.actions.stand.millis = [60_001]),
    (f) => (f.places[1].plain = 'cap'),
    (f) => (f.shapes.horns.art = { goat: {} }),
    (f) => (f.sheets[0].size = [2_048, 2_048]),
    (f) => Object.assign(f, { frame: [512, 512] }).actions.wave.millis = Array(16).fill(9),
    (f) => Object.assign(f, { frame: [1_024, 8] }).actions.wave.millis = Array(9).fill(9),
    (f) => (f.bodies.ox.art.frames.wave[2] = [[0, 0, 0, 1, 1, 0, 0], [1, 0, 0, 1, 1, 0, 0]]),
    (f) => (f.bodies.man.areas = Array(5).fill('cloth')),
    (f) => (f.shapes.cap.place = 'tail'),
    (f) => (f.shapes.cap.takes = ['head']),
    (f) => (f.shapes.cap.hides = ['head']),
    (f) => (f.shapes.cap.hides = ['tail']),
    (f) => (f.shapes.lamp.instead = 'candle'),
    (f) => (f.shapes.cap.art.human.frames.run = facings(null)),
    stand(facings(null).slice(1)),
    stand(Array(8).fill([null, null])),
    stand(facings([2, 0, 0, 1, 1, 0, 0])),
    stand(facings([0, 15, 0, 2, 2, 0, 0])),
    stand(facings([0, 0, 0, 2, 2, 7, 0])),
    stand(facings([0, 0, 0, 0, 2, 0, 0])),
    stand(facings([0, 0, 0, 2, 2, 0.5, 0])),
    (f) => (f.bodies.man.art.points.hand.stand = facings([1, 1, 2])),
  ]) {
    const bad = file();
    change(bad);
    assert.throws(() => readFigureFile(bad), coded('invalid-figure'), String(change));
  }
  assert.throws(() => readFigureFile(null), coded('invalid-figure'));
  const large = file();
  large.sheets[0].size = [2_048, 2_047];
  large.sheets.push(...Array(4_094).fill(large.sheets[1]));
  assert.doesNotThrow(() => readFigureFile(large));
});

test('a refusal says where the fault is and what was expected', () => {
  const wave = 'bodies.ox.art.frames.wave';
  const part = [0, 0, 0, 1, 1, 0, 0];
  for (const [entry, message] of [
    [[part], `${wave} must be a list of 8`],
    [Array(8).fill([part, null]).with(3, [part]), `${wave}[3] must be a list of 2`],
    [
      Array(8).fill([part, null]).with(5, [null, [0, 16, 0, 1, 1, 0, 0]]),
      `${wave}[5][1] reaches outside its sheet`,
    ],
    [
      Array(8).fill([part, null]).with(6, [part, [1, 0, 0, 1, 1, 0, 0]]),
      `${wave}[6] lies in more than one sheet`,
    ],
  ]) {
    const bad = file();
    bad.bodies.ox.art.frames.wave = entry;
    assert.throws(() => readFigureFile(bad), { message });
  }
});

test('the order of members means nothing', () => {
  const sorted = (value) =>
    Array.isArray(value) || typeof value !== 'object' || value === null
      ? value
      : Object.fromEntries(
          Object.entries(value)
            .map(([name, entry]) => [name, sorted(entry)])
            .toSorted(([a], [b]) => (a < b ? 1 : -1)),
        );
  assert.deepEqual(readFigureFile(sorted(file())), readFigureFile(file()));
});

test('a shape at a taken place shows its other form, or nothing', () => {
  // Places give the order, not the look.
  assert.deepEqual(layers('sword', 'cap', 'braid'), ['braid', 'cap', 'sword']);
  assert.deepEqual(layers('braid', 'helmet'), ['helmet']);
  assert.deepEqual(layers('lamp', 'round_shield'), ['lamp_belt', 'round_shield']);
  // The shield on the back still took the lamp's place: one round only.
  assert.deepEqual(layers('sword_two_hands', 'round_shield', 'lamp'), [
    'round_shield_back',
    'lamp_belt',
    'sword_two_hands',
  ]);
});

test('an unknown shape loses words until one fits', () => {
  assert.deepEqual(layers('sword_long_flame', 'round_shield_oak'), ['round_shield', 'sword']);
  assert.deepEqual(layers({ shape: 'crown_gold', place: 'head' }), ['cap']);
  // Known, but not on this build.
  assert.deepEqual(layers({ shape: 'horns', place: 'head' }), ['cap']);
  for (const shape of ['crown', 'constructor', '', '_', 'a'.repeat(41)]) {
    assert.deepEqual(layers(shape, { shape, place: 'weapon' }, { shape, place: 'tail' }), []);
  }
  assert.equal(resolveLook(readFigureFile(file()), { body: 'cat' }), undefined);
});

test('dyes take the material of their area, and lifts their place', () => {
  const [body, back] = resolveLook(readFigureFile(file()), {
    body: 'man',
    dyes: [null, 5],
    parts: [{ shape: 'lamp_belt', dyes: [0, 7] }],
  });
  assert.deepEqual(body.dyes, [null]);
  assert.deepEqual(back.dyes, [{ color: 0, material: 'cloth' }]);
  assert.deepEqual(back.lift, [3, 0, -3, -3, -3, 0, 3, 3]);
  const look = (more) => () => resolveLook(readFigureFile(file()), { body: 'man', ...more });
  assert.throws(look({ dyes: [0x0100_0000] }), coded('invalid-argument'));
  assert.throws(look({ parts: Array(33).fill({ shape: 'cap' }) }), coded('limit-exceeded'));
});

/** What shows on a man in `parts`, given changes to the file. */
const shown = (change, ...parts) => {
  const json = file();
  change(json);
  return resolveLook(readFigureFile(json), {
    body: 'man',
    dyes: [5],
    parts: parts.map((shape) => ({ shape, dyes: [9] })),
  }).slice(1);
};

test('a hood trims hair and a helmet hides it', () => {
  const hair = (f) => {
    f.shapes.hood = worn('head', { takes: ['hair'] });
    f.shapes.helmet = worn('head', { hides: ['hair'] });
    f.shapes.braid.instead = 'braid_hood';
    f.shapes.braid_hood = worn('hair');
  };
  const names = (...parts) => shown(hair, ...parts).map(({ name }) => name);
  assert.deepEqual(names('braid'), ['braid']);
  assert.deepEqual(names('braid', 'hood'), ['braid_hood', 'hood']);
  assert.deepEqual(names('braid', 'helmet'), ['helmet']);
  // Hiding wins over taking.
  assert.deepEqual(names('hood', 'braid', 'helmet'), ['hood', 'helmet']);
});

test('two that hide or take each other are both hidden or replaced', () => {
  const each = (rule) => (f) => {
    Object.assign(f.shapes.sword, { [rule]: ['shield'], instead: 'lamp_belt' });
    Object.assign(f.shapes.round_shield, { [rule]: ['weapon'] });
    // A replacement is not hidden or replaced itself.
    f.shapes.cap[rule] = ['back'];
  };
  const names = (rule) => shown(each(rule), 'sword', 'round_shield', 'cap').map(({ name }) => name);
  assert.deepEqual(names('hides'), ['cap']);
  assert.deepEqual(names('takes'), ['lamp_belt', 'round_shield_back', 'cap']);
});

test('what a body wears lies under everything and gives way to clothes', () => {
  const bare = (f) => {
    f.places.push({ name: 'legs' }, { name: 'feet' });
    f.shapes.bare_legs = worn('legs', { areas: ['leather'] });
    f.shapes.bare_feet = worn('feet', { areas: ['leather'], instead: 'bare_toes' });
    f.shapes.bare_toes = worn('feet', { areas: ['leather'] });
    f.shapes.trousers = worn('back', { hides: ['legs'] });
    f.shapes.sandals = worn('back', { takes: ['feet'] });
    f.bodies.man.wears = ['bare_feet', 'bare_legs'];
  };
  const names = (...parts) => shown(bare, ...parts).map(({ name }) => name);
  // By place among themselves, and before `cap`, whose place comes first.
  assert.deepEqual(names('cap'), ['bare_legs', 'bare_feet', 'cap']);
  assert.deepEqual(names('trousers'), ['bare_feet', 'trousers']);
  assert.deepEqual(names('sandals'), ['bare_legs', 'bare_toes', 'sandals']);
  const [legs, , cap] = shown(bare, 'cap');
  assert.deepEqual(legs.dyes, [{ color: 5, material: 'leather' }]);
  assert.deepEqual(cap.dyes, [{ color: 9, material: 'cloth' }]);
  // What it wears can take places as well.
  const horned = (f) => {
    bare(f);
    f.shapes.bare_legs.takes = ['shield'];
  };
  assert.deepEqual(
    shown(horned, 'round_shield').map(({ name }) => name),
    ['bare_legs', 'bare_feet', 'round_shield_back'],
  );
});

test('an area says how light its art is', () => {
  const [{ dyes }] = shown((f) => {
    f.shapes.cap.areas = [{ material: 'metal', level: 62 }];
  }, 'cap');
  assert.deepEqual(dyes, [{ color: 9, material: 'metal', level: 62 }]);
});

test('layers are counted once hidden shapes are gone', () => {
  const crowded = (wears) => (f) => {
    f.bodies.man.wears = wears;
    f.shapes.sword.hides = ['hair'];
  };
  const caps = (count) => Array(count).fill('cap');
  assert.equal(shown(crowded([]), ...caps(31)).length, 31);
  assert.throws(() => shown(crowded([]), ...caps(32)), coded('limit-exceeded'));
  assert.throws(() => shown(crowded(['lamp_belt']), ...caps(31)), coded('limit-exceeded'));
  assert.throws(() => shown(crowded(['braid']), ...caps(31)), coded('limit-exceeded'));
  assert.equal(shown(crowded(['braid']), 'sword', ...caps(30)).length, 31);
});

/** Long enough for sheets that are on their way to arrive. */
async function settle() {
  for (let turn = 0; turn < 50; turn += 1) {
    await new Promise((resolve) => setImmediate(resolve));
  }
}
/** Inflates without another thread, for which a test could only guess how long to wait. */
class Inflating extends TransformStream {
  constructor() {
    const parts = [];
    super({
      transform: (part) => void parts.push(part),
      flush: (controller) => controller.enqueue(new Uint8Array(inflateSync(Buffer.concat(parts)))),
    });
  }
}
/** What a picture of one frame takes: the body, a pixel around it, cut to the box. */
const ONE = 6 * 10 * 4;

/**
 * A library whose pictures take `cost` milliseconds each, on a renderer that
 * holds `store` bytes of pictures and fails with `fail`. As the real one, it takes
 * equal pixels under a taken ID.
 */
async function subject(context, options = {}, { json = file(), taken = [] } = {}) {
  const state = {
    clock: 1_000,
    cost: 1,
    store: Infinity,
    fail: undefined,
    made: [],
    removed: [],
    errors: [],
    held: new Map(taken.map((id) => [id, 0])),
    pixels: new Map(),
    /** What a sheet takes of the store, unless `sizeOf` tells by its pixels. */
    sheetBytes: 0,
    clearCost: 0,
  };
  context.mock.method(performance, 'now', () => state.clock);
  const before = globalThis.DecompressionStream;
  globalThis.DecompressionStream = Inflating;
  context.after(() => {
    globalThis.DecompressionStream = before;
  });
  const hold = (id, bytes, pixels) => {
    if (state.fail) {
      throw state.fail;
    }
    const handle = { id, revision: 1, width: 16, height: 16, digest: 'ab'.repeat(32) };
    if (state.held.has(id)) {
      if (state.pixels.get(id) === pixels) {
        return handle;
      }
      throw new Error('invalid-texture: other pixels');
    }
    if ([...state.held.values()].reduce((sum, one) => sum + one, bytes) > state.store) {
      throw new Error('limit-exceeded: the store is full');
    }
    state.held.set(id, bytes);
    state.pixels.set(id, pixels);
    return handle;
  };
  const renderer = {
    maximumTextureSide: 64,
    // Of what is uploaded only pictures count.
    uploadTexture({ id, rgba }) {
      const sheet = rgba.length > 4;
      state.clock += sheet ? 0 : state.clearCost;
      const bytes = sheet ? (state.sizeOf?.(rgba) ?? state.sheetBytes) : 4;
      return hold(id, bytes, rgba.join());
    },
    composeTexture(figure) {
      state.clock += state.cost;
      const [{ parts }] = figure.layers;
      const [width, height] = figure.frame;
      const { id, ...picture } = figure;
      const handle = hold(id, parts.length * width * height * 4, JSON.stringify(picture));
      state.made.push(figure);
      return handle;
    },
    removeTexture({ id }) {
      if (state.fail) {
        throw state.fail;
      }
      assert.ok(state.held.delete(id), `removed ${id} twice`);
      state.removed.push(id);
    },
  };
  state.renderer = renderer;
  state.fetchSheet = async () => blobOf(PNG);
  state.another = (more = {}, other = json) =>
    new FigureLibrary(renderer, other, {
      firstId: 100,
      base: 'https://art.example/figures/people.json',
      fetchSheet: (...request) => state.fetchSheet(...request),
      onError: (error) => state.errors.push(error.code),
      ...options,
      ...more,
    });
  state.library = state.another();
  if (options.load !== false) {
    await state.library.loadSheets();
  }
  /** Figures that differ in the colour of their skin. */
  state.people = (count, from = 0) =>
    Array.from({ length: count }, (_, index) =>
      state.library.figure({ body: 'man', dyes: [from + index] }),
    );
  /**
   * One frame, as a page runs it: returns whose picture is ready. Checks that
   * everything given out can be drawn.
   */
  state.frame = (people, millis, facing = 4, action = 'stand') => {
    const count = state.made.length;
    const start = state.clock;
    state.library.work(millis);
    state.spent = state.clock - start;
    state.count = state.made.length - count;
    const strips = people.map((figure) => figure.strip(action, facing));
    for (const strip of strips) {
      assert.ok(!strip || state.held.has(strip.texture.id), 'a removed picture is shown');
    }
    return strips;
  };
  state.facing = (people, facing) =>
    state.frame(people, 99, facing).filter((strip) => strip?.facing === facing).length;
  return state;
}

test('no frame starts a picture that would outlast its limit', async (context) => {
  const state = await subject(context);
  const people = state.people(20);
  state.cost = 0.6;
  assert.ok(state.frame(people, 2).every((strip) => strip === undefined));
  const counts = [];
  for (let frame = 0; frame < 8; frame += 1) {
    state.frame(people, 2);
    assert.ok(state.spent <= 2, `took ${state.spent}`);
    counts.push(state.count);
  }
  assert.deepEqual(counts, [3, 3, 3, 3, 3, 3, 2, 0]);
  assert.equal(state.library.state().waiting, 0);
  // Everybody is made at last where a single picture takes longer, or where
  // the page has no time to give.
  state.cost = 5;
  for (const [from, millis] of [[50, 2], [60, 0], [70, -1]]) {
    const slow = state.people(2, from);
    state.frame(slow, millis);
    assert.deepEqual([state.frame(slow, millis).filter(Boolean).length, state.count], [1, 1]);
    assert.equal(state.frame(slow, millis).filter(Boolean).length, 2);
  }
});

test('the page may set how long the library works in a frame', async (context) => {
  const state = await subject(context, { workMillis: 4 });
  const people = state.people(30);
  const made = () => {
    state.frame(people);
    return state.count;
  };
  assert.equal(made(), 0, 'nobody has asked yet');
  const counts = [made(), made()];
  state.library.workMillis = 2;
  counts.push(made());
  assert.deepEqual([counts, state.library.workMillis], [[4, 4, 2], 2]);
  // A limit given for one frame counts for that frame.
  state.frame(people, 6);
  assert.deepEqual([state.count, made()], [6, 2]);
  for (const wrong of [-1, Number.NaN, '2x']) {
    assert.throws(() => (state.library.workMillis = wrong), coded('invalid-argument'));
  }
  assert.throws(
    () => new FigureLibrary({ maximumTextureSide: 64 }, file(), { firstId: 1, workMillis: -1 }),
    coded('invalid-argument'),
  );
});

test('one slow picture is believed at once and forgotten slowly', async (context) => {
  const state = await subject(context);
  const people = state.people(60);
  state.cost = 0.1;
  state.frame(people, 1);
  state.frame(people, 1);
  assert.ok(state.count >= 9);
  // One picture in a frame takes 0.9 ms: the next is not risked.
  state.cost = 0.9;
  state.frame(people, 1);
  assert.equal(state.count, 1);
  state.cost = 0.1;
  state.frame(people, 1);
  assert.ok(state.count >= 1 && state.count <= 5, `made ${state.count}`);
  for (let frame = 0; frame < 4; frame += 1) {
    state.frame(people, 1);
  }
  assert.ok(state.count >= 6, `made ${state.count}`);
});

test('equal looks share a picture, which says how to draw it', async (context) => {
  const state = await subject(context, { outline: { shade: 165 } });
  const look = { body: 'man', parts: [{ shape: 'club', dyes: [9] }] };
  const [one, two] = [state.library.figure(look), state.library.figure(look)];
  state.frame([one, two]);
  const [strip, same] = state.frame([one, two]);
  assert.equal(strip, same);
  assert.equal(state.made.length, 1);
  const [{ layers: sent, ...figure }] = state.made;
  assert.deepEqual(figure, { id: 103, frame: [8, 10], outline: { shade: 165 } });
  const [color, guide] = [sent[0].texture.id, sent[0].guide.id];
  assert.deepEqual(
    sent.map((layer) => [layer.texture.id, layer.guide.id, layer.lift, layer.dyes]),
    [
      [color, guide, 0, [null]],
      [color, guide, 0, [{ color: 9, material: 'cloth' }]],
    ],
  );
  assert.deepEqual([strip.action, strip.facing, strip.texture.id], ['stand', 4, 103]);
  assert.deepEqual(strip.animation, {
    mode: 'loop',
    frames: [
      {
        texture: strip.texture,
        frame: { x: 0, y: 0, width: 8, height: 10 },
        millis: 500,
        pivot: [4, 9.5],
      },
    ],
  });
  assert.deepEqual(strip.scale, [1, 1]);
  assert.equal(state.library.figure({ body: 'cat' }), undefined);
  assert.throws(() => one.strip('fly', 1), coded('invalid-argument'));
  assert.throws(() => one.strip('stand', 9), coded('invalid-argument'));
});

test('shapes with equal dyes do not share a picture, and lifts go by facing', async (context) => {
  const state = await subject(context);
  const people = ['cap', 'helmet', 'round_shield_back'].map((shape) =>
    state.library.figure({ body: 'man', parts: [{ shape, dyes: [7] }] }),
  );
  state.frame(people, 99);
  const [cap, helmet] = state.frame(people, 99);
  assert.notEqual(cap, helmet);
  assert.equal(state.made.length, 3);
  assert.equal(state.made[2].layers[1].lift, -3);
  state.frame(people, 99, 7);
  state.frame(people, 99, 7);
  assert.equal(state.made[5].layers[1].lift, 3);
});

test('points of shapes carry their place, and count from the feet', async (context) => {
  const state = await subject(context);
  const strip = (...shapes) => {
    const figure = state.library.figure({ body: 'man', parts: shapes.map((shape) => ({ shape })) });
    state.frame([figure]);
    return state.frame([figure])[0];
  };
  const { points } = strip('club', 'left_ring', 'right_ring', 'torch');
  assert.deepEqual(Object.fromEntries(points), {
    hand: [{ x: -3, y: -4.5, front: true }],
    eyes: [{ x: 0, y: -7.5, front: true }],
    'light.tip': [{ x: -3, y: -8.5, front: true }],
    'weapon.tip': [{ x: 3, y: -2.5, front: false }],
    'left_ring.tip': [{ x: -2, y: -6.5, front: true }],
    'right_ring.tip': [{ x: 2, y: -6.5, front: false }],
  });
  // A replacement's points go by its own place.
  const moved = strip('round_shield', 'torch').points;
  assert.deepEqual([...moved.keys()], ['hand', 'eyes', 'back.tip']);
  assert.deepEqual(moved.get('back.tip'), [{ x: -1, y: -1.5, front: false }]);
});

test('a strip is cut to what shows in any of its frames', async (context) => {
  const json = file();
  json.pixels = 2;
  json.frame = [21, 30];
  json.feet = [12, 28.5];
  json.actions.wave.millis = [100, 200, 300];
  json.bodies.ox.art.frames.wave = Array(8).fill([
    [0, 0, 0, 4, 8, 10, 21],
    null,
    [0, 0, 0, 6, 8, 8, 20],
  ]);
  const horn = [1, 0, 0, 2, 2, 17, 10];
  json.shapes.horns.art.cow = { frames: { wave: Array(8).fill([null, horn, null]) } };
  const state = await subject(context, { load: false }, { json });
  state.fetchSheet = async (address) => {
    if (address.endsWith('ring.png')) {
      throw new Error('gone');
    }
    return blobOf(PNG);
  };
  const figure = state.library.figure({ body: 'ox', parts: [{ shape: 'horns' }] });
  for (let frame = 0; frame < 6; frame += 1) {
    state.frame([figure], 2, 4, 'wave');
    await settle();
  }
  // Right to the horn though its sheet is missing, and down to the box's edge.
  const [strip] = state.frame([figure], 2, 4, 'wave');
  assert.deepEqual(state.made[0].frame, [13, 21]);
  assert.deepEqual(
    state.made[0].layers.map(({ parts }) => parts.map((part) => part && part.at)),
    [[[3, 12], null, [1, 11]]],
  );
  assert.deepEqual(
    strip.animation.frames.map(({ frame, pivot }) => [frame.x, frame.width, frame.height, pivot]),
    [0, 13, 26].map((x) => [x, 13, 21, [5, 19.5]]),
  );
  assert.deepEqual(strip.scale, [0.5, 0.5]);
  assert.equal(state.library.state().bytes, 3 * 13 * 21 * 4);
  // A line takes a pixel more, up to the edge of the box.
  const lined = await subject(context, { outline: { shade: 165 } }, { json });
  const other = lined.library.figure({ body: 'ox', parts: [{ shape: 'horns' }] });
  lined.frame([other], 2, 4, 'wave');
  lined.frame([other], 2, 4, 'wave');
  assert.deepEqual(lined.made[0].frame, [15, 22]);
  // Points count in pixels of the world, so half of the art's.
  state.frame([figure], 2, 4, 'stand');
  const [standing] = state.frame([figure], 2, 4, 'stand');
  assert.deepEqual(standing.points.get('hand'), [{ x: -5, y: -13.25, front: false }]);
});

test('a body without an action shows the one at rest', async (context) => {
  const state = await subject(context);
  const figure = state.library.figure({ body: 'man', parts: [{ shape: 'club' }] });
  state.frame([figure], 2, 4, 'wave');
  const [strip] = state.frame([figure], 2, 4, 'wave');
  assert.deepEqual([strip.action, strip.animation.frames.length], ['stand', 1]);
  assert.equal(state.made[0].layers.length, 2);
  // It is the same picture.
  assert.equal(figure.strip('stand', 4), strip);
  const ox = state.library.figure({ body: 'ox' });
  state.frame([ox], 2, 4, 'wave');
  assert.equal(state.frame([ox], 2, 4, 'wave')[0].action, 'wave');
});

test('somebody of whom nothing shows gets a clear picture', async (context) => {
  const state = await subject(context);
  const oxen = [1, 2].map(() => state.library.figure({ body: 'ox' }));
  state.frame(oxen, 9);
  const [seen] = state.frame(oxen, 9);
  state.frame(oxen, 9, 1);
  const [clear] = state.frame(oxen, 9, 1);
  assert.deepEqual([clear.facing, clear.points.get('hand')], [1, [{ x: -2, y: -7.5, front: false }]]);
  assert.notEqual(clear.texture.id, seen.texture.id);
  assert.deepEqual(clear.animation.frames[0].frame, { x: 0, y: 0, width: 1, height: 1 });
  state.frame(oxen, 9, 2);
  const [other] = state.frame(oxen, 9, 2);
  // One texture for all of them.
  assert.equal(other.texture.id, clear.texture.id);
  assert.deepEqual([other.facing, state.made.length, state.errors], [2, 1, []]);
  assert.equal(state.library.state().bytes, ONE + 4);
  state.library.destroy();
  assert.deepEqual([state.held.size, state.library.state().bytes], [0, 0]);
});

test('a failed sheet leaves out its shape until it loads', async (context) => {
  const state = await subject(context, { load: false });
  let broken = 'ring.png';
  state.fetchSheet = async (address) => {
    if (address.endsWith(broken)) {
      throw new Error('gone');
    }
    return blobOf(PNG);
  };
  const look = { body: 'man', parts: [{ shape: 'club' }, { shape: 'left_ring' }] };
  const figure = state.library.figure(look);
  const frames = async (count) => {
    let strip;
    for (let frame = 0; frame < count; frame += 1) {
      [strip] = state.frame([figure]);
      await settle();
    }
    return strip;
  };
  // While the sheets are on their way nobody is drawn half dressed.
  assert.equal(await frames(2), undefined);
  const without = await frames(3);
  assert.equal(state.made[0].layers.length, 2);
  assert.ok(without.points.has('weapon.tip') && !without.points.has('left_ring.tip'));
  assert.equal(state.library.state().waiting, 0);
  // Not made again while it still fails, nor told again.
  state.clock += 5_000;
  assert.equal(await frames(3), without);
  assert.deepEqual([state.errors, state.made.length], [['resource'], 1]);
  broken = 'nothing';
  state.clock += 5_000;
  const whole = await frames(4);
  assert.equal(state.made.length, 2);
  assert.ok(whole.points.has('left_ring.tip'));
  // What was drawn until now is only forgotten for want of room.
  assert.deepEqual([state.removed, state.library.state().strips], [[], 2]);
  assert.equal(await frames(2), whole);
  assert.equal(state.made.length, 2);

  // The body's own sheet holds the figure back.
  const other = await subject(context, { load: false });
  other.fetchSheet = async () => {
    throw new Error('gone');
  };
  const people = other.people(1);
  for (let count = 0; count < 4; count += 1) {
    assert.deepEqual(other.frame(people), [undefined]);
    await settle();
  }
  assert.equal(other.made.length, 0);
});

test('the last picture shows until the next is ready', async (context) => {
  const state = await subject(context);
  const [figure] = state.people(1);
  state.frame([figure]);
  const [standing] = state.frame([figure]);
  assert.equal(figure.strip('stand', 2), standing);
  const changed = state.library.figure({ body: 'man', dyes: [77] }, figure);
  assert.equal(changed.strip('stand', 4), standing);
  const [next] = state.frame([changed]);
  assert.equal(next.facing, 4);
  assert.notEqual(next, standing);
});

test('a look that changes every frame is seen changing', async (context) => {
  const state = await subject(context);
  let figure;
  let seen = 0;
  let last;
  for (let frame = 0; frame < 50; frame += 1) {
    figure = state.library.figure({ body: 'man', dyes: [frame] }, figure);
    const [strip] = state.frame([figure], 0);
    seen += strip && strip !== last ? 1 : 0;
    last = strip;
  }
  assert.equal(seen, 49);
  // The same where the look arrives between the frames, before `work`.
  const [strip] = state.frame([state.library.figure({ body: 'man', dyes: [99] }, figure)], 0);
  assert.ok(strip && strip !== last);
});

test('pictures nobody shows make room, the least recently shown first', async (context) => {
  const state = await subject(context, { maximumBytes: 3 * ONE });
  const [first, second, third, fourth] = state.people(4);
  state.frame([first, second, third], 9);
  const [, , kept] = state.frame([first, second, third], 9);
  state.frame([first, third], 9);
  // `first` leaves after `second`, so the picture of `second` goes.
  state.frame([third], 9);
  state.frame([third, fourth], 9);
  assert.ok(state.frame([third, fourth], 9)[1]);
  assert.equal(state.removed.length, 1);
  state.frame([first, third, fourth], 9);
  assert.equal(state.library.state().bytes, 3 * ONE);
  assert.equal(state.count, 0);
  // A picture that only stands in for another is in use too.
  for (let frame = 0; frame < 5; frame += 1) {
    state.library.work(0);
    assert.ok(third.strip('stand', 1));
    assert.ok(first.strip('stand', 4) && fourth.strip('stand', 4));
  }
  assert.ok(!state.held.has(kept.texture.id));
  // Who leaves before being made is not made.
  const count = state.made.length;
  state.frame(state.people(3, 90), 0);
  state.frame([], 0);
  state.frame([], 9);
  assert.equal(state.made.length, count + 1);
});

test('a full crowd can still turn', async (context) => {
  const state = await subject(context, { maximumBytes: 10 * ONE });
  const people = state.people(10);
  state.facing(people, 4);
  assert.equal(state.facing(people, 4), 10);
  assert.equal(state.facing(people, 1), 0);
  assert.equal(state.facing(people, 1), 10);
  assert.deepEqual([state.held.size - 3, state.library.state().bytes], [10, 10 * ONE]);
  // Two more find no room, and take none from those who turn.
  const more = [...people, ...state.people(2, 50)];
  state.facing(more, 2);
  assert.equal(state.facing(more, 2), 10);
  assert.deepEqual(state.errors, []);
  const { waiting, waitingForRoom } = state.library.state();
  assert.deepEqual([waiting, waitingForRoom], [2, 2]);
  state.library.maximumBytes = 12 * ONE;
  assert.equal(state.facing(more, 2), 12);
  // With less room again, who has a picture keeps it.
  state.library.maximumBytes = 5 * ONE;
  assert.equal(state.facing(more, 2), 12);
  state.facing(more.slice(0, 5), 2);
  state.facing(more.slice(0, 5), 2);
  assert.equal(state.library.state().bytes, 5 * ONE);
});

test('people who share a picture give it up together', async (context) => {
  const state = await subject(context, { maximumBytes: 2 * ONE });
  const pairs = [...state.people(2), ...state.people(2)];
  state.frame(pairs, 0);
  state.frame(pairs, 0);
  assert.ok(state.frame(pairs, 0).every(Boolean));
  for (let round = 0; round < 9; round += 1) {
    const facing = 1 + (round % 8);
    const count = state.made.length;
    state.frame(pairs, 0, facing);
    // One picture a frame: the first pair, then the other.
    const turned = [0, 1].map(
      () => state.frame(pairs, 0, facing).filter((strip) => strip.facing === facing).length,
    );
    assert.deepEqual(turned, [2, 4]);
    assert.equal(state.made.length, count + 2);
  }
  // Not where one of them stays, or wishes for something else.
  const both = (facings) => {
    state.library.work(9);
    return pairs.map((figure, index) => figure.strip('stand', facings[index]).facing);
  };
  for (let frame = 0; frame < 4; frame += 1) {
    assert.deepEqual(both([2, 3, 1, 2]), [1, 1, 1, 1]);
  }
  // Nor where somebody has just come to show it.
  both([1, 2, 1, 2]);
  assert.deepEqual(both([1, 2, 1, 2]), [1, 2, 1, 2]);
  assert.equal(state.library.state().bytes, 2 * ONE);
});

test('a large picture at the head of the line holds nobody up', async (context) => {
  const state = await subject(context, { maximumBytes: 3 * ONE });
  const [one, two] = [1, 2].map((dye) =>
    state.library.figure({ body: 'ox', parts: [{ shape: 'horns', dyes: [dye] }] }),
  );
  const [small] = state.people(1);
  const frame = () => {
    state.library.work(9);
    return [one.strip('wave', 4), two.strip('wave', 1), small.strip('stand', 4)];
  };
  frame();
  frame();
  const strips = frame();
  assert.deepEqual(
    strips.map((strip) => strip?.animation.frames.length),
    [2, undefined, 1],
  );
  assert.deepEqual(
    [state.library.state().waiting, state.library.state().waitingForRoom],
    [1, 1],
  );
  // One that can never fit is told once.
  state.library.maximumBytes = ONE;
  for (let count = 0; count < 4; count += 1) {
    state.clock += 5_000;
    state.library.work(9);
    two.strip('wave', 1);
    small.strip('stand', 4);
  }
  assert.deepEqual(state.errors, ['limit-exceeded']);
  assert.ok(small.strip('stand', 4));
});

test('who shows nothing yet comes first, then who waits longest', async (context) => {
  const state = await subject(context);
  const people = state.people(500);
  const seen = new Set();
  let frames = 0;
  while (seen.size < people.length && frames < 2_000) {
    state.library.work(0);
    people.forEach((figure, index) => {
      // Everybody turns about once a second.
      const facing = 1 + ((Math.floor((frames + index * 7) / 60) + index) % 8);
      if (figure.strip('stand', facing)) {
        seen.add(index);
      }
    });
    frames += 1;
  }
  assert.equal(frames, 501);
});

test('newcomers go before those who show something, and turning keeps the place', async (context) => {
  const state = await subject(context);
  const [x, y, z] = state.people(3);
  state.frame([x, y], 99);
  assert.ok(state.frame([x, y], 99).every(Boolean));
  /** One picture a frame; who asks in which order must not matter. */
  const frame = (...asks) => {
    state.library.work(0);
    return asks.map(([figure, facing]) => figure.strip('stand', facing)?.facing);
  };
  frame([y, 4], [x, 5], [z, 4]);
  // `z` came last and is served first.
  assert.deepEqual(frame([z, 4], [y, 5], [x, 6]), [4, 4, 4]);
  // `x` has waited longer than `y`, whatever it wishes now.
  assert.deepEqual(frame([z, 4], [y, 5], [x, 6]), [4, 4, 6]);
  assert.deepEqual(frame([z, 4], [y, 5], [x, 6]), [4, 5, 6]);
});

test('a picture in use is taken from nobody', async (context) => {
  const state = await subject(context, { maximumBytes: ONE });
  const [one, newcomer] = state.people(2);
  state.frame([one], 9);
  assert.ok(state.frame([one], 9)[0]);
  // What stands in for another picture is in use as well.
  state.frame([one, newcomer], 9, 5);
  assert.deepEqual(
    state.frame([one, newcomer], 9, 5).map((strip) => strip?.facing),
    [5, undefined],
  );
  // Two who share a picture: one cannot give it up for both.
  const twin = state.people(1)[0];
  state.frame([one, twin], 9, 5);
  const both = (facing) => {
    state.library.work(9);
    return [one.strip('stand', facing)?.facing, twin.strip('stand', 5)?.facing];
  };
  both(6);
  assert.deepEqual(both(6), [5, 5]);
  assert.equal(state.library.state().waitingForRoom, 1);
});

test('people who wait for a sheet cost no time', async (context) => {
  const json = file();
  json.bodies.ghost = {
    build: 'human',
    areas: ['cloth'],
    art: { frames: { stand: facings([1, 0, 0, 1, 1, 0, 0]) } },
  };
  const state = await subject(context, { load: false }, { json });
  state.fetchSheet = async (address) => {
    if (address.endsWith('ring.png')) {
      throw new Error('gone');
    }
    return blobOf(PNG);
  };
  const ghosts = Array.from({ length: 300 }, (_, dye) =>
    state.library.figure({ body: 'ghost', dyes: [dye] }),
  );
  const crowd = [...ghosts, ...state.people(1)];
  for (let frame = 0; frame < 4; frame += 1) {
    state.frame(crowd, 0);
    await settle();
  }
  assert.ok(state.frame(crowd, 0).at(-1));
  // Their layers are not even looked at until the sheet settles.
  let looked = 0;
  const { get } = Map.prototype;
  Map.prototype.get = function counted(key) {
    looked += key === 'stand' ? 1 : 0;
    return get.call(this, key);
  };
  try {
    state.library.work(0);
  } finally {
    Map.prototype.get = get;
  }
  assert.equal(looked, 0);
  assert.deepEqual(state.errors, ['resource']);
});

test('a full texture store counts as no room', async (context) => {
  const state = await subject(context);
  state.store = 10 * ONE;
  const gone = state.people(10);
  state.facing(gone, 4);
  assert.equal(state.facing(gone, 4), 10);
  // Pictures of who left make room for who comes.
  const people = state.people(10, 50);
  state.facing(people, 4);
  assert.equal(state.facing(people, 4), 10);
  assert.deepEqual(state.errors, ['limit-exceeded']);
  // A full crowd turns, and newcomers wait.
  const more = [...people, ...state.people(3, 80)];
  for (let round = 0; round < 6; round += 1) {
    state.clock += 4_000;
    state.facing(more, 1 + round);
    assert.equal(state.facing(more, 1 + round), 10);
  }
  assert.equal(state.library.state().waitingForRoom, 3);
  assert.deepEqual(state.errors, ['limit-exceeded']);
  // They come once there is room again.
  state.store = Infinity;
  state.clock += 10_000;
  assert.equal(state.facing(more, 6), 13);
});

test('sheets load when needed, and failures are tried again later', async (context) => {
  const state = await subject(context, { load: false });
  const asked = [];
  state.fetchSheet = async (address) => {
    asked.push(address);
    throw new Error('offline');
  };
  const people = state.people(1);
  const frames = async (count) => {
    for (let frame = 0; frame < count; frame += 1) {
      state.frame(people);
      await settle();
    }
  };
  await frames(4);
  assert.deepEqual(asked, [
    'https://art.example/figures/a.png',
    'https://art.example/figures/a.guide.png',
  ]);
  assert.deepEqual(state.errors, ['resource']);
  // Every sheet has to be a PNG.
  state.fetchSheet = async (address) => blobOf(address.includes('guide') ? [1] : PNG);
  state.clock += 5_000;
  await frames(2);
  assert.deepEqual(state.errors, ['resource', 'invalid-figure']);
  // The half that did load is not stored.
  assert.equal(state.held.size, 0);
  // Nor is a sheet of another size than the file says.
  state.fetchSheet = async (address) => blobOf(address.includes('guide') ? PNG : pngOfSide(15));
  state.clock += 5_000;
  await frames(2);
  assert.equal(state.held.size, 0);
  assert.equal(state.errors.length, 3);
  state.clock += 5_000;
  // Asked for twice, it is loaded once.
  asked.length = 0;
  state.fetchSheet = async (address) => {
    asked.push(address);
    return blobOf(PNG);
  };
  await Promise.all([state.library.loadSheets(), state.library.loadSheets()]);
  assert.equal(asked.length, 3);
  assert.equal(state.library.state().sheetBytes, 3 * 16 * 16 * 4);
});

test('a relief sheet is checked but not kept', async (context) => {
  const json = file();
  json.sheets[0].relief = 'a.relief.png';
  const state = await subject(context, { load: false }, { json });
  const asked = [];
  let relief = [1];
  state.fetchSheet = async (address) => {
    asked.push(address.split('/').at(-1));
    return blobOf(address.includes('relief') ? relief : PNG);
  };
  await state.library.loadSheets();
  assert.deepEqual(asked, ['a.png', 'a.guide.png', 'a.relief.png', 'ring.png']);
  assert.deepEqual([state.errors, state.library.state().sheets], [['invalid-figure'], 1]);
  relief = PNG;
  state.clock += 5_000;
  await state.library.loadSheets();
  assert.equal(state.library.state().sheets, 3);
  assert.equal(state.library.state().sheetBytes, 3 * 16 * 16 * 4);
});

test('a pair of which the renderer refuses one is not left half stored', async (context) => {
  const state = await subject(context, { load: false }, { json: file() });
  state.fetchSheet = async (address) => {
    if (address.endsWith('ring.png')) {
      throw new Error('gone');
    }
    return blobOf(PNG);
  };
  const set = state.held.set.bind(state.held);
  state.held.set = (id, bytes) => {
    if (state.held.size === 1) {
      throw new Error('internal: refused');
    }
    return set(id, bytes);
  };
  await state.library.loadSheets();
  assert.deepEqual([state.held.size, state.removed.length], [0, 1]);
  assert.deepEqual(state.errors.toSorted(), ['internal', 'resource']);
});

test('a busy renderer makes everybody wait, and loses no sheet', async (context) => {
  context.mock.timers.enable({ apis: ['setTimeout'] });
  const state = await subject(context, { load: false });
  state.fail = new Error('busy: reading');
  let loaded = false;
  const loading = state.library.loadSheets().then(() => (loaded = true));
  await settle();
  await settle();
  context.mock.timers.tick(200);
  await settle();
  assert.deepEqual([loaded, state.held.size, state.errors], [false, 0, []]);
  state.fail = undefined;
  context.mock.timers.tick(200);
  await loading;
  assert.deepEqual([state.held.size, state.library.state().sheets], [3, 3]);
  const people = state.people(2);
  state.frame(people);
  state.fail = new Error('busy: reading');
  assert.deepEqual(state.frame(people), [undefined, undefined]);
  assert.equal(state.library.state().waiting, 2);
  state.fail = undefined;
  assert.ok(state.frame(people, 99).every(Boolean));
  assert.deepEqual(state.errors, []);
});

test('a picture that cannot be made is told once and tried now and then', async (context) => {
  const state = await subject(context);
  const people = state.people(3);
  state.fail = new Error('invalid-figure: refused');
  const start = state.clock;
  for (let frame = 0; frame < 9; frame += 1) {
    state.frame(people, 99);
  }
  // Each was tried once.
  assert.equal(state.clock - start, 3);
  state.clock += 5_000;
  state.frame(people, 99);
  assert.deepEqual(state.errors, ['invalid-figure']);
  state.fail = undefined;
  state.clock += 5_000;
  assert.ok(state.frame(people, 99).every(Boolean));
  state.fail = new Error('destroyed: gone');
  const [other] = state.people(1, 5);
  other.strip('stand', 1);
  assert.throws(() => state.library.work(), coded('destroyed'));
});

test('taken IDs are stepped over', async (context) => {
  const taken = Array.from({ length: 5_000 }, (_, index) => 100 + index);
  const state = await subject(context, {}, { taken });
  const people = state.people(2);
  state.frame(people, 99);
  const strips = state.frame(people, 99);
  assert.ok(strips.every((strip) => strip.texture.id >= 5_100));
  assert.deepEqual([state.errors, state.library.state().sheets], [[], 3]);
});

test('two libraries of one file never hold the same texture', async (context) => {
  const state = await subject(context);
  const showing = (library) => {
    const figure = library.figure({ body: 'man', dyes: [7] });
    figure.strip('stand', 4);
    library.work(99);
    return figure.strip('stand', 4);
  };
  const old = state.library;
  const before = showing(old);
  const next = state.another();
  await next.loadSheets();
  const after = showing(next);
  assert.notEqual(after.texture.id, before.texture.id);
  assert.equal(state.held.size, 8);
  // As a page does that loads its figures anew.
  old.destroy();
  assert.equal(state.held.size, 4);
  assert.ok(state.held.has(after.texture.id));
  const other = next.figure({ body: 'man', dyes: [8] });
  other.strip('stand', 1);
  next.work(99);
  assert.ok(other.strip('stand', 1));
  next.destroy();
  assert.deepEqual([state.held.size, state.errors], [0, []]);
  // What nobody holds any more may be used again.
  assert.equal(showing(state.another()), undefined, 'its sheets are not there yet');
  await settle();
  assert.ok(state.held.has(100));
});

test('a figure of another library is refused', async (context) => {
  const state = await subject(context);
  const [person] = state.people(1);
  const next = state.another();
  assert.throws(() => next.figure({ body: 'man' }, person), coded('invalid-argument'));
  assert.ok(state.library.figure({ body: 'man' }, person));
});

test('a sheet that does not fit keeps nobody else away', async (context) => {
  const state = await subject(context, { load: false });
  const people = state.people(5);
  state.facing(people, 4);
  state.facing(people, 4);
  await settle();
  assert.equal(state.facing(people, 4), 5);
  const gone = state.people(3, 20);
  state.facing(gone, 4);
  state.facing([...people, ...gone], 4);
  // The ring's sheet does not fit, but forty more pictures do.
  const ring = pngOf({ width: 16, height: 16, type: 6, data: new Uint8Array(1_024).fill(9) });
  state.fetchSheet = async (address) => blobOf(address.endsWith('/ring.png') ? ring : PNG);
  state.sizeOf = ([first]) => (first === 9 ? 100 * ONE : 0);
  state.store = 50 * ONE;
  const wearer = state.library.figure({ body: 'man', parts: [{ shape: 'left_ring' }] });
  const crowd = [...people, wearer];
  state.frame(crowd, 99);
  state.frame(crowd, 99);
  await settle();
  for (let frame = 0; frame < 3; frame += 1) {
    state.frame(crowd, 99);
  }
  assert.ok(wearer.strip('stand', 4), 'shown without the ring');
  // Pictures that nobody shows went, once, to make room for it.
  assert.equal(state.library.state().strips, 6);
  assert.deepEqual(state.errors, ['limit-exceeded']);
  state.facing(crowd, 5);
  state.facing(crowd, 5);
  state.facing(crowd, 5);
  assert.equal(state.library.state().strips, 12, 'those facing the older way are kept');
  for (let round = 0; round < 5; round += 1) {
    state.clock += 5_000;
    state.frame(crowd, 99);
    await settle();
  }
  crowd.push(...state.people(5, 40));
  state.frame(crowd, 99);
  // The body's sheet had made room too, and comes again.
  state.frame(crowd, 99);
  await settle();
  assert.equal(state.facing(crowd, 4), 11);
  assert.equal(state.library.state().waitingForRoom, 0);
  // It comes once there is room.
  state.store = Infinity;
  state.clock += 5_000;
  state.frame(crowd, 99);
  await settle();
  state.frame(crowd, 99);
  assert.ok(state.frame(crowd, 99).at(-6).points.has('left_ring.tip'));
});

test('a sheet takes the room of pictures that nobody shows, whoever turns', async (context) => {
  const json = file();
  json.sheets[1].guide = 'ring.guide.png';
  const state = await subject(context, { load: false }, { json });
  const people = state.people(5);
  state.facing(people, 1);
  state.facing(people, 1);
  await settle();
  for (const facing of [1, 2, 2, 3, 3, 4, 4, 5, 5]) {
    state.facing(people, facing);
  }
  assert.equal(state.library.state().strips, 25);
  // The store is full, and the ring's two sheets take as much as nine pictures.
  state.sheetBytes = 4.5 * ONE;
  state.store = 25 * ONE;
  const wearer = state.library.figure({ body: 'man', parts: [{ shape: 'left_ring' }] });
  const crowd = [wearer, ...people];
  state.frame(crowd, 99, 5);
  // The sheets arrive after everybody has turned back to the oldest pictures.
  state.library.work(99);
  wearer.strip('stand', 5);
  const strips = people.map((figure) => figure.strip('stand', 1));
  await settle();
  assert.ok(strips.every((strip) => strip.facing === 1 && state.held.has(strip.texture.id)));
  assert.deepEqual([state.library.state().strips, state.library.state().sheets], [16, 4]);
  assert.deepEqual(state.errors, []);
  state.frame(crowd, 99, 1);
  assert.ok(state.frame(crowd, 99, 1)[0].points.has('left_ring.tip'));
});

test('a sheet that arrives between work and asking takes nothing that shows', async (context) => {
  const state = await subject(context, { load: false });
  const people = state.people(5);
  state.facing(people, 4);
  state.facing(people, 4);
  await settle();
  const strips = state.frame(people, 99);
  state.sheetBytes = 2 * ONE;
  state.store = 5 * ONE;
  state.library.figure({ body: 'man', parts: [{ shape: 'left_ring' }] }).strip('stand', 4);
  people.forEach((figure) => figure.strip('stand', 4));
  state.library.work(99);
  await settle();
  assert.ok(strips.every((strip) => state.held.has(strip.texture.id)));
  assert.deepEqual(state.errors, ['limit-exceeded']);
});

test('only those are counted as waiting for room who do now', async (context) => {
  const state = await subject(context, { maximumBytes: 5 * ONE });
  const people = state.people(20);
  state.facing(people, 4);
  state.facing(people, 4);
  assert.equal(state.library.state().waitingForRoom, 15);
  state.library.maximumBytes = 100 * ONE;
  state.frame(people, 1);
  assert.deepEqual([state.count, state.library.state().waitingForRoom], [1, 0]);
});

test('a clear picture says little of how long others take', async (context) => {
  const state = await subject(context);
  state.clearCost = 0.1;
  const ox = state.library.figure({ body: 'ox' });
  ox.strip('stand', 1);
  state.library.work(99);
  assert.ok(ox.strip('stand', 1));
  const people = state.people(30);
  state.frame(people, 10);
  state.frame(people, 10);
  assert.ok(state.count >= 9, `made ${state.count}`);
});

test('destroying a library removes all it made and stops loading', async (context) => {
  const state = await subject(context);
  const people = state.people(3);
  state.frame(people, 99);
  assert.ok(state.frame(people, 99).every(Boolean));
  // Not while a frame is read back, but then again.
  state.fail = new Error('busy: reading');
  assert.throws(() => state.library.destroy(), coded('busy'));
  state.fail = undefined;
  state.library.destroy();
  state.library.destroy();
  assert.equal(state.held.size, 0);
  assert.deepEqual(state.library.state(), {
    strips: 0,
    bytes: 0,
    sharedBytes: 0,
    maximumBytes: 64 * 1024 * 1024,
    waiting: 0,
    waitingForRoom: 0,
    waitingForSheetRoom: 0,
    sheets: 0,
    sheetBytes: 0,
    sheetsGivenBack: 0,
    sharedSheetBytes: 0,
    maximumSheetBytes: 96 * 1024 * 1024,
  });
  assert.deepEqual(state.frame(people, 99), [undefined, undefined, undefined]);
  assert.deepEqual(state.frame(people, 99), [undefined, undefined, undefined]);

  const early = await subject(context, { load: false });
  let signal;
  let arrive;
  early.fetchSheet = (_address, given) => {
    signal = given;
    return new Promise((resolve) => (arrive = resolve));
  };
  const loading = early.library.loadSheets();
  early.fetchSheet = undefined;
  early.library.destroy();
  assert.ok(signal.aborted);
  arrive(blobOf(PNG));
  void loading;
  await settle();
  assert.deepEqual([early.held.size, early.errors], [0, []]);
});

test('a file too large for the device is refused', async (context) => {
  await assert.rejects(subject(context, { firstId: 0 }), coded('invalid-argument'));
  for (const change of [
    (f) => (f.actions.run = { millis: Array(9).fill(50) }),
    (f) => (f.frame = [8, 65]),
    (f) => (f.sheets[1].size = [16, 65]),
  ]) {
    const large = file();
    change(large);
    assert.throws(
      () => new FigureLibrary({ maximumTextureSide: 64 }, large, { firstId: 1 }),
      coded('limit-exceeded'),
    );
  }
});

/**
 * Moves shapes of a file into parts, by the label of each; returns the files of
 * the parts by name. Each has the sheets that its shapes use, numbered anew.
 */
function split(json, kinds) {
  const files = {};
  json.parts = {};
  for (const [label, names] of Object.entries(kinds)) {
    const used = [];
    // Written out, as rows may be shared.
    const moved = JSON.parse(
      JSON.stringify(Object.fromEntries(names.map((name) => [name, json.shapes[name]]))),
    );
    for (const { art } of Object.values(moved)) {
      for (const { frames } of Object.values(art)) {
        for (const entry of Object.values(frames ?? {}).flat(2)) {
          if (entry && !used.includes(entry[0])) {
            used.push(entry[0]);
          }
          if (entry) {
            entry[0] = used.indexOf(entry[0]);
          }
        }
      }
    }
    files[`${label}.json`] = {
      format: 'tilewright.figure-part/1',
      frame: json.frame,
      feet: json.feet,
      ...(json.pixels ? { pixels: json.pixels } : {}),
      // Beside the file of the part, which is in a folder of its own.
      sheets: used.map((sheet) => {
        const { color, ...more } = json.sheets[sheet];
        return { ...more, color: `../${color}` };
      }),
      shapes: moved,
    };
    json.parts[label] = {
      file: `more/${label}.json`,
      shapes: Object.fromEntries(names.map((name) => [name, json.shapes[name].place])),
    };
    names.forEach((name) => delete json.shapes[name]);
  }
  return files;
}

const KINDS = {
  weapons: ['sword', 'sword_two_hands', 'club'],
  hair: ['braid'],
  // The other form of the shield is in the file, that of the torch is not.
  shield: ['round_shield'],
  lights: ['torch', 'torch_belt', 'lamp'],
  caps: ['cap', 'horns'],
  rings: ['left_ring'],
};

/** Reads all parts of a file into it, in the order given. */
function joined(json, files, labels = Object.keys(files)) {
  const read = readFigureFile(json);
  const sheets = [...read.sheets];
  for (const label of labels) {
    const listed = [...read.parts.values()].find(({ file }) => file === `more/${label}`);
    const part = readFigurePart(files[label], read, listed, sheets.length);
    sheets.push(...part.sheets);
    part.shapes.forEach((shape, name) => read.shapes.set(name, shape));
  }
  return { read, sheets };
}

test('a file split into parts shows every look as the whole one', () => {
  const whole = readFigureFile(file());
  const json = file();
  const files = split(json, KINDS);
  const drawn = (read, sheets, look) =>
    resolveLook(read, look).map(({ art, ...layer }) => ({
      ...layer,
      points: art.points,
      frames: [...art.frames].map(([action, facings]) => [
        action,
        facings.map((parts) =>
          parts.map(
            (part) => part && { ...part, sheet: sheets[part.sheet].color.replace(/^\.\.\//, '') },
          ),
        ),
      ]),
    }));
  const names = [...Object.keys(file().shapes), 'sword_long_flame', 'cap_red', 'crown'];
  for (const labels of [Object.keys(files), Object.keys(files).reverse()]) {
    const { read, sheets } = joined(json, files, labels);
    for (const body of ['man', 'ox']) {
      for (const one of names) {
        for (const two of names) {
          for (const three of ['helmet', 'round_shield', 'crown']) {
            const parts = [one, two, three].map((shape) => ({ shape, place: 'head', dyes: [7] }));
            const look = { body, parts };
            assert.deepEqual(drawn(read, sheets, look), drawn(whole, whole.sheets, look));
          }
        }
      }
    }
  }
});

test('the other examples of docs/FIGURES.md fit its figure file', async () => {
  const text = await readFile(new URL('../../../docs/FIGURES.md', import.meta.url), 'utf8');
  const [json, ages, list, part] = [...text.matchAll(/```json\n([^]*?)```/g)].map(([, one]) =>
    JSON.parse(one),
  );
  const bodies = { ...json.bodies, ...ages.bodies };
  const read = readFigureFile({ ...json, ...ages, bodies, ...list });
  assert.equal(read.bodies.get('child').playable, false);
  const listed = read.parts.get('hair_braid_tips');
  assert.equal(listed.file, 'human.braid.json');
  const { shapes } = readFigurePart(part, read, listed, 1);
  const { frames, sheets } = shapes.get('hair_braid_tips').art.get('human');
  assert.equal(sheets.get(frames.get('stand')[0][0].sheet), 2);
});

test('names are looked up in all parts before one is read', () => {
  const json = file();
  split(json, KINDS);
  const read = readFigureFile(json);
  const look = (...parts) => {
    const lacks = [];
    const found = resolveLook(read, { body: 'man', parts }, lacks);
    return [...found.slice(1).map(({ name }) => name), ...lacks.map(({ file: { file } }) => file)];
  };
  assert.deepEqual(look({ shape: 'sword_long' }, { shape: 'helmet' }), [
    'helmet',
    'more/weapons.json',
  ]);
  assert.deepEqual(look({ shape: 'crown', place: 'head' }), ['more/caps.json']);
  assert.deepEqual(look({ shape: 'crown' }), []);
});

test('art like that of another shape is that art from other sheets', () => {
  const change = (tips) => (json) => {
    json.shapes.braid_tips = worn('hair', { art: { human: tips } });
    return json;
  };
  const written = change({ frames: { stand: facings([1, 0, 0, 2, 2, 1, 1]) } })(file());
  const alike = change({ like: 'braid', sheets: { 0: 1 } })(file());
  const art = (json) => readFigureFile(json).shapes.get('braid_tips').art.get('human');
  const { frames, points, sheets } = art(alike);
  const braid = readFigureFile(file()).shapes.get('braid').art.get('human');
  assert.deepEqual({ frames, points, used: new Set([0]) }, braid);
  assert.deepEqual(art(alike).used, art(written).used);
  assert.deepEqual([...sheets], [[0, 1]]);
  const [[one]] = frames.get('stand');
  assert.deepEqual(art(written).frames.get('stand')[0][0], { ...one, sheet: 1 });
  for (const tips of [
    { like: 'plait', sheets: { 0: 1 } },
    { like: 'horns', sheets: {} },
    { like: 'braid_tips', sheets: { 0: 1 } },
    { like: 'braid', sheets: {} },
    { like: 'braid', sheets: { 0: 1, 1: 0 } },
    { like: 'braid', sheets: { 1: 1 } },
    { like: 'braid', sheets: { 0: 4 } },
    { like: 'braid', sheets: { '00': 1 } },
    { like: 'braid', sheets: { 9: 1 } },
    { like: 'braid', sheets: { 0: 2 } },
    { like: 'braid', sheets: { 0: 3 } },
    { like: 'braid', sheets: { 0: 1 }, frames: {} },
    { like: 1, sheets: { 0: 1 } },
    { like: 'braid' },
  ]) {
    const json = change(tips)(file());
    json.sheets.push({ size: [8, 16], color: 'narrow.png' }, { size: [16, 8], color: 'low.png' });
    assert.throws(() => readFigureFile(json), coded('invalid-figure'), JSON.stringify(tips));
  }
});

test('a malformed list of parts is refused', () => {
  const list = (change) => {
    const json = file();
    split(json, KINDS);
    change(json.parts, json);
    return json;
  };
  assert.doesNotThrow(() => readFigureFile(list(() => {})));
  // The label means nothing, and neither does how a file is called.
  assert.doesNotThrow(() => readFigureFile(list((parts) => (parts.hair.file = '0a1b.json'))));
  // Two limits, of all shapes and of parts.
  const many = (count) => (parts) => {
    for (let index = Object.keys(file().shapes).length; index < count; index += 1) {
      parts.hair.shapes[`braid_${index}`] = 'hair';
    }
  };
  const empty = (count) => (parts) => {
    for (let index = Object.keys(parts).length; index < count; index += 1) {
      parts[`none_${index}`] = { file: 'none.json', shapes: {} };
    }
  };
  assert.doesNotThrow(() => readFigureFile(list(many(4_096))));
  assert.doesNotThrow(() => readFigureFile(list(empty(4_096))));
  for (const change of [
    (parts) => (parts.hair.file = ''),
    (parts) => delete parts.hair.file,
    (parts) => delete parts.hair.shapes,
    (parts) => (parts.hair.more = 1),
    (parts) => (parts.hair = 'more/hair.json'),
    (parts) => (parts['Bad Label'] = parts.hair),
    (parts) => (parts.hair.shapes.braid = 'tail'),
    (parts) => (parts.hair.shapes['Bad Name'] = 'hair'),
    // Once in the file and once in another part.
    (parts) => (parts.hair.shapes.helmet = 'head'),
    (parts) => (parts.hair.shapes.sword = 'weapon'),
    (parts, json) => (json.places[2].plain = 'braid'),
    // What a body wears, and what stands in for it, is in the file.
    (parts, json) => (json.bodies.man.wears = ['braid']),
    (parts, json) => (json.shapes.helmet.instead = 'cap'),
    many(4_097),
    empty(4_097),
  ]) {
    assert.throws(() => readFigureFile(list(change)), coded('invalid-figure'), String(change));
  }
});

test('a part that does not fit its file is refused', () => {
  const read = (change, label = 'lights') => {
    const json = file();
    const files = split(json, KINDS);
    change(files[`${label}.json`]);
    return () => joined(json, files, [`${label}.json`]);
  };
  assert.doesNotThrow(read(() => {}));
  const fine = file();
  const files = split(fine, KINDS);
  files['lights.json'].shapes.lamp.instead = 'braid';
  assert.throws(() => joined(fine, files, ['hair.json', 'lights.json']), {
    message: 'shapes.lamp.instead names braid, which is not in the part or its file',
  });
  const double = { ...file(), pixels: 2 };
  const { 'hair.json': hair } = split(double, KINDS);
  delete hair.pixels;
  assert.throws(() => joined(double, { 'hair.json': hair }), {
    message: 'pixels must be 2, as in the figure file',
  });
  let deep = [];
  for (let depth = 0; depth < 200_000; depth += 1) {
    deep = [deep];
  }
  for (const change of [
    (part) => (part.format = 'tilewright.figure/1'),
    (part) => (part.pixels = 2),
    (part) => (part.frame = [8, 11]),
    (part) => (part.feet = [4, 9]),
    (part) => (part.actions = {}),
    (part) => delete part.shapes.lamp,
    (part) => (part.shapes.candle = part.shapes.lamp),
    (part) => (part.shapes.lamp.place = 'back'),
    (part) => (part.shapes.lamp.place = 'tail'),
    (part) => (part.shapes.lamp.place = { toString: 1, valueOf: 1 }),
    (part) => (part.shapes.lamp.place = deep),
    (part) => (part.sheets[0].color = ''),
    (part) => (part.shapes.lamp.takes = ['tail']),
    (part) => (part.shapes.lamp.instead = 'candle'),
    // In another part, which may not be there.
    (part) => (part.shapes.lamp.instead = 'braid'),
    (part) => (part.shapes.lamp.art = { goat: {} }),
    // As many frames as the file says, on sheets of its own.
    (part) => (part.shapes.torch.art.human.frames.wave = facings([0, 0, 0, 1, 1, 0, 0])),
    (part) => (part.shapes.torch.art.human.frames.stand = facings([1, 0, 0, 1, 1, 0, 0])),
    // Of the same file only.
    (part) => (part.shapes.lamp.art.human = { like: 'helmet', sheets: { 0: 0 } }),
  ]) {
    assert.throws(read(change), coded('invalid-figure'), String(change));
  }
});

/**
 * A library whose file is split into parts. `asked` lists what was fetched, and
 * who is in `slow` answers when a test says so. Who is in `broken` fails.
 */
async function apart(context, options = {}, { json = file(), kinds = KINDS } = {}) {
  const files = split(json, kinds);
  const asked = [];
  const slow = new Map();
  const broken = new Set();
  const state = await subject(context, { load: false, ...options }, { json });
  state.fetchSheet = async (address, signal, info) => {
    const name = address.slice(address.lastIndexOf('/') + 1);
    asked.push({ name, address, signal, info });
    if (broken.has(name)) {
      throw new Error('offline');
    }
    if (slow.has(name)) {
      await new Promise((resolve, reject) => {
        slow.set(name, { resolve, reject });
        signal.addEventListener('abort', () => reject(signal.reason));
      });
    }
    return blobOf(info.kind === 'part' ? Buffer.from(JSON.stringify(files[name] ?? null)) : PNG);
  };
  const look = (...shapes) => ({ body: 'man', parts: shapes.map((shape) => ({ shape })) });
  /** Runs frames until nothing changes any more. */
  const run = async (people, frames = 12) => {
    let strips;
    for (let frame = 0; frame < frames; frame += 1) {
      strips = state.frame(people, 99);
      await settle();
    }
    return strips;
  };
  const names = () => asked.map(({ name }) => name);
  return Object.assign(state, { files, asked, slow, broken, look, run, names });
}
const layersOf = ({ layers }) => layers.length;

test('a part is fetched when somebody wears of it, and everybody shares it', async (context) => {
  const state = await apart(context);
  const bare = state.library.figure(state.look('helmet'));
  await state.run([bare]);
  assert.deepEqual(state.names(), ['a.png', 'a.guide.png']);
  const people = Array.from({ length: 200 }, (_, index) =>
    state.library.figure({ ...state.look('sword_long'), dyes: [index % 2] }),
  );
  assert.ok((await state.run(people)).every(Boolean));
  assert.deepEqual(state.names().slice(2), ['weapons.json', 'a.png', 'a.guide.png']);
  const [part, sheet] = state.asked.slice(2);
  assert.equal(part.address, 'https://art.example/figures/more/weapons.json');
  // From where the part is.
  assert.equal(sheet.address, 'https://art.example/figures/a.png');
  assert.deepEqual(state.errors, []);
});

test('who waits for parts gets one new picture, once all are there', async (context) => {
  const state = await apart(context);
  const before = state.library.figure(state.look('helmet'));
  const [old] = await state.run([before]);
  const { length } = state.made;
  for (const name of ['weapons.json', 'shield.json', 'rings.json']) {
    state.slow.set(name);
  }
  const after = state.library.figure(state.look('sword', 'round_shield', 'left_ring'), before);
  const newcomer = state.library.figure(state.look('sword', 'round_shield', 'left_ring'));
  await state.run([after, newcomer]);
  // Side by side, not one after the other.
  assert.deepEqual(state.names().slice(2), ['weapons.json', 'shield.json', 'rings.json']);
  assert.equal(state.library.state().waiting, 2);
  for (const name of ['shield.json', 'weapons.json', 'rings.json']) {
    const [kept, none] = await state.run([after, newcomer]);
    assert.equal(kept, old);
    assert.equal(none, undefined);
    assert.equal(state.made.length, length);
    state.slow.get(name).resolve();
  }
  const [one, two] = await state.run([after, newcomer]);
  assert.equal(one, two);
  assert.equal(state.made.length, length + 1);
  assert.equal(layersOf(state.made.at(-1)), 4);
  assert.equal(state.library.state().waiting, 0);
});

test('a fetch that never answers holds nobody else up', async (context) => {
  const state = await apart(context);
  state.slow.set('weapons.json').set('ring.png');
  const stuck = [state.look('sword'), state.look('left_ring')];
  const others = [state.look('braid'), state.look('round_shield'), state.look('helmet')];
  const people = [...stuck, ...others].map((look) => state.library.figure(look));
  const strips = await state.run(people);
  assert.deepEqual(strips.map(Boolean), [false, false, true, true, true]);
  assert.equal(state.library.state().waiting, 2);
});

test('a part that fails leaves its shapes out until it loads', async (context) => {
  const state = await apart(context);
  state.slow.set('weapons.json');
  const figure = state.library.figure(state.look('sword', 'braid'));
  await state.run([figure]);
  state.slow.get('weapons.json').reject(new Error('offline'));
  const [without] = await state.run([figure]);
  assert.equal(layersOf(state.made.at(-1)), 2);
  assert.deepEqual(state.errors, ['resource']);
  state.clock += 4_000;
  await state.run([figure]);
  const tries = () => state.names().filter((name) => name === 'weapons.json').length;
  assert.equal(tries(), 1);
  state.clock += 1_000;
  await state.run([figure]);
  assert.equal(tries(), 2);
  // Nobody waits for another try.
  const newcomer = state.library.figure(state.look('sword', 'braid'));
  const [still, second] = await state.run([figure, newcomer]);
  assert.equal(still, without);
  assert.equal(second, without);
  state.slow.get('weapons.json').reject(new Error('offline'));
  await settle();
  assert.deepEqual(state.errors, ['resource']);
  state.slow.delete('weapons.json');
  state.clock += 5_000;
  const [whole] = await state.run([figure]);
  assert.notEqual(whole, without);
  assert.equal(layersOf(state.made.at(-1)), 3);
});

test('a part that cannot be read adds nothing', async (context) => {
  const state = await apart(context);
  const good = state.files['weapons.json'];
  const figure = state.library.figure(state.look('sword'));
  const other = [{ size: [65, 16], color: 'wide.png' }];
  for (const [bad, code] of [
    [undefined, 'invalid-figure'],
    [{ ...good, shapes: {} }, 'invalid-figure'],
    [{ ...good, sheets: [...good.sheets, ...other] }, 'limit-exceeded'],
    [{ ...good, frame: ' '.repeat(16 * 1024 * 1024) }, 'limit-exceeded'],
  ]) {
    state.files['weapons.json'] = bad;
    state.errors.length = 0;
    await state.run([figure]);
    assert.deepEqual(state.errors, [code]);
    assert.equal(layersOf(state.made.at(-1)), 1);
    state.clock += 5_000;
  }
  state.files['weapons.json'] = good;
  await state.run([figure]);
  assert.equal(layersOf(state.made.at(-1)), 2);
});

test('one part is read in a frame, however many arrive', async (context) => {
  const state = await apart(context);
  const shapes = ['sword', 'braid', 'round_shield', 'torch', 'left_ring'];
  const people = shapes.map((shape) => state.library.figure(state.look(shape)));
  const { parse: before } = JSON;
  const parse = context.mock.method(JSON, 'parse', (text) => {
    state.clock += 1;
    return before(text);
  });
  state.frame(people, 0);
  await settle();
  assert.equal(state.asked.filter(({ info }) => info.kind === 'part').length, 5);
  assert.equal(parse.mock.callCount(), 0);
  for (let count = 1; count <= 5; count += 1) {
    state.frame(people, 0);
    assert.equal(parse.mock.callCount(), count);
    // That was this frame's one step.
    assert.equal(state.count, 0);
    await settle();
  }
  // Then come the last sheets, and one picture in each frame.
  for (let frame = 0; frame < 6; frame += 1) {
    state.frame(people, 0);
    assert.ok(state.count <= 1);
    await settle();
  }
  assert.ok(state.frame(people, 0).every(Boolean));
});

test('who takes a piece off waits for it no longer', async (context) => {
  const state = await apart(context);
  state.slow.set('weapons.json');
  const look = { ...state.look('sword', 'braid'), dyes: [1] };
  look.parts[0].dyes = [2];
  const before = state.library.figure(look);
  await state.run([before]);
  // The page may use its look again.
  look.dyes[0] = 3;
  look.parts[0].dyes[0] = 4;
  look.parts.pop();
  const after = state.library.figure(state.look('braid'), before);
  const [strip] = await state.run([after]);
  assert.ok(strip);
  assert.equal(state.library.state().waiting, 0);
  state.slow.get('weapons.json').resolve();
  const { length } = state.made;
  assert.deepEqual(await state.run([after]), [strip]);
  assert.equal(state.made.length, length);
  await state.run([before]);
  const colors = state.made.at(-1).layers.map(({ dyes }) => dyes[0]?.color);
  assert.deepEqual(colors, [1, undefined, 2]);
});

test('a library that ends takes no part that is on its way', async (context) => {
  const state = await apart(context);
  state.slow.set('weapons.json');
  const figure = (shape) => state.library.figure(state.look(shape));
  state.frame([figure('sword'), figure('braid')], 9);
  // One has arrived and is not read.
  await settle();
  state.library.destroy();
  await settle();
  assert.equal(state.asked.at(-1).signal.aborted, true);
  state.library.work();
  await settle();
  assert.deepEqual(state.errors, []);
  assert.equal(state.held.size, 0);
  assert.equal(state.names().filter((name) => name.endsWith('.json')).length, 2);
});

test('a device lost while a part is on its way is told as ever', async (context) => {
  const state = await apart(context);
  state.slow.set('weapons.json');
  const figure = state.library.figure(state.look('sword'));
  await state.run([figure]);
  state.fail = new TilewrightError('device-lost', 'gone');
  state.slow.get('weapons.json').resolve();
  await settle();
  // It is read all the same; the sheets say why they cannot be had.
  for (let frame = 0; frame < 2; frame += 1) {
    state.frame([figure], 9);
    await settle();
  }
  assert.deepEqual(state.names().slice(-2), ['a.png', 'a.guide.png']);
  assert.deepEqual(state.errors, ['device-lost']);
});

test('a look that is too large once its parts are there goes without them', async (context) => {
  const state = await apart(context, {}, { kinds: { hair: ['braid'] } });
  const parts = Array(32).fill('helmet').with(0, 'braid');
  const figure = state.library.figure(state.look(...parts));
  const larger = state.look(...parts, 'helmet');
  assert.throws(() => state.library.figure(larger), coded('limit-exceeded'));
  await state.run([figure]);
  // The helmet takes the place of the braid, so this one fits.
  assert.deepEqual(state.errors, []);
  assert.equal(layersOf(state.made.at(-1)), 32);
  const large = await apart(context, {}, { kinds: { hair: ['cap'] } });
  const crowd = large.library.figure(large.look('cap', ...Array(31).fill('sword')));
  await large.run([crowd]);
  assert.deepEqual(large.errors, ['limit-exceeded']);
  assert.equal(layersOf(large.made.at(-1)), 32);
  assert.equal(large.library.state().waiting, 0);
});

test('art like that of another shape is drawn from its own sheets', async (context) => {
  const json = file();
  json.sheets.push({ size: [16, 16], color: 'tips.png' });
  json.shapes.club_tips = worn('weapon', { art: { human: { like: 'club', sheets: { 0: 0 } } } });
  const state = await apart(context, {}, { json, kinds: { clubs: ['club', 'club_tips'] } });
  const part = state.files['clubs.json'];
  // Two sheets of its own, which the library counts after those of the file.
  part.sheets = [{ size: [16, 16], color: 'club.png' }, { size: [16, 16], color: 'tips.png' }];
  part.shapes.club_tips.art.human.sheets = { 0: 1 };
  assert.equal(await state.library.load('club_tips'), true);
  assert.deepEqual(state.names(), ['clubs.json', 'tips.png']);
  const tips = [...state.held.keys()].at(-1);
  const [strip] = await state.run([state.library.figure(state.look('club_tips'))]);
  const [, layer] = state.made.at(-1).layers;
  assert.equal(layer.texture.id, tips);
  assert.deepEqual(layer.parts[0].source, [0, 0]);
  assert.deepEqual(strip.points.get('weapon.tip'), [{ x: 3, y: -2.5, front: false }]);
  assert.ok(!state.names().includes('club.png'));
  assert.deepEqual(state.errors, []);
});

test('the page learns what each fetch is for', async (context) => {
  const json = file();
  json.sheets.push({ size: [16, 16], color: 'belt.png' }, { size: [16, 16], color: 'body.png' });
  for (const name of ['torch_belt', 'round_shield_back']) {
    json.shapes[name].art.human.frames.stand = facings([2, 0, 0, 2, 2, 1, 1]);
  }
  json.bodies.man.art.frames.stand = facings([3, 0, 0, 4, 8, 2, 1]);
  const kinds = { lights: ['torch', 'torch_belt'], shield: ['round_shield'] };
  const state = await apart(context, {}, { json, kinds });
  const look = state.look('torch', 'round_shield', 'round_shield_back', 'torch_belt');
  const figure = state.library.figure(look);
  await state.run([figure]);
  const infos = (name) =>
    state.asked
      .filter((one) => one.name === name)
      .map(({ info: { kind, shapes } }) => [kind, ...shapes]);
  assert.deepEqual(infos('lights.json'), [['part', 'torch', 'torch_belt']]);
  assert.deepEqual(infos('body.png'), [['sheet']]);
  // Of the file: the shield that uses it through its `instead` was not known yet.
  // Of the part: the torch uses it only through its `instead`.
  assert.deepEqual(infos('belt.png'), [
    ['sheet', 'round_shield_back'],
    ['sheet', 'torch', 'torch_belt'],
  ]);
});

test('a sheet of the file names a shape of a part that hangs on it', async (context) => {
  const json = file();
  json.sheets.push({ size: [16, 16], color: 'belt.png' });
  json.shapes.round_shield_back.art.human.frames.stand = facings([2, 0, 0, 2, 2, 1, 1]);
  const state = await apart(context, {}, { json, kinds: { shield: ['round_shield'] } });
  await state.run([state.library.figure(state.look('round_shield', 'sword_two_hands'))]);
  const { info } = state.asked.find(({ name }) => name === 'belt.png');
  assert.deepEqual(info, { kind: 'sheet', shapes: ['round_shield_back', 'round_shield'] });
});

test('the places of all shapes are known from the start', async (context) => {
  const state = await apart(context);
  const places = Object.entries(file().shapes).map(([name, { place }]) => [name, place]);
  assert.deepEqual([...state.library.places].sort(), places.sort());
  assert.deepEqual(state.asked, []);
});

test('sheets of parts give their memory back as well, with their guides', async (context) => {
  const state = await apart(context);
  await state.library.loadSheets();
  const { sheets } = state.library.state();
  assert.ok(sheets > 6);
  // At once, as nobody has needed them yet.
  state.library.maximumSheetBytes = 1;
  state.library.work();
  const after = state.library.state();
  assert.deepEqual([after.sheets, after.sheetsGivenBack], [0, sheets]);
});

test('all parts and sheets can be loaded at once', async (context) => {
  const state = await apart(context);
  await state.library.loadSheets();
  assert.equal(state.asked.filter(({ info }) => info.kind === 'part').length, 6);
  const { length } = state.asked;
  const figure = state.library.figure(state.look('sword_two_hands', 'round_shield', 'torch'));
  state.frame([figure], 9);
  assert.ok(state.frame([figure], 9)[0]);
  assert.equal(state.asked.length, length);
});

test('a shape can be loaded before anybody wears it', async (context) => {
  const json = file();
  json.sheets.push({ size: [16, 16], color: 'waving.png' }, { size: [16, 16], color: 'belt.png' });
  // One movement and the other form have sheets of their own.
  json.shapes.torch.art.human.frames.wave = Array(8).fill([[2, 0, 0, 2, 2, 1, 1], null]);
  json.shapes.torch_belt.art.human.frames.stand = facings([3, 0, 0, 2, 2, 1, 1]);
  const state = await apart(context, {}, { json });
  const count = (name) => state.names().filter((one) => one === name).length;
  assert.deepEqual(await Promise.all([state.library.load('torch'), state.library.load('torch')]), [
    true,
    true,
  ]);
  assert.deepEqual(state.names().sort(), [
    'a.guide.png',
    'a.png',
    'belt.png',
    'lights.json',
    'waving.png',
  ]);
  // Of the file itself, and one that is there already.
  assert.equal(await state.library.load('helmet'), true);
  assert.equal(await state.library.load('torch'), true);
  assert.equal(count('lights.json'), 1);
  for (const name of ['torch_long', 'crown', '', 'constructor']) {
    assert.equal(await state.library.load(name), false);
  }
  assert.deepEqual(state.errors, []);
});

test('loading a shape tells at once that something of it fails', async (context) => {
  const json = file();
  json.sheets.push({ size: [16, 16], color: 'waving.png' });
  json.shapes.torch.art.human.frames.wave = Array(8).fill([[2, 0, 0, 2, 2, 1, 1], null]);
  const state = await apart(context, {}, { json });
  state.slow.set('waving.png').set('a.png');
  const loading = state.library.load('torch');
  await settle();
  state.slow.get('waving.png').reject(new Error('offline'));
  // The other sheet is still on its way.
  assert.equal(await loading, false);
  assert.equal(await state.library.load('torch'), false);
  state.slow.get('a.png').resolve();
  state.slow.clear();
  state.clock += 5_000;
  assert.equal(await state.library.load('torch'), true);
  assert.deepEqual(state.errors, ['resource']);

  state.slow.set('weapons.json');
  const part = state.library.load('sword');
  await settle();
  state.slow.get('weapons.json').reject(new Error('offline'));
  assert.equal(await part, false);
  state.slow.clear();
  state.clock += 5_000;
  state.fetchSheet = () => new Promise(() => undefined);
  const never = state.library.load('sword');
  state.library.destroy();
  assert.equal(await never, false);
  // Its part is still on its way for a page that does not heed the signal.
  assert.equal(await state.library.load('sword'), false);
  assert.equal(await state.library.load('helmet'), false);
});

test('loading a shape takes no picture that somebody shows', async (context) => {
  const state = await apart(context);
  const figure = state.library.figure(state.look('helmet'));
  const [strip] = await state.run([figure]);
  state.store = [...state.held.values()].reduce((sum, bytes) => sum + bytes, 0);
  state.sheetBytes = 4;
  assert.equal(await state.library.load('sword'), false);
  assert.deepEqual(state.errors, ['limit-exceeded']);
  assert.deepEqual(state.frame([figure], 9), [strip]);
});

/** A file with grown-ups, a teen, and a child who may have a braid as they do. */
function family() {
  const json = file();
  json.actions.stand.age_groups = ['child', 'teen', 'adult'];
  json.actions.point = { millis: [100, 100], age_groups: ['child'] };
  const body = [0, 0, 0, 4, 4, 2, 1];
  json.bodies.child = {
    build: 'small',
    age_group: 'child',
    playable: false,
    areas: ['leather', 'cloth', 'cloth', 'leather'],
    art: {
      frames: { stand: facings(body), point: Array(8).fill([body, body]).with(2, null) },
      points: { hand: { stand: facings([1, 5, 1]) } },
    },
  };
  json.bodies.teen = {
    build: 'tall',
    age_group: 'teen',
    playable: false,
    areas: [],
    art: { frames: { stand: facings(body) } },
  };
  json.shapes.braid.age_groups = ['child', 'adult'];
  json.shapes.braid.art.small = { frames: { stand: facings([0, 0, 0, 2, 2, 1, 1]) } };
  json.shapes.bow = worn('head', {
    age_groups: ['child'],
    takes: ['hair', 'back', 'shield'],
    art: { small: { frames: { stand: facings([0, 0, 0, 2, 2, 1, 1]) } } },
  });
  return json;
}

test('a file without a word on age is for adults whom players may choose', () => {
  const read = readFigureFile(file());
  for (const { ageGroup, playable } of read.bodies.values()) {
    assert.deepEqual([ageGroup, playable], ['adult', true]);
  }
  const some = file();
  some.bodies.man.playable = false;
  assert.equal(readFigureFile(some).bodies.get('man').playable, false);
});

test('a child wears only what is made for it, and is never without a body', () => {
  const read = readFigureFile(family());
  const names = (...parts) =>
    resolveLook(read, { body: 'child', parts }).map(({ name }) => name);
  assert.deepEqual(names({ shape: 'braid' }), ['child', 'braid']);
  // Neither the piece nor the plain one of its place has art for a child.
  assert.deepEqual(names({ shape: 'helmet', place: 'head' }, { shape: 'round_shield' }), ['child']);
  // Whatever it takes: the clothes are in the body.
  assert.deepEqual(names({ shape: 'braid' }, { shape: 'bow' }), ['child', 'bow']);
});

test('a file that breaks a rule on age is refused', () => {
  const nothing = Array(8).fill(null);
  const body = [0, 0, 0, 4, 4, 2, 1];
  const small = { frames: { stand: facings([0, 0, 0, 2, 2, 1, 1]) } };
  for (const [change, path] of [
    [(f) => delete f.bodies.child.playable, 'bodies.child.playable'],
    [(f) => (f.bodies.child.playable = true), 'bodies.child.playable'],
    [(f) => (f.bodies.child.playable = 0), 'bodies.child.playable'],
    [(f) => (f.bodies.teen.playable = true), 'bodies.teen.playable'],
    [(f) => (f.bodies.man.playable = null), 'bodies.man.playable'],
    [(f) => (f.bodies.child.age_group = 'toddler'), 'bodies.child.age_group'],
    // Not the same as nothing, which means an adult.
    [(f) => (f.bodies.teen.age_group = null), 'bodies.teen.age_group'],
    [(f) => (f.bodies.child.wears = []), 'bodies.child.wears'],
    [(f) => (f.bodies.teen.wears = []), 'bodies.teen.wears'],
    // One frame of a facing without the child.
    [(f) => (f.bodies.child.art.frames.point[0] = [null, body]), 'bodies.child.art.frames.point'],
    [(f) => (f.bodies.child.art.frames.point[6] = [body, null]), 'bodies.child.art.frames.point'],
    [(f) => (f.bodies.teen.build = 'small'), 'bodies.teen.build'],
    [(f) => (f.bodies.child.build = 'human'), 'bodies.child.build'],
    [(f) => delete f.bodies.child.age_group, 'bodies.child.art.frames.point'],
    [(f) => (f.bodies.child.art.frames.wave = nothing), 'bodies.child.art.frames.wave'],
    [(f) => (f.bodies.child.art.points.hand.wave = nothing), 'bodies.child.art.points.hand.wave'],
    // The one at rest is for everybody in the file.
    [(f) => delete f.actions.stand.age_groups, 'bodies.child.art.frames.stand'],
    [(f) => (f.actions.stand.age_groups = ['child', 'teen']), 'bodies.man.art.frames.stand'],
    [(f) => (f.shapes.helmet.art.small = small), 'shapes.helmet.art.small'],
    [(f) => (f.shapes.braid.age_groups = ['child', 'teen']), 'shapes.braid.art.human'],
    [(f) => (f.shapes.braid.art.small.frames.wave = nothing), 'shapes.braid.art.small.frames.wave'],
    [
      (f) => (f.shapes.braid.art.small.points = { tip: { wave: nothing } }),
      'shapes.braid.art.small.points.tip.wave',
    ],
    [
      (f) => (f.shapes.helmet.art.small = { like: 'braid', sheets: { 0: 0 } }),
      'shapes.helmet.art.small',
    ],
    [(f) => (f.shapes.braid.age_groups = []), 'shapes.braid.age_groups'],
    [(f) => (f.shapes.braid.age_groups = 'child'), 'shapes.braid.age_groups'],
    [(f) => (f.shapes.helmet.age_groups = null), 'shapes.helmet.age_groups'],
    [(f) => (f.actions.point.age_groups = ['child', 'baby']), 'actions.point.age_groups'],
  ]) {
    // Written out, as rows may be shared.
    const bad = JSON.parse(JSON.stringify(family()));
    change(bad);
    assert.throws(
      () => readFigureFile(bad),
      (error) => coded('invalid-figure')(error) && error.message.startsWith(`${path} `),
      String(change),
    );
  }
});

test('a part keeps the rules on age of its file', () => {
  const json = family();
  const files = split(json, { hair: ['braid'] });
  assert.doesNotThrow(() => joined(json, files));
  delete files['hair.json'].shapes.braid.age_groups;
  assert.throws(() => joined(json, files), coded('invalid-figure'));
});

test('a figure file and its parts can be checked without a browser', () => {
  const json = family();
  const files = split(json, { hair: ['braid'], arms: ['sword'] });
  const { 'hair.json': hair, 'arms.json': arms } = files;
  assert.deepEqual(
    [...checkFigureFile(json, { hair, arms })],
    [
      ['man', { ageGroup: 'adult', playable: true }],
      ['ox', { ageGroup: 'adult', playable: true }],
      ['child', { ageGroup: 'child', playable: false }],
      ['teen', { ageGroup: 'teen', playable: false }],
    ],
  );
  assert.equal(checkFigureFile(file()).size, 2);
  // A part may be listed without shapes, and is checked like the others.
  const legs = { ...hair, sheets: [], shapes: {} };
  const more = { ...json, parts: { ...json.parts, legs: { file: 'legs.json', shapes: {} } } };
  assert.equal(checkFigureFile(more, { hair, arms, legs }).size, 4);
  assert.throws(() => checkFigureFile(more, { hair, arms }), /parts\.legs is not given/);
  for (const [parts, message] of [
    [{ hair }, /^parts\.arms is not given/],
    [undefined, /^parts\.hair is not given/],
    [{ hair, arms, legs: arms }, /^parts\.legs is not listed/],
    [{ hair: arms, arms }, /^the part hair: shapes\.sword /],
    [{ hair, arms: hair }, /^the part arms: shapes\.braid /],
  ]) {
    assert.throws(
      () => checkFigureFile(json, parts),
      (error) => coded('invalid-figure')(error) && message.test(error.message),
    );
  }
  assert.throws(() => checkFigureFile({}), coded('invalid-figure'));
});

test('a library tells which bodies a player may choose', async (context) => {
  const { library } = await subject(context, { load: false }, { json: family() });
  assert.deepEqual(library.bodies.get('child'), { ageGroup: 'child', playable: false });
  assert.deepEqual([...library.bodies.keys()], ['man', 'ox', 'child', 'teen']);
});

test('a strip names the pieces of its look that failed', async (context) => {
  const state = await apart(context);
  state.broken.add('weapons.json').add('ring.png');
  const looks = [
    // By the names in the look, each once. What the file lacks is not among them.
    state.look('sword_long', 'sword_long', 'left_ring', 'right_ring', 'crown'),
    state.look('left_ring'),
    state.look('sword'),
    state.look(),
  ];
  const people = looks.map((look) => state.library.figure(look));
  assert.deepEqual(state.frame(people, 99), [undefined, undefined, undefined, undefined]);
  const strips = await state.run(people);
  const missing = (list) => list.map((strip) => strip.missing);
  assert.deepEqual(missing(strips), [
    ['left_ring', 'right_ring', 'sword_long'],
    ['left_ring'],
    ['sword'],
    [],
  ]);
  // Two who show the same picture, of whom one has no sword to miss.
  assert.equal(strips[2].texture, strips[3].texture);
  // Whoever changes from one to the other gets the strip of the new look.
  const armed = state.library.figure(state.look('sword'), people[3]);
  assert.equal(armed.strip('stand', 4), strips[2]);
  assert.equal(state.library.figure(state.look(), armed).strip('stand', 4), strips[3]);
  // The same strips as long as nothing changes, also while it is tried again.
  const same = (list) => list.every((strip, index) => strip === strips[index]);
  assert.ok(same(state.frame(people, 99)));
  state.clock += 5_000;
  assert.ok(same(await state.run(people)));
  state.broken.clear();
  state.clock += 5_000;
  const whole = await state.run(people);
  assert.deepEqual(missing(whole), [[], [], [], []]);
  assert.equal(whole[3], strips[3]);
  assert.notEqual(whole[2].texture, strips[2].texture);
});

test('a strip names only pieces whose own sheet failed', async (context) => {
  const json = file();
  json.sheets.push({ size: [16, 16], color: 'bad.png' });
  const waving = (sheet) => Array(8).fill([[sheet, 0, 0, 2, 2, 1, 1], null]);
  const { man } = json.bodies;
  const { braid, sword, torch_belt: belt, cap } = json.shapes;
  man.art.frames.wave = waving(0);
  braid.art.human.frames.wave = waving(0);
  // Sound from one side, and when it does not wave.
  sword.art.human.frames.wave = waving(2).with(0, waving(0)[0]);
  // Stands in for the torch, whose place the shield takes.
  belt.art.human.frames.wave = waving(2);
  // The body has it on by itself, so no look names it.
  cap.art.human.frames.wave = waving(2);
  man.wears = ['cap'];
  const state = await apart(context, {}, { json, kinds: {} });
  state.broken.add('bad.png');
  const look = state.look('sword_long', 'braid', 'torch', 'round_shield');
  const figure = state.library.figure(look);
  const missing = async (action, facing) => {
    for (let frame = 0; frame < 3; frame += 1) {
      state.frame([figure], 99, facing, action);
      await settle();
    }
    const strip = figure.strip(action, facing);
    assert.deepEqual([strip.action, strip.facing], [action, facing]);
    return strip.missing;
  };
  assert.deepEqual(await missing('wave', 4), ['torch', 'sword_long']);
  assert.deepEqual(await missing('wave', 1), ['torch']);
  assert.deepEqual(await missing('stand', 4), []);
});

test('a strip does not name what is hidden or on its way', async (context) => {
  const json = file();
  json.shapes.helmet.hides = ['hair'];
  json.shapes.helmet.takes = [];
  const state = await apart(context, {}, { json });
  state.slow.set('hair.json').set('weapons.json');
  const look = state.look('braid', 'helmet');
  const hidden = state.library.figure(look);
  const bare = state.library.figure(state.look('braid'));
  await state.run([hidden, bare]);
  state.slow.get('hair.json').reject(new Error('offline'));
  const [one, two] = await state.run([hidden, bare]);
  assert.deepEqual([one.missing, two.missing], [[], ['braid']]);
  // The old picture stays while the sword is on its way, and so does its list.
  const next = state.library.figure(state.look('sword'), bare);
  assert.deepEqual(await state.run([next]), [two]);
  state.slow.get('weapons.json').reject(new Error('offline'));
  assert.deepEqual((await state.run([next]))[0].missing, ['sword']);
});

test('a strip names a piece for whose sheet the store has no room', async (context) => {
  const state = await apart(context);
  await state.run([state.library.figure(state.look())]);
  state.sheetBytes = 4_000;
  state.store = 3_000;
  const [strip] = await state.run([state.library.figure(state.look('left_ring'))]);
  assert.deepEqual(strip.missing, ['left_ring']);
  assert.deepEqual(state.errors, ['limit-exceeded']);
});

test('all libraries of a renderer share the bound of their pictures', async (context) => {
  const state = await subject(context, { maximumBytes: 6 * ONE });
  const first = state.library;
  const second = state.another();
  await second.loadSheets();
  const people = (library, from, count) =>
    Array.from({ length: count }, (_, index) =>
      library.figure({ body: 'man', dyes: [from + index] }),
    );
  /** One frame of both, in which these are seen. Returns how many have a picture. */
  const frame = (...crowds) => {
    [first, second].forEach((library) => library.work(99));
    const strips = crowds.flat().map((figure) => figure.strip('stand', 4));
    assert.ok(strips.every((strip) => !strip || state.held.has(strip.texture.id)));
    return strips.filter(Boolean).length;
  };
  const [old, seen] = [people(first, 0, 2), people(first, 10, 2)];
  frame(old, seen);
  assert.equal(frame(old, seen), 4);
  frame(seen);
  frame(seen);
  // Two more fit, and two take the place of those whom nobody sees any more.
  const others = people(second, 20, 6);
  frame(seen, others);
  assert.equal(frame(seen, others), 6);
  assert.deepEqual([first.state().strips, second.state().strips], [2, 4]);
  assert.deepEqual([first.state().sharedBytes, first.state().bytes], [6 * ONE, 2 * ONE]);
  assert.equal(second.state().waitingForRoom, 2);
  // The first library stops: what it showed goes too, and everybody is seen.
  for (let round = 0; round < 4; round += 1) {
    second.work(99);
    others.forEach((figure) => figure.strip('stand', 4));
  }
  assert.ok(others.every((figure) => figure.strip('stand', 4)));
  assert.deepEqual([first.state().strips, second.state().strips], [0, 6]);
  // It starts again and finds that they have gone.
  second.maximumBytes = 8 * ONE;
  assert.equal(first.maximumBytes, 8 * ONE);
  assert.equal(first.state().maximumBytes, 8 * ONE);
  frame(seen, others);
  assert.equal(frame(seen, others), 8);
  // One library more does not change what the page has set.
  assert.equal(new FigureLibrary(state.renderer, file(), { firstId: 1 }).maximumBytes, 8 * ONE);
  second.destroy();
  assert.equal(first.state().sharedBytes, 2 * ONE);
  first.destroy();
  assert.equal(first.state().sharedBytes, 0);
});

test('a library takes no picture that another gave out in this frame', async (context) => {
  const state = await subject(context, { maximumBytes: 2 * ONE });
  const [first, second] = [state.library, state.another()];
  await second.loadSheets();
  const look = (library, dye) => library.figure({ body: 'man', dyes: [dye] });
  const [one, two] = [look(first, 1), look(first, 2)];
  state.frame([one, two], 99);
  state.frame([one, two], 99);
  // Nobody has seen them for a while. Now the first is asked for again, after `work`.
  for (let round = 0; round < 3; round += 1) {
    first.work(99);
    second.work(99);
  }
  first.work(99);
  const strip = look(first, 1).strip('stand', 4);
  const newcomer = look(second, 3);
  newcomer.strip('stand', 4);
  second.work(99);
  assert.ok(strip && state.held.has(strip.texture.id));
  // The other one went.
  assert.ok(newcomer.strip('stand', 4));
  assert.equal(first.state().strips, 1);
});

test('whichever library works first, no picture goes that somebody shows', async (context) => {
  const state = await subject(context, { maximumBytes: 4 * ONE });
  const libraries = [state.library, state.another()];
  await libraries[1].loadSheets();
  const crowds = libraries.map((library, index) =>
    [0, 1, 2, 3].map((dye) => library.figure({ body: 'man', dyes: [index * 10 + dye] })),
  );
  const shown = [];
  for (let frame = 0; frame < 9; frame += 1) {
    const order = frame < 4 ? [0, 1] : [1, 0];
    const strips = order.flatMap((index) => {
      libraries[index].work(99);
      return crowds[index].map((figure) => figure.strip('stand', 4));
    });
    assert.ok(strips.every((strip) => !strip || state.held.has(strip.texture.id)));
    shown.push(strips.filter(Boolean).length);
  }
  assert.deepEqual(shown.slice(1), Array(8).fill(4));
  // Those of the first came first, and nobody took a place from them.
  assert.equal(libraries[1].state().waitingForRoom, 4);
  assert.deepEqual(state.removed, []);
});

test('with both bounds too low nothing is loaded or made again and again', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 3 * SHEET, maximumBytes: 5 * WORN });
  const crowds = [state.library, state.another()].map((library) => [
    library,
    [0, 1, 2, 3].map((cap) => state.wear(cap, library)),
  ]);
  const people = crowds.flatMap(([, some]) => some);
  const strips = () => people.map((figure) => figure.strip('stand', 4));
  await rush(state, crowds, 60);
  const [before, made] = [strips(), state.made.length];
  assert.equal(before.filter(Boolean).length, 5);
  state.news();
  await rush(state, crowds, 60);
  assert.deepEqual([strips(), state.made.length, state.news()], [before, made, []]);
  assert.equal(crowds.reduce((sum, [library]) => sum + library.state().waitingForRoom, 0), 3);
  // Those who wait come once others leave, whose pictures go.
  const [[first, some], [second, others]] = crowds;
  await rush(state, [[first, some.slice(3)], [second, others]], 30);
  assert.ok(others.every((figure) => figure.strip('stand', 4)));
  assert.ok(first.state().sharedBytes <= 5 * WORN);
});

test('the picture not shown for the longest time goes first, of any library', async (context) => {
  const state = await subject(context, { maximumBytes: 3 * ONE });
  const [first, second] = [state.library, state.another()];
  await second.loadSheets();
  const look = (library, dye) => library.figure({ body: 'man', dyes: [dye] });
  /** Some frames in which one person is seen; returns the texture. */
  const see = (library, figure) => {
    let strip;
    for (let frame = 0; frame < 4; frame += 1) {
      first.work(99);
      second.work(99);
      strip = figure.strip('stand', 4);
    }
    return strip.texture.id;
  };
  const [one, two, three] = [look(first, 1), look(second, 2), look(first, 3)];
  const [oldest, middle] = [see(first, one), see(second, two)];
  see(first, three);
  assert.equal(see(first, one), oldest);
  for (let frame = 0; frame < 3; frame += 1) {
    first.work(99);
  }
  see(second, look(second, 4));
  assert.deepEqual(state.removed, [middle]);
  // What the store has room for counts for all as well.
  state.store = 3 * ONE;
  first.maximumBytes = 9 * ONE;
  see(first, look(first, 5));
  see(second, look(second, 6));
  assert.deepEqual([first.state().sharedBytes, state.errors], [3 * ONE, ['limit-exceeded']]);
});

test('who waited longest for room comes first, whatever library they are of', async (context) => {
  const dressed = (library, dye) => library.figure({ body: 'man', dyes: [dye] });
  for (const order of [[0, 1], [1, 0]]) {
    // Somebody new comes to the first library all the time, or two turn there in turns.
    for (const comes of [true, false]) {
      const state = await subject(context, { maximumBytes: 3 * ONE });
      const libraries = [state.library, state.another()];
      await libraries[1].loadSheets();
      const crowd = [0, 1, 2, 3].slice(comes ? 0 : 2).map((dye) => dressed(libraries[0], dye));
      const other = dressed(libraries[1], 50);
      // Waits before all others and leaves again.
      const gone = dressed(libraries[1], 60);
      let served;
      for (let frame = 0; frame < 60 && !served; frame += 1) {
        if (comes && frame % 4 === 0) {
          crowd.shift();
          crowd.push(dressed(libraries[0], 100 + frame));
        }
        order.forEach((index) => libraries[index].work(99));
        crowd.forEach((figure, index) =>
          figure.strip('stand', comes ? 4 : 1 + (((frame + index) >> 1) % 8)),
        );
        if (frame < 8) {
          gone.strip('stand', 4);
        } else {
          served = other.strip('stand', 4);
        }
      }
      assert.ok(served, `${order} ${comes}`);
      libraries.forEach((library) => library.destroy());
    }
  }
});

test('a sheet takes no picture that somebody shows, also between two libraries', async (context) => {
  const state = await wardrobe(context);
  const [first, second] = [state.library, state.another()];
  const [person, other] = [state.wear(0), state.wear(0, second)];
  await rush(state, [[first, [person]], [second, [other]]], 6);
  const strip = person.strip('stand', 4);
  assert.ok(strip);
  // The sheets go, and pictures fill the store.
  first.maximumSheetBytes = 1;
  await rush(state, [[first, [person]], [second, [other]]], 2);
  assert.equal(first.state().sharedSheetBytes, 0);
  state.store = 2 * WORN;
  // A sheet of the first comes once the second has begun the next frame.
  void first.load('cap_1');
  second.work(99);
  await settle();
  first.work(99);
  assert.equal(person.strip('stand', 4), strip);
  assert.ok(state.held.has(strip.texture.id));
});

test('a lower bound takes unshown pictures of all libraries', async (context) => {
  const state = await subject(context);
  const [first, second] = [state.library, state.another()];
  await second.loadSheets();
  const look = (library, dye) => library.figure({ body: 'man', dyes: [dye] });
  const crowds = [first, second].map((library) => [
    library,
    [1, 2, 3].map((dye) => look(library, dye)),
  ]);
  await rush(state, crowds, 4);
  assert.equal(first.state().sharedBytes, 6 * ONE);
  // Less than both have together, but more than either has.
  first.maximumBytes = 4 * ONE;
  await rush(state, [[first, []], [second, []]], 4);
  assert.equal(first.state().sharedBytes, 4 * ONE);
  // Of somebody of whom nothing shows, a clear texture is counted.
  first.maximumBytes = 9 * ONE;
  const ox = first.figure({ body: 'ox' });
  for (let frame = 0; frame < 3; frame += 1) {
    first.work(99);
    ox.strip('stand', 1);
  }
  assert.equal(first.state().bytes % ONE, 4);
  first.destroy();
  assert.equal(second.state().sharedBytes, second.state().bytes);
});

test('a library that is refused changes no bound', async (context) => {
  const { library, another } = await subject(context);
  const before = library.state();
  for (const [maximumBytes, maximumSheetBytes] of [[5, 0], [0, 5]]) {
    assert.throws(() => another({ maximumBytes, maximumSheetBytes }), coded('invalid-argument'));
    assert.deepEqual(library.state(), before);
  }
});

/** What a sheet of the wardrobe takes. */
const SHEET = 16 * 16 * 4;
/** And what a picture of somebody with a cap takes. */
const WORN = 7 * 10 * 4;

/**
 * A library of a body and eight caps, each on a sheet of its own: `cap_0` is on
 * sheet 1. `fetched` lists the sheets that were fetched, and `wear(3)` is somebody
 * with `cap_3`. The store counts sheets, once there is a limit to it.
 */
async function wardrobe(context, options = {}) {
  const json = file();
  json.sheets = Array.from({ length: 9 }, (_, index) => ({ size: [16, 16], color: `${index}.png` }));
  json.shapes = Object.fromEntries(
    Array.from({ length: 8 }, (_, index) => [
      `cap_${index}`,
      worn('head', { art: { human: { frames: { stand: facings([index + 1, 0, 0, 2, 2, 1, 1]) } } } }),
    ]),
  );
  delete json.places[2].plain;
  json.bodies = { man: { ...json.bodies.man, areas: [] } };
  const state = await subject(context, { load: false, ...options }, { json });
  const fetched = [];
  state.sheetBytes = SHEET;
  state.fetchSheet = async (address) => {
    fetched.push(Number(/(\d+)\.png$/.exec(address)[1]));
    return blobOf(PNG);
  };
  const wear = (cap, library = state.library) =>
    library.figure({ body: 'man', parts: [{ shape: `cap_${cap}` }] });
  /** Frames until everybody has a picture of now. */
  const run = async (people, facing = 4) => {
    let strips;
    for (let frame = 0; frame < 4; frame += 1) {
      strips = state.frame(people, 99, facing);
      await settle();
    }
    assert.ok(strips.every((strip) => strip?.facing === facing && strip.missing.length === 0));
    return strips;
  };
  /** The sheets fetched since the last call. */
  const news = () => fetched.splice(0).toSorted();
  return Object.assign(state, { wear, run, news });
}

test('sheets that nobody needs go once there are too many, the longest unused first', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 3 * SHEET });
  const people = [0, 1, 2, 3].map((cap) => state.wear(cap));
  const strips = [];
  for (const figure of people) {
    strips.push(...(await state.run([figure])));
  }
  assert.deepEqual(state.news(), [0, 1, 2, 3, 4]);
  const { sheets, sheetBytes, sheetsGivenBack, sharedSheetBytes, maximumSheetBytes, strips: kept } =
    state.library.state();
  assert.deepEqual(
    [sheets, sheetBytes, sheetsGivenBack, sharedSheetBytes, maximumSheetBytes, kept],
    [3, 3 * SHEET, 2, 3 * SHEET, 3 * SHEET, 4],
  );
  // Their pictures stay, and need no sheet.
  assert.deepEqual(state.frame(people, 99), strips);
  await settle();
  assert.deepEqual(state.news(), []);
  // The body and the caps 2 and 3 are there still; what has gone comes again.
  await state.run([people[3]], 5);
  await state.run([people[2]], 5);
  assert.deepEqual(state.news(), []);
  await state.run([people[0]], 5);
  assert.deepEqual(state.news(), [1]);
  await state.run([people[2]], 6);
  assert.deepEqual(state.news(), []);
});

test('the page may change the bound of the sheets at any time', async (context) => {
  const state = await wardrobe(context);
  await state.run([0, 1, 2, 3].map((cap) => state.wear(cap)));
  assert.equal(state.library.state().sheets, 5);
  state.library.maximumSheetBytes = 2 * SHEET;
  assert.equal(state.library.maximumSheetBytes, 2 * SHEET);
  state.frame([], 99);
  state.frame([], 99);
  assert.equal(state.library.state().sheets, 2);
  for (const bytes of [0, -1, 1.5, Number.NaN]) {
    assert.throws(() => (state.library.maximumSheetBytes = bytes), {
      message: /maximumSheetBytes/,
    });
    assert.throws(() => state.another({ maximumSheetBytes: bytes }), coded('invalid-argument'));
  }
  // One library more does not change what the page has set.
  assert.equal(state.another().maximumSheetBytes, 2 * SHEET);
  state.another({ maximumSheetBytes: 7 * SHEET });
  assert.equal(state.library.maximumSheetBytes, 7 * SHEET);
});

test('no sheet goes that somebody needs, however low the bound', async (context) => {
  const state = await wardrobe(context);
  const people = Array.from({ length: 8 }, (_, cap) => state.wear(cap));
  // The last sheet takes long, and one picture is made in a frame.
  let arrive;
  const { fetchSheet } = state;
  state.fetchSheet = async (address, ...more) => {
    if (address.endsWith('/8.png')) {
      await new Promise((resolve) => (arrive = resolve));
    }
    return fetchSheet(address, ...more);
  };
  for (let frame = 0; frame < 20; frame += 1) {
    state.frame(people, 0);
    await settle();
    // All were let in and now wait for their turn.
    state.library.maximumSheetBytes = 1;
  }
  assert.equal(state.library.state().strips, 7);
  assert.equal(state.library.state().sheets, 1, 'the body waits for the last cap');
  arrive();
  await settle();
  state.frame(people, 0);
  await state.run(people);
  assert.deepEqual(state.news(), [0, 1, 2, 3, 4, 5, 6, 7, 8], 'each was fetched once');
  state.frame(people, 0);
  assert.equal(state.library.state().sheets, 0);
});

test('all libraries of a renderer share the bound of their sheets', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 4 * SHEET });
  const first = state.library;
  const second = state.another();
  await state.run([state.wear(0), state.wear(1), state.wear(2)]);
  assert.equal(first.state().sheets, 4);
  // A library that does not work any more gives sheets back as well.
  state.library = second;
  await state.run([state.wear(3), state.wear(4)]);
  assert.deepEqual([first.state().sheets, second.state().sheets], [1, 3]);
  assert.deepEqual([first.state().sheetsGivenBack, second.state().sheetsGivenBack], [3, 0]);
  assert.equal(first.state().sharedSheetBytes, 4 * SHEET);
  assert.equal(first.state().sheetBytes, SHEET);
  second.destroy();
  assert.equal(first.state().sharedSheetBytes, SHEET);
  first.destroy();
  assert.equal(first.state().sharedSheetBytes, 0);
  assert.equal([...state.held.values()].filter((bytes) => bytes === SHEET).length, 0);
});

test('a library takes no sheet that somebody of another needs', async (context) => {
  const state = await wardrobe(context);
  const [first, second] = [state.library, state.another()];
  const others = [state.another(), state.another()];
  // One picture in a frame each, so that most wait with their sheets at hand.
  const people = [0, 1, 2, 3, 4, 5].map((cap) => [state.wear(cap, first), state.wear(cap, second)]);
  for (let frame = 0; frame < 30; frame += 1) {
    for (const [index, library] of [first, second].entries()) {
      library.work(0);
      // Those of the second ask before the first works again, or right after it.
      people.forEach((pair) => pair[index].strip('stand', 4));
    }
    others.forEach((library) => library.work());
    await settle();
    first.maximumSheetBytes = 1;
  }
  assert.ok(people.flat().every((figure) => figure.strip('stand', 4)));
  assert.deepEqual(state.news(), [0, 1, 2, 3, 4, 5, 6].flatMap((sheet) => [sheet, sheet]));
  first.work(0);
  second.work(0);
  first.work(0);
  assert.equal(first.state().sharedSheetBytes, 0);
});

/** Frames for two libraries and their people; returns the most bytes of sheets there were. */
async function rush(state, crowds, frames) {
  let most = 0;
  for (let frame = 0; frame < frames; frame += 1) {
    for (const [library, people] of crowds) {
      library.work(99);
      people.forEach((figure) => figure.strip('stand', 4));
      most = Math.max(most, library.state().sharedSheetBytes);
    }
    await settle();
    most = Math.max(most, crowds[0][0].state().sharedSheetBytes);
  }
  return most;
}

test('more sheets than there may be come in turns', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 4 * SHEET });
  const crowds = [state.library, state.another()].map((library) => [
    library,
    [0, 1, 2, 3, 4, 5, 6, 7].map((cap) => state.wear(cap, library)),
  ]);
  assert.equal(await rush(state, crowds, 40), 4 * SHEET);
  for (const [, people] of crowds) {
    assert.ok(people.every((figure) => figure.strip('stand', 4)?.missing.length === 0));
  }
  // Nobody took a cap from somebody who waited for it.
  assert.deepEqual(state.news().filter((sheet) => sheet > 0).length, 16);
});

/** Another library, whose only body takes as much as three sheets of the wardrobe, and one. */
function stable(state) {
  const json = file();
  json.sheets = [{ size: [16, 48], color: 'ox.png' }];
  json.bodies = { ox: json.bodies.ox };
  json.shapes = {};
  delete json.places[2].plain;
  const { fetchSheet } = state;
  const tall = pngOf({ width: 16, height: 48, type: 6, data: new Uint8Array(3 * SHEET) });
  state.fetchSheet = async (address) =>
    address.endsWith('/ox.png') ? blobOf(tall) : fetchSheet(address);
  const library = state.another({}, json);
  return [library, library.figure({ body: 'ox' })];
}

test('who waits for room for sheets comes in turn, a large one too', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 4 * SHEET });
  const [large, ox] = stable(state);
  const people = [0, 1, 2].map((cap) => state.wear(cap));
  const crowds = [[state.library, people], [large, [ox]]];
  await rush(state, crowds, 1);
  // New ones with other sheets every frame, on a library that always works first.
  let frames = 0;
  for (let cap = 3; !ox.strip('stand', 4) && frames < 40; frames += 1, cap += 3) {
    people.push(...[0, 1, 2].map((more) => state.library.figure({
      body: 'man', dyes: [cap], parts: [{ shape: `cap_${(cap + more) % 8}` }],
    })));
    await rush(state, crowds, 1);
    assert.ok(state.library.state().sharedSheetBytes <= 4 * SHEET);
  }
  assert.ok(frames < 12, `came after ${frames} frames`);
  await rush(state, crowds, 60);
  assert.ok(people.every((figure) => figure.strip('stand', 4)));
});

test('a large one that leaves holds up nobody behind it', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 4 * SHEET });
  const [large, ox] = stable(state);
  const { fetchSheet } = state;
  state.fetchSheet = (address) =>
    address.endsWith('/1.png') ? new Promise(() => undefined) : fetchSheet(address);
  // Somebody whose sheets take long, then the large one, then one for whom there is room.
  const [slow, small] = [state.wear(0), state.wear(1)];
  await rush(state, [[state.library, [slow]]], 2);
  const crowd = [state.library, [slow, small]];
  await rush(state, [[state.library, [slow]], [large, [ox]]], 1);
  await rush(state, [crowd, [large, [ox]]], 8);
  assert.equal(small.strip('stand', 4), undefined);
  assert.equal(large.state().waitingForSheetRoom, 1);
  await rush(state, [crowd, [large, []]], 8);
  assert.ok(small.strip('stand', 4));
  assert.deepEqual([large.state().waitingForSheetRoom, large.state().sheets], [0, 0]);
});

test('the page learns who waits for room for sheets, and who leaves does not wait', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
  const { fetchSheet } = state;
  let arrive;
  state.fetchSheet = async (address) => {
    if (address.endsWith('/1.png')) {
      await new Promise((resolve) => (arrive = resolve));
    }
    return fetchSheet(address);
  };
  const [first, second, third] = [0, 1, 2].map((cap) => state.wear(cap));
  const waits = () => {
    const { waiting, waitingForSheetRoom } = state.library.state();
    return [waiting, waitingForSheetRoom];
  };
  await rush(state, [[state.library, [first, second, third]]], 3);
  // One is loading; the others get nothing yet, as while they load.
  assert.deepEqual(waits(), [3, 2]);
  assert.equal(second.strip('stand', 4), undefined);
  // The second goes away. The third turns and changes its look, and is next even so.
  const newer = state.library.figure({ body: 'man', parts: [{ shape: 'cap_4' }] }, third);
  const last = state.wear(5);
  await rush(state, [[state.library, [first, last, newer]]], 3);
  assert.deepEqual(waits(), [3, 2]);
  arrive();
  state.news();
  for (let frame = 0; frame < 20 && !newer.strip('stand', 4); frame += 1) {
    await rush(state, [[state.library, [first, last, newer]]], 1);
  }
  assert.equal(last.strip('stand', 4), undefined);
  await rush(state, [[state.library, [first, last, newer]]], 12);
  assert.ok(last.strip('stand', 4));
  assert.deepEqual([waits(), state.news().filter((sheet) => sheet > 0)], [[0, 0], [1, 5, 6]]);
});

/** Frames of 16 ms in which each figure asks for its next facing once it has one. */
async function turning(state, figures, done, libraries = [state.library]) {
  const had = figures.map(() => 0);
  let frames = 0;
  for (; frames < 200 && !done(had); frames += 1) {
    state.clock += 16;
    libraries.forEach((library) => library.work(99));
    figures.forEach((figure, at) => {
      const facing = 1 + (had[at] % 8);
      had[at] += figure.strip('stand', facing)?.facing === facing ? 1 : 0;
    });
    await settle();
    const { sharedSheetBytes, maximumSheetBytes } = state.library.state();
    assert.ok(sharedSheetBytes <= maximumSheetBytes);
  }
  return frames * 16;
}

test('people who turn keep their sheets while others wait', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 3 * SHEET });
  const people = [0, 1, 2, 3].map((cap) => state.wear(cap));
  await turning(state, people, (had) => had.every((pictures) => pictures >= 5));
  assert.deepEqual(state.news(), [0, 1, 2, 3, 4]);
});

test('nobody overtakes who has been the next for half a second', async (context) => {
  // Room for few pictures, so that those who turn need new ones for ever.
  const options = { maximumSheetBytes: 3 * SHEET, maximumBytes: 5 * WORN };
  const state = await wardrobe(context, options);
  const restless = [0, 1].map((cap) => state.wear(cap));
  await turning(state, restless, ([had]) => had > 20);
  const people = [...restless, state.wear(2), state.wear(3), state.wear(4)];
  const waited = [];
  const from = state.clock;
  await turning(state, people, (had) => {
    had.forEach((pictures, at) => {
      waited[at] ??= pictures > 0 ? state.clock - from : undefined;
    });
    return had.every((pictures) => pictures > 0);
  });
  // There is room for the sheets of two people at a time.
  const [, , second, third, fourth] = waited;
  assert.ok(second >= 500 && second < 700, `${second} ms`);
  assert.equal(third, second);
  // The next one's half second begins when it is the next.
  assert.ok(fourth - third >= 500 && fourth - third < 700, `${fourth - third} ms`);
  // Who has been the next before gives the others as long again.
  state.news();
  await turning(state, people, () => false);
  assert.ok(state.news().length <= 20);
});

test('the next one has its half second at once, and the others keep their sheets', async (context) => {
  // Each library has a body of its own, and all but the first a cap as well.
  const options = { maximumSheetBytes: 3 * SHEET, maximumBytes: 6 * WORN };
  const state = await wardrobe(context, options);
  const libraries = [state.library, state.another(), state.another(), state.another()];
  const bare = state.library.figure({ body: 'man', parts: [] });
  const people = [bare, ...libraries.slice(1).map((library) => state.wear(0, library))];
  let pictures;
  await turning(state, people, (had) => ([pictures] = had) && false, libraries);
  assert.ok(pictures > 80, `${pictures} pictures`);
});

test('who is let in but finds no room for the picture keeps the place', async (context) => {
  // Each library has a body of its own. Room for a picture of everybody, and no more.
  const options = { maximumSheetBytes: 4 * SHEET, maximumBytes: 4 * WORN };
  const state = await wardrobe(context, options);
  const libraries = [state.library, state.another(), state.another(), state.another()];
  const restless = libraries.slice(1).map((library) => state.wear(0, library));
  await turning(state, restless, ([had]) => had > 20, libraries);
  const people = [...restless, state.wear(0)];
  const waited = await turning(state, people, (had) => had[3] > 0, libraries);
  assert.ok(waited < 2_000, `${waited} ms`);
});

test('who comes back to the head of the line is let in at once', async (context) => {
  // There is room for everybody's picture, but not in each frame in which others turn.
  const options = { maximumSheetBytes: 6 * SHEET, maximumBytes: 6 * WORN };
  const state = await wardrobe(context, options);
  const others = [0, 1, 2, 3, 4].map(() => state.another());
  const libraries = [state.library, ...others];
  const restless = others.map((library, cap) => state.wear(cap, library));
  await turning(state, restless, ([had]) => had > 30, libraries);
  const people = [...restless, state.wear(7)];
  const last = await turning(state, people, (had) => had[5] > 0, libraries);
  assert.ok(last < 1_200, `${last} ms`);
});

test('a picture whose sheets take more than there may be comes alone', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 1 });
  const people = [0, 1, 2].map((cap) => state.wear(cap));
  assert.equal(await rush(state, [[state.library, people]], 20), 2 * SHEET);
  assert.ok(people.every((figure) => figure.strip('stand', 4)?.missing.length === 0));
});

test('who waits for something else keeps no room for sheets', async (context) => {
  const cases = {
    // A file that never comes, which gives way after some seconds.
    slow: { fetch: () => new Promise(() => undefined), seconds: 5 },
    // The body's own sheet, without which there is no picture.
    failed: { fetch: () => Promise.reject(new Error('offline')), seconds: 0 },
    // No room for the picture, but for that of somebody without a cap.
    full: { maximumBytes: ONE, seconds: 0 },
  };
  for (const [name, { fetch, maximumBytes, seconds }] of Object.entries(cases)) {
    const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
    const other = state.another();
    if (maximumBytes) {
      state.library.maximumBytes = maximumBytes;
    }
    const { fetchSheet } = state;
    state.fetchSheet = fetch ?? fetchSheet;
    const waiting = [state.library, [state.wear(0)]];
    await rush(state, [waiting], 4);
    state.fetchSheet = fetchSheet;
    const figure = maximumBytes ? other.figure({ body: 'man' }) : state.wear(1, other);
    if (seconds > 0) {
      await rush(state, [waiting, [other, [figure]]], 6);
      assert.equal(figure.strip('stand', 4), undefined, name);
      state.clock += seconds * 1_000;
    }
    await rush(state, [waiting, [other, [figure]]], 8);
    assert.ok(figure.strip('stand', 4), name);
    assert.equal(waiting[1][0].strip('stand', 4), undefined, name);
  }
});

/**
 * Lets every file take some seconds, or fail after `late` ones if `fails` says so of its
 * address. Returns a function that runs frames of `millis` for the same crowds as `rush`.
 */
function slowly(state, seconds, fails = () => false, late = seconds) {
  const { fetchSheet } = state;
  const open = new Set();
  state.fetchSheet = async (address, ...more) => {
    const failed = fails(address);
    const at = state.clock + (failed ? late : seconds) * 1_000;
    await new Promise((come) => open.add({ at, come }));
    if (failed) {
      throw new Error('offline');
    }
    return fetchSheet(address, ...more);
  };
  return async (crowds, frames, millis = 500) => {
    let most = 0;
    for (let frame = 0; frame < frames; frame += 1) {
      state.clock += millis;
      for (const file of open) {
        if (file.at <= state.clock) {
          open.delete(file);
          file.come();
        }
      }
      await settle();
      most = Math.max(most, await rush(state, crowds, 1));
    }
    return most;
  };
}

test('files that take longer than somebody may keep the room come to an end', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
  const run = slowly(state, 6);
  // Room for the sheets of one at a time.
  const people = [0, 1, 2, 3, 4, 5, 6, 7].map((cap) => state.wear(cap));
  assert.equal(await run([[state.library, people]], 250), 2 * SHEET);
  assert.ok(people.every((figure) => figure.strip('stand', 4)));
  // Once too late for their first turn, and once in the second.
  assert.ok(state.news().filter((sheet) => sheet > 0).length <= 2 * people.length);
});

test('who has had a picture waits for the next one behind all others', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
  const run = slowly(state, 1);
  const old = state.wear(7);
  await run([[state.library, [old]]], 6);
  assert.ok(old.strip('stand', 4));
  const others = [0, 1, 2, 3, 4].map((cap) => state.wear(cap));
  await run([[state.library, others]], 1);
  // It turns once they wait, and somebody else never stops turning.
  const restless = state.wear(5);
  for (let frame = 0; frame < 60 && old.strip('stand', 5)?.facing !== 5; frame += 1) {
    restless.strip('stand', 1 + (frame % 8));
    await run([[state.library, others]], 1);
  }
  assert.equal(old.strip('stand', 5).facing, 5);
  assert.ok(others.every((figure) => figure.strip('stand', 4)));
});

test('who leaves or stands still has no place left from before', async (context) => {
  const stand = (figure, facing) => figure.strip('stand', facing)?.facing === facing;
  for (const how of ['same', 'turned', 'changed', 'stood']) {
    const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
    const run = slowly(state, 1);
    const twin = state.wear(0);
    await run([[state.library, [twin]]], 6);
    // It is let in, and once its sheets are there others have the room for its picture.
    let figure = state.wear(0);
    const asks = async (facing, frames, people) => {
      for (let frame = 0; frame < frames; frame += 1) {
        await run([[state.library, people]], 1);
        figure.strip('stand', facing);
      }
    };
    await asks(5, 1, [twin, state.wear(6)]);
    state.library.maximumBytes = WORN;
    await asks(5, 5, [twin]);
    assert.equal(state.library.state().waitingForRoom, 1, how);
    // It goes away for some seconds, or gets the picture of somebody else and stands.
    await (how === 'stood' ? asks(4, 8, [twin]) : run([[state.library, [twin]]], 8));
    state.library.maximumBytes = 100 * WORN;
    const others = [1, 2, 3, 4].map((cap) => state.wear(cap));
    await run([[state.library, others]], 1);
    if (how === 'changed') {
      figure = state.library.figure({ body: 'man', parts: [{ shape: 'cap_5' }] }, figure);
    }
    const facing = how === 'same' ? 5 : 6;
    let frames = 0;
    for (; frames < 60 && !stand(figure, facing); frames += 1) {
      await asks(facing, 1, others);
    }
    assert.ok(frames < 60, how);
    assert.ok(others.every((other) => stand(other, 4)), how);
  }
});

test('who is away for a moment keeps the place in a line that stands still', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
  const run = slowly(state, 3);
  const [first, second, third, last] = [0, 1, 2, 3].map((cap) => state.wear(cap));
  await run([[state.library, [first, second, third]]], 1);
  await run([[state.library, [first, second]]], 3);
  const people = [last, first, second, third];
  let frames = 0;
  for (; frames < 60 && !third.strip('stand', 4); frames += 1) {
    await run([[state.library, people]], 1);
  }
  assert.ok(frames < 60);
  assert.equal(last.strip('stand', 4), undefined);
});

test('bodies that fail late, again and again, leave room for others', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
  const failing = Array.from({ length: 8 }, () => state.another({ base: 'https://bad.example/' }));
  const run = slowly(state, 1, (address) => address.includes('bad'), 20);
  const crowds = failing.map((library) => [library, [state.wear(0, library)]]);
  await run(crowds, 300);
  const figure = state.wear(1);
  await run([...crowds, [state.library, [figure]]], 150);
  assert.ok(figure.strip('stand', 4));
});

test('who comes back has no room left from before', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 2 * SHEET });
  const run = slowly(state, 1);
  const people = [0, 1, 2, 3, 4, 5].map((cap) => state.wear(cap));
  // Each is let in alone and goes away before its sheets come.
  for (const figure of people) {
    await run([[state.library, [figure]]], 3, 16);
  }
  assert.equal(await run([[state.library, []]], 3), 2 * SHEET);
  assert.equal(await run([[state.library, people]], 60), 2 * SHEET);
  assert.ok(people.every((figure) => figure.strip('stand', 4)));
});

test('pieces that failed come again in turn, and stay until they are used', async (context) => {
  for (const [sheets, early] of [[3, false], [1, false], [1, true]]) {
    const state = await wardrobe(context, { maximumSheetBytes: sheets * SHEET });
    let offline = true;
    const run = slowly(state, 1, (address) => offline && !address.endsWith('/0.png'));
    if (early) {
      state.library.load('cap_0');
    }
    const people = [0, 1, 2, 3, 4, 5].slice(0, early ? 1 : 6).map((cap) => state.wear(cap));
    await run([[state.library, people]], 40);
    assert.ok(people.every((figure) => figure.strip('stand', 4).missing.length === 1));
    offline = false;
    state.news();
    const most = await run([[state.library, people]], 100);
    assert.ok(most <= Math.max(sheets, 2) * SHEET, `${most / SHEET} sheets at once`);
    assert.ok(people.every((figure) => figure.strip('stand', 4).missing.length === 0));
    const caps = state.news().filter((sheet) => sheet > 0);
    assert.ok(caps.length <= 2 * people.length, `fetched ${caps}`);
  }
});

test('a piece that failed is not fetched again while there is no room for all', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 3 * SHEET });
  const { fetchSheet } = state;
  state.fetchSheet = (address) =>
    address.endsWith('/1.png') ? Promise.reject(new Error('offline')) : fetchSheet(address);
  const figure = state.wear(0);
  await rush(state, [[state.library, [figure]]], 5);
  assert.deepEqual(figure.strip('stand', 4).missing, ['cap_0']);
  // Another library needs two sheets, one of which does not come.
  const other = state.another();
  state.fetchSheet = (address) =>
    address.endsWith('/2.png') ? new Promise(() => undefined) : fetchSheet(address);
  const crowds = [[state.library, [figure]], [other, [state.wear(1, other)]]];
  await rush(state, crowds, 2);
  state.news();
  state.clock += 4_999;
  await rush(state, crowds, 1);
  state.clock += 0.5;
  await rush(state, crowds, 6);
  assert.deepEqual(state.news(), []);
  state.clock += 5_000;
  await rush(state, crowds, 8);
  assert.deepEqual(figure.strip('stand', 4).missing, []);
});

test('a sheet the store refuses takes the room of unused sheets, then of pictures', async (context) => {
  const state = await wardrobe(context);
  const [first, second] = [state.library, state.another()];
  await state.run([state.wear(0), state.wear(1)]);
  assert.deepEqual([first.state().sheets, first.state().strips], [3, 2]);
  state.library = second;
  // The store is full: a sheet of the other library goes for each new one.
  state.store = 3 * SHEET + 4 * WORN;
  await state.run([state.wear(2), state.wear(3)]);
  assert.deepEqual([first.state().sheets, second.state().sheets], [0, 3]);
  state.store = 3 * SHEET + 5 * WORN;
  await state.run([state.wear(4)]);
  assert.deepEqual([first.state().strips, second.state().strips], [2, 3]);
  assert.deepEqual(state.errors, []);
  // Both sheets are needed now, and only pictures are left to go.
  state.store = 2 * SHEET + 4 * WORN;
  second.maximumSheetBytes = 1;
  state.frame([], 99);
  state.frame([], 99);
  assert.equal(second.state().sheets, 0);
  state.store = 2 * SHEET + 3 * WORN;
  await state.run([state.wear(5)]);
  assert.deepEqual(state.errors, []);
  // Those of the other library were shown last before all others.
  assert.deepEqual([first.state().strips, second.state().strips], [0, 2]);
});

test('a picture the store refuses takes the room of unused sheets', async (context) => {
  const state = await wardrobe(context);
  const people = [0, 1, 2].map((cap) => state.wear(cap));
  await state.run(people);
  assert.equal(state.library.state().sheets, 4);
  state.store = 4 * SHEET + 3 * WORN;
  await state.run(people.slice(0, 1), 5);
  const { sheets, strips } = state.library.state();
  assert.deepEqual([sheets, strips, state.errors], [3, 4, []]);
  // Not only while the store is full: it does not count as full.
  await state.run(people, 5);
  assert.deepEqual(state.errors, []);
});

test('what the page loaded beforehand goes last for a minute', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 4 * SHEET });
  assert.equal(await state.library.load('cap_0'), true);
  assert.equal(await state.library.load('cap_1'), true);
  for (let frame = 0; frame < 5; frame += 1) {
    state.frame([], 99);
  }
  await state.run([state.wear(2)]);
  assert.deepEqual([state.news(), state.library.state().sheets], [[0, 1, 2, 3], 4]);
  // Cap 2 makes room, though nobody has used the first two.
  state.clock += 59_000;
  await state.run([state.wear(3)]);
  await state.run([state.wear(1)]);
  assert.deepEqual(state.news(), [4]);
  // Once more for one that is there already.
  assert.equal(await state.library.load('cap_1'), true);
  state.clock += 2_000;
  // The minute of cap 0 is over, and nobody has used it for the longest time.
  await state.run([state.wear(4)]);
  await state.run([state.wear(3)], 5);
  assert.deepEqual(state.news(), [5]);
  // That of cap 1 is not, but only it is left to go.
  state.library.maximumSheetBytes = 2 * SHEET;
  await state.run([state.wear(5)]);
  assert.deepEqual([state.news(), state.library.state().sheets], [[0, 6], 2]);
  await state.run([state.wear(1)], 5);
  assert.deepEqual(state.news(), [2]);
});

test('sheets loaded all at once stay as far as there is room, and push nobody aside', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 9 * SHEET });
  await state.library.loadSheets();
  state.news();
  await state.run([0, 1, 2, 3, 4, 5, 6, 7].map((cap) => state.wear(cap)));
  assert.deepEqual([state.news(), state.library.state().sheets], [[], 9]);

  const small = await wardrobe(context, { maximumSheetBytes: 4 * SHEET });
  const people = [small.wear(0), small.wear(1)];
  small.frame(people, 99);
  small.frame(people, 99);
  await settle();
  // They have their sheets, but no pictures yet.
  assert.deepEqual(small.news(), [0, 1, 2]);
  const other = small.another();
  await other.loadSheets();
  assert.equal(small.library.state().sharedSheetBytes, 4 * SHEET);
  small.news();
  // Room for sheets that nobody needs yet is not taken from who comes.
  const late = small.wear(2);
  await small.run([...people, late]);
  assert.deepEqual(small.news(), [3]);
});

test('a sheet that failed once is waited for when it is loaded again', async (context) => {
  const state = await wardrobe(context, { maximumSheetBytes: 1 });
  const figure = state.wear(0);
  const { fetchSheet } = state;
  state.fetchSheet = (address) =>
    address.endsWith('/1.png') ? Promise.reject(new Error('offline')) : fetchSheet(address);
  for (let frame = 0; frame < 4; frame += 1) {
    state.frame([figure], 99);
    await settle();
  }
  assert.deepEqual(figure.strip('stand', 4).missing, ['cap_0']);
  state.fetchSheet = fetchSheet;
  state.clock += 5_000;
  await state.run([figure]);
  state.frame([figure], 99);
  state.frame([figure], 99);
  assert.equal(state.library.state().sheets, 0);
  // It has gone and comes again: no picture without it meanwhile.
  for (let frame = 0; frame < 4; frame += 1) {
    assert.deepEqual(state.frame([figure], 99, 5)[0].missing, []);
    await settle();
  }
  assert.equal(figure.strip('stand', 5).facing, 5);
});

test('no sheet goes while a frame is read back or once the device is lost', async (context) => {
  const state = await wardrobe(context);
  const people = [state.wear(0), state.wear(1)];
  const strips = await state.run(people);
  state.library.maximumSheetBytes = 1;
  state.fail = new Error('busy: reading');
  state.frame(people, 99);
  assert.deepEqual(state.frame(people, 99), strips);
  assert.equal(state.library.state().sheets, 3);
  state.fail = new Error('device-lost: gone');
  assert.throws(() => state.library.work(), coded('device-lost'));
  state.fail = new Error('destroyed: gone');
  state.library.work();
  assert.deepEqual([state.library.state().sheets, state.library.state().sharedSheetBytes], [0, 0]);
  state.library.destroy();
});
