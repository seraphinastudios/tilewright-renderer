// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** Reads `tilewright.figure/1` files, which `docs/FIGURES.md` describes. */

import { TilewrightError } from './errors.js';
import type { DyeInput, FigurePartInput } from './figures.js';
import type { Point } from './scene.js';

const FORMAT = 'tilewright.figure/1';
const NAME = /^[a-z0-9_]{1,40}$/;
const FACINGS = 8;
const DYE_AREAS = 4;
const MAXIMUM_LIFT = 255;
const MAXIMUM_PIXELS = 4;
const MAXIMUM_LEVEL = 255;
const MAXIMUM_PARTS = 32;
const MAXIMUM_LAYERS = 32;
const MAXIMUM_SIDE = 8_192;
/** Of a texture: 16 MiB less the 12 bytes the store adds. */
const MAXIMUM_BYTES = 16 * 1024 * 1024 - 12;
const MAXIMUM_SHEETS = 4_096;
const MAXIMUM_ACTIONS = 64;
const MAXIMUM_FRAMES = 64;
const MAXIMUM_PLACES = 64;
const MAXIMUM_LOOKS = 4_096;
const MAXIMUM_POINTS = 64;
const MAXIMUM_MILLIS = 60_000;
const MODES = ['loop', 'ping-pong', 'once'] as const;
const MATERIALS = ['cloth', 'leather', 'metal'] as const;

type Material = NonNullable<DyeInput['material']>;

/** A place for an effect in one frame. */
export interface FigurePoint {
  /**
   * In a file, art pixels of the box. In a `FigureStrip`, pixels of the world to
   * the right of and down from the feet, as the `offset` of an object.
   */
  readonly x: number;
  readonly y: number;
  /** Whether it is in front of the body rather than behind it. */
  readonly front: boolean;
}

export interface FigureSheet {
  readonly size: Point;
  readonly color: string;
  readonly guide?: string;
  /** Checked, but nothing is drawn with it yet. */
  readonly relief?: string;
}

export interface FigureArea {
  readonly material: Material;
  /** As the `level` of a dye. */
  readonly level?: number;
}

export interface FigureAction {
  readonly millis: readonly number[];
  readonly mode: (typeof MODES)[number];
}

export interface PlacedPart extends FigurePartInput {
  readonly sheet: number;
  readonly at: Point;
}

/** By action, then for each facing and frame. */
export type ByFrame<T> = ReadonlyMap<string, readonly (readonly (T | null)[])[]>;

export interface FigureArt {
  /** The parts of one action and facing all lie in one sheet. */
  readonly frames: ByFrame<PlacedPart>;
  readonly points: ReadonlyMap<string, ByFrame<FigurePoint>>;
}

export interface FigurePlace {
  readonly name: string;
  /** For each facing. */
  readonly lift: readonly number[];
  readonly plain?: string;
}

export interface FigureBody {
  readonly build: string;
  readonly areas: readonly FigureArea[];
  /** Shapes it has on without being told, such as bare legs. */
  readonly wears: readonly string[];
  readonly art: FigureArt;
}

export interface FigureShape {
  /** The index of its place. */
  readonly place: number;
  readonly areas: readonly FigureArea[];
  /** Indices of other places where it replaces what is there. */
  readonly takes: readonly number[];
  /** Indices of other places where it leaves out what is there. */
  readonly hides: readonly number[];
  readonly instead?: string;
  readonly art: ReadonlyMap<string, FigureArt>;
}

export interface FigureFile {
  /** Art pixels for one pixel of the world, along each side. */
  readonly pixels: number;
  readonly frame: Point;
  readonly feet: Point;
  readonly sheets: readonly FigureSheet[];
  readonly actions: ReadonlyMap<string, FigureAction>;
  /** The action shown for one a body does not have; every body has it. */
  readonly rest: string;
  readonly places: readonly FigurePlace[];
  readonly bodies: ReadonlyMap<string, FigureBody>;
  readonly shapes: ReadonlyMap<string, FigureShape>;
}

