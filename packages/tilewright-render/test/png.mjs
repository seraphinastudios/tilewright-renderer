// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Writes PNG files for the tests, good ones and bad ones.

import { crc32, deflateSync } from 'node:zlib';

export const START = [137, 80, 78, 71, 13, 10, 26, 10];
const CHANNELS = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 };

/** One chunk, with its checksum. */
export function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), Buffer.from(data)]);
  const [length, checksum] = [Buffer.alloc(4), Buffer.alloc(4)];
  length.writeUInt32BE(data.length);
  checksum.writeUInt32BE(crc32(body));
  return Buffer.concat([length, body, checksum]);
}

/** Every row of samples, packed to `depth` bits each and filtered. */
function rowsOf({ width, type, depth, data, filter }) {
  const channels = CHANNELS[type] ?? 1;
  const rows = [];
  const across = width * channels;
  let before = new Uint8Array(Math.ceil((across * depth) / 8));
  for (let y = 0; y * across < data.length; y += 1) {
    const row = new Uint8Array(before.length);
    for (let x = 0; x < across; x += 1) {
      const bit = x * depth;
      row[bit >> 3] |= data[y * across + x] << (depth === 16 ? 0 : 8 - depth - (bit & 7));
    }
    const way = typeof filter === 'function' ? filter(y) : filter;
    rows.push(way, ...row.map((value, at) => value - predicted(way, row, before, at, channels)));
    before = row;
  }
  return Buffer.from(rows);
}

function predicted(way, row, before, at, step) {
  const [left, above, corner] = [row[at - step] ?? 0, before[at], before[at - step] ?? 0];
  const guess = left + above - corner;
  const nearest = [left, above, corner].reduce((best, value) =>
    Math.abs(guess - value) < Math.abs(guess - best) ? value : best,
  );
  return [0, left, above, Math.floor((left + above) / 2), nearest][way] ?? 0;
}

/**
 * A PNG of samples. `clear` is its tRNS chunk, `extras` go before the pixels,
 * `pieces` is the number of chunks these lie in, and `stream` replaces them.
 */
export function pngOf({
  width,
  height,
  type,
  data,
  depth = 8,
  filter = 0,
  interlace = 0,
  palette,
  clear,
  extras = [],
  pieces = 1,
  stream = deflateSync(rowsOf({ width, type, depth, data, filter })),
}) {
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width, 0);
  head.writeUInt32BE(height, 4);
  head.set([depth, type, 0, 0, interlace], 8);
  const size = Math.ceil(stream.length / Math.max(pieces, 1));
  const parts = Array.from({ length: pieces }, (_, at) => stream.subarray(at * size, (at + 1) * size));
  return new Uint8Array(
    Buffer.concat([
      Buffer.from(START),
      chunk('IHDR', head),
      ...extras,
      ...(palette ? [chunk('PLTE', palette)] : []),
      ...(clear ? [chunk('tRNS', clear)] : []),
      ...parts.map((part) => chunk('IDAT', part)),
      chunk('IEND', []),
    ]),
  );
}
