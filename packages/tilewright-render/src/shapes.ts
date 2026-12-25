// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Shapes of world objects: walls, blocks, eaves, mounds and rock, described by
 * what stands there and what it is made of. The renderer turns them into faces.
 */

import { TilewrightError } from './errors.js';
import { type Point, type TextureIdentity, type TextureRect, U32_MAX, digestBytes, integer } from './scene.js';
import type { Corners, FrameInput, Projection } from './world.js';

const MAXIMUM_SHAPES = 1_024;
const MAXIMUM_STEPS = 8;
const MAXIMUM_PANES = 4;
const FRAME_WORDS = 17;
const SHAPE_SIDES = { north: 0, east: 1, south: 2, west: 3 } as const;
const WALL_SIDES = { open: 0, joined: 1, solid: 2 } as const;
const OPENING_SIDE = 3;
const MAXIMUM_ROCK_GROUNDS = 4;
const ROCK_KINDS = { open: 0, rock: 1, block: 2, south: 3, east: 4, corner: 5 } as const;
const NOTHING: Point = [0, 0];
const PLAIN: Triple = [1, 1, 1];
const BRIGHTEST = 2;

type Triple = readonly [number, number, number];

/** A texture, or the part of one that `frame` names. */
export interface ShapeArtInput {
  readonly texture: TextureIdentity;
  readonly frame?: TextureRect;
}

/**
 * What a surface is made of: art that repeats, placed by its tile in the world,
 * so that it runs on from one object to the next.
 */
export interface MaterialInput extends ShapeArtInput {
  /** Other art for sides and slopes that face along tile x. */
  readonly east?: ShapeArtInput;
  /** Other art for level tops. */
  readonly top?: ShapeArtInput;
  /**
   * Tiles the art covers before it repeats, along a wall or across a slope and
   * then down a slope; `[1, 1]` by default.
   */
  readonly tiles?: Point;
  /** Art pixels it covers up a wall before it repeats. */
  readonly rise: number;
  /**
   * Red, green and blue, 0 to 2, that multiply the art as it is stored; white,
   * `[1, 1, 1]`, by default.
   */
  readonly dye?: Triple;
  /**
   * Brightness, 0 to 2, of what shows its south, east and top art, so that one
   * picture serves all sides however `slopeLight` shades them; 1 by default.
   */
  readonly brightness?: Triple;
  /**
   * The brightest that shapes, `brightness` and `slopeLight` together make it,
   * before `dye` counts, 0 to 2; 2 by default. It keeps pale art from turning
   * white where the slope light changes.
   */
  readonly limit?: number;
  /**
   * Lays the art mirrored along its diagonal: what ran along runs down, or up a
   * wall. `tiles` and `rise` still say how much of the surface it covers.
   */
  readonly turn?: boolean;
}

/**
 * The uppermost stones of a wall or of a level block, which may stick out past it
 * on the sides where it ends. They are part of its height.
 */
export interface CapInput {
  readonly material: MaterialInput;
  /** Art pixels its edge is high. */
  readonly height: number;
  /** Tiles it sticks out, up to 1; 0 by default. */
  readonly over?: number;
  /**
   * Whether it also does past the far ends, towards tile y − 1 and towards tile
   * x − 1, which only the page knows; `[false, false]` by default.
   */
  readonly ends?: readonly [boolean, boolean];
  /** How much darker the wall is right under it, 0 to 1; 0.2 by default. */
  readonly shade?: number;
  /** Art pixels below it where that has faded to nothing; 7 by default. */
  readonly reach?: number;
}

/**
 * A wall on the front edges of its tile: its `south` side at tile y + 1, its
 * `east` side at tile x + 1, both for an outside corner, or neither for the post
 * where the walls of two tiles behind it meet.
 */
