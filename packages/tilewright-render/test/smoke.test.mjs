// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Headless Chromium smoke tests: the corpus atlas scene, built with the
// TypeScript API, and world views kept in the renderer, rendered with WebGPU
// and with WebGL2, against the CPU reference; the page helpers; lost WebGL2
// contexts; land under cover; traps; the poses of models; solid worlds; and cover. Both backends are required:
// set TILEWRIGHT_REQUIRE_WEBGPU=0 to skip, rather than fail, WebGPU where the
// browser offers no adapter. The last four need a full bundle built with
// TILEWRIGHT_WEB_TEST_HOOKS=1, as tools/validate-web.sh builds it; with that
// variable set they fail rather than skip without the hooks.

import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { after, before, test } from 'node:test';
import { launch } from './browser.mjs';
import { serve } from './server.mjs';

const manifest = JSON.parse(
  await readFile(new URL('../../../corpus/manifest.json', import.meta.url), 'utf8'),
);
const corpusCase = (name) => manifest.cases.find((entry) => entry.name === name);
const corpus = corpusCase('atlas-layered-characters');
// A hung page fails its test with a diagnostic instead of stalling CI.
const TIMEOUT = { timeout: 120_000 };

let browser;
let site;

before(async () => {
  site = await serve();
  browser = await launch();
});

after(async () => {
  await browser?.close();
  site?.server.close();
});

/** Loads a test page and returns the result it publishes on `window`. */
async function visit(path, name) {
  const page = await browser.newPage();
  const messages = [];
  page.on('console', (message) => messages.push(`${message.type()}: ${message.text()}`));
  page.on('pageerror', (error) => messages.push(`pageerror: ${error.message}`));
  try {
    await page.goto(`${site.base}/test/${path}`);
    const result = await page.evaluate((key) => window[key], name);
    return { result, messages };
  } finally {
    await page.close();
  }
}

