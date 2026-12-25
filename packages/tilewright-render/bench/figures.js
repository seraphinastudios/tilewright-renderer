// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the figure harness: a crowd walks in at once, everybody in
// one of a number of looks of ten layers, and some of it turns now and then.
// The art is generated.

import { FigureLibrary, TilewrightRenderer } from '../dist/index.js';

/** Two pixels of art for one of the world, in a box with room for long weapons. */
const PIXELS = 2;
const FRAME = [144, 162];
const FEET = [72, 140];
const FRAMES = 8;
const FACINGS = 8;
/**
 * A body and nine things on it: from the feet to the top left corner, and the
 * size. The arms swing to the right, so a strip is cut to 42 × 79 and its margin.
 */
const PARTS = [
  [-15, -68, 30, 68], [-8, -30, 16, 26], [-11, -25, 22, 28], [-10, -58, 20, 27], [-8, -58, 16, 28],
  [-12, -57, 24, 29], [-11, -45, 22, 19], [-4, -60, 8, 9], [-8, -76, 15, 17], [-21, -40, 28, 29],
];
const ARMS = 5;
const TURN_EVERY = 30;
/** From this frame on the crowd turns, even if not everybody shows. */
const TURN_FROM = 300;

let seed = 1;
function noise() {
  seed ^= seed << 13;
  seed ^= seed >>> 17;
  seed ^= seed << 5;
  return seed >>> 0;
}

async function png(width, height, texel) {
  const canvas = new OffscreenCanvas(width, height);
  const image = new ImageData(width, height);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      image.data.set(texel(x, y), (y * width + x) * 4);
    }
  }
  canvas.getContext('2d').putImageData(image, 0, 0);
  return canvas.convertToBlob();
}

/** A figure file with one body and nine shapes, each in a sheet of its own. */
async function art() {
  const blobs = new Map();
  const sheets = [];
  const looks = [];
  for (const [index, [left, top, width, height]] of PARTS.entries()) {
    const size = [width * FRAMES, height * FACINGS];
    const inside = (x, y) =>
      Math.abs(2 * (x % width) - width) * 10 < width * 9 && y % height > 0;
    const around = [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]];
    /** Soft at the rim, as good art is. */
    const alpha = (x, y) => {
      if (!inside(x, y)) {
        return 0;
      }
      return around.every(([right, down]) => inside(x + right, y + down)) ? 255 : 128;
    };
    const color = `${index}.png`;
    const guide = `${index}.guide.png`;
    blobs.set(
      color,
      await png(...size, (x, y) => {
        const value = noise();
        return [value & 255, (value >>> 8) & 255, (value >>> 16) & 255, alpha(x, y)];
      }),
    );
    blobs.set(
      guide,
      await png(...size, (x) => [Math.floor(((x % width) * 4) / width), 100 + (noise() & 63), 0, 255]),
    );
    sheets.push({ size, color, guide });
    looks.push({
      frames: {
        walk: Array.from({ length: FACINGS }, (_, facing) =>
          Array.from({ length: FRAMES }, (_unused, frame) => [
            ...[index, frame * width, facing * height, width, height],
            FEET[0] + left + (index === ARMS ? Math.floor((frame * 9) / (FRAMES - 1)) : 0),
            FEET[1] + top,
          ]),
        ),
      },
    });
  }
  const areas = ['cloth', 'leather', 'metal'];
  const [body, ...shapes] = looks;
  const file = {
    format: 'tilewright.figure/1',
    pixels: PIXELS,
    frame: FRAME,
    feet: FEET,
    sheets,
    actions: { walk: { millis: Array(FRAMES).fill(100) } },
    rest: 'walk',
    places: shapes.map((_, index) => ({ name: `place_${index}`, lift: index + 1 })),
    bodies: { body: { build: 'body', areas, art: body } },
    shapes: Object.fromEntries(
      shapes.map((shape, index) => [
        `shape_${index}`,
        { place: `place_${index}`, areas, art: { body: shape } },
      ]),
    ),
  };
  return { file, blobs };
}

