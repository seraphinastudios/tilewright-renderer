// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the figure test; test/figures.test.mjs asserts on
// `window.figuresResult`.

import { FigureLibrary, TilewrightRenderer, decodeSheet } from '../dist/index.js';
import { codeOf, equal, maximumDifference } from './compare.js';

/** The noise figures of `every_machine_makes_the_same_bytes` in figure_tests.rs. */
function noiseFigure(renderer, alphas, firstId) {
  let seed = 1;
  const noise = () => {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    return seed >>> 0;
  };
  const [width, height] = [24, 20];
  const layers = [0, 1, 2, 3].map((index) => {
    const color = new Uint8Array(width * height * 4);
    const guide = new Uint8Array(width * height * 4);
    for (let at = 0; at < color.length; at += 4) {
      const paint = noise();
      const more = noise();
      const alpha = alphas[(more >>> 16) & 3];
      color.set([paint & 255, (paint >>> 8) & 255, (paint >>> 16) & 255, alpha], at);
      guide.set([(more & 255) % 5, (more >>> 8) & 255, 0, 255], at);
    }
    const sheet = (id, rgba) => renderer.uploadTexture({ id, width, height, rgba });
    return {
      texture: sheet(firstId + index, color),
      guide: index === 3 ? undefined : sheet(firstId + 4 + index, guide),
      lift: index * 20 - 30,
      dyes: [0, 1, 2, 3].map((area) =>
        area === index
          ? null
          : {
              color: ((area * 80) << 16) | ((index * 60) << 8) | 200,
              material: ['cloth', 'leather', 'metal'][(area + index) % 3],
              level: [undefined, 62, 111, 230][area ^ index],
            },
      ),
      parts: [
        { source: [0, 0], size: [16, 14], at: [2, 1] },
        { source: [8, 6], size: [16, 14], at: [0, 2] },
      ],
    };
  });
  return { id: 30, frame: [20, 18], layers, outline: 0x090807 };
}

async function deflated(bytes) {
  const stream = new Blob([bytes]).stream().pipeThrough(new CompressionStream('deflate'));
  return new Uint8Array(await new Response(stream).arrayBuffer());
}

function chunk(type, data) {
  const bytes = new Uint8Array(data.length + 12);
  const view = new DataView(bytes.buffer);
  view.setUint32(0, data.length);
  bytes.set(new TextEncoder().encode(type), 4);
  bytes.set(data, 8);
  let crc = 0xffff_ffff;
  for (const byte of bytes.subarray(4, data.length + 8)) {
    crc ^= byte;
    for (let bit = 0; bit < 8; bit += 1) {
      crc = (crc >>> 1) ^ (crc & 1 ? 0xedb8_8320 : 0);
    }
  }
  view.setUint32(data.length + 8, ~crc >>> 0);
  return bytes;
}

/** Pixels as a PNG, with a gamma of 1 unless given other chunks. */
async function pngOf(rgba, width, chunks = [chunk('gAMA', new Uint8Array([0, 1, 0x86, 0xa0]))]) {
  const height = rgba.length / 4 / width;
  const rows = new Uint8Array(height * (width * 4 + 1));
  for (let y = 0; y < height; y += 1) {
    rows.set(rgba.subarray(y * width * 4, (y + 1) * width * 4), y * (width * 4 + 1) + 1);
  }
  const head = new Uint8Array(13);
  new DataView(head.buffer).setUint32(0, width);
  new DataView(head.buffer).setUint32(4, height);
  head.set([8, 6], 8);
  return new Blob(
    [
      new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]),
      chunk('IHDR', head),
      ...chunks,
      chunk('IDAT', await deflated(rows)),
      chunk('IEND', new Uint8Array()),
    ],
    { type: 'image/png' },
  );
}

