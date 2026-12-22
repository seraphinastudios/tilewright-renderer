// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the world test. Draws the corpus world views from worlds
// kept in the renderer, changes one as play would, and compares every frame
// with the CPU reference; test/smoke.test.mjs asserts on
// `window.worldResult`.

import { TilewrightRenderer } from '../dist/index.js';
import {
  canvasPixels,
  codeOf,
  colourDifference,
  equal,
  maximumDifference,
  planeDigests,
  shiftedPixels,
} from './compare.js';
import {
  changeIsoWorld,
  isoWorld,
  levelsWorld,
  terrainWorld,
  topDownWorld,
  worldTextures,
} from './world-fixture.js';

async function comparison(renderer) {
  const frame = await renderer.readFrame();
  const reference = renderer.renderReference();
  return {
    rgbaDifference: maximumDifference(frame.rgba, reference.rgba),
    ...shiftedPixels(frame.rgba, reference.rgba, frame.width),
    semanticEqual: equal(frame.semanticIds, reference.semanticIds),
    depthEqual: equal(frame.depth, reference.depth),
    coverageEqual: equal(frame.coverage, reference.coverage),
    digests: await planeDigests(reference),
  };
}

async function run() {
  const backend = new URLSearchParams(location.search).get('backend');
  const canvas = document.getElementById('target');
  let renderer;
  try {
    renderer = await TilewrightRenderer.create(canvas, { backend });
  } catch (error) {
    return { backend, unavailable: error.code === 'backend-unavailable', error: String(error) };
  }
  const upload = (target) =>
    new Map(worldTextures().map((image) => [image.id, target.uploadTexture(image)]));
  const textures = upload(renderer);

  const world = isoWorld(renderer, textures);
  const iso = { sizeBefore: world.size };
  renderer.submitWorld(world, { clockMillis: 250 });
  Object.assign(iso, await comparison(renderer));
  iso.presented = renderer.render();
  const screen = canvasPixels(canvas);

  // Without bent ground, every pixel matches.
  world.setStretch({ enabled: false });
  renderer.submitWorld(world, { clockMillis: 250 });
  const flat = await comparison(renderer);
  renderer.render();
  flat.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  world.setStretch({});
  iso.screenChanged = colourDifference(screen, canvasPixels(canvas)) > 1;

  // Only what changed is sent; the frame is the one a world built from the
  // final state gives.
  changeIsoWorld(world, textures);
  renderer.submitWorld(world, { clockMillis: 700 });
  const changed = await comparison(renderer);
  changed.size = world.size;
  changed.moved = world.get(37).tile;
  const rebuilt = isoWorld(renderer, textures);
  changeIsoWorld(rebuilt, textures);
  renderer.submitWorld(rebuilt, { clockMillis: 700 });
  changed.rebuiltDigests = await planeDigests(renderer.renderReference());

  // A refused change drops every change staged with it, and the current
  // scene stays.
  const refused = [];
  const refuse = async (change) => {
    world.update(37, { tile: [5, 5] });
    world.remove(41);
    world.setCamera({ center: [0, 0] });
    change();
    const code = await codeOf(() => renderer.submitWorld(world, { clockMillis: 700 }));
    const kept = await planeDigests(renderer.renderReference());
    refused.push({ code, kept, size: world.size, moved: world.get(37).tile });
  };
  await refuse(() =>
    world.update(40, { texture: { ...textures.get(104), digest: 'cd'.repeat(32) } }),
  );
  await refuse(() => world.update(40, { alpha: 2 }));
  await refuse(() => world.setCamera({ center: [0, 0], zoom: 9 }));
  await refuse(() => world.setStretch({ pixelsPerUnit: -1 }));
  renderer.submitWorld(world, { clockMillis: 700 });
  const afterRefusals = await planeDigests(renderer.renderReference());

  // The world follows the drawing buffer's size, and clears.
  renderer.resize(96, 64);
  const other = topDownWorld(renderer, textures);
  renderer.submitWorld(other, { clockMillis: 300 });
  const resized = await comparison(renderer);
  other.clear();
  const clearedSize = other.size;
  renderer.submitWorld(other);
  const cleared = {
    size: clearedSize,
    picked: renderer.renderReference().semanticIds.some((id) => id !== 0),
  };

  // Levels, a cutaway and fog, then all three taken back.
  renderer.resize(224, 160);
  const stacked = levelsWorld(renderer, textures);
  renderer.submitWorld(stacked);
  const levels = await comparison(renderer);
  stacked.setCutaway(null).setFog(0, null).setFogStyle({ grayscale: 1 });
  renderer.submitWorld(stacked);
  const open = await comparison(renderer);
  stacked.setLevel(1, null);
  const orphaned = await codeOf(() => renderer.submitWorld(stacked));

  renderer.resize(224, 192);
  renderer.submitWorld(terrainWorld(renderer, textures));
  const terrain = await comparison(renderer);

  const spare = await TilewrightRenderer.create(new OffscreenCanvas(8, 8), { backend });
  const otherRenderer = await codeOf(() => spare.submitWorld(world));
  spare.destroy();
  const pending = renderer.readFrame();
  const busy = await codeOf(() => renderer.submitWorld(world));
  await pending;
  world.update(37, { tile: [4, 4] });
  const waiting = renderer.readFrame();
  await codeOf(() => renderer.submitWorld(world));
  await waiting;
  const keptWhileBusy = world.get(37).tile;
  const afterBusy = await codeOf(() => renderer.submitWorld(world));
  renderer.destroy();
  const destroyed = [
    await codeOf(() => renderer.submitWorld(world)),
    await codeOf(() => renderer.world({ projection: { kind: 'top-down', tileSize: 16 } })),
  ];
  return {
    iso,
    flat,
    changed,
    refused,
    afterRefusals,
    resized,
    levels,
    terrain,
    open,
    orphaned,
    cleared,
    otherRenderer,
    busy,
    keptWhileBusy,
    afterBusy,
    destroyed,
  };
}

window.worldResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