async function run() {
  const query = new URLSearchParams(location.search);
  const number = (name) => Number(query.get(name));
  const [people, looks, frames, limit, memory, shade] = [
    'people', 'looks', 'frames', 'limit', 'memory', 'shade',
  ].map(number);
  const canvas = document.getElementById('target');
  [canvas.width, canvas.height] = [1280, 720];
  const renderer = await TilewrightRenderer.create(canvas, { backend: query.get('backend') });
  const { file, blobs } = await art();
  const errors = [];
  // The time each picture takes, by frame.
  let pictures = [];
  const compose = renderer.composeTexture.bind(renderer);
  renderer.composeTexture = (figure) => {
    const start = performance.now();
    const texture = compose(figure);
    pictures.push(performance.now() - start);
    return texture;
  };
  const library = new FigureLibrary(renderer, file, {
    firstId: 1_000,
    maximumBytes: memory * 1024 * 1024,
    workMillis: limit,
    ...(shade > 0 ? { outline: { shade } } : {}),
    fetchSheet: async (address) => blobs.get(address.split('/').pop()),
    onError: (error) => errors.push(error.message),
  });
  const loading = performance.now();
  await library.loadSheets();
  const sheetsMillis = performance.now() - loading;

  const dyes = () => [0, 1, 2].map(() => noise() & 0xff_ffff);
  const outfits = Array.from({ length: looks }, () => ({
    body: 'body',
    dyes: dyes(),
    parts: PARTS.slice(1).map((_, index) => ({ shape: `shape_${index}`, dyes: dyes() })),
  }));
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [14, 14] },
  });
  const crowd = Array.from({ length: people }, (_, index) => ({
    id: index + 1,
    tile: [noise() % 28, noise() % 28],
    figure: library.figure(outfits[index % looks]),
    facing: 1 + (noise() % FACINGS),
    shown: undefined,
  }));
  const over = [];
  const samples = { work: [], picture: [], ask: [], draw: [] };
  let everybodyAfter = 0;
  let late = 0;
  let lateNow = 0;
  let most = 0;
  let absent = 0;
  for (let frame = 0; frame < frames; frame += 1) {
    if ((everybodyAfter > 0 || frame >= TURN_FROM) && frame % TURN_EVERY === 0) {
      for (const person of crowd) {
        if (noise() % 10 === 0) {
          person.facing = 1 + (noise() % FACINGS);
        }
      }
    }
    pictures = [];
    const start = performance.now();
    library.work();
    const worked = performance.now();
    if (worked - start > limit) {
      over.push({ frame, millis: worked - start, pictures });
    }
    let missing = 0;
    lateNow = 0;
    for (const person of crowd) {
      const strip = person.figure.strip('walk', person.facing);
      missing += strip === undefined ? 1 : 0;
      lateNow += strip && strip.facing !== person.facing ? 1 : 0;
      if (strip && strip !== person.shown) {
        const { id, tile } = person;
        const { animation, scale } = strip;
        world.put({ id, tile, anchor: 'standing', animation, scale });
        person.shown = strip;
      }
    }
    const asked = performance.now();
    renderer.submitWorld(world, { clockMillis: frame * 16 });
    renderer.render();
    await renderer.finish();
    samples.work.push(worked - start);
    samples.picture.push(...pictures);
    samples.ask.push(asked - worked);
    samples.draw.push(performance.now() - asked);
    absent = missing;
    late += lateNow;
    if (missing === 0 && everybodyAfter === 0) {
      everybodyAfter = frame + 1;
    }
    most = Math.max(most, library.state().bytes);
    // As a page does: the browser gets a turn between frames.
    await new Promise((resolve) => setTimeout(resolve));
  }
  const state = library.state();
  renderer.destroy();
  return {
    backend: renderer.backend,
    userAgent: navigator.userAgent,
    samples,
    over,
    absent,
    everybodyAfter,
    late,
    lateNow,
    most,
    sheetsMillis,
    state,
    errors,
  };
}

window.benchResult = run().catch((error) => ({ error: `${error}\n${error?.stack}` }));
