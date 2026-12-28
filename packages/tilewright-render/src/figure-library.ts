// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Pictures of everybody in sight from a figure file: put together when first
 * needed, a little each frame, and forgotten when not needed.
 *
 * People wait, not pictures. Each figure wishes for the picture it asked for
 * last, and `work` goes along the line of those who asked since it last ran:
 * first who shows nothing yet, then the others, each by how long they wait. Who
 * finds no room for a picture comes before those behind in any library's line.
 */

import { TilewrightError } from './errors.js';
import {
  type FigureArt,
  type FigureBodyInfo,
  type FigureFile,
  type FigurePartFile,
  type FigurePoint,
  type FigureShape,
  type FigureSheet,
  type LookInput,
  type ResolvedLayer,
  type UnreadPiece,
  bodiesOf,
  readFigureFile,
  readFigurePart,
  resolveLook,
} from './figure-file.js';
import type { FigureLayerInput, OutlineInput } from './figures.js';
import type { TextureHandle, TilewrightRenderer } from './renderer.js';
import { type Point, integer } from './scene.js';
import { type SheetPixels, decodeSheet } from './sheet.js';
import type { AnimationInput } from './world.js';

const MAXIMUM_BYTES = 64 * 1024 * 1024;
const MAXIMUM_SHEET_BYTES = 96 * 1024 * 1024;
const WORK_MILLIS = 2;
const RETRY_MILLIS = 5_000;
const MAXIMUM_PART_BYTES = 16 * 1024 * 1024;
/** How long the store counts as full once it has refused something. */
const FULL_MILLIS = 2 * RETRY_MILLIS;
/** How long sheets that the page loaded beforehand go after all others. */
const KEEP_MILLIS = 60_000;
/** How long a picture whose files do not come keeps room for its sheets at first. */
const SLOW_MILLIS = 5_000;

/** How long those whose sheets are there may go before the first in line. */
const OVERTAKE_MILLIS = 500;
/** How soon a sheet is offered again to a renderer that is busy. */
const BUSY_MILLIS = 50;
const MAXIMUM_REMEMBERED = 4_096;
/** What a picture of any size costs, in pixels of a layer. */
const FIXED_EFFORT = 20_000;
/** What the libraries of one renderer share, as they share its texture store. */
interface Shared {
  /**
   * The texture IDs they hold. The renderer itself takes equal pixels under a taken
   * ID, and then two libraries would share a texture that either may remove.
   */
  readonly ids: Set<number>;
  /** Their loaded sheets, the longest unused first, and the bytes those take. */
  readonly sheets: Set<Sheet>;
  bytes: number;
  maximumBytes: number;
  /** Their pictures, the least recently shown first, and the bytes those take. */
  readonly pictures: Set<Picture>;
  pictureBytes: number;
  maximumPictureBytes: number;
  /** What the texture store had room for when it was full, and until when. */
  full: { readonly bytes: number; readonly until: number };
  /** Who found no room for a picture when their library last worked. */
  readonly roomless: Set<Person>;
  /** Sheets that somebody needs, loaded or on their way, and the bytes of those. */
  readonly wanted: Set<Sheet>;
  wantedBytes: number;
  /** Who waits for room for sheets, and how many ever did. */
  readonly queue: Set<Person>;
  tickets: number;
  /** Whether somebody has joined or left the queue since it was last looked through. */
  queueChanged: boolean;
  /** Counts the page's frames: one more when a library works for the second time. */
  frame: number;
}
const SHARED = new WeakMap<TilewrightRenderer, Shared>();

/** What a file that the library fetches is for. */
export interface FigureFetchInfo {
  readonly kind: 'part' | 'sheet';
  /**
   * Of a part all its shapes. Of a sheet all shapes known by then that use it,
   * themselves or through their `instead`: none if only a body does.
   */
  readonly shapes: readonly string[];
}

export interface FigureLibraryOptions {
  /**
   * The first texture ID the library may use. It counts up from there, never
   * uses one twice, and steps over those that are taken.
   */
  readonly firstId: number;
  /** Where the file's sheet addresses start. The page's address by default. */
  readonly base?: string | URL;
  /**
   * Bytes the pictures of all libraries of the renderer may take together; 64 MiB
   * until a library says otherwise. The last one to say it counts.
   */
  readonly maximumBytes?: number;
  /**
   * Bytes the loaded sheets of all libraries of the renderer may take together;
   * 96 MiB until a library says otherwise. The last one to say it counts.
   */
  readonly maximumSheetBytes?: number;
  /** About how many milliseconds `work` may take in a frame; 2 by default. */
  readonly workMillis?: number;
  /** A line around every figure; none by default. */
  readonly outline?: OutlineInput;
  /**
   * Fetches a sheet or a part instead of `fetch`. The signal ends with the library.
   * One that stays open for long holds up only the looks that need it, or others for
   * some seconds when there is no room for more sheets.
   */
  readonly fetchSheet?: (
    address: string,
    signal: AbortSignal,
    info: FigureFetchInfo,
  ) => Promise<Blob>;
  /**
   * Told once for each cause why a picture cannot be made or a sheet or part not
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
  /**
   * Pieces that this picture lacks because their part or sheet has failed, by the
   * names in the look: empty as a rule. Once they load, a new picture has them.
   * What the body wears by itself is not among them.
   */
  readonly missing: readonly string[];
}

