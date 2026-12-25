// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Pictures of everybody in sight from a figure file: put together when first
 * needed, a little each frame, and forgotten when not needed.
 *
 * People wait, not pictures. Each figure wishes for the picture it asked for
 * last, and `work` goes along the line of those who asked since it last ran:
 * first who shows nothing yet, then the others, each by how long they wait.
 */

import { TilewrightError } from './errors.js';
import {
  type FigureFile,
  type FigurePoint,
  type FigureSheet,
  type LookInput,
  type ResolvedLayer,
  readFigureFile,
  resolveLook,
} from './figure-file.js';
import type { FigureLayerInput, OutlineInput } from './figures.js';
import type { TextureHandle, TilewrightRenderer } from './renderer.js';
import { type Point, integer } from './scene.js';
import { type SheetPixels, decodeSheet } from './sheet.js';
import type { AnimationInput } from './world.js';

const MAXIMUM_BYTES = 64 * 1024 * 1024;
const WORK_MILLIS = 2;
const RETRY_MILLIS = 5_000;
/** How long the store counts as full once it has refused something. */
const FULL_MILLIS = 2 * RETRY_MILLIS;
/** How soon a sheet is offered again to a renderer that is busy. */
const BUSY_MILLIS = 50;
const MAXIMUM_REMEMBERED = 4_096;
/** What a picture of any size costs, in pixels of a layer. */
const FIXED_EFFORT = 20_000;
/**
 * The texture IDs that the libraries of each renderer hold. The renderer itself
 * takes equal pixels under a taken ID, and then two libraries would share a
 * texture that either may remove.
 */
const HELD_IDS = new WeakMap<TilewrightRenderer, Set<number>>();

export interface FigureLibraryOptions {
  /**
   * The first texture ID the library may use. It counts up from there, never
   * uses one twice, and steps over those that are taken.
   */
  readonly firstId: number;
  /** Where the file's sheet addresses start. The page's address by default. */
  readonly base?: string | URL;
  /** Bytes the pictures put together may take; 64 MiB by default. */
  readonly maximumBytes?: number;
  /** About how many milliseconds `work` may take in a frame; 2 by default. */
  readonly workMillis?: number;
  /** A line around every figure; none by default. */
  readonly outline?: OutlineInput;
  /** Fetches a sheet instead of `fetch`. The signal ends with the library. */
  readonly fetchSheet?: (address: string, signal: AbortSignal) => Promise<Blob>;
  /**
   * Told once for each cause why a picture cannot be made or a sheet not
   * loaded. Either is tried again every five seconds while somebody needs it.
   */
  readonly onError?: (error: TilewrightError) => void;
}

/** One action of a look seen from one side: a texture of frames side by side. */
export interface FigureStrip {
  readonly action: string;
  readonly facing: number;
  readonly texture: TextureHandle;
  /** For a standing object. Its frames are cut to what shows, with a pivot at the feet. */
  readonly animation: AnimationInput;
  /** For the same object: art of a file with two `pixels` is drawn at half size. */
  readonly scale: Point;
  /**
   * The body's by name, such as `hand`, and those of shapes by place and name,
   * such as `weapon.tip`: one for each frame, or `null` where it does not show.
   * They count from the feet in pixels of the world, right and down, as the
   * `offset` of an object on the same tile.
   */
  readonly points: ReadonlyMap<string, readonly (FigurePoint | null)[]>;
}

export interface FigureLibraryState {
  /** Pictures kept, and the bytes they take. */
  readonly strips: number;
  readonly bytes: number;
  /** Figures that did not have the picture they asked for after the last `work`. */
  readonly waiting: number;
  /** Those of them for whose picture there is no room: raise `maximumBytes`. */
  readonly waitingForRoom: number;
  /** Loaded sheets, guide sheets included, and the bytes they take. */
  readonly sheets: number;
  readonly sheetBytes: number;
}

