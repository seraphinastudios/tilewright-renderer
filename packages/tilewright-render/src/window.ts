// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Sends a world the part of a large map around a point, and of that only what
 * changed: every change of walls, heights or fog works out light again.
 */

import type { LandLists } from './cover.js';
import { TilewrightError } from './errors.js';
import { type Point, integer } from './scene.js';
import type { World } from './world.js';

/** The most tiles of one rectangle that the renderer takes. */
const MAXIMUM_TILES = 1 << 22;

type Values = ArrayLike<number | null>;

export interface TileWindowOptions {
  /** Its size in tiles, each side at least 2. */
  readonly width: number;
  readonly height: number;
  /**
   * How far the followed point may be from the middle, along x or y, before the
   * window moves, in tiles; at most half its shorter side. Its origin is always
   * a multiple of this. The point is then never nearer to an edge than half a
   * side less `step`, so make a side at least the tiles in view, with what
   * reaches into view from outside it, and two steps more.
   */
  readonly step: number;
  /** The point to begin around, in tiles. */
  readonly center: Point;
}

/** A rectangle of tiles of the map. */
export interface TileArea {
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
}

/** What stops light, as in `WallsInput`: each list covers the whole window. */
export interface WindowWalls {
  /** One number a tile. */
  readonly bodies?: ArrayLike<number>;
  /** Four numbers a tile. */
  readonly sides?: ArrayLike<number>;
  /** One number a tile. */
  readonly floors?: ArrayLike<number>;
  /** One number a tile. */
  readonly rounds?: ArrayLike<number>;
}

const NOWHERE: TileArea = { origin: [0, 0], width: 0, height: 0 };

interface List {
  readonly name: string;
  readonly values: Values | undefined;
  /** How many numbers a tile has. */
  readonly each: number;
}

interface Sent {
  /** The rectangle, and an elevation. */
  readonly place: readonly number[];
  readonly lists: readonly (readonly (number | null)[] | undefined)[];
}

/** The lists of the land, and how many numbers a tile has in each. */
const LAND = [
  ['open', 1],
  ['openAbove', 1],
  ['areas', 2],
  ['second', 4],
  ['place', 4],
  ['placeAbove', 4],
] as const;

const tilesOf = ({ width, height }: TileArea): number => width * height;

/** The part of an area that lies inside another. */
function common(area: TileArea, other: TileArea): TileArea {
  const x = integer(area.origin[0], 'area x', -Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER);
  const y = integer(area.origin[1], 'area y', -Number.MAX_SAFE_INTEGER, Number.MAX_SAFE_INTEGER);
  const width = integer(area.width, 'area width', 0, Number.MAX_SAFE_INTEGER);
  const height = integer(area.height, 'area height', 0, Number.MAX_SAFE_INTEGER);
  const within = (at: number, from: number, side: number) => Math.max(from, Math.min(from + side, at));
  const [left, right] = [x, x + width].map((at) => within(at, other.origin[0], other.width)) as [number, number];
  const [top, bottom] = [y, y + height].map((at) => within(at, other.origin[1], other.height)) as [number, number];
  return { origin: [left, top], width: right - left, height: bottom - top };
}

/** The tiles of an area outside an old one, as whole rows above and below it and what is left beside it. */
function beyond(area: TileArea, [x = 0, y = 0, width = 0, height = 0]: readonly number[]): TileArea[] {
  const both = common({ origin: [x, y], width, height }, area);
  const [[left, top], [first, from]] = [area.origin, both.origin];
  const [right, end] = [first + both.width, from + both.height];
  return [
    { origin: [left, top], width: area.width, height: from - top },
    { origin: [left, end], width: area.width, height: top + area.height - end },
    { origin: [left, from], width: first - left, height: both.height },
    { origin: [right, from], width: left + area.width - right, height: both.height },
  ];
}

function finitePoint([x, y]: Point): Point {
  if (!Number.isFinite(x) || !Number.isFinite(y)) {
    throw new TilewrightError('invalid-argument', 'center must be two finite numbers');
  }
  return [x, y];
}

/**
 * A window over a map larger than the renderer should hold. It follows a point
 * in steps, so most movement leaves it where it is.
 *
 * Its setters are those of `World`, for lists that cover the window row by row:
 * `index` finds a tile's place in them. Each returns whether it sent anything,
 * which it does only if the values, or where they belong, differ from what it
 * sent last; `setCoverLand` is told what differs. It keeps copies, so lists can
 * be filled again. An `area` sends only that part of the window, for levels that
 * have few tiles; what lies outside is then as `World` describes it, for example
 * visible for fog.
 *
 * Set these things through the window only. If a submit is refused, the world
 * drops what it was sent: call `forget` and send everything again. Do the same for
 * another map.
 */
export class TileWindow {
  readonly width: number;
  readonly height: number;
  readonly #world: World;
  readonly #step: number;
  #left = 0;
  #top = 0;
  /** What was sent last, by name; null where it was taken away. */
  readonly #sent = new Map<string, Sent | null>();
  /** Takes away each thing that was ever sent, by name; a refused submit may have kept it. */
  readonly #removals = new Map<string, () => unknown>();

