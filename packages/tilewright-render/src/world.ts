// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * A tile world kept inside the renderer. The page describes tiles, heights
 * and objects once and then sends only what changed; the renderer projects,
 * stretches terrain and orders everything. See `docs/WEB.md`.
 */

import { TilewrightError } from './errors.js';
import {
  type Color,
  MAXIMUM_QUADS,
  type Point,
  type Sampling,
  type TextureIdentity,
  type TextureRect,
  U32_MAX,
  colorChannels,
  digestBytes,
  integer,
  writeNumbers,
} from './scene.js';
import type { BindingsModule } from './bindings.js';

type WebRenderer = Awaited<ReturnType<BindingsModule['WebRenderer']['create']>>;
type WebWorld = ReturnType<WebRenderer['createWorld']>;

/** Isometric diamonds, or square tiles seen from above. */
export type Projection =
  | { readonly kind: 'isometric'; readonly tileWidth: number; readonly tileHeight: number }
  | { readonly kind: 'top-down'; readonly tileSize: number };

export interface CameraInput {
  /** Tile coordinates at the centre of the view; fractions are allowed. */
  readonly center: Point;
  /** Screen pixels per art pixel, above 0 and at most 8; whole numbers keep pixel art crisp. */
  readonly zoom?: number;
  readonly sampling?: Sampling;
}

/** Terrain heights for a rectangle of tiles. Tiles outside it have height 0. */
export interface HeightsInput {
  /** The tile of the first height. */
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
  /** Row by row; `null` where there is no ground. */
  readonly values: ArrayLike<number | null>;
}

export interface StretchInput {
  /** Whether ground bends to meet its neighbours; true by default. */
  readonly enabled?: boolean;
  /** Which height tiles sharing a corner give it; their mean by default. */
  readonly rule?: 'mean' | 'max' | 'min';
  /** Neighbours whose heights differ by more keep a hard edge. */
  readonly cliffThreshold?: number;
  /** Screen pixels per height unit at zoom 1; 1 by default. */
  readonly pixelsPerUnit?: number;
}

/** One frame of an animation: a texture, or a rectangle of it. */
export interface FrameInput {
  readonly texture: TextureIdentity;
  /** The part of the texture shown; all of it when absent. */
  readonly frame?: TextureRect;
  /** How long the frame shows, in milliseconds. */
  readonly millis?: number;
}

export interface AnimationInput {
  readonly frames: readonly FrameInput[];
  readonly mode?: 'loop' | 'ping-pong' | 'once';
  /** Added to the clock, so objects sharing an animation need not move in step. */
  readonly phaseMillis?: number;
}

/** One object of a world, drawing a `texture` or an `animation`. */
export interface WorldObjectInput {
  /** Picking identity, 1 to 2³² − 1, unique in the world. */
  readonly id: number;
  /** The tile the object is on: its first, for a larger footprint. */
  readonly tile: Point;
  /** `ground` covers the tile and bends with it; `standing` stands on it. */
  readonly anchor: 'ground' | 'standing';
  readonly texture?: TextureIdentity;
  /** The part of `texture` shown; all of it when absent. */
  readonly frame?: TextureRect;
  readonly animation?: AnimationInput;
  /** Layer order within a tile, 0 (the default) to 65,535; higher draws later. */
  readonly rank?: number;
  /** Order within a rank, −32,768 to 32,767. */
  readonly subLayer?: number;
  /** Tiles covered along x and y; one by default. */
  readonly footprint?: Point;
  /** Extra screen offset in art pixels. */
  readonly offset?: Point;
  /** Extra height units above the ground. */
  readonly z?: number;
  readonly scale?: Point;
  /** Degrees clockwise about the art's centre. */
  readonly rotation?: number;
  readonly alpha?: number;
  readonly tint?: readonly [number, number, number];
  readonly grayscale?: number;
  readonly glow?: {
    /** Halo colour; alpha is its peak strength. */
    readonly color: Color;
    /** Radius in art pixels, at most the width and height of every frame. */
    readonly radius: number;
    /** Pulse period in milliseconds; steady when absent. */
    readonly pulseMillis?: number;
  };
  /** Draw opaque tall art again after its next neighbours. */
  readonly doubleDraw?: boolean;
  /** Whether picking reports the object; true by default. */
  readonly pickable?: boolean;
}

export interface WorldOptions {
  readonly projection: Projection;
  readonly camera?: CameraInput;
  readonly clearColor?: Color;
  readonly stretch?: StretchInput;
  /** Ranks below this draw before every other object in top-down views. */
  readonly groundRanks?: number;
}

