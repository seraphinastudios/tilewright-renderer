#!/usr/bin/env node
// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Figure harness: a crowd in dyed ten-layer looks walks in at once, in
// headless Chromium. Reports how long the library works in a frame, how long
// until everybody shows, and the memory of the pictures. See
// docs/FRAME-TIME.md.
//
//   npm run bench:figures -- --people 500 --looks 100 --limit 2
//
// Options: --backend webgpu|webgl2 (webgl2), --people (500), --looks (100),
// --frames (600), --limit milliseconds (2), --memory MiB of pictures (64),
// --shade of the outline (165; 0 for none) and --gpu (use the GPU for WebGL2 rather than SwiftShader).

import { parseArgs } from 'node:util';
import { GPU_FLAGS, SOFTWARE_FLAGS, launch } from '../test/browser.mjs';
import { serve } from '../test/server.mjs';

const { values } = parseArgs({
  options: {
    backend: { type: 'string', default: 'webgl2' },
    people: { type: 'string', default: '500' },
    looks: { type: 'string', default: '100' },
    frames: { type: 'string', default: '600' },
    limit: { type: 'string', default: '2' },
    memory: { type: 'string', default: '64' },
    shade: { type: 'string', default: '165' },
    gpu: { type: 'boolean', default: false },
  },
});
const { gpu, ...query } = values;
const site = await serve();
const browser = await launch(gpu ? GPU_FLAGS : SOFTWARE_FLAGS);
try {
  const page = await browser.newPage();
  await page.goto(`${site.base}/bench/figures.html?${new URLSearchParams(query)}`);
  const result = await page.evaluate(() => window.benchResult);
  if (result.error || result.errors.length > 0) {
    throw new Error(result.error ?? result.errors.join('\n'));
  }
  const limit = Number(query.limit);
  const mebibytes = (bytes) => `${(bytes / 1024 / 1024).toFixed(1)} MiB`;
  console.log(`${result.backend}, ${result.userAgent}`);
  console.log(`${query.people} people in ${query.looks} looks, ${query.frames} frames`);
  for (const [name, samples] of Object.entries(result.samples)) {
    const sorted = samples.toSorted((a, b) => a - b);
    const at = (part) => sorted[Math.ceil(part * sorted.length) - 1].toFixed(2);
    console.log(`${name.padEnd(7)} p50 ${at(0.5)}  p95 ${at(0.95)}  p99 ${at(0.99)}  max ${at(1)} ms`);
  }
  console.log(`frames whose work took more than ${limit} ms: ${result.over.length}`);
  for (const { frame, millis, pictures } of result.over) {
    const each = pictures.map((time) => time.toFixed(1)).join(' + ');
    console.log(`  frame ${frame}: ${millis.toFixed(1)} ms, pictures ${each}`);
  }
  console.log(`everybody shown after ${result.everybodyAfter || 'more'} frames; not shown at the end: ${result.absent}`);
  console.log(`people shown facing their last way, over all frames: ${result.late}, at the end: ${result.lateNow}`);
  console.log(
    `pictures: ${result.state.strips}, ${mebibytes(result.state.bytes)}, at most ${mebibytes(result.most)}; waiting ${result.state.waiting}, for room ${result.state.waitingForRoom}`,
  );
  console.log(
    `sheets: ${result.state.sheets}, ${mebibytes(result.state.sheetBytes)}, loaded in ${result.sheetsMillis.toFixed(0)} ms`,
  );
} finally {
  await browser.close();
  site.server.close();
}