function refuse(path: string, detail: string): never {
  throw new TilewrightError('invalid-figure', `${path} ${detail}`);
}

/** The fields of an object that may hold only `names`. */
function fields(value: unknown, path: string, names: readonly string[]): Record<string, unknown> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    refuse(path, 'must be an object');
  }
  for (const name of Object.keys(value)) {
    if (!names.includes(name)) {
      refuse(path, `has an unknown field ${JSON.stringify(name)}`);
    }
  }
  return value as Record<string, unknown>;
}

function list(value: unknown, path: string, minimum: number, maximum: number): readonly unknown[] {
  if (!Array.isArray(value) || value.length < minimum || value.length > maximum) {
    refuse(path, `must be a list of ${minimum === maximum ? '' : `${minimum} to `}${maximum}`);
  }
  return value;
}

/** An object used as a table from names to values. */
function table<T>(
  value: unknown,
  path: string,
  maximum: number,
  read: (entry: unknown, path: string) => T,
): Map<string, T> {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    refuse(path, 'must be an object');
  }
  const entries = Object.entries(value);
  if (entries.length > maximum) {
    refuse(path, `holds more than ${maximum} entries`);
  }
  return new Map(
    entries.map(([name, entry]) => [text(name, path), read(entry, `${path}.${name}`)]),
  );
}

function text(value: unknown, path: string): string {
  if (typeof value !== 'string' || !NAME.test(value)) {
    refuse(path, `holds an invalid name ${JSON.stringify(value)}`);
  }
  return value;
}

function address(value: unknown, path: string): string {
  if (typeof value !== 'string' || value === '') {
    refuse(path, 'must be an address');
  }
  return value;
}

function whole(value: unknown, path: string, minimum: number, maximum: number): number {
  if (!Number.isInteger(value) || (value as number) < minimum || (value as number) > maximum) {
    refuse(path, `must be a whole number from ${minimum} to ${maximum}`);
  }
  return value as number;
}

function finite(value: unknown, path: string): number {
  if (typeof value !== 'number' || !(Math.abs(value) <= MAXIMUM_SIDE)) {
    refuse(path, `must be a number from -${MAXIMUM_SIDE} to ${MAXIMUM_SIDE}`);
  }
  return value;
}

function choice<T extends string>(value: unknown, path: string, choices: readonly T[]): T {
  if (!choices.includes(value as T)) {
    refuse(path, `must be one of ${choices.join(', ')}`);
  }
  return value as T;
}

function size(value: unknown, path: string): Point {
  const [width, height] = list(value, path, 2, 2);
  return [whole(width, path, 1, MAXIMUM_SIDE), whole(height, path, 1, MAXIMUM_SIDE)];
}

/** Refuses a picture that no texture can hold. */
function holdable([width, height]: Point, path: string): void {
  if (width > MAXIMUM_SIDE || width * height * 4 > MAXIMUM_BYTES) {
    refuse(path, `makes ${width} × ${height} pixels, more than a texture holds`);
  }
}

/** The dye areas, each the name of its material or an object. */
function areas(value: unknown, path: string): FigureArea[] {
  return list(value ?? [], path, 0, DYE_AREAS).map((entry, index) => {
    if (typeof entry !== 'object' || entry === null) {
      return { material: choice(entry, path, MATERIALS) };
    }
    const at = `${path}[${index}]`;
    const { material, level } = fields(entry, at, ['material', 'level']);
    return {
      material: choice(material, `${at}.material`, MATERIALS),
      ...(level === undefined ? {} : { level: whole(level, `${at}.level`, 1, MAXIMUM_LEVEL) }),
    };
  });
}

