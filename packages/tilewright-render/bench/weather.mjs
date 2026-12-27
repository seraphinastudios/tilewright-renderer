#!/usr/bin/env node
// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// What cover costs in headless Chromium: a lit street without it, with a thin
// layer, with a closed one, and with one that grows in every frame. It needs a
// full bundle built with TILEWRIGHT_WEB_TEST_HOOKS=1. See docs/WEB.md.
//
//   npm run bench:weather -- --backend webgl2 --gpu

import { parseArgs } from 'node:util';
import { GPU_FLAGS, SOFTWARE_FLAGS, launch } from '../test/browser.mjs';
import { serve } from '../test/server.mjs';

const { values } = parseArgs({
  options: {
    backend: { type: 'string', default: 'webgl2' },
    width: { type: 'string', default: '1920' },
    height: { type: 'string', default: '1080' },
    zoom: { type: 'string', default: '3' },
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
  await page.goto(`${site.base}/bench/weather.html?${new URLSearchParams(query)}`);
  const result = await page.evaluate(() => window.benchResult);
  if (result.error) {
    throw new Error(`${result.error}\n${result.stack}`);
  }
  console.log(`${result.backend}, adapter ${JSON.stringify(result.adapter)}, ${result.userAgent}`);
  for (const [name, samples] of Object.entries(result.samples)) {
    const times = Object.entries(samples).map(
      ([part, list]) => `${part} least ${at(list, 0).toFixed(2)}, half ${at(list, 0.5).toFixed(2)} ms`,
    );
    console.log(`${name}: ${times.join('; ')}`);
  }
  const first = Object.entries(result.first).map(([name, millis]) => `${name} ${millis.toFixed(1)}`);
  console.log(`first frames, ms: ${first.join(', ')}`);
} finally {
  await browser.close();
  site.server.close();
}
