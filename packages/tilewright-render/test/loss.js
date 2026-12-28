// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// Browser half of the WebGL2 context-loss test: a lost context ends every
// call and every readback with a typed error instead of a hang or a trap.
// test/smoke.test.mjs asserts on `window.lossResult`. With `?refused=BACKEND`
// the card has no memory for a large block of pictures instead, and the context
// or the device is lost with it, as in Chrome. With `&unseen` the context is lost
// after the frame, and the page gives the renderer up without another call.

import { TilewrightError, TilewrightRenderer } from '../dist/index.js';

async function codeOf(action) {
  try {
    await action();
    return 'none';
  } catch (error) {
    return error instanceof TilewrightError ? error.code : `untyped: ${error}`;
  }
}

/** Settles with the code, or `pending` if the promise has not settled in time. */
function settled(promise, millis) {
  return Promise.race([
    codeOf(() => promise),
    new Promise((resolve) => setTimeout(() => resolve('pending'), millis)),
  ]);
}

function lose(canvas) {
  canvas.getContext('webgl2').getExtension('WEBGL_lose_context').loseContext();
}

async function renderer(id) {
  const canvas = document.getElementById(id);
  const created = await TilewrightRenderer.create(canvas, { backend: 'webgl2' });
  const texture = created.uploadTexture({
    id: 1,
    width: 2,
    height: 2,
    rgba: new Uint8Array(16).fill(255),
  });
  created.submit(created.scene().sprite({ id: 1, texture, x: 0, y: 0, width: 8, height: 8 }));
  return { canvas, renderer: created };
}

async function run() {
  // Lost while idle, after a readback and a presented frame, so every
  // pipeline already exists.
  const idle = await renderer('idle');
  await idle.renderer.readFrame();
  const presented = idle.renderer.render();
  lose(idle.canvas);
  const idleCodes = [
    await codeOf(() => idle.renderer.render()),
    await settled(idle.renderer.readFrame(), 5_000),
  ];
  const idleDestroy = await codeOf(() => idle.renderer.destroy());

  // Lost before the first frame: no surface pipeline exists yet.
  const before = await renderer('before');
  lose(before.canvas);
  const beforeCodes = [
    await codeOf(() => before.renderer.render()),
    await settled(before.renderer.readFrame(), 5_000),
  ];
  before.renderer.destroy();

  // Lost while a readback waits for the GPU: the readback's first poll runs
  // in a microtask queued before this function resumes.
  const during = await renderer('during');
  const waiting = during.renderer.readFrame();
  await Promise.resolve();
  lose(during.canvas);
  const duringCodes = [
    await settled(waiting, 5_000),
    await codeOf(() => during.renderer.render()),
  ];
  during.renderer.destroy();

  // Destroyed while a readback waits on a loss the renderer cannot see, as
  // if the context never reported it: only destroying ends the wait.
  const destroyed = await renderer('destroyed');
  const isContextLost = WebGL2RenderingContext.prototype.isContextLost;
  WebGL2RenderingContext.prototype.isContextLost = () => false;
  let destroyedCodes;
  try {
    const abandoned = destroyed.renderer.readFrame();
    await Promise.resolve();
    lose(destroyed.canvas);
    const beforeDestroy = await settled(abandoned, 300);
    destroyed.renderer.destroy();
    destroyedCodes = [beforeDestroy, await settled(abandoned, 5_000)];
  } finally {
    WebGL2RenderingContext.prototype.isContextLost = isContextLost;
  }

  // finish() waiting for the GPU ends the same ways: with device-lost when
  // the context is lost, and, when the loss is hidden, only on destroy.
  const finishing = await renderer('finishing');
  finishing.renderer.render();
  const lostFinish = finishing.renderer.finish();
  await Promise.resolve();
  lose(finishing.canvas);
  const finishCodes = [await settled(lostFinish, 5_000)];
  finishing.renderer.destroy();
  const hidden = await renderer('hidden');
  WebGL2RenderingContext.prototype.isContextLost = () => false;
  try {
    hidden.renderer.render();
    const abandoned = hidden.renderer.finish();
    await Promise.resolve();
    lose(hidden.canvas);
    finishCodes.push(await settled(abandoned, 300));
    hidden.renderer.destroy();
    finishCodes.push(await settled(abandoned, 5_000));
  } finally {
    WebGL2RenderingContext.prototype.isContextLost = isContextLost;
  }

  // A canvas whose context is lost is refused with a typed error rather
  // than trapping the module.
  const lostCodes = [
    await codeOf(() => TilewrightRenderer.create(idle.canvas, { backend: 'webgl2' })),
    await codeOf(() => TilewrightRenderer.create(during.canvas, { backend: 'webgl2' })),
  ];

  // A destroyed renderer leaves its canvas usable: re-creating on the same
  // canvas, as a re-mounted view does, reuses its context, and another
  // renderer keeps drawing throughout.
  const other = await renderer('other');
  const reused = document.createElement('canvas');
  reused.width = 8;
  reused.height = 8;
  let reusedWhite = 0;
  for (let index = 0; index < 20; index += 1) {
    const again = await TilewrightRenderer.create(reused, { backend: 'webgl2' });
    const texture = again.uploadTexture({
      id: 1,
      width: 1,
      height: 1,
      rgba: new Uint8Array([255, 255, 255, 255]),
    });
    again.submit(again.scene().sprite({ id: 1, texture, x: 0, y: 0, width: 8, height: 8 }));
    reusedWhite += (await again.readFrame()).rgba[0] === 255 ? 1 : 0;
    again.destroy();
  }
  const frame = await other.renderer.readFrame();
  const otherPresented = other.renderer.render();
  other.renderer.destroy();

  return {
    presented,
    idleCodes,
    idleDestroy,
    beforeCodes,
    duringCodes,
    destroyedCodes,
    lostCodes,
    finishCodes,
    reusedWhite,
    other: { width: frame.width, presented: otherPresented, white: frame.rgba[0] },
  };
}