export interface WallShapeInput {
  readonly kind: 'wall';
  /** `open` by default. */
  readonly south?: WallSideInput;
  /** `open` by default. */
  readonly east?: WallSideInput;
  /** Art pixels. */
  readonly height: number;
  readonly material: MaterialInput;
  /** Material of the top and of sills; the wall's own by default. */
  readonly coping?: MaterialInput;
  /** Replaces the wall's plain top. */
  readonly cap?: CapInput;
  /** Tiles from the tile's edge inwards, up to 1; 0.25 by default. */
  readonly thickness?: number;
  /** How much darker it is at its foot than at its top, 0 to 1; 0.24 by default. */
  readonly soften?: number;
  /**
   * Art pixels its foot lies above where patterns start, so that they run on
   * from storey to storey; 0 by default.
   */
  readonly base?: number;
}

/**
 * One side of a wall: `solid`, with a hole in it, `open` without a wall, or
 * `joined` without one where another tile's wall runs on, which hides the end
 * of this tile's.
 */
export type WallSideInput = 'open' | 'joined' | 'solid' | OpeningInput;

/** A hole in a wall, such as a door or a window. */
export interface OpeningInput {
  /**
   * Where it starts and ends along the wall, 0 to 1 from the viewer's left.
   * At the tile's edge the wall still shows its thickness, so openings of two
   * tiles do not join into one.
   */
  readonly span: Point;
  /** Its lowest and highest point in art pixels above the wall's foot. */
  readonly heights: Point;
  /** Art pixels at its top that are rounded; 0 by default. */
  readonly arch?: number;
  /** Tiles that `panes` and `frame` lie behind the wall's face; 0.1 by default. */
  readonly depth?: number;
  /** Sheets over the whole hole, such as glass, back ones first; at most 4. */
  readonly panes?: readonly PaneInput[];
  readonly frame?: OpeningFrameInput;
}

export interface PaneInput {
  readonly material: MaterialInput;
  /** Opacity; 1 by default. */
  readonly alpha?: number;
  /** Brightness, 0 to 2; 1 by default. */
  readonly shade?: number;
  /** Shows the light of the wall's own tile instead of that in front of it. */
  readonly inside?: boolean;
}

/** A border inside an opening. It is rectangular; an arch hides its corners. */
export interface OpeningFrameInput {
  readonly material: MaterialInput;
  /** Art pixels. */
  readonly width: number;
  /** Adds a cross in the middle. */
  readonly bars?: boolean;
}

/**
 * A solid block over its tile whose top has a height at each corner: level, a
 * slope, a ridge, a hip or a valley.
 */
export interface BlockShapeInput {
  readonly kind: 'block';
  /** Art pixels at the corners (x, y), (x + 1, y), (x + 1, y + 1) and (x, y + 1). */
  readonly heights: Corners<number>;
  /**
   * Heights of the neighbour at tile y + 1 at the corners (x, y + 1) and
   * (x + 1, y + 1), which the block's side shows down to; 0 by default.
   */
  readonly south?: Point;
  /** Of the one at tile x + 1, at the corners (x + 1, y) and (x + 1, y + 1). */
  readonly east?: Point;
  readonly material: MaterialInput;
  /** Material of the upright sides; the top's by default. */
  readonly sides?: MaterialInput;
  /** Brightness of the top at each corner, 0 to 2; 1 by default. */
  readonly shades?: Corners<number>;
  /** As for a wall, for the upright sides. */
  readonly base?: number;
  /** As for a wall, for the upright sides; 0 by default. */
  readonly soften?: number;
  /** Lights its level top as `FaceInput.wallTop` does; `false` by default. */
  readonly wallTop?: boolean;
  /** Replaces its top, which must be level, and is lit so too. */
  readonly cap?: CapInput;
}

/**
 * The part of a roof that reaches past its tile, over a wall. On the north and
 * west it covers the top of the wall behind the roof; list it before the roof's
 * block there, and after it on the other sides.
 */
