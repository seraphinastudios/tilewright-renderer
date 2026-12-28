// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** Reads `tilewright.figure/1` files and their parts, which `docs/FIGURES.md` describes. */

import { TilewrightError } from './errors.js';
import type { DyeInput, FigurePartInput } from './figures.js';
import type { Point } from './scene.js';

const FORMAT = 'tilewright.figure/1';
const PART_FORMAT = 'tilewright.figure-part/1';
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
const MAXIMUM_FILES = 4_096;
const MAXIMUM_POINTS = 64;
const MAXIMUM_MILLIS = 60_000;
const MODES = ['loop', 'ping-pong', 'once'] as const;
const AGE_GROUPS = ['child', 'teen', 'adult'] as const;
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

/** A body is of one; shapes and actions are for one or more. */
export type AgeGroup = (typeof AGE_GROUPS)[number];

/** What a page and a game's checks may want to know of a body. */
export interface FigureBodyInfo {
  readonly ageGroup: AgeGroup;
  /** Whether a player may choose it; never for a child or a teen. */
  readonly playable: boolean;
}

export interface FigureAction {
  readonly millis: readonly number[];
  readonly mode: (typeof MODES)[number];
  readonly ageGroups: readonly AgeGroup[];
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
  /** The sheets it is drawn from. */
  readonly used: ReadonlySet<number>;
  /**
   * For art that is like another's, whose `frames` and `points` these are: the
   * sheet to take instead of each that they name.
   */
  readonly sheets?: ReadonlyMap<number, number>;
}

export interface FigurePlace {
  readonly name: string;
  /** For each facing. */
  readonly lift: readonly number[];
  readonly plain?: string;
}

export interface FigureBody extends FigureBodyInfo {
  readonly build: string;
  readonly areas: readonly FigureArea[];
  /** Shapes it has on without being told, such as bare legs. */
  readonly wears: readonly string[];
  readonly art: FigureArt;
}

export interface FigureShape {
  /** The index of its place. */
  readonly place: number;
  readonly ageGroups: readonly AgeGroup[];
  readonly areas: readonly FigureArea[];
  /** Indices of other places where it replaces what is there. */
  readonly takes: readonly number[];
  /** Indices of other places where it leaves out what is there. */
  readonly hides: readonly number[];
  readonly instead?: string;
  readonly art: ReadonlyMap<string, FigureArt>;
}

/** A file with further shapes, as the figure file lists it. */
export interface FigurePartFile {
  readonly file: string;
  /** The names of all its shapes, and the index of the place of each. */
  readonly shapes: ReadonlyMap<string, number>;
}

