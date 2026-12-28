// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Reads WebP pictures saved without loss, to the exact numbers they hold. A
 * browser's own decoder loses the colour of clear and faint texels. Written from
 * the format's description, RFC 9649, section 3.
 *
 * Texels are numbers of 32 bits here: alpha, red, green and blue, from the top.
 */

import { TilewrightError } from './errors.js';
import { checkTextureSize } from './limits.js';
import { due, turn } from './turns.js';

/** How many texels are worked on before a look at the clock. */
const PIECE_TEXELS = 16_384;
/** How many bits of a code its first table looks up. Longer codes take a second one. */
const ROOT = 8;
/**
 * How many entries all code tables of a picture may have: 16 MiB. A file of some
 * megabytes could ask for hundreds.
 */
const MAXIMUM_ENTRIES = 4 * 1024 * 1024;
/** A code never reads further than this past the end before that is noticed. */
const PADDING = 16;
/** The order in which the lengths of the codes for code lengths are stored. */
const LENGTH_ORDER = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
/** How many different values red, blue, alpha and distances may have. Green has more. */
const [BYTES, DISTANCES] = [256, 40];
/** Green values from here on are lengths of copies, and those after them cached colours. */
const [COPIES, CACHED] = [256, 280];
const BLACK = 0xff00_0000 | 0;

/** Distance codes 1 to 120: how far to the left and how many rows up, in turn. */
// prettier-ignore
const NEAR = Int8Array.of(
  0, 1, 1, 0, 1, 1, -1, 1, 0, 2, 2, 0, 1, 2, -1, 2, 2, 1, -2, 1, 2, 2, -2, 2, 0, 3, 3, 0, 1, 3,
  -1, 3, 3, 1, -3, 1, 2, 3, -2, 3, 3, 2, -3, 2, 0, 4, 4, 0, 1, 4, -1, 4, 4, 1, -4, 1, 3, 3, -3, 3,
  2, 4, -2, 4, 4, 2, -4, 2, 0, 5, 3, 4, -3, 4, 4, 3, -4, 3, 5, 0, 1, 5, -1, 5, 5, 1, -5, 1, 2, 5,
  -2, 5, 5, 2, -5, 2, 4, 4, -4, 4, 3, 5, -3, 5, 5, 3, -5, 3, 0, 6, 6, 0, 1, 6, -1, 6, 6, 1, -6, 1,
  2, 6, -2, 6, 6, 2, -6, 2, 4, 5, -4, 5, 5, 4, -5, 4, 3, 6, -3, 6, 6, 3, -6, 3, 0, 7, 7, 0, 1, 7,
  -1, 7, 5, 5, -5, 5, 7, 1, -7, 1, 4, 6, -4, 6, 6, 4, -6, 4, 2, 7, -2, 7, 7, 2, -7, 2, 3, 7, -3, 7,
  7, 3, -7, 3, 5, 6, -5, 6, 6, 5, -6, 5, 8, 0, 4, 7, -4, 7, 7, 4, -7, 4, 8, 1, 8, 2, 6, 6, -6, 6,
  8, 3, 5, 7, -5, 7, 7, 5, -7, 5, 8, 4, 6, 7, -6, 7, 7, 6, -7, 6, 8, 5, 7, 7, -7, 7, 8, 6, 8, 7,
);

function refused(what: string): TilewrightError {
  return new TilewrightError('invalid-figure', `the WebP of a sheet ${what}`);
}

const nameAt = (bytes: Uint8Array, at: number): string =>
  String.fromCharCode(...bytes.subarray(at, at + 4));

/** Whether a file says that it is a WebP. */
export function isWebp(bytes: Uint8Array): boolean {
  return nameAt(bytes, 0) === 'RIFF' && nameAt(bytes, 8) === 'WEBP';
}

/** Finds the picture without loss in a file, and refuses all others. */
async function pictureOf(bytes: Uint8Array): Promise<Uint8Array> {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const end = view.getUint32(4, true) + 8;
  if (end > bytes.length) {
    throw refused('is cut off');
  }
  let at = 12;
  while (at + 8 <= end) {
    if (due()) {
      await turn();
    }
    const name = nameAt(bytes, at);
    const length = view.getUint32(at + 4, true);
    const from = at + 8;
    if (from + length > end) {
      throw refused('is cut off');
    }
    if (name === 'VP8L') {
      return bytes.subarray(from, from + length);
    }
    if (name === 'VP8 ' || name === 'ALPH') {
      throw refused('must be saved without loss');
    }
    if (name === 'ANIM' || name === 'ANMF' || (name === 'VP8X' && length > 0 && (bytes[from] & 2) !== 0)) {
      throw refused('must not be animated');
    }
    at = from + length + (length & 1);
  }
  throw refused('has no picture');
}