/** A chunk with a colour profile: the primaries of Display P3 and a gamma of 2.2. */
async function wideProfile() {
  const fixed = (values) => {
    const bytes = new Uint8Array(values.length * 4);
    const view = new DataView(bytes.buffer);
    values.forEach((value, index) => view.setInt32(index * 4, Math.round(value * 65_536)));
    return bytes;
  };
  const text = (value) => new TextEncoder().encode(value);
  const joined = (...parts) => {
    const all = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    parts.reduce((at, part) => (all.set(part, at), at + part.length), 0);
    return all;
  };
  const xyz = (...values) => joined(text('XYZ '), new Uint8Array(4), fixed(values));
  // One curve entry: the gamma in 1/256.
  const curve = joined(text('curv'), new Uint8Array([0, 0, 0, 0, 0, 0, 0, 1, 2, 51, 0, 0]));
  const words = (value) => [...value].flatMap((letter) => [0, letter.charCodeAt(0)]);
  const name = (value) =>
    joined(
      text('mluc'),
      new Uint8Array([0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 12]),
      text('enUS'),
      new Uint8Array([0, 0, 0, value.length * 2, 0, 0, 0, 28]),
      new Uint8Array(words(value)),
    );
  const tags = [
    ['desc', name('Wide')],
    ['cprt', name('None')],
    ['wtpt', xyz(0.9642, 1, 0.8249)],
    ['rXYZ', xyz(0.5151, 0.2412, -0.0011)],
    ['gXYZ', xyz(0.292, 0.6922, 0.0419)],
    ['bXYZ', xyz(0.1571, 0.0666, 0.7841)],
    ['rTRC', curve],
    ['gTRC', curve],
    ['bTRC', curve],
  ];
  const start = 128 + 4 + tags.length * 12;
  const profile = new Uint8Array(tags.reduce((sum, [, data]) => sum + data.length, start));
  const view = new DataView(profile.buffer);
  view.setUint32(0, profile.length);
  view.setUint32(8, 0x0430_0000);
  profile.set(text('mntrRGB XYZ '), 12);
  profile.set(new Uint8Array([7, 230, 0, 1, 0, 1]), 24);
  profile.set(text('acsp'), 36);
  profile.set(fixed([0.9642, 1, 0.8249]), 68);
  view.setUint32(128, tags.length);
  let at = start;
  tags.forEach(([tag, data], index) => {
    profile.set(text(tag), 132 + index * 12);
    view.setUint32(136 + index * 12, at);
    view.setUint32(140 + index * 12, data.length);
    profile.set(data, at);
    at += data.length;
  });
  return chunk('iCCP', joined(text('wide'), new Uint8Array(2), await deflated(profile)));
}

/** A sheet of every red and green value, opaque or of every alpha. */
function everyValue(soft = false) {
  const rgba = new Uint8Array(256 * 256 * 4);
  for (let at = 0; at < 65_536; at += 1) {
    rgba.set([at & 255, at >> 8, (at & 255) ^ (at >> 8), soft ? at >> 8 : 255], at * 4);
  }
  return rgba;
}

/** Whether `decodeSheet` keeps every value, and an ordinary decode does not. */
async function decodes(renderer) {
  let id = 40;
  const results = {};
  for (const [name, soft, chunks] of [
    ['gamma', false, undefined],
    ['profile', false, [await wideProfile()]],
    ['soft', true, []],
  ]) {
    const rgba = everyValue(soft);
    const png = await pngOf(rgba, 256, chunks);
    const sheet = await decodeSheet(await png.arrayBuffer());
    const { digest } = renderer.uploadTexture({ id: id++, width: 256, height: 256, rgba });
    results[name] = {
      exact: renderer.uploadTexture({ id: id++, ...sheet }).digest === digest,
      ordinary: renderer.uploadImage(id++, await createImageBitmap(png)).digest === digest,
    };
  }
  return results;
}

