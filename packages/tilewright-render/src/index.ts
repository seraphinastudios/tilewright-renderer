// Copyright 2026 Seraphina Studios
// SPDX-License-Identifier: MIT

/**
 * The Tilewright renderer for browsers: the shared Rust renderer compiled to
 * WebAssembly, drawing with WebGPU, or WebGL2 where WebGPU is unavailable.
 * See `docs/WEB.md`.
 */

export {
  TilewrightRenderer,
  type Backend,
  type Frame,
  type ImageSource,
  type Metrics,
  type Picked,
  type RendererOptions,
  type TextureHandle,
  type TextureUpload,
} from './renderer.js';
export { TilewrightError, type TilewrightErrorCode } from './errors.js';
export {
  MAXIMUM_QUADS,
  QUAD_RECORD_BYTES,
  SceneBuilder,
  SpriteSheet,
  type BloomInput,
  type GradeInput,
  type Color,
  type GlowInput,
  type Layer,
  type Point,
  type QuadInput,
  type Sampling,
  type SceneOptions,
  type SpriteInput,
  type SpriteSheetOptions,
  type TextureIdentity,
  type TextureRect,
} from './scene.js';
export type { DyeInput, FigureInput, FigureLayerInput, FigurePartInput, OutlineInput } from './figures.js';
export { decodeSheet, type SheetPixels } from './sheet.js';
export {
  Figure,
  type FigureFetchInfo,
  FigureLibrary,
  type FigureLibraryOptions,
  type FigureLibraryState,
  type FigureStrip,
} from './figure-library.js';
export {
  type AgeGroup,
  checkFigureFile,
  type FigureBodyInfo,
  type FigurePoint,
  type LookInput,
  type LookPartInput,
} from './figure-file.js';
export {
  type World,
  type AmbientInput,
  type AnimationInput,
  type CameraInput,
  type CutawayInput,
  type FogInput,
  type FogStyleInput,
  type RoundFogInput,
  type FrameInput,
  type GroundPictureInput,
  type FaceInput,
  type Corners,
  type Point3,
  type HeightsInput,
  type HiddenLineInput,
  type LevelInput,
  type LightInput,
  type LightingInput,
  type Projection,
  type SkyInput,
  type SkyLightInput,
  type SlopeLightInput,
  type StretchInput,
  type WallsInput,
  type WorldObjectChanges,
  type WorldObjectInput,
  type WorldOptions,
} from './world.js';
export type {
  CoverAmountInput,
  CoverKindInput,
  CoverLandInput,
  CoverLookInput,
  CoverPartInput,
  LandLists,
} from './cover.js';
export {
  type Effect,
  type EffectArtInput,
  type EffectInput,
  type EffectMoveInput,
  type EffectPointInput,
  type EffectPoints,
  type EffectRange,
  type EffectStyleInput,
  type EmitterInput,
  type PlacedEffectInput,
} from './effects.js';
export type {
  BlockShapeInput,
  EaveShapeInput,
  MaterialInput,
  MoundShapeInput,
  OpeningFrameInput,
  OpeningInput,
  PaneInput,
  ShapeArtInput,
  ShapeInput,
  WallShapeInput,
  WallSideInput,
} from './shapes.js';
export type { Bundle } from './bindings.js';
export { MAXIMUM_TEXTURE_BYTES, MAXIMUM_TEXTURE_SIDE } from './limits.js';
export { createRenderer, type BackendFailure, type CreateOptions, type CreatedRenderer } from './create.js';
export { Fades, type FadesOptions } from './fades.js';
export { outline, type Outline, type OutlineLine, type OutlineOptions, type Pixels } from './outline.js';
export { checkPng, type PngOptions } from './png.js';
export { TileWindow, type TileArea, type TileWindowOptions, type WindowWalls } from './window.js';