/** How many blocks of 2 ** `bits` texels a side takes. */
const blocksIn = (side: number, bits: number): number => Math.ceil(side / 2 ** bits);

/** How far a picture is read, and where each of its blocks finds its codes. */
interface Progress {
  readonly texels: Int32Array<ArrayBuffer>;
  readonly width: number;
  /** For each group of codes five tables: green, red, blue, alpha, distance. */
  readonly codes: Int32Array;
  readonly groups?: Int32Array | undefined;
  readonly blockBits: number;
  readonly cache: Int32Array;
  readonly cacheBits: number;
  at: number;
  /** How many texels went into the cache. */
  cached: number;
}

/**
 * Reads bits, codes and pictures. A code's table is a number: where it begins in
 * `#entries` times 16, plus the bits it looks up. An entry is a value times 16
 * plus the bits its code takes or, for longer codes, a second table, negated.
 */
class Reader {
  readonly #view: DataView;
  readonly #end: number;
  #at = 0;
  #entries = new Int32Array(16_384);
  #used = 0;

  constructor(data: Uint8Array) {
    const padded = new Uint8Array(data.length + PADDING);
    padded.set(data);
    this.#view = new DataView(padded.buffer);
    this.#end = data.length * 8;
  }

  /** The next bits as a number, 18 at most. */
  bits(count: number): number {
    if (this.#at + count > this.#end) {
      throw refused('is cut off');
    }
    const word = this.#view.getUint32(this.#at >> 3, true) >>> (this.#at & 7);
    this.#at += count;
    return word & ((1 << count) - 1);
  }

