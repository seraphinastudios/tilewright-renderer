// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the figure test; test/figures.test.mjs asserts on
// `window.figuresResult`.

import { TilewrightRenderer } from '../dist/index.js';
import { codeOf, equal, maximumDifference } from './compare.js';

/** The noise figure of `every_machine_makes_the_same_bytes` in figure_tests.rs. */
function noiseFigure(renderer) {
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
      const alpha = [0, 90, 255, 255][(more >>> 16) & 3];
      color.set([paint & 255, (paint >>> 8) & 255, (paint >>> 16) & 255, alpha], at);
      guide.set([(more & 255) % 5, (more >>> 8) & 255, 0, 255], at);
    }
    const sheet = (id, rgba) => renderer.uploadTexture({ id, width, height, rgba });
    return {
      texture: sheet(10 + index, color),
      guide: index === 3 ? undefined : sheet(20 + index, guide),
      lift: index * 20 - 30,
      dyes: [0, 1, 2, 3].map((area) =>
        area === index
          ? null
          : {
              color: ((area * 80) << 16) | ((index * 60) << 8) | 200,
              material: ['cloth', 'leather', 'metal'][(area + index) % 3],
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

/** A guide sheet of every red and green value as a PNG with a gamma of 1. */
async function guidePng() {
  const rgba = new Uint8Array(256 * 256 * 4);
  const rows = new Uint8Array(256 * (256 * 4 + 1));
  for (let y = 0; y < 256; y += 1) {
    for (let x = 0; x < 256; x += 1) {
      rgba.set([x, y, x ^ y, 255], (y * 256 + x) * 4);
    }
    rows.set(rgba.subarray(y * 1024, (y + 1) * 1024), y * 1025 + 1);
  }
  const head = new Uint8Array([0, 0, 1, 0, 0, 0, 1, 0, 8, 6, 0, 0, 0]);
  const png = new Blob(
    [
      new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]),
      chunk('IHDR', head),
      chunk('gAMA', new Uint8Array([0, 1, 0x86, 0xa0])),
      chunk('IDAT', await deflated(rows)),
      chunk('IEND', new Uint8Array()),
    ],
    { type: 'image/png' },
  );
  return { rgba, png };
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
  const figure = noiseFigure(renderer);
  const composed = renderer.composeTexture(figure);
  const again = renderer.composeTexture({ ...figure, revision: 1 });

  // A composed texture is drawn and picked like any other.
  const scene = renderer.scene({ clearColor: [0, 0, 0, 1] });
  scene.sprite({ id: 7, texture: composed, x: 4, y: 4, width: 40, height: 18 });
  renderer.submit(scene);
  const frame = await renderer.readFrame();
  const reference = renderer.renderReference();

  // The recipe of docs/WEB.md for guide sheets.
  const { rgba, png } = await guidePng();
  const exact = renderer.uploadTexture({ id: 40, width: 256, height: 256, rgba });
  const guide = renderer.uploadImage(
    41,
    await createImageBitmap(png, { colorSpaceConversion: 'none', premultiplyAlpha: 'none' }),
  );
  const corrected = renderer.uploadImage(42, await createImageBitmap(png));

  const code = (change) => codeOf(() => renderer.composeTexture({ ...figure, id: 31, ...change }));
  const [layer] = figure.layers;
  const result = {
    backend: renderer.backend,
    composed,
    again: again.digest,
    rgbaDifference: maximumDifference(frame.rgba, reference.rgba),
    semanticEqual: equal(frame.semanticIds, reference.semanticIds),
    picked: frame.semanticIds.includes(7),
    guideExact: guide.digest === exact.digest,
    correctedDiffers: corrected.digest !== exact.digest,
    codes: {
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
