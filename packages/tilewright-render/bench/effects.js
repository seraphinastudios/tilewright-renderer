// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the effects harness: a world of ground and pillars, drawn
// without effects, with fires all over the view, and in heavy rain that finds
// its places between things or lies over everything. Query parameters:
// backend, width, height, effects, showers and frames. The result is
// `window.benchResult`.

import { TilewrightRenderer } from '../dist/index.js';
import { FIRE, worldTextures } from '../test/world-fixture.js';

const query = new URLSearchParams(location.search);
const number = (name) => Number(query.get(name));
const SIDE = 60;

/** About 60 drops at a time, some of them rings on the ground. */
const SHOWER = {
  format: 'tilewright.effect/1',
  name: 'shower',
  still: 400,
  emitters: [
    {
      name: 'drops',
      births: { per_second: 130 },
      life: [380, 420],
      from: { disc: 1.6 },
      height: 150,
      rise: [-400, -360],
      shape: { streak: 12 },
      size: [[0, 14]],
      color: [[0, '#b4c8e600'], [0.1, '#b4c8e680'], [1, '#b4c8e680']],
    },
    {
      name: 'splashes',
      births: { per_second: 36 },
      life: [200, 300],
      from: { disc: 1.6 },
      flat: true,
      shape: 'ring',
      size: [[0, 1], [1, 7]],
      color: [[0, '#c8dcf080'], [1, '#c8dcf000']],
    },
  ],
};

let draws = 0;
/** Counts what a browser is told to draw. */
function countDraws() {
  const passes = [globalThis.WebGL2RenderingContext, globalThis.GPURenderPassEncoder];
  for (const pass of passes.map((kind) => kind?.prototype)) {
    for (const name of ['draw', 'drawIndexed', 'drawArrays', 'drawArraysInstanced', 'drawElementsInstanced']) {
      const own = pass && Object.getOwnPropertyDescriptor(pass, name)?.value;
      if (own) {
        pass[name] = function (...values) {
          draws += 1;
          return own.apply(this, values);
        };
      }
    }
  }
}

async function run() {
  countDraws();
  const canvas = document.getElementById('target');
  [canvas.width, canvas.height] = [number('width'), number('height')];
  const renderer = await TilewrightRenderer.create(canvas, { backend: query.get('backend') });
  const [grass, , pillar] = worldTextures().map((image) => renderer.uploadTexture(image));
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [SIDE / 2, SIDE / 2] },
    groundRanks: 2,
    lighting: { ambient: [0.5, 0.5, 0.6] },
  });
  for (let id = 1; id <= SIDE * SIDE; id += 1) {
    const tile = [(id - 1) % SIDE, Math.floor((id - 1) / SIDE)];
    world.put({ id, tile, rank: 1, anchor: 'ground', texture: grass });
    if (id % 5 === 0) {
      world.put({ id: SIDE * SIDE + id, tile, rank: 3, anchor: 'standing', texture: pillar });
    }
  }
  /**
   * The milliseconds of each frame: working it out, and all until the GPU is
   * done. Also what it draws.
   */
  const measure = async (move = () => {}) => {
    const samples = { submit: [], frame: [], draws: [] };
    for (let index = -20; index < number('frames'); index += 1) {
      const started = performance.now();
      draws = 0;
      move(index);
      renderer.submitWorld(world, { clockMillis: 5_000 + index * 16 });
      const submitted = performance.now();
      renderer.render();
      await renderer.finish();
      if (index >= 0) {
        samples.submit.push(submitted - started);
        samples.frame.push(performance.now() - started);
        samples.draws.push(draws);
      }
    }
    return samples;
  };
  const without = await measure();
  const effect = renderer.effect(FIRE);
  const effects = number('effects');
  const across = Math.ceil(Math.sqrt(effects));
  for (let index = 0; index < effects; index += 1) {
    // A square of 20 tiles fills the middle of the view.
    const place = (step) => SIDE / 2 - 10 + ((step + 0.5) * 20) / across;
    const position = [place(index % across), place(Math.floor(index / across))];
    world.setEffect(index, { effect, position, rank: 3 });
  }
  // Each walks around its place at three tiles a second.
  const walk = (index) => {
    const turn = (index * 16 * 3) / 1_000;
    for (let id = 0; id < effects; id += 1) {
      const place = (step) => SIDE / 2 - 10 + ((step + 0.5) * 20) / across;
      const [x, y] = [place(id % across), place(Math.floor(id / across))];
      world.moveEffect(id, { position: [x + Math.cos(turn + id), y + Math.sin(turn + id)] });
    }
  };
  const standing = await measure();
  const fires = { fires: standing, 'moving fires': await measure(walk) };
  for (let id = 0; id < effects; id += 1) {
    world.setEffect(id, null);
  }
  // Showers in rows along the screen, all over the view.
  const shower = renderer.effect(SHOWER);
  const rain = (over) => {
    const [wide, high] = [canvas.width / 48, canvas.height / 24];
    const step = Math.sqrt((canvas.width * canvas.height) / number('showers'));
    const [columns, rows] = [canvas.width, canvas.height].map((side) => Math.round(side / step));
    for (let id = 0; id < columns * rows; id += 1) {
      const across = (((id % columns) + 0.5) / columns - 0.5) * wide;
      const down = ((Math.floor(id / columns) + 0.5) / rows - 0.5) * high;
      world.setEffect(id, { effect: shower, position: [SIDE / 2 + across + down, SIDE / 2 + down - across], rank: 9, over });
    }
  };
  rain(false);
  const between = await measure();
  rain(true);
  const samples = { without, ...fires, rain: between, 'rain over all': await measure() };
  const result = { backend: renderer.backend, adapter: renderer.adapter, userAgent: navigator.userAgent, samples };
  renderer.destroy();
  return result;
}

window.benchResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
