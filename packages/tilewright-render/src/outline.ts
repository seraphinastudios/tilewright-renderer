// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** Makes the outline of a picture, such as a sprite under the pointer. */

import { TilewrightError } from './errors.js';
import { checkTextureSize } from './limits.js';
import { type Color, colorChannels, integer } from './scene.js';

/** A picture's exact pixels, as `uploadTexture` takes them. */
export interface Pixels {
  readonly width: number;
  readonly height: number;
  /** Row-major, unpremultiplied RGBA8. */
  readonly rgba: Uint8Array | Uint8ClampedArray;
}

export interface OutlineLine {
  /** Each channel 0 to 1. */
  readonly color: Color;
  /** In pixels; 1 by default. */
  readonly width?: number;
}

export interface OutlineOptions {
  /**
   * The lines around the picture, the innermost first; one white pixel by
   * default. A light line with a dark one around it stands out from anything.
   */
  readonly lines?: readonly OutlineLine[];
  /** The least alpha, 1 to 255, that counts as part of the picture; 128 by default. */
  readonly minimumAlpha?: number;
}

export interface Outline extends Pixels {
  readonly rgba: Uint8Array;
  /** How far it reaches beyond the picture on each side: the lines' widths together. */
  readonly edge: number;
}

const WHITE: readonly OutlineLine[] = [{ color: [1, 1, 1, 1] }];


/**
 * The outline of a picture, without the picture: lines around whatever is
 * opaque enough, holes too. It is `edge` pixels larger than the picture on each
 * side, so draw it that much further up and to the left. On a standing object,
 * whose art hangs from its bottom centre, that is an `offset` of `[0, edge]`
 * more than the picture's. For a picture with a pivot, add `edge` to both numbers
 * of the outline's pivot instead, and keep the picture's `offset`.
 *
 * Fails with `invalid-texture` for pixels that do not match their size, and with
 * `limit-exceeded` if the outline is too large for a texture.
 */
export function outline(picture: Pixels, options: OutlineOptions = {}): Outline {
  const { width, height, rgba } = picture;
  checkTextureSize(width, height);
  if (rgba.length !== width * height * 4) {
    throw new TilewrightError('invalid-texture', `rgba must hold ${width * height * 4} bytes`);
  }
  const minimum = integer(options.minimumAlpha ?? 128, 'minimumAlpha', 1, 255);
  const lines = (options.lines ?? WHITE).map((line) => ({
    width: integer(line.width ?? 1, 'line width', 1, 0xffff),
    color: colorChannels(line.color, 'line color').map((channel) => {
      if (!(channel >= 0 && channel <= 1)) {
        throw new TilewrightError('invalid-argument', 'line color must be from 0 to 1');
      }
      return Math.round(channel * 255);
    }),
  }));
  if (lines.length === 0) {
    throw new TilewrightError('invalid-argument', 'an outline needs a line');
  }
  const edge = lines.reduce((sum, line) => sum + line.width, 0);
  const [across, down] = [width + 2 * edge, height + 2 * edge];
  checkTextureSize(across, down);

  const taken = new Uint8Array(across * down);
  // The pixels that the next one grows from: those of the picture, then those of
  // the last pixel's width of line.
  let rim: number[] = [];
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      if ((rgba[(y * width + x) * 4 + 3] as number) >= minimum) {
        const at = (y + edge) * across + x + edge;
        taken[at] = 1;
        rim.push(at);
      }
    }
  }
  const out = new Uint8Array(across * down * 4);
  for (const { width: thick, color } of lines) {
    for (let pixel = 0; pixel < thick; pixel += 1) {
      const next: number[] = [];
      for (const at of rim) {
        // Never over the side: the picture is as far inside as the lines are wide.
        for (const beside of [at - 1, at + 1, at - across, at + across]) {
          if (taken[beside] === 0) {
            taken[beside] = 1;
            out.set(color, beside * 4);
            next.push(beside);
          }
        }
      }
      rim = next;
    }
  }
  return { width: across, height: down, rgba: out, edge };
}
