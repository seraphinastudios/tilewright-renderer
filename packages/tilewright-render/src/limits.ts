// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** What a texture may measure. */

import { TilewrightError } from './errors.js';

/** Largest texture side the renderer accepts, in pixels. */
export const MAXIMUM_TEXTURE_SIDE = 8_192;
/**
 * Most bytes one texture may take: its RGBA8 pixels plus a 12-byte header
 * must fit one 16 MiB resource, about 4.2 megapixels.
 */
export const MAXIMUM_TEXTURE_BYTES = 16 * 1024 * 1024;

/**
 * Rejects a texture size the renderer would refuse, before any pixels are
 * read or copied: `invalid-texture` for a side that is not a positive
 * integer, `limit-exceeded` above `MAXIMUM_TEXTURE_SIDE` or 16 MiB.
 */
export function checkTextureSize(width: number, height: number): void {
  for (const [name, side] of [
    ['width', width],
    ['height', height],
  ] as const) {
    if (!Number.isInteger(side) || side < 1) {
      throw new TilewrightError('invalid-texture', `texture ${name} must be a positive integer`);
    }
    if (side > MAXIMUM_TEXTURE_SIDE) {
      throw new TilewrightError(
        'limit-exceeded',
        `texture ${name} ${side} exceeds ${MAXIMUM_TEXTURE_SIDE}`,
      );
    }
  }
  if (width * height * 4 + 12 > MAXIMUM_TEXTURE_BYTES) {
    throw new TilewrightError(
      'limit-exceeded',
      `a ${width} × ${height} texture exceeds ${MAXIMUM_TEXTURE_BYTES} bytes`,
    );
  }
}
