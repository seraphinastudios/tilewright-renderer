// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Particle effects: the file of `docs/EFFECTS.md` as numbers for the
 * bindings, and effects at their places in a world. The renderer checks the
 * rules of an effect; here is checked that the file has the form of one.
 */

import type { BindingsModule } from './bindings.js';
import { TilewrightError } from './errors.js';
import { type Point, type TextureIdentity, type TextureRect, U32_MAX, integer } from './scene.js';
import { writeFrame } from './shapes.js';

type WebRenderer = Awaited<ReturnType<BindingsModule['WebRenderer']['create']>>;
type WebWorld = ReturnType<WebRenderer['createWorld']>;
type WebEffect = ReturnType<WebRenderer['createEffect']>;

/** The least and the most of a value; each particle gets one between them. */
export type EffectRange = readonly [least: number, most: number];

/** Values over a particle's life: points of [part of the life, value]. */
export type EffectPoints<T> = readonly (readonly [at: number, value: T])[];

/** One source of particles in an effect file; `docs/EFFECTS.md` has the limits. */
export interface EmitterInput {
  readonly name?: string;
  /** Times are milliseconds after the effect starts. */
  readonly births:
    | { readonly per_second: number; readonly after?: number; readonly lasts?: number }
    | { readonly burst: number; readonly after?: number };
  /** In milliseconds. */
  readonly life: EffectRange;
  /** Where particles start; `between` is the line between the two ends of the effect's place. */
  readonly from?:
    | 'point'
    | 'between'
    | { readonly disc: number }
    | { readonly ring: number }
    | { readonly line: readonly [x: number, y: number, height: number] };
  /** How far above the effect's place they start, in art pixels. */
  readonly height?: number;
  /** Speed along the ground, away from the middle, in tiles a second. */
  readonly out?: EffectRange;
  readonly aim?: { readonly toward: Point; readonly spread: number };
  /** Speed upwards, in art pixels a second. */
  readonly rise?: EffectRange;
  readonly pull?: number;
  readonly drag?: number;
  readonly sway?: { readonly tiles: number; readonly per_second: number };
  /** Turns a second around the middle. */
  readonly spin?: EffectRange;
  readonly ground?: 'end' | 'stay' | { readonly bounce: number };
  readonly shape?:
    | 'spot'
    | 'ring'
    | 'flake'
    | { readonly streak: number }
    | { readonly art: string; readonly frames: number; readonly millis?: number };
  /** In art pixels across. */
  readonly size: EffectPoints<number>;
  /** Colours as `#rrggbbaa`. */
  readonly color: EffectPoints<string>;
  /** 1 adds light, 0 covers what is behind. */
  readonly shine?: EffectPoints<number>;
  readonly lit?: boolean;
  readonly flat?: boolean;
  readonly carried?: boolean;
}

/** An effect file, `tilewright.effect/1`. */
export interface EffectInput {
  readonly format: 'tilewright.effect/1';
  readonly name?: string;
  /**
   * The moment to show when motion is turned off, in milliseconds after the
   * start. At 0, one that goes on has hardly begun and shows next to nothing.
   */
  readonly still: number;
  readonly emitters: readonly EmitterInput[];
}

/** The picture behind a name that `art` shapes use. */
export interface EffectArtInput {
  readonly texture: TextureIdentity;
  /** The parts of the texture the frames show; one of all of it by default. */
  readonly frames?: readonly TextureRect[];
}

/** A point over the ground. */
export interface EffectPointInput {
  /** In tiles; the middle of tile [3, 4] is [3.5, 4.5]. */
  readonly position: Point;
  /**
   * Art pixels above the ground there, 0 to 4096, 0 by default. Less than one
   * pixel below the ground counts as on it.
   */
  readonly height?: number;
}

