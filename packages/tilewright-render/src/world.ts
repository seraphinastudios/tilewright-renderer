// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * A tile world kept inside the renderer. The page describes tiles, heights
 * and objects once and then sends only what changed; the renderer projects,
 * stretches terrain and orders everything. See `docs/WEB.md`.
 */

import {
  type CoverAmountInput,
  type CoverKindInput,
  type CoverLandInput,
  type CoverLookInput,
  type CoverPartInput,
  CoverState,
  LAND_BYTES,
  packLand,
} from './cover.js';
import {
  type EffectMoveInput,
  type EffectStyleInput,
  type PlacedEffectInput,
  moveNumbers,
  placeEffect,
  styleEffects,
} from './effects.js';
import { TilewrightError } from './errors.js';
import {
  type BloomInput,
  type Color,
  type GradeInput,
  MAXIMUM_QUADS,
  type Point,
  type Sampling,
  type TextureIdentity,
  type TextureRect,
  U32_MAX,
  bloomValues,
  colorChannels,
  gradeValues,
  integer,
  writeNumbers,
} from './scene.js';
import { type ShapeInput, packShapes, shapeTexture, tilesWord, writeFrame } from './shapes.js';
import type { BindingsModule } from './bindings.js';

type WebRenderer = Awaited<ReturnType<BindingsModule['WebRenderer']['create']>>;
type WebWorld = ReturnType<WebRenderer['createWorld']>;

/** Isometric diamonds, or square tiles seen from above. */
export type Projection =
  | { readonly kind: 'isometric'; readonly tileWidth: number; readonly tileHeight: number }
  | { readonly kind: 'top-down'; readonly tileSize: number };

export interface CameraInput {
  /** Tile coordinates at the centre of the view; fractions are allowed. */
  readonly center: Point;
  /** Screen pixels per art pixel, above 0 and at most 8; whole numbers keep pixel art crisp. */
  readonly zoom?: number;
  readonly sampling?: Sampling;
}

/** Terrain heights for a rectangle of tiles. Tiles outside it have height 0. */
export interface HeightsInput {
  /** The tile of the first height. */
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
  /** Row by row; `null` where there is no ground. */
  readonly values: ArrayLike<number | null>;
}

export interface StretchInput {
  /** Whether ground bends to meet its neighbours; true by default. */
  readonly enabled?: boolean;
  /** Which height tiles sharing a corner give it; their mean by default. */
  readonly rule?: 'mean' | 'max' | 'min';
  /** Neighbours whose heights differ by more keep a hard edge. */
  readonly cliffThreshold?: number;
  /**
   * Whether tiles that differ by at most `cliffThreshold` always meet along
   * their whole edge, however the ground lies around them; false by default.
   * Set it with a `cliffThreshold` lower than a slope's fall over two tiles,
   * where neighbours can otherwise tear apart. Isometric standing art without
   * `faces` then stands on the bent ground at the front corner of its tile.
   */
  readonly linkedCorners?: boolean;
  /** Screen pixels per height unit at zoom 1; 1 by default. */
  readonly pixelsPerUnit?: number;
}

/** One frame of an animation: a texture, or a rectangle of it. */
export interface FrameInput {
  readonly texture: TextureIdentity;
  /** The part of the texture shown; all of it when absent. */
  readonly frame?: TextureRect;
  /** How long the frame shows, in milliseconds. */
  readonly millis?: number;
  /** As the `pivot` of an object, for this frame. */
  readonly pivot?: Point | undefined;
}

export interface AnimationInput {
  readonly frames: readonly FrameInput[];
  readonly mode?: 'loop' | 'ping-pong' | 'once';
  /** Added to the clock, so objects sharing an animation need not move in step. */
  readonly phaseMillis?: number;
}

/** One object of a world, drawing a `texture`, an `animation`, a `picture`, or `shapes` and `faces`. */
export interface WorldObjectInput {
  /** Picking identity, 1 to 2³² − 1, unique in the world. */
  readonly id: number;
  /** The tile the object is on: its first, for a larger footprint. */
  readonly tile: Point;
  /** `ground` covers the tile and bends with it; `standing` stands on it. */
  readonly anchor: 'ground' | 'standing';
  readonly texture?: TextureIdentity;
  /** The part of `texture` shown; all of it when absent. */
  readonly frame?: TextureRect;
  /**
   * The point of the picture that lies where standing art is anchored, on the
   * front corner of the object's footprint (in a top-down world, the middle of
   * its front edge): in the picture's own pixels to the right of and down from
   * its top left, up to 16,384 away and also outside it. The middle of its
   * bottom edge when absent or `undefined`. It scales with the object and moves
   * the picture, its glow and what is picked, but not the shadows or the order.
   * The picture takes the light where it then lies, as with `offset`.
   * `rotation` still turns the placed picture about its centre.
   *
   * Pictures that must stay together, such as the layers of a figure or its
   * standing and walking animations, all name a pivot or none: where a texel is
   * not a whole number of pixels wide, one with a pivot and one without shift
   * against each other by a pixel as the camera moves.
   *
   * Goes with `texture`; the frames of an `animation` have their own. Ground
   * takes one in an isometric world only, and `shapes` and `faces` take none.
   */
  readonly pivot?: Point | undefined;
  readonly animation?: AnimationInput;
  /**
   * The number of a picture set with `setGroundPicture`: the object is ground
   * that shows the part of it at its tile. It takes no `frame` or `pivot`.
   */
  readonly picture?: number;
  /** Layer order within a tile, 0 (the default) to 65,535; higher draws later. */
  readonly rank?: number;
  /** Order within a rank, −32,768 to 32,767. */
  readonly subLayer?: number;
  /**
   * Tiles covered along x and y; one by default. Of standing art, those it
   * fills from the ground up: a tree covers the tile of its trunk. Isometric
   * ground covers one tile: cut a picture over several into one-tile pictures.
   */
  readonly footprint?: Point;
  /** Extra screen offset in art pixels. */
  readonly offset?: Point;
  /** Extra height units above the ground. */
  readonly z?: number;
  readonly scale?: Point;
  /** Degrees clockwise about the art's centre. */
  readonly rotation?: number;
  readonly alpha?: number;
  readonly tint?: readonly [number, number, number];
  readonly grayscale?: number;
  readonly glow?: {
    /** Halo colour; alpha is its peak strength. */
    readonly color: Color;
    /** Radius in art pixels, at most the width and height of every frame. */
    readonly radius: number;
    /** Pulse period in milliseconds; steady when absent. */
    readonly pulseMillis?: number;
  };
  /**
   * Draw opaque tall art again after its next neighbours. Isometric worlds
   * ignore this for objects below their highest level, or below the highest
   * surface of their level.
   */
  readonly doubleDraw?: boolean;
  /** Whether picking reports the object; true by default. */
  readonly pickable?: boolean;
  /** The level the object is on: 0 (the default) or one set with `setLevel`. */
  readonly level?: number;
  /**
   * The ground of its level the object is on: 0 (the default) for the level's
   * own, or one set with `setSurface`.
   */
  readonly surface?: number;
  /** Covers its own level, as a roof does, so a cutaway there can open it. */
  readonly overhead?: boolean;
  /**
   * Others stand on this standing art, such as a bed: in isometric worlds it
   * draws before whoever stands on any of its tiles. For low art of 1 × 2 or
   * 2 × 1 tiles; send larger floors as ground.
   */
  readonly underfoot?: boolean;
  /**
   * Art for the cliff faces under a ground tile, shown wherever the terrain
   * drops at a hard edge in front of it. It spans one tile edge and repeats
   * downwards. Only for ground of one tile.
   */
  readonly cliff?: { readonly texture: TextureIdentity; readonly frame?: TextureRect };
  /** Shines by itself, as a flame does, so it stays bright in the dark. */
  readonly emissive?: boolean;
  /**
   * Casts a soft shadow in the light of the sky, for art that has none painted
   * in: an upright column in the middle of its footprint. A world may have
   * about 10,000 slim ones.
   */
  readonly shadow?: {
    /** In art pixels, 0 to 4,096. */
    readonly height: number;
    /** In tiles, above 0 to 8; 0.35 by default. */
    readonly radius?: number;
    /** How much of the light it stops, 0 to 1; 1 by default. */
    readonly strength?: number;
  };
  /**
   * Darkens the ground right under standing art, whatever the light, so that it
   * does not seem to float.
   */
  readonly contact?: {
    /**
     * Where the shadow fades out, in tiles: above 0, to half the footprint's
     * shorter side; 0.35 by default.
     */
    readonly radius?: number;
    /** How dark its middle is, 0 to 1; 0.5 by default. */
    readonly strength?: number;
  };
  /**
   * Moves ripples and glints over the art of ground, in its light. The pattern
   * runs on from tile to tile where all of these are the same.
   */
  readonly water?: {
    /** About how long its waves are, in tiles, 0.25 to 64; 1 by default. */
    readonly size?: number;
    /** How fast they move, 0 to 8; 1 by default. */
    readonly speed?: number;
    /** Where the pattern drifts, in tiles a second along x and y, each -16 to 16; 0 by default. */
    readonly flow?: Point;
    /** How much ripples brighten and darken the art, 0 to 1; 0.5 by default. */
    readonly ripple?: number;
    /** How bright the thin glints are, 0 to 1; 0.5 by default. */
    readonly glint?: number;
  };
  /**
   * How strongly standing art shows where other art covers it, 0 to 1; 0, not
   * at all, by default. The parts in sight stay as they are, and clicks still
   * pick what covers it. Art drawn at less than half `alpha`, or faded that
   * far by the cutaway, does not count as a cover, and neither does art with
   * `hides: false`.
   */
  readonly showThrough?: number;
  /**
   * Shows only lines along the edge of standing art where other art covers it,
   * under the same rules as `showThrough`, which it cannot be together with.
   * The lines lie on the art, not around it. The object's `alpha` fades them;
   * its `tint` and `grayscale` do not change them.
   */
  readonly hiddenLine?: HiddenLineInput;
  /**
   * False for standing art that does not count as a cover for `showThrough` and
   * `hiddenLine`, such as grass and lamp posts, which hide nobody but would show
   * specks of who stands behind. It still draws over them. True by default.
   */
  readonly hides?: boolean;
  /**
   * Draws these flat faces, in this order, for things with a shape such as
   * walls and roofs; at most 1,024. Only for `standing` objects, and without
   * `pivot`, `scale`, `rotation`, `glow`, `contact`, `showThrough`,
   * `hiddenLine` or `doubleDraw`. An object of several tiles draws strip by
   * strip, as pictures do, so a long wall is best one object a tile.
   */
  readonly faces?: readonly FaceInput[];
  /**
   * Draws walls, roofs or rock described by their shape, in this order and
   * before any `faces`. They become faces, which count towards the 1,024 and
   * have the same rules.
   */
  readonly shapes?: readonly ShapeInput[];
  /**
   * The kind of surface this is for what lies on the world, a name given to
   * `World.setCoverKinds` before; bare by default. Only for ground without `water`,
   * and for objects with `faces` or `shapes`, that take light. Of those faces,
   * upright ones and those that look down stay bare.
   */
  readonly cover?: string;
}

