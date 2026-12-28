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
  FIRE,
  addBloom,
  addGrade,
  addRoundFog,
  addHiddenLines,
  addShowThrough,
  addContacts,
  addFaces,
  addShapes,
  addLevels,
  addPivots,
  addWater,
  changeIsoWorld,
  effectsWorld,
  movingEffectsWorld,
  picturesWorld,
  isoWorld,
  levelsWorld,
  lightFromSky,
  lightStoreys,
  litWorld,
  storeyCutWorld,
  surfacesWorld,
  terrainWorld,
  topDownWorld,
  worldTextures,
} from './world-fixture.js';

/** Frames with smooth edges, then the same world without them again. */
async function smoothEdges(renderer, canvas, textures, backend) {
  const result = { atFirst: renderer.smoothEdges, frames: {} };
  const options = { backend, smoothEdges: true };
  const eager = await TilewrightRenderer.create(new OffscreenCanvas(8, 8), options);
  result.option = eager.smoothEdges;
  eager.destroy();
  result.invalid = await codeOf(() => renderer.setSmoothEdges(1));
  const wrong = { backend, smoothEdges: 'no' };
  result.invalidOption = await codeOf(() =>
    TilewrightRenderer.create(new OffscreenCanvas(8, 8), wrong),
  );
  renderer.resize(256, 192);
  const built = litWorld(renderer, textures);
  addShapes(built, textures);
  const submit = () => renderer.submitWorld(built, { clockMillis: 700 });
  submit();
  const before = await renderer.readFrame();
  result.on = renderer.setSmoothEdges(true);
  result.stays = renderer.smoothEdges;
  const compare = async (name) => {
    const frame = await comparison(renderer);
    renderer.render();
    frame.presentedDifference = colourDifference(
      canvasPixels(canvas),
      renderer.renderReference().rgba,
    );
    result.frames[name] = frame;
  };
  submit();
  result.picks = picks(renderer);
  result.changed = !equal((await renderer.readFrame()).rgba, before.rgba);
  await compare('shapes');
  for (const zoom of [1.5, 2, 3]) {
    built.setCamera({ center: [3, 3], zoom });
    submit();
    await compare(`shapes at ${zoom}`);
    result.picks.wrong += picks(renderer).wrong;
  }
  const shining = litWorld(renderer, textures);
  addShapes(shining, textures);
  addBloom(shining);
  addGrade(shining);
  renderer.submitWorld(shining, { clockMillis: 700 });
  await compare('bloom and grade');
  renderer.resize(224, 160);
  const crossed = levelsWorld(renderer, textures);
  addShowThrough(crossed);
  renderer.submitWorld(crossed);
  await compare('show-through');
  const lined = levelsWorld(renderer, textures);
  addHiddenLines(lined);
  renderer.submitWorld(lined);
  await compare('hidden line');
  result.off = renderer.setSmoothEdges(false);
  renderer.resize(256, 192);
  const again = litWorld(renderer, textures);
  addShapes(again, textures);
  renderer.submitWorld(again, { clockMillis: 700 });
  const after = await renderer.readFrame();
  result.restored = equal(after.rgba, before.rgba) && equal(after.depth, before.depth);
  return result;
}

