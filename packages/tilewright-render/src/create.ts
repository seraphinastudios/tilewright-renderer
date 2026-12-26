// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Creates a renderer with whichever backend works. `TilewrightRenderer.create`
 * draws on the canvas it is given, and a canvas that one backend has begun
 * with is of no use to the other, so trying again takes a new canvas.
 */

import { webgpuAdapterAvailable } from './bindings.js';
import { TilewrightError } from './errors.js';
import { type Backend, type RendererOptions, TilewrightRenderer } from './renderer.js';

const BACKENDS: readonly Backend[] = ['webgpu', 'webgl2'];

export interface CreateOptions
  extends Pick<RendererOptions, 'wasm' | 'width' | 'height' | 'maximumRasterSamples' | 'smoothEdges'> {
  /**
   * The backends to try, in this order; `['webgpu', 'webgl2']` by default.
   * Put the one a viewer chose first, and one that stopped drawing last.
   */
  readonly backends?: readonly Backend[];
}

/** A backend that did not work, and why. */
export interface BackendFailure {
  readonly backend: Backend;
  readonly error: TilewrightError;
}

export interface CreatedRenderer<C extends HTMLCanvasElement | OffscreenCanvas = HTMLCanvasElement> {
  /** Its `backend` says which one works. */
  readonly renderer: TilewrightRenderer;
  /** The canvas it draws on: the one to show. */
  readonly canvas: C;
  /** What was tried before, in order; empty when the first backend works. */
  readonly failures: readonly BackendFailure[];
}

/**
 * Tries each backend in turn, each on a canvas of its own from `canvas`, and
 * resolves with the first that works. WebGPU without an adapter is passed over
 * before anything is loaded or a canvas is made.
 *
 * If none works, it rejects with the first backend's error code, a message with
 * every reason, and an `AggregateError` of them all as `cause`. An
 * `invalid-argument` is the caller's mistake, which no backend would mend, and
 * rejects at once.
 */
export async function createRenderer<C extends HTMLCanvasElement | OffscreenCanvas>(
  canvas: () => C,
  options: CreateOptions = {},
): Promise<CreatedRenderer<C>> {
  const backends = [...(options.backends ?? BACKENDS)];
  if (backends.length === 0 || new Set(backends).size !== backends.length) {
    throw new TilewrightError('invalid-argument', 'backends must name each backend to try once');
  }
  const unknown = backends.find((backend) => !BACKENDS.includes(backend));
  if (unknown !== undefined) {
    throw new TilewrightError('invalid-argument', `unknown backend ${String(unknown)}`);
  }
  const { wasm, width, height, maximumRasterSamples, smoothEdges } = options;
  const used = new Set<C>();
  const failures: BackendFailure[] = [];
  for (const backend of backends) {
    if (backend === 'webgpu' && !(await webgpuAdapterAvailable())) {
      const error = new TilewrightError('backend-unavailable', 'the browser offers no WebGPU adapter');
      failures.push({ backend, error });
      continue;
    }
    const target = canvas();
    if (used.has(target)) {
      throw new TilewrightError('invalid-argument', 'canvas must return a new canvas each time');
    }
    used.add(target);
    try {
      const renderer = await TilewrightRenderer.create(target, {
        backend,
        wasm,
        width,
        height,
        maximumRasterSamples,
        smoothEdges,
      });
      return { renderer, canvas: target, failures };
    } catch (thrown) {
      const error = TilewrightError.from(thrown);
      if (error.code === 'invalid-argument') {
        throw error;
      }
      failures.push({ backend, error });
    }
  }
  throw new TilewrightError(
    (failures[0] as BackendFailure).error.code,
    `no backend works: ${failures.map(({ backend, error }) => `${backend}: ${error.message}`).join('; ')}`,
    { cause: new AggregateError(failures.map(({ error }) => error)) },
  );
}