  /** The value of the next code. */
  #value(table: number): number {
    const word = this.#view.getUint32(this.#at >> 3, true) >>> (this.#at & 7);
    let entry = this.#entries[(table >> 4) + (word & ((1 << (table & 15)) - 1))];
    if (entry < 0) {
      entry = this.#entries[(-entry >> 4) + ((word >>> ROOT) & ((1 << (-entry & 15)) - 1))];
    }
    this.#at += entry & 15;
    if (this.#at > this.#end) {
      throw refused('is cut off');
    }
    return entry >> 4;
  }

  /** A length or a distance, of which `prefix` is the first part. */
  #span(prefix: number): number {
    if (prefix < 4) {
      return prefix + 1;
    }
    const extra = (prefix - 2) >> 1;
    return ((2 + (prefix & 1)) << extra) + this.bits(extra) + 1;
  }

  /** Makes room for a table and says where it begins. */
  #room(count: number): number {
    const at = this.#used;
    this.#used += count;
    if (this.#used > MAXIMUM_ENTRIES) {
      throw new TilewrightError('limit-exceeded', 'the WebP of a sheet has too many codes');
    }
    if (this.#used > this.#entries.length) {
      const entries = new Int32Array(Math.max(this.#entries.length * 2, this.#used));
      entries.set(this.#entries);
      this.#entries = entries;
    }
    return at;
  }

  /** The table for codes of these lengths, 0 for values without one. */
  #table(lengths: Uint8Array): number {
    const counts = new Int32Array(16);
    for (const length of lengths) {
      counts[length] += 1;
    }
    const values = lengths.length - counts[0];
    if (values === 1 && counts[1] === 1) {
      // The only value there is takes no bits.
      const at = this.#room(1);
      this.#entries[at] = lengths.indexOf(1) << 4;
      return at << 4;
    }
    let free = 1;
    let longest = 0;
    const next = new Int32Array(17);
    for (let length = 1; length < 16; length += 1) {
      const count = counts[length];
      free = free * 2 - count;
      if (free < 0) {
        throw refused('is damaged');
      }
      longest = count > 0 ? length : longest;
      next[length + 1] = next[length] + count;
    }
    if (free !== 0) {
      throw refused('is damaged');
    }
    const sorted = new Int32Array(values);
    lengths.forEach((length, value) => {
      if (length > 0) {
        sorted[next[length]] = value;
        next[length] += 1;
      }
    });
    const root = Math.min(longest, ROOT);
    const at = this.#room(1 << root);
    let first = 0;
    // Codes come with their first bit lowest, so this counts from the top bit down.
    let code = 0;
    let [second, secondAt, secondBits] = [-1, 0, 0];
    for (let length = 1; length <= longest; length += 1) {
      for (let left = counts[length]; left > 0; left -= 1) {
        const entry = (sorted[first] << 4) | length;
        first += 1;
        if (length <= root) {
          for (let slot = code; slot < 1 << root; slot += 1 << length) {
            this.#entries[at + slot] = entry;
          }
        } else {
          const start = code & ((1 << root) - 1);
          if (start !== second) {
            // The second table is as large as the codes that begin so need it.
            second = start;
            secondBits = length - root;
            let open = (1 << secondBits) - left;
            while (open > 0) {
              secondBits += 1;
              open = open * 2 - counts[root + secondBits];
            }
            secondAt = this.#room(1 << secondBits);
            this.#entries[at + start] = -((secondAt << 4) | secondBits);
          }
          for (let slot = code >> root; slot < 1 << secondBits; slot += 1 << (length - root)) {
            this.#entries[secondAt + slot] = entry;
          }
        }
        let bit = 1 << (length - 1);
        while ((code & bit) !== 0) {
          bit >>= 1;
        }
        code = bit === 0 ? 0 : (code & (bit - 1)) | bit;
      }
    }
    return (at << 4) | root;
  }

  /** Reads the lengths of the codes for `count` values and makes their table. */
  #code(count: number): number {
    const lengths = new Uint8Array(count);
    if (this.bits(1) === 1) {
      const two = this.bits(1) === 1;
      lengths[this.bits(this.bits(1) === 1 ? 8 : 1)] = 1;
      if (two) {
        lengths[this.bits(8)] = 1;
      }
      return this.#table(lengths);
    }
    const short = new Uint8Array(LENGTH_ORDER.length);
    const stored = 4 + this.bits(4);
    for (const value of LENGTH_ORDER.slice(0, stored)) {
      short[value] = this.bits(3);
    }
    const before = this.#used;
    const table = this.#table(short);
    let left = this.bits(1) === 1 ? 2 + this.bits(2 + 2 * this.bits(3)) : count;
    if (left > count) {
      throw refused('is damaged');
    }
    let repeated = 8;
    for (let at = 0; at < count && left > 0; left -= 1) {
      const value = this.#value(table);
      if (value < 16) {
        lengths[at] = value;
        at += 1;
        repeated = value || repeated;
        continue;
      }
      const times = value === 16 ? 3 + this.bits(2) : value === 17 ? 3 + this.bits(3) : 11 + this.bits(7);
      if (at + times > count) {
        throw refused('is damaged');
      }
      if (value === 16) {
        lengths.fill(repeated, at, at + times);
      }
      at += times;
    }
    this.#used = before;
    return this.#table(lengths);
  }

  /**
   * Reads a picture, before any of its changes are undone. Only the `main` one can
   * have several groups of codes.
   */
  async picture(width: number, height: number, main = false): Promise<Int32Array<ArrayBuffer>> {
    const caches = this.bits(1) === 1;
    const cacheBits = caches ? this.bits(4) : 0;
    if (caches && (cacheBits < 1 || cacheBits > 11)) {
      throw refused('is damaged');
    }
    const cache = new Int32Array(caches ? 1 << cacheBits : 0);
    let groups: Int32Array | undefined;
    let blockBits = 0;
    // Which of the stored groups the picture uses, in the order it does. The
    // others take no room.
    const used = new Map<number, number>([[0, 0]]);
    let stored = 1;
    if (main && this.bits(1) === 1) {
      blockBits = this.bits(3) + 2;
      groups = await this.picture(blocksIn(width, blockBits), blocksIn(height, blockBits));
      used.clear();
      for (const [block, texel] of groups.entries()) {
        if (block % 4_096 === 0 && due()) {
          await turn();
        }
        const group = (texel >> 8) & 0xffff;
        stored = Math.max(stored, group + 1);
        used.set(group, used.get(group) ?? used.size);
        groups[block] = used.get(group)!;
      }
    }
    const before = this.#used;
    const codes = new Int32Array(used.size * 5);
    for (let group = 0; group < stored; group += 1) {
      const start = this.#used;
      const tables = [CACHED + cache.length, BYTES, BYTES, BYTES, DISTANCES].map((count) =>
        this.#code(count),
      );
      const place = used.get(group);
      if (place === undefined) {
        this.#used = start;
      } else {
        codes.set(tables, place * 5);
      }
      if (due()) {
        await turn();
      }
    }
    const texels = new Int32Array(width * height);
    const progress = { texels, width, codes, groups, blockBits, cache, cacheBits, at: 0, cached: 0 };
    while (progress.at < texels.length) {
      this.#texels(progress);
      if (due()) {
        await turn();
      }
    }
    this.#used = before;
    return texels;
  }

  /** Reads the next piece of a picture. */
  #texels(progress: Progress): void {
    const { texels, width, codes, groups, blockBits, cache, cacheBits } = progress;
    const view = this.#view;
    const entries = this.#entries;
    const end = this.#end;
    const across = blocksIn(width, blockBits);
    const until = Math.min(texels.length, progress.at + PIECE_TEXELS);
    let { at: texel, cached } = progress;
    let at = this.#at;
    // The tables of the group in use, and the bits that the first of each looks up.
    let group = -1;
    let green = 0;
    let greenMask = 0;
    let red = 0;
    let redMask = 0;
    let blue = 0;
    let blueMask = 0;
    let alpha = 0;
    let alphaMask = 0;
    let distances = 0;
    // Often only green varies, and the rest is the same everywhere.
    let plain = false;
    let rest = 0;
    while (texel < until) {
      // All texels up to the edge of the block, or of the piece, share a group.
      let next = 0;
      let stop = until;
      if (groups) {
        const y = Math.floor(texel / width);
        const x = texel - y * width;
        next = groups[(y >> blockBits) * across + (x >> blockBits)];
        stop = texel - x + Math.min(width, ((x >> blockBits) + 1) << blockBits);
      }
      if (next !== group) {
        group = next;
        const first = group * 5;
        green = codes[first] >> 4;
        greenMask = (1 << (codes[first] & 15)) - 1;
        red = codes[first + 1] >> 4;
        redMask = (1 << (codes[first + 1] & 15)) - 1;
        blue = codes[first + 2] >> 4;
        blueMask = (1 << (codes[first + 2] & 15)) - 1;
        alpha = codes[first + 3] >> 4;
        alphaMask = (1 << (codes[first + 3] & 15)) - 1;
        distances = codes[first + 4];
        plain = (redMask | blueMask | alphaMask) === 0;
        rest = plain
          ? ((entries[alpha] >> 4) << 24) | ((entries[red] >> 4) << 16) | (entries[blue] >> 4)
          : 0;
      }
      while (texel < stop) {
        if (at > end) {
          throw refused('is cut off');
        }
        let word = view.getUint32(at >> 3, true) >>> (at & 7);
        let entry = entries[green + (word & greenMask)];
        if (entry < 0) {
          entry = entries[(-entry >> 4) + ((word >>> ROOT) & ((1 << (-entry & 15)) - 1))];
        }
        let taken = entry & 15;
        at += taken;
        const value = entry >> 4;
        if (value < COPIES) {
          if (plain) {
            texels[texel] = rest | (value << 8);
            texel += 1;
            continue;
          }
          // A word has at least 25 bits left: enough for one code of up to 10 bits
          // and one of 15.
          word = taken > 10 ? view.getUint32(at >> 3, true) >>> (at & 7) : word >>> taken;
          let one = entries[red + (word & redMask)];
          if (one < 0) {
            one = entries[(-one >> 4) + ((word >>> ROOT) & ((1 << (-one & 15)) - 1))];
          }
          at += one & 15;
          word = view.getUint32(at >> 3, true) >>> (at & 7);
          let two = entries[blue + (word & blueMask)];
          if (two < 0) {
            two = entries[(-two >> 4) + ((word >>> ROOT) & ((1 << (-two & 15)) - 1))];
          }
          taken = two & 15;
          at += taken;
          word = taken > 10 ? view.getUint32(at >> 3, true) >>> (at & 7) : word >>> taken;
          let three = entries[alpha + (word & alphaMask)];
          if (three < 0) {
            three = entries[(-three >> 4) + ((word >>> ROOT) & ((1 << (-three & 15)) - 1))];
          }
          at += three & 15;
          texels[texel] = ((three >> 4) << 24) | ((one >> 4) << 16) | (value << 8) | (two >> 4);
          texel += 1;
        } else if (value < CACHED) {
          this.#at = at;
          const length = this.#span(value - COPIES);
          const code = this.#span(this.#value(distances));
          at = this.#at;
          const distance =
            code > 120 ? code - 120 : Math.max(1, NEAR[code * 2 - 2] + NEAR[code * 2 - 1] * width);
          if (distance > texel || length > texels.length - texel) {
            throw refused('is damaged');
          }
          for (const last = texel + length; texel < last; texel += 1) {
            texels[texel] = texels[texel - distance];
          }
        } else {
          // Every colour goes into the cache, but only once one is taken out.
          for (; cached < texel; cached += 1) {
            const color = texels[cached];
            cache[Math.imul(0x1e35_a7bd, color) >>> (32 - cacheBits)] = color;
          }
          texels[texel] = cache[value - CACHED];
          texel += 1;
        }
      }
    }
    if (at > end) {
      throw refused('is cut off');
    }
    this.#at = at;
    progress.at = texel;
    progress.cached = cached;
  }
}