export interface EaveShapeInput {
  readonly kind: 'eave';
  readonly side: keyof typeof SHAPE_SIDES;
  /** Art pixels of its upper edge, on the tile's side; 0 by default. */
  readonly height?: number;
  /** Tiles it reaches past the tile, up to 1. */
  readonly over: number;
  /** Art pixels it falls a tile; 0 by default. */
  readonly fall?: number;
  /**
   * Tiles its outer edge reaches past the left and right end of the side, seen
   * from outside: `over` around an outside corner, `-over` into an inside one.
   */
  readonly ends?: Point;
  readonly material: MaterialInput;
  /** Its front edge, `height` art pixels high. */
  readonly trim?: { readonly material: MaterialInput; readonly height: number };
  /** Brightness, 0 to 2; 1 by default. */
  readonly shade?: number;
}

/**
 * Rough ground that rises, such as rock: a mesh over one tile. Its art lies on
 * it as the viewer sees it, so it never stretches.
 */
export interface MoundShapeInput extends ShapeArtInput {
  readonly kind: 'mound';
  /** Squares along each side, 1 to 8. */
  readonly steps: number;
  /**
   * Heights in art pixels, row by row, of the `steps + 1` points a side and one
   * more all around the tile: `(steps + 3)²` in all. The outer ones only shape
   * the light, so that neighbours look like one surface.
   */
  readonly heights: readonly number[];
  /** Brightness, 0 to 2, at the `(steps + 1)²` points of the tile; 1 by default. */
  readonly shades?: readonly number[];
  /** How strongly slopes catch the light; 1, the default, is as steep as they are. */
  readonly relief?: number;
  /** Art pixels on screen, across and down, before the art repeats. */
  readonly repeat: Point;
}

/** What stands on one of the tiles a rock knows. */
export interface RockTileInput {
  /**
   * `open` ground, the default; `rock`; a `block` of something flat, such as
   * masonry, that fills its tile; or ground with a thin wall or a door on its
   * `south` edge, its `east` edge or both, a `corner`. Rock beside something flat
   * is flat there.
   */
  readonly kind?: keyof typeof ROCK_KINDS;
  /** Its ground, in art pixels above the base of the rock's own object; 0 by default. */
  readonly floor?: number;
  /** The top of rock or a block, in the same way; needed for those. */
  readonly top?: number;
  /** Rock that goes on in the storey above, so its top is level. */
  readonly above?: boolean;
  /** Rock that goes on in the storey below, so it has no wider foot. */
  readonly below?: boolean;
}

/**
 * Natural rock that fills its tile: a wall of a cave, a cliff or a pillar. It
 * draws back unevenly by its place in the world, but never reaches over the
 * ground beside it, so it repeats nowhere, and neighbours make one surface. Give all of them
 * the same `grain` and `roughness`, and the same facts about each tile. When a
 * tile changes, the rocks on the nine tiles around change with it.
 */
export interface RockShapeInput extends ShapeArtInput {
  readonly kind: 'rock';
  /**
   * The nine tiles around, row by row from (x - 1, y - 1). The middle one is the
   * rock's own.
   */
  readonly around: readonly RockTileInput[];
  /** Squares along each side: 1, 2 or 4. 2, the default, gives about 10 faces a tile. */
  readonly grain?: number;
  /** 0 to 2; 1, the default, is natural rock, and 0 only rounds corners. */
  readonly roughness?: number;
  /**
   * Art pixels its object's base lies above where the rock's pattern starts, 0
   * by default: the height of its ground and of the storeys below, so that rocks
   * on other ground meet.
   */
  readonly base?: number;
  /** How much darker its sides are at the foot than at the top, 0 to 1; 0.2 by default. */
  readonly soften?: number;
  /** Brightness of the top, 0 to 2; 1 by default. */
  readonly topShade?: number;
  /** Art pixels on screen, across and down, before the art repeats. */
  readonly repeat: Point;
  /**
   * Art pixels on screen that the art goes on after that, as it starts; 0 by
   * default. Faces that fit are not cut where it repeats.
   */
  readonly margin?: Point;
  /**
   * As for a material. There is no `brightness` for each side: rock is round
   * where its sides meet, and would show a line there.
   */
  readonly dye?: Triple;
  /** As for a material. */
  readonly limit?: number;
  /**
   * The pictures of the ground on the rock's own tile, the lowest first, at most
   * 4: level ground, as a ground object draws it there without a pivot. Of
   * ground over several tiles seen from above, the part on this tile. In isometric
   * views, at least a sixteenth as wide and as high as the tile. Where the
   * rock draws back, they show in the light of the ground in front; without
   * them that strip has the rock's own light.
   */
  readonly ground?: readonly ShapeArtInput[];
}