const HEAD_WORDS = 27;
const FRAME_WORDS = 17;
const NO_GROUND = -0x8000_0000;
const FLAG_PICKABLE = 1;
const FLAG_DOUBLE_DRAW = 1 << 1;
const FLAG_GLOW = 1 << 2;
const FLAG_STANDING = 1 << 3;
const MODES = { loop: 0, 'ping-pong': 1 << 4, once: 2 << 4 } as const;
const RULES = { mean: 0, max: 1, min: 2 } as const;
const MAXIMUM_FRAMES = 1_024;
const MAXIMUM_TILE = 2 ** 40;
const ORIGIN: Point = [0, 0];
const ONE: Point = [1, 1];
const NO_TINT = [1, 1, 1] as const;

function finite(value: unknown, name: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    throw new TilewrightError('invalid-argument', `${name} must be a finite number`);
  }
  return value;
}

function choice<T extends object>(table: T, value: string, name: string): T[keyof T] {
  if (!Object.hasOwn(table, value)) {
    throw new TilewrightError('invalid-argument', `unknown ${name} ${value}`);
  }
  return table[value as keyof T];
}

/** Packs one object; `docs/WEB.md` documents the record. */
function encode(object: WorldObjectInput): Uint8Array {
  const { animation, texture, glow } = object;
  if ((animation === undefined) === (texture === undefined)) {
    throw new TilewrightError('invalid-argument', 'an object needs either a texture or an animation');
  }
  if (animation !== undefined && object.frame !== undefined) {
    throw new TilewrightError('invalid-argument', 'an animation names its own frames');
  }
  const frames: readonly FrameInput[] =
    animation?.frames ??
    [{ texture: texture as TextureIdentity, ...(object.frame && { frame: object.frame }) }];
  if (frames.length > MAXIMUM_FRAMES) {
    throw new TilewrightError('limit-exceeded', `an animation holds at most ${MAXIMUM_FRAMES} frames`);
  }
  if (object.anchor !== 'ground' && object.anchor !== 'standing') {
    throw new TilewrightError('invalid-argument', `unknown anchor ${String(object.anchor)}`);
  }
  const words = new Uint32Array(HEAD_WORDS + frames.length * FRAME_WORDS);
  const floats = new Float32Array(words.buffer);
  const view = new DataView(words.buffer);
  words[0] = integer(object.id, 'id', 1, U32_MAX);
  words[1] =
    ((object.pickable ?? true) ? FLAG_PICKABLE : 0) |
    (object.doubleDraw ? FLAG_DOUBLE_DRAW : 0) |
    (glow ? FLAG_GLOW : 0) |
    (object.anchor === 'standing' ? FLAG_STANDING : 0) |
    choice(MODES, animation?.mode ?? 'loop', 'animation mode');
  const subLayer = integer(object.subLayer ?? 0, 'subLayer', -0x8000, 0x7fff);
  words[2] = integer(object.rank ?? 0, 'rank', 0, 0xffff) | (subLayer << 16);
  const footprint = object.footprint ?? ONE;
  words[3] =
    integer(footprint[0], 'footprint width', 1, 0xffff) |
    (integer(footprint[1], 'footprint height', 1, 0xffff) << 16);
  words[4] = integer(object.z ?? 0, 'z', -0x8000_0000, 0x7fff_ffff);
  words[5] = integer(animation?.phaseMillis ?? 0, 'phaseMillis', 0, U32_MAX);
  view.setFloat64(24, integer(object.tile[0], 'tile x', -MAXIMUM_TILE, MAXIMUM_TILE), true);
  view.setFloat64(32, integer(object.tile[1], 'tile y', -MAXIMUM_TILE, MAXIMUM_TILE), true);
  writeNumbers(floats, 10, object.offset ?? ORIGIN, 2, 'offset');
  writeNumbers(floats, 12, object.scale ?? ONE, 2, 'scale');
  floats[14] = finite(object.rotation ?? 0, 'rotation');
  floats[15] = finite(object.alpha ?? 1, 'alpha');
  writeNumbers(floats, 16, object.tint ?? NO_TINT, 3, 'tint');
  floats[19] = finite(object.grayscale ?? 0, 'grayscale');
  if (glow) {
    writeNumbers(floats, 20, glow.color, 4, 'glow color');
    floats[24] = finite(glow.radius, 'glow radius');
    words[25] = integer(glow.pulseMillis ?? 0, 'pulseMillis', 0, U32_MAX);
  }
  words[26] = frames.length;
  const bytes = new Uint8Array(words.buffer);
  frames.forEach((frame, index) => {
    const base = HEAD_WORDS + index * FRAME_WORDS;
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
    bytes.set(digestBytes(frame.texture), (base + 9) * 4);
  });
  return bytes;
}