/** An effect in a world. */
export interface PlacedEffectInput extends EffectPointInput {
  readonly effect: Effect;
  /** The other end for emitters `from` `between`, such as the tip of a blade. */
  readonly to?: EffectPointInput;
  readonly level?: number;
  readonly surface?: number;
  /** Goes away with a roof that a cutaway opens on its own level. */
  readonly overhead?: boolean;
  /**
   * Where it draws among what stands on its tile, as an object's `rank` and
   * `subLayer`. Around somebody with the same rank it is on both sides.
   */
  readonly rank?: number;
  readonly subLayer?: number;
  /**
   * Shows in front of everything in the world, as rain and snow do, false by
   * default. `rank` and `subLayer` then only order it among other such effects.
   * It takes much less time than one between things, but nothing covers it, no
   * roof ends it, and what is `flat` lies over people too.
   */
  readonly over?: boolean;
  /**
   * The clock at which it starts, 0 by default: a lasting effect is then in
   * full swing at once. One that ends by itself needs the clock of now.
   */
  readonly startMillis?: number;
  /** The clock from which nothing more is born; what is there lives out. */
  readonly endMillis?: number;
  /** Effects with the same seed look alike; its number in the world by default. */
  readonly seed?: number;
  /** If there is too much to show, those with more get their particles first; 0 to 255. */
  readonly importance?: number;
}

/**
 * A step of an effect in a world to another place. What is left out stays as it
 * was, `to` and `height` too.
 */
export interface EffectMoveInput {
  readonly position: Point;
  readonly height?: number;
  readonly to?: EffectPointInput;
  readonly level?: number;
  /** 0 when left out beside a `level`. */
  readonly surface?: number;
  readonly subLayer?: number;
  /**
   * It was put there and did not go: nothing is born on the way between. A step
   * to another level or surface is always one.
   */
  readonly jump?: boolean;
}

/** How a world shows all of its effects. */
export interface EffectStyleInput {
  /** The part of the particles to show, 0 to 1 (the default). */
  readonly amount?: number;
  /** Shows each effect without motion, for people who ask for less of it. */
  readonly still?: boolean;
}

/**
 * A checked effect with its pictures, made by `TilewrightRenderer.effect`. It
 * can be in any number of places in the worlds of that renderer.
 */
export class Effect {
  readonly name: string | undefined;
  /** How long after its start its last particle is gone; undefined if it goes on. */
  readonly lengthMillis: number | undefined;
  /** How long after `endMillis` its last particle is gone. */
  readonly longestLifeMillis: number;
  readonly #binding: WebEffect;
  readonly #maker: object;

  /** Use `TilewrightRenderer.effect`. */
  constructor(binding: WebEffect, name: string | undefined, maker: object) {
    this.#binding = binding;
    this.#maker = maker;
    this.name = name;
    this.lengthMillis = binding.lengthMillis;
    this.longestLifeMillis = binding.longestLifeMillis;
  }

  /** Not part of the public API: `maker` stands for the renderer of a world, if it has one. */
  static binding(self: Effect, maker: object | undefined): WebEffect {
    if (maker !== undefined && maker !== self.#maker) {
      refuse('effect', 'the effect belongs to another renderer');
    }
    return self.#binding;
  }
}

function refuse(path: string, problem: string): never {
  throw new TilewrightError('invalid-argument', `${path}: ${problem}`);
}

type Fields = Readonly<Record<string, unknown>>;

/** An object with no other fields than `known`: a field with a typing error must not go unseen. */
function fields(value: unknown, path: string, known: readonly string[]): Fields {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return refuse(path, 'must be an object');
  }
  const unknown = Object.keys(value).find((key) => !known.includes(key));
  if (unknown !== undefined) {
    refuse(path === 'effect' ? unknown : `${path}.${unknown}`, 'is not a field of an effect');
  }
  return value as Fields;
}

function number(value: unknown, path: string): number {
  return typeof value === 'number' && Number.isFinite(value) ? value : refuse(path, 'must be a number');
}

/** A whole number; the renderer has the narrower limits. */
function whole(value: unknown, path: string): number {
  return Number.isInteger(value) && (value as number) >= 0 && (value as number) <= U32_MAX
    ? (value as number)
    : refuse(path, `must be a whole number from 0 to ${U32_MAX}`);
}

function list(value: unknown, path: string, count: number, read = number): number[] {
  if (!Array.isArray(value) || value.length !== count) {
    return refuse(path, `must be ${count} numbers`);
  }
  // `map` would skip holes; here they are undefined, and refused.
  return Array.from(value, (entry: unknown) => read(entry, path));
}

function flag(value: unknown, path: string): number {
  return typeof value === 'boolean' ? Number(value) : refuse(path, 'must be true or false');
}

/** The count of the points, then each with its time and its numbers. */
function points(value: unknown, path: string, read: (value: unknown, path: string) => number[]): number[] {
  if (!Array.isArray(value)) {
    return refuse(path, 'must be a list of points');
  }
  const numbers = Array.from(value).flatMap((point: unknown) =>
    Array.isArray(point) && point.length === 2
      ? [number(point[0], path), ...read(point[1], path)]
      : refuse(path, 'a point is a part of the life and a value'),
  );
  return [value.length, ...numbers];
}