/** Ground that shows parts of pictures, other pictures under it, and refused ones. */
async function groundPictures(renderer, textures) {
  renderer.resize(256, 192);
  const world = picturesWorld(renderer, textures);
  const submit = () => renderer.submitWorld(world, { clockMillis: 2_000 });
  submit();
  const result = await comparison(renderer);
  result.picks = picks(renderer);
  // One number changes all of its ground, and nothing else is sent.
  const paving = { texture: textures.get(108), tile: [48, 24] };
  world.setGroundPicture(0, paving);
  submit();
  result.changed = await comparison(renderer);
  result.refused = [];
  for (const picture of [{ ...paving, tile: [36, 24] }, { ...paving, tint: [1, 1, 2.5] }, null]) {
    result.refused.push(
      await codeOf(() => {
        world.setGroundPicture(0, picture);
        submit();
      }),
    );
  }
  submit();
  result.kept = (await comparison(renderer)).digests;
  const flat = (width, height, value) => ({ width, height, values: Array(width * height).fill(value) });
  world.setHeights({ origin: [0, 0], ...flat(10, 10, 0) });
  world.setSurface(0, 1, { origin: [1, 3], ...flat(2, 7, 30) });
  world.setGroundPicture(0, { texture: textures.get(107), tile: [96, 48] });
  submit();
  result.flat = await comparison(renderer);
  // At dusk, with something on all of it but the water, half of it brighter than white.
  world.setLighting({ ambient: [0.5, 0.5, 0.6] });
  world.setCoverKinds({ meadow: {} });
  const lying = new Set();
  for (let id = 1; id <= 214; id += 1) {
    const [x, y] = [(id - 1) % 10, Math.floor((id - 1) / 10)];
    if (id > 200 || (id <= 100 && !(x >= 4 && y >= 6))) {
      lying.add(id);
      world.update(id, { cover: 'meadow' });
    }
  }
  const place = Array.from({ length: 400 }, (_, index) => (index * 53) % 256);
  world.setCoverLand(0, { origin: [0, 0], width: 10, height: 10, place });
  const lain = async (cover) => {
    world.setCover(cover);
    submit();
    return { ...(await comparison(renderer)), frame: await renderer.readFrame() };
  };
  const { frame: bare } = await lain([]);
  const { frame: thin, ...covered } = await lain([{ least: 40, most: 200 }]);
  const { frame: closed } = await lain([{ least: 255, most: 255 }]);
  world.setGroundPicture(1, { texture: textures.get(107), tile: [96, 48], tint: [0.5, 0.5, 2] });
  const { frame: other } = await lain([{ least: 255, most: 255 }]);
  // The water stays bare, and shows the tint.
  const apart = (one, two) => pixelsApart(one.rgba, two.rgba, (index) => lying.has(closed.semanticIds[index]));
  result.covered = {
    ...covered,
    lies: apart(thin, bare),
    closes: apart(closed, bare),
    tinted: apart(other, closed),
  };
  return result;
}

/** How many of the pixels that `counts` names differ between two pictures. */
function pixelsApart(one, other, counts) {
  let count = 0;
  for (let index = 0; index < one.length; index += 4) {
    const differs = [0, 1, 2].some((channel) => one[index + channel] !== other[index + channel]);
    count += differs && counts(index / 4) ? 1 : 0;
  }
  return count;
}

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

/** Ground all over the view that falls 6 a tile along both axes, without cliff art. */
function hillside(renderer, texture) {
  const [side, first] = [24, -12];
  const tiles = Array.from({ length: side * side }, (_, at) => [first + (at % side), first + Math.floor(at / side)]);
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [0, 0] },
    groundRanks: 1,
  });
  world.setHeights({ origin: [first, first], width: side, height: side, values: tiles.map(([x, y]) => -6 * (x + y)) });
  tiles.forEach((tile, at) => world.put({ id: at + 1, tile, anchor: 'ground', texture }));
  return world;
}

/** Points where `pick` and the semantic plane disagree, and ground found. */
function picks(renderer) {
  const { width, height, semanticIds } = renderer.renderReference();
  const result = { wrong: 0, objects: 0, ground: 0 };
  for (let y = 0; y < height; y += 5) {
    for (let x = y % 7; x < width; x += 7) {
      const { object, ground } = renderer.pick(x + 0.5, y);
      result.wrong += (object ?? 0) === semanticIds[y * width + x] ? 0 : 1;
      result.objects += object === undefined ? 0 : 1;
      result.ground += ground === undefined ? 0 : 1;
    }
  }
  return result;
}