interface Changed {
  readonly input: WorldObjectInput;
  readonly record: Uint8Array;
}

/**
 * A tile world kept between frames, made by `TilewrightRenderer.world`.
 *
 * Changes collect here until `TilewrightRenderer.submitWorld` applies them
 * together. If they are refused, all of them are dropped and the world is as
 * it was after the last successful submit, or as it was made. When
 * the error is `busy`, the changes are kept for the next submit instead.
 */
export class World {
  #camera: Required<CameraInput> = { center: ORIGIN, zoom: 1, sampling: 'nearest' };
  #projection: Projection;
  #objects = new Map<number, WorldObjectInput>();
  /** Per ID, the changed object, or null where it was removed. */
  #changes = new Map<number, Changed | null>();
  #cleared = false;
  #size = 0;
  /** Settings to send, by name, so the last of each wins. */
  #settings = new Map<string, (world: WebWorld) => void>();
  /** The settings the world was made with, until a submit has sent them. */
  #initial: ReadonlyMap<string, (world: WebWorld) => void>;
  #sent: { camera: Required<CameraInput>; projection: Projection };

  /** Use `TilewrightRenderer.world`; a world made here belongs to no renderer. */
  constructor(options: WorldOptions) {
    this.#projection = options.projection;
    this.setProjection(options.projection);
    this.setCamera(options.camera ?? { center: ORIGIN });
    this.#sent = { camera: this.#camera, projection: this.#projection };
    if (options.clearColor !== undefined) {
      this.setClearColor(options.clearColor);
    }
    if (options.stretch !== undefined) {
      this.setStretch(options.stretch);
    }
    if (options.groundRanks !== undefined) {
      this.setGroundRanks(options.groundRanks);
    }
    this.#initial = new Map(this.#settings);
  }

  /** The number of objects, counting changes not yet submitted. */
  get size(): number {
    return this.#size;
  }

  /** An object as last put or updated, counting changes not yet submitted. */
  get(id: number): WorldObjectInput | undefined {
    const change = this.#changes.get(id);
    if (change !== undefined) {
      return change?.input;
    }
    return this.#cleared ? undefined : this.#objects.get(id);
  }

  /** Adds an object, or replaces the one with its ID. Do not change its arrays afterwards. */
  put(object: WorldObjectInput): this {
    const input = Object.freeze({ ...object });
    const record = encode(input);
    if (this.get(input.id) === undefined) {
      if (this.#size >= MAXIMUM_QUADS) {
        throw new TilewrightError('limit-exceeded', `a world holds at most ${MAXIMUM_QUADS} objects`);
      }
      this.#size += 1;
    }
    this.#changes.set(input.id, { input, record });
    return this;
  }

  /** Changes some fields of an object, such as its `tile` or `offset`. */
  update(id: number, changes: Partial<Omit<WorldObjectInput, 'id'>>): this {
    const object = this.get(id);
    if (object === undefined) {
      throw new TilewrightError('invalid-argument', `the world has no object ${id}`);
    }
    return this.put({ ...object, ...changes, id });
  }

  /** Removes an object; returns whether the world had it. */
  remove(id: number): boolean {
    const had = this.get(id) !== undefined;
    if (had) {
      this.#changes.set(id, null);
      this.#size -= 1;
    }
    return had;
  }

  /** Removes every object. Heights and settings stay. */
  clear(): this {
    this.#cleared = true;
    this.#changes.clear();
    this.#size = 0;
    return this;
  }