/** Adds two texels, each channel by itself. */
const sum = (a: number, b: number): number =>
  (((a & 0xff00_ff00) + (b & 0xff00_ff00)) & 0xff00_ff00) |
  (((a & 0xff_00ff) + (b & 0xff_00ff)) & 0xff_00ff);
/** The mean of each channel of two texels, rounded down. */
const mean = (a: number, b: number): number => ((((a ^ b) & 0xfefe_fefe) >>> 1) + (a & b)) | 0;
const byte = (value: number): number => (value < 0 ? 0 : value > 255 ? 255 : value);
/** The left and the upper texel less the one between them. */
const slope = (left: number, above: number, corner: number): number =>
  (byte((left >>> 24) + (above >>> 24) - (corner >>> 24)) << 24) |
  (byte(((left >> 16) & 255) + ((above >> 16) & 255) - ((corner >> 16) & 255)) << 16) |
  (byte(((left >> 8) & 255) + ((above >> 8) & 255) - ((corner >> 8) & 255)) << 8) |
  byte((left & 255) + (above & 255) - (corner & 255));
const further = (middle: number, corner: number): number =>
  byte(middle + (((middle - corner) / 2) | 0));
/** The middle of the two, moved half as far again from the one between them. */
const halfSlope = (middle: number, corner: number): number =>
  (further(middle >>> 24, corner >>> 24) << 24) |
  (further((middle >> 16) & 255, (corner >> 16) & 255) << 16) |
  (further((middle >> 8) & 255, (corner >> 8) & 255) << 8) |
  further(middle & 255, corner & 255);
