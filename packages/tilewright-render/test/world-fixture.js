// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// The corpus world views, ported from tilewright-render-testkit
// (src/world.rs) to the TypeScript API. Every texel is generated from
// constants; no game or third-party art is used.

const GRASS = 101;
const SAND = 102;
const PILLAR = 103;
const ORB = 104;
const MEADOW = 105;
const STONE = 106;
const TURF = 107;
const PAVING = 108;

function image(id, width, height, texel) {
  const rgba = new Uint8Array(width * height * 4);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) {
      const colour = texel(x, y);
      if (colour) {
        rgba.set([...colour, 255], (y * width + x) * 4);
      }
    }
  }
  return { id, width, height, rgba };
}

/** A 48 × 23 isometric diamond: rows widen by 4 px to 48 at row 11. */
function diamond(id, primary, secondary) {
  return image(id, 48, 23, (x, y) => {
    const half = 2 + 2 * Math.min(y, 22 - y);
    if (x < 24 - half || x >= 24 + half) {
      return undefined;
    }
    return (Math.floor(x / 6) + Math.floor(y / 3)) % 2 === 0 ? primary : secondary;
  });
}

const square = (id, primary, border) =>
  image(id, 16, 16, (x, y) => (x === 0 || y === 0 ? border : primary));

/** The corpus world textures, as uploads. */
export function worldTextures() {
  return [
    diamond(GRASS, [70, 150, 60], [60, 130, 55]),
    diamond(SAND, [210, 190, 120], [190, 170, 105]),
    image(PILLAR, 16, 40, (x, y) => {
      const shade = 80 + y * 4;
      return y >= 2 && x >= 3 && x < 13 ? [shade, Math.floor(shade / 2), 200] : undefined;
    }),
    image(ORB, 10, 10, (x, y) =>
      (2 * x - 9) ** 2 + (2 * y - 9) ** 2 <= 64 ? [250, 220, 90] : undefined,
    ),
    square(MEADOW, [90, 160, 70], [70, 130, 60]),
    square(STONE, [130, 130, 140], [100, 100, 110]),
    image(TURF, 384, 192, (x, y) => {
      if ((x + 2 * y) % 48 < 3) return [60, 120, 55];
      return (5 * x + 11 * y) % 64 < 6 ? [120, 180, 80] : [80, 150, 65];
    }),
    image(PAVING, 96, 48, (x, y) => {
      const along = [x + 2 * y, x + 96 - 2 * y];
      if (along.some((value) => value % 24 < 2)) return [90, 85, 80];
      const [first, second] = along.map((value) => Math.floor(value / 24));
      const shade = ((first + 3 * second) % 4) * 8;
      return [150 + shade, 140 + shade, 125 + shade];
    }),
  ];
}

const standing = (id, tile, texture, more = {}) => ({
  id,
  tile,
  rank: 3,
  anchor: 'standing',
  texture,
  ...more,
});

/** Testkit's `iso_world_scene`: a hill with stretched terrain and effects. */
export function isoWorld(renderer, textures) {
  const size = 6;
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [3, 3] },
    clearColor: [0.05, 0.05, 0.08, 1],
    groundRanks: 3,
  });
  const values = [];
  for (let row = 0; row < size; row += 1) {
    for (let column = 0; column < size; column += 1) {
      const distance = Math.max(Math.abs(row - 2), Math.abs(column - 3));
      values.push(Math.max(3 - distance, 0) * 8);
      world.put({
        id: row * size + column + 1,
        tile: [column, row],
        rank: 1,
        anchor: 'ground',
        texture: textures.get((row + column) % 3 === 0 ? SAND : GRASS),
      });
    }
  }
  world.setHeights({ origin: [0, 0], width: size, height: size, values });
  world.put(standing(37, [1, 4], textures.get(PILLAR), { doubleDraw: true }));
  world.put(
    standing(38, [4, 1], textures.get(ORB), {
      z: 6,
      glow: { color: [1, 0.6, 0.1, 0.9], radius: 3, pulseMillis: 1_000 },
    }),
  );
  world.put(
    standing(39, [3, 2], textures.get(PILLAR), { tint: [0.6, 1, 0.8], grayscale: 0.5, alpha: 0.8 }),
  );
  world.put(standing(40, [2, 4], textures.get(ORB), { rotation: 30, scale: [2, 1.5] }));
  return world;
}