/** Reads and checks a parsed figure file; throws `invalid-figure`. */
export function readFigureFile(json: unknown): FigureFile {
  const file = fields(json, 'file', [
    'format', 'pixels', 'frame', 'feet', 'sheets', 'actions', 'rest', 'places', 'bodies', 'shapes',
  ]);
  if (file.format !== FORMAT) {
    refuse('format', `must be ${FORMAT}`);
  }
  const pixels = whole(file.pixels ?? 1, 'pixels', 1, MAXIMUM_PIXELS);
  const frame = size(file.frame, 'frame');
  const [feetX, feetY] = list(file.feet, 'feet', 2, 2);
  const feet: Point = [finite(feetX, 'feet'), finite(feetY, 'feet')];

  const sheets = list(file.sheets, 'sheets', 0, MAXIMUM_SHEETS).map((entry, index) => {
    const path = `sheets[${index}]`;
    const sheet = fields(entry, path, ['size', 'color', 'guide', 'relief']);
    const bounds = size(sheet.size, `${path}.size`);
    holdable(bounds, `${path}.size`);
    return {
      size: bounds,
      color: address(sheet.color, `${path}.color`),
      ...(sheet.guide === undefined ? {} : { guide: address(sheet.guide, `${path}.guide`) }),
      ...(sheet.relief === undefined ? {} : { relief: address(sheet.relief, `${path}.relief`) }),
    };
  });

  const actions = table(file.actions, 'actions', MAXIMUM_ACTIONS, (entry, path) => {
    const action = fields(entry, path, ['millis', 'mode']);
    const millis = list(action.millis, `${path}.millis`, 1, MAXIMUM_FRAMES).map((time) =>
      whole(time, `${path}.millis`, 1, MAXIMUM_MILLIS),
    );
    holdable([millis.length * frame[0], frame[1]], `${path}.millis`);
    return { millis, mode: choice(action.mode ?? 'loop', `${path}.mode`, MODES) };
  });

  const rest = text(file.rest, 'rest');
  if (!actions.has(rest)) {
    refuse('rest', `names an unknown action ${rest}`);
  }

  const places = list(file.places, 'places', 0, MAXIMUM_PLACES).map((entry, index) => {
    const path = `places[${index}]`;
    const place = fields(entry, path, ['name', 'lift', 'plain']);
    const lifts = Array.isArray(place.lift)
      ? list(place.lift, `${path}.lift`, FACINGS, FACINGS)
      : Array<unknown>(FACINGS).fill(place.lift ?? 0);
    return {
      name: text(place.name, `${path}.name`),
      lift: lifts.map((lift) => whole(lift, `${path}.lift`, -MAXIMUM_LIFT, MAXIMUM_LIFT)),
      ...(place.plain === undefined ? {} : { plain: text(place.plain, `${path}.plain`) }),
    };
  });
  const placeIndex = new Map(places.map(({ name }, index) => [name, index]));
  if (placeIndex.size !== places.length) {
    refuse('places', 'name a place twice');
  }
  const placeAt = (value: unknown, path: string): number =>
    placeIndex.get(text(value, path)) ?? refuse(path, `names an unknown place ${String(value)}`);

  const byFrame = <T>(value: unknown, path: string, read: (entry: unknown, path: string) => T): ByFrame<T> =>
    table(value ?? {}, path, MAXIMUM_ACTIONS, (entry, at) => {
      const frames = actions.get(at.slice(path.length + 1))?.millis.length;
      if (frames === undefined) {
        refuse(at, 'is not an action of the file');
      }
      return list(entry, at, FACINGS, FACINGS).map((facing, index) =>
        facing === null
          ? Array<null>(frames).fill(null)
          : list(facing, `${at}[${index}]`, frames, frames).map((one, frame) =>
              one === null ? null : read(one, `${at}[${index}][${frame}]`),
            ),
      );
    });

  const part = (value: unknown, path: string): PlacedPart => {
    const [sheet, x, y, width, height, left, top] = list(value, path, 7, 7).map((number) =>
      whole(number, path, 0, MAXIMUM_SIDE),
    ) as [number, number, number, number, number, number, number];
    const bounds = sheets[sheet]?.size ?? refuse(path, `names an unknown sheet ${sheet}`);
    if (width === 0 || height === 0) {
      refuse(path, 'holds an empty rectangle');
    }
    if (x + width > bounds[0] || y + height > bounds[1]) {
      refuse(path, 'reaches outside its sheet');
    }
    if (left + width > frame[0] || top + height > frame[1]) {
      refuse(path, 'reaches outside the box');
    }
    return { sheet, source: [x, y], size: [width, height], at: [left, top] };
  };
  const point = (value: unknown, path: string): FigurePoint => {
    const [x, y, front] = list(value, path, 3, 3);
    return { x: finite(x, path), y: finite(y, path), front: whole(front, path, 0, 1) === 1 };
  };
  const art = (value: unknown, path: string): FigureArt => {
    const entry = fields(value, path, ['frames', 'points']);
    const frames = byFrame(entry.frames, `${path}.frames`, part);
    for (const [action, facings] of frames) {
      facings.forEach((parts, facing) => {
        if (new Set(parts.flatMap((one) => (one ? [one.sheet] : []))).size > 1) {
          refuse(`${path}.frames.${action}[${facing}]`, 'lies in more than one sheet');
        }
      });
    }
    return {
      frames,
      points: table(entry.points ?? {}, `${path}.points`, MAXIMUM_POINTS, (named, at) =>
        byFrame(named, at, point),
      ),
    };
  };

  const bodies = table(file.bodies, 'bodies', MAXIMUM_LOOKS, (entry, path) => {
    const body = fields(entry, path, ['build', 'areas', 'wears', 'art']);
    const drawn = art(body.art, `${path}.art`);
    if (!drawn.frames.has(rest)) {
      refuse(`${path}.art.frames`, `lacks the action ${rest}, which is the file's rest`);
    }
    return {
      build: text(body.build, `${path}.build`),
      areas: areas(body.areas, `${path}.areas`),
      wears: list(body.wears ?? [], `${path}.wears`, 0, MAXIMUM_PARTS).map((name) =>
        text(name, `${path}.wears`),
      ),
      art: drawn,
    };
  });
  const builds = new Set([...bodies.values()].map(({ build }) => build));
  const shapes = table(file.shapes, 'shapes', MAXIMUM_LOOKS, (entry, path) => {
    const shape = fields(entry, path, ['place', 'areas', 'takes', 'hides', 'instead', 'art']);
    const place = placeAt(shape.place, `${path}.place`);
    const others = (value: unknown, at: string): number[] =>
      list(value ?? [], at, 0, MAXIMUM_PLACES).map((name) => {
        const other = placeAt(name, at);
        return other === place ? refuse(at, 'names its own place') : other;
      });
    return {
      place,
      areas: areas(shape.areas, `${path}.areas`),
      takes: others(shape.takes, `${path}.takes`),
      hides: others(shape.hides, `${path}.hides`),
      ...(shape.instead === undefined ? {} : { instead: text(shape.instead, `${path}.instead`) }),
      art: table(shape.art, `${path}.art`, MAXIMUM_LOOKS, (drawn, at) => {
        if (!builds.has(at.slice(`${path}.art.`.length))) {
          refuse(at, 'is not the build of any body');
        }
        return art(drawn, at);
      }),
    };
  });
  for (const [name, { instead }] of shapes) {
    if (instead !== undefined && !shapes.has(instead)) {
      refuse(`shapes.${name}.instead`, `names an unknown shape ${instead}`);
    }
  }
  for (const [name, { build, wears }] of bodies) {
    for (const shape of wears) {
      if (!shapes.get(shape)?.art.has(build)) {
        refuse(`bodies.${name}.wears`, `names ${shape}, which is no shape with art for ${build}`);
      }
    }
  }
  places.forEach(({ plain }, index) => {
    if (plain !== undefined && shapes.get(plain)?.place !== index) {
      refuse(`places[${index}].plain`, `names ${plain}, which is no shape of that place`);
    }
  });
  return { pixels, frame, feet, sheets, actions, rest, places, bodies, shapes };
}

