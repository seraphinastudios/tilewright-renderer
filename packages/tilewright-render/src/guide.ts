// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** Decodes sheets that hold numbers rather than colours. */

import { TilewrightError } from './errors.js';

const SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];

function isPng(bytes: Uint8Array): boolean {
  return SIGNATURE.every((byte, index) => bytes[index] === byte);
}

const CRC_TABLE = Uint32Array.from({ length: 256 }, (_, byte) => {
  let crc = byte;
  for (let bit = 0; bit < 8; bit += 1) {
    crc = (crc >>> 1) ^ (crc & 1 ? 0xedb8_8320 : 0);
  }
  return crc;
});

/** The checksum that a PNG keeps for the type and data of each chunk. */
function crc32(bytes: Uint8Array): number {
  let crc = 0xffff_ffff;
  for (const byte of bytes) {
    crc = (crc >>> 8) ^ (CRC_TABLE[(crc ^ byte) & 255] as number);
  }
  return ~crc >>> 0;
}

/**
 * A PNG with only the chunks its pixels need. What it leaves out includes every
 * chunk that asks for colour correction: iCCP, gAMA, cHRM, cICP and sRGB. Checks
 * every checksum, because WebKit decodes damaged pixel data to a blank picture.
 */
function plainPng(bytes: Uint8Array): Blob {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const kept = [bytes.slice(0, SIGNATURE.length)];
  let at = SIGNATURE.length;
  let type = '';
  while (type !== 'IEND') {
    const end = at + 12 <= bytes.length ? at + 12 + view.getUint32(at) : Infinity;
    if (end > bytes.length) {
      throw new TilewrightError('invalid-figure', 'the PNG of a sheet is cut off');
    }
    type = String.fromCharCode(...bytes.subarray(at + 4, at + 8));
    // Also for what is left out: damage may have changed the type.
    if (crc32(bytes.subarray(at + 4, end - 4)) !== view.getUint32(end - 4)) {
      throw new TilewrightError('invalid-figure', 'the PNG of a sheet is damaged');
    }
    // A capital first letter marks a chunk that a decoder cannot do without.
    if (/^[A-Z]/.test(type) || type === 'tRNS') {
      kept.push(bytes.slice(at, end));
    }
    at = end;
  }
  return new Blob(kept, { type: 'image/png' });
}

/** @internal Decodes a picture without colour correction, a PNG in every browser. */
export async function decodeSheet(bytes: Uint8Array): Promise<ImageBitmap> {
  const picture = isPng(bytes) ? plainPng(bytes) : new Blob([bytes.slice()]);
  try {
    return await createImageBitmap(picture, {
      colorSpaceConversion: 'none',
      premultiplyAlpha: 'none',
    });
  } catch (error) {
    throw new TilewrightError('resource', `cannot decode the sheet: ${String(error)}`, {
      cause: error,
    });
  }
}

/**
 * Decodes the bytes of a guide sheet, a PNG, to the numbers it holds, for
 * `uploadImage`. A colour profile or gamma value in the file is ignored, also
 * where `createImageBitmap` would apply it despite being told not to. A damaged
 * file is refused with `invalid-figure`.
 */
export async function decodeGuide(png: ArrayBuffer | Uint8Array): Promise<ImageBitmap> {
  const bytes = png instanceof Uint8Array ? png : new Uint8Array(png);
  if (!isPng(bytes)) {
    throw new TilewrightError('invalid-figure', 'a guide sheet must be a PNG');
  }
  return decodeSheet(bytes);
}
