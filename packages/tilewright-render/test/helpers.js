// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the helper test: creates a renderer with a fallback, and
// draws a small world with every helper on the backend named in the query
// string. Reports as `window.helpersResult`; test/smoke.test.mjs asserts on it.

import { Fades, TileWindow, checkPng, createRenderer, outline } from '../dist/index.js';
import { codeOf, equal, maximumDifference } from './compare.js';

const SIDE = 64;
const RED = 100;
const MARK = 101;

function plain(id, color, side = 16) {
  const rgba = new Uint8Array(side * side * 4);
  for (let at = 0; at < rgba.length; at += 4) {
    rgba.set(color, at);
  }
  return { id, width: side, height: side, rgba };
}

/** A PNG that the browser wrote, of one colour. */
async function png(color, side) {
  const canvas = new OffscreenCanvas(side, side);
  const context = canvas.getContext('2d');
  context.fillStyle = color;
  context.fillRect(0, 0, side, side);
  return canvas.convertToBlob({ type: 'image/png' });
}

/**
 * Draws a picture with a pivot and its outline in one world, and in another the
 * two as one picture. Names the views where the frames differ, and how many
 * differ where the outline has the picture's own pivot, which is wrong.
 */
async function outlined(renderer) {
  const rows = ['..###....', '.#####...', '.##.##...', '.########', '..###..##', '..#.#....', '.##.##...'];
  const [width, height] = [rows[0].length, rows.length];
  const rgba = new Uint8Array(width * height * 4);
  rows.join('').split('').forEach((dot, at) => {
    // Each pixel has its own colour, so that a shift shows inside it too.
    rgba.set(dot === '#' ? [255 - at, 40 + 3 * at, 20 * (at % 9), 255] : [0, 0, 0, 0], at * 4);
  });
  const { edge, ...line } = outline({ width, height, rgba }, {
    lines: [{ color: [1, 1, 1, 1] }, { color: [0, 0, 1, 1] }],
  });
  const both = line.rgba.slice();
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const pixel = rgba.subarray((y * width + x) * 4, (y * width + x + 1) * 4);
      if (pixel[3] > 0) {
        both.set(pixel, ((y + edge) * line.width + x + edge) * 4);
      }
    }
  }
  const picture = renderer.uploadTexture({ id: 10, width, height, rgba });
  const around = renderer.uploadTexture({ id: 11, ...line });
  const whole = renderer.uploadTexture({ id: 12, ...line, rgba: both });
  const pivot = [3, 6.5];
  const wide = pivot.map((value) => value + edge);
  const apart = [];
  let wrong = 0;
  for (const anchor of ['standing', 'ground']) {
    for (const zoom of [1, 1.25, 2]) {
      for (let step = 0; step < 6; step += 1) {
        const center = [0.5 + step * 0.031, 0.5 - step * 0.017];
        const drawn = async (...pictures) => {
          const world = renderer.world({
            projection: { kind: 'isometric', tileWidth: 32, tileHeight: 16 },
            camera: { center, zoom },
          });
          pictures.forEach(([texture, at], index) => {
            const placed = anchor === 'standing' ? { offset: [2, -3] } : {};
            world.put({ id: index + 1, tile: [0, 0], anchor, rank: index, texture, pivot: at, ...placed });
          });
          renderer.submitWorld(world);
          return [(await renderer.readFrame()).rgba, renderer.renderReference().rgba];
        };
        const one = await drawn([whole, wide]);
        const two = await drawn([picture, pivot], [around, wide]);
        const shifted = await drawn([picture, pivot], [around, pivot]);
        if (!one[1].some((value, at) => at % 4 === 0 && value > 100)) {
          apart.push(`${anchor} at ${zoom} shows nothing`);
        }
        if (one.some((frame, at) => maximumDifference(frame, two[at]) > 0)) {
          apart.push(`${anchor} at ${zoom}, step ${step}`);
        }
        wrong += maximumDifference(one[1], shifted[1]) > 0 ? 1 : 0;
      }
    }
  }
  return { apart, wrong };
}

/** Tries `backend` on a canvas that something else has begun with, then the other. */
async function fallBack(backend) {
  const canvases = [];
  const { renderer, canvas, failures } = await createRenderer(
    () => {
      const made = document.createElement('canvas');
      if (canvases.push(made) === 1) {
        made.getContext('2d');
      }
      return made;
    },
    { backends: [backend, backend === 'webgpu' ? 'webgl2' : 'webgpu'], width: 8, height: 8 },
  );
  try {
    renderer.submit(renderer.scene({ clearColor: [1, 1, 1, 1] }));
    return {
      backend: renderer.backend,
      failed: failures.map((failure) => [failure.backend, typeof failure.error.code]),
      second: canvases.length === 2 && canvas === canvases[1],
      presented: renderer.render(),
    };
  } finally {
    renderer.destroy();
  }
}

