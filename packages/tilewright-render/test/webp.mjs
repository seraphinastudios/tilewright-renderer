// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Writes WebP files without loss for the tests, from RFC 9649 alone. It does not
// make small files: it uses every part of the format, chosen by chance from a seed.

const LENGTH_ORDER = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
const BLACK = [0, 0, 0, 255];

/** The same numbers for the same seed, from 0 to below `limit`. */
export function chance(seed) {
  let state = (seed * 2_654_435_761 + 1) >>> 0;
  return (limit) => {
    state = (Math.imul(state ^ (state >>> 15), 2_246_822_519) + 0x9e37_79b9) >>> 0;
    const mixed = Math.imul(state ^ (state >>> 13), 3_266_489_917) >>> 0;
    return Math.floor((((mixed ^ (mixed >>> 16)) >>> 0) / 2 ** 32) * limit);
  };
}

/** Bits, the lowest of a number first. */
export class Bits {
  bytes = [];
  #count = 0;
  put(value, count) {
    for (let bit = 0; bit < count; bit += 1, this.#count += 1) {
      if ((this.#count & 7) === 0) {
        this.bytes.push(0);
      }
      this.bytes[this.bytes.length - 1] |= ((value >>> bit) & 1) << (this.#count & 7);
    }
  }
}

/** Lengths of codes for the values that are used: any full tree, at most `deepest` deep. */
function lengthsFor(used, size, deepest, random) {
  const lengths = new Uint8Array(size);
  const split = (values, depth) => {
    if (values.length === 1) {
      lengths[values[0]] = Math.max(depth, 1);
      return;
    }
    // Each half must still fit below.
    const room = 2 ** (deepest - depth - 1);
    const least = Math.max(1, values.length - room);
    const most = Math.min(values.length - 1, room);
    const at = random(3) === 0 ? least + random(most - least + 1) : random(2) === 0 ? least : most;
    split(values.slice(0, at), depth + 1);
    split(values.slice(at), depth + 1);
  };
  split([...used], 0);
  return lengths;
}

/** The writer of values whose codes have these lengths. */
function coder(bits, lengths) {
  const codes = new Map();
  let code = 0;
  for (let length = 1; length <= 15; length += 1) {
    lengths.forEach((own, value) => {
      if (own === length) {
        codes.set(value, [code, length]);
        code += 1;
      }
    });
    code *= 2;
  }
  return (value) => {
    if (codes.size === 1) {
      return;
    }
    const [own, length] = codes.get(value);
    for (let bit = length - 1; bit >= 0; bit -= 1) {
      bits.put(own >> bit, 1);
    }
  };
}

function putCode(bits, used, size, random) {
  const values = [...(used.size > 0 ? used : [0])].sort((a, b) => a - b);
  if (values.length <= 2 && values.at(-1) < 256 && random(4) > 0) {
    const wide = values[0] > 1 || random(2) === 1;
    bits.put(1, 1);
    bits.put(values.length - 1, 1);
    bits.put(Number(wide), 1);
    bits.put(values[0], wide ? 8 : 1);
    if (values.length === 2) {
      bits.put(values[1], 8);
    }
    const lengths = new Uint8Array(size);
    values.forEach((value) => (lengths[value] = 1));
    return coder(bits, lengths);
  }
  const lengths = lengthsFor(values, size, 15, random);
  // The lengths, with repeated ones and zeros shortened: a value, more bits, how many.
  const parts = [];
  // Without what follows the last value, or with it.
  const short = random(2) === 1;
  const end = short ? Math.max(values.at(-1) + 1, 2) : size;
  let repeated = 8;
  for (let at = 0; at < end; ) {
    let run = 1;
    while (at + run < end && lengths[at + run] === lengths[at]) {
      run += 1;
    }
    if (lengths[at] === 0 && run >= 11) {
      const times = Math.min(run, 138);
      parts.push([18, times - 11, 7]);
      at += times;
    } else if (lengths[at] === 0 && run >= 3) {
      parts.push([17, run - 3, 3]);
      at += run;
    } else if (lengths[at] === repeated && run >= 3) {
      const times = Math.min(run, 6);
      parts.push([16, times - 3, 2]);
      at += times;
    } else {
      parts.push([lengths[at], 0, 0]);
      repeated = lengths[at] || repeated;
      at += 1;
    }
  }
  while (parts.length < 2) {
    parts.push([0, 0, 0]);
  }
  const lengthsOfLengths = lengthsFor(new Set(parts.map(([value]) => value)), 19, 7, random);
  bits.put(0, 1);
  const stored = Math.max(4, LENGTH_ORDER.findLastIndex((value) => lengthsOfLengths[value] > 0) + 1);
  bits.put(stored - 4, 4);
  LENGTH_ORDER.slice(0, stored).forEach((value) => bits.put(lengthsOfLengths[value], 3));
  bits.put(Number(short), 1);
  if (short) {
    bits.put(5, 3);
    bits.put(parts.length - 2, 12);
  }
  const put = coder(bits, lengthsOfLengths);
  for (const [value, more, count] of parts) {
    put(value);
    bits.put(more, count);
  }
  return coder(bits, lengths);
}

/** A length or a distance as its first part, more bits, and how many. */
function spanOf(value) {
  if (value <= 4) {
    return [value - 1, 0, 0];
  }
  const count = 30 - Math.clz32(value - 1);
  const half = ((value - 1) >> count) & 1;
  return [2 * count + 2 + half, (value - 1) & (2 ** count - 1), count];
}

const wordOf = ([red, green, blue, alpha]) => ((alpha << 24) | (red << 16) | (green << 8) | blue) >>> 0;

/** Rows of blocks as pictures: one texel for each block. */
const blocksOf = (width, height, bits, texel) => {
  const [across, down] = [width, height].map((side) => Math.ceil(side / 2 ** bits));
  return { width: across, height: down, texels: Array.from({ length: across * down }, texel) };
};

/**
 * The places that distance codes 1 to 120 mean, as how far to the left and how many
 * rows up: up to 8 to the left, 7 to the right and 7 up, the nearest first. This gives
 * the format's list by a rule, so a slip in the reader's own copy shows.
 */
const NEAR = Array.from({ length: 8 * 16 }, (_, at) => [(at % 16) - 7, at >> 4])
  .filter(([left, up]) => up > 0 || left > 0)
  .sort(([a, b], [c, d]) => a * a + b * b - c * c - d * d || Math.abs(a) - Math.abs(c) || c - a);

function putPicture(bits, { width, texels }, random, { cacheBits = 0, main, blockBits = 0 }) {
  bits.put(Number(cacheBits > 0), 1);
  if (cacheBits > 0) {
    bits.put(cacheBits, 4);
  }
  const words = texels.map(wordOf);
  let groupOf = () => 0;
  let groups = 1;
  if (main) {
    bits.put(Number(blockBits > 0), 1);
    if (blockBits > 0) {
      bits.put(blockBits - 2, 3);
      // Some numbers are left out, so that there are groups that nothing uses.
      const blocks = blocksOf(width, texels.length / width, blockBits, () => [0, random(4) * 2, random(256), 255]);
      putPicture(bits, blocks, random, {});
      groupOf = (at) =>
        blocks.texels[(Math.floor(at / width) >> blockBits) * blocks.width + ((at % width) >> blockBits)][1];
      groups = Math.max(...blocks.texels.map((texel) => texel[1])) + 1;
    }
  }
  const cache = new Array(2 ** cacheBits).fill(0);
  const slot = (word) => Math.imul(0x1e35_a7bd, word) >>> (32 - cacheBits);
  const near = NEAR.map(([left, up]) => Math.max(1, left + up * width));
  const steps = [];
  for (let at = 0; at < words.length; ) {
    let step = { group: groupOf(at), length: 1, values: [texels[at][1], texels[at][0], texels[at][2], texels[at][3]] };
    if (random(3) > 0) {
      const codes = near.flatMap((distance, code) => (words[at - distance] === words[at] ? [code] : []));
      const code = codes[random(codes.length + 1)];
      const distance = near[code] ?? 1 + random(at || 1);
      let length = 0;
      while (length < 4096 && at + length < words.length && distance <= at && words[at + length] === words[at + length - distance]) {
        length += 1;
      }
      if (length > 0) {
        length = random(4) === 0 ? 1 + random(length) : length;
        const spans = [spanOf(length), spanOf(code !== undefined && random(4) > 0 ? code + 1 : distance + 120)];
        step = { group: step.group, length, spans };
      }
    }
    if (!step.spans && cacheBits > 0 && cache[slot(words[at])] === words[at] && random(4) > 0) {
      step = { group: step.group, length: 1, cached: slot(words[at]) };
    }
    steps.push(step);
    for (const word of cacheBits > 0 ? words.slice(at, at + step.length) : []) {
      cache[slot(word)] = word;
    }
    at += step.length;
  }
  const sizes = [280 + (cacheBits > 0 ? 2 ** cacheBits : 0), 256, 256, 256, 40];
  const valuesOf = ({ values, spans, cached }) =>
    values ?? (spans ? [256 + spans[0][0], , , , spans[1][0]] : [280 + cached]);
  const coders = Array.from({ length: groups }, (_, group) => {
    const own = steps.filter((step) => step.group === group).map(valuesOf);
    return sizes.map((size, code) => {
      const used = new Set(own.map((values) => values[code]).filter((value) => value !== undefined));
      return putCode(bits, used, size, random);
    });
  });
  for (const step of steps) {
    valuesOf(step).forEach((value, code) => {
      coders[step.group][code](value);
      const span = step.spans?.[code === 0 ? 0 : 1];
      if (span) {
        bits.put(span[1], span[2]);
      }
    });
  }
}

const each = (work) => [0, 1, 2, 3].map(work);
const mean = (a, b) => each((channel) => (a[channel] + b[channel]) >> 1);
const held = (value) => Math.min(255, Math.max(0, value));

/** The format's guesses: left, above, above to the right, above to the left. */
const GUESSES = [
  () => BLACK,
  (l) => l,
  (l, t) => t,
  (l, t, tr) => tr,
  (l, t, tr, tl) => tl,
  (l, t, tr) => mean(mean(l, tr), t),
  (l, t, tr, tl) => mean(l, tl),
  (l, t) => mean(l, t),
  (l, t, tr, tl) => mean(tl, t),
  (l, t, tr) => mean(t, tr),
  (l, t, tr, tl) => mean(mean(l, tl), mean(t, tr)),
  (l, t, tr, tl) => {
    const far = (texel) =>
      each((channel) => Math.abs(l[channel] + t[channel] - tl[channel] - texel[channel])).reduce((a, b) => a + b);
    return far(l) < far(t) ? l : t;
  },
  (l, t, tr, tl) => each((channel) => held(l[channel] + t[channel] - tl[channel])),
  (l, t, tr, tl) => {
    const middle = mean(l, t);
    return each((channel) => held(middle[channel] + Math.trunc((middle[channel] - tl[channel]) / 2)));
  },
];

function guess(bits, { width, height, texels }, blockBits, random) {
  const blocks = blocksOf(width, height, blockBits, () => [0, random(14), 0, 255]);
  bits.put(blockBits - 2, 3);
  putPicture(bits, blocks, random, {});
  return texels.map((texel, at) => {
    const [x, y] = [at % width, Math.floor(at / width)];
    const mode = blocks.texels[(y >> blockBits) * blocks.width + (x >> blockBits)][1];
    const [left, above] = [texels[at - 1], texels[at - width]];
    let guessed = BLACK;
    if (y === 0) {
      guessed = x === 0 ? BLACK : left;
    } else {
      guessed = x === 0 ? above : GUESSES[mode](left, above, texels[at - width + 1], texels[at - width - 1]);
    }
    return each((channel) => (texel[channel] - guessed[channel]) & 255);
  });
}

function cross(bits, { width, height, texels }, blockBits, random) {
  const blocks = blocksOf(width, height, blockBits, () => [random(256), random(256), random(256), 255]);
  bits.put(blockBits - 2, 3);
  putPicture(bits, blocks, random, {});
  const signed = (value) => (value << 24) >> 24;
  const share = (part, of) => (signed(part) * signed(of)) >> 5;
  return texels.map(([red, green, blue, alpha], at) => {
    const block = (Math.floor(at / width) >> blockBits) * blocks.width + ((at % width) >> blockBits);
    const [redInBlue, greenInBlue, greenInRed] = blocks.texels[block];
    return [
      (red - share(greenInRed, green)) & 255,
      green,
      (blue - share(greenInBlue, green) - share(redInBlue, red)) & 255,
      alpha,
    ];
  });
}

/** Turns texels into numbers of a palette, and packs them as the format asks. */
function index(bits, { width, height, texels }, random) {
  const colors = [...new Map(texels.map((texel) => [wordOf(texel), texel])).values()];
  bits.put(colors.length - 1, 8);
  const differences = colors.map((color, at) =>
    each((channel) => (color[channel] - (colors[at - 1]?.[channel] ?? 0)) & 255),
  );
  putPicture(bits, { width: colors.length, texels: differences }, random, {});
  const numbers = new Map(colors.map((color, at) => [wordOf(color), at]));
  const packed = colors.length <= 2 ? 3 : colors.length <= 4 ? 2 : colors.length <= 16 ? 1 : 0;
  const across = Math.ceil(width / 2 ** packed);
  const made = Array.from({ length: across * height }, () => [0, 0, 0, 255]);
  texels.forEach((texel, at) => {
    const [x, y] = [at % width, Math.floor(at / width)];
    made[y * across + (x >> packed)][1] |= numbers.get(wordOf(texel)) << ((x % 2 ** packed) * (8 >> packed));
  });
  return { width: across, height, texels: made };
}

/** One part of a file: its name, its length and its data, made even. */
export function part(name, data) {
  const length = Buffer.alloc(4);
  length.writeUInt32LE(data.length);
  return Buffer.concat([Buffer.from(name), length, Buffer.from(data), Buffer.alloc(data.length & 1)]);
}

/** A file of parts. */
export const fileOf = (parts) =>
  new Uint8Array(part('RIFF', Buffer.concat([Buffer.from('WEBP'), ...parts])));

/** The part that lists what else is in a file. */
export function extended(width, height, flags) {
  const data = Buffer.alloc(10);
  data[0] = flags;
  data.writeUIntLE(width - 1, 4, 3);
  data.writeUIntLE(height - 1, 7, 3);
  return part('VP8X', data);
}

/**
 * The part with a picture. `changes` are done in their order: `guess`, `cross`,
 * `green` or `index`, which needs at most 256 colours. `uses` is the hint about alpha.
 */
export function pictureOf({ width, height, rgba, changes = [], cacheBits, blockBits, uses = true, seed = 1 }) {
  const random = chance(seed);
  const bits = new Bits();
  bits.put(0x2f, 8);
  bits.put(width - 1, 14);
  bits.put(height - 1, 14);
  bits.put(Number(uses), 1);
  bits.put(0, 3);
  let texels = Array.from({ length: width * height }, (_, at) => [...rgba.subarray(at * 4, at * 4 + 4)]);
  let picture = { width, height, texels };
  for (const change of changes) {
    bits.put(1, 1);
    bits.put(['guess', 'cross', 'green', 'index'].indexOf(change), 2);
    if (change === 'index') {
      picture = index(bits, picture, random);
      continue;
    }
    if (change === 'green') {
      texels = picture.texels.map(([red, green, blue, alpha]) => [(red - green) & 255, green, (blue - green) & 255, alpha]);
    } else {
      texels = (change === 'guess' ? guess : cross)(bits, picture, 2 + random(3), random);
    }
    picture = { ...picture, texels };
  }
  bits.put(0, 1);
  putPicture(bits, picture, random, { cacheBits, blockBits, main: true });
  return part('VP8L', bits.bytes);
}

/** A whole file with one picture. */
export const webpOf = (picture) => fileOf([pictureOf(picture)]);
