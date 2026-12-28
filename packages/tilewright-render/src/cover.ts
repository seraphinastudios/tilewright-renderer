// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * What lies on the ground, the roofs and the walls of a world, such as snow, ash
 * or sand, and where it can lie, packed as the bindings take it. See `docs/WEB.md`.
 */

import { TilewrightError } from './errors.js';
import { type Point, integer } from './scene.js';

/** How much lies in one area, 0 to 255 each: where it gathers least, and most. */
export interface CoverAmountInput {
  readonly least: number;
  readonly most: number;
}

/**
 * How a kind of surface is covered. Each of its points fills once more lies there
 * than its own threshold, the sum of three parts: soft patches, the joints of the
 * art, and a fine grain. The three shares say how much each counts and add up to
 * 178.
 */
export interface CoverKindInput {
  /** How much of what falls stays on it: 255, the default, for all. With less it is covered later. */
  readonly holds?: number;
  /**
   * What fills first: the `dark` texels of its art, the dark `rows` across it, as
   * between rows of roof tiles, or `none`, the default, for art without joints.
   */
  readonly joints?: 'none' | 'dark' | 'rows';
  /** By default 100 without joints, 40 with dark ones and 24 with rows. */
  readonly patchShare?: number;
  /** By default 0 without joints, where it must be 0, 122 with dark ones and 126 with rows. */
  readonly jointShare?: number;
  /** By default 78 without joints, 16 with dark ones and 28 with rows. */
  readonly grainShare?: number;
  /**
   * How much more than its threshold must lie on a point before it loses the
   * colour of the rim, which makes edges look soft, 0 to 255; 24 by default. At
   * 255 all of it stays in that colour.
   */
  readonly soft?: number;
  /** How trodden what lies there is, from 0, the default, to 255 for the `pressed` colour. */
  readonly trodden?: number;
}

/** The colours of what lies, each as `#rrggbb`. Those left out are those of snow. */
export interface CoverLookInput {
  /** Where little lies, such as at its edges. */
  readonly rim?: string;
  readonly body?: string;
  /** Where much lies. */
  readonly deep?: string;
  /** What `body` turns into where it is trodden. */
  readonly pressed?: string;
}

/**
 * Where something can lie, row by row, with numbers from 0 to 255. Corners run
 * from the tile's first one along x: (x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1).
 * Give the common corner of neighbours the same number in each.
 */
export interface LandLists {
  /**
   * How far the sky reaches the level's own ground, one number a tile, from 0,
   * under a roof, to 255, the default; `null` for a tile that the viewer knows
   * nothing of. What you say of a tile in view must not depend on one that is not.
   */
  readonly open?: ArrayLike<number | null>;
  /** The same for roofs and for further surfaces such as bridges; 255 by default. */
  readonly openAbove?: ArrayLike<number>;
  /** The two areas whose amounts mix here, 0 to 7, two numbers a tile; 0 by default. */
  readonly areas?: ArrayLike<number>;
  /** How much of the second area counts at each corner, four numbers a tile; 0 by default. */
  readonly second?: ArrayLike<number>;
  /**
   * Where each corner lies between the least of its areas, at 0, and the most, at
   * 255, four numbers a tile; 128 by default. More gathers beside walls.
   */
  readonly place?: ArrayLike<number>;
  /** The same for roofs and further surfaces. */
  readonly placeAbove?: ArrayLike<number>;
}

/** The land of a level: a rectangle of tiles. Nothing lies outside it. */
export interface CoverLandInput extends LandLists {
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
}

/** New tiles for a level that has land. Its lists are those of the new tiles. */
export interface CoverPartInput extends CoverLandInput {
  /**
   * All tiles of the level's land from now on. Those outside it are forgotten, and
   * nothing lies on those that come to it unless a part has them.
   */
  readonly area: { readonly origin: Point; readonly width: number; readonly height: number };
}

const AREAS = 8;
const MAXIMUM_KINDS = 15;
const CLOSED = 178;
const UNKNOWN = 255;
/** Bytes of a tile of land. */
export const LAND_BYTES = 16;
const SHARES = {
  none: [0, 100, 0, 78],
  dark: [1, 40, 122, 16],
  rows: [2, 24, 126, 28],
} as const;
const SNOW: Required<CoverLookInput> = { rim: '#c6cfdb', body: '#d3dae4', deep: '#dce2eb', pressed: '#b0b0b2' };

interface Kind {
  /** Its place among all, from 0. */
  readonly place: number;
  readonly bytes: readonly number[];
}

function refuse(message: string): never {
  throw new TilewrightError('invalid-argument', message);
}

function byte(value: number, name: string): number {
  return integer(value, name, 0, 255);
}

function color(value: unknown, name: string): number[] {
  if (typeof value !== 'string' || !/^#[0-9a-f]{6}$/i.test(value)) {
    return refuse(`${name} must be a color as #rrggbb`);
  }
  return [1, 3, 5].map((at) => Number.parseInt(value.slice(at, at + 2), 16));
}