/** Somebody's look, as a page is told it. */
export interface LookInput {
  readonly body: string;
  /** `0xRRGGBB` for areas 1 to 4 of the body; `null` leaves an area as drawn. */
  readonly dyes?: readonly (number | null)[];
  /** What is on the body; at most 32. */
  readonly parts?: readonly LookPartInput[];
}

export interface LookPartInput {
  readonly shape: string;
  /** Whose `plain` shape to show if the file knows no form of `shape`. */
  readonly place?: string;
  readonly dyes?: readonly (number | null)[];
}

/** One layer of a look, once names are looked up and places are shared out. */
export interface ResolvedLayer {
  readonly name: string;
  /** Where a shape is; the body, always the first layer, has none. */
  readonly place?: string;
  readonly art: FigureArt;
  /** For each facing. */
  readonly lift: readonly number[];
  readonly dyes: readonly (DyeInput | null)[];
}

const NO_LIFT: readonly number[] = Array<number>(FACINGS).fill(0);

function dyed(
  areas: readonly FigureArea[],
  colors: readonly (number | null)[] = [],
): (DyeInput | null)[] {
  return areas.map((area, index) => {
    const color = colors[index] ?? null;
    if (color !== null && !(Number.isInteger(color) && color >= 0 && color <= 0xff_ffff)) {
      throw new TilewrightError('invalid-argument', 'a dye must be a colour from 0 to 0xffffff');
    }
    return color === null ? null : { color, ...area };
  });
}