/** Turns `isoWorld` into testkit's `contact_world_scene`. */
export function addContacts(world) {
  [0.5, 0.25, 0.4, 0.35].forEach((radius, index) => {
    world.update(37 + index, { contact: { radius, strength: 0.75 } });
  });
}

/** Turns `isoWorld` into testkit's `pivot_world_scene`. */
export function addPivots(world, textures) {
  const contact = { radius: 0.3, strength: 0.75 };
  const part = (texture, [x, y, width, height], pivot) => ({
    texture: textures.get(texture),
    frame: { x, y, width, height },
    pivot,
  });
  world.update(37, { ...part(PILLAR, [0, 0, 16, 40], [4, 38]), contact });
  world.update(38, { ...part(ORB, [0, 0, 10, 10], [5, 14.5]), contact });
  const frames = [
    part(PILLAR, [0, 0, 16, 40], [8, 40]),
    part(PILLAR, [3, 2, 10, 38], [5, 38]),
    part(PILLAR, [3, 10, 7, 30], [5, 30]),
  ].map((frame) => ({ ...frame, millis: 100 }));
  world.update(39, { texture: undefined, animation: { frames }, contact });
  world.update(40, { ...part(ORB, [0, 0, 10, 10], [1, 10]), contact });
  const ground = (id, tile, rank, art) => world.put({ id, tile, rank, anchor: 'ground', ...art });
  ground(41, [6, 6], 1, part(GRASS, [0, 0, 48, 23], [24, 23]));
  ground(42, [6, 6], 2, part(SAND, [0, 0, 14, 23], [24, 23]));
  ground(43, [1, 1], 2, part(SAND, [0, 0, 20, 23], [24, 23]));
  ground(44, [3, 4], 2, part(GRASS, [30, 0, 18, 23], [-6, 23]));
}

/** Floods the ground, which has the first IDs; `isoWorld` becomes testkit's `water_world_scene`. */
export function addWater(world, tiles = 36) {
  for (let id = 1; id <= tiles; id += 1) {
    world.update(id, {
      water: { size: 1.5, speed: 2, flow: [0.5, -0.25], ripple: 0.75, glint: 1 },
    });
  }
}

/** Turns `litWorld` into testkit's `faces_world_scene`. */
export function addFaces(world, textures) {
  world.setSlopeLight({ strength: 0.75 });
  const [stone, meadow] = [textures.get(STONE), textures.get(MEADOW)];
  const frame = { x: 0, y: 0, width: 15, height: 16 };
  // prettier-ignore
  const uvs = [[0, 1], [1, 1], [1, 0], [0, 0]];
  // prettier-ignore
  const south = {
    texture: stone, frame, uvs, normal: [0, 1, 0], lightTile: [0, 1],
    corners: [[0, 1, 0], [1, 1, 0], [1, 1, 37], [0, 1, 37]],
  };
  // prettier-ignore
  const east = {
    texture: stone, frame, uvs, normal: [1, 0, 0], lightTile: [1, 0], shade: [0.5, 0.5, 1, 1],
    corners: [[1, 1, 0], [1, 0, 0], [1, 0, 37], [1, 1, 37]],
  };
  // Two courses that meet between whole pixels.
  const courses = (face) =>
    [
      [0, 13.25],
      [13.25, 37],
    ].map(([low, high]) => ({
      ...face,
      corners: face.corners.map(([x, y, z]) => [x, y, z === 0 ? low : high]),
    }));
  const pane = { ...east, texture: meadow, alpha: 0.5 };
  // prettier-ignore
  const rim = [[0, 0], [1, 0], [1, 1], [0, 1]];
  const top = [0.5, 0.5, 38];
  const roof = rim.map((corner, side) => {
    const ends = [corner, rim[(side + 1) % 4]];
    const [left, right] = ends.map(([x, y]) => [x, y, 16]);
    const [from, to] = ends.map(([x, y]) => [2 * x - 1, 2 * y - 1, 1]);
    return {
      texture: meadow,
      frame,
      corners: [left, right, top, top],
      // prettier-ignore
      uvs: [[0, 1], [1, 1], [0.5, 0], [0.5, 0]],
      normals: [from, to, [0, 0, 1], [0, 0, 1]],
    };
  });
  for (const [id, tile, faces] of [
    [200, [2, 4], courses(south)],
    [201, [3, 4], courses(south)],
    [202, [4, 4], [...courses(south), ...courses(east)]],
    [203, [4, 2], courses(east)],
    [204, [4, 3], [pane]],
    [205, [7, 3], roof],
  ]) {
    world.put({ id, tile, rank: 4, anchor: 'standing', faces });
  }
}

