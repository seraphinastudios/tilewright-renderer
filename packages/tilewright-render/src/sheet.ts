// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Decodes the sheets of figures to the exact numbers their files hold. A
 * browser's own decoder corrects colours, and a canvas loses the colour of clear
 * and faint texels.
 */

import { TilewrightError } from './errors.js';
import { checkTextureSize } from './limits.js';
import { due, inLine, turn } from './turns.js';
import { decodeWebp, isWebp } from './webp.js';

const SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
/** How many bytes a pixel of 8 bits a channel takes, by the PNG's colour type. */
const CHANNELS: Readonly<Record<number, number>> = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };
/** How much of a file is inflated at a time: at most about 4 MB come out. */
const PIECE_BYTES = 4_096;
/** How much of a file is checked before looking whether the page needs a turn. */
const CHECKED_BYTES = 65_536;

/** A sheet's pixels, as `uploadTexture` takes them. */
export interface SheetPixels {
  readonly width: number;
  readonly height: number;
  /** Row-major, unpremultiplied RGBA8 pixels. */
  readonly rgba: Uint8Array;
}

const CRC_TABLE = Uint32Array.from({ length: 256 }, (_, byte) => {
  let crc = byte;
  for (let bit = 0; bit < 8; bit += 1) {
    crc = (crc >>> 1) ^ (crc & 1 ? 0xedb8_8320 : 0);
  }
  return crc;
});

/** The checksum that a PNG keeps for the type and data of each chunk. */
async function crc32(bytes: Uint8Array): Promise<number> {
  let crc = 0xffff_ffff;
  for (let at = 0; at < bytes.length; at += CHECKED_BYTES) {
    if (due()) {
      await turn();
    }
    for (const byte of bytes.subarray(at, at + CHECKED_BYTES)) {
      crc = (crc >>> 8) ^ (CRC_TABLE[(crc ^ byte) & 255] as number);
    }
  }
  return ~crc >>> 0;
}

function refused(what: string): TilewrightError {
  return new TilewrightError('invalid-figure', `the PNG of a sheet ${what}`);
}

const viewOf = (bytes: Uint8Array): DataView =>
  new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);

/** The data of every chunk that says something about the pixels, by type. */
async function chunksOf(bytes: Uint8Array<ArrayBuffer>): Promise<Map<string, Uint8Array<ArrayBuffer>[]>> {
  const view = viewOf(bytes);
  const chunks = new Map<string, Uint8Array<ArrayBuffer>[]>(
    ['IHDR', 'PLTE', 'tRNS', 'IDAT'].map((type) => [type, []]),
  );
  let at = SIGNATURE.length;
  let type = '';
  while (type !== 'IEND') {
    const end = at + 12 <= bytes.length ? at + 12 + view.getUint32(at) : Infinity;
    if (end > bytes.length) {
      throw refused('is cut off');
    }
    type = String.fromCharCode(...bytes.subarray(at + 4, at + 8));
    // Also for what is left out: damage may have changed the type.
    if ((await crc32(bytes.subarray(at + 4, end - 4))) !== view.getUint32(end - 4)) {
      throw refused('is damaged');
    }
    const known = chunks.get(type);
    if (known) {
      known.push(bytes.subarray(at + 8, end - 4));
    } else if (type !== 'IEND' && /^[A-Z]/.test(type)) {
      // A capital first letter marks a chunk that a decoder cannot do without.
      throw refused(`needs ${type}, which is not known`);
    }
    at = end;
  }
  return chunks;
}

function* piecesOf(
  data: readonly Uint8Array<ArrayBuffer>[],
): Generator<Uint8Array<ArrayBuffer>, undefined> {
  for (const part of data) {
    for (let at = 0; at < part.length; at += PIECE_BYTES) {
      yield part.subarray(at, at + PIECE_BYTES);
    }
  }
}

/**
 * Inflates to exactly `length` bytes, however much the data claims to hold. Some
 * browsers inflate all they are given before they hand anything out, so they are
 * given a little at a time.
 */
async function inflate(data: Uint8Array<ArrayBuffer>[], length: number): Promise<Uint8Array> {
  const bytes = new Uint8Array(length);
  const pieces = piecesOf(data);
  const source = new ReadableStream<Uint8Array<ArrayBuffer>>({
    pull(controller) {
      const { value } = pieces.next();
      if (value) {
        controller.enqueue(value);
      } else {
        controller.close();
      }
    },
  });
  const reader = source.pipeThrough(new DecompressionStream('deflate')).getReader();
  let at = 0;
  for (;;) {
    // What comes out is ready at once, so waiting for it is no turn for the page.
    if (due()) {
      await turn();
    }
    let part: ReadableStreamReadResult<Uint8Array>;
    try {
      part = await reader.read();
    } catch {
      throw refused('is damaged');
    }
    if (part.done) {
      break;
    }
    if (at + part.value.length > length) {
      reader.cancel().catch(() => {});
      throw refused('holds more than its pixels');
    }
    bytes.set(part.value, at);
    at += part.value.length;
  }
  if (at < length) {
    throw refused('is cut off');
  }
  return bytes;
}

