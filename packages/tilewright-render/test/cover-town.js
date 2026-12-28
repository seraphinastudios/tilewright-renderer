// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// A town without end for the test of cover and for `bench/cover.html`: a house
// with an inner wall, a window sill and a roof, a garden wall, a bridge over a
// ditch and a corner that nobody has seen, again and again, in two climates. Every
// texel is made here; no game or third-party art is used.

import { TileWindow } from '../dist/index.js';

const [PAVING, GRASS, SAND, BRICK, SLATE, PLANK, WALKER] = [201, 202, 203, 204, 205, 206, 207];
const [ACROSS, DOWN] = [40, 24];
const [WALL_HEIGHT, GARDEN_HEIGHT, DITCH] = [38, 15, -18];

/** A number from 0 to 1 that a texel always gets. */
function grain(x, y, salt = 0) {
  let mixed = Math.imul(x + 911, 374_761_393) ^ Math.imul(y + 577, 668_265_263) ^ Math.imul(salt + 1, 1_274_126_177);
  mixed = Math.imul(mixed ^ (mixed >>> 13), 1_103_515_245);
  return ((mixed ^ (mixed >>> 16)) >>> 0) / 2 ** 32;
}

function image(id, width, height, texel) {
  const rgba = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const color = texel(x, y);
      if (color) rgba.set([...color.map(Math.round), 255], (y * width + x) * 4);
    }
  }
  return { id, width, height, rgba };
}

/** One tile of ground, whose colour `texel` gives for a point of the tile. */
const diamond = (id, texel) =>
  image(id, 48, 23, (x, y) => {
    const half = 2 + 2 * Math.min(y, 22 - y);
    if (x < 24 - half || x >= 24 + half) return undefined;
    const [across, down] = [(x - 23.5) / 48, (y - 11) / 24];
    return texel(across + down + 0.5, down - across + 0.5, grain(x, y, id));
  });

const shaded = (color, by) => color.map((channel) => Math.min(255, channel * by));
const seam = (at, width) => at - Math.floor(at) < width;

/** The town's pictures, for `renderer.uploadTexture`. */
export function townTextures() {
  return [
    diamond(PAVING, (u, v, noise) => {
      const row = Math.floor(v * 4);
      const joint = seam(v * 4, 0.2) || seam(u * 2 + (row % 2) / 2, 0.1);
      return shaded(joint ? [66, 62, 60] : [140, 134, 126], 0.92 + noise * 0.16);
    }),
    diamond(GRASS, (u, v, noise) => shaded([86, 122, 62], 0.8 + noise * 0.4)),
    diamond(SAND, (u, v, noise) => shaded([196, 172, 120], 0.92 + noise * 0.14)),
    image(BRICK, 24, 16, (x, y) => {
      const joint = y % 5 === 4 || (x + (Math.floor(y / 5) % 2) * 4) % 8 === 7;
      return shaded(joint ? [98, 84, 76] : [158, 112, 92], 0.9 + grain(x, y, 4) * 0.2);
    }),
    image(SLATE, 24, 16, (x, y) => {
      const row = y % 4 === 3;
      const between = (x + (Math.floor(y / 4) % 2) * 3) % 6 === 5;
      return shaded(row ? [52, 40, 48] : between ? [86, 58, 62] : [124, 76, 74], 0.92 + grain(x, y, 5) * 0.16);
    }),
    diamond(PLANK, (u, v, noise) => shaded(seam(u * 4, 0.16) ? [64, 46, 32] : [138, 104, 70], 0.9 + noise * 0.2)),
    image(WALKER, 10, 24, (x, y) => {
      const wide = y < 8 ? 4 - Math.abs(y - 4) / 2 : 5 - (y < 10 ? 1 : 0);
      return Math.abs(x - 4.5) < wide ? (y < 8 ? [232, 190, 150] : [60, 74, 150]) : undefined;
    }),
  ];
}

export const KINDS = {
  paving: { joints: 'dark' },
  grass: {},
  sand: { patchShare: 118, grainShare: 60 },
  roof: { joints: 'rows' },
  plank: { joints: 'rows', holds: 235 },
  // All of it in the colour of the rim, so that a wall stands out from the ground.
  wall: { patchShare: 60, grainShare: 118, soft: 255 },
};

const within = (at, side) => ((at % side) + side) % side;
const inHouse = (x, y) => x >= 4 && x <= 9 && y >= 3 && y <= 7;
const inDitch = (x) => x >= 21 && x <= 23;
const onStreet = (y) => y >= 9 && y <= 11;
const unseen = (x, y) => x >= 30 && x <= 36 && y >= 1 && y <= 5;