  setCamera(camera: CameraInput): this {
    const sampling = camera.sampling ?? 'nearest';
    if (sampling !== 'nearest' && sampling !== 'linear') {
      throw new TilewrightError('invalid-argument', `unknown sampling ${String(sampling)}`);
    }
    const center: Point = [finite(camera.center[0], 'center x'), finite(camera.center[1], 'center y')];
    this.#camera = Object.freeze({
      center,
      zoom: finite(camera.zoom ?? 1, 'zoom'),
      sampling,
    });
    return this;
  }

  setProjection(projection: Projection): this {
    if (projection.kind === 'isometric') {
      integer(projection.tileWidth, 'tileWidth', 1, 1_024);
      integer(projection.tileHeight, 'tileHeight', 1, 1_024);
    } else if (projection.kind === 'top-down') {
      integer(projection.tileSize, 'tileSize', 1, 1_024);
    } else {
      throw new TilewrightError('invalid-argument', 'unknown projection');
    }
    this.#projection = Object.freeze({ ...projection });
    return this;
  }

  /** Replaces the terrain heights. */
  setHeights(heights: HeightsInput): this {
    const width = integer(heights.width, 'width', 0, U32_MAX);
    const height = integer(heights.height, 'height', 0, U32_MAX);
    const [x, y] = [finite(heights.origin[0], 'origin x'), finite(heights.origin[1], 'origin y')];
    if (heights.values.length !== width * height) {
      throw new TilewrightError('invalid-argument', `values must hold ${width * height} heights`);
    }
    if (heights.values.length > 1 << 22) {
      throw new TilewrightError('limit-exceeded', 'the height field has too many tiles');
    }
    const values = Int32Array.from(heights.values, (value) =>
      value === null ? NO_GROUND : integer(value, 'height', NO_GROUND + 1, 0x7fff_ffff),
    );
    this.#settings.set('heights', (world) => world.setHeights(x, y, width, height, values));
    return this;
  }

  setStretch(stretch: StretchInput): this {
    const rule = choice(RULES, stretch.rule ?? 'mean', 'corner rule');
    const cliff =
      stretch.cliffThreshold === undefined
        ? -1
        : integer(stretch.cliffThreshold, 'cliffThreshold', 0, 0x7fff_ffff);
    const pixels = finite(stretch.pixelsPerUnit ?? 1, 'pixelsPerUnit');
    const enabled = stretch.enabled ?? true;
    this.#settings.set('stretch', (world) => world.setStretch(enabled, rule, cliff, pixels));
    return this;
  }

  setGroundRanks(ranks: number): this {
    integer(ranks, 'groundRanks', 0, 0xffff);
    this.#settings.set('groundRanks', (world) => world.setGroundRanks(ranks));
    return this;
  }

  setClearColor(color: Color): this {
    const [red, green, blue, alpha] = colorChannels(color, 'clearColor');
    this.#settings.set('clearColor', (world) => world.setClearColor(red, green, blue, alpha));
    return this;
  }

  /**
   * Stages every change on `world`, submits them with `submit` and keeps
   * them. If they are refused, every change is dropped. Not part of the public API:
   * only `TilewrightRenderer.submitWorld` calls it.
   */
  static flush(self: World, world: WebWorld, submit: () => void): void {
    const changes = self.#changes;
    const cleared = self.#cleared;
    const settings = self.#settings;
    self.#changes = new Map();
    self.#cleared = false;
    self.#settings = new Map();
    try {
      for (const apply of settings.values()) {
        apply(world);
      }
      const { center, zoom, sampling } = self.#camera;
      const tiles = self.#projection;
      const [width, height] =
        tiles.kind === 'isometric' ? [tiles.tileWidth, tiles.tileHeight] : [tiles.tileSize, 0];
      world.setCamera(width, height, center[0], center[1], zoom, sampling === 'linear');
      if (cleared) {
        world.clear();
      }
      if (changes.size > 0) {
        world.change(...packed(changes));
      }
      submit();
    } catch (error) {
      if (TilewrightError.from(error).code === 'busy') {
        self.#changes = changes;
        self.#cleared = cleared;
        self.#settings = settings;
      } else {
        self.#settings = new Map(self.#initial);
        self.#camera = self.#sent.camera;
        self.#projection = self.#sent.projection;
        self.#size = self.#objects.size;
      }
      // After a trap nothing can be called, and the first error is the one
      // to report.
      if (!(error instanceof WebAssembly.RuntimeError)) {
        world.discard();
      }
      throw error;
    }
    self.#sent = { camera: self.#camera, projection: self.#projection };
    self.#initial = new Map();
    if (cleared) {
      self.#objects.clear();
    }
    for (const [id, change] of changes) {
      if (change === null) {
        self.#objects.delete(id);
      } else {
        self.#objects.set(id, change.input);
      }
    }
  }
}

/** The changed objects' records in one buffer, and the removed IDs. */
function packed(changes: ReadonlyMap<number, Changed | null>): [Uint8Array, Uint32Array] {
  const removed: number[] = [];
  let length = 0;
  for (const [id, change] of changes) {
    if (change === null) {
      removed.push(id);
    } else {
      length += change.record.byteLength;
    }
  }
  const records = new Uint8Array(length);
  let offset = 0;
  for (const change of changes.values()) {
    if (change !== null) {
      records.set(change.record, offset);
      offset += change.record.byteLength;
    }
  }
  return [records, Uint32Array.from(removed)];
}