/** Whether `decodeSheet` reads a PNG that the browser itself wrote. */
async function decodesTheBrowsersOwn() {
  const canvas = new OffscreenCanvas(256, 256);
  const image = new ImageData(new Uint8ClampedArray(everyValue()), 256, 256);
  canvas.getContext('2d').putImageData(image, 0, 0);
  const sheet = await decodeSheet(await (await canvas.convertToBlob()).arrayBuffer());
  return equal(sheet.rgba, image.data);
}

/** The kept WebP files that this browser reads otherwise than Node does. */
async function unlikeWebps() {
  const { good, bad } = await (await fetch('webp-files.json')).json();
  const unlike = [];
  for (const { name, result, file } of [...good, ...bad]) {
    const bytes = Uint8Array.from(file.match(/../g), (digits) => parseInt(digits, 16));
    const read = await decodeSheet(bytes).then(
      async ({ rgba }) => {
        const digest = new Uint8Array(await crypto.subtle.digest('SHA-256', rgba));
        return Array.from(digest, (byte) => byte.toString(16).padStart(2, '0')).join('');
      },
      (error) => error.code,
    );
    if (read !== result) {
      unlike.push(name);
    }
  }
  return { files: good.length + bad.length, unlike };
}

/** A sheet with some of its pixel data overwritten. */
async function damagedSheet() {
  const bytes = new Uint8Array(await (await pngOf(everyValue(), 256)).arrayBuffer());
  return bytes.fill(0xff, bytes.length / 2, bytes.length / 2 + 8);
}

const BOX = [32, 32];
/** Not on a whole pixel, as feet at double detail need not be. */
const FEET = [15.5, 28];
const MOVES = { stand: { millis: [100] }, walk: { millis: [100, 100, 100] } };

/** A sheet of blobs whose clear texels have no color, as from an image file. */
async function blobSheet(side, seed) {
  const color = new Uint8Array(side * side * 4);
  const guide = new Uint8Array(side * side * 4);
  for (let at = 0; at < side * side; at += 1) {
    const [x, y] = [at % side, Math.floor(at / side)];
    if ((x * 5 + y * 3 + seed) % 7 !== 0) {
      const alpha = [90, 200, 25][(x + y * seed) % 11] ?? 255;
      color.set([(x * 9) & 255, (y * 7) & 255, (at * seed) & 255, alpha], at * 4);
    }
    guide.set([(x + y) % 3, 100 + ((x * seed) % 50), 0, 255], at * 4);
  }
  return { side, files: [await pngOf(color, side), await pngOf(guide, side)] };
}

/**
 * Art whose every facing, action and frame lies elsewhere and has another size:
 * at most two pixels wider than `size`, and up to six farther right and down.
 */
function blobArt(sheet, size, start) {
  const entry = (step, facing, frame) => [
    ...[sheet, facing * 2, frame * 3],
    ...[size[0] + (step % 3), size[1] - step],
    ...start.map((at) => at + step),
  ];
  const frames = Object.entries(MOVES).map(([action, { millis }], number) => [
    action,
    Array.from({ length: 8 }, (_, facing) =>
      millis.map((_time, frame) => {
        const step = (facing * 3 + frame * 5 + number * 2) % 7;
        return sheet === 1 && step === 0 ? null : entry(step, facing, frame);
      }),
    ),
  ]);
  return { frames: Object.fromEntries(frames) };
}

/**
 * Draws the strips a library makes of a figure, cut to what shows, and the same
 * frames composed by hand in the whole box, and tells where they differ.
 */
