// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Textures put together from layers, with dyes. `docs/FIGURES.md` describes
 * the sheets and which layer shows; `docs/WEB.md` the packed words.
 */

import { TilewrightError } from './errors.js';
import type { TextureHandle } from './index.js';
import { type Point, U32_MAX, integer } from './scene.js';
import { writeFrame } from './shapes.js';

const MAXIMUM_LAYERS = 24;
const DYE_AREAS = 4;
const HEAD_WORDS = 5;
const SHEET_WORDS = 17;
const LAYER_WORDS = SHEET_WORDS * 2 + 2 + DYE_AREAS;
const PART_WORDS = 6;
const MATERIALS = { cloth: 1, leather: 2, metal: 3 } as const;

/** The colour one dye area takes. */
export interface DyeInput {
  /** `0xRRGGBB`. */
  readonly color: number;
  /** What the area is made of: how strong its shadows and lights are; `cloth` by default. */
  readonly material?: keyof typeof MATERIALS;
}

/** Where one layer's art for one frame lies in its sheet, and where it goes. */
export interface FigurePartInput {
  /** Top left texel in the sheet. */
  readonly source: Point;
  readonly size: Point;
  /** Top left pixel in the frame, which the part must fit inside; `[0, 0]` by default. */
  readonly at?: Point;
}

/** One layer: a body, or something on it. */
export interface FigureLayerInput {
  /** The colour sheet. */
  readonly texture: TextureHandle;
  /**
   * A sheet of the same size that holds the dye area (red) and depth (green)
   * of every texel. Decode it without colour correction. Without one nothing is
   * dyed, and `lift` alone decides which layer shows.
   */
  readonly guide?: TextureHandle;
  /** Moves the layer nearer, or farther if negative; -255 to 255, 0 by default. */
  readonly lift?: number;
  /** The dyes of areas 1 to 4; an area without one stays as drawn. */
  readonly dyes?: readonly (DyeInput | null | undefined)[];
  /**
   * One part a frame, `null` where the layer does not show. By default the whole
   * sheet, for a figure of one frame.
   */
  readonly parts?: readonly (FigurePartInput | null)[];
}

/** A texture to put together from uploaded ones. */
export interface FigureInput {
  readonly id: number;
  /** 1 by default. */
  readonly revision?: number;
  /** Width and height of every frame; by default those of the first layer's sheet. */
  readonly frame?: Point;
  /** At most 24. Of layers equally near at a pixel, the last listed shows. */
  readonly layers: readonly FigureLayerInput[];
  /** `0xRRGGBB` of a line, one pixel wide, around the whole figure. */
  readonly outline?: number;
}

const rgb = (value: number, name: string): number => integer(value, name, 0, 0xff_ffff);

function dyeWord(dye: DyeInput): number {
  const material = dye.material ?? 'cloth';
  if (!Object.hasOwn(MATERIALS, material)) {
    throw new TilewrightError('invalid-argument', `unknown dye material ${String(material)}`);
  }
  return MATERIALS[material] * 0x100_0000 + rgb(dye.color, 'dye color');
}

/** The size of the texture a figure makes, and the figure as packed words. */
export function packFigure(figure: FigureInput): { width: number; height: number; bytes: Uint8Array } {
  const layers = figure.layers;
  const first = layers[0];
  if (first === undefined) {
    throw new TilewrightError('invalid-figure', 'a figure needs a layer');
  }
  if (layers.length > MAXIMUM_LAYERS) {
    throw new TilewrightError('limit-exceeded', `a figure has at most ${MAXIMUM_LAYERS} layers`);
  }
  const size = figure.frame ?? [first.texture.width, first.texture.height];
  const frameWidth = integer(size[0], 'frame width', 1, U32_MAX);
  const height = integer(size[1], 'frame height', 1, U32_MAX);
  const frames = first.parts?.length ?? 1;
  for (const layer of layers) {
    if ((layer.parts?.length ?? 1) !== frames || frames === 0) {
      throw new TilewrightError('invalid-figure', 'every layer needs one part for each frame');
    }
  }
  const words = new Uint32Array(HEAD_WORDS + layers.length * (LAYER_WORDS + frames * PART_WORDS));
  words.set([frameWidth, height, frames, layers.length]);
  words[4] = figure.outline === undefined ? 0 : 0x100_0000 + rgb(figure.outline, 'outline');
  let base = HEAD_WORDS;
  for (const { texture, guide, lift, dyes, parts } of layers) {
    writeFrame(words, base, { texture });
    if (guide) {
      writeFrame(words, base + SHEET_WORDS, { texture: guide });
      words[base + SHEET_WORDS * 2] = 1;
    }
    words[base + SHEET_WORDS * 2 + 1] = integer(lift ?? 0, 'lift', -255, 255);
    if (dyes && dyes.length > DYE_AREAS) {
      throw new TilewrightError('invalid-argument', `a layer has at most ${DYE_AREAS} dyes`);
    }
    dyes?.forEach((dye, area) => {
      words[base + SHEET_WORDS * 2 + 2 + area] = dye ? dyeWord(dye) : 0;
    });
    base += LAYER_WORDS;
    const whole: FigurePartInput = { source: [0, 0], size: [texture.width, texture.height] };
    for (const part of parts ?? [whole]) {
      if (part) {
        const { source, size, at = [0, 0] } = part;
        [source[0], source[1], size[0], size[1], at[0], at[1]].forEach((value, index) => {
          words[base + index] = integer(value, 'part', index === 2 || index === 3 ? 1 : 0, U32_MAX);
        });
      }
      base += PART_WORDS;
    }
  }
  return { width: frameWidth * frames, height, bytes: new Uint8Array(words.buffer) };
}