/** What a part adds to its figure file. */
export interface FigurePart {
  readonly sheets: readonly FigureSheet[];
  readonly shapes: ReadonlyMap<string, FigureShape>;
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
  /** Its own, and those of each part once that is added. */
  readonly shapes: Map<string, FigureShape>;
  /** By the name of each shape that is in a part, read or not. */
  readonly parts: ReadonlyMap<string, FigurePartFile>;
  /** The same by label, with those that have no shapes. */
  readonly partFiles: ReadonlyMap<string, FigurePartFile>;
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
    const name = typeof value === 'string' ? JSON.stringify(value) : `of type ${typeof value}`;
    refuse(path, `holds an invalid name ${name}`);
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

/** Whom a shape or an action is for: adults only, unless it says so. */
function ageGroups(value: unknown = ['adult'], path: string): AgeGroup[] {
  return list(value, path, 1, AGE_GROUPS.length).map((group) =>
    choice(group, path, AGE_GROUPS),
  );
}

/** Refuses art for an action that is not for the age group of its body or build. */
function checkActions(
  { frames, points }: FigureArt,
  group: AgeGroup,
  actions: ReadonlyMap<string, FigureAction>,
  path: string,
): void {
  for (const [name, byAction] of [['frames', frames] as const, ...points]) {
    for (const action of byAction.keys()) {
      if (!actions.get(action)?.ageGroups.includes(group)) {
        const at = byAction === frames ? name : `points.${name}`;
        refuse(`${path}.${at}.${action}`, `is of an action that is not for the age group ${group}`);
      }
    }
  }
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

function readSheets(value: unknown): FigureSheet[] {
  return list(value, 'sheets', 0, MAXIMUM_SHEETS).map((entry, index) => {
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
}

type PlaceAt = (value: unknown, path: string) => number;

/** Reads the name of a place as its index. */
function placeReader(places: readonly FigurePlace[]): PlaceAt {
  const indices = new Map(places.map(({ name }, index) => [name, index]));
  return (value, path) => {
    const name = text(value, path);
    return indices.get(name) ?? refuse(path, `names an unknown place ${name}`);
  };
}

type ReadArt = (value: unknown, path: string) => FigureArt;

/** What art is read for: its figure file, and the sheets its rectangles count. */
interface ArtOwner {
  readonly frame: Point;
  readonly actions: ReadonlyMap<string, FigureAction>;
  readonly sheets: readonly FigureSheet[];
  /** How many sheets of the file and other parts lie before these. */
  readonly first?: number;
}

function artReader({ frame, actions, sheets, first = 0 }: ArtOwner): ReadArt {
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
    return { sheet: first + sheet, source: [x, y], size: [width, height], at: [left, top] };
  };
  const point = (value: unknown, path: string): FigurePoint => {
    const [x, y, front] = list(value, path, 3, 3);
    return { x: finite(x, path), y: finite(y, path), front: whole(front, path, 0, 1) === 1 };
  };
  return (value, path) => {
    const entry = fields(value, path, ['frames', 'points']);
    const frames = byFrame(entry.frames, `${path}.frames`, part);
    const used = new Set<number>();
    for (const [action, facings] of frames) {
      facings.forEach((parts, facing) => {
        const own = new Set(parts.flatMap((one) => (one ? [one.sheet] : [])));
        if (own.size > 1) {
          refuse(`${path}.frames.${action}[${facing}]`, 'lies in more than one sheet');
        }
        own.forEach((sheet) => used.add(sheet));
      });
    }
    return {
      frames,
      used,
      points: table(entry.points ?? {}, `${path}.points`, MAXIMUM_POINTS, (named, at) =>
        byFrame(named, at, point),
      ),
    };
  };
}

/** Art that is to be like that of another shape. */
interface Likeness {
  readonly like: string;
  readonly path: string;
  readonly sheets: ReadonlyMap<number, number>;
}

interface ShapesOwner {
  readonly sheets: readonly FigureSheet[];
  readonly first?: number;
  readonly placeAt: PlaceAt;
  readonly actions: ReadonlyMap<string, FigureAction>;
  readonly builds: ReadonlyMap<string, AgeGroup>;
  readonly art: ReadArt;
}

function readShapes(
  value: unknown,
  { sheets, first = 0, placeAt, actions, builds, art }: ShapesOwner,
): Map<string, FigureShape> {
  const likeness = (value: unknown, path: string): Likeness | undefined => {
    if (typeof value !== 'object' || value === null || !('like' in value)) {
      return undefined;
    }
    const entry = fields(value, path, ['like', 'sheets']);
    const numbers = table(entry.sheets, `${path}.sheets`, MAXIMUM_SHEETS, (number, at) =>
      whole(number, at, 0, sheets.length - 1),
    );
    const other = new Map<number, number>();
    for (const [name, number] of numbers) {
      const at = `${path}.sheets.${name}`;
      const from = sheets[Number(name)];
      if (String(Number(name)) !== name || from === undefined) {
        refuse(at, 'is not the number of a sheet');
      }
      const { size } = sheets[number];
      if (from.size[0] !== size[0] || from.size[1] !== size[1]) {
        refuse(at, `names sheet ${number}, which has another size`);
      }
      other.set(first + Number(name), first + number);
    }
    return { like: text(entry.like, `${path}.like`), path, sheets: other };
  };
  const shapes = table(value, 'shapes', MAXIMUM_LOOKS, (entry, path) => {
    const shape = fields(entry, path, [
      'place', 'age_groups', 'areas', 'takes', 'hides', 'instead', 'art',
    ]);
    const place = placeAt(shape.place, `${path}.place`);
    const groups = ageGroups(shape.age_groups, `${path}.age_groups`);
    const others = (value: unknown, at: string): number[] =>
      list(value ?? [], at, 0, MAXIMUM_PLACES).map((name) => {
        const other = placeAt(name, at);
        return other === place ? refuse(at, 'names its own place') : other;
      });
    return {
      place,
      ageGroups: groups,
      areas: areas(shape.areas, `${path}.areas`),
      takes: others(shape.takes, `${path}.takes`),
      hides: others(shape.hides, `${path}.hides`),
      ...(shape.instead === undefined ? {} : { instead: text(shape.instead, `${path}.instead`) }),
      art: table<FigureArt | Likeness>(shape.art, `${path}.art`, MAXIMUM_LOOKS, (drawn, at) => {
        const group = builds.get(at.slice(`${path}.art.`.length));
        if (group === undefined) {
          refuse(at, 'is not the build of any body');
        }
        if (!groups.includes(group)) {
          refuse(at, `is for the age group ${group}, which its age_groups do not name`);
        }
        return likeness(drawn, at) ?? art(drawn, at);
      }),
    };
  });
  const alike = (build: string, { like, path, sheets: other }: Likeness): FigureArt => {
    const found = shapes.get(like)?.art.get(build);
    if (found === undefined || 'like' in found) {
      const lack = `names ${like}, which has no art of its own for ${build} in this file`;
      refuse(`${path}.like`, lack);
    }
    const { frames, points, used } = found;
    if (used.size !== other.size || [...used].some((sheet) => !other.has(sheet))) {
      refuse(`${path}.sheets`, `must name a sheet for each that ${like} uses, and no other`);
    }
    return { frames, points, used: new Set(other.values()), sheets: other };
  };
  return new Map(
    [...shapes].map(([name, shape]) => {
      const drawn = [...shape.art].map(
        ([build, one]) => [build, 'like' in one ? alike(build, one) : one] as const,
      );
      for (const [build, art] of drawn) {
        checkActions(art, builds.get(build) as AgeGroup, actions, `shapes.${name}.art.${build}`);
      }
      return [name, { ...shape, art: new Map(drawn) }];
    }),
  );
}

/** Reads and checks a parsed figure file; throws `invalid-figure`. */
export function readFigureFile(json: unknown): FigureFile {
  const file = fields(json, 'file', [
    'format', 'pixels', 'frame', 'feet', 'sheets', 'actions', 'rest', 'places', 'bodies', 'shapes',
    'parts',
  ]);
  if (file.format !== FORMAT) {
    refuse('format', `must be ${FORMAT}`);
  }
  const pixels = whole(file.pixels ?? 1, 'pixels', 1, MAXIMUM_PIXELS);
  const frame = size(file.frame, 'frame');
  const [feetX, feetY] = list(file.feet, 'feet', 2, 2);
  const feet: Point = [finite(feetX, 'feet'), finite(feetY, 'feet')];

  const sheets = readSheets(file.sheets);
  const actions = table(file.actions, 'actions', MAXIMUM_ACTIONS, (entry, path) => {
    const action = fields(entry, path, ['millis', 'mode', 'age_groups']);
    const millis = list(action.millis, `${path}.millis`, 1, MAXIMUM_FRAMES).map((time) =>
      whole(time, `${path}.millis`, 1, MAXIMUM_MILLIS),
    );
    holdable([millis.length * frame[0], frame[1]], `${path}.millis`);
    return {
      millis,
      mode: choice(action.mode ?? 'loop', `${path}.mode`, MODES),
      ageGroups: ageGroups(action.age_groups, `${path}.age_groups`),
    };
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
  if (new Set(places.map(({ name }) => name)).size !== places.length) {
    refuse('places', 'name a place twice');
  }
  const placeAt = placeReader(places);

  const art = artReader({ frame, actions, sheets });
  const bodies = table(file.bodies, 'bodies', MAXIMUM_LOOKS, (entry, path) => {
    const body = fields(entry, path, ['build', 'age_group', 'playable', 'areas', 'wears', 'art']);
    // Not for `null`, which may come from a mistake: that must not make an adult.
    const { age_group: group = 'adult', playable = true } = body;
    const ageGroup = choice(group, `${path}.age_group`, AGE_GROUPS);
    if (typeof playable !== 'boolean') {
      refuse(`${path}.playable`, 'must be true or false');
    }
    const drawn = art(body.art, `${path}.art`);
    if (!drawn.frames.has(rest)) {
      refuse(`${path}.art.frames`, `lacks the action ${rest}, which is the file's rest`);
    }
    checkActions(drawn, ageGroup, actions, `${path}.art`);
    if (ageGroup !== 'adult') {
      if (playable) {
        refuse(`${path}.playable`, `must be false for the age group ${ageGroup}`);
      }
      // It is drawn dressed, so that nothing can take its clothes away.
      if (body.wears !== undefined) {
        refuse(`${path}.wears`, `must be left out for the age group ${ageGroup}`);
      }
      // Nothing at all is a facing that it does not have.
      const gaps = (parts: readonly unknown[]) =>
        parts.includes(null) && parts.some((one) => one !== null);
      for (const [action, facings] of drawn.frames) {
        if (facings.some(gaps)) {
          refuse(`${path}.art.frames.${action}`, 'must show the body in every frame of a facing');
        }
      }
    }
    return {
      build: text(body.build, `${path}.build`),
      ageGroup,
      playable,
      areas: areas(body.areas, `${path}.areas`),
      wears: list(body.wears ?? [], `${path}.wears`, 0, MAXIMUM_PARTS).map((name) =>
        text(name, `${path}.wears`),
      ),
      art: drawn,
    };
  });
  const builds = new Map<string, AgeGroup>();
  for (const [name, { build, ageGroup }] of bodies) {
    if ((builds.get(build) ?? ageGroup) !== ageGroup) {
      refuse(`bodies.${name}.build`, `is ${build}, as of a body of another age group`);
    }
    builds.set(build, ageGroup);
  }
  const shapes = readShapes(file.shapes, { sheets, placeAt, actions, builds, art });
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
  const parts = new Map<string, FigurePartFile>();
  const partFiles = table(file.parts ?? {}, 'parts', MAXIMUM_FILES, (entry, path) => {
    const part = fields(entry, path, ['file', 'shapes']);
    const listed = {
      file: address(part.file, `${path}.file`),
      shapes: table(part.shapes, `${path}.shapes`, MAXIMUM_LOOKS, placeAt),
    };
    for (const name of listed.shapes.keys()) {
      if (shapes.has(name) || parts.has(name)) {
        refuse(`${path}.shapes.${name}`, 'is in the file or another part already');
      }
      parts.set(name, listed);
    }
    return listed;
  });
  if (shapes.size + parts.size > MAXIMUM_LOOKS) {
    refuse('parts', `make more than ${MAXIMUM_LOOKS} shapes with those of the file`);
  }
  places.forEach(({ plain }, index) => {
    if (
      plain !== undefined &&
      (shapes.get(plain)?.place ?? parts.get(plain)?.shapes.get(plain)) !== index
    ) {
      refuse(`places[${index}].plain`, `names ${plain}, which is no shape of that place`);
    }
  });
  return { pixels, frame, feet, sheets, actions, rest, places, bodies, shapes, parts, partFiles };
}

/**
 * Reads and checks a parsed part of a figure file, whose sheets count from
 * `first`; throws `invalid-figure`. What other parts hold does not matter.
 */
export function readFigurePart(
  json: unknown,
  file: FigureFile,
  listed: FigurePartFile,
  first: number,
): FigurePart {
  const part = fields(json, 'part', ['format', 'pixels', 'frame', 'feet', 'sheets', 'shapes']);
  if (part.format !== PART_FORMAT) {
    refuse('format', `must be ${PART_FORMAT}`);
  }
  if ((part.pixels ?? 1) !== file.pixels) {
    refuse('pixels', `must be ${file.pixels}, as in the figure file`);
  }
  for (const name of ['frame', 'feet'] as const) {
    const [x, y] = list(part[name], name, 2, 2);
    if (x !== file[name][0] || y !== file[name][1]) {
      refuse(name, `must be ${file[name].join(', ')}, as in the figure file`);
    }
  }
  const { frame, actions, places, bodies } = file;
  const sheets = readSheets(part.sheets);
  const shapes = readShapes(part.shapes, {
    sheets,
    first,
    placeAt: placeReader(places),
    actions,
    builds: new Map([...bodies.values()].map(({ build, ageGroup }) => [build, ageGroup])),
    art: artReader({ frame, actions, sheets, first }),
  });
  for (const [name, { place, instead }] of shapes) {
    if (listed.shapes.get(name) !== place) {
      refuse(`shapes.${name}`, 'is not in the list of the figure file, or at another place there');
    }
    if (
      instead !== undefined &&
      !shapes.has(instead) &&
      (file.parts.has(instead) || !file.shapes.has(instead))
    ) {
      refuse(`shapes.${name}.instead`, `names ${instead}, which is not in the part or its file`);
    }
  }
  for (const name of listed.shapes.keys()) {
    if (!shapes.has(name)) {
      refuse('shapes', `lack ${name}, which the figure file lists`);
    }
  }
  return { sheets, shapes };
}

/** Somebody's look, as a page is told it. */
export interface LookInput {
  readonly body: string;
  /** `0xRRGGBB` for areas 1 to 4 of the body; `null` leaves an area as drawn. */
  readonly dyes?: readonly (number | null)[];
  /** What is on the body; at most 32. */
  readonly parts?: readonly LookPartInput[];
}

/** What a file says of its bodies, by name. */
export function bodiesOf({ bodies }: FigureFile): ReadonlyMap<string, FigureBodyInfo> {
  return new Map(
    [...bodies].map(([name, { ageGroup, playable }]) => [name, { ageGroup, playable }]),
  );
}

/**
 * Checks a parsed figure file and all its parts, by label, without a renderer or a
 * browser, and returns what it says of its bodies. Throws `invalid-figure` for a
 * fault in any of them, and for a part that is not given.
 */
export function checkFigureFile(
  file: unknown,
  parts: Readonly<Record<string, unknown>> = {},
): ReadonlyMap<string, FigureBodyInfo> {
  const read = readFigureFile(file);
  for (const label of Object.keys(parts)) {
    if (!read.partFiles.has(label)) {
      refuse(`parts.${label}`, 'is not listed in the figure file');
    }
  }
  for (const [label, part] of read.partFiles) {
    if (!Object.hasOwn(parts, label)) {
      refuse(`parts.${label}`, 'is not given');
    }
    try {
      readFigurePart(parts[label], read, part, 0);
    } catch (error) {
      const { message } = TilewrightError.from(error);
      const detail = `the part ${label}: ${message}`;
      throw new TilewrightError('invalid-figure', detail, { cause: error });
    }
  }
  return bodiesOf(read);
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
  /** What the look calls it; not for the body and what that wears. */
  readonly asked?: string;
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

/** A piece of a look whose part is not read. */
export interface UnreadPiece {
  readonly asked: string;
  readonly file: FigurePartFile;
  /** Whether another piece hides its place. */
  readonly hidden: boolean;
}

/**
 * The layers of a look from the first drawn, or `undefined` for an unknown body.
 * A shape whose part is not read yet is left out and goes to `lacks`.
 */
export function resolveLook(
  file: FigureFile,
  look: LookInput,
  lacks?: UnreadPiece[],
): ResolvedLayer[] | undefined {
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
  /** The shape that a name leads to, or the part it is in while that is not read. */
  const known = (name: string | undefined) =>
    name === undefined || file.shapes.has(name) ? fitting(name) : file.parts.get(name);
  const bare = body.wears.flatMap((name) => {
    const found = fitting(name);
    return found ? [{ ...found, colors: look.dyes, bare: true, asked: undefined }] : [];
  });
  const unread: { asked: string; file: FigurePartFile; place: number }[] = [];
  const named = parts.flatMap(({ shape, place, dyes }) => {
    let name = NAME.test(shape) ? shape : '';
    let found = known(name);
    while (!found && name.includes('_')) {
      name = name.slice(0, name.lastIndexOf('_'));
      found = known(name);
    }
    if (!found) {
      name = file.places.find(({ name }) => name === place)?.plain ?? '';
      found = known(name);
    }
    if (found && 'file' in found) {
      unread.push({ asked: shape, file: found, place: found.shapes.get(name) as number });
      return [];
    }
    return found ? [{ ...found, colors: dyes, bare: false, asked: shape }] : [];
  });
  const worn = [...bare, ...named];
  const taken = new Set(worn.flatMap(({ shape }) => shape.takes));
  const hidden = new Set(worn.flatMap(({ shape }) => shape.hides));
  lacks?.push(...unread.map(({ place, ...piece }) => ({ ...piece, hidden: hidden.has(place) })));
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
    ...shown.map(({ name, shape, art, colors, asked }) => {
      const { name: place, lift } = file.places[shape.place];
      const own = asked === undefined ? {} : { asked };
      return { name, ...own, place, art, lift, dyes: dyed(shape.areas, colors) };
    }),
  ];
}
