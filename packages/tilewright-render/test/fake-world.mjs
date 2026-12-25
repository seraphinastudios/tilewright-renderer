// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

// A real World over a binding that only logs its calls, for the tests of the
// helpers around it.

import { TilewrightRenderer } from '../dist/index.js';

export const texture = { id: 7, revision: 1, digest: 'ab'.repeat(32) };

/**
 * `submit()` returns the binding calls it made, without those of every submit.
 * `fail`, an error or a function of the calls that may return one, refuses it.
 */
export function fakeWorld() {
  let calls = [];
  const state = { fail: undefined };
  const binding = new Proxy(
    {},
    {
      get:
        (_, name) =>
        (...values) =>
          calls.push([name, ...values]),
    },
  );
  const renderer = new TilewrightRenderer(
    {
      backend: 'webgl2',
      adapter: 'fake',
      maximumTextureSide: 8_192,
      createWorld: () => binding,
      submitWorld() {
        const error = typeof state.fail === 'function' ? state.fail(calls) : state.fail;
        if (error) {
          throw error;
        }
      },
    },
    'full',
    8,
    8,
  );
  state.world = renderer.world({ projection: { kind: 'top-down', tileSize: 16 } });
  state.submit = () => {
    calls = [];
    renderer.submitWorld(state.world);
    return calls.filter(([name]) => name !== 'setCamera');
  };
  return state;
}
