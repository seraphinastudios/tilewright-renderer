// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// A fixed set of WebP files, good ones and bad ones, all made here. They are kept in
// webp-files.json, because the command line's tests in Rust read the same ones with
// another reader. `node test/webp-files.mjs` writes it again.

import { createHash } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { decodeSheet } from '../dist/index.js';
import { Bits, chance, extended, fileOf, part, pictureOf, webpOf } from './webp.mjs';

/** Every way to change a picture by itself, and together. */
const WAYS = [
  [],
  ['green'],
  ['cross'],
  ['guess'],
  ['index'],
  ['guess', 'cross', 'green'],
  ['green', 'guess'],
  ['index', 'guess'],
  ['index', 'cross', 'green', 'guess'],
];

/**
 * A picture of up to `colors` colours, or of any. A third of it is clear, but keeps
 * its colour, and a third is faint.
 */
export function texelsOf(width, height, colors, seed) {
  const random = chance(seed);
  const texel = () => {
    const alpha = [0, 1 + random(8), random(256)][random(3)];
    return [random(256), random(256), random(256), alpha];
  };
  const palette = Array.from({ length: colors ?? 0 }, texel);
  let last = palette[0] ?? texel();
  const texels = Array.from({ length: width * height }, () => {
    if (random(3) === 0) {
      last = colors ? palette[random(colors)] : texel();
    }
    return last;
  });
  return Uint8Array.from(texels.flat());
}

export function goodFiles() {
  const files = [];
  const add = (name, picture, wrap = (own) => fileOf([own])) =>
    files.push({ name, ...picture, file: wrap(pictureOf(picture)) });
  let seed = 1;
  for (const changes of WAYS) {
    for (const colors of changes.includes('index') ? [2, 4, 16, 90] : [undefined]) {
      const [width, height] = [9 + (seed % 7), 7 + (seed % 5)];
      add(`${changes.join(', ') || 'plain'}, ${colors ?? 'any'} colours`, {
        width,
        height,
        rgba: texelsOf(width, height, colors, seed),
        changes,
        cacheBits: [0, 1, 4, 11][seed % 4],
        blockBits: [0, 2, 3][seed % 3],
        seed,
      });
      seed += 1;
    }
  }
  const small = { width: 5, height: 3, rgba: texelsOf(5, 3, undefined, 99), seed: 99 };
  add('one texel', { width: 1, height: 1, rgba: Uint8Array.of(9, 8, 7, 3) });
  add('one row', { width: 31, height: 1, rgba: texelsOf(31, 1, 6, 97), changes: ['index', 'guess'], seed: 97 });
  add('one column', { width: 1, height: 31, rgba: texelsOf(1, 31, 6, 98), changes: ['guess'], seed: 98 });
  add('alpha that the file calls unused', { ...small, uses: false });
  add('with a profile and more', small, (own) =>
    fileOf([extended(5, 3, 0x3c), part('ICCP', [1, 2, 3]), own, part('EXIF', [4]), part('ABCD', [])]),
  );
  return files;
}

/** A file with the start of a picture, and whatever `put` writes after it. */
function begun(width, height, put = () => {}, [signature, version] = [0x2f, 0]) {
  const bits = new Bits();
  bits.put(signature, 8);
  bits.put(width - 1, 14);
  bits.put(height - 1, 14);
  bits.put(1, 1);
  bits.put(version, 3);
  put(bits);
  return fileOf([part('VP8L', [...bits.bytes, 0, 0, 0, 0])]);
}

/** A code with one value, which takes no bits. */
const single = (bits, value) => {
  bits.put(0b101, 3);
  bits.put(value, 8);
};

/** A code with a value above 255, whose length alone is stored, or those of more. */
function listed(bits, lengths) {
  // 0, 1, 2 and 18 with codes of two bits: 00, 01, 10 and 11, highest bit first.
  bits.put(0, 1);
  bits.put(1, 4);
  [0, 2, 2, 2, 2].forEach((length) => bits.put(length, 3));
  bits.put(1, 1);
  bits.put(5, 3);
  bits.put(lengths.length - 2, 12);
  for (const [value, zeros] of lengths) {
    bits.put([0, 2, 1][value] ?? 3, 2);
    if (value === 18) {
      bits.put(zeros - 11, 7);
    }
  }
}