function color(value: unknown, path: string): number[] {
  if (typeof value !== 'string' || !/^#[0-9a-f]{8}$/i.test(value)) {
    return refuse(path, 'must be a color as #rrggbbaa');
  }
  return [1, 3, 5, 7].map((at) => Number.parseInt(value.slice(at, at + 2), 16));
}

/**
 * Which of `kinds` an object has a field for: `{ "disc": 1 }` is a disc.
 * `words` are what may stand there instead of an object.
 */
function kind(
  value: unknown,
  path: string,
  kinds: Readonly<Record<string, readonly string[]>>,
  words: readonly string[] = [],
): [string, Fields] {
  const names = Object.keys(kinds);
  const found = names.filter((name) => typeof value === 'object' && value !== null && name in value);
  if (found.length !== 1) {
    return refuse(path, `must be one of ${[...words, ...names].join(', ')}`);
  }
  const [name] = found as [string];
  return [name, fields(value, path, [name, ...kinds[name]])];
}

const SHAPES = { streak: [], art: ['frames', 'millis'] };
const EMITTER_FIELDS = [
  'name', 'births', 'life', 'from', 'height', 'out', 'aim', 'rise', 'pull', 'drag', 'sway', 'spin', 'ground',
  'shape', 'size', 'color', 'shine', 'lit', 'flat', 'carried',
];

/** An emitter's numbers, in the order `crates/tilewright-render-web/src/effects.rs` reads them, and its art. */
function emitter(value: unknown, at: string): { numbers: number[]; art?: string; frames: number } {
  const given = fields(value, at, EMITTER_FIELDS);
  const range = (name: string) => (given[name] === undefined ? [0, 0] : list(given[name], `${at}.${name}`, 2));
  const plain = (name: string) => (given[name] === undefined ? 0 : number(given[name], `${at}.${name}`));
  const path = (name: string) => `${at}.${name}`;

  if (given.name !== undefined && typeof given.name !== 'string') {
    refuse(path('name'), 'must be a text');
  }
  const [pace, births] = kind(given.births, path('births'), { per_second: ['after', 'lasts'], burst: ['after'] });
  const after = births.after === undefined ? 0 : whole(births.after, path('births'));
  const born =
    pace === 'burst'
      ? [1, whole(births.burst, path('births')), after, -1]
      : [
          0,
          number(births.per_second, path('births')),
          after,
          births.lasts === undefined ? -1 : whole(births.lasts, path('births')),
        ];

  let from = [0, 0, 0, 0];
  if (given.from === 'between') {
    from = [4, 0, 0, 0];
  } else if (given.from !== undefined && given.from !== 'point') {
    const [name, source] = kind(given.from, path('from'), { disc: [], ring: [], line: [] }, ['point', 'between']);
    from =
      name === 'line'
        ? [3, ...list(source.line, path('from'), 3)]
        : [name === 'disc' ? 1 : 2, number(source[name], path('from')), 0, 0];
  }

  let aim = [0, 0, 0, 0];
  if (given.aim !== undefined) {
    const { toward, spread } = fields(given.aim, path('aim'), ['toward', 'spread']);
    aim = [1, ...list(toward, path('aim'), 2), number(spread, path('aim'))];
  }

  let sway = [0, 0];
  if (given.sway !== undefined) {
    const { tiles, per_second } = fields(given.sway, path('sway'), ['tiles', 'per_second']);
    sway = [number(tiles, path('sway')), number(per_second, path('sway'))];
  }

  let ground = [0, 0];
  if (given.ground === 'stay') {
    ground = [1, 0];
  } else if (given.ground !== undefined && given.ground !== 'end') {
    const [, { bounce }] = kind(given.ground, path('ground'), { bounce: [] }, ['end', 'stay']);
    ground = [2, number(bounce, path('ground'))];
  }

  let art: string | undefined;
  let frames = 0;
  let shape = [0, 0, -1];
  if (given.shape === 'ring') {
    shape = [1, 0, -1];
  } else if (given.shape === 'flake') {
    shape = [3, 0, -1];
  } else if (given.shape !== undefined && given.shape !== 'spot') {
    const [name, look] = kind(given.shape, path('shape'), SHAPES, ['spot', 'ring', 'flake']);
    if (name === 'streak') {
      shape = [2, number(look.streak, path('shape')), -1];
    } else {
      // The names travel as lines of one text.
      art = typeof look.art === 'string' && !look.art.includes('\n') ? look.art : refuse(path('shape'), 'art must be a name');
      frames = whole(look.frames, path('shape'));
      shape = [4, frames, look.millis === undefined ? -1 : whole(look.millis, path('shape'))];
    }
  }

  const flags = ['lit', 'flat', 'carried'].reduce(
    (flags, name, bit) => flags | ((given[name] === undefined ? 0 : flag(given[name], path(name))) << bit),
    0,
  );
  const single = (value: unknown, path: string) => [number(value, path)];
  const numbers = [
    ...born,
    ...list(given.life, path('life'), 2, whole),
    ...from,
    plain('height'),
    ...range('out'),
    ...aim,
    ...range('rise'),
    plain('pull'),
    plain('drag'),
    ...sway,
    ...range('spin'),
    ...ground,
    ...shape,
    flags,
    ...points(given.size, path('size'), single),
    ...points(given.color, path('color'), color),
    ...points(given.shine === undefined ? [[0, 0]] : given.shine, path('shine'), single),
  ];
  return { numbers, ...(art !== undefined && { art }), frames };
}