/** The walls on the front edges of a tile: what kind, or nothing. */
function wallsOf(x, y) {
  const column = x >= 4 && x <= 9;
  const row = y >= 3 && y <= 7;
  const garden = (x >= 12 && x <= 18 && y === 6) || (x === 18 && y >= 3 && y < 6);
  if (garden) return { south: y === 6 ? 'garden' : undefined, east: x === 18 ? 'garden' : undefined };
  const door = { span: [0.15, 0.85], heights: [0, 30], arch: 5 };
  const window = { span: [0.2, 0.8], heights: [12, 28], depth: 0.22 };
  let south;
  if (column && (y === 2 || y === 7)) south = y === 7 && x === 6 ? door : y === 7 && x === 8 ? window : 'solid';
  if (column && y === 4) south = x === 5 ? door : 'solid';
  const east = row && (x === 3 || x === 9) ? 'solid' : undefined;
  return { south, east, corner: x === 3 && y === 2 };
}

/** What a side of the walls stops of the light. */
const stops = (side) => (side === undefined ? 0 : side === 'garden' ? 40 : side === 'solid' ? 255 : side.heights[0] === 0 ? 0 : 120);

/** The town in a world of its own, as far as it lies in a window around a point. */
export class Town {
  #ids = new Map();
  #shown = new Map();
  /** Corners that somebody trod on, and the tiles that changed by it. */
  #trodden = new Set();
  #changed = [];
  #textures;
  #begun = false;

  constructor(renderer, textures, { width = 40, height = 32, step = 4, center = [8, 10], zoom = 1 } = {}) {
    this.#textures = textures;
    this.zoom = zoom;
    this.world = renderer.world({
      projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
      camera: { center, zoom },
      clearColor: [0.05, 0.05, 0.08, 1],
      slopeLight: { strength: 0.4 },
      groundRanks: 1,
    });
    this.world.setCoverKinds(KINDS);
    this.window = new TileWindow(this.world, { width, height, step, center });
    this.setDaylight(1);
  }