export function badFiles() {
  const files = [];
  const add = (name, file) => files.push({ name, file });
  const picture = (seed, more) => ({ width: 12, height: 9, rgba: texelsOf(12, 9, 16, seed), seed, ...more });
  const bases = [
    webpOf(picture(201, { changes: ['guess', 'cross', 'green'], cacheBits: 3, blockBits: 2 })),
    webpOf(picture(202, { changes: ['index', 'guess'] })),
    webpOf(picture(203, { cacheBits: 9 })),
  ];
  const own = pictureOf(picture(204));
  const random = chance(7);
  bases.forEach((base, number) => {
    for (const share of [0.3, 0.6, 0.95]) {
      const length = Math.floor(base.length * share);
      add(`file ${number} without its end, from byte ${length}`, base.slice(0, length));
      // Its lengths fit what is left.
      const data = base.slice(20, length);
      add(`picture ${number} without its end, from byte ${length}`, fileOf([part('VP8L', data)]));
    }
    for (let time = 0; time < 12; time += 1) {
      const at = 25 + random(base.length - 25);
      const bit = random(8);
      const file = base.slice();
      file[at] ^= 1 << bit;
      add(`file ${number} with bit ${bit} of byte ${at} turned`, file);
    }
  });
  add('nothing but a name', fileOf([]));
  add('no picture', fileOf([part('EXIF', [1, 2, 3])]));
  add('an empty picture', fileOf([part('VP8L', [])]));
  add('an empty list of parts', fileOf([part('VP8X', [])]));
  add('a part longer than the file', fileOf([own.subarray(0, -40)]));
  add('a picture with loss', fileOf([part('VP8 ', [0, 0, 0, 0])]));
  add('alpha beside a picture with loss', fileOf([extended(12, 9, 16), part('ALPH', [0]), part('VP8 ', [0])]));
  add('an animation', fileOf([extended(12, 9, 2), part('ANIM', Array(6).fill(0)), part('ANMF', Array(24).fill(0))]));
  add('an animation by its frames alone', fileOf([part('ANMF', Array(24).fill(0))]));
  add('an animation beside a picture', fileOf([extended(12, 9, 2), own]));
  add('another signature', begun(4, 4, () => {}, [0x2e, 0]));
  add('another version', begun(4, 4, () => {}, [0x2f, 1]));
  add('too wide', begun(8_193, 1));
  add('too high', begun(1, 16_384));
  add('too large', begun(4_096, 4_096));
  add('the largest there is, without its texels', begun(2_048, 2_047));
  add('the same change twice', begun(4, 4, (bits) => bits.put(0b101_101, 6)));
  for (const size of [0, 12, 15]) {
    add(`a cache of ${size} bits`, begun(4, 4, (bits) => bits.put((size << 2) | 0b10, 6)));
  }
  const texels = (put) => begun(4, 4, (bits) => (bits.put(0, 3), put(bits)));
  // Green value 256 is a copy of one texel. The distance is code 1, the row above.
  const copy = (bits) => listed(bits, [...[138, 118].map((zeros) => [18, zeros]), [1]]);
  add('a copy of what is not there', texels((bits) => (copy(bits), [0, 0, 0, 0].forEach((value) => single(bits, value)))));
  add('codes that leave some bits open', texels((bits) => listed(bits, [[2], [1], [0]])));
  add('codes that need more bits than there are', texels((bits) => listed(bits, [[1], [1], [1]])));
  add('no codes at all', texels((bits) => listed(bits, [[0], [0]])));
  add('one code, but of two bits', texels((bits) => listed(bits, [[2], [0]])));
  add('more zeros than values', texels((bits) => listed(bits, Array(3).fill([18, 138]))));
  add('more lengths than values', texels((bits) => listed(bits, Array(281).fill([0]))));
  return files;
}

/** The SHA-256 of a file's pixels, or the code of the error. */
export async function resultOf(file) {
  try {
    return createHash('sha256').update((await decodeSheet(file)).rgba).digest('hex');
  } catch (error) {
    return error.code ?? String(error);
  }
}

/** The files as they are kept, with what the browser package makes of them. */
export async function kept() {
  const [good, bad] = [[], []];
  for (const { name, width, height, file } of goodFiles()) {
    good.push({ name, width, height, result: await resultOf(file), file: Buffer.from(file).toString('hex') });
  }
  for (const { name, file } of badFiles()) {
    bad.push({ name, result: await resultOf(file), file: Buffer.from(file).toString('hex') });
  }
  return { good, bad };
}

export const KEPT = new URL('webp-files.json', import.meta.url);

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  writeFileSync(KEPT, `${JSON.stringify(await kept(), undefined, 1)}\n`);
}