export type ShapeInput = WallShapeInput | BlockShapeInput | EaveShapeInput | MoundShapeInput | RockShapeInput;

/** Writes the 17 words that name a frame's art; `docs/WEB.md` documents them. */
export function writeFrame(words: Uint32Array, base: number, frame: FrameInput): void {
  const id = integer(frame.texture.id, 'texture id', 1, Number.MAX_SAFE_INTEGER);
  const revision = integer(frame.texture.revision, 'texture revision', 1, Number.MAX_SAFE_INTEGER);
  words[base] = id >>> 0;
  words[base + 1] = Math.floor(id / 0x1_0000_0000);
  words[base + 2] = revision >>> 0;
  words[base + 3] = Math.floor(revision / 0x1_0000_0000);
  if (frame.frame) {
    words[base + 4] = integer(frame.frame.x, 'frame x', 0, U32_MAX);
    words[base + 5] = integer(frame.frame.y, 'frame y', 0, U32_MAX);
    words[base + 6] = integer(frame.frame.width, 'frame width', 1, U32_MAX);
    words[base + 7] = integer(frame.frame.height, 'frame height', 1, U32_MAX);
  }
  words[base + 8] = integer(frame.millis ?? 0, 'millis', 0, U32_MAX);
  new Uint8Array(words.buffer).set(digestBytes(frame.texture), (base + 9) * 4);
}

/** The art of a shape, for the object's own, which is not drawn. */
export function shapeTexture(shape: ShapeInput | undefined): TextureIdentity | undefined {
  return shape && ('material' in shape ? shape.material : shape).texture;
}

/** Words written one after the other, in a buffer that grows. */
class Words {
  #words = new Uint32Array(256);
  #length = 0;

