// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the effects harness: a world of ground and pillars, drawn
// without effects and with fires all over the view. Query parameters:
// backend, width, height, effects and frames. The result is
// `window.benchResult`.

import { TilewrightRenderer } from '../dist/index.js';
import { FIRE, worldTextures } from '../test/world-fixture.js';

const query = new URLSearchParams(location.search);
const number = (name) => Number(query.get(name));
const SIDE = 60;

async function run() {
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
  /** The milliseconds of each frame: working it out, and all until the GPU is done. */
  const measure = async (move = () => {}) => {
    const samples = { submit: [], frame: [] };
    for (let index = -20; index < number('frames'); index += 1) {
      const started = performance.now();
      move(index);
      renderer.submitWorld(world, { clockMillis: 5_000 + index * 16 });
      const submitted = performance.now();
      renderer.render();
      await renderer.finish();
      if (index >= 0) {
        samples.submit.push(submitted - started);
        samples.frame.push(performance.now() - started);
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
  const samples = { without, with: standing, moving: await measure(walk) };
  const result = { backend: renderer.backend, adapter: renderer.adapter, userAgent: navigator.userAgent, samples };
  renderer.destroy();
  return result;
}

window.benchResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
