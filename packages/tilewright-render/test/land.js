// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the land test: a town with what lies on it, made with the
// package's own calls, beside the CPU reference; and a walk whose window sends only
// new tiles, beside one that sends all of them. Query parameter: backend.
// test/smoke.test.mjs asserts on `window.landResult`.

import { TilewrightRenderer } from '../dist/index.js';
import { codeOf, equal, shiftedPixels } from './compare.js';
import { Town, townTextures } from './cover-town.js';

const THIN = [{ least: 31, most: 204 }, { least: 60, most: 150 }];
const CLOSED = [{ least: 230, most: 255 }, { least: 230, most: 255 }];

/**
 * A frame beside the reference's: `shifted` pixels take the next texel of a roof or a
 * wall, as SwiftShader does on borders between two, and `unmatched` are any others that
 * differ by more than a step.
 */
async function compared(renderer) {
  const frame = await renderer.readFrame();
  const expected = renderer.renderReference();
  const planes = ['semanticIds', 'depth', 'coverage'].every((plane) => equal(frame[plane], expected[plane]));
  return { rgba: frame.rgba, planes, ...shiftedPixels(frame.rgba, expected.rgba, frame.width) };
}

/** How many pixels of two pictures differ. */
function changed(one, other) {
  let count = 0;
  for (let index = 0; index < one.length; index += 4) {
    count += [0, 1, 2].some((channel) => one[index + channel] !== other[index + channel]) ? 1 : 0;
  }
  return count;
}

async function run() {
  const backend = new URLSearchParams(location.search).get('backend');
  const canvas = document.querySelector('#target');
  let renderer;
  try {
    renderer = await TilewrightRenderer.create(canvas, { backend });
  } catch (error) {
    return { unavailable: true, error: String(error) };
  }
  const textures = new Map(townTextures().map((image) => [image.id, renderer.uploadTexture(image)]));
  const pictures = {};
  // Not without cover: ground with a kind takes its light up to half a pixel off.
  const bareOf = async (town) => {
    town.world.setCover([]);
    renderer.submitWorld(town.world);
    return compared(renderer);
  };
  for (const [name, center, zoom, day] of [
    ['house', [7, 7], 1, 1],
    ['house at night', [7, 7], 2, 0],
    ['bridge', [21, 9], 1.5, 1],
    ['unseen corner', [31, 5], 1, 1],
    ['other climate', [36, 10], 1, 0.5],
  ]) {
    const town = new Town(renderer, textures, { center, zoom }).setDaylight(day).look(center);
    const bare = await bareOf(town);
    for (const [amount, cover] of Object.entries({ thin: THIN, closed: CLOSED })) {
      town.world.setCover(cover);
      renderer.submitWorld(town.world);
      const { rgba, ...found } = await compared(renderer);
      const own = { shifted: bare.shifted, unmatched: bare.unmatched };
      pictures[`${name}, ${amount}`] = { ...found, bare: own, lies: changed(rgba, bare.rgba) };
    }
    if (name === 'house') {
      const closed = (await compared(renderer)).rgba;
      renderer.submitWorld(town.setRoof(0).world);
      const { rgba, ...found } = await compared(renderer);
      pictures['house, open'] = { ...found, bare: found, lies: changed(rgba, closed) };
      town.world.setCoverLand(0, null).setCoverLand(1, null);
      renderer.submitWorld(town.world);
      const without = await compared(renderer);
      pictures.without = changed(without.rgba, (await bareOf(town)).rgba);
    }
  }
  // Turned off, all is as if it had never been on.
  const { world } = new Town(renderer, textures, { center: [7, 7] }).look([7, 7]);
  const shot = async (amounts) => {
    if (amounts !== undefined) world.setCover(amounts);
    renderer.submitWorld(world);
    return (await renderer.readFrame()).rgba;
  };
  const [never, thin, off] = [await shot(), await shot(THIN), await shot(null)];
  const turned = { on: changed(never, thin), off: changed(never, off) };

  let at = [17, 9];
  const towns = [false, true].map((whole) => ({ whole, town: new Town(renderer, textures, { center: at }) }));
  const steps = [];
  const shown = async () => {
    const frames = [];
    for (const { whole, town } of towns) {
      renderer.submitWorld(town.look(at, { whole }).putWalker(at).world);
      frames.push((await renderer.readFrame()).rgba);
    }
    return changed(...frames);
  };
  for (const { town } of towns) town.world.setCover(THIN);
  let before;
  for (const [x, y] of [[0, 0], [2, 0], [2, 0], [2, 0], [0, 3], [0, 3], [3, 3], [3, 3], [-4, -2], [-6, 0], [-60, 0], [1, 1]]) {
    at = [at[0] + x, at[1] + y];
    for (const { town } of towns) town.tread(at);
    steps.push(await shown());
    const [left, top] = towns[0].town.window.origin;
    steps.moved = (steps.moved ?? 0) + (before === `${left} ${top}` ? 0 : 1);
    before = `${left} ${top}`;
  }
  // A refused submit drops the parts, and all is sent again.
  const { town } = towns[0];
  at = [at[0] + 5, at[1] + 5];
  town.look(at).world.setCover([{ least: 0, most: 0 }]).put({
    id: 2, tile: [0, 0], anchor: 'ground', alpha: 2, texture: [...textures.values()][0],
  });
  const refused = await codeOf(() => renderer.submitWorld(town.world));
  town.again(at);
  const again = await shown();
  // A part for a level without land, and cover without its kind, are refused.
  const lost = town.world.setCoverPart(3, { area: { origin: at, width: 1, height: 1 }, origin: at, width: 1, height: 1 });
  const homeless = await codeOf(() => renderer.submitWorld(lost));
  const result = { backend: renderer.backend, pictures, turned, steps: [...steps], moved: steps.moved, refused, again, homeless };
  renderer.destroy();
  return result;
}

window.landResult = run().catch((error) => ({ error: String(error), stack: error?.stack }));