/** The lines that `WorldObjectInput.hiddenLine` shows. */
export interface HiddenLineInput {
  /** The line at the edge of the art. */
  readonly color: Color;
  /** A second line right inside the first, such as a dark one that sets off a pale one; none by default. */
  readonly inner?: Color;
  /**
   * How thick each line is, 0 to 16, in art pixels of the world whatever the
   * object's `scale`; 1 by default. It is rounded to whole pixels of the screen,
   * and is at least one.
   */
  readonly width?: number;
  /**
   * How much of the light on the object and of the fog's `tint` they take, from 0,
   * where they shine, by default, to 1. The fog's `grayscale` does not change them.
   */
  readonly light?: number;
}

/** Changes to an object; a field given as `undefined` goes back to its default. */
export type WorldObjectChanges = Partial<Pick<WorldObjectInput, 'tile' | 'anchor'>> & {
  readonly [Field in Exclude<keyof WorldObjectInput, 'id' | 'tile' | 'anchor'>]?:
    | WorldObjectInput[Field]
    | undefined;
};

/** Tile x, tile y and up. */
export type Point3 = readonly [number, number, number];
/** One value for each corner of a face. */
export type Corners<T> = readonly [T, T, T, T];

/** One flat face of an object, such as a side of a wall, drawn from either side. */
export interface FaceInput {
  readonly texture: TextureIdentity;
  readonly frame?: TextureRect;
  /**
   * Four corners in order around the face: x and y in tiles from the first
   * corner of the object's tile, up to 64 away, and art pixels above its base.
   * A triangle repeats a corner.
   */
  readonly corners: Corners<Point3>;
  /** Texture coordinates of the corners, 0 to 1; outside that it is transparent. */
  readonly uvs: Corners<Point>;
  /**
   * The way it looks, along tile x, tile y and up, which the world's
   * `slopeLight` shades it by; unshaded by default.
   */
  readonly normal?: Point3;
  /** Instead, one for each corner: faces that share them look round. */
  readonly normals?: Corners<Point3>;
  /** Brightness at each corner, 0 to 2; 1 by default. */
  readonly shade?: Corners<number>;
  /** Opacity, times the object's own; 1 by default. */
  readonly alpha?: number;
  /**
   * The tile whose light it shows in a lit world, from the object's tile, −8 to
   * 8; its own by default. A wall on the line between two tiles shows the light
   * of the one it faces. An object on an unseen tile still shows no face.
   */
  readonly lightTile?: Point;
  /**
   * It is the top of a wall. The higher it lies in its storey, the less the
   * walls of its own level shade it from the sky: at the storey's top, not at
   * all. `false` by default; shapes mark the tops of their walls. What lies on it
   * depends on the side of its tile that it stands on: `south`, which `true` also
   * means, towards y + 1, or `east` towards x + 1.
   */
  readonly wallTop?: boolean | 'south' | 'east';
}

/**
 * Lights a world. A colour of 1 shows art as it was drawn and 0.5 at half its
 * brightness; lights add up the way light does.
 */
export interface LightingInput {
  /** The light everywhere, each channel 0 to 2; 1 by default. */
  readonly ambient?: readonly [number, number, number];
  /** Samples along each side of a tile, 2 to 4 (the default). */
  readonly steps?: number;
  /** How much weaker lights are high above the ground, 0 to 1; 0.5 by default. */
  readonly fade?: number;
  /** The height at which `fade` is complete, in art pixels; 96 by default. */
  readonly fadeHeight?: number;
  /**
   * How many art pixels are as high as a tile is wide. Lights then reach other
   * levels too, through what their floors leave open. 0, the default, keeps
   * each light on its own level. About 0.6 of `tileWidth` suits isometric art.
   */
  readonly tileHeight?: number;
  /** The brightest a channel gets, above 0 to 2; 1.25 by default. */
  readonly maximum?: number;
  /**
   * Upright faces take no light from behind them, so a lamp in a room does not
   * brighten the outside of its walls through a window. It counts for faces
   * that show the light of the tile right in front of them, as the outsides of
   * walls and blocks in `shapes` do. `false` by default.
   */
  readonly facing?: boolean;
}

/**
 * The sky, which lights what it can reach through the walls and floors of every
 * level. It needs `setLighting` with a `tileHeight`. Its light adds to
 * `ambient`.
 */
export interface SkyInput {
  /** The light of the whole sky on open ground, each channel 0 to 2; none by default. */
  readonly open?: readonly [number, number, number];
  /** Suns and moons, at most 4. */
  readonly lights?: readonly SkyLightInput[];
  /** How high walls stand on the highest level, in art pixels; 64 by default. */
  readonly wallHeight?: number;
}

/** A sun or a moon. */
export interface SkyLightInput {
  /** Where it stands: along tile x, tile y and up, of any length. It lights nothing below the horizon. */
  readonly toward: readonly [number, number, number];
  /** Where it stands next; its shadows are worked out ahead while `blend` is 0. */
  readonly next?: readonly [number, number, number];
  /** How much of its light already comes from `next`, 0 (the default) to 1. */
  readonly blend?: number;
  /** Its light where nothing stops it, each channel 0 to 4. */
  readonly color: readonly [number, number, number];
  /** How soft the edges of its shadows are, 0 to 1; 0.05 by default. */
  readonly softness?: number;
}

/** A light. */
export interface LightInput {
  /** In tiles; the middle of tile [3, 4] is [3.5, 4.5]. */
  readonly position: Point;
  readonly level?: number;
  /** Art pixels above its level, 0 to 4,096; 16 by default. Counts with `tileHeight` only. */
  readonly height?: number;
  /** How far it reaches in tiles, above 0 to 32. */
  readonly radius: number;
  /** The light at its centre, each channel 0 to 4. */
  readonly color: readonly [number, number, number];
  /** How soft the edges of its shadows are: its source's radius in tiles, 0 to 2; 0.25 by default. */
  readonly softness?: number;
  /** Makes it waver, losing up to `depth` (0 to 1) of its light every `millis`. */
  readonly flicker?: { readonly depth: number; readonly millis: number };
}