async function fromFile(renderer) {
  const sheets = [await blobSheet(64, 3), await blobSheet(48, 5)];
  const blobs = Object.fromEntries(
    sheets.flatMap(({ files }, index) => files.map((file, kind) => [`${index}.${kind}`, file])),
  );
  // The second reaches the right edge of the box.
  const arts = [blobArt(0, [9, 17], [8, 9]), blobArt(1, [6, 11], [18, 3])];
  const file = {
    format: 'tilewright.figure/1',
    frame: BOX,
    feet: FEET,
    sheets: sheets.map(({ side }, index) => ({
      size: [side, side],
      color: `${index}.0`,
      guide: `${index}.1`,
    })),
    actions: MOVES,
    rest: 'stand',
    places: [{ name: 'hand', lift: 2 }],
    bodies: {
      blob: { build: 'blob', areas: ['metal', { material: 'cloth', level: 80 }], art: arts[0] },
    },
    shapes: { flag: { place: 'hand', areas: ['cloth'], art: { blob: arts[1] } } },
  };
  // The same with the flag in a part, whose sheet counts anew.
  const { shapes, sheets: [first, second], ...rest } = file;
  const inParts = {
    ...rest,
    pixels: 2,
    sheets: [first],
    shapes: {},
    parts: { flag: { file: 'flag.json', shapes: { flag: 'hand' } } },
  };
  const own = structuredClone(shapes);
  for (const entry of Object.values(own.flag.art.blob.frames).flat(2)) {
    if (entry) {
      entry[0] = 0;
    }
  }
  const part = {
    format: 'tilewright.figure-part/1',
    pixels: 2,
    frame: BOX,
    feet: FEET,
    sheets: [second],
    shapes: own,
  };
  blobs['flag.json'] = new Blob([JSON.stringify(part)]);
  const upload = async (id, blob) =>
    renderer.uploadTexture({ id, ...(await decodeSheet(await blob.arrayBuffer())) });
  const [body, flag] = await Promise.all(
    sheets.map(async ({ files: [color, guide] }, index) => ({
      texture: await upload(60 + index * 2, color),
      guide: await upload(61 + index * 2, guide),
    })),
  );
  const layers = [
    { ...body, dyes: [{ color: 0x3366cc, material: 'metal' }, { color: 0x993311, level: 80 }] },
    { ...flag, lift: 2, dyes: [{ color: 0x229944 }] },
  ];
  const people = Object.keys(MOVES).flatMap((action) =>
    Array.from({ length: 8 }, (_, facing) => ({ action, facing })),
  );
  const views = [
    { zoom: 1 },
    { zoom: 2 },
    // Edges lie on whole 1/256 px, as renderers round them.
    { zoom: 1.375, center: [2.03, 0.51] },
    { zoom: 1.375, center: [2.03, 0.51], sampling: 'linear' },
    { zoom: 3, sampling: 'linear' },
  ];
  let nextId = 1_000;
  const result = { compared: 0, drawn: 0, smaller: true, unlike: [] };
  for (const outline of [undefined, 0xe0d0c0, { shade: 165 }]) {
    const lined = outline === undefined ? {} : { outline };
    const whole = people.map(({ action, facing }) => {
      const texture = renderer.composeTexture({
        id: (nextId += 1),
        frame: BOX,
        ...lined,
        layers: layers.map((layer, index) => ({
          ...layer,
          parts: arts[index].frames[action][facing].map(
            (part) =>
              part && { source: part.slice(1, 3), size: part.slice(3, 5), at: part.slice(5) },
          ),
        })),
      });
      const [width, height] = BOX;
      const frames = MOVES[action].millis.map((millis, index) => ({
        texture,
        frame: { x: index * width, y: 0, width, height },
        millis,
        pivot: FEET,
      }));
      return { mode: 'loop', frames };
    });
    for (const pixels of [1, 2]) {
      const library = new FigureLibrary(renderer, pixels === 2 ? inParts : file, {
        firstId: (nextId += 1_000),
        fetchSheet: async (address) => blobs[address.split('/').pop()],
        ...lined,
      });
      await library.loadSheets();
      const look = {
        body: 'blob',
        dyes: [0x3366cc, 0x993311],
        parts: [{ shape: 'flag', dyes: [0x229944] }],
      };
      const figures = people.map(() => library.figure(look));
      const ask = () =>
        people.map(({ action, facing }, index) => figures[index].strip(action, facing + 1));
      ask();
      library.work(1e6);
      const strips = ask();
      const narrow = ({ animation }) => animation.frames[0].frame.width < BOX[0];
      result.smaller &&= strips.every(narrow);
      const cut = strips.map(({ animation }) => animation);
      for (const view of views) {
        const worlds = [cut, whole].map((animations) => {
          const world = renderer.world({
            projection: { kind: 'top-down', tileSize: 16 },
            camera: { center: [2, 0], ...view },
            clearColor: [0.2, 0.4, 0.6, 1],
          });
          animations.forEach((animation, index) =>
            world.put({
              id: index + 1,
              tile: [(index % 8) - 2, Math.floor(index / 8) * 2 - 1],
              anchor: 'standing',
              animation,
              scale: strips[index].scale,
            }),
          );
          return world;
        });
        for (let frame = 0; frame < 3; frame += 1) {
          const seen = { drawn: [], reference: [] };
          for (const world of worlds) {
            renderer.submitWorld(world, { clockMillis: frame * 100 + 50 });
            seen.drawn.push(await renderer.readFrame());
            seen.reference.push(renderer.renderReference());
          }
          result.compared += 1;
          result.drawn += new Set(seen.drawn[0].semanticIds.filter((id) => id !== 0)).size;
          for (const [name, [a, b]] of Object.entries(seen)) {
            const by = maximumDifference(a.rgba, b.rgba);
            // Blending weights are rounded by the size of the frame.
            const allowed = view.sampling === 'linear' ? 2 : 0;
            if (by > allowed || !equal(a.semanticIds, b.semanticIds)) {
              result.unlike.push({ name, outline: outline ?? 'none', pixels, view, frame, by });
            }
          }
        }
      }
      library.destroy();
    }
  }
  return result;
}