/** Turns `litWorld` into testkit's `shapes_world_scene`. */
export function addShapes(world, textures) {
  world.setSlopeLight({ strength: 0.75 });
  const frame = { x: 0, y: 0, width: 15, height: 16 };
  const art = (id) => ({ texture: textures.get(id), frame });
  const stone = { ...art(STONE), tiles: [1.5, 0.75], rise: 21 };
  const meadow = { ...art(MEADOW), tiles: [2, 1.25], rise: 9 };
  const brick = { ...stone, east: art(MEADOW), top: art(MEADOW) };
  const wall = (south, east, more) => ({
    ...{ kind: 'wall', south, east, height: 37, base: 5, material: stone, soften: 0.25 },
    ...more,
  });
  const window = {
    span: [0.125, 0.75],
    heights: [11, 31],
    depth: 0.125,
    panes: [
      { material: meadow, alpha: 0.5, shade: 1.75, inside: true },
      { material: stone, alpha: 0.25 },
    ],
    frame: { material: meadow, width: 2.5, bars: true },
  };
  const door = { span: [0.1875, 0.8125], heights: [0, 33], arch: 9, depth: 0.25 };
  const block = (heights, south, east) => ({
    ...{ kind: 'block', heights, base: 3, material: brick, sides: stone },
    ...(south && { south }),
    ...(east && { east }),
    shades: heights.map((height) => (height > 20 ? 1.25 : 1)),
  });
  const trim = { material: meadow, height: 3 };
  const eave = (side, ends, more = { trim }) => ({
    ...{ kind: 'eave', side, height: 14, over: 0.25, fall: 20, ends, material: brick, shade: 0.875 },
    ...more,
  });
  const [up, down] = [
    [14, 34],
    [34, 14],
  ];
  const mound = ([x, y]) => {
    const around = [-1, 0, 1, 2, 3];
    const heights = around.flatMap((row) =>
      around.map((column) => (((x * 2 + column) * 7 + (y * 2 + row) * 5) % 11) * 2.25),
    );
    const shades = [1, 1.125, 1, 0.75, 1.25, 0.75, 1, 1.125, 1];
    return { ...art(STONE), kind: 'mound', steps: 2, heights, shades, relief: 1.5, repeat: [31, 23] };
  };
  for (const [id, tile, shapes] of [
    [200, [2, 4], [wall(window, 'joined')]],
    [201, [3, 4], [wall('solid', 'joined')]],
    [202, [4, 4], [wall('solid', 'solid')]],
    [203, [4, 2], [wall('open', 'solid')]],
    [204, [4, 3], [wall('joined', door, { coping: meadow, thickness: 0.375 })]],
    [
      205,
      [5, 1],
      [eave('north', [0, 0.25], {}), eave('west', [0.25, 0]), block([14, 14, 34, 14], down, up)],
    ],
    [206, [6, 1], [block([14, 14, 14, 34], down), eave('east', [0, 0.25])]],
    [207, [5, 2], [block([14, 34, 14, 14], undefined, down), eave('south', [0.25, 0])]],
    [208, [6, 2], [block([34, 14, 14, 14]), eave('south', [0, 0.25]), eave('east', [0.25, 0])]],
    [209, [2, 6], [mound([2, 6])]],
    [210, [3, 6], [mound([3, 6])]],
    [211, [3, 5], [mound([3, 5])]],
  ]) {
    world.put({ id, tile, rank: 4, anchor: 'standing', shapes });
  }
}