  /** Makes room for this many more words and returns where they start. */
  #room(count: number): number {
    const start = this.#length;
    this.#length += count;
    if (this.#length > this.#words.length) {
      const larger = new Uint32Array(this.#length * 2);
      larger.set(this.#words);
      this.#words = larger;
    }
    return start;
  }

  word(value: number): void {
    const at = this.#room(1);
    this.#words[at] = value;
  }

  numbers(name: string, values: readonly number[], count = values.length): void {
    if (!Array.isArray(values) || values.length !== count) {
      throw new TilewrightError('invalid-argument', `${name} must be ${count} numbers`);
    }
    const start = this.#room(count);
    const floats = new Float32Array(this.#words.buffer, start * 4, count);
    // Unlike `forEach`, this does not skip holes.
    for (const [index, value] of values.entries()) {
      if (typeof value !== 'number' || !Number.isFinite(value)) {
        throw new TilewrightError('invalid-argument', `${name} must be finite`);
      }
      floats[index] = value;
    }
  }

  art({ texture, frame }: ShapeArtInput): void {
    const at = this.#room(FRAME_WORDS);
    writeFrame(this.#words, at, { texture, ...(frame && { frame }) });
  }

  material(material: MaterialInput): void {
    this.numbers('tiles', material.tiles ?? [1, 1], 2);
    this.numbers('rise', [material.rise]);
    this.numbers('dye', material.dye ?? PLAIN, 3);
    this.numbers('brightness', material.brightness ?? PLAIN, 3);
    this.numbers('limit', [material.limit ?? BRIGHTEST]);
    this.word(material.turn ? 1 : 0);
    for (const art of [material, material.east ?? material, material.top ?? material]) {
      this.art(art);
    }
  }

  cap(cap: CapInput | undefined): void {
    this.word(cap ? 1 : 0);
    if (cap) {
      const { height, over = 0, shade = 0.2, reach = 7, ends = [false, false] } = cap;
      this.numbers('cap height, over, shade and reach', [height, over, shade, reach]);
      this.word(ends[0] ? 1 : 0);
      this.word(ends[1] ? 1 : 0);
      this.material(cap.material);
    }
  }

  finish(): Uint32Array {
    return this.#words.subarray(0, this.#length);
  }
}

function side<T extends object>(table: T, name: unknown, what = 'side'): T[keyof T] {
  if (typeof name !== 'string' || !Object.hasOwn(table, name)) {
    throw new TilewrightError('invalid-argument', `unknown ${what} ${String(name)}`);
  }
  return table[name as keyof T];
}

function packOpening(words: Words, opening: OpeningInput): void {
  const { panes = [], frame } = opening;
  if (panes.length > MAXIMUM_PANES) {
    throw new TilewrightError('limit-exceeded', `an opening holds at most ${MAXIMUM_PANES} panes`);
  }
  words.numbers('span', opening.span, 2);
  words.numbers('heights', opening.heights, 2);
  words.numbers('arch and depth', [opening.arch ?? 0, opening.depth ?? 0.1]);
  words.word(panes.length);
  words.word(frame ? 1 : 0);
  for (const pane of panes) {
    words.numbers('pane alpha and shade', [pane.alpha ?? 1, pane.shade ?? 1]);
    words.word(pane.inside ? 1 : 0);
    words.material(pane.material);
  }
  if (frame) {
    words.numbers('frame width', [frame.width]);
    words.word(frame.bars ? 1 : 0);
    words.material(frame.material);
  }
}

function packWall(words: Words, wall: WallShapeInput): void {
  const { height, base = 0, thickness = 0.25, soften = 0.24, coping } = wall;
  const sides = [wall.south ?? 'open', wall.east ?? 'open'];
  words.word(1);
  words.numbers('wall height, base, thickness and soften', [height, base, thickness, soften]);
  words.word(coping ? 1 : 0);
  words.cap(wall.cap);
  for (const what of sides) {
    words.word(typeof what === 'object' ? OPENING_SIDE : side(WALL_SIDES, what));
  }
  words.material(wall.material);
  if (coping) {
    words.material(coping);
  }
  for (const what of sides) {
    if (typeof what === 'object') {
      packOpening(words, what);
    }
  }
}

function packBlock(words: Words, block: BlockShapeInput): void {
  words.word(2);
  words.numbers('block heights', block.heights, 4);
  words.numbers('south', block.south ?? NOTHING, 2);
  words.numbers('east', block.east ?? NOTHING, 2);
  words.numbers('base', [block.base ?? 0]);
  words.numbers('shades', block.shades ?? [1, 1, 1, 1], 4);
  words.numbers('soften', [block.soften ?? 0]);
  words.word(block.wallTop ? 1 : 0);
  words.word(block.sides ? 1 : 0);
  words.cap(block.cap);
  words.material(block.material);
  if (block.sides) {
    words.material(block.sides);
  }
}

function packEave(words: Words, eave: EaveShapeInput): void {
  const { height = 0, over, fall = 0, shade = 1, trim } = eave;
  words.word(3);
  words.word(side(SHAPE_SIDES, eave.side));
  words.numbers('eave height, over and fall', [height, over, fall]);
  words.numbers('ends', eave.ends ?? NOTHING, 2);
  words.numbers('eave shade and trim height', [shade, trim?.height ?? 0]);
  words.word(trim ? 1 : 0);
  words.material(eave.material);
  if (trim) {
    words.material(trim.material);
  }
}

function packMound(words: Words, mound: MoundShapeInput): void {
  const steps = integer(mound.steps, 'steps', 1, MAXIMUM_STEPS);
  words.word(4);
  words.word(steps);
  words.numbers('relief', [mound.relief ?? 1]);
  words.numbers('repeat', mound.repeat, 2);
  words.word(mound.shades ? 1 : 0);
  words.art(mound);
  words.numbers('mound heights', mound.heights, (steps + 3) ** 2);
  if (mound.shades) {
    words.numbers('mound shades', mound.shades, (steps + 1) ** 2);
  }
}

/** Refuses a list with a hole, or with something else than objects. */
function filled<T extends object>(name: string, list: readonly T[]): readonly T[] {
  if ([...list].some((entry) => typeof entry !== 'object' || entry === null)) {
    throw new TilewrightError('invalid-argument', `${name} must hold objects only`);
  }
  return list;
}

function packRock(words: Words, rock: RockShapeInput): void {
  const { roughness = 1, base = 0, soften = 0.2, topShade = 1, around, ground = [] } = rock;
  if (!Array.isArray(around) || around.length !== 9) {
    throw new TilewrightError('invalid-argument', 'around must be nine tiles');
  }
  words.word(5);
  words.word(integer(rock.grain ?? 2, 'grain', 1, 4));
  words.numbers('rock roughness, base, soften and top shade', [roughness, base, soften, topShade]);
  words.numbers('repeat', rock.repeat, 2);
  words.numbers('margin', rock.margin ?? NOTHING, 2);
  words.numbers('dye', rock.dye ?? PLAIN, 3);
  words.numbers('limit', [rock.limit ?? BRIGHTEST]);
  if (!Array.isArray(ground) || ground.length > MAXIMUM_ROCK_GROUNDS) {
    throw new TilewrightError('invalid-argument', 'ground must be at most four pictures');
  }
  words.word(ground.length);
  words.art(rock);
  for (const art of filled('ground', ground as readonly ShapeArtInput[])) {
    words.art(art);
  }
  for (const tile of filled('around', around as readonly RockTileInput[])) {
    const kind = side(ROCK_KINDS, tile.kind ?? 'open', 'kind of tile around a rock');
    const solid = kind === ROCK_KINDS.rock || kind === ROCK_KINDS.block;
    words.word(kind | (tile.above ? 0x100 : 0) | (tile.below ? 0x200 : 0));
    words.numbers('floor and top beside a rock', [tile.floor ?? 0, (solid ? tile.top : 0) as number]);
  }
}

/** The word for the tiles that shapes are built for. */
export function tilesWord(projection: Projection): number {
  return projection.kind === 'isometric'
    ? projection.tileWidth | (projection.tileHeight << 16)
    : projection.tileSize;
}

/** Packs an object's shapes; `docs/WEB.md` documents the words. */
export function packShapes(shapes: readonly ShapeInput[], projection: Projection): Uint32Array {
  const words = new Words();
  if (shapes.length > MAXIMUM_SHAPES) {
    throw new TilewrightError('limit-exceeded', `an object holds at most ${MAXIMUM_SHAPES} shapes`);
  }
  if (shapes.length > 0) {
    words.word(tilesWord(projection));
  }
  for (const shape of shapes) {
    switch (shape.kind) {
      case 'wall':
        packWall(words, shape);
        break;
      case 'block':
        packBlock(words, shape);
        break;
      case 'eave':
        packEave(words, shape);
        break;
      case 'mound':
        packMound(words, shape);
        break;
      case 'rock':
        packRock(words, shape);
        break;
      default:
        throw new TilewrightError('invalid-argument', `unknown shape ${String((shape as ShapeInput).kind)}`);
    }
  }
  return words.finish();
}