/**
 * A figure of the library with effects: a spark at its hand, before and behind
 * it, and particles that show the picture the library made.
 */
async function withEffects(renderer) {
  const side = 16;
  const rgba = new Uint8Array(side * side * 4);
  for (let at = 0; at < rgba.length; at += 4) {
    rgba.set([20, 60, 160, 255], at);
  }
  const body = [[0, 0, 0, side, side, 4, 8]];
  const library = new FigureLibrary(
    renderer,
    {
      format: 'tilewright.figure/1',
      frame: [24, 24],
      feet: [12, 24],
      sheets: [{ size: [side, side], color: 'body' }],
      actions: { stand: { millis: [100] } },
      rest: 'stand',
      places: [],
      bodies: {
        man: {
          build: 'man',
          areas: [],
          art: {
            frames: { stand: Array(8).fill(body) },
            points: { hand: { stand: Array(8).fill([[17.5, 13.5, 1]]) } },
          },
        },
      },
      shapes: {},
    },
    { firstId: 90_000, fetchSheet: () => pngOf(rgba, side) },
  );
  await library.loadSheets();
  const figure = library.figure({ body: 'man', parts: [] });
  figure.strip('stand', 1);
  library.work(1e6);
  const strip = figure.strip('stand', 1);
  const [hand] = strip.points.get('hand');

  const emitter = { births: { burst: 1 }, life: [9000, 9000] };
  const spark = renderer.effect({
    format: 'tilewright.effect/1',
    still: 0,
    emitters: [{ ...emitter, size: [[0, 6]], color: [[0, '#ffffffff']], shine: [[0, 1]] }],
  });
  const picture = renderer.effect(
    {
      format: 'tilewright.effect/1',
      still: 0,
      emitters: [
        { ...emitter, shape: { art: 'made', frames: 1 }, size: [[0, 18]], color: [[0, '#ffffffff']] },
      ],
    },
    { made: { texture: strip.texture, frames: [strip.animation.frames[0].frame] } },
  );
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [0.5, 0.5] },
    clearColor: [0, 0, 0, 1],
  });
  const { animation, scale } = strip;
  // The feet are in the middle of the tile.
  world.put({ id: 1, tile: [0, 0], rank: 3, anchor: 'standing', animation, scale, offset: [0, -12] });
  const show = async () => {
    renderer.submitWorld(world, { clockMillis: 50 });
    const frame = await renderer.readFrame();
    const difference = maximumDifference(frame.rgba, renderer.renderReference().rgba);
    const pixel = (right, down) => {
      const [x, y] = [frame.width / 2 + right, frame.height / 2 + down].map(Math.floor);
      return Array.from(frame.rgba.subarray((y * frame.width + x) * 4, (y * frame.width + x) * 4 + 3));
    };
    return { hand: pixel(hand.x, hand.y), aside: pixel(20, -6), difference };
  };
  const result = { point: hand, plain: await show() };
  const place = { position: [0.5 + hand.x / 48, 0.5 - hand.x / 48], height: -hand.y, rank: 3 };
  world.setEffect(1, { effect: spark, ...place, subLayer: 1 });
  world.setEffect(2, { effect: picture, position: [0.5 + 20 / 48, 0.5 - 20 / 48], height: 6 });
  result.before = await show();
  world.setEffect(1, { effect: spark, ...place, subLayer: -1 });
  result.behind = await show();
  world.setEffect(1, { effect: spark, ...place, subLayer: -1, over: true });
  result.over = await show();
  library.destroy();
  return result;
}