/** What stops light on a rectangle of tiles, from 0, nothing, to 255, all of it. */
export interface WallsInput {
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
  /** Row by row, whole tiles; those at 255 are solid unless they are round. None when absent. */
  readonly bodies?: ArrayLike<number>;
  /**
   * Row by row, four numbers a tile: thin walls along its sides towards lower
   * y, higher x, higher y and lower x. None when absent.
   */
  readonly sides?: ArrayLike<number>;
  /**
   * Row by row, the floor under each tile, which is also the roof of the level
   * below. Counts with `tileHeight` only. None when absent.
   */
  readonly floors?: ArrayLike<number>;
  /**
   * Row by row, how far each body reaches from the middle of its tile, in 32nds
   * of a tile up to 8: a round post, such as a tree's trunk or a pillar, whose
   * soft shadow leaves the rest of the tile lit. 0, the default, for a body that
   * fills its tile.
   */
  readonly rounds?: ArrayLike<number>;
}

/** How much ambient light reaches a rectangle of tiles; all of it reaches the others. */
export interface AmbientInput {
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
  /** Row by row, red, green and blue shares of a tile, 0 to 255. */
  readonly tiles: ArrayLike<number>;
}

/** Shades terrain by its slope. */
export interface SlopeLightInput {
  /** 0 is off, 1 shades fully. */
  readonly strength: number;
  /** Where the light comes from along tile x, tile y and up; up is above 0. */
  readonly toward?: readonly [number, number, number];
}

/** A storey above or below level 0. */
export interface LevelInput {
  /** Height units added to everything on it; never less than the level below's. */
  readonly elevation: number;
  /** Its own terrain, relative to `elevation`; flat when absent. */
  readonly heights?: HeightsInput;
}

/**
 * One picture that lies over many tiles of ground and repeats both ways, so
 * that its pattern runs on from tile to tile.
 *
 * It is drawn as the ground looks on screen. In an isometric world, tile (0, 0)
 * is the diamond with its back corner at the picture's top left corner, half
 * of it therefore over the left edge, where the picture goes on at its right
 * one. In a top-down world, its square starts there. The picture's width and
 * height must be whole numbers of tiles.
 */
export interface GroundPictureInput {
  readonly texture: TextureIdentity;
  /** The part of the texture that is the picture; all of it when absent. */
  readonly frame?: TextureRect;
  /**
   * The width and height of one tile in the picture's own pixels: those of the
   * projection's for art at its size, twice those for art with twice the
   * detail. Draw that with `linear` sampling or at zooms from 2.
   */
  readonly tile: Point;
  /** Factors for red, green and blue, 0 to 2; 1 by default. The brightest stays at white. */
  readonly tint?: readonly [number, number, number];
  /**
   * Turns the picture left to right, so that lines in it run the other way, and
   * tile (0, 0) starts at its top right corner; false by default.
   */
  readonly mirrored?: boolean;
}

/** What the viewer knows of a rectangle of tiles. Tiles outside it are visible. */
export interface FogInput {
  readonly origin: Point;
  readonly width: number;
  readonly height: number;
  /** Row by row: 0 never seen, 1 seen before, 2 visible. */
  readonly tiles: ArrayLike<number>;
}

/** How tiles seen before look. */
export interface FogStyleInput {
  readonly tint?: readonly [number, number, number];
  /** The least greyscale, 0 to 1. */
  readonly grayscale?: number;
}

/** Fog with a soft round clearing in it, over the finished world. */
export interface RoundFogInput extends FogStyleInput {
  /** The middle of the clearing in tiles, usually where the camera looks. */
  readonly center: Point;
  /** How far around the middle nothing changes, in tiles. */
  readonly clear: number;
  /** From how far on all of the fog shows, in tiles; more than `clear` and at most 256. */
  readonly reach: number;
}

export interface CutawayInput {
  /** The tile to uncover, usually the player's. */
  readonly tile: Point;
  readonly level?: number;
  /** How much of what covers it still shows; 0 (the default) hides it. */
  readonly opacity?: number;
}

export interface WorldOptions {
  readonly projection: Projection;
  readonly camera?: CameraInput;
  readonly clearColor?: Color;
  readonly stretch?: StretchInput;
  readonly slopeLight?: SlopeLightInput;
  readonly lighting?: LightingInput;
  readonly sky?: SkyInput;
  readonly bloom?: BloomInput;
  readonly grade?: GradeInput;
  /** Ranks below this draw before every other object in top-down views. */
  readonly groundRanks?: number;
  readonly effectStyle?: EffectStyleInput;
  /** See `World.setCutAtFloors`. */
  readonly cutAtFloors?: boolean;
}

const HEAD_WORDS = 53;
const FRAME_WORDS = 17;
const FACE_WORDS = 38 + FRAME_WORDS;
const MAXIMUM_FACES = 1_024;
const MAXIMUM_LIGHT_TILE = 8;
const NO_GROUND = -0x8000_0000;
const FLAG_PICKABLE = 1;
const FLAG_DOUBLE_DRAW = 1 << 1;
const FLAG_GLOW = 1 << 2;
const FLAG_STANDING = 1 << 3;
const FLAG_OVERHEAD = 1 << 6;
const FLAG_UNDERFOOT = 1 << 13;
const FLAG_CLIFF = 1 << 7;
const FLAG_EMISSIVE = 1 << 8;
const FLAG_SHADOW = 1 << 9;
const FLAG_CONTACT = 1 << 10;
const FLAG_WATER = 1 << 11;
const FLAG_PIVOTS = 1 << 12;
const FLAG_HIDDEN_LINE = 1 << 14;
const FLAG_HIDES_NOTHING = 1 << 15;
const FLAG_PICTURE = 1 << 16;
const PIVOT_WORDS = 2;
const MAXIMUM_PIVOT = 16_384;
const MAXIMUM_LINE_WIDTH = 16;
const NO_COLOR: Color = [0, 0, 0, 0];
const MODES = { loop: 0, 'ping-pong': 1 << 4, once: 2 << 4 } as const;
const RULES = { mean: 0, max: 1, min: 2 } as const;
const MAXIMUM_FRAMES = 1_024;
const MAXIMUM_TILES = 1 << 22;
const WALL_TOPS = { south: 1, east: 2 };
const FLAT: HeightsInput = { origin: [0, 0], width: 0, height: 0, values: [] };
const MAXIMUM_TILE = 2 ** 40;
const ORIGIN: Point = [0, 0];
const ONE: Point = [1, 1];
const NO_TINT = [1, 1, 1] as const;
const NO_NORMAL: Point3 = [0, 0, 0];
const NO_SHADE: Corners<number> = [1, 1, 1, 1];

function finite(value: unknown, name: string): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) {
    throw new TilewrightError('invalid-argument', `${name} must be a finite number`);
  }
  return value;
}

function triple(values: readonly number[], name: string): [number, number, number] {
  const [red, green, blue] = values;
  return [finite(red, name), finite(green, name), finite(blue, name)];
}

function levelNumber(value: number): number {
  return integer(value, 'level', -0x8000, 0x7fff);
}

/** A height field's origin, size and heights, as the bindings take them. */
function heightsArguments(heights: HeightsInput): [number, number, number, number, Int32Array] {
  const [x, y, width, height] = rectangle(heights, heights.values.length, 'values');
  const values = new Int32Array(width * height);
  for (let tile = 0; tile < values.length; tile += 1) {
    const value = heights.values[tile] as number | null;
    // A number that is its own 32 bits is a whole one in range, which is
    // quick to see; anything else is looked at properly.
    if (value !== null && (typeof value !== 'number' || (value | 0) !== value || value === NO_GROUND)) {
      integer(value, 'height', NO_GROUND + 1, 0x7fff_ffff);
    }
    values[tile] = value ?? NO_GROUND;
  }
  return [x, y, width, height, values];
}

/** Copies `count` whole numbers from 0 to `highest`, each of them checked. */
function bytes(from: ArrayLike<number>, count: number, name: string, highest: number): Uint8Array {
  const into = new Uint8Array(count);
  for (let at = 0; at < count; at += 1) {
    const value = from[at] as number;
    // Quick to see for the numbers that pass; `integer` names what is wrong.
    if (typeof value !== 'number' || (value & 0xff) !== value || value > highest) integer(value, name, 0, highest);
    into[at] = value;
  }
  return into;
}

/** Checks a rectangle of tiles holding `length` entries. */
function rectangle(
  input: { readonly origin: Point; readonly width: number; readonly height: number },
  length: number,
  name: string,
): [number, number, number, number] {
  const width = integer(input.width, 'width', 0, U32_MAX);
  const height = integer(input.height, 'height', 0, U32_MAX);
  const [x, y] = [finite(input.origin[0], 'origin x'), finite(input.origin[1], 'origin y')];
  if (length !== width * height) {
    throw new TilewrightError('invalid-argument', `${name} must hold ${width * height} entries`);
  }
  if (length > MAXIMUM_TILES) {
    throw new TilewrightError('limit-exceeded', `${name} holds too many tiles`);
  }
  return [x, y, width, height];
}

function choice<T extends object>(table: T, value: string, name: string): T[keyof T] {
  if (!Object.hasOwn(table, value)) {
    throw new TilewrightError('invalid-argument', `unknown ${name} ${value}`);
  }
  return table[value as keyof T];
}