/** Undoes a row's filter in place. `before` is the row above, `step` the bytes of a pixel. */
function unfilter(filter: number, row: Uint8Array, before: Uint8Array, step: number): void {
  const { length } = row;
  const from = (bytes: Uint8Array, at: number): number => (at < 0 ? 0 : (bytes[at] as number));
  switch (filter) {
    case 0:
      return;
    case 1:
      for (let at = step; at < length; at += 1) {
        (row[at] as number) += row[at - step] as number;
      }
      return;
    case 2:
      for (let at = 0; at < length; at += 1) {
        (row[at] as number) += before[at] as number;
      }
      return;
    case 3:
      for (let at = 0; at < length; at += 1) {
        (row[at] as number) += (from(row, at - step) + (before[at] as number)) >> 1;
      }
      return;
    case 4:
      for (let at = 0; at < length; at += 1) {
        const left = from(row, at - step);
        const above = before[at] as number;
        const corner = from(before, at - step);
        const a = Math.abs(above - corner);
        const b = Math.abs(left - corner);
        const c = Math.abs(left + above - 2 * corner);
        (row[at] as number) += a <= b && a <= c ? left : b <= c ? above : corner;
      }
      return;
    default:
      throw refused('is damaged');
  }
}

/**
 * The RGBA of every value a PNG in grey or with a palette may use. A palette can
 * be shorter than the values reach.
 */
function tableOf(depth: number, palette?: Uint8Array, clear?: Uint8Array): Uint8Array {
  const count = palette ? Math.min(palette.length / 3, 2 ** depth) : 2 ** depth;
  const table = new Uint8Array(count * 4);
  for (let value = 0; value < count; value += 1) {
    const grey = Math.round((value * 255) / (2 ** depth - 1));
    const alpha = palette ? (clear?.[value] ?? 255) : clear?.[1] === value ? 0 : 255;
    table.set([...(palette?.subarray(value * 3, value * 3 + 3) ?? [grey, grey, grey]), alpha], value * 4);
  }
  return table;
}

/**
 * Decodes a sheet, a PNG or a WebP saved without loss, to the exact numbers it
 * holds, for `uploadTexture`: the same in every browser, with nothing lost where
 * it is clear or faint. A colour profile or gamma value in the file is ignored.
 * The first bytes tell the two apart, whatever the file is called. They are copied,
 * so their memory may be used again at once.
 *
 * Fails with `invalid-figure` for any other file, one that is cut off or damaged,
 * a PNG that is interlaced or has 16 bits a channel, and a WebP that has loss or is
 * animated, and with `limit-exceeded` for one too large for a texture, before room
 * is made for it. A WebP has no checksum, so damage can also change its pixels.
 */
export async function decodeSheet(sheet: ArrayBuffer | Uint8Array): Promise<SheetPixels> {
  // A copy, as the caller may use its memory again before this file's turn comes.
  const bytes = new Uint8Array(sheet instanceof Uint8Array ? sheet : new Uint8Array(sheet));
  return inLine(() => (isWebp(bytes) ? decodeWebp(bytes) : decodePng(bytes)));
}

async function decodePng(bytes: Uint8Array<ArrayBuffer>): Promise<SheetPixels> {
  if (!SIGNATURE.every((byte, index) => bytes[index] === byte)) {
    throw new TilewrightError('invalid-figure', 'a sheet must be a PNG or a WebP');
  }
  const chunks = await chunksOf(bytes);
  const [head, palette, clear] = ['IHDR', 'PLTE', 'tRNS'].map((type) => chunks.get(type)?.[0]);
  if (head?.length !== 13) {
    throw refused('has no header');
  }
  const [width, height] = [viewOf(head).getUint32(0), viewOf(head).getUint32(4)];
  if (width === 0 || height === 0) {
    throw refused('has no pixels');
  }
  checkTextureSize(width, height);
  const [depth, type, ...ways] = [...head.subarray(8)] as [number, number, ...number[]];
  const channels = CHANNELS[type];
  const byTable = type === 0 || type === 3;
  if (channels === undefined || !(depth === 8 || (byTable && [1, 2, 4].includes(depth)))) {
    throw refused('must have 8 bits a channel, or a palette');
  }
  if (ways.some((way) => way !== 0)) {
    throw refused('must not be interlaced');
  }
  if (type === 3 && !palette) {
    throw refused('has no palette');
  }
  if (type === 3 && palette && palette.length % 3 !== 0) {
    throw refused('is damaged');
  }
  const stride = Math.ceil((width * channels * depth) / 8);
  const rows = await inflate(chunks.get('IDAT') ?? [], height * (stride + 1));
  const table = byTable ? tableOf(depth, type === 3 ? palette : undefined, clear) : undefined;
  const rgba = new Uint8Array(width * height * 4);
  let before: Uint8Array = new Uint8Array(stride);
  let out = 0;
  for (let y = 0; y < height; y += 1) {
    if (due()) {
      await turn();
    }
    const start = y * (stride + 1);
    const row = rows.subarray(start + 1, start + 1 + stride);
    unfilter(rows[start] as number, row, before, channels);
    before = row;
    if (type === 6) {
      rgba.set(row, out);
      out += stride;
      continue;
    }
    for (let x = 0; x < width; x += 1, out += 4) {
      if (table) {
        const bit = x * depth;
        const value = ((row[bit >> 3] as number) >> (8 - depth - (bit & 7))) & (2 ** depth - 1);
        if (value * 4 >= table.length) {
          throw refused('uses colours that its palette lacks');
        }
        for (let channel = 0; channel < 4; channel += 1) {
          rgba[out + channel] = table[value * 4 + channel] as number;
        }
      } else if (type === 4) {
        rgba.fill(row[x * 2] as number, out, out + 3);
        rgba[out + 3] = row[x * 2 + 1] as number;
      } else {
        const at = x * 3;
        const hidden = clear && [0, 1, 2].every((c) => row[at + c] === clear[c * 2 + 1]);
        for (let channel = 0; channel < 3; channel += 1) {
          rgba[out + channel] = row[at + channel] as number;
        }
        rgba[out + 3] = hidden ? 0 : 255;
      }
    }
  }
  return { width, height, rgba };
}