/** How far two texels are apart, over all channels. */
const apart = (a: number, b: number): number =>
  Math.abs((a >>> 24) - (b >>> 24)) +
  Math.abs(((a >> 16) & 255) - ((b >> 16) & 255)) +
  Math.abs(((a >> 8) & 255) - ((b >> 8) & 255)) +
  Math.abs((a & 255) - (b & 255));

/** Undoes one change to the rows from `top` to before `bottom`. */
type Undo = (texels: Int32Array, width: number, top: number, bottom: number) => void;

/** Texels were stored as what they differ by from a guess, made as each block says. */
function unguess(bits: number, guesses: Int32Array): Undo {
  return (texels, width, top, bottom) => {
    const across = blocksIn(width, bits);
    let row = top;
    if (row === 0) {
      texels[0] = sum(texels[0], BLACK);
      for (let at = 1; at < width; at += 1) {
        texels[at] = sum(texels[at], texels[at - 1]);
      }
      row = 1;
    }
    for (; row < bottom; row += 1) {
      const start = row * width;
      texels[start] = sum(texels[start], texels[start - width]);
      for (let block = 0; block < across; block += 1) {
        const guess = (guesses[(row >> bits) * across + block] >> 8) & 15;
        const end = start + Math.min(width, (block + 1) << bits);
        guessed(guess, texels, start + Math.max(1, block << bits), end, width);
      }
    }
  };
}

