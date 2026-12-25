// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** Checks what claims to be a PNG before the browser decodes it. */

import { TilewrightError } from './errors.js';
import { MAXIMUM_TEXTURE_SIDE, checkTextureSize } from './limits.js';
import { integer } from './scene.js';

/** The signature, then the length, name, width and height of the first chunk. */
const HEAD_BYTES = 24;

export interface PngOptions {
  /**
   * The largest side to accept, in pixels, at most `MAXIMUM_TEXTURE_SIDE`. It is
   * then the only limit. By default the picture must fit one texture:
   * `MAXIMUM_TEXTURE_SIDE` and `MAXIMUM_TEXTURE_BYTES`.
   */
  readonly maximumSide?: number;
}

/**
 * Reads the size that a PNG states, without decoding it, and refuses one that is
 * too large: a small file can claim a huge picture, which the browser
 * would make room for. Resolves with the size.
 *
 * Fails with `invalid-texture` for what is not a PNG or has no pixels, and with
 * `limit-exceeded` for one that is too large. Only the start is read, so a file that passes can still fail to decode.
 */
export async function checkPng(
  png: Blob | ArrayBuffer | ArrayBufferView,
  options: PngOptions = {},
): Promise<{ readonly width: number; readonly height: number }> {
  const maximum = integer(options.maximumSide ?? MAXIMUM_TEXTURE_SIDE, 'maximumSide', 1, MAXIMUM_TEXTURE_SIDE);
  let head: DataView;
  if (ArrayBuffer.isView(png)) {
    head = new DataView(png.buffer, png.byteOffset, png.byteLength);
  } else {
    head = new DataView(png instanceof Blob ? await png.slice(0, HEAD_BYTES).arrayBuffer() : png);
  }
  if (
    head.byteLength < HEAD_BYTES ||
    head.getUint32(0) !== 0x8950_4e47 ||
    head.getUint32(4) !== 0x0d0a_1a0a ||
    head.getUint32(8) !== 13 ||
    head.getUint32(12) !== 0x4948_4452
  ) {
    throw new TilewrightError('invalid-texture', 'the image is not a PNG');
  }
  const [width, height] = [head.getUint32(16), head.getUint32(20)];
  if (width > maximum || height > maximum) {
    throw new TilewrightError('limit-exceeded', `a ${width} × ${height} image exceeds ${maximum} pixels a side`);
  }
  if (options.maximumSide === undefined) {
    checkTextureSize(width, height);
  } else if (width === 0 || height === 0) {
    throw new TilewrightError('invalid-texture', 'the image has no pixels');
  }
  return { width, height };
}