/** Turns `litWorld` into testkit's `fog_world_scene`. */
export function addRoundFog(world) {
  world.setRoundFog({ center: [4.75, 4], clear: 1, reach: 3.5, tint: [0.35, 0.35, 0.38], grayscale: 0.7 });
}

/** Turns `litWorld` into testkit's `grade_world_scene`. */
export function addGrade(world) {
  world.setGrade({ tint: [0.8, 0.9, 1], contrast: 0.9, saturation: 0.6 });
}

/** Turns `litWorld` into testkit's `bloom_world_scene`. */
export function addBloom(world) {
  world.setBloom({ threshold: 0.4, strength: 0.9, radius: 21 });
}

/** Testkit's `top_down_world_scene`: a field with an animated object. */
export function topDownWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'top-down', tileSize: 16 },
    camera: { center: [3, 2] },
    clearColor: [0, 0, 0, 1],
    stretch: { enabled: false },
    groundRanks: 3,
  });
  for (let row = 0; row < 4; row += 1) {
    for (let column = 0; column < 6; column += 1) {
      world.put({
        id: row * 6 + column + 1,
        tile: [column, row],
        anchor: 'ground',
        texture: textures.get(row === 2 ? STONE : MEADOW),
      });
    }
  }
  world.put({
    id: 25,
    tile: [2, 1],
    rank: 3,
    anchor: 'standing',
    animation: {
      frames: [
        { texture: textures.get(PILLAR), millis: 200 },
        { texture: textures.get(ORB), millis: 200 },
      ],
    },
  });
  world.put(
    standing(26, [4, 3], textures.get(ORB), { glow: { color: [0.3, 0.6, 1, 1], radius: 2 } }),
  );
  world.put(standing(27, [2, 2], textures.get(PILLAR)));
  return world;
}

/** Testkit's `levels_world_scene`: two houses, a cutaway and fog. */
export function levelsWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [3.5, 3] },
    clearColor: [0.05, 0.05, 0.08, 1],
    groundRanks: 2,
  });
  world.setLevel(1, { elevation: 40 });
  let id = 0;
  const put = (tile, level, anchor, texture, more = {}) => {
    id += 1;
    const rank = anchor === 'ground' ? 1 : 3;
    world.put({ id, tile, level, rank, anchor, texture: textures.get(texture), ...more });
  };
  for (let row = 0; row < 7; row += 1) {
    for (let column = 0; column < 7; column += 1) {
      put([column, row], 0, 'ground', GRASS);
    }
  }
  for (const [left, top] of [
    [1, 1],
    [4, 3],
  ]) {
    for (const [x, y] of [
      [0, 0],
      [1, 0],
      [0, 1],
      [1, 1],
    ]) {
      put([left + x, top + y], 0, 'standing', PILLAR);
      put([left + x, top + y], 1, 'ground', SAND);
    }
    put([left + 1, top], 1, 'standing', PILLAR);
  }
  put([3, 3], 0, 'standing', PILLAR, { scale: [1, 2] });
  world.setFog(0, {
    origin: [0, 0],
    width: 2,
    height: 7,
    tiles: Array.from({ length: 14 }, (_, index) => index % 2),
  });
  world.setCutaway({ tile: [5, 4], opacity: 0.5 });
  return world;
}

/** Turns `levelsWorld` into testkit's `show_through_world_scene`. */
export function addShowThrough(world) {
  for (const id of [50, 52, 54, 56]) {
    world.update(id, { showThrough: 0.375 });
  }
  for (const id of [59, 61, 63, 65]) {
    world.update(id, { showThrough: 0.75 });
  }
  world.update(68, {
    // Too faint to count as a cover.
    alpha: 0.375,
    contact: { radius: 0.5, strength: 0.5 },
    glow: { color: [1, 0.75, 0.25, 0.5], radius: 8 },
  });
}