const smoke = (backend) => visit(`smoke.html?backend=${backend}`, 'smokeResult');

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} renders the atlas scene like the CPU reference`, TIMEOUT, async (context) => {
    const { result, messages } = await smoke(backend);
    if (result.unavailable) {
      if (backend === 'webgpu' && process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0') {
        context.skip(`no WebGPU adapter: ${result.error}`);
        return;
      }
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    context.diagnostic(
      `backend=${result.backend} bundle=${result.bundle} adapter=${JSON.stringify(result.adapter)}`,
    );
    assert.equal(result.backend, backend);
    assert.equal(result.bundle, backend === 'webgpu' ? 'webgpu' : 'full');
    // The TypeScript-built scene is the corpus scene: the reference renders
    // it to the manifest's exact digests.
    assert.deepEqual(result.referenceDigests, corpus.digests);
    assert.ok(result.rgbaDifference <= corpus.maximum_rgba_channel_difference, `RGBA differs by ${result.rgbaDifference}`);
    assert.ok(result.semanticEqual, 'semantic plane differs');
    assert.ok(result.depthEqual, 'depth plane differs');
    assert.ok(result.coverageEqual, 'coverage plane differs');
    assert.ok(result.pickedObjects > 20);
    assert.equal(result.presented, true);
    assert.ok(result.presentedDifference <= 1, `canvas differs by ${result.presentedDifference}`);
    assert.equal(result.metrics.resourceRequests, 0);
    // The metrics describe the present after the readback.
    assert.equal(result.metrics.readbackBytes, 0);
    assert.equal(typeof result.metrics.targetAllocationBytes, 'number');
    assert.equal(result.metrics.vertexCount, corpus.performance.vertex_count);
    assert.equal(result.unknownTexture, 'unknown-texture');
    assert.equal(result.frameOutside, 'resource');
    assert.equal(result.failedRender, 'resource');
    assert.ok(result.failedDifference <= 1, `a failed render changed the canvas by ${result.failedDifference}`);
    assert.deepEqual(result.direct, {
      presented: true,
      canvas: [56, 32],
      reconfigurations: 1,
      presentedDifference: result.direct.presentedDifference,
    });
    assert.ok(result.direct.presentedDifference <= 1, `canvas differs by ${result.direct.presentedDifference}`);
    // Canvases are opaque on both backends, whatever the clear alpha.
    assert.equal(result.transparent.minimumAlpha, 255);
    assert.ok(result.transparent.difference <= 1, `canvas differs by ${result.transparent.difference}`);
    assert.equal(result.invalidScene, 'invalid-scene');
    assert.equal(result.conflict, 'invalid-texture');
    assert.equal(result.stale, 'unknown-texture');
    assert.deepEqual(result.busyCodes, ['busy', 'busy', 'busy']);
    assert.deepEqual(result.finishBusy, ['busy', 'busy', 'busy']);
    assert.equal(result.finished, 'none');
    assert.deepEqual(result.destroyedCodes, [
      'destroyed',
      'destroyed',
      'destroyed',
      'destroyed',
      'destroyed',
    ]);
    assert.equal(result.wrongSize, 'invalid-target');
    assert.equal(result.forgedRecords, 'invalid-scene');
    // The failed submits left the scene with a frame outside its texture.
    assert.equal(result.keptScene, 'resource');
    assert.equal(result.forgedClear, 'invalid-argument');
    assert.deepEqual(result.removed, [false, true, false]);
    assert.deepEqual(result.oversized, [
      'limit-exceeded',
      'limit-exceeded',
      'limit-exceeded',
      'invalid-texture',
    ]);
    assert.deepEqual(result.resized.canvas, [56, 32]);
    assert.equal(result.resized.presented, true);
    assert.ok(result.resized.rgbaDifference <= 1);
    assert.ok(result.resized.semanticEqual);
    assert.ok(result.resized.presentedDifference <= 1);
  });
}

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} draws a kept world like the CPU reference`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`world.html?backend=${backend}`, 'worldResult');
    if (
      result.unavailable &&
      backend === 'webgpu' &&
      process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0'
    ) {
      context.skip(`no WebGPU adapter: ${result.error}`);
      return;
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    const { iso, flat, changed, resized, levels, open, terrain, surfaces, pictures, cut } = result;
    const { effects, art } = result;
    const { lit, storeys, sky, skyless, contact, water, lake, relit, unlit } = result;
    const { bloom, dull, covered, badBloom } = result;
    const { grade, warm, badGrade, mood, fogged, fogless, badFog } = result;
    const { through, litThrough, groundThrough, lines } = result;
    const { pivots, flatPivots, stretchedPivot } = result;
    const { faced, groundFaces, shaped, facing, badShape } = result;
    // Worlds built in TypeScript are the corpus worlds: the reference
    // renders them to the manifest's exact digests.
    assert.deepEqual(iso.digests, corpusCase('world-iso-terrain').digests);
    assert.deepEqual(resized.digests, corpusCase('world-top-down').digests);
    assert.deepEqual(levels.digests, corpusCase('world-levels').digests);
    assert.deepEqual(through.digests, corpusCase('world-show-through').digests);
    assert.ok(through.rgbaDifference <= 1, `RGBA differs by ${through.rgbaDifference}`);
    assert.ok(through.presentedDifference <= 1, `canvas differs by ${through.presentedDifference}`);
    assert.ok(litThrough.rgbaDifference <= 2, `RGBA differs by ${litThrough.rgbaDifference}`);
    assert.ok(litThrough.presentedDifference <= 2, `canvas differs by ${litThrough.presentedDifference}`);
    assert.notDeepEqual(litThrough.digests.rgba8, through.digests.rgba8);
    assert.equal(groundThrough, 'invalid-world');
    assert.deepEqual(lines[0].digests, corpusCase('world-hidden-line').digests);
    assert.notDeepEqual(lines[1].digests.rgba8, lines[0].digests.rgba8);
    for (const line of lines) {
      assert.ok(line.rgbaDifference <= 1, `RGBA differs by ${line.rgbaDifference}`);
      assert.ok(line.presentedDifference <= 1, `canvas differs by ${line.presentedDifference}`);
      assert.ok(line.semanticEqual && line.depthEqual && line.coverageEqual);
    }
    assert.deepEqual(terrain.digests, corpusCase('world-terrain').digests);
    // Linking corners reaches the compiler, and closes the cracks of a hillside.
    for (const { semanticEqual, depthEqual, coverageEqual } of result.joined) {
      assert.ok(semanticEqual && depthEqual && coverageEqual);
    }
    const [apart, linked] = result.joined.map(({ cracks }) => cracks);
    assert.ok(apart > 0 && linked === 0, `${apart} pixels open without links, ${linked} with them`);
    assert.deepEqual(surfaces.digests, corpusCase('world-surfaces').digests);
    // So is ground that shows parts of larger pictures.
    assert.deepEqual(pictures.digests, corpusCase('world-ground-pictures').digests);
    const { flat: flatPictures } = pictures;
    assert.ok(flatPictures.rgbaDifference <= 1, `RGBA differs by ${flatPictures.rgbaDifference}`);
    assert.ok(flatPictures.semanticEqual && flatPictures.depthEqual && flatPictures.coverageEqual);
    // What lies on them is the reference's, and takes no notice of their tint.
    const { covered: snowed } = pictures;
    assert.ok(snowed.rgbaDifference <= 1, `RGBA differs by ${snowed.rgbaDifference}`);
    assert.ok(snowed.semanticEqual && snowed.depthEqual && snowed.coverageEqual);
    assert.ok(snowed.lies > 5_000 && snowed.closes > snowed.lies, `${snowed.lies}, ${snowed.closes}`);
    assert.equal(snowed.tinted, 0, `${snowed.tinted} of ${snowed.closes}`);
    assert.equal(pictures.picks.wrong, 0);
    assert.ok(pictures.picks.ground > 100);
    assert.notEqual(pictures.changed.digests.rgba8, pictures.digests.rgba8);
    assert.equal(pictures.changed.digests.semantic_u32le, pictures.digests.semantic_u32le);
    assert.deepEqual(pictures.refused, ['invalid-world', 'invalid-world', 'invalid-world']);
    assert.deepEqual(pictures.kept, pictures.changed.digests);
    // The same particles as in native code, to the bit.
    assert.deepEqual(effects.digests, corpusCase('world-effects').digests);
    assert.equal(effects.presented, true);
    for (const name of ['later', 'fewer']) {
      assert.notEqual(effects[name], effects.digests.rgba8, name);
    }
    assert.equal(effects.again, effects.digests.rgba8);
    assert.equal(effects.still[0], effects.still[1]);
    assert.notEqual(effects.still[0], effects.digests.rgba8);
    assert.equal(effects.refused, 'invalid-world');
    assert.equal(effects.kept, effects.still[0]);
    assert.deepEqual(effects.none, surfaces.digests);
    assert.deepEqual(effects.moving, corpusCase('world-moving-effects').digests);
    assert.notEqual(effects.ends[0], surfaces.digests.rgba8);
    assert.deepEqual(effects.ends.slice(1), [surfaces.digests.rgba8, surfaces.digests.rgba8]);
    assert.deepEqual(effects.length, [900, 900, undefined]);
    assert.equal(effects.badArt, 'invalid-argument');
    assert.equal(effects.gone, 'unknown-texture');
    assert.notDeepEqual(art.digests.rgba8, surfaces.digests.rgba8);
    assert.deepEqual(cut.digests, corpusCase('world-storey-cut').digests);
    assert.deepEqual(lit.digests, corpusCase('world-light').digests);
    assert.deepEqual(storeys.digests, corpusCase('world-light-storeys').digests);
    assert.deepEqual(sky.digests, corpusCase('world-light-sky').digests);
    assert.notDeepEqual(skyless.digests.rgba8, sky.digests.rgba8);
    assert.deepEqual(contact.digests, corpusCase('world-contact').digests);
    assert.deepEqual(pivots.digests, corpusCase('world-pivot').digests);
    // Two shifted pixels match none near them: at (115, 49) narrow ground hides
    // the texel in the reference, and at (194, 82) a contact shadow shades the
    // texel by another amount. The same world on flat ground matches in every
    // pixel.
    context.diagnostic(
      `pivots: ${pivots.shifted} pixels take a neighbouring texel, ${pivots.unmatched} match none near them`,
    );
    assert.ok(pivots.unmatched <= 2, `${pivots.unmatched} pixels match nothing near them`);
    assert.ok(pivots.semanticEqual && pivots.depthEqual && pivots.coverageEqual);
    assert.ok(pivots.shifted < 256 * 192 * 0.03, `${pivots.shifted} pixels shift`);
    assert.ok(flatPivots.rgbaDifference <= 1, `RGBA differs by ${flatPivots.rgbaDifference}`);
    assert.ok(
      flatPivots.presentedDifference <= 1,
      `canvas differs by ${flatPivots.presentedDifference}`,
    );
    assert.equal(pivots.picks.wrong, 0);
    assert.notDeepEqual(pivots.takenAway, pivots.digests);
    assert.deepEqual(pivots.takenAway, pivots.anew);
    assert.equal(stretchedPivot, 'invalid-world');
    assert.deepEqual(water.digests, corpusCase('world-water').digests);
    // Kept quads show what a world built anew does, and what the reference draws.
    assert.deepEqual(result.walk.kept, result.walk.anew);
    assert.equal(new Set(result.walk.kept.map(({ rgba8 }) => rgba8)).size, 5);
    assert.ok(result.walk.frames.semanticEqual && result.walk.frames.depthEqual);
    assert.notDeepEqual(lake.digests.rgba8, dull.digests.rgba8);
    assert.ok(lake.rgbaDifference <= 1, `RGBA differs by ${lake.rgbaDifference}`);
    assert.deepEqual(bloom.digests, corpusCase('world-bloom').digests);
    assert.ok(bloom.presentedDifference <= 1, `canvas differs by ${bloom.presentedDifference}`);
    assert.notDeepEqual(dull.digests.rgba8, bloom.digests.rgba8);
    assert.ok(bloom.rgbaDifference <= 1, `RGBA differs by ${bloom.rgbaDifference}`);
    assert.ok(covered.rgbaDifference <= 2, `RGBA differs by ${covered.rgbaDifference}`);
    assert.equal(badBloom, 'invalid-world');
    assert.deepEqual(grade.digests, corpusCase('world-grade').digests);
    assert.ok(grade.rgbaDifference <= 1, `RGBA differs by ${grade.rgbaDifference}`);
    // This grade makes a step of difference in the picture up to 3.
    assert.ok(warm.rgbaDifference <= 4, `RGBA differs by ${warm.rgbaDifference}`);
    assert.notDeepEqual(warm.digests.rgba8, bloom.digests.rgba8);
    assert.ok(warm.semanticEqual && warm.depthEqual && warm.coverageEqual);
    assert.ok(grade.presentedDifference <= 1, `canvas differs by ${grade.presentedDifference}`);
    assert.equal(badGrade, 'invalid-world');
    assert.deepEqual(fogged.digests, corpusCase('world-round-fog').digests);
    assert.ok(fogged.rgbaDifference <= 1, `RGBA differs by ${fogged.rgbaDifference}`);
    assert.equal(fogless.digests.rgba8, lit.digests.rgba8);
    assert.equal(badFog, 'invalid-world');
    assert.deepEqual(faced.digests, corpusCase('world-faces').digests);
    assert.ok(faced.rgbaDifference <= 1, `RGBA differs by ${faced.rgbaDifference}`);
    assert.ok(faced.presentedDifference <= 1, `canvas differs by ${faced.presentedDifference}`);
    assert.equal(groundFaces, 'invalid-world');
    assert.deepEqual(shaped.digests, corpusCase('world-shapes').digests);
    assert.ok(shaped.rgbaDifference <= 1, `RGBA differs by ${shaped.rgbaDifference}`);
    assert.ok(shaped.presentedDifference <= 1, `canvas differs by ${shaped.presentedDifference}`);
    assert.equal(badShape, 'invalid-world');
    assert.deepEqual(facing.digests, corpusCase('world-facing').digests);
    assert.ok(facing.rgbaDifference <= 1, `RGBA differs by ${facing.rgbaDifference}`);
    const { frames, picks, ...smooth } = result.smooth;
    assert.deepEqual(smooth, {
      atFirst: false,
      option: true,
      invalid: 'invalid-argument',
      invalidOption: 'invalid-argument',
      on: true,
      stays: true,
      changed: true,
      off: false,
      restored: true,
    });
    assert.equal(picks.wrong, 0);
    assert.ok(picks.objects > 100);
    // SwiftShader works out light and art beyond a face's edge less closely
    // than a card: measured, 6 to 12 pixels of 49,152 are up to 22 off.
    for (const [name, frame] of Object.entries(frames)) {
      const [most, pixels] = ['show-through', 'hidden line'].includes(name) ? [1, 0] : [22, 12];
      const { rgbaDifference, presentedDifference, shifted } = frame;
      assert.ok(shifted <= pixels, `smooth ${name}: ${shifted} pixels differ`);
      assert.ok(rgbaDifference <= most, `smooth ${name}: RGBA differs by ${rgbaDifference}`);
      assert.ok(presentedDifference <= most, `smooth ${name}: canvas by ${presentedDifference}`);
      assert.ok(frame.semanticEqual && frame.depthEqual && frame.coverageEqual, `smooth ${name}`);
    }
    // The grey of (200, 100, 50) is 124.2. Half as colourful, that is
    // (162.1, 112.1, 87.1); with less contrast, (155.2, 115.2, 95.2).
    assert.deepEqual(mood, [78, 115, 143, 255]);
    assert.ok(lit.rgbaDifference <= 1, `RGBA differs by ${lit.rgbaDifference}`);
    assert.ok(lit.presentedDifference <= 1, `canvas differs by ${lit.presentedDifference}`);
    for (const [index, tower] of result.towers.entries()) {
      const name = `light on ${[3, 3, 4, 4, 6, 6][index]} levels`;
      assert.ok(tower.rgbaDifference <= 1, `${name}: RGBA differs by ${tower.rgbaDifference}`);
      assert.ok(tower.semanticEqual && tower.depthEqual && tower.coverageEqual, name);
    }
    for (const index of [0, 2, 4]) {
      const [first, second] = result.towers.slice(index);
      assert.notDeepEqual(second.digests.rgba8, first.digests.rgba8);
    }
    if (backend === 'webgl2') {
      // The textures are square, and a spare layer keeps one from being a cube map.
      assert.deepEqual(result.lightTextures, [[80, 80, 7], [80, 80, 10], [80, 80, 14]]);
    }
    assert.notDeepEqual(relit.digests.rgba8, lit.digests.rgba8);
    assert.notDeepEqual(unlit.digests.rgba8, relit.digests.rgba8);
    assert.equal(result.tooWide, 'invalid-world');
    for (const [name, frame] of Object.entries({
      iso,
      flat,
      changed,
      resized,
      levels,
      open,
      through,
      litThrough,
      terrain,
      lit,
      storeys,
      sky,
      skyless,
      bloom,
      lake,
      dull,
      covered,
      grade,
      fogged,
      faced,
      shaped,
      relit,
      unlit,
      flatPivots,
    })) {
      const { shifted, unmatched } = frame;
      context.diagnostic(`${name}: ${shifted} pixels take a neighbouring texel`);
      assert.equal(unmatched, 0, `${name}: ${unmatched} pixels match nothing near them`);
      assert.ok(frame.semanticEqual, `${name}: semantic plane differs`);
      assert.ok(frame.depthEqual, `${name}: depth plane differs`);
      assert.ok(frame.coverageEqual, `${name}: coverage plane differs`);
    }
    // Shadows and slope light change across this road, so a neighbouring texel
    // can come out in a colour of its own.
    for (const [name, road] of Object.entries({ surfaces, pictures, changedPictures: pictures.changed, effects, art })) {
      assert.ok(road.semanticEqual && road.depthEqual && road.coverageEqual, name);
      context.diagnostic(`${name}: ${road.unmatched} of ${road.shifted} pixels match nothing near them`);
      assert.ok(road.unmatched <= 32, `${name}: ${road.unmatched} pixels`);
    }
    // Only bent ground may shift by a texel, and only where a sample lies
    // almost on a texel's edge.
    assert.ok(iso.shifted < 192 * 128 * 0.03 && changed.shifted < 192 * 128 * 0.03);
    assert.ok(flat.rgbaDifference <= 1, `RGBA differs by ${flat.rgbaDifference}`);
    assert.ok(resized.rgbaDifference <= 1, `RGBA differs by ${resized.rgbaDifference}`);
    assert.ok(levels.rgbaDifference <= 1, `RGBA differs by ${levels.rgbaDifference}`);
    assert.ok(open.rgbaDifference <= 1, `RGBA differs by ${open.rgbaDifference}`);
    assert.notDeepEqual(open.digests, levels.digests);
    assert.equal(result.orphaned, 'invalid-world');
    assert.ok(flat.presentedDifference <= 1, `canvas differs by ${flat.presentedDifference}`);
    assert.equal(iso.sizeBefore, 40);
    assert.equal(iso.presented, true);
    assert.equal(iso.screenChanged, true);
    assert.equal(changed.size, 40);
    assert.deepEqual(changed.moved, [2, 5]);
    assert.notDeepEqual(changed.digests, iso.digests);
    assert.deepEqual(changed.digests, changed.rebuiltDigests);
    assert.deepEqual(
      result.refused.map(({ code }) => code),
      ['unknown-texture', 'invalid-world', 'invalid-world', 'invalid-world'],
    );
    for (const { kept, size, moved } of result.refused) {
      assert.deepEqual({ kept, size, moved }, { kept: changed.digests, size: 40, moved: [2, 5] });
    }
    assert.deepEqual(result.afterRefusals, changed.digests);
    assert.deepEqual(result.cleared, { size: 0, picked: false });
    assert.equal(result.otherRenderer, 'invalid-argument');
    assert.equal(result.busy, 'busy');
    assert.deepEqual(result.keptWhileBusy, [4, 4]);
    assert.equal(result.afterBusy, 'none');
    assert.deepEqual(result.destroyed, ['destroyed', 'destroyed', 'destroyed']);
    const { picking } = result;
    assert.equal(picking.terrain.wrong, 0);
    assert.ok(picking.terrain.objects > 300 && picking.terrain.ground > 300);
    assert.deepEqual(picking.hill, { object: 100, ground: { object: 25, tile: [3, 3], level: 0, surface: 0 } });
    assert.equal(picking.surfaces.wrong, 0);
    assert.equal(picking.cut.wrong, 0);
    assert.deepEqual(picking.road.ground, { object: 109, tile: [2, 4], level: 0, surface: 1 });
    assert.deepEqual(picking.below.ground, { object: 48, tile: [5, 7], level: 0, surface: 0 });
    assert.deepEqual(picking.outside, [{}, {}, {}]);
    assert.equal(picking.invalid, 'invalid-argument');
    assert.equal(picking.resized, 'invalid-target');
    assert.deepEqual(picking.scene, { object: 7 });
    assert.equal(result.busyPick, 'busy');
  });
}

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} draws a world with the page helpers`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`helpers.html?backend=${backend}`, 'helpersResult');
    if (
      result.unavailable &&
      backend === 'webgpu' &&
      process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0'
    ) {
      context.skip(`no WebGPU adapter: ${result.error}`);
      return;
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    assert.deepEqual([result.backend, result.failures], [backend, 0]);
    assert.deepEqual(result.size, { width: 16, height: 16 });
    assert.equal(result.text, 'invalid-texture');
    assert.deepEqual(result.sent, [true, true, true, true, false]);
    const { whole, beside, below, unseen, ghost, gone } = result;
    for (const [name, view] of Object.entries({ whole, beside, below, unseen, ghost, gone })) {
      assert.ok(view.rgbaDifference <= 1, `${name}: RGBA differs by ${view.rgbaDifference}`);
      assert.ok(view.semanticEqual, `${name}: semantic plane differs`);
    }
    const ground = { object: 6, tile: [1, 1], level: 0, surface: 0 };
    assert.deepEqual([whole.pixel, whole.picked], [[255, 0, 0, 255], { object: 100, ground }]);
    assert.deepEqual([beside.pixel, beside.picked.object], [[255, 255, 255, 255], 101]);
    assert.deepEqual([below.pixel, below.picked.object], [[255, 255, 255, 255], 101]);
    assert.deepEqual([unseen.pixel.slice(0, 3), unseen.picked], [[0, 0, 0], {}]);
    // Half of it shows, and a click goes through it.
    assert.ok(ghost.pixel[0] > 100 && ghost.pixel[0] < 200 && ghost.pixel[2] > 100, `ghost ${ghost.pixel}`);
    assert.deepEqual(ghost.picked, { object: 6, ground });
    assert.deepEqual([gone.pixel, gone.picked], [[0, 0, 255, 255], { object: 6, ground }]);
    // An outline with the picture's pivot and its own edge lies right around it.
    assert.deepEqual(result.outlines, { apart: [], wrong: 36 });
    // On linked slopes a window shows what the whole map does, wherever it is.
    const { moves, different, unlinked } = result.windowed;
    assert.ok(moves > 2 && unlinked > 0, `${moves} moves, unlinked ground differs by ${unlinked}`);
    assert.deepEqual(different, []);
    assert.deepEqual(result.fading, [true, false]);
    assert.deepEqual([result.fadeCodes, result.ghostGone], [new Array(7).fill('none'), true]);
    // Submitting the scene and the world, the world again elsewhere, the frame shown and its red.
    const [refused, drawn] = [['limit-exceeded', 'limit-exceeded'], ['none', 'none', 'none', true, 255]];
    assert.deepEqual(result.limits, {
      effects: [true, false, true, false, true],
      without: refused,
      fits: drawn,
      raised: drawn,
      short: refused,
      lower: refused,
      lowerFits: drawn,
    });
    if (process.env.TILEWRIGHT_REQUIRE_WEBGPU !== '0') {
      assert.deepEqual(result.fallback, {
        limited: 'limit-exceeded',
        backend: backend === 'webgpu' ? 'webgl2' : 'webgpu',
        failed: [[backend, 'string']],
        second: true,
        presented: true,
      });
    }
  });
}

test('a lost WebGL2 context fails calls and readbacks with device-lost', TIMEOUT, async () => {
  const { result, messages } = await visit('loss.html', 'lossResult');
  assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
  assert.equal(result.presented, true);
  assert.deepEqual(result.idleCodes, ['device-lost', 'device-lost']);
  assert.equal(result.idleDestroy, 'none');
  assert.deepEqual(result.beforeCodes, ['device-lost', 'device-lost']);
  assert.deepEqual(result.duringCodes, ['device-lost', 'device-lost']);
  assert.deepEqual(result.destroyedCodes, ['pending', 'destroyed']);
  assert.deepEqual(result.finishCodes, ['device-lost', 'pending', 'destroyed']);
  assert.deepEqual(result.lostCodes, ['device-lost', 'device-lost']);
  assert.equal(result.reusedWhite, 20);
  assert.deepEqual(result.other, { width: 8, presented: true, white: 255 });
});

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} draws on without a block that ended a renderer`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`loss.html?refused=${backend}`, 'lossResult');
    if (result.unavailable && backend === 'webgpu' && process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0') {
      context.skip(`no WebGPU adapter: ${result.error}`);
      return;
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    assert.deepEqual(result.codes, ['device-lost', 'device-lost']);
    assert.deepEqual(result.wrong, [0, 0, 0, 0, 0, 0, 0]);
    assert.deepEqual(result.blocks, [['1024x2'], ['1024x2'], ['1024x2', '2048x8'], [], []]);
  });
}