/** A number from 0 to `highest`. */
function upTo(value: unknown, name: string, highest: number): number {
  const number = finite(value, name);
  if (number < 0 || number > highest) {
    throw new TilewrightError('invalid-argument', `${name} must be from 0 to ${highest}`);
  }
  return number;
}

/** Writes an object's hidden line. */
function writeLine(floats: Float32Array, base: number, line: HiddenLineInput): void {
  const { color, inner = NO_COLOR, width = 1, light = 0 } = line;
  writeNumbers(floats, base, color, 4, 'hiddenLine color');
  writeNumbers(floats, base + 4, inner, 4, 'hiddenLine inner');
  for (let at = 0; at < 8; at += 1) upTo(floats[base + at], at < 4 ? 'hiddenLine color' : 'hiddenLine inner', 1);
  floats[base + 8] = upTo(width, 'hiddenLine width', MAXIMUM_LINE_WIDTH);
  floats[base + 9] = upTo(light, 'hiddenLine light', 1);
}

/** Writes a pivot, or twice NaN where a frame has none. */
function writePivot(floats: Float32Array, base: number, pivot: Point | undefined): void {
  if (pivot === undefined) {
    floats.fill(Number.NaN, base, base + PIVOT_WORDS);
    return;
  }
  writeNumbers(floats, base, pivot, PIVOT_WORDS, 'pivot');
  if (!(Math.abs(floats[base]) <= MAXIMUM_PIVOT && Math.abs(floats[base + 1]) <= MAXIMUM_PIVOT)) {
    throw new TilewrightError(
      'invalid-argument',
      `pivot must be two numbers from -${MAXIMUM_PIVOT} to ${MAXIMUM_PIVOT}`,
    );
  }
}

/** Packs one object with the number of its kind of cover; `docs/WEB.md` documents the record. */
function encode(object: WorldObjectInput, projection: Projection, cover: number): Uint8Array {
  const { animation, glow, faces = [], shapes = [] } = object;
  // Faces are drawn instead of a texture, but the record always names one.
  const solid = shapeTexture(shapes[0]) ?? faces[0]?.texture;
  const texture = object.texture ?? (animation ? undefined : solid);
  const { picture } = object;
  const named = [object.texture, animation, picture, solid].filter((art) => art !== undefined);
  if (named.length !== 1) {
    throw new TilewrightError(
      'invalid-argument',
      'an object needs one of a texture, an animation, a picture, or shapes or faces',
    );
  }
  if (picture !== undefined && object.anchor !== 'ground') {
    throw new TilewrightError('invalid-argument', 'only ground takes a picture');
  }
  if (object.texture === undefined && object.frame !== undefined) {
    throw new TilewrightError('invalid-argument', 'only a texture takes a frame here');
  }
  if (object.texture === undefined && object.pivot !== undefined) {
    throw new TilewrightError(
      'invalid-argument',
      'only a texture takes a pivot here; the frames of an animation have their own',
    );
  }
  const own = {
    texture: texture as TextureIdentity,
    ...(object.frame && { frame: object.frame }),
    pivot: object.pivot,
  };
  const frames: readonly FrameInput[] = picture === undefined ? (animation?.frames ?? [own]) : [];
  if (frames.length > MAXIMUM_FRAMES) {
    throw new TilewrightError('limit-exceeded', `an animation holds at most ${MAXIMUM_FRAMES} frames`);
  }
  if (object.anchor !== 'ground' && object.anchor !== 'standing') {
    throw new TilewrightError('invalid-argument', `unknown anchor ${String(object.anchor)}`);
  }
  const { hiddenLine, hides = true } = object;
  if (typeof hides !== 'boolean') {
    throw new TilewrightError('invalid-argument', 'hides must be true or false');
  }
  if (object.anchor === 'ground' && (hiddenLine || !hides)) {
    throw new TilewrightError('invalid-argument', `only standing objects take ${hiddenLine ? 'a hiddenLine' : 'hides'}`);
  }
  if (hiddenLine && object.showThrough) {
    throw new TilewrightError('invalid-argument', 'an object takes a hiddenLine or showThrough, not both');
  }
  if (hiddenLine && faces.length + shapes.length > 0) {
    throw new TilewrightError('invalid-argument', 'an object with shapes or faces takes no hiddenLine');
  }
  if (cover > 0) {
    if (object.anchor === 'standing' && faces.length + shapes.length === 0) {
      throw new TilewrightError('invalid-argument', 'a standing object takes cover only with shapes or faces');
    }
    if (object.water || object.emissive) {
      throw new TilewrightError('invalid-argument', `an object takes cover or ${object.water ? 'water' : 'emissive'}, not both`);
    }
  }
  const pivots = frames.some((frame) => frame.pivot !== undefined) ? frames : [];
  if (pivots.length > 0 && object.anchor === 'ground' && projection.kind === 'top-down') {
    throw new TilewrightError(
      'invalid-argument',
      'top-down ground is stretched over its footprint and takes no pivot',
    );
  }
  const records: readonly FrameInput[] = object.cliff ? [...frames, object.cliff] : frames;
  if (faces.length > MAXIMUM_FACES) {
    throw new TilewrightError('limit-exceeded', `an object holds at most ${MAXIMUM_FACES} faces`);
  }
  const packed = packShapes(shapes, projection);
  const pivotBase = HEAD_WORDS + records.length * FRAME_WORDS;
  const faceBase = pivotBase + pivots.length * PIVOT_WORDS;
  const end = faceBase + faces.length * FACE_WORDS;
  const words = new Uint32Array(end + packed.length);
  words.set(packed, end);
  const floats = new Float32Array(words.buffer);
  const view = new DataView(words.buffer);
  words[0] = integer(object.id, 'id', 1, U32_MAX);
  words[1] =
    ((object.pickable ?? true) ? FLAG_PICKABLE : 0) |
    (object.doubleDraw ? FLAG_DOUBLE_DRAW : 0) |
    (glow ? FLAG_GLOW : 0) |
    (object.anchor === 'standing' ? FLAG_STANDING : 0) |
    (object.overhead ? FLAG_OVERHEAD : 0) |
    (object.underfoot ? FLAG_UNDERFOOT : 0) |
    (object.cliff ? FLAG_CLIFF : 0) |
    (object.emissive ? FLAG_EMISSIVE : 0) |
    (object.shadow ? FLAG_SHADOW : 0) |
    (object.contact ? FLAG_CONTACT : 0) |
    (object.water ? FLAG_WATER : 0) |
    (pivots.length > 0 ? FLAG_PIVOTS : 0) |
    (hiddenLine ? FLAG_HIDDEN_LINE : 0) |
    (hides ? 0 : FLAG_HIDES_NOTHING) |
    (picture === undefined ? 0 : FLAG_PICTURE) |
    choice(MODES, animation?.mode ?? 'loop', 'animation mode');
  const subLayer = integer(object.subLayer ?? 0, 'subLayer', -0x8000, 0x7fff);
  words[2] = integer(object.rank ?? 0, 'rank', 0, 0xffff) | (subLayer << 16);
  const footprint = object.footprint ?? ONE;
  words[3] =
    integer(footprint[0], 'footprint width', 1, 0xffff) |
    (integer(footprint[1], 'footprint height', 1, 0xffff) << 16);
  words[4] = integer(object.z ?? 0, 'z', -0x8000_0000, 0x7fff_ffff);
  words[5] = integer(animation?.phaseMillis ?? 0, 'phaseMillis', 0, U32_MAX);
  view.setFloat64(24, integer(object.tile[0], 'tile x', -MAXIMUM_TILE, MAXIMUM_TILE), true);
  view.setFloat64(32, integer(object.tile[1], 'tile y', -MAXIMUM_TILE, MAXIMUM_TILE), true);
  writeNumbers(floats, 10, object.offset ?? ORIGIN, 2, 'offset');
  writeNumbers(floats, 12, object.scale ?? ONE, 2, 'scale');
  floats[14] = finite(object.rotation ?? 0, 'rotation');
  floats[15] = finite(object.alpha ?? 1, 'alpha');
  writeNumbers(floats, 16, object.tint ?? NO_TINT, 3, 'tint');
  floats[19] = finite(object.grayscale ?? 0, 'grayscale');
  if (glow) {
    writeNumbers(floats, 20, glow.color, 4, 'glow color');
    floats[24] = finite(glow.radius, 'glow radius');
    words[25] = integer(glow.pulseMillis ?? 0, 'pulseMillis', 0, U32_MAX);
  }
  words[26] = picture === undefined ? frames.length : integer(picture, 'picture', 0, 0xffff);
  const surface = integer(object.surface ?? 0, 'surface', 0, 0xffff);
  words[27] = (levelNumber(object.level ?? 0) & 0xffff) | (surface << 16);
  if (object.shadow) {
    floats[28] = finite(object.shadow.height, 'shadow height');
    floats[29] = finite(object.shadow.radius ?? 0.35, 'shadow radius');
    floats[30] = finite(object.shadow.strength ?? 1, 'shadow strength');
  }
  if (object.contact) {
    floats[31] = finite(object.contact.radius ?? 0.35, 'contact radius');
    floats[32] = finite(object.contact.strength ?? 0.5, 'contact strength');
  }
  if (object.water) {
    const { size = 1, speed = 1, flow = [0, 0], ripple = 0.5, glint = 0.5 } = object.water;
    floats[33] = finite(size, 'water size');
    floats[34] = finite(speed, 'water speed');
    writeNumbers(floats, 35, flow, 2, 'water flow');
    floats[37] = finite(ripple, 'water ripple');
    floats[38] = finite(glint, 'water glint');
  }
  floats[39] = finite(object.showThrough ?? 0, 'showThrough');
  words[40] = faces.length;
  words[41] = shapes.length;
  if (hiddenLine) writeLine(floats, 42, hiddenLine);
  words[52] = cover;
  records.forEach((frame, index) => writeFrame(words, HEAD_WORDS + index * FRAME_WORDS, frame));
  pivots.forEach((frame, index) => writePivot(floats, pivotBase + index * PIVOT_WORDS, frame.pivot));
  faces.forEach((face, index) => {
    const base = faceBase + index * FACE_WORDS;
    if (face.normal && face.normals) {
      throw new TilewrightError('invalid-argument', 'a face takes a normal or normals, not both');
    }
    const { normal = NO_NORMAL, normals = [normal, normal, normal, normal] } = face;
    const lists: [readonly (readonly number[])[], number, number, string][] = [
      [face.corners, 0, 3, 'corners'],
      [face.uvs, 12, 2, 'uvs'],
      [normals, 20, 3, 'normals'],
    ];
    for (const [points, start, size, name] of lists) {
      if (points.length !== 4) {
        throw new TilewrightError('invalid-argument', `a face needs 4 ${name}`);
      }
      points.forEach((point, corner) => {
        writeNumbers(floats, base + start + corner * size, point, size, name);
      });
    }
    writeNumbers(floats, base + 32, face.shade ?? NO_SHADE, 4, 'shade');
    floats[base + 36] = finite(face.alpha ?? 1, 'face alpha');
    const [east, south] = face.lightTile ?? ORIGIN;
    view.setInt8((base + 37) * 4, integer(east, 'lightTile x', -MAXIMUM_LIGHT_TILE, MAXIMUM_LIGHT_TILE));
    view.setInt8((base + 37) * 4 + 1, integer(south, 'lightTile y', -MAXIMUM_LIGHT_TILE, MAXIMUM_LIGHT_TILE));
    const top = typeof face.wallTop === 'string' ? choice(WALL_TOPS, face.wallTop, 'wallTop') : Number(Boolean(face.wallTop));
    view.setInt8((base + 37) * 4 + 2, top);
    writeFrame(words, base + 38, { texture: face.texture, ...(face.frame && { frame: face.frame }) });
  });
  return new Uint8Array(words.buffer);
}