/** Turns `levelsWorld` into testkit's `hidden_line_world_scene`. */
export function addHiddenLines(world) {
  const pale = { color: [1, 0.9375, 0.75, 1], inner: [0.0625, 0.0625, 0.125, 0.75] };
  world.update(50, { hiddenLine: pale });
  world.update(52, { hiddenLine: pale });
  world.update(54, { hiddenLine: pale, alpha: 0.5 });
  world.update(56, { hiddenLine: pale, scale: [0.5, 1.25] });
  for (const id of [59, 61, 63, 65]) {
    world.update(id, { hiddenLine: { color: [0.5, 1, 0.5, 1], width: 2, light: 0.75 } });
  }
  world.update(68, { hides: false });
}

/** Testkit's `terrain_world_scene`: a shaded hill, a cliff and a pit. */
export function terrainWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [3.5, 3.5] },
    clearColor: [0.05, 0.05, 0.08, 1],
    groundRanks: 2,
    stretch: { cliffThreshold: 20 },
    slopeLight: { strength: 0.75 },
  });
  // prettier-ignore
  const values = [
    0,  0,  0,  0,  0,  0,  0,
    0,  6, 12, 12,  6,  0,  0,
    0, 12, 48, 52,  8,  0,  0,
    0, 12, 50, 54,  8,  0,  0,
    0,  6,  8,  8,  4,  0,  0,
    0,  0,  0,  0,  0, -24, 0,
    0,  0,  0,  0,  0,  0,  0,
  ];
  world.setHeights({ origin: [0, 0], width: 7, height: 7, values });
  const frame = { x: 0, y: 0, width: 15, height: 16 };
  const cliff = { texture: textures.get(STONE), frame };
  values.forEach((_, index) => {
    const tile = [index % 7, Math.floor(index / 7)];
    const texture = textures.get(GRASS);
    world.put({ id: index + 1, tile, rank: 1, anchor: 'ground', texture, cliff });
  });
  world.put(standing(100, [3, 3], textures.get(PILLAR)));
  world.put(standing(101, [4, 4], textures.get(PILLAR)));
  return world;
}

/** Testkit's `surfaces_world_scene`: a road that bends over the ground below it. */
export function surfacesWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [3, 4.5] },
    clearColor: [0.05, 0.05, 0.08, 1],
    groundRanks: 2,
    stretch: { rule: 'max', cliffThreshold: 12, linkedCorners: true },
    slopeLight: { strength: 0.75 },
  });
  const rises = [0, 12, 24, 36, 48, 36, 24, 12, 0];
  const values = rises.flatMap((height) => [height, height]);
  world.setSurface(0, 1, { origin: [2, 0], width: 2, height: 9, values });
  for (let index = 0; index < 54; index += 1) {
    const tile = [index % 6, Math.floor(index / 6)];
    world.put({ id: index + 1, tile, rank: 1, anchor: 'ground', texture: textures.get(GRASS) });
  }
  for (let index = 0; index < 18; index += 1) {
    const tile = [2 + (index % 2), Math.floor(index / 2)];
    const texture = textures.get(SAND);
    world.put({ id: 101 + index, tile, surface: 1, rank: 1, anchor: 'ground', texture });
  }
  const contact = { radius: 0.4, strength: 0.75 };
  const pillar = textures.get(PILLAR);
  world.put(standing(200, [2, 4], pillar, { surface: 1, contact }));
  world.put(standing(201, [3, 6], pillar, { surface: 1, contact }));
  world.put(standing(202, [2, 4], pillar, { contact }));
  world.put(standing(203, [4, 5], pillar, { contact }));
  world.put(standing(204, [1, 6], textures.get(ORB), { contact }));
  return world;
}

