// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/** Lets objects of a world appear and go over a time, instead of from one frame to the next. */

import { TilewrightError } from './errors.js';
import { integer } from './scene.js';
import { World, type WorldObjectInput } from './world.js';

export interface FadesOptions {
  /**
   * How long an object takes to appear or to go, in milliseconds; 250 by
   * default. With 0 nothing fades, for viewers who prefer reduced motion.
   */
  readonly millis?: number;
  /**
   * In how many steps a shadow fades, 1 to 256; 4 by default. The renderer works
   * out the light around it anew for each.
   */
  readonly shadowSteps?: number;
}

interface Fade {
  /** How it looks when all of it shows. */
  readonly alpha: number;
  readonly shadow: WorldObjectInput['shadow'];
  readonly doubleDraw: boolean;
  readonly going: boolean;
  /** The part of it that showed at the time `since`. */
  readonly from: number;
  readonly since: number;
  /** What was put into the world last: the part that shows, and the shadow's step. */
  part: number;
  step: number;
}

/**
 * Fades the objects of a world. `show` and `hide` take the place of the world's
 * `put` and `remove`, and `frame` moves every fade on. Times are in
 * milliseconds, from any clock that does not go back, such as
 * `performance.now()` or a frame's own time.
 *
 * An object on its way out, a ghost, is only a picture: it stays in the world,
 * but `pick` does not report it as an `object`. Ground still counts as `ground`,
 * with the ghost's ID, until it is gone. If a submit is refused with ghosts, for
 * example because their ground, level or texture is gone, it is made without
 * them, and all of them are gone at once.
 *
 * While an object fades, `World.update` may change anything but its `alpha`,
 * `shadow`, `pickable` and `doubleDraw`: `show` it again for those. Art drawn
 * twice cannot be translucent, so it is drawn once meanwhile.
 *
 * If a submit is refused all the same, the world is as it was before the changes:
 * `clear` the world and the fades, and show everything again.
 */
export class Fades {
  readonly #world: World;
  readonly #millis: number;
  readonly #steps: number;
  readonly #all = new Map<number, Fade>();

  constructor(world: World, options: FadesOptions = {}) {
    const millis = options.millis ?? 250;
    if (!Number.isFinite(millis) || millis < 0) {
      throw new TilewrightError('invalid-argument', 'millis must be a finite number, 0 or more');
    }
    this.#world = world;
    this.#millis = millis;
    this.#steps = integer(options.shadowSteps ?? 4, 'shadowSteps', 1, 256);
  }

  /**
   * Puts an object. A new one appears; one that is there already only changes;
   * one that is fading, also on its way out, goes on from as far as it is.
   *
   * `from`, 0 to 1, is the part of a new object that shows at once: 1 to do
   * without the fade, or what `remove` returned for an object it replaces.
   */
  show(object: WorldObjectInput, now: number, from = 0): this {
    this.#time(now);
    if (typeof from !== 'number' || !(from >= 0 && from <= 1)) {
      throw new TilewrightError('invalid-argument', 'from must be from 0 to 1');
    }
    const { id, alpha = 1, shadow, doubleDraw = false } = object;
    const before = this.#fading(id);
    const part = before ? this.#part(before, now) : this.#world.get(id) || this.#millis === 0 ? 1 : from;
    if (part === 1) {
      this.#world.put(object);
      this.#forget(id);
      return this;
    }
    const fade: Fade = { alpha, shadow, doubleDraw, going: false, from: part, since: now, part, step: this.#step(part) };
    this.#world.put({ ...object, alpha: alpha * part, doubleDraw: false, ...(shadow && { shadow: this.#shadow(shadow, fade.step) }) });
    this.#forget(id);
    this.#all.set(id, fade);
    return this;
  }

  /** Lets an object go; returns whether the world had it, and it was not going already. */
  hide(id: number, now: number): boolean {
    this.#time(now);
    const object = this.#world.get(id);
    const before = this.#fading(id);
    if (!object || before?.going) {
      return false;
    }
    const part = before ? this.#part(before, now) : 1;
    if (this.#millis === 0 || part === 0) {
      this.remove(id);
      return true;
    }
    // What the world has now, until the next frame.
    const { alpha, shadow, doubleDraw, part: drawn, step } = before ?? {
      alpha: object.alpha ?? 1,
      shadow: object.shadow,
      doubleDraw: object.doubleDraw ?? false,
      part: 1,
      step: this.#steps,
    };
    this.#world.update(id, { pickable: false, doubleDraw: false });
    this.#all.set(id, { alpha, shadow, doubleDraw, going: true, from: part, since: now, part: drawn, step });
    World.ghosts(this.#world).add(id);
    return true;
  }

  /**
   * Moves every fade on, and removes what has gone; returns whether anything is
   * still fading, which takes another frame. Call it before each submit.
   */
  frame(now: number): boolean {
    this.#time(now);
    for (const [id, fade] of this.#all) {
      if (this.#world.get(id) === undefined) {
        this.#all.delete(id);
        continue;
      }
      const part = this.#part(fade, now);
      if (fade.going && part === 0) {
        this.remove(id);
        continue;
      }
      if (part !== fade.part) {
        const step = this.#step(part);
        const { alpha, shadow, doubleDraw } = fade;
        this.#world.update(id, {
          alpha: alpha * part,
          ...(!fade.going && part === 1 && doubleDraw && { doubleDraw }),
          ...(shadow && step !== fade.step && { shadow: this.#shadow(shadow, step) }),
        });
        fade.part = part;
        fade.step = step;
      }
      if (!fade.going && part === 1) {
        this.#all.delete(id);
      }
    }
    return this.#all.size > 0;
  }

  /** The part of an object that shows, 0 to 1; 0 if the world does not have it. */
  part(id: number): number {
    return this.#world.get(id) === undefined ? 0 : (this.#all.get(id)?.part ?? 1);
  }

  /** Removes an object at once; returns the part of it that still showed. */
  remove(id: number): number {
    const part = this.part(id);
    this.#world.remove(id);
    this.#all.delete(id);
    return part;
  }

  /**
   * Removes the ghosts that `which` picks, or all of them, at once: for example
   * those on a level that is about to be removed, so that the others may go on.
   */
  removeGhosts(which: (object: WorldObjectInput) => boolean = () => true): void {
    for (const [id, { going }] of this.#all) {
      const object = this.#world.get(id);
      if (going && object && which(object)) {
        this.remove(id);
      }
    }
  }

  /** Forgets every fade and leaves the world alone: for use with `World.clear`. */
  clear(): void {
    for (const id of this.#all.keys()) {
      this.#forget(id);
    }
  }

  #forget(id: number): void {
    World.ghosts(this.#world).delete(id);
    this.#all.delete(id);
  }

  #time(now: number): void {
    if (typeof now !== 'number' || !Number.isFinite(now)) {
      throw new TilewrightError('invalid-argument', 'now must be a finite number');
    }
  }

  /** The fade of an object, unless the world has lost the object since. */
  #fading(id: number): Fade | undefined {
    return this.#world.get(id) && this.#all.get(id);
  }

  #part({ from, since, going }: Fade, now: number): number {
    const change = Math.max(0, now - since) / this.#millis;
    return Math.max(0, Math.min(1, going ? from - change : from + change));
  }

  #step(part: number): number {
    return Math.ceil(part * this.#steps);
  }

  #shadow(shadow: NonNullable<WorldObjectInput['shadow']>, step: number): NonNullable<WorldObjectInput['shadow']> {
    return { ...shadow, strength: ((shadow.strength ?? 1) * step) / this.#steps };
  }
}