/**
 * Undoes one kind of guess from `at` to `end`. A loop for each kind: choosing
 * for every texel takes much longer. The texel up and to the right of a row's
 * last one is the first of the row itself, as the format has it.
 */
function guessed(guess: number, texels: Int32Array, at: number, end: number, width: number): void {
  let left = texels[at - 1];
  let above = at - width;
  switch (guess) {
    case 1:
      for (; at < end; at += 1) {
        texels[at] = left = sum(texels[at], left);
      }
      return;
    case 2:
      for (; at < end; at += 1, above += 1) {
        texels[at] = sum(texels[at], texels[above]);
      }
      return;
    case 3:
      for (; at < end; at += 1, above += 1) {
        texels[at] = sum(texels[at], texels[above + 1]);
      }
      return;
    case 4:
      for (; at < end; at += 1, above += 1) {
        texels[at] = sum(texels[at], texels[above - 1]);
      }
      return;
    case 5:
      for (; at < end; at += 1, above += 1) {
        texels[at] = left = sum(texels[at], mean(mean(left, texels[above + 1]), texels[above]));
      }
      return;
    case 6:
      for (; at < end; at += 1, above += 1) {
        texels[at] = left = sum(texels[at], mean(left, texels[above - 1]));
      }
      return;
    case 7:
      for (; at < end; at += 1, above += 1) {
        texels[at] = left = sum(texels[at], mean(left, texels[above]));
      }
      return;
    case 8:
      for (; at < end; at += 1, above += 1) {
        texels[at] = sum(texels[at], mean(texels[above - 1], texels[above]));
      }
      return;
    case 9:
      for (; at < end; at += 1, above += 1) {
        texels[at] = sum(texels[at], mean(texels[above], texels[above + 1]));
      }
      return;
    case 10:
      for (; at < end; at += 1, above += 1) {
        const [before, after] = [mean(left, texels[above - 1]), mean(texels[above], texels[above + 1])];
        texels[at] = left = sum(texels[at], mean(before, after));
      }
      return;
    case 11:
      for (; at < end; at += 1, above += 1) {
        const [up, corner] = [texels[above], texels[above - 1]];
        texels[at] = left = sum(texels[at], apart(up, corner) < apart(left, corner) ? left : up);
      }
      return;
    case 12:
      for (; at < end; at += 1, above += 1) {
        texels[at] = left = sum(texels[at], slope(left, texels[above], texels[above - 1]));
      }
      return;
    case 13:
      for (; at < end; at += 1, above += 1) {
        const middle = mean(left, texels[above]);
        texels[at] = left = sum(texels[at], halfSlope(middle, texels[above - 1]));
      }
      return;
    default:
      for (; at < end; at += 1) {
        texels[at] = sum(texels[at], BLACK);
      }
  }
}

/** Red and blue were stored less a share of green, and blue less one of red. */
function uncross(bits: number, shares: Int32Array): Undo {
  return (texels, width, top, bottom) => {
    const across = blocksIn(width, bits);
    for (let row = top; row < bottom; row += 1) {
      let at = row * width;
      for (let block = 0; block < across; block += 1) {
        const share = shares[(row >> bits) * across + block];
        // The three shares and the channels count as signed bytes.
        const [greenInRed, greenInBlue] = [(share << 24) >> 24, (share << 16) >> 24];
        const redInBlue = (share << 8) >> 24;
        const end = row * width + Math.min(width, (block + 1) << bits);
        for (; at < end; at += 1) {
          const texel = texels[at];
          const green = (texel << 16) >> 24;
          const red = ((texel >> 16) + ((greenInRed * green) >> 5)) & 255;
          const blue = texel + ((greenInBlue * green) >> 5) + ((redInBlue * ((red << 24) >> 24)) >> 5);
          texels[at] = (texel & 0xff00_ff00) | (red << 16) | (blue & 255);
        }
      }
    }
  };
}

/** Red and blue were stored less green. */
const addGreen: Undo = (texels, width, top, bottom) => {
  for (let at = top * width; at < bottom * width; at += 1) {
    const texel = texels[at];
    const green = (texel >> 8) & 255;
    texels[at] = (texel & 0xff00_ff00) | (((texel & 0xff_00ff) + ((green << 16) | green)) & 0xff_00ff);
  }
};