/** Testkit's `pictures_world_scene`: ground that shows parts of larger pictures. */
export function picturesWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [4.5, 4.5] },
    clearColor: [0.05, 0.05, 0.08, 1],
    groundRanks: 2,
    stretch: { cliffThreshold: 12, linkedCorners: true },
    slopeLight: { strength: 0.75 },
  });
  const turf = { texture: textures.get(TURF), tile: [96, 48] };
  world.setGroundPicture(0, turf);
  world.setGroundPicture(1, { ...turf, tint: [1.5, 1, 0.75], mirrored: true });
  world.setGroundPicture(2, { texture: textures.get(PAVING), tile: [48, 24] });
  const cliff = { texture: textures.get(STONE) };
  const values = [];
  for (let y = 0; y < 10; y += 1) {
    for (let x = 0; x < 10; x += 1) {
      const block = x >= 3 && x < 5 && y < 2 ? 32 : 0;
      values.push(24 - 8 * Math.min(3, Math.max(Math.abs(x - 6), Math.abs(y - 3))) + block);
      const water = x >= 4 && y >= 6 ? {} : undefined;
      const picture = x > y + 1 ? 0 : 1;
      world.put({ id: values.length, tile: [x, y], rank: 1, anchor: 'ground', picture, cliff, water });
    }
  }
  world.setHeights({ origin: [0, 0], width: 10, height: 10, values });
  const rises = [0, 10, 20, 30, 20, 10, 0].flatMap((height) => [height, height]);
  world.setSurface(0, 1, { origin: [1, 3], width: 2, height: 7, values: rises });
  for (let index = 0; index < 14; index += 1) {
    const tile = [1 + (index % 2), 3 + Math.floor(index / 2)];
    world.put({ id: 201 + index, tile, surface: 1, rank: 1, anchor: 'ground', picture: 2, cliff });
  }
  const contact = { radius: 0.4, strength: 0.75 };
  world.put(standing(300, [1, 6], textures.get(PILLAR), { surface: 1, contact }));
  world.put(standing(301, [6, 3], textures.get(PILLAR), { contact }));
  world.put(standing(302, [4, 4], textures.get(ORB), { contact }));
  return world;
}

/** Testkit's fire, as an effect file: flames, the smoke over them, and embers. */
export const FIRE = {
  format: 'tilewright.effect/1',
  name: 'fire',
  still: 400,
  emitters: [
    {
      name: 'flames',
      births: { per_second: 60 },
      life: [500, 900],
      from: { disc: 0.18 },
      rise: [30, 52],
      sway: { tiles: 0.06, per_second: 1.7 },
      size: [[0, 7], [0.3, 11], [1, 2]],
      shine: [[0, 1], [1, 0.8]],
      color: [[0, '#ffd26e00'], [0.1, '#ffbe50b3'], [0.5, '#ff60188c'], [1, '#78140800']],
    },
    {
      name: 'smoke',
      births: { per_second: 8 },
      life: [1200, 2000],
      from: { disc: 0.12 },
      height: 22,
      rise: [22, 34],
      sway: { tiles: 0.15, per_second: 0.5 },
      lit: true,
      size: [[0, 8], [1, 22]],
      color: [[0, '#5a504c00'], [0.3, '#504c4a38'], [1, '#3c3c3e00']],
    },
    {
      name: 'embers',
      births: { per_second: 7 },
      life: [500, 1100],
      from: { disc: 0.15 },
      rise: [45, 85],
      out: [0.05, 0.25],
      sway: { tiles: 0.1, per_second: 1.3 },
      size: [[0, 2.5], [1, 1]],
      shine: [[0, 1]],
      color: [[0, '#ffe696ff'], [1, '#ff5a1400']],
    },
  ],
};

/** Testkit's `effects_world_scene`, at clock 5,000: fires around that road. */
export function effectsWorld(renderer, textures) {
  const world = surfacesWorld(renderer, textures);
  const effect = renderer.effect(FIRE);
  [
    [[3.5, 2.7], 1],
    [[2.7, 5.5], 0],
    [[5.3, 6.6], 0],
    [[1.3, 6.3], 0],
    [[4.8, 5.8], 0],
  ].forEach(([position, surface], index) => {
    world.setEffect(index + 1, { effect, position, surface, rank: 3 });
  });
  return world;
}