async function run() {
  const backend = new URLSearchParams(location.search).get('backend');
  const canvas = document.getElementById('target');
  let renderer;
  try {
    renderer = await TilewrightRenderer.create(canvas, { backend });
  } catch (error) {
    return { unavailable: true, error: String(error) };
  }
  const figure = noiseFigure(renderer, [0, 90, 200, 255], 10);
  const hard = noiseFigure(renderer, [0, 255, 255, 255], 20);
  const composed = renderer.composeTexture(figure);
  const again = renderer.composeTexture({ ...figure, revision: 1 });

  // A composed texture is drawn and picked like any other.
  const scene = renderer.scene({ clearColor: [0, 0, 0, 1] });
  scene.sprite({ id: 7, texture: composed, x: 4, y: 4, width: 40, height: 18 });
  renderer.submit(scene);
  const frame = await renderer.readFrame();
  const reference = renderer.renderReference();

  const code = (change) => codeOf(() => renderer.composeTexture({ ...figure, id: 31, ...change }));
  const [layer] = figure.layers;
  const result = {
    backend: renderer.backend,
    composed,
    again: again.digest,
    unlined: renderer.composeTexture({ ...figure, id: 33, outline: undefined }).digest,
    shaded: renderer.composeTexture({ ...figure, id: 32, outline: { shade: 165 } }).digest,
    rgbaDifference: maximumDifference(frame.rgba, reference.rgba),
    semanticEqual: equal(frame.semanticIds, reference.semanticIds),
    picked: frame.semanticIds.includes(7),
    hard: [undefined, 0x090807, { shade: 165 }].map(
      (outline, index) => renderer.composeTexture({ ...hard, id: 34 + index, outline }).digest,
    ),
    sheets: await decodes(renderer),
    browsersOwn: await decodesTheBrowsersOwn(),
    webps: await unlikeWebps(),
    file: await fromFile(renderer),
    effects: await withEffects(renderer),
    codes: {
      damaged: await codeOf(async () => decodeSheet(await damagedSheet())),
      conflict: await code({ id: 30, outline: undefined }),
      outside: await code({ frame: [17, 18] }),
      colorAsGuide: await code({ layers: [{ ...layer, guide: layer.texture }] }),
      gone: await code({ layers: [{ ...layer, texture: { ...layer.texture, revision: 2 } }] }),
    },
  };
  renderer.destroy();
  return result;
}

window.figuresResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