interface Changed {
  readonly input: WorldObjectInput;
  readonly record: Uint8Array;
}

/** New tiles of a level's land, on their way. */
interface LandPart {
  readonly level: number;
  /** Where the level's land and the tiles are. */
  readonly places: readonly number[];
  readonly tiles: Uint8Array;
}

function fogStyleValues(style: FogStyleInput): [number, number, number, number] {
  const [red, green, blue] = style.tint ?? [0.5, 0.5, 0.55];
  return [finite(red, 'tint'), finite(green, 'tint'), finite(blue, 'tint'), finite(style.grayscale ?? 0.6, 'grayscale')];
}

/**
 * A tile world kept between frames, made by `TilewrightRenderer.world`.
 *
 * Changes collect here until `TilewrightRenderer.submitWorld` applies them
 * together. If they are refused, all of them are dropped and the world is as
 * it was after the last successful submit, or as it was made. When
 * the error is `busy`, the changes are kept for the next submit instead.
 */
export class World {
  #camera: Required<CameraInput> = { center: ORIGIN, zoom: 1, sampling: 'nearest' };
  #projection: Projection;
  #objects = new Map<number, WorldObjectInput>();
  /** Per ID, the changed object, or null where it was removed. */
  #changes = new Map<number, Changed | null>();
  #cleared = false;
  #size = 0;
  /** Objects on their way out, which a submit may do without. */
  readonly #ghosts = new Set<number>();
  /** Settings to send, by name, so the last of each wins. */
  #settings = new Map<string, (world: WebWorld) => void>();
  /** By effect: the numbers of its step, and the clock of its end. */
  #moves = new Map<number, number[]>();
  #ends = new Map<number, number>();
  /** The settings the world was made with, until a submit has sent them. */
  #initial: ReadonlyMap<string, (world: WebWorld) => void>;
  /** What lies, on what and how it looks. */
  #cover = CoverState.none;
  /** Parts of land, in the order in which they lie over what the levels have. */
  #landParts: LandPart[] = [];
  #sent: { camera: Required<CameraInput>; projection: Projection; cover: CoverState };

  /** Stands for the renderer that made it. */
  #maker: object | undefined;

  /** Use `TilewrightRenderer.world`; a world made here belongs to no renderer. */
  constructor(options: WorldOptions) {
    this.#projection = options.projection;
    this.setProjection(options.projection);
    this.setCamera(options.camera ?? { center: ORIGIN });
    this.#sent = { camera: this.#camera, projection: this.#projection, cover: this.#cover };
    if (options.clearColor !== undefined) {
      this.setClearColor(options.clearColor);
    }
    if (options.stretch !== undefined) {
      this.setStretch(options.stretch);
    }
    if (options.slopeLight !== undefined) {
      this.setSlopeLight(options.slopeLight);
    }
    if (options.lighting !== undefined) {
      this.setLighting(options.lighting);
    }
    if (options.sky) {
      this.setSky(options.sky);
    }
    if (options.bloom) {
      this.setBloom(options.bloom);
    }
    if (options.grade) {
      this.setGrade(options.grade);
    }
    if (options.groundRanks !== undefined) {
      this.setGroundRanks(options.groundRanks);
    }
    if (options.effectStyle !== undefined) {
      this.setEffectStyle(options.effectStyle);
    }
    if (options.cutAtFloors !== undefined) {
      this.setCutAtFloors(options.cutAtFloors);
    }
    this.#initial = new Map(this.#settings);
  }

  /** The number of objects, counting changes not yet submitted. */
  get size(): number {
    return this.#size;
  }

  /** An object as last put or updated, counting changes not yet submitted. */
  get(id: number): WorldObjectInput | undefined {
    const change = this.#changes.get(id);
    if (change !== undefined) {
      return change?.input;
    }
    return this.#cleared ? undefined : this.#objects.get(id);
  }

