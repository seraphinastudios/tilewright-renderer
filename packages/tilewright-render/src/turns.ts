// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * Long work in short pieces. When many people come into view a page decodes a
 * hundred sheets at once, which would hold up its frames and its input.
 */

/** How long a piece of work may take before the page gets a turn. */
const PIECE_MILLIS = 4;

let started = -Infinity;
let last: Promise<unknown> = Promise.resolve();

/** Whether the piece of work has taken its time. Then `await turn()`. */
export function due(): boolean {
  return performance.now() - started > PIECE_MILLIS;
}

/** Lets the page do whatever else waits, and begins a new piece of work. */
export function turn(): Promise<void> {
  return new Promise((resolve) => {
    // A timer would wait 4 ms by itself, and up to a second in a hidden tab.
    const { port1, port2 } = new MessageChannel();
    port1.onmessage = () => {
      port1.close();
      started = performance.now();
      resolve();
    };
    port2.postMessage(0);
  });
}

/**
 * Does one work after another, for the whole page: works that take turns side by
 * side would follow each other without a gap.
 */
export function inLine<T>(work: () => Promise<T>): Promise<T> {
  const done = last.then(work);
  // Without its result, which would stay in memory until the next work is done.
  last = done.then(
    () => {},
    () => {},
  );
  return done;
}