export interface FigureLibraryState {
  /** Pictures kept, and the bytes they take. */
  readonly strips: number;
  readonly bytes: number;
  /** The bytes that the pictures of all libraries of the renderer take, and may take. */
  readonly sharedBytes: number;
  readonly maximumBytes: number;
  /** Figures that did not have the picture they asked for after the last `work`. */
  readonly waiting: number;
  /** Those of them for whose picture there is no room: raise `maximumBytes`. */
  readonly waitingForRoom: number;
  /**
   * Those for whose sheets there is no room yet, as others need theirs. They come in
   * turn. A higher `maximumSheetBytes` lets more of them load at the same time.
   */
  readonly waitingForSheetRoom: number;
  /** Loaded sheets, guide sheets included, and the bytes they take. */
  readonly sheets: number;
  readonly sheetBytes: number;
  /** How many sheets have been given back so far, each time one was. */
  readonly sheetsGivenBack: number;
  /** The bytes that the sheets of all libraries of the renderer take, and may take. */
  readonly sharedSheetBytes: number;
  readonly maximumSheetBytes: number;
}

interface Picture {
  readonly library: FigureLibrary;
  readonly key: string;
  readonly strip: FigureStrip;
  /** 0 for one that shares the clear texture. */
  readonly bytes: number;
  /** The same for each list of what somebody misses in it. */
  readonly strips: Map<string, FigureStrip>;
  /** Failed sheets of shapes it had to leave out. */
  readonly missing: readonly Sheet[];
  /** How many figures show it. Counted anew by every `work` of its library. */
  users: number;
  /** The last frame in which somebody showed it. */
  frame: number;
  /** The key of the picture that all of them wish for, if it is the same one. */
  next: string | undefined;
  gone: boolean;
}

interface Resolved {
  readonly key: string;
  readonly layers: readonly ResolvedLayer[];
  /** What it lacks because of parts that are not read, with the look itself. */
  readonly lacks?: {
    readonly parts: readonly Part[];
    /** The names in the look that they are for, but for hidden ones. */
    readonly names: readonly string[];
    readonly look: LookInput;
  };
  /** Whether one of those is on its way and has not failed yet. */
  readonly waits: boolean;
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
  /** All it is made from. */
  readonly sheets: readonly Sheet[];
  /** Since when there is room for all of them, which then stay. */
  admitted?: number | undefined;
  /** Its person's place in the line until then, back if there is no room for the picture. */
  place?: Pick<Person, 'ticket' | 'firstSince'>;
  /** For how many milliseconds: twice as long each time its files came too late. */
  patience: number;
  /** The sheet it waits for, and how often that had settled by then. */
  sheet?: Sheet;
  settled?: number;
}

/** What the library knows of one figure. */
interface Person {
  look: Resolved;
  /** What it was given last, and for which look. */
  shown: Picture | undefined;
  from: Resolved;
  /** Its strip of that. */
  strip: FigureStrip | undefined;
  wish: Wish | undefined;
  /** Its place in the line: the shared frame in which it began to wait. */
  since: number;
  /** Its place among those who wait for room for sheets. */
  ticket: number;
  /** Since when it is the first of those. */
  firstSince: number | undefined;
  /** The last frame in which it wished for something. */
  frame: number;
}

/** A part of the figure file. */
interface Part {
  readonly file: FigurePartFile;
  loading?: Promise<void>;
  /** What was fetched, until it is read. */
  bytes?: ArrayBuffer;
  /** Its sheets, once it is read. */
  sheets?: readonly Sheet[];
  /** When it may be tried again after failing; 0 while it has not failed. */
  retryAt: number;
}