/** The layers of a look from the first drawn, or `undefined` for an unknown body. */
export function resolveLook(file: FigureFile, look: LookInput): ResolvedLayer[] | undefined {
  const body = file.bodies.get(look.body);
  if (body === undefined) {
    return undefined;
  }
  const parts = look.parts ?? [];
  if (parts.length > MAXIMUM_PARTS) {
    throw new TilewrightError('limit-exceeded', `a look has at most ${MAXIMUM_PARTS} parts`);
  }
  const fitting = (name: string | undefined) => {
    const shape = name === undefined ? undefined : file.shapes.get(name);
    const art = shape?.art.get(body.build);
    return name !== undefined && shape && art ? { name, shape, art } : undefined;
  };
  const bare = body.wears.flatMap((name) => {
    const found = fitting(name);
    return found ? [{ ...found, colors: look.dyes, bare: true }] : [];
  });
  const named = parts.flatMap(({ shape, place, dyes }) => {
    let name = NAME.test(shape) ? shape : '';
    let found = fitting(name);
    while (!found && name.includes('_')) {
      name = name.slice(0, name.lastIndexOf('_'));
      found = fitting(name);
    }
    found ??= fitting(file.places.find(({ name }) => name === place)?.plain);
    return found ? [{ ...found, colors: dyes, bare: false }] : [];
  });
  const worn = [...bare, ...named];
  const taken = new Set(worn.flatMap(({ shape }) => shape.takes));
  const hidden = new Set(worn.flatMap(({ shape }) => shape.hides));
  const shown = worn.flatMap((part) => {
    const { place, instead } = part.shape;
    if (hidden.has(place)) {
      return [];
    }
    const found = taken.has(place) ? fitting(instead) : part;
    return found ? [{ ...part, ...found }] : [];
  });
  if (shown.length >= MAXIMUM_LAYERS) {
    throw new TilewrightError('limit-exceeded', `a look has at most ${MAXIMUM_LAYERS} layers`);
  }
  shown.sort((a, b) => Number(b.bare) - Number(a.bare) || a.shape.place - b.shape.place);
  return [
    { name: look.body, art: body.art, lift: NO_LIFT, dyes: dyed(body.areas, look.dyes) },
    ...shown.map(({ name, shape, art, colors }) => {
      const { name: place, lift } = file.places[shape.place];
      return { name, place, art, lift, dyes: dyed(shape.areas, colors) };
    }),
  ];
}
