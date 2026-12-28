// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// A town to try what lies on it: how much in two climates, by night and day, with
// the roof closed, half open and open, while somebody walks along the street and
// treads a path. Query parameters: backend, and x for where to begin.

import { createRenderer } from '../dist/index.js';
import { KINDS, Town, townTextures } from '../test/cover-town.js';

const LOOKS = {
  snow: {},
  ash: { rim: '#5b5654', body: '#6c6765', deep: '#7b7674', pressed: '#494443' },
  sand: { rim: '#b99a63', body: '#cbad76', deep: '#d8bd89', pressed: '#a5875a' },
};
const TILES_A_SECOND = 3;
/** Milliseconds between two readings of the numbers. */
const READING = 500;

const query = new URLSearchParams(location.search);
const element = (id) => document.getElementById(id);
const value = (id) => Number(element(id).value);
const start = [Number(query.get('x') ?? 13.5), 10.5];

let canvas = element('target');
/** Each backend that is tried takes a canvas of its own. */
function newCanvas() {
  const next = document.createElement('canvas');
  canvas.replaceWith(next);
  canvas = next;
  return next;
}
const { renderer } = await createRenderer(newCanvas, query.has('backend') ? { backends: [query.get('backend')] } : {});
const textures = new Map(townTextures().map((image) => [image.id, renderer.uploadTexture(image)]));

/** A slider's 0 to 255 as the least and the most that lies: beside walls it comes first. */
const amount = (lies) => ({ least: Math.max(0, lies * 1.35 - 90) | 0, most: Math.min(255, lies * 1.7) | 0 });

let town;
let at = start;
let walking = false;

/** The window has to hold all that is in view, so another size or zoom takes another. */
function begin() {
  [canvas.width, canvas.height] = [canvas.clientWidth, canvas.clientHeight];
  renderer.resize(canvas.width, canvas.height);
  const zoom = value('zoom');
  const tiles = Math.ceil((canvas.width / 48 + canvas.height / 24) / zoom) + 14;
  town = new Town(renderer, textures, { width: tiles, height: tiles, step: 4, center: at, zoom });
  town.look(at);
  for (const id of ['west', 'day', 'roof', 'edged']) apply[id]();
  town.world.setCoverLook(LOOKS[document.querySelector('[data-look][aria-pressed=true]').dataset.look]);
}

const cover = () => town.world.setCover([amount(value('west')), amount(value('east'))]);
const apply = {
  west: cover,
  east: cover,
  zoom: begin,
  day: () => town.setDaylight(value('day')),
  roof: () => town.setRoof(value('roof'), at),
  edged: () => town.world.setCoverKinds({ wall: { ...KINDS.wall, ...(!element('edged').checked && { soft: 24 }) } }),
};
for (const [id, change] of Object.entries(apply)) element(id).addEventListener('input', change);
for (const button of document.querySelectorAll('[data-look]')) {
  button.addEventListener('click', () => {
    for (const other of document.querySelectorAll('[data-look]')) other.ariaPressed = String(other === button);
    town.world.setCoverLook(LOOKS[button.dataset.look]);
  });
}
element('walk').addEventListener('click', () => {
  walking = !walking;
  element('walk').ariaPressed = String(walking);
});
addEventListener('resize', begin);
begin();

const read = { frames: 0, submits: [], sent: 0, since: performance.now() };
let last = performance.now();
function frame(now) {
  const seconds = Math.min(0.1, (now - last) / 1_000);
  last = now;
  if (walking) at = [at[0] + seconds * TILES_A_SECOND, at[1]];
  const begun = performance.now();
  if (walking) town.tread(at);
  town.look(at).putWalker(at);
  renderer.submitWorld(town.world, { clockMillis: Math.max(0, Math.floor(now)) });
  read.submits.push(performance.now() - begun);
  renderer.render();
  read.sent += renderer.metrics().uploadedBytes;
  read.frames += 1;
  if (now - read.since >= READING) {
    const middle = read.submits.toSorted((one, other) => one - other)[read.submits.length >> 1];
    const longest = Math.max(...read.submits);
    element('numbers').value =
      `${renderer.backend}: the page's changes and the submit take ${middle.toFixed(1)} ms, at most ${longest.toFixed(1)} ms; ` +
      `${Math.round(read.sent / read.frames).toLocaleString('en')} bytes a frame go to the GPU`;
    Object.assign(read, { frames: 0, submits: [], sent: 0, since: now });
  }
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