const FRAME_WORDS = 17;
const WHOLE: readonly (TextureRect | undefined)[] = [undefined];

/**
 * An effect from its file, by the bindings of the renderer whose textures
 * `art` has. Not part of the public API: only `TilewrightRenderer.effect` calls it.
 */
export function createEffect(
  inner: WebRenderer,
  maker: object,
  input: EffectInput,
  art: Readonly<Record<string, EffectArtInput>>,
): Effect {
  const { format, name, still, emitters } = fields(input, 'effect', ['format', 'name', 'still', 'emitters']);
  if (format !== 'tilewright.effect/1') {
    refuse('format', 'must be tilewright.effect/1');
  }
  if (name !== undefined && typeof name !== 'string') {
    refuse('name', 'must be a text');
  }
  if (!Array.isArray(emitters)) {
    return refuse('emitters', 'must be a list');
  }
  if (typeof art !== 'object' || art === null) {
    return refuse('art', 'must be an object');
  }
  const moment = whole(still, 'still');
  const read = Array.from(emitters, (value: unknown, index) => emitter(value, `emitters[${index}]`));
  const used = new Map<string, readonly (TextureRect | undefined)[]>();
  read.forEach(({ art: picture, frames }, index) => {
    if (picture === undefined) {
      return;
    }
    const path = `emitters[${index}].shape`;
    // Pages without a type checker hand over what is not loaded yet, too.
    const own: Partial<EffectArtInput> | null | undefined = Object.hasOwn(art, picture) ? art[picture] : undefined;
    if (typeof own?.texture !== 'object' || own.texture === null) {
      return refuse(path, `art ${picture} has no picture`);
    }
    const given = own.frames === undefined ? WHOLE : own.frames;
    if (!Array.isArray(given)) {
      return refuse(path, `the frames of art ${picture} must be a list`);
    }
    if (given.length < Math.max(frames, 1)) {
      refuse(path, `art ${picture} has ${given.length} of ${frames} frames`);
    }
    const missing =
      given === WHOLE ? -1 : given.findIndex((frame: unknown) => typeof frame !== 'object' || frame === null);
    if (missing >= 0) {
      refuse(path, `frame ${missing} of art ${picture} must be an object`);
    }
    used.set(picture, given);
  });
  const counts = Uint32Array.from([...used.values()], (frames) => frames.length);
  const words = new Uint32Array(counts.reduce((sum, count) => sum + count, 0) * FRAME_WORDS);
  let base = 0;
  for (const [picture, frames] of used) {
    for (const frame of frames) {
      writeFrame(words, base, { texture: art[picture].texture, ...(frame && { frame }) });
      base += FRAME_WORDS;
    }
  }
  const binding = inner.createEffect(
    Float64Array.from([moment, ...read.flatMap(({ numbers }) => numbers)]),
    read.map(({ art: picture }) => picture ?? '').join('\n'),
    [...used.keys()].join('\n'),
    counts,
    new Uint8Array(words.buffer),
  );
  return new Effect(binding, name, maker);
}