interface Picture {
  readonly key: string;
  readonly strip: FigureStrip;
  /** 0 for one that shares the clear texture. */
  readonly bytes: number;
  /** Failed sheets of shapes it had to leave out. */
  readonly missing: readonly Sheet[];
  /** How many figures show it. Counted anew by every `work`. */
  users: number;
  /** The key of the picture that all of them wish for, if it is the same one. */
  next: string | undefined;
  gone: boolean;
}

interface Resolved {
  readonly key: string;
  readonly layers: readonly ResolvedLayer[];
}

/** The part of the file's box that a strip keeps, the same for all its frames. */
interface Cut {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
}

interface Wish {
  readonly key: string;
  readonly look: Resolved;
  readonly action: string;
  readonly facing: number;
  readonly cut: Cut;
  readonly bytes: number;
  /** The sheet it waits for, and how often that had settled by then. */
  sheet?: Sheet;
  settled?: number;
}

/** What the library knows of one figure. */
interface Person {
  readonly look: Resolved;
  /** What it was given last. */
  shown: Picture | undefined;
  wish: Wish | undefined;
  /** Its place in the line. */
  since: number;
  noRoom: boolean;
}

interface Sheet {
  readonly file: FigureSheet;
  handles?: { readonly texture: TextureHandle; readonly guide?: TextureHandle };
  loading?: Promise<void>;
  /** When it may be tried again after failing; 0 while it has not failed. */
  retryAt: number;
  /** How often loading it has ended, well or not. */
  settled: number;
}

/** What a picture is made of now. */
interface Ready {
  readonly layers: FigureLayerInput[];
  readonly looks: readonly ResolvedLayer[];
  readonly missing: readonly Sheet[];
}

/** Somebody's look. Equal looks share their pictures. */
export class Figure {
  readonly #library: FigureLibrary;
  readonly #person: Person;

  /** Use `FigureLibrary.figure`. */
  constructor(library: FigureLibrary, look: Resolved, before?: Figure) {
    if (before && before.#library !== library) {
      throw new TilewrightError('invalid-argument', 'before is a figure of another library');
    }
    this.#library = library;
    const { shown, wish, since } = before
      ? before.#person
      : { shown: undefined, wish: undefined, since: Infinity };
    this.#person = { look, shown, wish, since, noRoom: false };
  }

  /**
   * The picture of an action (one of the file's) facing one way (1 to 8). A body
   * without the action shows the file's `rest`. Until the picture is ready, this
   * gives the one the figure showed last, if there is one: `action` and `facing`
   * tell. Ask every frame, after `work`, for everybody drawn: a picture nobody
   * asked for may be removed by the next `work`.
   */
  strip(action: string, facing: number): FigureStrip | undefined {
    return this.#library.ask(this.#person, action, facing);
  }
}

export class FigureLibrary {
  readonly #renderer: TilewrightRenderer;
  readonly #file: FigureFile;
  readonly #options: FigureLibraryOptions;
  readonly #sheets: readonly Sheet[];
  /** Least recently shown first. */
  readonly #pictures = new Set<Picture>();
  /** The newest of each. */
  readonly #byKey = new Map<string, Picture>();
  /** Who asked since the last `work`. */
  readonly #asked = new Set<Person>();
  /** Pictures that could not be made, and when to try again. */
  readonly #failed = new Map<string, number>();
  readonly #told = new Set<string>();
  readonly #ended = new AbortController();
  /** For figures of whom nothing shows. */
  #clear: TextureHandle | undefined;
  #maximumBytes: number;
  #workMillis: number;
  /** What the texture store had room for when it was full, and until when. */
  #full = { bytes: Infinity, until: 0 };
  readonly #heldIds: Set<number>;
  #nextId: number;
  #bytes = 0;
  #sheetBytes = 0;
  #turn = 0;
  #waiting = 0;
  #waitingForRoom = 0;
  /** Milliseconds a megapixel of layers takes, on the slow side. */
  #pace = 0;