async function run() {
  const backend = new URLSearchParams(location.search).get('backend');
  let made;
  try {
    made = await createRenderer(() => document.createElement('canvas'), {
      backends: [backend],
      width: SIDE,
      height: SIDE,
    });
  } catch (error) {
    return { backend, unavailable: error.code === 'backend-unavailable', error: String(error) };
  }
  const { renderer, failures } = made;
  const file = await png('rgb(255 0 0)', 16);
  const size = await checkPng(file);
  const red = renderer.uploadImage(1, await createImageBitmap(file));
  const ground = renderer.uploadTexture(plain(2, [0, 0, 255, 255]));
  const line = outline(plain(3, [9, 9, 9, 255]));
  const mark = renderer.uploadTexture({ id: 3, ...line });

  // Four tiles a side in view, in a window of eight.
  const world = renderer.world({ projection: { kind: 'top-down', tileSize: 16 }, camera: { center: [2, 2] }, groundRanks: 1 });
  const tiles = new TileWindow(world, { width: 8, height: 8, step: 2, center: [2, 2] });
  const known = new Uint8Array(tiles.size);
  for (let y = 0; y < 4; y += 1) {
    for (let x = 0; x < 4; x += 1) {
      world.put({ id: 1 + y * 4 + x, tile: [x, y], anchor: 'ground', texture: ground });
      // The last row was never seen.
      known[tiles.index(x, y)] = y < 3 ? 2 : 0;
    }
  }
  const sent = [
    tiles.setHeights(new Int16Array(tiles.size)),
    tiles.setFog(0, known),
    tiles.setWalls(0, { bodies: new Uint8Array(tiles.size) }),
    tiles.setAmbient(0, new Uint8Array(tiles.size * 3).fill(255)),
    tiles.setFog(0, known),
  ];
  const fades = new Fades(world, { millis: 100 });
  fades.show({ id: RED, tile: [1, 1], anchor: 'standing', rank: 5, texture: red }, 0, 1);
  world.put({ id: MARK, tile: [1, 1], anchor: 'standing', rank: 6, texture: mark, offset: [0, line.edge] });

  const at = async (x, y) => {
    renderer.submitWorld(world);
    const frame = await renderer.readFrame();
    const reference = renderer.renderReference();
    const pixel = (y * SIDE + x) * 4;
    return {
      pixel: [...frame.rgba.subarray(pixel, pixel + 4)],
      picked: renderer.pick(x, y),
      rgbaDifference: maximumDifference(frame.rgba, reference.rgba),
      semanticEqual: equal(frame.semanticIds, reference.semanticIds),
    };
  };
  const whole = await at(24, 24);
  // The outline lies right around the picture: tile [1, 1] is from 16 to 32.
  const beside = await at(15, 24);
  const below = await at(24, 32);
  const unseen = await at(24, 56);
  fades.hide(RED, 0);
  const more = fades.frame(50);
  const ghost = await at(24, 24);
  const over = fades.frame(100);
  const gone = await at(24, 24);

  // What the renderer refuses for whole objects must not stop a fade.
  const submitted = () => codeOf(() => renderer.submitWorld(world));
  const fadeCodes = [];
  fades.show({ id: 102, tile: [2, 2], anchor: 'standing', rank: 5, texture: red, doubleDraw: true }, 200);
  for (const now of [200, 250, 300]) {
    fades.frame(now);
    fadeCodes.push(await submitted());
  }
  fades.hide(102, 300);
  fadeCodes.push(await submitted());
  // Tile [1, 1] loses its ground while the ground fades.
  fades.hide(6, 300);
  fades.frame(350);
  fadeCodes.push(await submitted());
  const heights = new Array(tiles.size).fill(0);
  heights[tiles.index(1, 1)] = null;
  tiles.setHeights(heights);
  fadeCodes.push(await submitted());
  const ghostGone = world.get(6) === undefined;
  tiles.forget();
  fadeCodes.push(await submitted());

  const outlines = await outlined(renderer);

  renderer.destroy();
  return {
    outlines,
    fadeCodes,
    ghostGone,
    backend: renderer.backend,
    failures: failures.length,
    size,
    sent,
    whole,
    beside,
    below,
    unseen,
    ghost,
    gone,
    fading: [more, over],
    fallback: await fallBack(backend).catch(String),
    text: await codeOf(() => checkPng(new Blob(['not a picture, but long enough']))),
  };
}

window.helpersResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