/** The limits of the renderer, which refuses a whole submit and cannot say why. */
const FARTHEST_TILE = 2 ** 40;
const HIGHEST = 4_096;

function pointNumbers(point: EffectPointInput, name: string): number[] {
  if (typeof point !== 'object' || point === null) {
    return refuse(name, 'must be an object');
  }
  const { position, height = 0 } = point;
  const tile = list(position, `${name} position`, 2);
  if (tile.some((axis) => Math.abs(axis) > FARTHEST_TILE)) {
    refuse(`${name} position`, 'must be within 2^40 tiles');
  }
  // What a page works out for something that lands may be a little below 0.
  const up = number(height, `${name} height`);
  if (up <= -1 || up > HIGHEST) {
    refuse(`${name} height`, `must be from 0 to ${HIGHEST}`);
  }
  return [...tile, Math.max(up, 0)];
}

/**
 * Checks an effect at its place; the result hands it to a world's bindings.
 * `maker` stands for the renderer of the world.
 */
export function placeEffect(
  id: number,
  input: PlacedEffectInput,
  maker: object | undefined,
): (world: WebWorld) => void {
  if (typeof input !== 'object' || input === null) {
    return refuse('effect', 'must be an object, or null to take it away');
  }
  if (!(input.effect instanceof Effect)) {
    refuse('effect', 'must come from the renderer');
  }
  const effect = Effect.binding(input.effect, maker);
  const place = Float64Array.from([
    ...pointNumbers(input, 'effect'),
    ...(input.to === undefined ? [] : pointNumbers(input.to, 'to')),
  ]);
  // Only undefined counts as left out; null is a mistake.
  const { level = 0, surface = 0, overhead = false, over = false, rank = 0, subLayer = 0 } = input;
  const { startMillis = 0, endMillis, seed = id, importance = 0 } = input;
  const clock = (value: number, name: string) => integer(value, name, 0, Number.MAX_SAFE_INTEGER);
  const rest = [
    integer(level, 'level', -0x8000, 0x7fff),
    integer(surface, 'surface', 0, 0xffff),
    flag(overhead, 'overhead') === 1,
    flag(over, 'over') === 1,
    integer(rank, 'rank', 0, 0xffff),
    integer(subLayer, 'subLayer', -0x8000, 0x7fff),
    clock(startMillis, 'startMillis'),
    endMillis === undefined ? -1 : clock(endMillis, 'endMillis'),
    clock(seed, 'seed'),
    integer(importance, 'importance', 0, 255),
  ] as const;
  return (world) => world.setEffect(id, effect, place, ...rest);
}

/** The numbers of a move, as `decode_moves` in the bindings reads them; NaN is left out. */
export function moveNumbers(id: number, input: EffectMoveInput, before: readonly number[] | undefined): number[] {
  const place = pointNumbers(input, 'move');
  if (input.height === undefined) place[2] = Number.NaN;
  const { to, level, subLayer, jump = false } = input;
  // Only undefined counts as left out, as above.
  const surface = level !== undefined && input.surface === undefined ? 0 : input.surface;
  const maybe = (value: number | undefined, name: string, least: number, most: number) =>
    value === undefined ? Number.NaN : integer(value, name, least, most);
  const numbers = [
    id,
    ...place,
    ...(to === undefined ? [Number.NaN, Number.NaN, Number.NaN] : pointNumbers(to, 'to')),
    maybe(level, 'level', -0x8000, 0x7fff),
    maybe(surface, 'surface', 0, 0xffff),
    maybe(subLayer, 'subLayer', -0x8000, 0x7fff),
    flag(jump, 'jump'),
  ];
  if (before === undefined) return numbers;
  // Two steps between two frames are one, and a jump if one of them was.
  const last = numbers.length - 1;
  return numbers.map((value, at) => {
    const old = before[at] ?? Number.NaN;
    return at === last ? Math.max(value, old) : Number.isNaN(value) ? old : value;
  });
}

/** Checks how effects are to show; the result hands it to a world's bindings. */
export function styleEffects(style: EffectStyleInput): (world: WebWorld) => void {
  if (typeof style !== 'object' || style === null) {
    return refuse('effectStyle', 'must be an object');
  }
  const { amount = 1, still = false } = style;
  number(amount, 'amount');
  if (amount < 0 || amount > 1) {
    refuse('amount', 'must be from 0 to 1');
  }
  const stands = flag(still, 'still') === 1;
  return (world) => world.setEffectStyle(amount, stands);
}