  /** Adds an object, or replaces the one with its ID. Do not change its arrays afterwards. */
  put(object: WorldObjectInput): this {
    const input = Object.freeze({ ...object });
    const record = encode(input, this.#projection, this.#cover.kind(input.cover));
    if (this.get(input.id) === undefined) {
      if (this.#size >= MAXIMUM_QUADS) {
        throw new TilewrightError('limit-exceeded', `a world holds at most ${MAXIMUM_QUADS} objects`);
      }
      this.#size += 1;
    }
    this.#changes.set(input.id, { input, record });
    return this;
  }

  /**
   * Changes some fields of an object, such as its `tile` or `offset`. A field
   * given as `undefined` goes back to its default, so `{ pivot: undefined }`
   * takes the pivot away; only `tile` and `anchor` have none. A new `texture` keeps the old `frame` and `pivot`
   * unless they are given too.
   */
  update(id: number, changes: WorldObjectChanges): this {
    const object = this.get(id);
    if (object === undefined) {
      throw new TilewrightError('invalid-argument', `the world has no object ${id}`);
    }
    return this.put({ ...object, ...changes, id });
  }

  /** Removes an object; returns whether the world had it. */
  remove(id: number): boolean {
    const had = this.get(id) !== undefined;
    if (had) {
      this.#changes.set(id, null);
      this.#size -= 1;
    }
    this.#ghosts.delete(id);
    return had;
  }

  /** Removes every object. Heights and settings stay. */
  clear(): this {
    this.#cleared = true;
    this.#changes.clear();
    this.#ghosts.clear();
    this.#size = 0;
    return this;
  }

  /**
   * `camera` with its centre moved to the nearest whole pixel of the screen, by half a pixel
   * at most along each axis, but for rounding, for this world's projection and that zoom.
   *
   * Everything in the view then moves together, and the world keeps most of what it made for the
   * last frame, which takes much less time than any other camera. Use the returned centre for
   * whatever is placed over the view, such as names, too.
   */
  onWholePixels(camera: CameraInput): CameraInput {
    // The renderer holds the zoom in 32 bits.
    const zoom = Math.fround(finite(camera.zoom ?? 1, 'zoom'));
    // As the renderer snaps edges: what lies between two pixels but for rounding always goes the same way.
    const whole = (world: number): number => Math.floor(Math.floor(world * zoom * 1024 + 0.5) / 1024 + 0.5) / zoom;
    const [u, v] = camera.center;
    const tiles = this.#projection;
    let center: Point;
    if (tiles.kind === 'isometric') {
      const [half, tall] = [tiles.tileWidth / 2, tiles.tileHeight / 2];
      const [x, y] = [whole((u - v) * half) / half, whole((u + v) * tall) / tall];
      center = [(x + y) / 2, (y - x) / 2];
    } else {
      center = [whole(u * tiles.tileSize) / tiles.tileSize, whole(v * tiles.tileSize) / tiles.tileSize];
    }
    return { ...camera, center: center.every(Number.isFinite) ? center : camera.center };
  }

  setCamera(camera: CameraInput): this {
    const sampling = camera.sampling ?? 'nearest';
    if (sampling !== 'nearest' && sampling !== 'linear') {
      throw new TilewrightError('invalid-argument', `unknown sampling ${String(sampling)}`);
    }
    const center: Point = [finite(camera.center[0], 'center x'), finite(camera.center[1], 'center y')];
    this.#camera = Object.freeze({
      center,
      zoom: finite(camera.zoom ?? 1, 'zoom'),
      sampling,
    });
    return this;
  }

  setProjection(projection: Projection): this {
    if (projection.kind === 'isometric') {
      integer(projection.tileWidth, 'tileWidth', 1, 1_024);
      integer(projection.tileHeight, 'tileHeight', 1, 1_024);
    } else if (projection.kind === 'top-down') {
      integer(projection.tileSize, 'tileSize', 1, 1_024);
    } else {
      throw new TilewrightError('invalid-argument', 'unknown projection');
    }
    const before = tilesWord(this.#projection);
    this.#projection = Object.freeze({ ...projection });
    if (tilesWord(projection) === before) {
      return this;
    }
    // Shapes are built for the projection.
    const kept = this.#cleared ? [] : [...this.#objects.keys()];
    for (const id of new Set([...kept, ...this.#changes.keys()])) {
      const object = this.get(id);
      if (object?.shapes?.length) {
        this.put(object);
      }
    }
    return this;
  }

  /** Replaces the terrain heights. */
  setHeights(heights: HeightsInput): this {
    const values = heightsArguments(heights);
    this.#settings.set('heights', (world) => world.setHeights(...values));
    return this;
  }

  /**
   * Adds or replaces a level above (positive) or below (negative) level 0,
   * or removes it with `null`. Every object's level must exist when the
   * changes are submitted.
   */
  setLevel(level: number, input: LevelInput | null): this {
    levelNumber(level);
    if (level === 0) {
      throw new TilewrightError('invalid-argument', 'level 0 takes its heights from setHeights');
    }
    if (input === null) {
      this.#settings.set(`level ${level}`, (world) => world.removeLevel(level));
      return this;
    }
    const elevation = integer(input.elevation, 'elevation', -0x8000_0000, 0x7fff_ffff);
    const values = heightsArguments(input.heights ?? FLAT);
    this.#settings.set(`level ${level}`, (world) => world.setLevel(level, elevation, ...values));
    return this;
  }

  /**
   * Adds or replaces more ground over a level's own, such as a bridge, or
   * removes it with `null`. `surface` is its number, from 1 up; a higher one
   * draws later, so it should lie higher. Heights are relative to the level's
   * elevation. The surface lies only where it has a height, so ground may
   * not be put on its other tiles. Every object's surface must exist when the
   * changes are submitted.
   */
  setSurface(level: number, surface: number, heights: HeightsInput | null): this {
    levelNumber(level);
    integer(surface, 'surface', 1, 0xffff);
    const key = `surface ${level} ${surface}`;
    if (heights === null) {
      this.#settings.set(key, (world) => world.removeSurface(level, surface));
      return this;
    }
    const values = heightsArguments(heights);
    this.#settings.set(key, (world) => world.setSurface(level, surface, ...values));
    return this;
  }

  /**
   * Adds or replaces a picture that ground shows by its `picture`, or removes
   * it with `null`. A new picture under the same number changes all of its
   * ground at once, without sending any of it again: the same art at half the
   * size when the camera moves away, say. The pictures that ground names must
   * exist when the changes are submitted.
   */
  setGroundPicture(number: number, picture: GroundPictureInput | null): this {
    integer(number, 'picture', 0, 0xffff);
    const key = `picture ${number}`;
    if (picture === null) {
      this.#settings.set(key, (world) => world.removeGroundPicture(number));
      return this;
    }
    const { texture, frame, mirrored = false } = picture;
    if (typeof mirrored !== 'boolean') {
      throw new TilewrightError('invalid-argument', 'mirrored must be a boolean');
    }
    const words = new Uint32Array(FRAME_WORDS);
    writeFrame(words, 0, { texture, ...(frame && { frame }) });
    const record = new Uint8Array(words.buffer);
    const width = integer(picture.tile[0], 'tile width', 1, U32_MAX);
    const height = integer(picture.tile[1], 'tile height', 1, U32_MAX);
    const tint = triple(picture.tint ?? NO_TINT, 'tint');
    this.#settings.set(key, (world) => world.setGroundPicture(number, record, width, height, ...tint, mirrored));
    return this;
  }

  /** Sets what the viewer knows of a level; `null` makes all of it visible. */
  setFog(level: number, fog: FogInput | null): this {
    levelNumber(level);
    if (fog === null) {
      this.#settings.set(`fog ${level}`, (world) => world.removeFog(level));
      return this;
    }
    const place = rectangle(fog, fog.tiles.length, 'tiles');
    const tiles = bytes(fog.tiles, place[2] * place[3], 'tile', 2);
    this.#settings.set(`fog ${level}`, (world) => world.setFog(level, ...place, tiles));
    return this;
  }

  /** Sets how tiles seen before look: dimmed and partly grey by default. */
  setFogStyle(style: FogStyleInput): this {
    const values = fogStyleValues(style);
    this.#settings.set('fogStyle', (world) => world.setFogStyle(...values));
    return this;
  }

  /**
   * Fades the finished world around a circle on the ground, on every level
   * alike, into the look of `tint` and `grayscale`; `null` turns it off. Moving
   * it costs next to nothing, so it can follow the camera on every frame.
   */
  setRoundFog(fog: RoundFogInput | null): this {
    if (fog === null) {
      this.#settings.set('roundFog', (world) => world.removeRoundFog());
      return this;
    }
    const [x, y] = [finite(fog.center[0], 'fog x'), finite(fog.center[1], 'fog y')];
    const [clear, reach] = [finite(fog.clear, 'clear'), finite(fog.reach, 'reach')];
    const style = fogStyleValues(fog);
    this.#settings.set('roundFog', (world) => world.setRoundFog(x, y, clear, reach, ...style));
    return this;
  }

  /**
   * Opens whatever covers a tile: the connected floor or roof above it and
   * the walls on it. `null` closes it. Nothing opens if nothing covers the
   * tile, so a page can follow its player with this every step.
   */
  setCutaway(cutaway: CutawayInput | null): this {
    if (cutaway === null) {
      this.#settings.set('cutaway', (world) => world.removeCutaway());
      return this;
    }
    const [x, y] = [finite(cutaway.tile[0], 'tile x'), finite(cutaway.tile[1], 'tile y')];
    const level = levelNumber(cutaway.level ?? 0);
    const opacity = finite(cutaway.opacity ?? 0, 'opacity');
    this.#settings.set('cutaway', (world) => world.setCutaway(x, y, level, opacity));
    return this;
  }

  /** Shades slopes by how they face a distant light; level ground keeps its brightness. */
  setSlopeLight(light: SlopeLightInput): this {
    const strength = finite(light.strength, 'strength');
    const [x, y, up] = (light.toward ?? [-0.5, 0.5, 1]).map((value) => finite(value, 'toward')) as [
      number,
      number,
      number,
    ];
    this.#settings.set('slopeLight', (world) => world.setSlopeLight(strength, x, y, up));
    return this;
  }

  /**
   * Lights the world, or shows art as it was drawn with `null`. With light,
   * fog fades smoothly from tile to tile.
   */
  setLighting(lighting: LightingInput | null): this {
    if (lighting === null) {
      this.#settings.set('lighting', (world) => world.removeLighting());
      return this;
    }
    const color = triple(lighting.ambient ?? NO_TINT, 'ambient');
    const steps = integer(lighting.steps ?? 4, 'steps', 2, 4);
    const fade = finite(lighting.fade ?? 0.5, 'fade');
    const height = finite(lighting.fadeHeight ?? 96, 'fadeHeight');
    const tile = finite(lighting.tileHeight ?? 0, 'tileHeight');
    const maximum = finite(lighting.maximum ?? 1.25, 'maximum');
    const facing = lighting.facing ?? false;
    if (typeof facing !== 'boolean') {
      throw new TilewrightError('invalid-argument', 'facing must be a boolean');
    }
    this.#settings.set('lighting', (world) =>
      world.setLighting(...color, steps, fade, height, tile, maximum, facing),
    );
    return this;
  }

  /** Sets the sky; `null` takes it away. */
  setSky(sky: SkyInput | null): this {
    if (sky === null) {
      this.#settings.set('sky', (world) => world.removeSky());
      return this;
    }
    const open = triple(sky.open ?? [0, 0, 0], 'open');
    const wallHeight = finite(sky.wallHeight ?? 64, 'wallHeight');
    const lights = Float32Array.from(
      (sky.lights ?? []).flatMap((light) => [
        ...triple(light.toward, 'toward'),
        light.next ? 1 : 0,
        ...triple(light.next ?? [0, 0, 0], 'next'),
        finite(light.blend ?? 0, 'blend'),
        ...triple(light.color, 'color'),
        finite(light.softness ?? 0.05, 'softness'),
      ]),
    );
    this.#settings.set('sky', (world) => world.setSky(...open, wallHeight, lights));
    return this;
  }

  /**
   * Lets the bright parts of the world spread over what is around them; `null`
   * turns it off. The radius is in art pixels and follows the zoom.
   */
  setBloom(bloom: BloomInput | null): this {
    if (bloom === null) {
      this.#settings.set('bloom', (world) => world.removeBloom());
      return this;
    }
    const { threshold, strength, radius } = bloomValues(bloom);
    this.#settings.set('bloom', (world) => world.setBloom(threshold, strength, radius));
    return this;
  }

  /**
   * Changes the colours of the finished world, after its bloom; `null` turns it
   * off. It costs little to change every frame, to go from one mood to the next.
   */
  setGrade(grade: GradeInput | null): this {
    if (grade === null) {
      this.#settings.set('grade', (world) => world.removeGrade());
      return this;
    }
    const { tint, contrast, saturation } = gradeValues(grade);
    this.#settings.set('grade', (world) => world.setGrade(...tint, contrast, saturation));
    return this;
  }

  /** Adds or replaces the light with an ID of its own choosing, or removes it with `null`. */
  setLight(id: number, light: LightInput | null): this {
    integer(id, 'light id', 0, U32_MAX);
    if (light === null) {
      this.#settings.set(`light ${id}`, (world) => world.removeLight(id));
      return this;
    }
    const [x, y] = [finite(light.position[0], 'light x'), finite(light.position[1], 'light y')];
    const level = levelNumber(light.level ?? 0);
    const height = finite(light.height ?? 16, 'height');
    const radius = finite(light.radius, 'radius');
    const color = triple(light.color, 'color');
    const softness = finite(light.softness ?? 0.25, 'softness');
    const depth = finite(light.flicker?.depth ?? 0, 'flicker depth');
    const millis = light.flicker ? integer(light.flicker.millis, 'flicker millis', 1, U32_MAX) : 0;
    this.#settings.set(`light ${id}`, (world) =>
      world.setLight(id, x, y, level, height, radius, ...color, softness, depth, millis),
    );
    return this;
  }

  /**
   * Adds or replaces the particle effect with an ID of its own choosing, or
   * removes it at once with `null`. An effect that is replaced leaves nothing
   * behind; `moveEffect` takes one elsewhere.
   */
  setEffect(id: number, effect: PlacedEffectInput | null): this {
    integer(id, 'effect id', 0, U32_MAX);
    const send = effect === null ? (world: WebWorld) => world.removeEffect(id) : placeEffect(id, effect, this.#maker);
    this.#settings.set(`effect ${id}`, send);
    this.#moves.delete(id);
    this.#ends.delete(id);
    return this;
  }

  /**
   * Moves an effect at the clock of the next submit. What burns stays behind
   * where it was born, except for `carried` particles. An effect that the world
   * does not hold stays away.
   */
  moveEffect(id: number, move: EffectMoveInput): this {
    integer(id, 'effect id', 0, U32_MAX);
    this.#moves.set(id, moveNumbers(id, move, this.#moves.get(id)));
    return this;
  }

  /**
   * Ends an effect softly: from this clock on nothing more is born. Once the
   * rest has lived out, the world forgets the effect by itself. An earlier end
   * stays.
   */
  endEffect(id: number, clockMillis: number): this {
    integer(id, 'effect id', 0, U32_MAX);
    const end = integer(clockMillis, 'clockMillis', 0, Number.MAX_SAFE_INTEGER);
    this.#ends.set(id, Math.min(end, this.#ends.get(id) ?? end));
    return this;
  }

  /** Sets how much of every effect shows, and whether effects move. */
  setEffectStyle(style: EffectStyleInput): this {
    this.#settings.set('effectStyle', styleEffects(style));
    return this;
  }

  /** Sets what stops light on a level; `null` removes its walls. */
  setWalls(level: number, walls: WallsInput | null): this {
    levelNumber(level);
    if (walls === null) {
      this.#settings.set(`walls ${level}`, (world) => world.removeWalls(level));
      return this;
    }
    const { bodies, sides, floors, rounds } = walls;
    const count = bodies?.length ?? floors?.length ?? (sides ? Math.floor(sides.length / 4) : walls.width * walls.height);
    const place = rectangle(walls, count, 'bodies');
    if (sides !== undefined && sides.length !== count * 4) {
      throw new TilewrightError('invalid-argument', 'sides must have four numbers a tile');
    }
    if (floors !== undefined && floors.length !== count) {
      throw new TilewrightError('invalid-argument', 'floors must have one number a tile');
    }
    if (rounds !== undefined && rounds.length !== count) {
      throw new TilewrightError('invalid-argument', 'rounds must have one number a tile');
    }
    // Each tile takes six: its body, its four sides and its floor. A seventh says
    // how far round bodies reach, if there are any.
    const size = rounds ? 7 : 6;
    const tiles = new Uint8Array(count * size);
    const put = (from: ArrayLike<number> | undefined, each: number, first: number, name: string, most = 255) => {
      if (!from) return;
      for (let tile = 0; tile < count; tile += 1) {
        for (let part = 0; part < each; part += 1) {
          const value = from[tile * each + part] ?? 0;
          if (typeof value !== 'number' || (value & 0xff) !== value || value > most) integer(value, name, 0, most);
          tiles[tile * size + first + part] = value;
        }
      }
    };
    put(bodies, 1, 0, 'body');
    put(sides, 4, 1, 'side');
    put(floors, 1, 5, 'floor');
    put(rounds, 1, 6, 'round', 8);
    this.#settings.set(`walls ${level}`, (world) => world.setWalls(level, ...place, tiles));
    return this;
  }

  /** Sets how much ambient light reaches a level's tiles; `null` for all of it everywhere. */
  setAmbient(level: number, ambient: AmbientInput | null): this {
    levelNumber(level);
    if (ambient === null) {
      this.#settings.set(`ambient ${level}`, (world) => world.removeAmbient(level));
      return this;
    }
    const place = rectangle(ambient, ambient.tiles.length / 3, 'tiles');
    const tiles = bytes(ambient.tiles, place[2] * place[3] * 3, 'share', 255);
    this.#settings.set(`ambient ${level}`, (world) => world.setAmbient(level, ...place, tiles));
    return this;
  }

  /**
   * Names kinds of surface for `WorldObjectInput.cover`, or changes those that have
   * these names; the others stay. A world has at most 15, and keeps them.
   */
  setCoverKinds(kinds: Readonly<Record<string, CoverKindInput>>): this {
    return this.#setCover(this.#cover.withKinds(kinds));
  }

  /** The colours of what lies: snow, by default. */
  setCoverLook(look: CoverLookInput): this {
    return this.#setCover(this.#cover.withLook(look));
  }

  /**
   * How much lies in each area that the land names, at most 8; none in those left
   * out. `null` takes all of it away. Growing it costs next to nothing, so it can
   * change on every frame. It shows where `setCoverLand` says that something
   * can lie, on objects that have a kind of `cover`. The camera should stand on
   * whole pixels, as `onWholePixels` puts it, or the pattern trembles as it moves.
   */
  setCover(amounts: readonly CoverAmountInput[] | null): this {
    return this.#setCover(this.#cover.withAmounts(amounts));
  }

  #setCover(cover: CoverState): this {
    this.#cover = cover;
    const packed = cover.packed();
    this.#settings.set('cover', (world) => (packed ? world.setCover(packed) : world.removeCover()));
    return this;
  }

  /** Sets where something can lie on a level; nowhere with `null`. */
  setCoverLand(level: number, land: CoverLandInput | null): this {
    levelNumber(level);
    let send = (world: WebWorld): void => world.removeCoverLand(level);
    if (land !== null) {
      const place = rectangle(land, land.width * land.height, 'the land');
      const tiles = packLand(land, place[2] * place[3]);
      send = (world) => world.setCoverLand(level, ...place, tiles);
    }
    this.#settings.set(`land ${level}`, send);
    // They lay over what it had before.
    this.#landParts = this.#landParts.filter((part) => part.level !== level);
    return this;
  }

  /**
   * Lays new tiles over the land that a level has: for an edge that comes into
   * view, or a door that opens. That takes as long as the part is large, and a
   * little for all of the level's land, so keep that about as large as the view.
   * Of several parts, all are taken or none. Those of one submit lie one over
   * another in their order, and have at most 4,194,304 tiles together. A refused
   * submit drops them, so a page then has to send the whole land again.
   */
  setCoverPart(level: number, parts: CoverPartInput | readonly CoverPartInput[]): this {
    levelNumber(level);
    let tiles = this.#landParts.reduce((sum, part) => sum + part.tiles.length / LAND_BYTES, 0);
    const added = [parts].flat().map((part) => {
      const { area } = part;
      const all = rectangle(area, area.width * area.height, 'the area');
      const place = rectangle(part, part.width * part.height, 'the part');
      const [x, y, width, height] = place;
      const inside = x >= all[0] && y >= all[1] && x + width <= all[0] + all[2] && y + height <= all[1] + all[3];
      if (!inside && width * height > 0) {
        throw new TilewrightError('invalid-argument', 'a part of the land must lie within its area');
      }
      tiles += width * height;
      if (tiles > MAXIMUM_TILES) {
        throw new TilewrightError('limit-exceeded', 'the parts of land since the last submit hold too many tiles');
      }
      return { level, places: [...all, ...place], tiles: packLand(part, width * height) };
    });
    // Only once all of them are right.
    this.#landParts = [...this.#landParts, ...added];
    return this;
  }

  setStretch(stretch: StretchInput): this {
    const rule = choice(RULES, stretch.rule ?? 'mean', 'corner rule');
    const cliff =
      stretch.cliffThreshold === undefined
        ? -1
        : integer(stretch.cliffThreshold, 'cliffThreshold', 0, 0x7fff_ffff);
    const pixels = finite(stretch.pixelsPerUnit ?? 1, 'pixelsPerUnit');
    const enabled = stretch.enabled ?? true;
    const linked = stretch.linkedCorners ?? false;
    if (typeof linked !== 'boolean') {
      throw new TilewrightError('invalid-argument', 'linkedCorners must be a boolean');
    }
    this.#settings.set('stretch', (world) => world.setStretch(enabled, rule, cliff, linked, pixels));
    return this;
  }

  setGroundRanks(ranks: number): this {
    integer(ranks, 'groundRanks', 0, 0xffff);
    this.#settings.set('groundRanks', (world) => world.setGroundRanks(ranks));
    return this;
  }

  /**
   * Whether standing art ends at the floor above its tile instead of showing
   * over it, in isometric worlds. A floor is ground or `overhead` art of a
   * higher level or surface. One that is not drawn, or fainter than half, cuts
   * nothing.
   */
  setCutAtFloors(on: boolean): this {
    if (typeof on !== 'boolean') {
      throw new TilewrightError('invalid-argument', 'cutAtFloors must be a boolean');
    }
    this.#settings.set('cutAtFloors', (world) => world.setCutAtFloors(on));
    return this;
  }

  setClearColor(color: Color): this {
    const [red, green, blue, alpha] = colorChannels(color, 'clearColor');
    this.#settings.set('clearColor', (world) => world.setClearColor(red, green, blue, alpha));
    return this;
  }

  /** Not part of the public API: what stands for the renderer that made it. */
  static madeBy(self: World, maker: object): void {
    self.#maker = maker;
  }

  /**
   * The IDs of objects that are only there to fade away. A submit that is refused
   * with them is tried again without them. Not part of the public API: only
   * `Fades` uses it.
   */
  static ghosts(self: World): Set<number> {
    return self.#ghosts;
  }

  /** Takes the ghosts out of `changes` after a refusal; returns whether there were any. */
  #dropGhosts(changes: Map<number, Changed | null>, cleared: boolean, error: unknown): boolean {
    if (error instanceof WebAssembly.RuntimeError || TilewrightError.from(error).code === 'busy') {
      return false;
    }
    let dropped = false;
    for (const id of this.#ghosts) {
      if (changes.has(id) ? changes.get(id) !== null : !cleared && this.#objects.has(id)) {
        changes.set(id, null);
        this.#size -= 1;
        dropped = true;
      }
    }
    this.#ghosts.clear();
    return dropped;
  }

  /**
   * Stages every change on `world`, submits them with `submit` and keeps
   * them. If they are refused, every change is dropped. Not part of the public API:
   * only `TilewrightRenderer.submitWorld` calls it.
   */
  static flush(self: World, world: WebWorld, submit: () => void): void {
    const changes = self.#changes;
    const cleared = self.#cleared;
    const settings = self.#settings;
    const moves = self.#moves;
    const ends = self.#ends;
    const landParts = self.#landParts;
    self.#changes = new Map();
    self.#cleared = false;
    self.#settings = new Map();
    self.#moves = new Map();
    self.#ends = new Map();
    self.#landParts = [];
    const send = (): void => {
      for (const apply of settings.values()) {
        apply(world);
      }
      // One call for all of them, after the whole lands that they lie over.
      if (landParts.length > 0) {
        world.setCoverParts(...packedParts(landParts));
      }
      // One call for all of them, as for objects.
      if (moves.size > 0) {
        world.moveEffects(Float64Array.from([...moves.values()].flat()));
      }
      if (ends.size > 0) {
        world.endEffects(Uint32Array.from(ends.keys()), Float64Array.from(ends.values()));
      }
      const { center, zoom, sampling } = self.#camera;
      const tiles = self.#projection;
      const [width, height] =
        tiles.kind === 'isometric' ? [tiles.tileWidth, tiles.tileHeight] : [tiles.tileSize, 0];
      world.setCamera(width, height, center[0], center[1], zoom, sampling === 'linear');
      if (cleared) {
        world.clear();
      }
      if (changes.size > 0) {
        world.change(...packed(changes));
      }
      submit();
    };
    try {
      try {
        send();
      } catch (error) {
        // A page that takes away ground, a level or a texture cannot know that
        // a fading object still needs it.
        if (!self.#dropGhosts(changes, cleared, error)) {
          throw error;
        }
        world.discard();
        send();
      }
    } catch (error) {
      if (TilewrightError.from(error).code === 'busy') {
        self.#changes = changes;
        self.#cleared = cleared;
        self.#settings = settings;
        self.#moves = moves;
        self.#ends = ends;
        self.#landParts = landParts;
      } else {
        self.#settings = new Map(self.#initial);
        self.#camera = self.#sent.camera;
        self.#projection = self.#sent.projection;
        self.#cover = self.#sent.cover;
        self.#size = self.#objects.size;
      }
      // After a trap nothing can be called, and the first error is the one
      // to report.
      if (!(error instanceof WebAssembly.RuntimeError)) {
        world.discard();
      }
      throw error;
    }
    self.#sent = { camera: self.#camera, projection: self.#projection, cover: self.#cover };
    self.#initial = new Map();
    if (cleared) {
      self.#objects.clear();
    }
    for (const [id, change] of changes) {
      if (change === null) {
        self.#objects.delete(id);
      } else {
        self.#objects.set(id, change.input);
      }
    }
  }
}

/** What stands before all parts, and the tiles of all of them in one buffer. */
function packedParts(parts: readonly LandPart[]): [Float64Array, Uint8Array] {
  const heads = Float64Array.from(parts.flatMap(({ level, places }) => [level, ...places]));
  const tiles = new Uint8Array(parts.reduce((length, part) => length + part.tiles.length, 0));
  let offset = 0;
  for (const part of parts) {
    tiles.set(part.tiles, offset);
    offset += part.tiles.length;
  }
  return [heads, tiles];
}

/** The changed objects' records in one buffer, and the removed IDs. */
function packed(changes: ReadonlyMap<number, Changed | null>): [Uint8Array, Uint32Array] {
  const removed: number[] = [];
  let length = 0;
  for (const [id, change] of changes) {
    if (change === null) {
      removed.push(id);
    } else {
      length += change.record.byteLength;
    }
  }
  const records = new Uint8Array(length);
  let offset = 0;
  for (const change of changes.values()) {
    if (change !== null) {
      records.set(change.record, offset);
      offset += change.record.byteLength;
    }
  }
  return [records, Uint32Array.from(removed)];
}