  /** `file` is a parsed `tilewright.figure/1` file. */
  constructor(renderer: TilewrightRenderer, file: unknown, options: FigureLibraryOptions) {
    this.#renderer = renderer;
    this.#file = readFigureFile(file);
    this.#options = options;
    this.#nextId = integer(options.firstId, 'firstId', 1, Number.MAX_SAFE_INTEGER);
    this.#heldIds = HELD_IDS.get(renderer) ?? new Set();
    HELD_IDS.set(renderer, this.#heldIds);
    this.#maximumBytes = checkedBytes(options.maximumBytes ?? MAXIMUM_BYTES);
    this.#workMillis = checkedMillis(options.workMillis ?? WORK_MILLIS);
    const [width, height] = this.#file.frame;
    for (const [name, sides] of [
      ...[...this.#file.actions].map(
        ([name, { millis }]) => [`the action ${name}`, [millis.length * width, height]] as const,
      ),
      ...this.#file.sheets.map(({ color, size }) => [`the sheet ${color}`, size] as const),
    ]) {
      if (Math.max(...sides) > renderer.maximumTextureSide) {
        throw new TilewrightError('limit-exceeded', `${name} is too large for this device`);
      }
    }
    this.#sheets = this.#file.sheets.map((sheet) => ({ file: sheet, retryAt: 0, settled: 0 }));
  }

  get actions(): readonly string[] {
    return [...this.#file.actions.keys()];
  }

  /** Bytes the pictures put together may take. The page may change it. */
  get maximumBytes(): number {
    return this.#maximumBytes;
  }

  set maximumBytes(bytes: number) {
    this.#maximumBytes = checkedBytes(bytes);
  }

  /** About how many milliseconds `work` may take. The page may change it. */
  get workMillis(): number {
    return this.#workMillis;
  }

  set workMillis(millis: number) {
    this.#workMillis = checkedMillis(millis);
  }

  /**
   * A look to draw, or `undefined` if the file does not have its body. Make it
   * when a look arrives or changes. After a change pass the figure `before`,
   * which the new one replaces: its picture shows until the new one is ready,
   * and it keeps its place in the line. It must be of this library.
   */
  figure(look: LookInput, before?: Figure): Figure | undefined {
    const layers = resolveLook(this.#file, look);
    if (layers === undefined) {
      return undefined;
    }
    const key = layers
      .map(({ name, dyes }) => `${name}:${dyes.map((dye) => dye?.color ?? '').join()}`)
      .join(';');
    return new Figure(this, { key, layers }, before);
  }

  /** @internal The picture to show; `Figure.strip` calls it. */
  ask(person: Person, action: string, facing: number): FigureStrip | undefined {
    if (!this.#file.actions.has(action)) {
      throw new TilewrightError('invalid-argument', `the figure file has no action ${action}`);
    }
    integer(facing, 'facing', 1, 8);
    this.#asked.add(person);
    const { look, wish } = person;
    const shown = look.layers[0].art.frames.has(action) ? action : this.#file.rest;
    const key = `${look.key}|${shown}|${facing}`;
    // An older wish may have come true for somebody else.
    const older = wish && this.#byKey.get(wish.key);
    const picture = this.#byKey.get(key);
    if (picture ?? older) {
      person.shown = picture ?? older;
    }
    if (picture && !stale(picture)) {
      person.wish = undefined;
      picture.missing.forEach((sheet) => void this.#load(sheet));
    } else if (wish?.key !== key) {
      if (!wish || older) {
        person.since = this.#turn;
      }
      const cut = this.#cut(look, shown, facing);
      const frames = this.#file.actions.get(shown)?.millis.length ?? 0;
      const bytes = cut.width * cut.height * frames * 4;
      person.wish = { key, look, action: shown, facing, cut, bytes };
    }
    return person.shown?.gone ? undefined : person.shown?.strip;
  }

  /**
   * Makes pictures that were asked for since the last `work`, for about
   * `workMillis` milliseconds. Call it once a frame, before asking for that frame's
   * pictures. It makes one if any can be made, however long that takes and even
   * for a limit of 0, and starts no other that would probably outlast the limit.
   */
  work(millis = this.#workMillis): void {
    const line = this.#line();
    try {
      this.#trim();
      this.#serve(line, millis);
    } catch (error) {
      // While a frame is read back, everybody waits.
      if (TilewrightError.from(error).code !== 'busy') {
        throw error;
      }
    }
    const waiting = line.filter(({ wish }) => wish);
    this.#waiting = waiting.length;
    this.#waitingForRoom = waiting.filter(({ noRoom }) => noRoom).length;
  }

  /**
   * Loads every sheet, so that no picture has to wait for one later. Reading a
   * large sheet takes longer than a frame, so call it behind a loading screen.
   * Failures go to `onError`.
   */
  async loadSheets(): Promise<void> {
    await Promise.all(this.#sheets.map((sheet) => this.#load(sheet)));
  }

  /** What the library holds now, and who waits. */
  state(): FigureLibraryState {
    const loaded = this.#sheets.flatMap(({ handles }) => (handles ? [handles] : []));
    return {
      strips: this.#pictures.size,
      bytes: this.#bytes,
      waiting: this.#waiting,
      waitingForRoom: this.#waitingForRoom,
      sheets: loaded.reduce((sum, { guide }) => sum + (guide ? 2 : 1), 0),
      sheetBytes: this.#sheetBytes,
    };
  }

  /**
   * Removes every picture and sheet from the renderer and stops loading. Remove
   * what shows them from the world first. The library then makes nothing more.
   * Fails with `busy` while a frame is read back: call it again after that.
   */
  destroy(): void {
    this.#ended.abort();
    this.#asked.clear();
    for (const picture of this.#pictures) {
      this.#remove(picture);
    }
    if (this.#clear) {
      this.#forget(this.#clear);
      this.#clear = undefined;
      this.#bytes = 0;
    }
    for (const sheet of this.#sheets) {
      if (sheet.handles) {
        const { texture, guide } = sheet.handles;
        if (guide) {
          this.#forget(guide);
          sheet.handles = { texture };
        }
        this.#forget(texture);
        delete sheet.handles;
      }
    }
    this.#sheetBytes = 0;
    this.#waiting = 0;
    this.#waitingForRoom = 0;
  }

  /** Counts who shows what, and lines up who wishes for something else. */
  #line(): Person[] {
    for (const picture of this.#pictures) {
      picture.users = 0;
    }
    const line = [];
    for (const person of this.#asked) {
      const { shown, wish } = person;
      person.noRoom = false;
      if (shown && !shown.gone) {
        shown.next = shown.users === 0 || shown.next === wish?.key ? wish?.key : undefined;
        this.#use(shown);
      }
      if (wish && !this.#ended.signal.aborted) {
        line.push(person);
      }
    }
    this.#asked.clear();
    this.#turn += 1;
    const shows = ({ shown }: Person) => (shown && !shown.gone ? 1 : 0);
    return line.sort((a, b) => shows(a) - shows(b) || a.since - b.since);
  }

  /** Gives the people in line their pictures, making them where needed. */
  #serve(line: readonly Person[], millis: number): void {
    const start = performance.now();
    let made = 0;
    for (const person of line) {
      const wish = person.wish as Wish;
      const there = this.#byKey.get(wish.key);
      if (there && !stale(there)) {
        this.#give(person, there);
        continue;
      }
      if (this.#held(wish, start)) {
        continue;
      }
      if (!this.#room(person, wish)) {
        this.#lacksRoom(person, wish);
        continue;
      }
      const ready = this.#ready(wish);
      if (ready === undefined) {
        continue;
      }
      // Clearing and hashing the picture costs about as much as three layers.
      const effort = ((wish.bytes / 4) * (ready.layers.length + 3) + FIXED_EFFORT) / 1e6;
      const before = performance.now();
      if (made > 0 && before - start + effort * this.#pace > millis) {
        break;
      }
      try {
        const picture = this.#make(person, wish, ready);
        if (picture) {
          this.#give(person, picture);
        } else {
          this.#lacksRoom(person, wish);
        }
      } catch (error) {
        const failure = TilewrightError.from(error);
        if (!['invalid-figure', 'unknown-texture'].includes(failure.code)) {
          throw failure;
        }
        if (this.#failed.size >= MAXIMUM_REMEMBERED) {
          this.#failed.clear();
        }
        this.#failed.set(wish.key, before + RETRY_MILLIS);
        this.#tell(failure);
      }
      // Believes a slow one at once and a fast one slowly.
      const pace = (performance.now() - before) / effort;
      this.#pace = Math.max(pace, this.#pace * 0.9 + pace * 0.1);
      made += 1;
    }
  }

  #give(person: Person, picture: Picture): void {
    if (person.shown) {
      person.shown.users -= 1;
    }
    person.shown = picture;
    person.wish = undefined;
    this.#use(picture);
  }

  /** Counts somebody who shows a picture, which is now the last to go. */
  #use(picture: Picture): void {
    picture.users += 1;
    this.#pictures.delete(picture);
    this.#pictures.add(picture);
  }

  #lacksRoom(person: Person, { action, bytes }: Wish): void {
    person.noRoom = true;
    if (bytes > this.#maximumBytes) {
      const detail = `a picture of ${action} takes ${bytes} bytes, more than maximumBytes`;
      this.#tell(new TilewrightError('limit-exceeded', detail));
    }
  }