  constructor(world: World, options: TileWindowOptions) {
    this.#world = world;
    this.width = integer(options.width, 'width', 2, MAXIMUM_TILES);
    this.height = integer(options.height, 'height', 2, MAXIMUM_TILES);
    if (this.size > MAXIMUM_TILES) {
      throw new TilewrightError('limit-exceeded', `a window holds at most ${MAXIMUM_TILES} tiles`);
    }
    this.#step = integer(options.step, 'step', 1, Math.floor(Math.min(this.width, this.height) / 2));
    this.#move(finitePoint(options.center));
  }

  /** Its first tile. */
  get origin(): Point {
    return [this.#left, this.#top];
  }

  /** How many tiles it has. */
  get size(): number {
    return this.width * this.height;
  }

  /**
   * Follows a point; returns whether the window moved. Fill and send every list
   * again then: places in them now belong to other tiles.
   */
  follow(center: Point): boolean {
    const [x, y] = finitePoint(center);
    const near = (from: number, side: number, at: number) => Math.abs(at - from - side / 2) <= this.#step;
    if (near(this.#left, this.width, x) && near(this.#top, this.height, y)) {
      return false;
    }
    this.#move([x, y]);
    return true;
  }

  /** The place in row order of the tile at a point, or -1 outside the window. */
  index(x: number, y: number): number {
    const [column, row] = [Math.floor(x) - this.#left, Math.floor(y) - this.#top];
    return column >= 0 && row >= 0 && column < this.width && row < this.height ? row * this.width + column : -1;
  }

  /** The heights of level 0; `null` where there is no ground. */
  setHeights(values: ArrayLike<number | null>, area?: TileArea): boolean {
    const none = () => this.#world.setHeights({ ...NOWHERE, values: [] });
    return this.#send('heights', none, area, 0, [{ name: 'values', values, each: 1 }], (place, [heights]) =>
      this.#world.setHeights({ ...place, values: heights as Values }),
    );
  }

  /** Another level: its elevation and, unless it is flat, its heights. `null` removes it. */
  setLevel(
    level: number,
    input: { readonly elevation: number; readonly values?: ArrayLike<number | null> } | null,
    area?: TileArea,
  ): boolean {
    const name = `level ${level}`;
    const none = () => this.#world.setLevel(level, null);
    if (input === null) {
      return this.#remove(name, none);
    }
    const { elevation, values } = input;
    return this.#send(name, none, area, elevation, [{ name: 'values', values, each: 1 }], (place, [heights]) =>
      this.#world.setLevel(level, { elevation, ...(heights && { heights: { ...place, values: heights } }) }),
    );
  }

  /** What the viewer knows of a level, as in `FogInput`; `null` makes all of it visible. */
  setFog(level: number, tiles: ArrayLike<number> | null, area?: TileArea): boolean {
    const name = `fog ${level}`;
    const none = () => this.#world.setFog(level, null);
    if (tiles === null) {
      return this.#remove(name, none);
    }
    return this.#send(name, none, area, 0, [{ name: 'tiles', values: tiles, each: 1 }], (place, [fog]) =>
      this.#world.setFog(level, { ...place, tiles: fog as ArrayLike<number> }),
    );
  }