/** Testkit's `moving_effects_world_scene`, with its last frame at clock 5,000. */
export function movingEffectsWorld(renderer, textures) {
  const world = effectsWorld(renderer, textures);
  world.setEffect(3, null).setEffect(4, null).setEffect(5, null);
  for (let step = 0; step <= 10; step += 1) {
    if (step < 7) {
      world.moveEffect(1, { position: [3.5, 1 + step * 0.3], height: step * 4 });
    } else {
      world.moveEffect(1, { position: [5.5, 3.5], surface: 0 });
    }
    world.moveEffect(2, { position: [1.25 + step * 0.5, 6.25] });
    renderer.submitWorld(world, { clockMillis: 4_000 + step * 100 });
  }
  return world;
}

/** Testkit's `storey_cut_world_scene`: a house whose floors cut what is under them. */
export function storeyCutWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [3.5, 3] },
    clearColor: [0.05, 0.05, 0.08, 1],
    groundRanks: 2,
    cutAtFloors: true,
  });
  world.setLevel(1, { elevation: 40 });
  world.setSurface(0, 1, { origin: [5, 1], width: 1, height: 3, values: [30, 30, 30] });
  const ground = (id, tile, texture, more) =>
    world.put({ id, tile, rank: 1, anchor: 'ground', texture: textures.get(texture), ...more });
  for (let index = 0; index < 49; index += 1) {
    ground(index + 1, [index % 7, Math.floor(index / 7)], GRASS);
  }
  for (let index = 0; index < 9; index += 1) {
    ground(101 + index, [1 + (index % 3), 1 + Math.floor(index / 3)], SAND, { level: 1 });
  }
  for (let index = 0; index < 3; index += 1) {
    ground(201 + index, [5, 1 + index], SAND, { surface: 1 });
  }
  const pillar = textures.get(PILLAR);
  const glow = { color: [1, 0.75, 0.25, 0.5], radius: 6 };
  const contact = { radius: 0.5, strength: 0.75 };
  world.put(standing(301, [3, 3], pillar, { scale: [1, 2], glow, contact }));
  world.put(standing(302, [2, 3], pillar, { scale: [2, 2], rotation: 15 }));
  world.put(standing(303, [3, 1], pillar, { footprint: [2, 2], scale: [4, 2] }));
  world.put(standing(304, [5, 2], pillar));
  world.put(standing(305, [2, 2], pillar, { level: 1 }));
  world.put(standing(306, [5, 5], pillar, { scale: [1, 2] }));
  const stone = textures.get(STONE);
  const uvs = [
    [0, 1],
    [1, 1],
    [1, 0],
    [0, 0],
  ];
  // prettier-ignore
  const faces = [
    [[0, 1, 0], [1, 1, 0], [1, 1, 52], [0, 1, 52]],
    [[1, 1, 0], [1, 0, 0], [1, 0, 52], [1, 1, 52]],
    [[0, 0, 52], [1, 0, 52], [1, 1, 52], [0, 1, 52]],
  ].map((corners) => ({ texture: stone, corners, uvs }));
  world.put(standing(307, [1, 3], pillar, { faces, texture: undefined }));
  return world;
}