interface Sheet {
  readonly file: FigureSheet;
  /** The part it belongs to, where its addresses start. */
  readonly part?: Part;
  /** The shapes that use it, themselves or through their `instead`. */
  readonly shapes: Set<string>;
  handles?: { readonly texture: TextureHandle; readonly guide?: TextureHandle };
  loading?: Promise<void>;
  /** When it may be tried again after failing; 0 while it has not failed. */
  retryAt: number;
  /** How often loading it has ended, well or not. */
  settled: number;
  /** The last frame in which somebody wished for a picture made from it. */
  frame: number;
  /** Until when it goes after others because the page loaded it beforehand. */
  keptUntil: number;
  /** How many textures of it have been given back. */
  givenBack: number;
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
    this.#person = {
      ...(before
        ? before.#person
        : {
            shown: undefined,
            from: look,
            strip: undefined,
            wish: undefined,
            since: Infinity,
            ticket: Infinity,
            firstSince: undefined,
            frame: 0,
          }),
      look,
    };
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
  readonly #sheets: Sheet[] = [];
  readonly #parts = new Map<FigurePartFile, Part>();
  /** Parts that were fetched and are to be read. */
  readonly #arrived = new Set<Part>();
  readonly #pictures = new Set<Picture>();
  /** Those that may make room in this `work`, once somebody has asked for them. */
  #idle: readonly Picture[] | undefined;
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
  #workMillis: number;
  readonly #shared: Shared;
  /** The shared frame in which it last worked. */
  #frame = 0;
  #nextId: number;
  #bytes = 0;
  #waiting = 0;
  #waitingForRoom = 0;
  #waitingForSheetRoom = 0;
  /** Milliseconds a megapixel of layers takes, on the slow side. */
  #pace = 0;

  /** The place of every shape by name, those of parts that are not loaded too. */
  readonly places: ReadonlyMap<string, string>;

  /** The bodies by name. Leave out those that are not playable where players choose. */
  readonly bodies: ReadonlyMap<string, FigureBodyInfo>;

  /** `file` is a parsed `tilewright.figure/1` file. */
  constructor(renderer: TilewrightRenderer, file: unknown, options: FigureLibraryOptions) {
    this.#renderer = renderer;
    this.#file = readFigureFile(file);
    this.#options = options;
    this.#nextId = integer(options.firstId, 'firstId', 1, Number.MAX_SAFE_INTEGER);
    this.#shared = SHARED.get(renderer) ?? {
      ids: new Set(),
      sheets: new Set(),
      bytes: 0,
      maximumBytes: MAXIMUM_SHEET_BYTES,
      pictures: new Set(),
      pictureBytes: 0,
      maximumPictureBytes: MAXIMUM_BYTES,
      full: { bytes: Infinity, until: 0 },
      roomless: new Set(),
      wanted: new Set(),
      wantedBytes: 0,
      queue: new Set(),
      tickets: 0,
      queueChanged: false,
      frame: 1,
    };
    this.#workMillis = checkedMillis(options.workMillis ?? WORK_MILLIS);
    const [width, height] = this.#file.frame;
    for (const [name, { millis }] of this.#file.actions) {
      this.#checkSides(`the action ${name}`, [millis.length * width, height]);
    }
    const { places, shapes, parts, sheets } = this.#file;
    this.#addSheets(sheets, shapes);
    for (const part of new Set(parts.values())) {
      this.#parts.set(part, { file: part, retryAt: 0 });
    }
    const { maximumBytes, maximumSheetBytes } = options;
    // Both are checked before either counts for the other libraries.
    checkedBytes(maximumSheetBytes ?? 1, 'maximumSheetBytes');
    this.maximumBytes = maximumBytes ?? this.#shared.maximumPictureBytes;
    this.maximumSheetBytes = maximumSheetBytes ?? this.#shared.maximumBytes;
    SHARED.set(renderer, this.#shared);
    this.bodies = bodiesOf(this.#file);
    this.places = new Map([
      ...[...shapes].map(([name, { place }]) => [name, places[place].name] as const),
      ...[...parts].map(
        ([name, part]) => [name, places[part.shapes.get(name) as number].name] as const,
      ),
    ]);
  }

  get actions(): readonly string[] {
    return [...this.#file.actions.keys()];
  }

  /**
   * Bytes the pictures of all libraries of the renderer may take together. The page
   * may change it, on any of them.
   */
  get maximumBytes(): number {
    return this.#shared.maximumPictureBytes;
  }

  set maximumBytes(bytes: number) {
    this.#shared.maximumPictureBytes = checkedBytes(bytes);
  }

  /**
   * Bytes the sheets of all libraries of the renderer may take together. The page may
   * change it, on any of them. `work` then gives back sheets that nobody needs.
   */
  get maximumSheetBytes(): number {
    return this.#shared.maximumBytes;
  }

  set maximumSheetBytes(bytes: number) {
    this.#shared.maximumBytes = checkedBytes(bytes, 'maximumSheetBytes');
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
    const resolved = this.#resolve(look);
    return resolved && new Figure(this, resolved, before);
  }

  /** @internal The picture to show; `Figure.strip` calls it. */
  ask(person: Person, action: string, facing: number): FigureStrip | undefined {
    if (!this.#file.actions.has(action)) {
      throw new TilewrightError('invalid-argument', `the figure file has no action ${action}`);
    }
    integer(facing, 'facing', 1, 8);
    this.#asked.add(person);
    this.#follow(person);
    const { look, wish } = person;
    const { frame, queue } = this.#shared;
    if (person.frame < frame - 1 && !queue.has(person)) {
      // Was away or had its picture: a place that was given back is for who still waits.
      person.ticket = Infinity;
      person.firstSince = undefined;
    }
    const shown = look.layers[0].art.frames.has(action) ? action : this.#file.rest;
    const key = `${look.key}|${shown}|${facing}`;
    // An older wish may have come true for somebody else.
    const older = wish && this.#byKey.get(wish.key);
    const picture = this.#byKey.get(key);
    if (picture) {
      this.#show(person, picture, look);
    } else if (wish && older) {
      this.#show(person, older, wish.look);
    }
    if (picture && !stale(picture)) {
      person.wish = undefined;
      // Not if the picture with them could not be made then.
      if (
        picture.missing.length > 0 &&
        this.#shared.queue.size === 0 &&
        this.#fits(this.#sheetsOf(look, shown, facing))
      ) {
        picture.missing.forEach((sheet) => void this.#load(sheet));
        this.#need(picture.missing);
      }
    } else if (wish?.key !== key) {
      if (!wish || older) {
        person.since = this.#shared.frame;
      }
      const cut = this.#cut(look, shown, facing);
      const frames = this.#file.actions.get(shown)?.millis.length ?? 0;
      const bytes = cut.width * cut.height * frames * 4;
      const sheets = this.#sheetsOf(look, shown, facing);
      const patience = SLOW_MILLIS;
      person.wish = { key, look, action: shown, facing, cut, bytes, sheets, patience };
      person.frame = this.#shared.frame;
      if (!look.waits) {
        this.#admit(person);
      } else if (this.#shared.queue.size === 0 && this.#admit(person)) {
        // Sends for the sheets of all else meanwhile.
        this.#ready(person.wish);
      }
    }
    if (person.shown) {
      person.shown.frame = this.#shared.frame;
    }
    return person.shown?.gone ? undefined : person.strip;
  }

  /**
   * Reads at most one part that has arrived, and makes pictures that were asked
   * for since the last `work`, for about `workMillis` milliseconds. Call it once a
   * frame, before asking for that frame's pictures. It does one of these if any can
   * be done, however long that takes and even for a limit of 0, and starts no
   * picture that would probably outlast the limit.
   */
  work(millis = this.#workMillis): void {
    const start = performance.now();
    const [part] = this.#arrived;
    if (part) {
      this.#read(part);
    }
    const begins = this.#count();
    const line = this.#line();
    // Sheets stop being needed only when a frame begins.
    if (begins || this.#shared.queueChanged) {
      this.#admitNext();
    }
    try {
      this.#trim();
      this.#giveBack(this.#shared.bytes - this.#shared.maximumBytes);
      this.#serve(line, millis, start, part ? 1 : 0);
    } catch (error) {
      // While a frame is read back, everybody waits.
      if (TilewrightError.from(error).code !== 'busy') {
        throw error;
      }
    }
    const waiting = line.filter(({ wish }) => wish);
    this.#waiting = waiting.length;
    this.#waitingForRoom = waiting.filter((one) => this.#shared.roomless.has(one)).length;
    this.#waitingForSheetRoom = waiting.filter((one) => this.#shared.queue.has(one)).length;
  }

  /**
   * Loads every part and every sheet, so that no picture has to wait for one
   * later. Of more than `maximumSheetBytes` only the last ones stay. Reading them
   * takes longer than a frame, so call it behind a loading screen. Failures go to
   * `onError`.
   */
  async loadSheets(): Promise<void> {
    await Promise.all([
      ...this.#sheets.map((sheet) => this.#loadEarly(sheet)),
      ...[...this.#parts.values()]
        .filter(({ sheets }) => sheets === undefined)
        .map(async (part) => {
          await this.#loadPart(part);
          this.#read(part);
          await Promise.all((part.sheets ?? []).map((sheet) => this.#loadEarly(sheet)));
        }),
    ]);
  }

  /**
   * Loads the part and every sheet of a shape and of its `instead`, for example
   * before somebody buys it. Resolves to whether all are there: `false` at the
   * first that fails or has just failed, for a name that no shape has, which is not
   * shortened, and when the library ends. It never rejects. A sheet fails once all
   * its files, the guide and relief too, have come or failed. For a minute they are
   * the last to go when there are too many sheets.
   */
  async load(shape: string): Promise<boolean> {
    const { signal } = this.#ended;
    let end = (): void => undefined;
    const ended = new Promise<boolean>((resolve) => {
      end = () => resolve(false);
      signal.addEventListener('abort', end);
    });
    try {
      return await Promise.race([ended, this.#loadShape(shape)]);
    } catch {
      return false;
    } finally {
      signal.removeEventListener('abort', end);
    }
  }

  async #loadShape(shape: string): Promise<boolean> {
    const { parts, shapes } = this.#file;
    const file = parts.get(shape);
    const part = file && this.#parts.get(file);
    if (part && !part.sheets) {
      await this.#loadPart(part);
      this.#read(part);
    }
    const found = shapes.get(shape);
    if (found === undefined) {
      return false;
    }
    const other = shapes.get(found.instead ?? '');
    const arts = [...found.art.values(), ...(other?.art.values() ?? [])];
    await Promise.all(
      [...new Set(arts.flatMap(({ used }) => [...used]))].map(async (index) => {
        const sheet = this.#sheets[index];
        await this.#loadEarly(sheet);
        if (sheet.retryAt > 0) {
          throw new Error('told by onError');
        }
      }),
    );
    return !this.#ended.signal.aborted;
  }

  /** What the library holds now, and who waits. */
  state(): FigureLibraryState {
    const loaded = this.#sheets.filter(({ handles }) => handles);
    return {
      strips: this.#pictures.size,
      bytes: this.#bytes,
      sharedBytes: this.#shared.pictureBytes,
      maximumBytes: this.#shared.maximumPictureBytes,
      waiting: this.#waiting,
      waitingForRoom: this.#waitingForRoom,
      waitingForSheetRoom: this.#waitingForSheetRoom,
      sheets: loaded.reduce((sum, { handles }) => sum + (handles?.guide ? 2 : 1), 0),
      sheetBytes: loaded.reduce((sum, sheet) => sum + bytesOf(sheet), 0),
      sheetsGivenBack: this.#sheets.reduce((sum, { givenBack }) => sum + givenBack, 0),
      sharedSheetBytes: this.#shared.bytes,
      maximumSheetBytes: this.#shared.maximumBytes,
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
    this.#arrived.clear();
    for (const picture of this.#pictures) {
      this.#remove(picture);
    }
    if (this.#clear) {
      this.#forget(this.#clear);
      this.#clear = undefined;
      this.#take(-this.#bytes);
    }
    this.#sheets.forEach((sheet) => this.#drop(sheet));
    this.#waiting = 0;
    this.#waitingForRoom = 0;
    this.#waitingForSheetRoom = 0;
  }

  #checkSides(name: string, sides: Point): void {
    if (Math.max(...sides) > this.#renderer.maximumTextureSide) {
      throw new TilewrightError('limit-exceeded', `${name} is too large for this device`);
    }
  }

  /** Adds the sheets of the file or a part, whose shapes these are: all or none. */
  #addSheets(
    sheets: readonly FigureSheet[],
    shapes: ReadonlyMap<string, FigureShape>,
    part?: Part,
  ): Sheet[] {
    sheets.forEach(({ color, size }) => this.#checkSides(`the sheet ${color}`, size));
    const added = sheets.map((file) => ({
      file,
      ...(part ? { part } : {}),
      shapes: new Set<string>(),
      retryAt: 0,
      settled: 0,
      frame: 0,
      keptUntil: 0,
      givenBack: 0,
    }));
    this.#sheets.push(...added);
    for (const [name, { art, instead = '' }] of shapes) {
      const other = shapes.get(instead) ?? this.#file.shapes.get(instead);
      for (const one of [...art.values(), ...(other?.art.values() ?? [])]) {
        one.used.forEach((sheet) => this.#sheets[sheet].shapes.add(name));
      }
    }
    return added;
  }

  /** The layers of a look, and what they lack as long as parts are not read. */
  #resolve(look: LookInput): Resolved | undefined {
    const unread: UnreadPiece[] = [];
    const layers = resolveLook(this.#file, look, unread);
    if (layers === undefined) {
      return undefined;
    }
    const key = layers
      .map(({ name, dyes }) => `${name}:${dyes.map((dye) => dye?.color ?? '').join()}`)
      .join(';');
    if (unread.length === 0) {
      return { key, layers, waits: false };
    }
    const files = new Set(unread.map(({ file }) => file));
    const parts = [...files].map((file) => this.#parts.get(file) as Part);
    const names = unread.flatMap(({ asked, hidden }) => (hidden ? [] : [asked]));
    const waits = parts.some(({ retryAt }) => retryAt === 0);
    // A copy: the page may change its own before they are there.
    const { body, dyes = [], parts: pieces = [] } = look;
    const copy = {
      body,
      dyes: [...dyes],
      parts: pieces.map((piece) => ({ ...piece, dyes: [...(piece.dyes ?? [])] })),
    };
    const lacks = { parts, names, look: copy };
    // Nobody shows a picture that lacks what is still to come.
    return { key: waits ? `${key}?` : key, layers, lacks, waits };
  }

  /** Sends for the parts that somebody's look lacks, and adds what has come of them. */
  #follow(person: Person): void {
    const { lacks, waits } = person.look;
    if (lacks === undefined) {
      return;
    }
    const { parts, look } = lacks;
    if (
      parts.some(({ sheets }) => sheets) ||
      parts.some(({ retryAt }) => retryAt === 0) !== waits
    ) {
      try {
        person.look = this.#resolve(look) ?? person.look;
      } catch (error) {
        // Too many layers or colours, now that all are known: goes on without.
        this.#tell(TilewrightError.from(error));
        const { key, layers } = person.look;
        person.look = { key: waits ? key.slice(0, -1) : key, layers, waits: false };
      }
    }
    person.look.lacks?.parts.forEach((part) => void this.#loadPart(part));
  }

  /** Fetches a part unless it is there, on its way or has just failed. */
  #loadPart(part: Part): Promise<void> {
    if (
      part.sheets ||
      part.bytes ||
      this.#ended.signal.aborted ||
      (!part.loading && performance.now() < part.retryAt)
    ) {
      return Promise.resolve();
    }
    if (part.loading) {
      return part.loading;
    }
    const { file, shapes } = part.file;
    part.loading = this.#get(file, undefined, { kind: 'part', shapes: [...shapes.keys()] })
      .then(
        (bytes) => {
          if (!this.#ended.signal.aborted) {
            part.bytes = bytes;
            this.#arrived.add(part);
          }
        },
        (error: unknown) => {
          const detail = `cannot load the part ${file}: ${String(error)}`;
          this.#failPart(part, new TilewrightError('resource', detail, { cause: error }));
        },
      )
      .finally(() => {
        delete part.loading;
      });
    return part.loading;
  }

  #failPart(part: Part, failure: TilewrightError): void {
    if (!this.#ended.signal.aborted) {
      part.retryAt = performance.now() + RETRY_MILLIS;
      this.#tell(failure);
    }
  }

  /** Reads a part that has arrived and adds it to the file: all of it or nothing. */
  #read(part: Part): void {
    const { bytes, file } = part;
    delete part.bytes;
    this.#arrived.delete(part);
    if (bytes === undefined || this.#ended.signal.aborted) {
      return;
    }
    try {
      if (bytes.byteLength > MAXIMUM_PART_BYTES) {
        throw new TilewrightError('limit-exceeded', `has ${bytes.byteLength} bytes`);
      }
      let json: unknown;
      try {
        json = JSON.parse(new TextDecoder().decode(bytes));
      } catch (error) {
        throw new TilewrightError('invalid-figure', String(error), { cause: error });
      }
      const { sheets, shapes } = readFigurePart(json, this.#file, file, this.#sheets.length);
      part.sheets = this.#addSheets(sheets, shapes, part);
      shapes.forEach((shape, name) => this.#file.shapes.set(name, shape));
    } catch (error) {
      const { code, message } = TilewrightError.from(error);
      const detail = `the part ${file.file}: ${message}`;
      this.#failPart(part, new TilewrightError(code, detail, { cause: error }));
    }
  }

  /** Counts who shows what, and lines up who wishes for something else. */
  #line(): Person[] {
    for (const picture of this.#pictures) {
      picture.users = 0;
    }
    const line = [];
    for (const person of this.#asked) {
      const { shown, wish } = person;
      this.#shared.roomless.delete(person);
      if (shown && !shown.gone) {
        shown.next = shown.users === 0 || shown.next === wish?.key ? wish?.key : undefined;
        this.#use(shown);
      }
      if (wish && !this.#ended.signal.aborted) {
        line.push(person);
        if (person.frame < this.#shared.frame - 1) {
          // Was away, and others may have the room by now.
          wish.admitted = undefined;
        }
        person.frame = this.#shared.frame;
        if (wish.admitted !== undefined) {
          this.#need(wish.sheets);
        }
      }
    }
    this.#asked.clear();
    return line.sort(inLine);
  }

  /** Gives the people in line their pictures, making them where needed. */
  #serve(line: readonly Person[], millis: number, start: number, done: number): void {
    let made = done;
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
      if (!this.#room(person, wish) || this.#standsBack(person)) {
        this.#lacksRoom(person, wish);
        continue;
      }
      const ready = this.#admit(person) ? this.#ready(wish) : undefined;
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
    this.#show(person, picture, person.wish?.look ?? person.look);
    person.wish = undefined;
    this.#use(picture);
  }

  /** Equal looks share a picture, also one that lacks a piece of only one of them. */
  #show(person: Person, picture: Picture, look: Resolved): void {
    if (person.shown === picture && person.from === look) {
      return;
    }
    const { strip, missing: sheets } = picture;
    const names = look.layers.flatMap(({ asked, art }) => {
      const sheet = this.#sheetOf(art, strip.action, strip.facing);
      return asked !== undefined && sheet && sheets.includes(sheet) ? [asked] : [];
    });
    const missing = [...new Set([...names, ...(look.lacks?.names ?? [])])];
    const key = JSON.stringify(missing);
    const own = picture.strips.get(key) ?? { ...strip, missing };
    picture.strips.set(key, own);
    Object.assign(person, { shown: picture, from: look, strip: own });
  }

  /** All sheets of a picture. */
  #sheetsOf({ layers }: Resolved, action: string, facing: number): readonly Sheet[] {
    return [...new Set(layers.flatMap(({ art }) => this.#sheetOf(art, action, facing) ?? []))];
  }

  /** The sheet of one facing of an action: the file has all its frames in one. */
  #sheetOf(art: FigureArt, action: string, facing: number): Sheet | undefined {
    const part = art.frames.get(action)?.[facing - 1].find((one) => one !== null);
    return part ? this.#sheets[art.sheets?.get(part.sheet) ?? part.sheet] : undefined;
  }

  /** Counts somebody who shows a picture, which is now the last to go. */
  #use(picture: Picture): void {
    const { pictures, frame } = this.#shared;
    picture.users += 1;
    picture.frame = frame;
    pictures.delete(picture);
    pictures.add(picture);
  }

  #lacksRoom(person: Person, wish: Wish): void {
    const { action, bytes } = wish;
    if (wish.admitted !== undefined) {
      // Others may have the sheets meanwhile, but not the place.
      wish.admitted = undefined;
      Object.assign(person, wish.place);
    }
    if (this.#shared.queue.delete(person)) {
      this.#shared.queueChanged = true;
    }
    this.#shared.roomless.add(person);
    if (bytes > this.maximumBytes) {
      const detail = `a picture of ${action} takes ${bytes} bytes, more than maximumBytes`;
      this.#tell(new TilewrightError('limit-exceeded', detail));
    }
  }

  /** Whether the room is for somebody who comes first, of whatever library. */
  #standsBack(person: Person): boolean {
    return [...this.#shared.roomless].some(
      (one) => one.wish && inLine(one, person) < 0 && this.#room(one, one.wish),
    );
  }

  /** The bytes pictures may take now. */
  #limit(): number {
    const { full, maximumPictureBytes } = this.#shared;
    return Math.min(performance.now() < full.until ? full.bytes : Infinity, maximumPictureBytes);
  }

  /**
   * The pictures of any library that nobody shows, the least recently shown first. Of
   * this one that is known once it has worked; another may not have in this frame yet.
   */
  #unshown(): Picture[] {
    const { pictures, frame } = this.#shared;
    return [...pictures].filter(
      (one) => one.frame < frame - 1 || (one.library === this && one.frame < this.#frame),
    );
  }

  /** Removes what nobody shows while there is more than there may be. */
  #trim(): void {
    this.#idle = undefined;
    this.#clearFor(this.#shared.pictureBytes - this.#limit());
  }

  /** Removes `bytes` of what nobody shows, if there is so much. */
  #clearFor(bytes: number): void {
    if (bytes <= 0) {
      return;
    }
    const limit = this.#shared.pictureBytes - bytes;
    // A sheet arrives between two calls of `work`.
    for (const picture of this.#unshown()) {
      if (this.#shared.pictureBytes <= limit) {
        break;
      }
      picture.library.#remove(picture);
    }
  }

  /** Counts the page's frames: each library works once in one. Returns whether one begins. */
  #count(): boolean {
    const shared = this.#shared;
    const begins = this.#frame === shared.frame;
    if (begins) {
      shared.frame += 1;
      for (const sheet of shared.wanted) {
        // Another library may not have worked in this frame yet.
        if (sheet.frame < shared.frame - 1) {
          shared.wanted.delete(sheet);
          shared.wantedBytes -= bytesOf(sheet);
        }
      }
      for (const person of shared.roomless) {
        if (person.frame < shared.frame - 1) {
          shared.roomless.delete(person);
        }
      }
    }
    this.#frame = shared.frame;
    return begins;
  }

  /** Notes that somebody needs these sheets. */
  #need(sheets: readonly Sheet[]): void {
    const { sheets: loaded, wanted, frame } = this.#shared;
    for (const sheet of sheets) {
      sheet.frame = frame;
      if (!wanted.has(sheet)) {
        wanted.add(sheet);
        this.#shared.wantedBytes += bytesOf(sheet);
      }
      if (loaded.delete(sheet)) {
        loaded.add(sheet);
      }
    }
  }

  /**
   * Whether there is room for these sheets, all different, beside the others that
   * somebody needs. If there are no others there is, or a large set would never come.
   */
  #fits(sheets: readonly Sheet[]): boolean {
    const { wanted, wantedBytes, maximumBytes } = this.#shared;
    const sum = (some: readonly Sheet[]) => some.reduce((bytes, one) => bytes + bytesOf(one), 0);
    const others = wantedBytes - sum(sheets.filter((sheet) => wanted.has(sheet)));
    return others === 0 || others + sum(sheets) <= maximumBytes;
  }

  /**
   * Whether somebody's picture may have its sheets now: all of them until it is made,
   * or none, so that no two wait for each other with half of theirs. Who has to wait
   * comes in turn, whatever library it is of; whose sheets are there may come earlier.
   */
  #admit(person: Person): boolean {
    const { queue } = this.#shared;
    if (person.wish?.admitted === undefined && !queue.has(person)) {
      queue.add(person);
      this.#shared.queueChanged = true;
      // Who makes a new look of an old one, or turns, keeps the place.
      if (person.ticket === Infinity) {
        this.#shared.tickets += 1;
        person.ticket = this.#shared.tickets;
      }
      if ([...queue].every(({ ticket }) => ticket >= person.ticket)) {
        // The next in line may come at once, while there is room for the picture.
        this.#admitNext();
      }
    }
    return person.wish?.admitted !== undefined;
  }

  /** Lets those in who are next, as many as there is room for, and forgets who left. */
  #admitNext(): void {
    const { queue, frame } = this.#shared;
    this.#shared.queueChanged = false;
    const line = [...queue].sort((a, b) => a.ticket - b.ticket);
    const [first] = line;
    if (first) {
      const now = performance.now();
      first.firstSince ??= now;
      if (now < first.firstSince + OVERTAKE_MILLIS) {
        // Or the sheets of many who turn would go and come again for every picture.
        const absent = ({ wish }: Person) => (wish?.sheets.every(({ handles }) => handles) ? 0 : 1);
        line.sort((a, b) => absent(a) - absent(b));
      }
    }
    for (const person of line) {
      const { wish } = person;
      const waits = wish && wish.admitted === undefined && person.frame >= frame - 1;
      if (waits && !this.#fits(wish.sheets)) {
        // Nobody else overtakes, or a large one might wait for ever.
        break;
      }
      queue.delete(person);
      this.#shared.queueChanged = true;
      const { ticket, firstSince } = person;
      person.ticket = Infinity;
      person.firstSince = undefined;
      if (waits) {
        wish.admitted = performance.now();
        wish.place = { ticket, firstSince };
        this.#need(wish.sheets);
      }
    }
  }

  /**
   * Gives back sheets that take `bytes`, if there are so many, of any library of the
   * renderer: the longest unused first, those the page loaded beforehand after all
   * others, and never one that somebody needs. Returns the bytes given back.
   */
  #giveBack(bytes: number): number {
    const { sheets, wanted } = this.#shared;
    const now = performance.now();
    let given = 0;
    for (const early of [false, true]) {
      for (const sheet of sheets) {
        if (given >= bytes) {
          return given;
        }
        if (!wanted.has(sheet) && now < sheet.keptUntil === early) {
          given += bytesOf(sheet);
          this.#drop(sheet);
          sheet.givenBack += sheet.file.guide === undefined ? 1 : 2;
        }
      }
    }
    return given;
  }

  /** Removes a sheet from the renderer. */
  #drop(sheet: Sheet): void {
    if (sheet.handles) {
      const { texture, guide } = sheet.handles;
      const bytes = bytesOf(sheet);
      // Nothing is removed if the first fails with `busy`.
      this.#forget(texture);
      if (guide) {
        this.#forget(guide);
      }
      delete sheet.handles;
      this.#shared.sheets.delete(sheet);
      this.#shared.bytes -= bytes;
    }
  }

  /** Whether a wish still waits for a part or its sheet, or for another try. */
  #held(wish: Wish, now: number): boolean {
    const { key, look, sheet, settled, admitted = now, patience } = wish;
    const same = sheet !== undefined && sheet.settled === settled;
    const waits = look.waits || (same && sheet.loading !== undefined);
    const failed = (same && now < sheet.retryAt) || now < (this.#failed.get(key) ?? 0);
    const late = waits && now >= admitted + patience;
    if (failed || late) {
      // Others may have the room meanwhile.
      wish.admitted = undefined;
    }
    if (late) {
      // Or those who push out each other's late sheets would never get a picture. One
      // that has failed before may do so again, and gets no more time than at first.
      wish.patience = sheet?.retryAt ? SLOW_MILLIS : patience * 2;
    }
    return waits || failed;
  }

  /**
   * What to remove so that a wished picture fits. One may go when nobody shows
   * it, the least recently shown first, or when everybody who shows it is to get
   * the picture made in its place. `undefined` if it does not fit even so.
   */
  #room({ shown: own }: Person, { key, bytes }: Wish): { idle: Picture[]; own?: Picture } | undefined {
    // What is shown may stay, even if it is more than there may be.
    let free = Math.max(0, this.#limit() - this.#shared.pictureBytes);
    const idle: Picture[] = [];
    if (free >= bytes) {
      return { idle };
    }
    this.#idle ??= this.#unshown();
    for (const picture of this.#idle) {
      if (free >= bytes) {
        break;
      }
      if (!picture.gone) {
        idle.push(picture);
        free += picture.bytes;
      }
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
      const sheet = this.#sheetOf(art, wish.action, wish.facing);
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
      missing: [],
    };
    const strips = new Map([['[]', strip]]);
    const picture = {
      ...{ library: this, key, strip, strips, bytes, missing },
      ...{ users: 0, frame: this.#shared.frame, next: undefined, gone: false },
    };
    this.#pictures.add(picture);
    this.#shared.pictures.add(picture);
    this.#byKey.set(key, picture);
    this.#take(bytes);
    return picture;
  }

  /** Stores a texture once there is room, by our own count and the store's. */
  #fit(person: Person, wish: Wish, store: () => TextureHandle): TextureHandle | undefined {
    for (const refused of [false, true]) {
      const room = this.#room(person, wish);
      if (room === undefined) {
        return undefined;
      }
      room.idle.forEach((picture) => picture.library.#remove(picture));
      if (refused && room.own) {
        this.#remove(room.own);
      }
      try {
        const texture = this.#storeWithout(wish.bytes, store);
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

  /** Stores a texture, if need be in the place of sheets that nobody needs. */
  #storeWithout(bytes: number, store: () => TextureHandle): TextureHandle {
    try {
      return store();
    } catch (error) {
      if (
        TilewrightError.from(error).code !== 'limit-exceeded' ||
        this.#giveBack(bytes) === 0
      ) {
        throw error;
      }
      return store();
    }
  }

  /** Remembers that the store is full for pictures, or throws any other error. */
  #storeFull(failure: TilewrightError): void {
    if (failure.code !== 'limit-exceeded') {
      throw failure;
    }
    this.#shared.full = { bytes: this.#shared.pictureBytes, until: performance.now() + FULL_MILLIS };
    this.#tell(failure);
  }

  /** Stores a texture under the next ID that is not taken. */
  #store(store: (id: number) => TextureHandle): TextureHandle {
    for (let step = 1; ; step *= 2) {
      const id = this.#nextId;
      try {
        if (this.#shared.ids.has(id)) {
          throw new TilewrightError('invalid-texture', `another library holds texture ${id}`);
        }
        const handle = store(id);
        this.#shared.ids.add(id);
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
      this.#take(rgba.length);
    }
    return this.#clear;
  }

  /** Counts the bytes of pictures. */
  #take(bytes: number): void {
    this.#bytes += bytes;
    this.#shared.pictureBytes += bytes;
  }

  #remove(picture: Picture): void {
    if (picture.bytes > 0) {
      this.#forget(picture.strip.texture);
    }
    picture.gone = true;
    this.#take(-picture.bytes);
    this.#pictures.delete(picture);
    this.#shared.pictures.delete(picture);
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
    this.#shared.ids.delete(texture.id);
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

  /** Loads a sheet that nobody needs yet, and keeps it for a while if there is room. */
  async #loadEarly(sheet: Sheet): Promise<void> {
    sheet.keptUntil = performance.now() + KEEP_MILLIS;
    await this.#load(sheet);
    sheet.keptUntil = performance.now() + KEEP_MILLIS;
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
      addresses.map((address) => this.#pixels(address, sheet)),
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
          const bytes = bytesOf(sheet);
          this.#clearFor(bytes - this.#giveBack(bytes));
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
      // Makes room first, so that there is never more than there may be.
      const { bytes, maximumBytes } = this.#shared;
      this.#giveBack(bytes + bytesOf(sheet) - maximumBytes);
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
    sheet.retryAt = 0;
    this.#shared.sheets.add(sheet);
    this.#shared.bytes += bytesOf(sheet);
    return true;
  }

  /** Fetches a file whose address counts from a part or, without one, from the file. */
  async #get(address: string, part: Part | undefined, info: FigureFetchInfo): Promise<ArrayBuffer> {
    let base = new URL(this.#options.base ?? '', globalThis.location?.href);
    if (part) {
      base = new URL(part.file.file, base);
    }
    const url = new URL(address, base).href;
    const { signal } = this.#ended;
    const blob = this.#options.fetchSheet
      ? await this.#options.fetchSheet(url, signal, info)
      : await fetch(url, { signal }).then((response) => {
          if (!response.ok) {
            throw new Error(`HTTP ${response.status}`);
          }
          return response.blob();
        });
    return blob.arrayBuffer();
  }

  /** Loads a sheet to exactly the numbers in its file. */
  async #pixels(address: string, { file, part, shapes }: Sheet): Promise<SheetPixels> {
    const [width, height] = file.size;
    let pixels: SheetPixels;
    try {
      const info = { kind: 'sheet', shapes: [...shapes] } as const;
      pixels = await decodeSheet(await this.#get(address, part, info));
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

function checkedBytes(bytes: number, name = 'maximumBytes'): number {
  return integer(bytes, name, 1, Number.MAX_SAFE_INTEGER);
}

/** Sorts who shows nothing before the others, and then who waits longer. */
function inLine(a: Person, b: Person): number {
  const shows = ({ shown }: Person) => (shown && !shown.gone ? 1 : 0);
  return shows(a) - shows(b) || a.since - b.since;
}

/** What a sheet takes, with its guide. */
function bytesOf({ file: { size, guide } }: Sheet): number {
  return size[0] * size[1] * 4 * (guide === undefined ? 1 : 2);
}

/** Whether a sheet a picture had to do without is there now. */
function stale(picture: Picture): boolean {
  return picture.missing.some((sheet) => sheet.handles);
}