  /** The bytes pictures may take now. */
  #limit(): number {
    const full = performance.now() < this.#full.until ? this.#full.bytes : Infinity;
    return Math.min(full, this.#maximumBytes);
  }

  /** Removes what nobody shows while there is more than there may be. */
  #trim(): void {
    const limit = this.#limit();
    for (const picture of this.#pictures) {
      if (this.#bytes <= limit || picture.users > 0) {
        break;
      }
      this.#remove(picture);
    }
  }

  /**
   * Removes `bytes` of what nobody shows, if there is so much, for a sheet. That
   * arrives between two calls of `work`, when a picture given out since the last
   * one is not counted as shown yet.
   */
  #clearFor(bytes: number): void {
    const limit = this.#bytes - bytes;
    const given = new Set([...this.#asked].map(({ shown }) => shown));
    for (const picture of this.#pictures) {
      if (this.#bytes <= limit) {
        break;
      }
      if (picture.users === 0 && !given.has(picture)) {
        this.#remove(picture);
      }
    }
  }

  /** Whether a wish still waits for its sheet, or for another try. */
  #held({ key, sheet, settled }: Wish, now: number): boolean {
    if (sheet && sheet.settled === settled && (sheet.loading || now < sheet.retryAt)) {
      return true;
    }
    return now < (this.#failed.get(key) ?? 0);
  }

  /**
   * What to remove so that a wished picture fits. One may go when nobody shows
   * it, the least recently shown first, or when everybody who shows it is to get
   * the picture made in its place. `undefined` if it does not fit even so.
   */
  #room({ shown: own }: Person, { key, bytes }: Wish): { idle: Picture[]; own?: Picture } | undefined {
    // What is shown may stay, even if it is more than there may be.
    let free = Math.max(0, this.#limit() - this.#bytes);
    const idle = [];
    for (const picture of this.#pictures) {
      // Those shown were moved behind all others.
      if (free >= bytes || picture.users > 0) {
        break;
      }
      idle.push(picture);
      free += picture.bytes;
    }
    if (free >= bytes) {
      return { idle };
    }
    return own && !own.gone && own.next === key && free + own.bytes >= bytes
      ? { idle, own }
      : undefined;
  }

  /**
   * What anything of a strip covers, whether its sheet is there or not, and a
   * clear pixel on each side for smooth sampling, after one for the outline, but
   * never more than the box.
   */
  #cut(look: Resolved, action: string, facing: number): Cut {
    const [width, height] = this.#file.frame;
    const margin = this.#options.outline === undefined ? 1 : 2;
    let [left, top, right, bottom] = [width, height, 0, 0];
    for (const { art } of look.layers) {
      for (const part of art.frames.get(action)?.[facing - 1] ?? []) {
        if (part) {
          const { at, size } = part;
          left = Math.min(left, at[0] - margin);
          top = Math.min(top, at[1] - margin);
          right = Math.max(right, at[0] + size[0] + margin);
          bottom = Math.max(bottom, at[1] + size[1] + margin);
        }
      }
    }
    if (right === 0) {
      return { x: 0, y: 0, width: 1, height: 1 };
    }
    const [x, y] = [Math.max(left, 0), Math.max(top, 0)];
    return { x, y, width: Math.min(right, width) - x, height: Math.min(bottom, height) - y };
  }

  /**
   * The layers of a picture, or `undefined` while a sheet is on its way. Shapes
   * whose sheet has failed are left out; only the body's own holds it back.
   */
  #ready(wish: Wish): Ready | undefined {
    const layers: FigureLayerInput[] = [];
    const looks: ResolvedLayer[] = [];
    const missing: Sheet[] = [];
    let waits: Sheet | undefined;
    for (const shown of wish.look.layers) {
      const { art, lift, dyes, place } = shown;
      const parts = art.frames.get(wish.action)?.[wish.facing - 1] ?? [];
      // The file has them all in one sheet.
      const part = parts.find((one) => one !== null);
      const sheet = part && this.#sheets[part.sheet];
      if (sheet && !sheet.handles) {
        void this.#load(sheet);
        if (place !== undefined && sheet.retryAt > 0) {
          missing.push(sheet);
        } else {
          waits ??= sheet;
        }
        continue;
      }
      looks.push(shown);
      if (sheet?.handles) {
        const { x, y } = wish.cut;
        const cut = parts.map(
          (one) => one && { ...one, at: [one.at[0] - x, one.at[1] - y] as const },
        );
        layers.push({ ...sheet.handles, lift: lift[wish.facing - 1], dyes, parts: cut });
      }
    }
    wish.sheet = waits;
    wish.settled = waits?.settled;
    return waits ? undefined : { layers, looks, missing };
  }

  /** Makes a picture and room for it, or returns `undefined` if there is none. */
  #make(person: Person, wish: Wish, { layers, looks, missing }: Ready): Picture | undefined {
    const { key, action, facing, cut } = wish;
    const [feetX, feetY] = this.#file.feet;
    const { millis, mode } = this.#file.actions.get(action) ?? { millis: [], mode: 'loop' };
    const bytes = layers.length > 0 ? wish.bytes : 0;
    const texture = this.#fit(person, { ...wish, bytes }, () =>
      layers.length > 0
        ? this.#store((id) =>
            this.#renderer.composeTexture({
              id,
              frame: [cut.width, cut.height],
              layers,
              ...(this.#options.outline === undefined ? {} : { outline: this.#options.outline }),
            }),
          )
        : this.#clearTexture(),
    );
    if (texture === undefined) {
      return undefined;
    }
    const scale = 1 / this.#file.pixels;
    const points = new Map<string, readonly (FigurePoint | null)[]>();
    for (const { art, place } of looks) {
      for (const [name, byAction] of art.points) {
        const frames = byAction.get(action)?.[facing - 1];
        if (frames) {
          points.set(
            place === undefined ? name : `${place}.${name}`,
            frames.map(
              (point) =>
                point && {
                  ...point,
                  x: (point.x - feetX) * scale,
                  y: (point.y - feetY) * scale,
                },
            ),
          );
        }
      }
    }
    const { width, height } = bytes > 0 ? cut : { width: 1, height: 1 };
    const pivot: Point = bytes > 0 ? [feetX - cut.x, feetY - cut.y] : [0, 0];
    const animation: AnimationInput = {
      mode,
      frames: millis.map((time, index) => ({
        texture,
        frame: { x: bytes > 0 ? index * width : 0, y: 0, width, height },
        millis: time,
        pivot,
      })),
    };
    const strip: FigureStrip = {
      action,
      facing,
      texture,
      animation,
      scale: [scale, scale],
      points,
    };
    const picture = { key, strip, bytes, missing, users: 0, next: undefined, gone: false };
    this.#pictures.add(picture);
    this.#byKey.set(key, picture);
    this.#bytes += bytes;
    return picture;
  }

  /** Stores a texture once there is room, by our own count and the store's. */
  #fit(person: Person, wish: Wish, store: () => TextureHandle): TextureHandle | undefined {
    for (const refused of [false, true]) {
      const room = this.#room(person, wish);
      if (room === undefined) {
        return undefined;
      }
      room.idle.forEach((picture) => this.#remove(picture));
      if (refused && room.own) {
        this.#remove(room.own);
      }
      try {
        const texture = store();
        // Only now is it sure that the new picture can be made.
        if (room.own && !room.own.gone) {
          this.#remove(room.own);
        }
        return texture;
      } catch (error) {
        this.#storeFull(TilewrightError.from(error));
      }
    }
    return undefined;
  }

  /** Remembers that the store is full for pictures, or throws any other error. */
  #storeFull(failure: TilewrightError): void {
    if (failure.code !== 'limit-exceeded') {
      throw failure;
    }
    this.#full = { bytes: this.#bytes, until: performance.now() + FULL_MILLIS };
    this.#tell(failure);
  }

  /** Stores a texture under the next ID that is not taken. */
  #store(store: (id: number) => TextureHandle): TextureHandle {
    for (let step = 1; ; step *= 2) {
      const id = this.#nextId;
      try {
        if (this.#heldIds.has(id)) {
          throw new TilewrightError('invalid-texture', `another library holds texture ${id}`);
        }
        const handle = store(id);
        this.#heldIds.add(id);
        this.#nextId += 1;
        return handle;
      } catch (error) {
        const failure = TilewrightError.from(error);
        // Whoever took one probably took the following ones too.
        if (failure.code !== 'invalid-texture' || id + step > Number.MAX_SAFE_INTEGER) {
          throw failure;
        }
        this.#nextId += step;
      }
    }
  }

  #clearTexture(): TextureHandle {
    if (!this.#clear) {
      const rgba = new Uint8Array(4);
      this.#clear = this.#store((id) =>
        this.#renderer.uploadTexture({ id, width: 1, height: 1, rgba }),
      );
      this.#bytes += rgba.length;
    }
    return this.#clear;
  }

  #remove(picture: Picture): void {
    if (picture.bytes > 0) {
      this.#forget(picture.strip.texture);
    }
    picture.gone = true;
    this.#bytes -= picture.bytes;
    this.#pictures.delete(picture);
    if (this.#byKey.get(picture.key) === picture) {
      this.#byKey.delete(picture.key);
    }
  }

  /** Removes a texture, which a destroyed renderer has done already. */
  #forget(texture: TextureHandle): void {
    try {
      this.#renderer.removeTexture(texture);
    } catch (error) {
      const failure = TilewrightError.from(error);
      if (failure.code !== 'destroyed') {
        throw failure;
      }
    }
    this.#heldIds.delete(texture.id);
  }

  #tell(failure: TilewrightError): void {
    const cause = `${failure.code}: ${failure.message}`;
    if (!this.#told.has(cause)) {
      if (this.#told.size >= MAXIMUM_REMEMBERED) {
        this.#told.clear();
      }
      this.#told.add(cause);
      this.#options.onError?.(failure);
    }
  }

  /** Loads a sheet unless it is there, on its way or has just failed. */
  #load(sheet: Sheet): Promise<void> {
    if (
      sheet.handles ||
      this.#ended.signal.aborted ||
      (!sheet.loading && performance.now() < sheet.retryAt)
    ) {
      return Promise.resolve();
    }
    sheet.loading ??= this.#fetch(sheet).finally(() => {
      delete sheet.loading;
      sheet.settled += 1;
    });
    return sheet.loading;
  }

  async #fetch(sheet: Sheet): Promise<void> {
    const { color, guide, relief, size } = sheet.file;
    const addresses = [color, guide, relief].filter((address) => address !== undefined);
    const results = await Promise.allSettled(
      addresses.map((address) => this.#pixels(address, size)),
    );
    const pixels = results.flatMap((one) => (one.status === 'fulfilled' ? [one.value] : []));
    // Nothing is drawn with relief yet, so it is checked but not kept.
    const kept = pixels.slice(0, guide === undefined ? 1 : 2);
    try {
      const failed = results.find((one) => one.status === 'rejected');
      if (failed) {
        throw failed.reason;
      }
      let cleared = false;
      while (!this.#ended.signal.aborted) {
        try {
          if (this.#upload(sheet, kept)) {
            break;
          }
        } catch (error) {
          if (cleared || TilewrightError.from(error).code !== 'limit-exceeded') {
            throw error;
          }
          // Offered again at once: by the next `work`, pictures may take the room.
          cleared = true;
          this.#clearFor(size[0] * size[1] * 4 * kept.length);
          continue;
        }
        await new Promise((resolve) => setTimeout(resolve, BUSY_MILLIS));
      }
    } catch (error) {
      if (!this.#ended.signal.aborted) {
        sheet.retryAt = performance.now() + RETRY_MILLIS;
        this.#tell(TilewrightError.from(error));
      }
    }
  }

  /** Stores a sheet's pixels, all or none; returns whether the renderer took them. */
  #upload(sheet: Sheet, pixels: readonly SheetPixels[]): boolean {
    const handles: TextureHandle[] = [];
    try {
      for (const one of pixels) {
        handles.push(this.#store((id) => this.#renderer.uploadTexture({ id, ...one })));
      }
    } catch (error) {
      const failure = TilewrightError.from(error);
      if (failure.code === 'busy') {
        return false;
      }
      handles.forEach((handle) => this.#forget(handle));
      throw failure;
    }
    const [texture, guide] = handles;
    sheet.handles = guide ? { texture, guide } : { texture };
    this.#sheetBytes += sheet.file.size[0] * sheet.file.size[1] * 4 * handles.length;
    return true;
  }

  /** Loads a sheet to exactly the numbers in its file. */
  async #pixels(address: string, [width, height]: Point): Promise<SheetPixels> {
    const url = new URL(address, new URL(this.#options.base ?? '', globalThis.location?.href)).href;
    const { signal } = this.#ended;
    let pixels: SheetPixels;
    try {
      const blob = this.#options.fetchSheet
        ? await this.#options.fetchSheet(url, signal)
        : await fetch(url, { signal }).then((response) => {
            if (!response.ok) {
              throw new Error(`HTTP ${response.status}`);
            }
            return response.blob();
          });
      pixels = await decodeSheet(await blob.arrayBuffer());
    } catch (error) {
      if (error instanceof TilewrightError && error.code === 'invalid-figure') {
        throw error;
      }
      throw new TilewrightError('resource', `cannot load the sheet ${address}: ${String(error)}`, {
        cause: error,
      });
    }
    if (pixels.width !== width || pixels.height !== height) {
      throw new TilewrightError('invalid-figure', `the sheet ${address} is not ${width} × ${height}`);
    }
    return pixels;
  }
}

function checkedMillis(millis: number): number {
  if (!(millis >= 0)) {
    throw new TilewrightError('invalid-argument', 'workMillis must be 0 or more');
  }
  return millis;
}

function checkedBytes(bytes: number): number {
  return integer(bytes, 'maximumBytes', 1, Number.MAX_SAFE_INTEGER);
}

/** Whether a sheet a picture had to do without is there now. */
function stale(picture: Picture): boolean {
  return picture.missing.some((sheet) => sheet.handles);
}