test('a context lost after a block counts if the page gives the renderer up at once', TIMEOUT, async () => {
  const { result, messages } = await visit('loss.html?refused=webgl2&unseen', 'lossResult');
  assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
  assert.deepEqual(result.codes, ['device-lost']);
  assert.deepEqual(result.wrong, [0, 0, 0, 0, 0, 0, 0]);
  assert.deepEqual(result.blocks, [['1024x2'], ['1024x2'], ['1024x2'], [], []]);
});

for (const point of ['submit', 'readback', 'create']) {
  test(`a trap in ${point} stops its bundle's renderers with internal`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`trap.html?point=${point}`, 'trapResult');
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    if (!result.hooks) {
      assert.notEqual(process.env.TILEWRIGHT_WEB_TEST_HOOKS, '1', 'the full bundle has no test hooks');
      context.skip('the full bundle has no test hooks; build it with TILEWRIGHT_WEB_TEST_HOOKS=1');
      return;
    }
    assert.equal(result.trapped, 'internal');
    assert.match(result.message, new RegExp(`web\\.rs:\\d+:\\d+:\\s+test panic at ${point}`));
    assert.deepEqual(result.after, ['internal', 'internal', 'internal']);
    assert.equal(result.destroyed, 'none');
    // The webgpu bundle is another module and keeps working, where the
    // browser offers WebGPU.
    if (result.otherBundle === 'unavailable') {
      assert.equal(process.env.TILEWRIGHT_REQUIRE_WEBGPU, '0', 'no WebGPU adapter');
    } else {
      assert.equal(result.otherBundle, 'none');
    }
  });
}