  /** The place of a tile of the window in the piece that comes again and again. */
  #tile(at) {
    const [left, top] = this.window.origin;
    const [x, y] = [left + (at % this.window.width), top + Math.floor(at / this.window.width)];
    return { x, y, u: within(x, ACROSS), v: within(y, DOWN) };
  }

  /** From 0, night, to 1, day. */
  setDaylight(day) {
    const between = (night, light) => night.map((channel, at) => channel + (light[at] - channel) * day);
    this.world.setLighting({ ambient: between([0.13, 0.14, 0.22], [0.4, 0.4, 0.42]), tileHeight: 29 });
    this.world.setSky({
      open: between([0.1, 0.12, 0.2], [0.4, 0.42, 0.45]),
      lights: [{ toward: [-0.5, 0.45, 0.9], color: between([0.02, 0.03, 0.07], [0.62, 0.58, 0.5]), softness: 0.1 }],
    });
    return this;
  }

  /** How much of the roofs shows, 0 to 1, over the house near a tile. */
  setRoof(opacity, [x, y] = [8, 10]) {
    const tile = [Math.floor(x / ACROSS) * ACROSS + 6, Math.floor(y / DOWN) * DOWN + 6];
    this.world.setCutaway(opacity >= 1 ? null : { tile, opacity });
    return this;
  }

  #cornerPlace(x, y) {
    if (this.#trodden.has(`${x} ${y}`)) return 0;
    const [u, v] = [within(x, ACROSS), within(y, DOWN)];
    const house = u >= 4 && u <= 10 && v >= 3 && v <= 8 && (u === 4 || u === 10 || v === 3 || v === 8);
    const garden = (v === 7 && u >= 12 && u <= 19) || (u === 19 && v >= 3 && v <= 7);
    return house || garden ? 235 : 90;
  }

  /** Someone treads on the ground at a point, so less lies there. */
  tread([x, y]) {
    const corner = [Math.round(x), Math.round(y)];
    const key = corner.join(' ');
    if (!this.#trodden.has(key)) {
      this.#trodden.add(key);
      this.#changed.push({ origin: [corner[0] - 1, corner[1] - 1], width: 2, height: 2 });
    }
    return this;
  }

  /** Where something can lie, for the whole window. */
  #land() {
    const { size } = this.window;
    const lists = { open: [], openAbove: [], areas: [], second: [], place: [], placeAbove: [] };
    for (let at = 0; at < size; at += 1) {
      const { x, y, u, v } = this.#tile(at);
      const dry = inHouse(u, v) || (inDitch(u) && onStreet(v));
      lists.open.push(unseen(u, v) ? null : dry ? 0 : 255);
      lists.openAbove.push(255);
      lists.areas.push(0, 1);
      for (const [column, row] of [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]]) {
        const climate = 0.5 - Math.cos((column * Math.PI) / ACROSS) * 0.9;
        lists.second.push(Math.round(Math.max(0, Math.min(1, climate)) * 255));
        lists.place.push(this.#cornerPlace(column, row));
        lists.placeAbove.push(120);
      }
    }
    return lists;
  }

  /** Sends the land, all of it or only what is new, and returns whether it sent anything. */
  sendLand(whole = false) {
    const land = this.#land();
    const sent = this.window.setCoverLand(0, land, whole ? undefined : this.#changed);
    this.#changed = [];
    // Nobody treads on the roofs.
    const roofs = { open: land.openAbove, areas: land.areas, second: land.second, place: land.placeAbove };
    return this.window.setCoverLand(1, roofs, whole ? undefined : []) || sent;
  }

  /** Looks at a point: what comes into the window is added, and what left it goes. */
  look(center, { whole = false } = {}) {
    if (this.window.follow(center) || !this.#begun) {
      this.#begun = true;
      this.#sendGrids();
      this.#sendObjects();
    }
    this.sendLand(whole);
    this.world.setCamera(this.world.onWholePixels({ center, zoom: this.zoom }));
    return this;
  }

  /** After a refused submit: everything again. */
  again(center) {
    this.window.forget();
    this.#shown.clear();
    this.world.clear().setCoverKinds(KINDS);
    this.#begun = false;
    return this.setDaylight(1).look(center);
  }

  #sendGrids() {
    const { window } = this;
    const [heights, fog, sides, floors, bridge] = [[], [], [], [], []];
    for (let at = 0; at < window.size; at += 1) {
      const { u, v } = this.#tile(at);
      heights.push(inDitch(u) ? DITCH : 0);
      bridge.push(inDitch(u) && onStreet(v) ? 0 : null);
      fog.push(unseen(u, v) ? 0 : 2);
      const { south, east } = wallsOf(u, v);
      const [north, west] = [wallsOf(u, v - 1).south, wallsOf(u - 1, v).east];
      sides.push(stops(north), stops(east), stops(south), stops(west));
      floors.push(inHouse(u, v) ? 255 : 0);
    }
    window.setHeights(heights);
    window.setFog(0, fog);
    window.setWalls(0, { sides });
    window.setLevel(1, { elevation: WALL_HEIGHT });
    window.setWalls(1, { floors });
    const { origin, width, height } = window;
    this.world.setSurface(0, 1, { origin, width, height, values: bridge });
  }

  #sendObjects() {
    const wanted = new Map();
    for (let at = 0; at < this.window.size; at += 1) {
      const { x, y, u, v } = this.#tile(at);
      for (const [name, object] of this.#objectsOf(u, v)) wanted.set(`${name} ${x} ${y}`, { tile: [x, y], ...object });
    }
    for (const [key, id] of this.#shown) {
      if (!wanted.has(key)) {
        this.world.remove(id);
        this.#shown.delete(key);
      }
    }
    for (const [key, object] of wanted) {
      if (this.#shown.has(key)) continue;
      const id = this.#ids.get(key) ?? this.#ids.size + 10;
      this.#ids.set(key, id);
      this.#shown.set(key, id);
      this.world.put({ id, ...object });
    }
  }

  *#objectsOf(u, v) {
    const texture = (id) => this.#textures.get(id);
    const street = onStreet(v) && !inDitch(u);
    const [art, cover] = street || inHouse(u, v) ? [PAVING, 'paving'] : inDitch(u) || u > 26 ? [SAND, 'sand'] : [GRASS, 'grass'];
    yield ['ground', { anchor: 'ground', texture: texture(art), cover }];
    if (inDitch(u) && onStreet(v)) {
      yield ['bridge', { anchor: 'ground', surface: 1, texture: texture(PLANK), cover: 'plank' }];
    }
    const brick = { texture: texture(BRICK), tiles: [1, 1], rise: 16 };
    const { south, east, corner } = wallsOf(u, v);
    if (south || east || corner) {
      const low = south === 'garden' || east === 'garden';
      const side = (own) => (own === 'garden' ? 'solid' : (own ?? 'open'));
      const wall = { kind: 'wall', material: brick, thickness: 0.3, height: low ? GARDEN_HEIGHT : WALL_HEIGHT };
      const shapes = [{ ...wall, south: side(south), east: side(east) }];
      yield ['wall', { anchor: 'standing', rank: 2, shapes, cover: 'wall' }];
    }
    if (inHouse(u, v)) {
      const slate = { texture: texture(SLATE), tiles: [1, 1], rise: 16 };
      const height = (row) => 14 * Math.min(row - 3, 8 - row);
      const [back, front] = [height(v), height(v + 1)];
      const block = {
        ...{ kind: 'block', heights: [back, back, front, front], material: slate, sides: brick },
        south: [front, front],
        east: u === 9 ? [0, 0] : [back, front],
      };
      const eave = (side) => ({ kind: 'eave', side, over: 0.35, fall: 14, material: slate });
      const shapes = [...(v === 3 ? [eave('north')] : []), block, ...(v === 7 ? [eave('south')] : [])];
      yield ['roof', { level: 1, anchor: 'standing', rank: 3, overhead: true, shapes, cover: 'roof' }];
    }
  }

  /** Puts the walker at a point. */
  putWalker([x, y]) {
    const tile = [Math.floor(x), Math.floor(y)];
    const [dx, dy] = [x - tile[0] - 0.5, y - tile[1] - 0.5];
    const surface = inDitch(within(tile[0], ACROSS)) && onStreet(within(tile[1], DOWN)) ? 1 : 0;
    const offset = [Math.round((dx - dy) * 24), Math.round((dx + dy) * 12)];
    this.world.put({ id: 1, tile, anchor: 'standing', rank: 2, surface, offset, texture: this.#textures.get(WALKER) });
    return this;
  }
}