/**
 * Counts blocks of pictures, and loses the context or the device with a large
 * one. `lose` loses the last one that made a block.
 */
function refuseBlocks(backend) {
  const made = [];
  let lose;
  /** Whether a texture is a large block. */
  const refused = (width, height, layers, end) => {
    if (width !== height || width < 1_024) {
      return false;
    }
    made.push(`${width}x${layers}`);
    lose = end;
    return width > 1_024;
  };
  if (backend === 'webgl2') {
    const real = WebGL2RenderingContext.prototype.texStorage3D;
    WebGL2RenderingContext.prototype.texStorage3D = function texStorage3D(...all) {
      const end = () => this.getExtension('WEBGL_lose_context').loseContext();
      if (refused(...all.slice(3), end)) {
        end();
      } else {
        real.apply(this, all);
      }
    };
  } else {
    const { createTexture } = GPUDevice.prototype;
    const ended = new WeakSet();
    GPUDevice.prototype.createTexture = function refusing(descriptor) {
      const { width, height, depthOrArrayLayers } = descriptor.size;
      const texture = createTexture.call(this, descriptor);
      const end = () => {
        ended.add(this);
        this.destroy();
      };
      if (refused(width, height, depthOrArrayLayers, end)) {
        end();
      }
      return texture;
    };
    // The page ends the device here, but in earnest the browser does.
    const { get } = Object.getOwnPropertyDescriptor(GPUDevice.prototype, 'lost');
    Object.defineProperty(GPUDevice.prototype, 'lost', {
      get() {
        const told = ({ reason, message }) => ({ reason: ended.has(this) ? 'unknown' : reason, message });
        return get.call(this).then(told);
      },
    });
  }
  return { made, lose: () => lose() };
}

/** Shows pictures, 4 or 48 at a time, with several renderers after each other. */
async function refused(backend, unseen) {
  const { made, lose } = refuseBlocks(backend);
  const side = 256;
  const open = async (bundle) => {
    const canvas = document.createElement('canvas');
    canvas.width = 48;
    canvas.height = 1;
    return TilewrightRenderer.create(canvas, { backend, bundle });
  };
  /** Shows this many and returns how many of them are wrong. */
  const show = async (renderer, count) => {
    const scene = renderer.scene();
    for (let id = 1; id <= count; id += 1) {
      const rgba = new Uint8Array(side * side * 4).map((_, at) => (at % 4 === 0 ? id : 255));
      const texture = renderer.uploadTexture({ id, width: side, height: side, rgba });
      scene.sprite({ id, texture, x: id - 1, y: 0, width: 1, height: 1 });
    }
    renderer.submit(scene);
    renderer.render();
    await renderer.finish();
    const { rgba } = await renderer.readFrame();
    const reds = Array.from({ length: count }, (_, at) => rgba[at * 4]);
    return reds.filter((red, at) => red !== at + 1).length;
  };
  const take = () => made.splice(0);

  // Given up soon after its block was made: the next one makes blocks again.
  const early = await open();
  const wrong = [await show(early, 4)];
  early.destroy();
  const blocks = [take()];

  // Lost long after: here too.
  const first = await open();
  wrong.push(await show(first, 4));
  for (let frame = 0; frame < 120; frame += 1) {
    first.render();
  }
  await first.finish();
  lose();
  const codes = [await codeOf(() => first.finish())];
  first.destroy();
  blocks.push(take());

  // Lost with the large block: the next one makes none. That something had no memory
  // before the small one says nothing about that.
  const second = await open();
  const { getError } = WebGL2RenderingContext.prototype;
  WebGL2RenderingContext.prototype.getError = function old() {
    WebGL2RenderingContext.prototype.getError = getError;
    return this.OUT_OF_MEMORY;
  };
  wrong.push(await show(second, 4));
  if (unseen) {
    lose();
  } else {
    codes.push(await codeOf(() => show(second, 48)));
  }
  second.destroy();
  blocks.push(take());

  // Nor does one of the other bundle, which is a module of its own.
  for (const bundle of [undefined, 'full']) {
    const next = await open(bundle);
    wrong.push(await show(next, 4), await show(next, 48));
    next.destroy();
    blocks.push(take());
  }
  return { codes, wrong, blocks };
}

const query = new URLSearchParams(location.search);
const backend = query.get('refused');
window.lossResult = (backend ? refused(backend, query.has('unseen')) : run()).catch((error) => ({
  error: String(error),
  stack: error?.stack,
  unavailable: error?.code === 'backend-unavailable',
}));