// The digest that `poses_have_the_same_bits_everywhere` in
// crates/tilewright-render-testkit/src/model_tests.rs expects natively.
const MODEL_PROBE = '88aaf6816b6499524e8d33ad2f179cf36b328c6d0f61c8513638c7e355aba038';
// The same for `a_solid_world_is_the_same_everywhere` in
// crates/tilewright-render-testkit/src/solid.rs.
const SOLID_PROBE = '710da8c602a8734d918ffd3e645087586a7e81b0f09ac0f923c9ea9da06ca0e4';
// The same for `the_rule_is_the_same_everywhere` in
// crates/tilewright-render-testkit/src/cover.rs.
const COVER_PROBE = '1af4169a08f536c56021af27033404e2939b5987f907d0bc3f50ba7c610a3f6b';

test('models, solid pictures and cover are the same as natively, bit by bit', TIMEOUT, async (context) => {
  const { result, messages } = await visit('models.html', 'modelsResult');
  assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
  if (!result.hooks) {
    assert.notEqual(process.env.TILEWRIGHT_WEB_TEST_HOOKS, '1', 'the full bundle has no test hooks');
    context.skip('the full bundle has no test hooks; build it with TILEWRIGHT_WEB_TEST_HOOKS=1');
    return;
  }
  assert.equal(result.probe, MODEL_PROBE);
  assert.equal(result.solid, SOLID_PROBE);
  assert.equal(result.cover, COVER_PROBE);
});

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} draws solid worlds like the CPU reference`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`solid.html?backend=${backend}`, 'solidResult');
    if (result.hooks === false) {
      assert.notEqual(process.env.TILEWRIGHT_WEB_TEST_HOOKS, '1', 'the full bundle has no test hooks');
      context.skip('the full bundle has no test hooks; build it with TILEWRIGHT_WEB_TEST_HOOKS=1');
      return;
    }
    if (result.unavailable && backend === 'webgpu' && process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0') {
      context.skip(`no WebGPU adapter: ${result.error}`);
      return;
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    assert.equal(result.backend, backend);
    context.diagnostic(`${result.adapter}, bits of a pixel's sides: ${result.bits ?? 'not told'}`);
    for (const [kind, { text }] of Object.entries(result.found)) {
      context.diagnostic(`${kind}: ${text}`);
    }
    for (const [kind, { near, near4, text }] of Object.entries(result.found)) {
      // Cards that keep 4 bits, the least they must, are allowed more. SwiftShader is
      // one, and WebGPU does not tell.
      assert.ok(result.bits === null || result.bits < 8 ? near4 : near, `${kind}: ${text}`);
    }
    // What is on the page is what is read back.
    assert.equal(result.presented, 0);
    assert.equal(result.finish.presented, 0);
    assert.ok(result.finish.changed > 30_000, JSON.stringify(result.finish));
    const { all, rest, camera, people, again } = result.sent;
    assert.ok(all.bytes > 500_000 && all.poses === 24, JSON.stringify(all));
    assert.deepEqual(rest, { bytes: 0, poses: 0 });
    assert.deepEqual(camera, { bytes: 96, poses: 0 });
    // 340 entries of 44 bytes, and 1,536 points of 16 bytes for each new pose.
    assert.ok(people.poses > 0 && people.poses <= 20, JSON.stringify(people));
    assert.equal(people.bytes, 340 * 44 + people.poses * 1_536 * 16);
    assert.deepEqual(again, { bytes: 340 * 44, poses: 0 });
    assert.equal(result.afterLoss, 0);
  });

  test(`${backend} draws what lies on surfaces like the CPU reference`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`cover.html?backend=${backend}`, 'coverResult');
    if (result.hooks === false) {
      assert.notEqual(process.env.TILEWRIGHT_WEB_TEST_HOOKS, '1', 'the full bundle has no test hooks');
      context.skip('the full bundle has no test hooks; build it with TILEWRIGHT_WEB_TEST_HOOKS=1');
      return;
    }
    if (result.unavailable && backend === 'webgpu' && process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0') {
      context.skip(`no WebGPU adapter: ${result.error}`);
      return;
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    assert.equal(result.backend, backend);
    for (const [name, found] of Object.entries(result.pictures)) {
      context.diagnostic(`${name}: ${JSON.stringify(found)}`);
    }
    for (const [name, found] of Object.entries(result.pictures)) {
      assert.ok(found.planes, `${name}: a plane differs`);
      // Of roofs with rows, SwiftShader now and then picks a neighbour of the same colour,
      // which only shows once something lies there.
      if (found.beside) {
        assert.ok(found.own <= 12, `${name}: ${JSON.stringify(found)}`);
      }
    }
    // Land on which nothing lies shows nothing, and all else shows something.
    const { bare, ...lies } = result.lies;
    assert.equal(bare, 0);
    assert.ok(Object.values(lies).every((count) => count > 10_000), JSON.stringify(lies));
    // While more falls, 16 bytes a frame, and nothing at rest.
    assert.deepEqual(result.uploads, { rest: 0, more: 16, moreAgain: 16, same: 0, none: 0 });
    assert.equal(result.again, 0);
  });
}