/** Testkit's `lit_world_scene`: a garden at night around a lit room. */
export function litWorld(renderer, textures) {
  const world = renderer.world({
    projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
    camera: { center: [4.75, 4] },
    clearColor: [0, 0, 0.02, 1],
    groundRanks: 2,
    lighting: { ambient: [0.3, 0.32, 0.45] },
  });
  world.setLevel(1, { elevation: 40 });
  let id = 0;
  const put = (tile, level, anchor, texture, more = {}) => {
    id += 1;
    const rank = anchor === 'ground' ? 1 : 3;
    world.put({ id, tile, level, rank, anchor, texture: textures.get(texture), ...more });
  };
  const place = { origin: [0, 0], width: 9, height: 9 };
  const bodies = [];
  const sides = [];
  const shares = [];
  const seen = [];
  for (let row = 0; row < 9; row += 1) {
    for (let column = 0; column < 9; column += 1) {
      const rock = row === 0;
      put([column, row], 0, 'ground', rock ? STONE : GRASS);
      bodies.push(rock || (column === 6 && row === 3) ? 255 : 0);
      const room = column >= 2 && column < 5 && row >= 2 && row < 5;
      const doorway = row === 3;
      sides.push(
        ...[row === 2, column === 4 && !doorway, row === 4, column === 2].map((wall) =>
          room && wall ? 255 : 0,
        ),
      );
      shares.push(...(room ? [90, 90, 110] : [255, 255, 255]));
      seen.push(Math.min(2, 8 - row));
    }
  }
  for (const tile of [
    [2, 2],
    [4, 2],
    [2, 4],
    [6, 5],
    [7, 1],
  ]) {
    put(tile, 0, 'standing', PILLAR);
  }
  for (const tile of [
    [7, 5],
    [8, 5],
    [7, 6],
    [8, 6],
  ]) {
    put(tile, 1, 'ground', SAND);
  }
  put([8, 5], 1, 'standing', PILLAR);
  put([6, 3], 0, 'standing', STONE, { scale: [2.5, 2.5] });
  put([3, 3], 0, 'standing', PILLAR, {
    emissive: true,
    scale: [0.5, 0.25],
    tint: [1, 0.75, 0.25],
  });
  world.setWalls(0, { ...place, bodies, sides });
  world.setAmbient(0, { ...place, tiles: shares });
  world.setFog(0, { ...place, tiles: seen });
  world.setLight(1, {
    position: [3.5, 3.5],
    radius: 5.5,
    color: [1.2, 0.8, 0.4],
    softness: 0.3,
    flicker: { depth: 0.3, millis: 200 },
  });
  world.setLight(2, { position: [5.75, 1.75], radius: 3.5, color: [0.2, 0.5, 1.1] });
  world.setLight(3, { position: [8, 6], level: 1, radius: 2, color: [0.9, 0.9, 0.3] });
  return world;
}

/** Turns `litWorld` into testkit's `storeys_world_scene`. */
export function lightStoreys(world) {
  world.setLighting({ ambient: [0.3, 0.32, 0.45], tileHeight: 29 });
  world.setWalls(1, { origin: [7, 5], width: 2, height: 2, floors: [255, 255, 255, 255] });
  world.setLight(2, { position: [6.25, 4.5], height: 64, radius: 4.5, color: [0.2, 0.5, 1.1] });
  world.setLight(3, {
    position: [8, 6],
    level: 1,
    height: 20,
    radius: 4,
    color: [0.9, 0.9, 0.3],
  });
}

/**
 * Gives `litWorld`, which has two levels, a tile of ground on each further
 * one. Without fog all 9 × 9 tiles show, so the light field is square.
 */
export function addLevels(world, textures, levels) {
  world.setFog(0, null);
  for (let level = 2; level < levels; level += 1) {
    world.setLevel(level, { elevation: 32 + 8 * level });
    const tile = [7, 8 - level];
    const texture = textures.get(SAND);
    world.put({ id: 1_000 + level, tile, level, rank: 1, anchor: 'ground', texture });
  }
}

/** Turns `litWorld` into testkit's `sky_world_scene`. */
export function lightFromSky(world) {
  world.setLighting({ ambient: [0.1, 0.1, 0.1], tileHeight: 29 });
  world.setWalls(1, { origin: [7, 5], width: 2, height: 2, floors: [255, 255, 255, 255] });
  world.setSky({
    open: [0.4, 0.45, 0.6],
    wallHeight: 40,
    lights: [
      {
        toward: [-1, 0.25, 1],
        next: [-1, 0.25, 0.75],
        blend: 0.25,
        color: [0.95, 0.85, 0.7],
        softness: 0.1,
      },
    ],
  });
  for (let id = 1; id <= world.size; id += 1) {
    const object = world.get(id);
    if (object.anchor === 'standing' && !object.emissive && object.scale === undefined) {
      world.update(id, { shadow: { height: 38, radius: 0.2, strength: 0.9 } });
    }
  }
  world.setLight(1, null).setLight(2, null).setLight(3, null);
}

/** Changes `isoWorld` as play would: something moves, appears and leaves. */
export function changeIsoWorld(world, textures) {
  world.update(37, { tile: [2, 5], doubleDraw: false });
  world.update(38, { offset: [5, -3] });
  world.remove(39);
  world.put(standing(41, [0, 0], textures.get(PILLAR)));
  world.setCamera({ center: [2.5, 3.25] });
}