function kindBytes(name: string, kind: CoverKindInput): readonly number[] {
  const { holds = 255, joints = 'none', soft = 24, trodden = 0 } = kind;
  if (!Object.hasOwn(SHARES, joints)) {
    return refuse(`unknown joints ${String(joints)} of ${name}`);
  }
  const [number, patches, dark, fine] = SHARES[joints];
  const { patchShare = patches, jointShare = dark, grainShare = fine } = kind;
  const shares = [patchShare, jointShare, grainShare].map((share) => byte(share, `share of ${name}`));
  if (shares.reduce((sum, share) => sum + share, 0) !== CLOSED) {
    return refuse(`the three shares of ${name} must add up to ${CLOSED}`);
  }
  if (joints === 'none' && jointShare !== 0) {
    return refuse(`${name} has no joints to take a share`);
  }
  return [byte(holds, 'holds'), number, ...shares, byte(soft, 'soft'), byte(trodden, 'trodden')];
}

/**
 * How much lies on a world, on what kinds of surface, and how it looks. Each change
 * makes a new one, so that a refused submit can go back to the one before.
 */
export class CoverState {
  static readonly none = new CoverState(undefined, new Map(), SNOW);

  private constructor(
    private readonly amounts: readonly number[] | undefined,
    private readonly kinds: ReadonlyMap<string, Kind>,
    private readonly look: Required<CoverLookInput>,
  ) {}

  withAmounts(amounts: readonly CoverAmountInput[] | null): CoverState {
    if (amounts === null) {
      return new CoverState(undefined, this.kinds, this.look);
    }
    if (amounts.length > AREAS) {
      throw new TilewrightError('limit-exceeded', `cover has at most ${AREAS} areas`);
    }
    const flat = Array.from(amounts, ({ least, most }) => [byte(least, 'least'), byte(most, 'most')]).flat();
    return new CoverState([...flat, ...new Array<number>(AREAS * 2 - flat.length).fill(0)], this.kinds, this.look);
  }

  withKinds(added: Readonly<Record<string, CoverKindInput>>): CoverState {
    const kinds = new Map(this.kinds);
    for (const [name, kind] of Object.entries(added)) {
      const place = kinds.get(name)?.place ?? kinds.size;
      kinds.set(name, { place, bytes: kindBytes(name, kind) });
    }
    if (kinds.size > MAXIMUM_KINDS) {
      throw new TilewrightError('limit-exceeded', `a world has at most ${MAXIMUM_KINDS} kinds of surface for cover`);
    }
    return new CoverState(this.amounts, kinds, this.look);
  }

  withLook(given: CoverLookInput): CoverState {
    const { rim = SNOW.rim, body = SNOW.body, deep = SNOW.deep, pressed = SNOW.pressed } = given;
    const look = { rim, body, deep, pressed };
    for (const [name, value] of Object.entries(look)) color(value, name);
    return new CoverState(this.amounts, this.kinds, look);
  }

  /** The number of a kind in an object's record, or 0 for an object without one. */
  kind(name: string | undefined): number {
    if (name === undefined) {
      return 0;
    }
    const kind = this.kinds.get(name);
    return kind ? kind.place + 1 : refuse(`unknown kind of surface ${String(name)}: setCoverKinds comes first`);
  }

  /** As the bindings take it, or undefined if nothing lies. */
  packed(): Uint8Array | undefined {
    if (!this.amounts) {
      return undefined;
    }
    const { rim, body, deep, pressed } = this.look;
    const look = [rim, body, deep, pressed].flatMap((value) => color(value, 'color'));
    // A map keeps the order in which kinds were added, which is that of their places.
    const kinds = [...this.kinds.values()].flatMap((kind) => kind.bytes);
    return Uint8Array.from([...this.amounts, ...look, ...kinds]);
  }
}

/** Checks a number of a tile. */
function checked(value: unknown, name: string, highest: number): number {
  // Quick to see for the numbers that pass; `integer` names what is wrong.
  return typeof value === 'number' && (value & 0xff) === value && value <= highest
    ? value
    : integer(value as number, name, 0, highest);
}

/** Packs `count` tiles of land, all lists of a tile together. */
export function packLand(lists: LandLists, count: number): Uint8Array {
  const { open, openAbove, areas, second, place, placeAbove } = lists;
  const tiles = new Uint8Array(count * LAND_BYTES);
  const sized = (from: ArrayLike<unknown> | undefined, name: string, each: number): void => {
    if (from && from.length !== count * each) {
      refuse(`${name} must hold ${count * each} entries`);
    }
  };
  const put = (
    from: ArrayLike<number> | undefined,
    name: string,
    first: number,
    each: number,
    otherwise: number,
    highest = 255,
  ): void => {
    sized(from, name, each);
    if (!from && otherwise === 0) return;
    for (let tile = 0; tile < count; tile += 1) {
      for (let part = 0; part < each; part += 1) {
        const value = from ? checked(from[tile * each + part], name, highest) : otherwise;
        tiles[tile * LAND_BYTES + first + part] = value;
      }
    }
  };
  sized(open, 'open', 1);
  put(openAbove, 'openAbove', 1, 1, 255);
  put(areas, 'areas', 2, 2, 0, AREAS - 1);
  put(second, 'second', 4, 4, 0);
  put(place, 'place', 8, 4, 128);
  put(placeAbove, 'placeAbove', 12, 4, 128);
  for (let tile = 0; tile < count; tile += 1) {
    const [at, value] = [tile * LAND_BYTES, open ? open[tile] : 255];
    if (value === null) {
      tiles.fill(0, at, at + LAND_BYTES);
      tiles[at + 2] = UNKNOWN;
    } else {
      tiles[at] = checked(value, 'open', 255);
    }
  }
  return tiles;
}