for (const backend of ['webgl2', 'webgpu']) {
  test(`${backend} covers a town that a page describes, and its window sends enough`, TIMEOUT, async (context) => {
    const { result, messages } = await visit(`land.html?backend=${backend}`, 'landResult');
    if (result.unavailable && backend === 'webgpu' && process.env.TILEWRIGHT_REQUIRE_WEBGPU === '0') {
      context.skip(`no WebGPU adapter: ${result.error}`);
      return;
    }
    assert.equal(result.error, undefined, `${result.error}\n${result.stack}\n${messages.join('\n')}`);
    assert.equal(result.backend, backend);
    const { without, ...pictures } = result.pictures;
    for (const [name, found] of Object.entries(pictures)) {
      context.diagnostic(`${name}: ${JSON.stringify(found)}`);
      assert.ok(found.planes, `${name}: a plane differs`);
      assert.ok(found.unmatched <= found.bare.unmatched + 12, `${name}: ${JSON.stringify(found)}`);
      assert.ok(found.shifted <= found.bare.shifted + 50, `${name}: ${JSON.stringify(found)}`);
      assert.ok(found.lies > 2_000, `${name}: ${JSON.stringify(found)}`);
    }
    assert.equal(without, 0, 'something lies without land');
    assert.ok(result.turned.on > 1000 && result.turned.off === 0, JSON.stringify(result.turned));
    assert.deepEqual(result.steps, result.steps.map(() => 0), 'a step looks other than if all had been sent');
    assert.ok(result.moved >= 6, `the window moved ${result.moved} times`);
    assert.deepEqual([result.refused, result.homeless], ['invalid-world', 'invalid-world']);
    assert.equal(result.again, 0, 'after a refused submit');
  });
}