  /** What stops light on a level; `null` removes its walls. */
  setWalls(level: number, walls: WindowWalls | null, area?: TileArea): boolean {
    const name = `walls ${level}`;
    const none = () => this.#world.setWalls(level, null);
    if (walls === null) {
      return this.#remove(name, none);
    }
    const lists = [
      { name: 'bodies', values: walls.bodies, each: 1 },
      { name: 'sides', values: walls.sides, each: 4 },
      { name: 'floors', values: walls.floors, each: 1 },
      { name: 'rounds', values: walls.rounds, each: 1 },
    ];
    return this.#send(name, none, area, 0, lists, (place, [bodies, sides, floors, rounds]) =>
      this.#world.setWalls(level, { ...place, bodies, sides, floors, rounds } as TileArea & WindowWalls),
    );
  }

  /** How much ambient light reaches a level, as in `AmbientInput`; `null` for all of it everywhere. */
  setAmbient(level: number, tiles: ArrayLike<number> | null, area?: TileArea): boolean {
    const name = `ambient ${level}`;
    const none = () => this.#world.setAmbient(level, null);
    if (tiles === null) {
      return this.#remove(name, none);
    }
    return this.#send(name, none, area, 0, [{ name: 'tiles', values: tiles, each: 3 }], (place, [shares]) =>
      this.#world.setAmbient(level, { ...place, tiles: shares as ArrayLike<number> }),
    );
  }

  /**
   * Where something can lie on a level, as in `LandLists`; `null` for nowhere.
   *
   * The land has too many numbers to compare on every step, so say which tiles are
   * other than when you sent it last: `changed` lists where they are on the map, and
   * the window adds those that came into it. `[]` stands for none. Without `changed`
   * all of the land is sent.
   */
  setCoverLand(level: number, land: LandLists | null, changed?: readonly TileArea[], area?: TileArea): boolean {
    const name = `land ${level}`;
    const none = () => this.#world.setCoverLand(level, null);
    if (land === null) {
      return this.#remove(name, none);
    }
    const lists = LAND.map(([list, each]) => ({ name: list, values: land[list], each }));
    this.#sized(lists);
    const inside = this.#inside(area ?? { origin: this.origin, width: this.width, height: this.height });
    const cut = (part: TileArea) => {
      const cuts = lists.flatMap((list) => (list.values ? [[list.name, this.#cut(list, part)]] : []));
      return { ...part, ...(Object.fromEntries(cuts) as LandLists) };
    };
    const last = this.#sent.get(name)?.place;
    const place = [...inside.origin, inside.width, inside.height, 0];
    const parts = last && changed && [...beyond(inside, last), ...changed.map((tiles) => common(tiles, inside))].filter(tilesOf);
    if (parts?.length === 0 && place.every((value, at) => value === last?.[at])) {
      return false;
    }
    if (parts && parts.reduce((sum, part) => sum + tilesOf(part), 0) < tilesOf(inside)) {
      // Without new tiles, the land still has another area.
      const sent = parts.length > 0 ? parts : [{ ...inside, width: 0, height: 0 }];
      this.#world.setCoverPart(level, sent.map((part) => ({ ...cut(part), area: inside })));
    } else {
      this.#world.setCoverLand(level, cut(inside));
    }
    this.#sent.set(name, { place, lists: [] });
    this.#removals.set(name, none);
    return true;
  }

  /**
   * Starts anew, after a refused submit or for another map: takes away all that
   * the window ever sent, so that nothing of it stays unless it is sent again
   * before the next submit. Objects on levels that go have to go too.
   */
  forget(): void {
    this.#sent.clear();
    for (const remove of this.#removals.values()) {
      remove();
    }
  }

  #move([x, y]: Point): void {
    const snap = (at: number, side: number) => Math.round((at - side / 2) / this.#step) * this.#step + 0; // Never -0.
    this.#left = snap(x, this.width);
    this.#top = snap(y, this.height);
  }

  #remove(name: string, none: () => unknown): boolean {
    if (this.#sent.get(name) === null) {
      return false;
    }
    none();
    this.#sent.set(name, null);
    this.#removals.set(name, none);
    return true;
  }

  /** The part of an area inside the window. */
  #inside(area: TileArea): TileArea {
    return common(area, { origin: this.origin, width: this.width, height: this.height });
  }

  #sized(lists: readonly List[]): void {
    for (const { name: list, values, each } of lists) {
      if (values && values.length !== this.size * each) {
        throw new TilewrightError('invalid-argument', `${list} must hold ${this.size * each} entries, for the whole window`);
      }
    }
  }

  #send(
    name: string,
    none: () => unknown,
    area: TileArea | undefined,
    elevation: number,
    lists: readonly List[],
    apply: (place: TileArea, lists: readonly (Values | undefined)[]) => unknown,
  ): boolean {
    this.#sized(lists);
    // Without any values there is no place for them, and nothing to send when the window moves.
    const inside = lists.every(({ values }) => !values)
      ? NOWHERE
      : this.#inside(area ?? { origin: this.origin, width: this.width, height: this.height });
    const place = [...inside.origin, inside.width, inside.height, elevation];
    const last = this.#sent.get(name);
    if (
      last?.place.every((value, at) => value === place[at]) &&
      lists.every((list, at) => this.#same(list, inside, last.lists[at]))
    ) {
      return false;
    }
    const cut = lists.map((list) => this.#cut(list, inside));
    apply(inside, cut);
    // Only once the world has taken them.
    this.#sent.set(name, { place, lists: cut });
    this.#removals.set(name, none);
    return true;
  }

  /** Where row `y` of an area begins in a list of the window's tiles. */
  #row(area: TileArea, y: number, each: number): number {
    return ((area.origin[1] - this.#top + y) * this.width + area.origin[0] - this.#left) * each;
  }

  #same({ values, each }: List, area: TileArea, last: Values | undefined): boolean {
    if (!values || !last) {
      return !values && !last;
    }
    const length = area.width * each;
    for (let y = 0; y < area.height; y += 1) {
      const [from, to] = [this.#row(area, y, each), y * length];
      for (let at = 0; at < length; at += 1) {
        if (values[from + at] !== last[to + at]) {
          return false;
        }
      }
    }
    return true;
  }

  /** Copies an area's values as they are: the world checks them. */
  #cut({ values, each }: List, area: TileArea): (number | null)[] | undefined {
    if (!values) {
      return undefined;
    }
    const length = area.width * each;
    const out = new Array<number | null>(length * area.height);
    for (let y = 0; y < area.height; y += 1) {
      const [from, to] = [this.#row(area, y, each), y * length];
      for (let at = 0; at < length; at += 1) {
        out[to + at] = values[from + at] as number | null;
      }
    }
    return out;
  }
}