/** Lists the sizes of the light textures (RGBA16UI arrays) WebGL2 makes from now on. */
function watchLightTextures() {
  const sizes = [];
  const context = WebGL2RenderingContext.prototype;
  for (const name of ['texStorage2D', 'texStorage3D']) {
    const original = context[name];
    context[name] = function storage(target, mips, format, ...size) {
      if (format === context.RGBA16UI) {
        sizes.push(size);
      }
      return original.call(this, target, mips, format, ...size);
    };
  }
  return sizes;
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
  const touching = isoWorld(renderer, textures);
  addContacts(touching);
  renderer.submitWorld(touching, { clockMillis: 250 });
  const contact = await comparison(renderer);
  const wet = isoWorld(renderer, textures);
  addWater(wet);
  renderer.submitWorld(wet, { clockMillis: 250 });
  const water = await comparison(renderer);
  // A walk on whole pixels, for which quads are kept, against worlds built anew.
  const walk = { kept: [], anew: [], frames: undefined };
  const walked = isoWorld(renderer, textures);
  addWater(walked);
  for (const [step, zoom] of [1, 1, 1, 1.5, 1.5].entries()) {
    const camera = walked.onWholePixels({ center: [3 + step * 0.13, 3.02], zoom });
    const clock = { clockMillis: 250 + step * 100 };
    renderer.submitWorld(walked.setCamera(camera), clock);
    walk.frames = await comparison(renderer);
    walk.kept.push(walk.frames.digests);
    const anew = isoWorld(renderer, textures);
    addWater(anew);
    renderer.submitWorld(anew.setCamera(camera), clock);
    walk.anew.push(await planeDigests(renderer.renderReference()));
  }
  renderer.submitWorld(world, { clockMillis: 700 });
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
  // Figures behind the houses, with and without bloom around them.
  const crossed = levelsWorld(renderer, textures);
  addShowThrough(crossed);
  renderer.submitWorld(crossed);
  const through = await comparison(renderer);
  renderer.render();
  through.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  // The same figures as lines, by day and lit.
  const outlined = levelsWorld(renderer, textures);
  addHiddenLines(outlined);
  const lines = [];
  for (const lighting of [null, { ambient: [0.6, 0.6, 0.8] }]) {
    outlined.setLighting(lighting);
    renderer.submitWorld(outlined);
    const frame = await comparison(renderer);
    renderer.render();
    frame.presentedDifference = colourDifference(
      canvasPixels(canvas),
      renderer.renderReference().rgba,
    );
    lines.push(frame);
  }
  addBloom(crossed);
  crossed.setLighting({ ambient: [0.6, 0.6, 0.8] });
  renderer.submitWorld(crossed);
  const litThrough = await comparison(renderer);
  renderer.render();
  litThrough.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  crossed.update(1, { showThrough: 0.5 });
  const groundThrough = await codeOf(() => renderer.submitWorld(crossed));
  stacked.setLevel(1, null);
  const orphaned = await codeOf(() => renderer.submitWorld(stacked));

  // Pictures placed by pivots, then with one of them taken away again.
  renderer.resize(256, 192);
  const placed = isoWorld(renderer, textures);
  addPivots(placed, textures);
  renderer.submitWorld(placed, { clockMillis: 250 });
  const pivots = await comparison(renderer);
  pivots.picks = picks(renderer);
  // Without bent ground, every pixel matches.
  placed.setStretch({ enabled: false });
  renderer.submitWorld(placed, { clockMillis: 250 });
  const flatPivots = await comparison(renderer);
  renderer.render();
  flatPivots.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  placed.setStretch({});
  placed.update(37, { pivot: undefined });
  renderer.submitWorld(placed, { clockMillis: 250 });
  pivots.takenAway = await planeDigests(renderer.renderReference());
  const anew = isoWorld(renderer, textures);
  addPivots(anew, textures);
  const { pivot: _, ...unplaced } = anew.get(37);
  anew.put(unplaced);
  renderer.submitWorld(anew, { clockMillis: 250 });
  pivots.anew = await planeDigests(renderer.renderReference());
  // Ground that had one does not take it into a world seen from above.
  placed.setProjection({ kind: 'top-down', tileSize: 24 });
  const stretchedPivot = await codeOf(() => renderer.submitWorld(placed));

  // Light, then without its lights, then none.
  const garden = litWorld(renderer, textures);
  renderer.submitWorld(garden, { clockMillis: 700 });
  const lit = await comparison(renderer);
  renderer.render();
  lit.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  lightStoreys(garden);
  renderer.submitWorld(garden, { clockMillis: 700 });
  const storeys = await comparison(renderer);
  garden.setLighting({ ambient: [0.3, 0.32, 0.45] }).setWalls(1, null);
  garden.setLight(1, null).setLight(3, null).setWalls(0, null).setAmbient(0, null);
  garden.setLight(2, { position: [4.5, 4.5], radius: 6, color: [1, 1, 1] });
  renderer.submitWorld(garden, { clockMillis: 700 });
  const relit = await comparison(renderer);
  // Light fields of 48 × 48 samples and 6, 8 and 12 layers. As textures of
  // just that size, wgpu makes the first and last cube maps on WebGL2, and
  // the shader reads no light from those.
  const towers = [];
  const lightTextures = watchLightTextures();
  for (const count of [3, 4, 6]) {
    const tower = litWorld(renderer, textures);
    addLevels(tower, textures, count);
    renderer.submitWorld(tower, { clockMillis: 700 });
    towers.push(await comparison(renderer));
    // Another field of the same size goes into the same texture.
    tower.setLighting({ ambient: [0.6, 0.5, 0.4] });
    renderer.submitWorld(tower, { clockMillis: 700 });
    towers.push(await comparison(renderer));
  }
  const day = litWorld(renderer, textures);
  lightFromSky(day);
  renderer.submitWorld(day, { clockMillis: 700 });
  const sky = await comparison(renderer);
  day.setSky(null);
  renderer.submitWorld(day, { clockMillis: 700 });
  const skyless = await comparison(renderer);
  renderer.submitWorld(garden, { clockMillis: 700 });
  garden.setLighting(null);
  renderer.submitWorld(garden, { clockMillis: 700 });
  const unlit = await comparison(renderer);
  garden.setLighting({}).setLight(2, { position: [4, 4], radius: 40, color: [1, 1, 1] });
  const tooWide = await codeOf(() => renderer.submitWorld(garden));

  // An odd size leaves blocks of pixels that are only partly in the picture.
  renderer.resize(255, 190);
  const shining = litWorld(renderer, textures);
  addBloom(shining);
  renderer.submitWorld(shining, { clockMillis: 700 });
  const bloom = await comparison(renderer);
  renderer.render();
  bloom.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  shining.setBloom(null);
  renderer.submitWorld(shining, { clockMillis: 700 });
  const dull = await comparison(renderer);
  addWater(shining, 81);
  renderer.submitWorld(shining, { clockMillis: 700 });
  const lake = await comparison(renderer);
  shining.setBloom({ radius: 129 });
  const badBloom = await codeOf(() => renderer.submitWorld(shining));
  shining.setBloom({ threshold: 0.4, strength: 0.9, radius: 21 });
  shining.setGrade({ tint: [1.2, 1, 0.8], contrast: 1.3, saturation: 1.4 });
  renderer.submitWorld(shining, { clockMillis: 700 });
  const warm = await comparison(renderer);
  shining.setGrade({ contrast: 2.1 });
  const badGrade = await codeOf(() => renderer.submitWorld(shining));
  renderer.resize(256, 192);
  const cold = litWorld(renderer, textures);
  addGrade(cold);
  renderer.submitWorld(cold, { clockMillis: 700 });
  const grade = await comparison(renderer);
  renderer.render();
  grade.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  const misty = litWorld(renderer, textures);
  addRoundFog(misty);
  renderer.submitWorld(misty, { clockMillis: 700 });
  const fogged = await comparison(renderer);
  misty.setRoundFog(null);
  renderer.submitWorld(misty, { clockMillis: 700 });
  const fogless = await comparison(renderer);
  misty.setRoundFog({ center: [4.75, 4], clear: 3, reach: 3 });
  const badFog = await codeOf(() => renderer.submitWorld(misty));
  // A room with walls and a roof made of faces.
  const housed = litWorld(renderer, textures);
  addFaces(housed, textures);
  renderer.submitWorld(housed, { clockMillis: 700 });
  const faced = await comparison(renderer);
  renderer.render();
  faced.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  housed.update(200, { anchor: 'ground' });
  const groundFaces = await codeOf(() => renderer.submitWorld(housed));

  // The same room described as shapes.
  const built = litWorld(renderer, textures);
  addShapes(built, textures);
  renderer.submitWorld(built, { clockMillis: 700 });
  const shaped = await comparison(renderer);
  renderer.render();
  shaped.presentedDifference = colourDifference(
    canvasPixels(canvas),
    renderer.renderReference().rgba,
  );
  // Its walls without the light from behind them.
  built.setLighting({ ambient: [0.3, 0.32, 0.45], facing: true });
  renderer.submitWorld(built, { clockMillis: 700 });
  const facing = await comparison(renderer);
  const wide = { kind: 'eave', side: 'south', over: 2, material: { texture: textures.get(106), rise: 1 } };
  built.update(201, { shapes: [wide] });
  const badShape = await codeOf(() => renderer.submitWorld(built));
  renderer.resize(255, 190);

  // The interface draws over a scene's bloom.
  const glare = renderer.scene({
    clearColor: [0, 0, 0, 1],
    bloom: { threshold: 0.2, strength: 2, radius: 12 },
    grade: { saturation: 0.5 },
  });
  const lamp = { texture: textures.get(104), y: 90, width: 40, height: 40 };
  glare.sprite({ ...lamp, id: 7, x: 100 });
  glare.sprite({ ...lamp, id: 8, x: 130, layer: 'interface', pickable: false });
  renderer.submit(glare);
  const covered = await comparison(renderer);

  // All five numbers of a scene's grade count, each in its own place.
  renderer.submit(
    renderer.scene({
      clearColor: [200 / 255, 100 / 255, 50 / 255, 1],
      grade: { tint: [0.5, 1, 1.5], contrast: 0.8, saturation: 0.5 },
    }),
  );
  const mood = [...(await renderer.readFrame()).rgba.subarray(0, 4)];

  const smooth = await smoothEdges(renderer, canvas, textures, backend);

  renderer.resize(288, 224);
  renderer.submitWorld(surfacesWorld(renderer, textures));
  const surfaces = await comparison(renderer);
  const picking = { surfaces: picks(renderer) };
  // Beside the pillar on the road's top at (2, 4), and tile (5, 7) beside it.
  picking.road = renderer.pick(132, 112 - 48);
  picking.below = renderer.pick(144 - 12, 112 + 66);

  const pictures = await groundPictures(renderer, textures);
  renderer.resize(288, 224);

  const burning = effectsWorld(renderer, textures);
  const at = async (clockMillis) => {
    renderer.submitWorld(burning, { clockMillis });
    return comparison(renderer);
  };
  const effects = await at(5_000);
  effects.presented = renderer.render();
  effects.presentedDifference = colourDifference(canvasPixels(canvas), renderer.renderReference().rgba);
  effects.later = (await at(5_100)).digests.rgba8;
  effects.again = (await at(5_000)).digests.rgba8;
  burning.setEffectStyle({ amount: 0.3 });
  effects.fewer = (await at(5_000)).digests.rgba8;
  burning.setEffectStyle({ still: true });
  effects.still = [(await at(5_000)).digests.rgba8, (await at(5_100)).digests.rgba8];
  // A place that no effect may have is refused with all that came with it.
  burning.setEffect(1, null).setEffect(2, { effect: renderer.effect(FIRE), position: [1, 1], level: 7 });
  effects.refused = await codeOf(() => renderer.submitWorld(burning, { clockMillis: 5_000 }));
  effects.kept = (await at(5_000)).digests.rgba8;
  for (let id = 1; id <= 5; id += 1) {
    burning.setEffect(id, null);
  }
  effects.none = (await at(5_000)).digests;

  // Art from a sheet, taken from the renderer's own textures.
  const pillar = textures.get(103);
  const leaf = {
    format: 'tilewright.effect/1',
    still: 0,
    emitters: [
      {
        births: { burst: 6 },
        life: [900, 900],
        from: { ring: 1 },
        shape: { art: 'leaf', frames: 2 },
        size: [[0, 16]],
        color: [[0, '#ffffffff']],
      },
    ],
  };
  const half = (y) => ({ x: 0, y, width: 16, height: 20 });
  const leaves = renderer.effect(leaf, { leaf: { texture: pillar, frames: [half(0), half(20)] } });
  effects.length = [leaves.lengthMillis, leaves.longestLifeMillis, renderer.effect(FIRE).lengthMillis];
  burning.setEffectStyle({}).setEffect(9, { effect: leaves, position: [4.5, 6.5], rank: 3, startMillis: 5_000 });
  const art = await at(5_100);
  effects.badArt = await codeOf(() => renderer.effect(leaf, { leaf: { texture: pillar } }));
  effects.gone = await codeOf(() =>
    renderer.effect(leaf, { leaf: { texture: { ...pillar, id: 999 }, frames: [half(0), half(20)] } }),
  );

  const moving = movingEffectsWorld(renderer, textures);
  effects.moving = (await comparison(renderer)).digests;
  // One that is told to end burns out, and is then gone by itself.
  moving.endEffect(1, 5_000).endEffect(2, 5_000);
  renderer.submitWorld(moving, { clockMillis: 5_500 });
  const ending = (await comparison(renderer)).digests.rgba8;
  renderer.submitWorld(moving, { clockMillis: 7_000 });
  const ended = (await comparison(renderer)).digests.rgba8;
  // Nothing is left to move, or to come back with an earlier clock.
  moving.moveEffect(1, { position: [2, 2] });
  renderer.submitWorld(moving, { clockMillis: 5_500 });
  effects.ends = [ending, ended, (await comparison(renderer)).digests.rgba8];

  renderer.resize(256, 192);
  renderer.submitWorld(storeyCutWorld(renderer, textures));
  const cut = await comparison(renderer);
  picking.cut = picks(renderer);

  renderer.resize(224, 192);
  const joined = [];
  const slopes = hillside(renderer, textures.get(101));
  for (const linkedCorners of [false, true]) {
    slopes.setStretch({ rule: 'max', cliffThreshold: 8, linkedCorners });
    renderer.submitWorld(slopes);
    const { semanticIds } = renderer.renderReference();
    const cracks = semanticIds.filter((id) => id === 0).length;
    joined.push({ ...(await comparison(renderer)), cracks });
  }
  renderer.submitWorld(terrainWorld(renderer, textures));
  const terrain = await comparison(renderer);

  picking.terrain = picks(renderer);
  // Tile (3, 3) is 54 high, 6 px behind the view's centre at (112, 96).
  picking.hill = renderer.pick(112, 96 - 54);
  picking.outside = [renderer.pick(-1, 5), renderer.pick(5, 192), renderer.pick(0, 0)];
  picking.invalid = await codeOf(() => renderer.pick(Number.NaN, 0));
  const plain = renderer.scene({ clearColor: [0, 0, 0, 1] });
  plain.sprite({ id: 7, texture: textures.get(105), x: 10, y: 10, width: 20, height: 20 });
  renderer.submit(plain);
  picking.scene = renderer.pick(20, 20);

  renderer.resize(96, 64);
  picking.resized = await codeOf(() => renderer.pick(1, 1));
  renderer.resize(224, 192);

  const spare = await TilewrightRenderer.create(new OffscreenCanvas(8, 8), { backend });
  const otherRenderer = await codeOf(() => spare.submitWorld(world));
  spare.destroy();
  const pending = renderer.readFrame();
  const busy = await codeOf(() => renderer.submitWorld(world));
  const busyPick = await codeOf(() => renderer.pick(1, 1));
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
    await codeOf(() => renderer.pick(-1, 1)),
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
    through,
    litThrough,
    lines,
    groundThrough,
    faced,
    groundFaces,
    shaped,
    facing,
    badShape,
    smooth,
    terrain,
    joined,
    surfaces,
    pictures,
    effects,
    art,
    cut,
    lit,
    storeys,
    sky,
    skyless,
    contact,
    pivots,
    flatPivots,
    stretchedPivot,
    water,
    walk,
    lake,
    bloom,
    dull,
    badBloom,
    grade,
    warm,
    badGrade,
    fogged,
    fogless,
    badFog,
    covered,
    mood,
    relit,
    towers,
    lightTextures: lightTextures.slice(0, 3),
    unlit,
    tooWide,
    picking,
    busyPick,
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
