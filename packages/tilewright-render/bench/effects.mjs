#!/usr/bin/env node
// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// What particle effects cost in headless Chromium: a world with fires all over
// the view, and in heavy rain, against the same world without them. See
// docs/WEB.md.
//
//   npm run bench:effects -- --backend webgpu --effects 200 --showers 200 --gpu

import { parseArgs } from 'node:util';
import { GPU_FLAGS, SOFTWARE_FLAGS, launch } from '../test/browser.mjs';
import { serve } from '../test/server.mjs';

const { values } = parseArgs({
  options: {
    backend: { type: 'string', default: 'webgl2' },
    width: { type: 'string', default: '1920' },
    height: { type: 'string', default: '1080' },
    /** How many fires. */
    effects: { type: 'string', default: '200' },
    /** About how many effects of 60 drops the rain has. */
    showers: { type: 'string', default: '200' },
    frames: { type: 'string', default: '200' },
    /** Uses the GPU for WebGL2 rather than SwiftShader. */
    gpu: { type: 'boolean', default: false },
  },
});
const { gpu, ...query } = values;

const at = (samples, part) => samples.toSorted((left, right) => left - right)[Math.floor((samples.length - 1) * part)];
const site = await serve();
const browser = await launch(gpu ? GPU_FLAGS : SOFTWARE_FLAGS);
try {
  const page = await browser.newPage();
  await page.goto(`${site.base}/bench/effects.html?${new URLSearchParams(query)}`);
  const result = await page.evaluate(() => window.benchResult);
  if (result.error) {
    throw new Error(`${result.error}\n${result.stack}`);
  }
  console.log(`${result.backend}, adapter ${JSON.stringify(result.adapter)}, ${result.userAgent}`);
  for (const [name, samples] of Object.entries(result.samples)) {
    const { draws, ...times } = samples;
    const parts = Object.entries(times).map(
      ([part, list]) => `${part} least ${at(list, 0).toFixed(2)}, half ${at(list, 0.5).toFixed(2)} ms`,
    );
    console.log(`${name}: ${parts.join('; ')}; ${at(draws, 0.5)} draws`);
  }
} finally {
  await browser.close();
  site.server.close();
}