/** Texels were stored as numbers of colours, 2 ** `bits` of them in one. */
async function colored(
  packed: Int32Array<ArrayBuffer>,
  width: number,
  height: number,
  colors: Int32Array,
  bits: number,
): Promise<Int32Array<ArrayBuffer>> {
  const texels = bits === 0 ? packed : new Int32Array(width * height);
  // A number past the end of the palette is clear.
  const palette = new Int32Array(256);
  palette.set(colors);
  const [across, each, last] = [blocksIn(width, bits), 8 >> bits, (1 << bits) - 1];
  const mask = (1 << each) - 1;
  await byRows(width, height, (top, bottom) => {
    for (let row = top; row < bottom; row += 1) {
      for (let x = 0; x < width; x += 1) {
        const numbers = (packed[row * across + (x >> bits)] >> 8) & 255;
        texels[row * width + x] = palette[(numbers >> ((x & last) * each)) & mask];
      }
    }
  });
  return texels;
}

/** Does `work` on all rows, a few at a time. */
async function byRows(width: number, height: number, work: (top: number, bottom: number) => void): Promise<void> {
  const rows = Math.max(1, Math.floor(PIECE_TEXELS / width));
  for (let top = 0; top < height; top += rows) {
    work(top, Math.min(height, top + rows));
    if (due()) {
      await turn();
    }
  }
}

/**
 * Decodes a WebP saved without loss to RGBA8. What the file says about whether it
 * uses alpha is only a hint, so its alpha counts either way.
 *
 * Fails with `invalid-figure` for one with loss, an animated, a damaged and a cut
 * off one, and with `limit-exceeded` for one too large for a texture, before room
 * is made for it.
 */
export async function decodeWebp(
  bytes: Uint8Array,
): Promise<{ width: number; height: number; rgba: Uint8Array }> {
  const reader = new Reader(await pictureOf(bytes));
  if (reader.bits(8) !== 0x2f) {
    throw refused('is damaged');
  }
  const [width, height] = [reader.bits(14) + 1, reader.bits(14) + 1];
  reader.bits(1);
  if (reader.bits(3) !== 0) {
    throw refused('is of an unknown version');
  }
  checkTextureSize(width, height);
  // What was done to the texels before they were stored, each at most once.
  const seen = new Set<number>();
  const undo: ((texels: Int32Array<ArrayBuffer>) => Promise<Int32Array<ArrayBuffer>>)[] = [];
  // A palette of few colours packs several texels into one.
  let stored = width;
  while (reader.bits(1) === 1) {
    const change = reader.bits(2);
    if (seen.has(change)) {
      throw refused('is damaged');
    }
    seen.add(change);
    const across = stored;
    if (change === 3) {
      const colors = await reader.picture(reader.bits(8) + 1, 1);
      for (let at = 1; at < colors.length; at += 1) {
        colors[at] = sum(colors[at], colors[at - 1]);
      }
      const bits = colors.length <= 2 ? 3 : colors.length <= 4 ? 2 : colors.length <= 16 ? 1 : 0;
      stored = blocksIn(across, bits);
      undo.push((texels) => colored(texels, across, height, colors, bits));
      continue;
    }
    let way = addGreen;
    if (change !== 2) {
      const bits = reader.bits(3) + 2;
      const blocks = await reader.picture(blocksIn(across, bits), blocksIn(height, bits));
      way = change === 0 ? unguess(bits, blocks) : uncross(bits, blocks);
    }
    undo.push(async (texels) => {
      await byRows(across, height, (top, bottom) => way(texels, across, top, bottom));
      return texels;
    });
  }
  let texels = await reader.picture(stored, height, true);
  for (const step of undo.reverse()) {
    texels = await step(texels);
  }
  // The bytes go where the texels were, so a large picture needs room only once.
  const rgba = new Uint8Array(texels.buffer);
  await byRows(width, height, (top, bottom) => {
    for (let at = top * width; at < bottom * width; at += 1) {
      const texel = texels[at];
      rgba[at * 4] = texel >> 16;
      rgba[at * 4 + 1] = texel >> 8;
      rgba[at * 4 + 2] = texel;
      rgba[at * 4 + 3] = texel >>> 24;
    }
  });
  return { width, height, rgba };
}
