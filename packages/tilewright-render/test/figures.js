// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the figure test; test/figures.test.mjs asserts on
// `window.figuresResult`.

import { TilewrightRenderer, decodeSheet } from '../dist/index.js';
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

/** A sheet with some of its pixel data overwritten. */
async function damagedSheet() {
  const bytes = new Uint8Array(await (await pngOf(everyValue(), 256)).arrayBuffer());
  return bytes.fill(0xff, bytes.length / 2, bytes.length / 2 + 8);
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
