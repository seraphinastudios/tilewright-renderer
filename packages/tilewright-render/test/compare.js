// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Comparisons the browser tests share.

import { TilewrightError } from '../dist/index.js';

async function sha256(array) {
  const bytes = new Uint8Array(array.buffer, array.byteOffset, array.byteLength);
  const digest = await crypto.subtle.digest('SHA-256', bytes);
  return Array.from(new Uint8Array(digest), (byte) => byte.toString(16).padStart(2, '0')).join('');
}

export function maximumDifference(left, right) {
  let maximum = 0;
  for (let index = 0; index < left.length; index += 1) {
    maximum = Math.max(maximum, Math.abs(left[index] - right[index]));
  }
  return maximum;
}

/**
 * The pixels of `actual` that differ from `expected` by more than one step:
 * how many, and how many of them match no pixel of `expected` one pixel away
 * either. Bent ground's texture coordinates follow its triangles, whose
 * corners a GPU may round to 1/16 px, so a sample that close to a texel's
 * edge can take the next texel.
 */
export function shiftedPixels(actual, expected, width) {
  const near = (from, to) => {
    for (let channel = 0; channel < 4; channel += 1) {
      if (Math.abs(actual[from + channel] - expected[to + channel]) > 1) {
        return false;
      }
    }
    return true;
  };
  const height = actual.length / 4 / width;
  let shifted = 0;
  let unmatched = 0;
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const index = (y * width + x) * 4;
      if (near(index, index)) {
        continue;
      }
      shifted += 1;
      let matched = false;
      for (let row = Math.max(y - 1, 0); row <= Math.min(y + 1, height - 1); row += 1) {
        for (let column = Math.max(x - 1, 0); column <= Math.min(x + 1, width - 1); column += 1) {
          matched ||= near(index, (row * width + column) * 4);
        }
      }
      unmatched += matched ? 0 : 1;
    }
  }
  return { shifted, unmatched };
}

export function equal(left, right) {
  return left.length === right.length && left.every((value, index) => value === right[index]);
}

/** Reads the canvas within the task that rendered it, before compositing. */
export function canvasPixels(canvas) {
  const copy = new OffscreenCanvas(canvas.width, canvas.height);
  const context = copy.getContext('2d', { willReadFrequently: true });
  context.drawImage(canvas, 0, 0);
  return context.getImageData(0, 0, canvas.width, canvas.height).data;
}

/** The largest colour difference; the canvas is opaque, so alpha is skipped. */
export function colourDifference(screen, rgba) {
  if (screen.length !== rgba.length) {
    return Infinity;
  }
  let maximum = 0;
  for (let index = 0; index < screen.length; index += 4) {
    for (let channel = 0; channel < 3; channel += 1) {
      maximum = Math.max(maximum, Math.abs(screen[index + channel] - rgba[index + channel]));
    }
  }
  return maximum;
}

export async function codeOf(action) {
  try {
    await action();
    return 'none';
  } catch (error) {
    return error instanceof TilewrightError ? error.code : `untyped: ${error}`;
  }
}

/** A frame's plane digests, named as the corpus manifest names them. */
export async function planeDigests(frame) {
  return {
    rgba8: await sha256(frame.rgba),
    semantic_u32le: await sha256(frame.semanticIds),
    depth_i16le: await sha256(frame.depth),
    coverage_u8: await sha256(frame.coverage),
  };
}
