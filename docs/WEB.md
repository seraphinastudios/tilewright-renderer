# Browser package

The renderer runs in browsers as the same Rust core compiled to
`wasm32-unknown-unknown`. It draws with WebGPU, or with WebGL2 where WebGPU is
unavailable, behind a TypeScript API:

- `crates/tilewright-render-web` holds the `wasm-bindgen` bindings, a texture
  store and the decoders for packed scenes and world objects. Its version follows the workspace; it is
  not published to crates.io.
- `packages/tilewright-render` is the TypeScript package
  `@seraphinastudios/tilewright-render`. It is not on the npm registry: every
  source release carries it as an attested tarball (see
  [Release asset](#release-asset)), or build it from this repository.

Pages build scenes or tile worlds, never packs or content files. Consumers turn
their state into quads, or keep a [world](#worlds) that the renderer projects
and orders, and the renderer validates every scene
exactly as the native renderers do.

## Bundles

The package ships two WebAssembly bundles with the same API:

| Bundle | Backends | `.wasm` | gzip −9 |
| --- | --- | --- | --- |
| `webgpu` | WebGPU | 1,972 KB | 715 KB |
| `full` | WebGPU and WebGL2 | 4,184 KB | 1,493 KB |

WebGL2 needs wgpu's portable core, its shader translator and a GL backend in
the bundle; WebGPU uses the browser's own implementation. `create` loads only
the bundle it needs, so WebGPU browsers download the small one. Both include
the CPU reference renderer (about 59 KB gzipped) behind `renderReference`; 38 of
them draw [solid worlds](SCENE.md#solid-worlds), which pages cannot make yet. The
world compiler takes about 325 KB gzipped of each, 17 of them for `shapes`, 15 for
ground pictures, 26 for what lies on surfaces and 42 for effects. The sizes are for the `web` Cargo profile (size-optimised except the
world compiler, the scene and wgpu crates and the crate that puts figures
together, link-time optimisation, one codegen unit) without a separate `wasm-opt`
pass; `tools/build-web.sh` prints them for every build.

## Build

You need:

- the `wasm32-unknown-unknown` Rust target (`rust-toolchain.toml` lists it);
- the `wasm-bindgen` command-line tool at exactly the locked `wasm-bindgen`
  version (0.2.127; `policy/toolchain.json` pins the Linux release archive by
  SHA-256);
- Node 22 or newer with npm.

```sh
tools/build-web.sh                   # both bundles, glue and TypeScript
(cd packages/tilewright-render && npm test)
tools/validate-web.sh                # Clippy for wasm32, build, browser tests
```

`TILEWRIGHT_WEB_TEST_HOOKS=1 tools/build-web.sh` builds the `full` bundle with
the hooks of the trap and model tests; never ship that build. `tools/validate-web.sh` builds
with the hooks for its tests and rebuilds without them on the way out, so
the package directory never keeps the hook build. Without the hooks `npm
test` skips those tests.

The bundles hold no names of Rust functions, which would make them about a sixth
larger to download. A stack trace shows `wasm-function[1034]:0x187c1b` instead;
the message of a panic keeps its text, file and line. For debugging and
profiling, `TILEWRIGHT_WEB_NAMES=1 tools/build-web.sh` keeps the names. It gives
the same code, so built from the same tag it also tells which function a number
in a report is. Packing for a release never keeps them.

The build writes `packages/tilewright-render/wasm/{webgpu,full}/` and
`packages/tilewright-render/dist/`; neither is committed. Bundlers that
understand `new URL('…', import.meta.url)` find each `.wasm` file beside its
JavaScript; otherwise pass `wasm` URLs to `create`. The package exports the
bundles' files by subpath for that, for example
`@seraphinastudios/tilewright-render/wasm/full/tilewright_render_web_bg.wasm`.

## Release asset

Every source release `vX.Y.Z` attaches the package, packed with `npm pack`
from the tagged commit, as `seraphinastudios-tilewright-render-X.Y.Z.tgz`:

- **Version.** The package version is the source release version `X.Y.Z`,
  so each release's tarball has its own name and version, and a consumer
  pins one release. It is not the Rust crate version, which moves
  independently of source releases (see [crate delivery](CRATE-RELEASE.md)).
  The committed `package.json` keeps the placeholder `0.0.0-development`;
  only the release stamps a version, and validation fails if a real one is
  committed.
- **Contents.** Both bundles and their glue, the compiled TypeScript and its
  type declarations, `README.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md` and
  `OFL-RobotoMono.txt`; nothing else. The bundles are built without the test
  hooks. The package has no dependencies and no install scripts.
- **Checks before release.** `tools/pack-web.sh` builds and packs it; then
  `tools/web_package.py` checks the tarball's exact file list, its manifest
  and the absence of test hooks, and `test/tarball.mjs` installs it into an
  empty project with npm and draws a sprite from the installed files in
  headless Chromium, with the `full` bundle on WebGL2 and the `webgpu` bundle
  on WebGPU, against the CPU reference. `tools/package-release.sh` runs both
  before it writes `SHA256SUMS`, which lists the tarball. Every validation
  run does the same as a dry run, at the version `0.0.0-check`, which no
  release can have.
- **Provenance.** The release workflow's attest job checks the tarball again
  and attests it with `actions/attest-build-provenance`, in its own
  statement, before the release is created.

Download, verify and depend on one release's tarball:

```sh
version=X.Y.Z
tarball=seraphinastudios-tilewright-render-${version}.tgz
gh release download "v${version}" -R seraphinastudios/tilewright-renderer \
  --pattern "${tarball}" --pattern SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify "${tarball}" -R seraphinastudios/tilewright-renderer \
  --signer-workflow seraphinastudios/tilewright-renderer/.github/workflows/release.yml \
  --source-ref refs/heads/main
npm install "./${tarball}"
```

`--source-ref refs/heads/main` is for releases cut from `main`. A release cut
from a maintenance branch `N.N.x` is attested from that branch: verify it with
`--source-ref refs/heads/N.N.x`, for example `refs/heads/1.24.x`.
`gh attestation` needs a recent GitHub CLI; older distribution packages of
`gh` lack the command.

CI runs this recipe against each release from `main` right after the release
workflow finishes, in its own run (`.github/workflows/verify-web-asset.yml`),
in an empty project with a GitHub-hosted runner's `gh`, and fails if any step
fails. It also checks that the attestation names `release.yml` on the release
branch, a GitHub-hosted runner and the tagged commit, that the installed
package has the release's version and that its entry point loads.

`npm install` records a `file:` dependency on the tarball; commit the
tarball beside the lockfile, or depend on the release URL instead, which npm
records with the tarball's integrity hash:

```json
{
  "dependencies": {
    "@seraphinastudios/tilewright-render": "https://github.com/seraphinastudios/tilewright-renderer/releases/download/vX.Y.Z/seraphinastudios-tilewright-render-X.Y.Z.tgz"
  }
}
```

Check the digest and the attestation whichever way you depend on it.
Publishing to the npm registry is a separate decision and is off.

The type declarations of the `wasm-bindgen` glue use `Symbol.dispose`, so
TypeScript consumers need `esnext` (or `esnext.disposable`) in `lib`, or
`skipLibCheck`.

## Use

```ts
import { SpriteSheet, TilewrightRenderer } from '@seraphinastudios/tilewright-render';

const canvas = document.querySelector('canvas')!;
const renderer = await TilewrightRenderer.create(canvas); // WebGPU, else WebGL2

// A layered character sheet is one texture; quads pick its frames.
const body = renderer.uploadImage(1, await createImageBitmap(bodySheet));
const sheet = SpriteSheet.covering(body, 64, 64); // 13 × 21 frames for an 832 × 1344 sheet

const scene = renderer.scene({ clearColor: [0, 0, 0, 1] });
let revision = 1;
function frame(time: number) {
  scene.reset({ revision: revision++, clockMillis: Math.floor(time) });
  scene.sprite({ id: 1, texture: body, frame: sheet.frame(walkFrame(time)), x: 100, y: 80, width: 64, height: 64 });
  // …one quad per layer and object…
  renderer.submit(scene);
  renderer.render(); // false when the browser skipped presenting this frame
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);
```

- `create(canvas, { backend, bundle, wasm, width, height, maximumRasterSamples, smoothEdges })`.
  `backend` is `auto` (default), `webgpu` or `webgl2`. An explicit backend never
  falls back. A canvas keeps the first context type it gets, so a WebGPU failure
  after `auto` chose WebGPU cannot switch that canvas to WebGL2;
  [`createRenderer`](#creating-a-renderer-with-a-fallback) tries the next
  backend on a new one. With the `webgpu` bundle, `auto` on a browser without
  WebGPU fails with `backend-unavailable`. Raise `maximumRasterSamples` for a
  dense world at high zoom; see [Limits](#limits).
- `uploadTexture({ id, revision, width, height, rgba })` stores unpremultiplied
  RGBA8 pixels and returns a handle with the texture's SHA-256. The texture
  goes through the same verified resource contract as native textures. A
  stored identity and revision never change: uploading the same pixels again
  is accepted, and different pixels must use a new revision, or
  `removeTexture` first. Sizes and pixel lengths are checked before any
  pixels are copied into WebAssembly: a side above `maximumTextureSide`,
  the device's limit (at most 8,192; WebGL2 devices may allow 4,096 or
  less), or more than 16 MiB fails with `limit-exceeded`.
  `uploadImage` takes `ImageData` exactly, and reads other image sources at
  their intrinsic size through a 2D canvas, which can round partly
  transparent texels. Handles are frozen. `removeTexture` forgets a texture
  named by its whole handle; a stale digest removes nothing. Submit a scene
  without a texture before removing it: the current scene may still draw it
  from the renderer's cache, or fail with `resource`, and `renderReference`
  fails.
- `composeTexture({ id, revision, frame, layers, outline })` puts a new texture
  together from uploaded ones; see [figures and dyes](#figures-and-dyes).
- Quads name a texture by its full identity, the handle's ID, revision and
  digest, so a stale handle is refused (`unknown-texture`) rather than
  drawing other pixels. Reuse handles: digests are parsed once per handle.
- `SceneBuilder` (or `renderer.scene()`) packs quads and sprites with every
  scene field: frames, UVs, depth, painter order, tint, greyscale, glow,
  pickability, sampling and layer. `reset` keeps its buffer, so rebuilding a
  scene every frame allocates nothing once the buffer has grown.
- `SpriteSheet.grid`, `SpriteSheet.covering` and `new SpriteSheet({ origin,
  spacing, … })` number frames row by row, as `tilewright_scene::SpriteSheet`
  does.
- `submit(scene)` validates and keeps a scene; a scene that fails, including
  one of another size than the drawing buffer, leaves the previous scene
  current. `render()` presents it; `resize(width, height)` changes the
  drawing buffer (submit a scene of the new size next). The renderer owns
  the canvas's drawing-buffer size: one set on the canvas directly is reset
  at the next `render()`. The canvas is opaque on both backends: a
  transparent clear colour or quad never shows the page through it. A
  builder's options are validated and frozen;
  change them with `reset`. Colours, points and UVs must have exactly their
  number of entries, so a reused buffer never keeps an earlier quad's
  values.
- `readFrame()` renders offscreen and resolves with RGBA plus the exact
  semantic, depth and coverage planes. From the call until it settles the
  renderer is busy: every other call fails with `busy`. `renderReference()`
  returns the CPU reference frame for the same scene.
- `pick(x, y)` tells what the submitted scene shows at a point of the drawing
  buffer, on the CPU and without reading back a frame: the `object` that
  `semanticIds` has there and, if the scene is a world's, the `ground` behind
  it (see [picking](#picking)). It reads the uploaded textures, so it fails
  with `unknown-texture` where one the scene shows has been removed.
- `finish()` resolves once the GPU has finished every submitted frame;
  awaiting it after `render()` measures a frame's GPU time. It keeps the
  renderer busy until it settles, as `readFrame()` does.
- `metrics()` reports work counts. `destroy()` destroys the device at once,
  rather than at garbage collection, and drops the textures. A `readFrame()`
  or `finish()` in flight then stops waiting and rejects with `destroyed`, and
  so does every later call. The canvas keeps its context, so a later renderer
  can draw on the same canvas, as a re-mounted view does. The browser frees a
  WebGL2 context with its canvas, and past about 16 live contexts it loses the
  oldest, so reuse canvases rather than creating many.
- A lost WebGL2 context, for example when the browser drops the oldest of
  too many contexts, fails every later frame, readback and wait (`render`,
  `readFrame`, `finish`), and any of them waiting, with `device-lost`. Other
  calls keep working, but the renderer never draws again, and `create` on that
  canvas fails with `device-lost` too: create one on a new canvas. Do not
  restore a renderer's context by preventing the default action of
  `webglcontextlost`. If a context is lost and restored between calls, the
  renderer cannot tell: `render()` returns true and draws nothing, and
  `readFrame()` or `finish()` never settles, so every later call fails with
  `busy` until `destroy()`, which rejects it with `destroyed`. An uncaptured
  GPU error fails every later frame with `internal`.
- A WebAssembly trap, which would be a renderer bug, aborts mid-call and
  leaves the bundle's module, which all its renderers share, in an
  undefined state. Every renderer of that bundle stops: its calls, `create`
  and any readback or `create` in flight fail with the same `internal`
  error. Reload the page. The other bundle is a separate module and keeps
  working. A trap that is not a Rust panic, such as WebAssembly running out
  of memory, is reported the same way when the call or the conversion of
  its result throws it. Reporting one that happens while a readback or
  `create` is in progress is best effort: that promise may never settle.

Errors are `TilewrightError`s with a stable `code` (see `src/errors.ts`),
such as `invalid-scene`, `invalid-figure`, `unknown-texture`, `resource` (including a frame
outside its texture), `limit-exceeded`, `backend-unavailable`,
`surface-lost`, `device-lost` (recreate the renderer; after a lost WebGL2
context, on a new canvas), `busy` and
`destroyed`. Arguments are checked before they reach WebAssembly, so a
fractional or out-of-range size never wraps.

## Figures and dyes

`composeTexture` dyes a picture, or puts a figure together from layers, into an
ordinary texture that quads and world objects draw like any other.
[Figures](FIGURES.md) describes the sheets, which layer shows, and the dyes.

```ts
// Colour and guide sheets alike: decodeSheet takes the bytes of a PNG or WebP.
const sheet = async (id, address) => {
  const file = await (await fetch(address)).arrayBuffer();
  return renderer.uploadTexture({ id, ...(await decodeSheet(file)) });
};
const cape = await sheet(10, 'cape.png');
const capeGuide = await sheet(11, 'cape.guide.png');

// An ordinary picture, with its first dye area red.
const redCape = renderer.composeTexture({
  id: 100,
  layers: [{ texture: cape, guide: capeGuide, dyes: [{ color: 0xaa2024 }] }],
});

// Eight frames of a walk, side by side in one texture.
const walk = renderer.composeTexture({
  id: 101,
  frame: [56, 64],
  outline: { shade: 165 }, // or one colour, such as 0x100c14
  layers: [
    { texture: body, guide: bodyGuide, parts: bodyParts },
    {
      texture: mail,
      guide: mailGuide,
      lift: 1,
      // The mail is drawn dark: plainly lit parts have a lightness of 90.
      dyes: [{ color: 0x263e96, material: 'metal', level: 90 }],
      parts: mailParts, // one { source, size, at } or null a frame
    },
  ],
});
const frames = SpriteSheet.covering(walk, 56, 64);
```

- Read colour and guide sheets with `decodeSheet`. It decodes the file itself, so
  every browser gets exactly the numbers in the file. The ways around it do not:
  `uploadImage` reads an image through a canvas, which loses colour where a soft
  edge is faint, and WebKit applies a colour profile or gamma value even with
  `colorSpaceConversion: 'none'`, which changes areas and so loses dyes without
  an error. `decodeSheet` ignores both.
- `decodeSheet` takes PNG files with 8 bits a channel, or a palette or grey of 1
  to 8 bits, not interlaced. It refuses any other, and a cut off or damaged one,
  with `invalid-figure`, and one too large for a texture with `limit-exceeded`.
- It also takes WebP files [saved without loss](FIGURES.md#saving-sheets), told
  apart by their first bytes. One with loss or an animation, or one that is cut
  off or damaged, is refused with `invalid-figure`, and one that is too large or
  needs too much memory for its codes with `limit-exceeded`. A WebP has no
  checksum, so some damage only changes pixels: compare the SHA-256 of files you
  fetch.
- Files are decoded one after another in pieces of about 4 ms, so a page keeps its
  frames while a hundred sheets arrive. `decodeSheet` copies the bytes it is given,
  so their memory may be used again at once.
- `outline` is one colour or a shade: the line then takes the mean colour of what
  it touches times `shade` / 256, from 1 to 255. 165 gives a faint line. Without
  `outline` there is none.
- `level` says how light the art of a dyed area is where it is plainly lit, 1 to
  255 and 128 by default. Art as light as that becomes the dye itself.
- Layers may have [soft edges](FIGURES.md#soft-edges). `composeTexture` gives the
  clear pixels around a figure the colour of what they touch, so its edge does
  not darken when it is drawn smoothly.
- The result is stored as `uploadTexture` stores pixels: the same figure again
  under the same `id` and `revision` is accepted, another one is refused.
  Remove looks that are no longer drawn with `removeTexture`.
- Sheets are read from the texture store, not the GPU. They count towards its
  256 MiB, and must stay uploaded only until `composeTexture` returns.
- It fails with `invalid-figure` for a part outside its sheet or frame, layers
  with different numbers of frames, sheets of different sizes, or a guide that
  marks an area above 4, which is what a colour-corrected guide often does.
- It runs on the calling thread, and its time grows with the area of the parts.
  Eight frames of ten layers with soft edges and a line, all filling the frame,
  took 0.9 ms at 40 × 50 pixels a frame, 1.7 ms at 64 × 72 and 2.7 ms at 80 × 100,
  SHA-256 and storing included. These are the best of 24 runs in Chrome 159 on a
  very busy Ryzen 9 9950X3D; the medians were up to four fifths higher. So cut the
  parts to what they show, and make many looks over several frames.

### Figure library

A page that draws people from a [figure file](FIGURES.md#figure-files) leaves
the composing to a `FigureLibrary`:

```ts
const address = new URL('figures/people.json', location.href);
const library = new FigureLibrary(renderer, await (await fetch(address)).json(), {
  base: address, // sheets lie beside the file
  firstId: 1_000_000, // the library counts texture IDs up from here
  outline: { shade: 165 }, // or one colour; none if left out
});
await library.loadSheets(); // and all parts, if they fit; behind the loading screen

// When a look arrives or changes; undefined if the file lacks the body.
person.figure = library.figure(
  {
    body: 'human_male',
    dyes: [0x7a4a2a],
    parts: [{ place: 'weapon', shape: 'sword_long', dyes: [null, 0x263e96] }],
  },
  person.figure, // shown until the new look is ready; of the same library
);

// Every frame:
library.work(); // aims at no more than 2 ms
for (const person of people) {
  const strip = person.figure?.strip(person.action, person.facing);
  if (strip === person.strip) {
    continue;
  }
  if (strip) {
    // Also puts a newcomer into the world.
    world.put({
      id: person.id,
      tile: person.tile,
      anchor: 'standing',
      animation: strip.animation,
      scale: strip.scale, // half size for art of two pixels a side
    });
  } else {
    world.remove(person.id); // the file has no such body
  }
  person.strip = strip;
}
renderer.submitWorld(world, { clockMillis });
```

- **Time.** `workMillis` is the limit for a frame, 2 ms by default, which the
  page may change at any time. `work` reads one part or makes one picture if any can
  be, even for a limit of 0; otherwise a slow machine would never show anybody. It
  starts no other that would probably outlast its limit. The limit is a target: a
  picture under way is not stopped if it takes longer than expected
  ([measurements](FRAME-TIME.md#a-crowd-of-figures)). A new picture's upload to
  the GPU happens when it is first drawn, outside this limit.
- **Who comes first.** People wait, not pictures. Each figure has one wish, the
  picture it asked for last. Those who show nothing yet come first, then the
  others, each by how long they have waited; turning again does not lose the
  place. When there is no room for more pictures, this order holds for the people of
  all libraries together. Who did not ask since the last `work` does not wait.
- **Until a picture is ready**, `strip` returns the one the figure showed last,
  and `undefined` for a newcomer: leave them out or fade them in.
- **Ask every frame**, after `work` and before `submitWorld`, for everybody who
  is in the world, seen or not. A picture that nobody asked for may be removed,
  and a world object that still shows it fails the frame.
- **Memory.** The pictures of all libraries of a renderer share one bound,
  `maximumBytes`, 64 MiB by default. The page may set it at any time, on any library
  or when it makes one; the last value given counts for all. A picture may go when
  nobody shows it, the least recently shown first, of any library, or when everybody
  who shows it is to get the picture made in its place. So a full crowd can still
  turn, but newcomers wait. `state().waitingForRoom` says how many figures wait for
  room: raise the bound then. 64 MiB hold 549 strips of 8 frames of 46 × 83. What has
  gone is made again when somebody asks for it, and loads its sheets again if those
  have gone too. The renderer holds a second copy of what it draws, and the GPU a third.
- **Size.** A strip is cut to what shows in any of its frames, so an empty part
  of the file's box costs nothing. One clear pixel stays on each side for smooth
  sampling, and one more for an outline. Each frame has its pivot at the feet, so
  a cut strip looks like an uncut one, but for the rounding of any two pictures
  of other sizes: single pixels at zooms with many decimals, and 2 of 255 steps of
  colour with linear sampling.
- **When the texture store is full**, sheets that nobody needs go first, those of
  the renderer's other libraries too, then pictures that nobody shows, of any
  library, and what did not fit is offered again at once. If a picture still does not
  fit, the libraries make do with what they hold and try for more after ten seconds.
  A sheet is tried again like any that fails.
- **Memory of sheets.** All libraries of a renderer share one bound for their loaded
  sheets, `maximumSheetBytes`, 96 MiB by default. The page may set it at any time, on
  any library or when it makes one; the last value given counts for all. Sheets that
  nobody needs go before others come, the longest unused first, of any library. The
  pictures made from them stay, and a sheet that is needed again is loaded again. That
  holds the page up for some milliseconds for each MiB, so for large art choose a bound
  that holds the sheets of everybody in sight. A sheet is needed from when a picture is
  let in to load its sheets until that picture is made or gives its room up, and does
  not go as long. Call `work` of every library that has people in sight once a frame: one
  that does not work for two frames needs nothing.
- **When many sheets are needed at once**, those of a picture load only if they fit
  under the bound together with all that others need: all of them or none. The
  others come in turn, whatever library they are of. Those whose sheets are all there
  go first, until somebody has been the next in turn for half a second; then nobody
  overtakes. So people who turn or walk keep their sheets for some pictures, and nobody
  waits for ever for sheets, as long as there is room for the pictures. If nobody else
  needs any, a picture may have its sheets even if they take more than the bound;
  otherwise all sheets together do so for a frame at most. A picture whose files take
  more than five seconds gives its room up to the next. Once they have come it queues
  again, and may keep the room twice as long each time. So files that never come cost
  the others five seconds each time they fill the bound. For the page this is as if the
  sheets were still loading: `strip` gives the picture before, or `undefined` for a
  newcomer. `state().waitingForSheetRoom` counts these figures. Those of `waiting` that
  are neither among them nor in `waitingForRoom` wait for files, or for `work` to make
  their picture.
- **Room for the rest.** Sheets and pictures share the texture store's 256 MiB with
  everything else that the page uploads, whose uploads fail when it is full. So keep
  the sheets well below half of it. The defaults, 96 MiB for sheets and 64 MiB for
  pictures, leave 96 MiB for the rest. If you need more for it, lower the sheets first,
  as they only load again. The pictures of everybody in sight must fit under their
  bound, best those of two actions, so that nobody has to be drawn anew after each
  movement. `state()` has the bound, what the sheets of this
  library (`sheetBytes`) and of all (`sharedSheetBytes`) take, and how many this one has
  given back (`sheetsGivenBack`). If that number keeps rising while the same people are
  in sight, the bound is too low, or the store is full: then `sharedSheetBytes` stays
  well below the bound. For pictures there are `bytes`, `sharedBytes` and
  `maximumBytes`.
- **Sheets** that `loadSheets` has not loaded load when first needed. All must be
  files that `decodeSheet` reads, so soft edges keep their colour. A sheet
  that fails is tried again after five seconds if it is still needed. Until then
  the figure is drawn without the shape whose sheet it is; only the body's own
  sheet keeps a figure away.
- **Parts.** The library fetches a [part](FIGURES.md#parts) of the file once, when
  somebody first wears a shape in it. Until it is there a picture waits as for a
  sheet, and one that needs several parts is made once, when all are there. A part
  that fails is told to `onError` and tried again after five seconds if it is still
  needed; until then its shapes are left out. `work` reads at most one part in a
  call, however many have arrived. `library.places` has the places of all shapes by
  name, whether their part is loaded or not. Names, and dyes and layers of shapes
  that are known, are checked by `figure`; if a look turns out wrong once a part is
  read, `onError` is told and this figure keeps to the shapes known before that.
- **What a picture lacks.** `strip.missing` lists the pieces that were left out
  because their part or sheet, or that of what stands in for them, failed or found
  no room in the texture store. They have the names in the look, `sword_long` even if
  the file only has `sword`. The list is empty as a rule and belongs to the action
  and facing of the strip. Not in it are a piece that is still loading, as `strip`
  then gives the picture before; a name for which the file has nothing; what another
  piece hides; and what the body wears by itself, which has no name in the look. A
  piece whose part failed is listed even if another takes its place and it would show
  nothing, as that is known only once the part is read. When a missing piece has
  loaded, `strip` gives a new picture with it, without a new `figure`. But a figure
  whose look turned out wrong keeps to the shapes known before: pieces whose parts
  were not read by then are no longer listed, and come only with a new `figure`.
- **Bodies.** `library.bodies` has the [age group](FIGURES.md#children-and-teens) of
  every body by name, and whether it is `playable`. Leave out those that are not
  where players choose.
- **Checking files.** `checkFigureFile(file, parts)` checks a parsed figure file and
  its parsed parts, given by their labels, and returns the same table of bodies. It
  throws `invalid-figure` and says where the fault is. It needs neither a renderer
  nor a browser, so a build can run it in Node:

  ```js
  const parts = {};
  for (const [label, part] of Object.entries(file.parts ?? {})) {
    parts[label] = JSON.parse(await readFile(new URL(part.file, address)));
  }
  const bodies = checkFigureFile(file, parts);
  ```
- **Fetching yourself.** `fetchSheet(address, signal, info)` replaces `fetch`, for
  example to try again on a bad connection. `info`, a `FigureFetchInfo`, says what
  the file is for: `kind` is `part` or `sheet`, and `shapes` names the shapes that
  miss something without it. For a part these are all its shapes. For a sheet they
  are those known by then that use it, themselves or through their `instead`: the
  sheet of `hair_braid_low` names `hair_braid` as well. The list is empty if only a
  body uses the sheet. All files that are needed load side by side, and one that
  takes minutes holds up only the looks that need it, or others for some seconds when
  there is no room for more sheets. A sheet counts as failed only once its colour, guide
  and relief files have all come or failed.
- **Before somebody buys a piece**, `await library.load('hair_braid')` tells whether
  all its files can be loaded: the part and every sheet of that shape and of its
  `instead`, for all actions and builds. What a guide marks is checked only when a
  picture is made. For a minute these sheets, like those of `loadSheets`, are the last
  to go when there are more than `maximumSheetBytes`; if they must go even so, they
  are loaded again when needed. It gives `false`, and never rejects, if one of them
  fails or has failed in the last five seconds, if the file has no shape of exactly
  this name, or if the library ends. It reads the part at once, not in `work`.
- **Many people.** Walls and floors in the same detail need a part of the store as
  well. Then there is room for about 200 people in sight at double detail. Above
  that, change to a second set of art at half the size, with a library of its own. Its
  pictures share `maximumBytes` with those of the first, which stay until the people
  who show them change: raise the bound for that time if it is full. Make each new
  figure without the one before, which is of another library and would be refused with
  `invalid-argument`. Keep asking the old figure and drawing its strip until the
  new one gives a strip.
- **Errors.** `onError` is told once for each cause, not for each picture or try.
- **Actions.** For an action the body does not have, `strip` gives the file's
  `rest`; `strip.action` tells.
- **The end.** `library.destroy()` removes all its pictures and sheets and stops
  loading. Take the people out of the world first. A second library on the same
  renderer steps over IDs that are taken, also for equal sheets, so a page may
  load the same file anew and then destroy the old library.
- **Points.** `strip.points` has the file's points for each frame, and whether
  each is in front of the body: the body's own by name, such as `hand`, and those
  of what it wears by place and name, such as `weapon.tip`. They count from the
  feet, right and down in pixels of the world, so a point is how much the
  `offset` of an object there differs from the figure's. The feet themselves are
  the `pivot` of every frame of `strip.animation`. A [particle
  effect](#particle-effects) at a point of a figure whose feet are at the middle
  of tile `[x, y]`, `offset: [0, -tileHeight / 2]`, on level ground:

  ```js
  // A little less, as a place right on a corner belongs to the tile in front.
  const aside = tip.x / tileWidth * 0.9999; // for top-down: position [x + 0.5 + tip.x / tileSize, y + 0.5]
  world.setEffect(1, {
    effect: sparks,
    position: [x + 0.5 + aside, y + 0.5 - aside],
    height: Math.max(0, -tip.y),
    rank, // the figure's
    subLayer: tip.front ? subLayer + 1 : subLayer - 1,
  });
  ```
- Equal looks share their pictures, whoever wears them.

### Packed figures

A figure crosses into WebAssembly as one buffer of little-endian words: the
frame's width and height, the number of frames and of layers, and the
outline; then each layer, followed by its parts.

| Word of a layer | Field |
| --- | --- |
| 0–16 | the colour sheet, as an object's frame without rectangle and time |
| 17–33 | the guide sheet, likewise; ignored without the flag |
| 34 | 1 with a guide sheet, else 0 |
| 35 | lift (`i32`) |
| 36–39 | dyes of areas 1 to 4: `0xMMRRGGBB` with material 1 cloth, 2 leather or 3 metal; 0 for none |
| 40 | levels of areas 1 to 4, one byte each, that of area 1 lowest; 0 exactly where there is no dye |

A part is six words: its place in the sheet, its size and its place in the
frame. A size of zero shows nothing. The outline is `0x01RRGGBB`, `0x020000SS`
for a shade of `SS`, or 0 for none.

## Worlds

A page that draws a tile map can keep it in the renderer as a world, and send
only what changes. The renderer then does what `tilewright-render-world` does
for native consumers: projection, stretched terrain, draw order, animation
frames and culling. See [the world compiler](ARCHITECTURE.md#world-compiler)
for the rules.

```ts
const world = renderer.world({
  projection: { kind: 'isometric', tileWidth: 48, tileHeight: 24 },
  camera: { center: [12, 9] },
  groundRanks: 2,
});
world.setHeights({ origin: [0, 0], width: 24, height: 18, values: heights });
world.put({ id: 1, tile: [0, 0], anchor: 'ground', texture: grass });
world.put({ id: 900, tile: [12, 9], anchor: 'standing', rank: 5, texture: hero });
// …then, each frame, only what changed:
world.update(900, { offset: [stepX, stepY] });
const camera = world.onWholePixels({ center: [cameraX, cameraY] });
world.setCamera(camera);
renderer.submitWorld(world, { clockMillis: Math.floor(time) });
renderer.render();
```

- `put` adds an object or replaces the one with its `id`, `update` changes
  some of its fields, `remove` and `clear` forget objects, and `get` and
  `size` count changes not yet submitted. Changes to one object between two
  frames are sent once. `WorldObjectInput` documents every field. Do not
  change an input's arrays afterwards: a later `update` reads them again.
- `onWholePixels` moves a camera's centre to the nearest whole pixel of the
  screen. The whole view then moves together, and a frame makes only what
  changed or came near, which takes much less time than with any other centre.
  Use the centre it returns for names, bars and whatever else you place over the
  view. It fits the zoom and projection it was made for only. A figure that the
  camera follows belongs at the place the returned centre stands for: placed from
  the centre before it was moved, the figure can jump by a pixel on the screen.
- A footprint of several tiles is for things that fill those tiles from the
  ground up, such as a wall or a table. What stands on one spot and only
  spreads above, such as a tree, a lamp or a sign, gets the footprint of its
  foot. Where standing art is cut at floors, a floor over some tiles of a
  footprint ends the art above those only, and a floor beside the foot of a
  tree leaves all of it whole.
- Standing art has the middle of its bottom edge on the front corner of its
  footprint (from above, on the middle of its front edge). A `pivot` names
  another point of the picture to lie there, in the picture's own pixels from
  its top left: `{ texture: hero, pivot: [24, 48] }`. Each frame of an animation
  has its own, so a figure whose frames differ in width does not slide, and
  trimmed frames keep their place:

  ```ts
  const frames = [
    { texture: sheet, frame: { x: 0, y: 0, width: 33, height: 48 }, millis: 120, pivot: [24, 48] },
    { texture: sheet, frame: { x: 33, y: 0, width: 29, height: 47 }, millis: 120, pivot: [24, 47] },
  ];
  ```

  A pivot moves the picture, its glow and what is picked. Shadows and the order
  stay with the object, while `offset` moves the shadows too. The picture takes
  the light where it then lies, as with `offset`. A pivot scales with the
  object, and `rotation` turns the placed picture about its own centre, not about
  the pivot. `update(id, { pivot: undefined })` takes it away.

  Pictures that must stay together, such as the layers of a figure or its
  standing and walking animations, should all name a pivot or none. Where a texel
  is not a whole number of pixels wide, one with a pivot and one without shift
  against each other by a pixel as the camera moves, even if the pivot is the
  middle of the bottom edge. At a zoom with many decimals, as in a pinch, frames
  of other sizes may also differ in one row or column of pixels, since each edge
  is rounded to 1/256 px.
- A pivot also places ground art that is narrower than its tile, in an
  isometric world, flat or bent. Without one, such art lies in the middle.
  Ground seen from above is stretched over its footprint, so a pivot there is
  refused, as is one on an object with `shapes` or `faces`.
- Ground art covers its tile, so a ground object with an `offset`, `z`,
  `scale`, `rotation` or `glow` is refused, and so is one of several tiles in
  an isometric world: cut its picture into one-tile pictures.
- `underfoot` marks standing art that others stand on, such as a bed: whoever
  stands on its rear tile covers it. It fits art of 1 × 2 or 2 × 1 tiles on
  level ground; art of 2 × 2 still covers its rear tile, so make a wide bed from
  two. Whoever stands behind it, right beside its front tile, may show over its
  edge. Make larger floors ground.
- In an isometric world, standing art over several tiles counts for more against
  the limits than one on a single tile: 1.2 to 2.3 times the raster samples for
  art about as high as wide, 3 to 5 times for flat art such as a table, up to 7
  times if turned, and more below zoom 1. It counts as about 20 quads for 2 × 2
  tiles or 44 for a house of 5 × 4, up to about three quarters more below zoom
  1, and twice that with `doubleDraw`.
- `submitWorld` applies the changes together, draws at the drawing buffer's
  size and makes the result the current scene, as `submit` does. If the
  renderer refuses a change (`invalid-world`, `unknown-texture`,
  `limit-exceeded`), every change since the last submit is dropped, the
  camera's and settings' too, and the current scene stays. Options given to
  `renderer.world` survive a refused submit. When the error is `busy`, the
  changes are kept for the next `submitWorld` instead.
- A world belongs to the renderer that made it. After `device-lost`, make a
  new one with the new renderer and put the objects again. Make effects again
  too: a world refuses those of another renderer. A texture must be uploaded
  before an object using it is submitted, and stay until no object uses it: a
  later frame that needs a removed texture fails with `resource` when it draws.
- Pages may mix worlds and scenes, but a frame draws one or the other.
- A world of 3,072 objects on 48 × 48 bent tiles at 1,280 × 720 takes about
  4.5 ms of CPU time a frame when the camera moves, 5 ms when 20 objects move
  too, and 10 ms to send whole (Chrome on a Ryzen 9 9950X3D).
- The texture coordinates of bent ground follow its triangles, whose corners a
  GPU may round to 1/16 px. Such a GPU, SwiftShader among them, can pick the
  neighbouring texel where a sample lies almost on a texel's edge: about 2%
  of the pixels of a hilly view. Which object covers each pixel is not
  affected, nor is flat ground or standing art.

### Smooth edges

```ts
const renderer = await TilewrightRenderer.create(canvas, { smoothEdges: true });
renderer.smoothEdges; // false where the browser cannot draw them
// …or later, say from a settings page:
const on = renderer.setSmoothEdges(true);
renderer.submitWorld(world, { clockMillis });
renderer.render();
```

Smooth edges draw the world with four samples a pixel, on WebGPU and WebGL2.
They are off by default. `setSmoothEdges` returns whether they are on, and so
false where the browser cannot draw them. In isometric worlds shapes and faces
move up a quarter pixel with the next `submitWorld`, so submit the world again
after a change; `pick` answers for the world as it was last submitted. Edges are
best at whole zooms; at others one can change between smooth and stepped while
the view glides. The interface layer of a
scene stays as it is.

They take 32 to 48 bytes of GPU memory for each pixel of the drawing buffer, 265
to 400 MB at 3840 × 2160, and up to about twice the time, depending on the
scene, in a browser that draws without a GPU. See [the architecture](ARCHITECTURE.md#smooth-edges) for what they
do to each part of a picture.

### Picking

```ts
canvas.addEventListener('pointermove', (event) => {
  const scale = canvas.width / canvas.clientWidth;
  const { object, ground } = renderer.pick(event.offsetX * scale, event.offsetY * scale);
  // object: 1001, ground: { object: 1, tile: [0, 0], level: 0, surface: 0 }
});
```

`object` is the topmost pickable object; transparent texels let what is behind
them through. `ground` is the topmost ground art under the point, whatever
stands in front of it, and allows for height, levels and cliff faces, which
belong to their tile. Its `surface` tells a [bridge](#bridges-and-other-surfaces)
from what lies below. Ground counts even if it is not `pickable`, but not where
the cutaway opened it. Both answer for the last submitted frame, so submit a
moved camera before picking with it, and submit again after `resize()`.

### Slopes and cliffs

```ts
world.setStretch({ cliffThreshold: 20 }); // steeper steps keep a hard edge
world.setSlopeLight({ strength: 0.6 }); // shades slopes; level ground stays as it is
world.put({ id: 1, tile: [0, 0], anchor: 'ground', texture: grass, cliff: { texture: rock } });
```

Where ground slopes along both axes, a `cliffThreshold` lower than its fall over
two tiles opens cracks between neighbours. `linkedCorners: true` closes them, so
that only steps past the threshold stay open; see
[linked corners](WORLD-VIEW.md#linked-corners).

`toward` turns the light: tile x, tile y and up, `[-0.5, 0.5, 1]` by default,
from the left of an isometric view. Slopes facing right
away from the light turn black at strength 1. A ground object's `cliff` art
covers the drops in front of its tile; standing objects and ground of several
tiles cannot have any.

### Ground pictures

One large picture can lie over many tiles of ground, such as grass over 8 × 8
tiles, and repeat. Each tile shows its own part, by its place in the world, so
the pattern runs on without a visible border.

```ts
// Waves over 8 × 8 tiles of 96 × 48 texels each. Whole waves fit both ways, so it repeats.
const [width, height] = [768, 384];
const rgba = new Uint8Array(width * height * 4);
for (let y = 0; y < height; y += 1) {
  for (let x = 0; x < width; x += 1) {
    const [across, down] = [(x / width) * 2 * Math.PI, (y / height) * 2 * Math.PI];
    const wave = Math.sin(5 * across + 3 * down) + Math.sin(2 * across - 7 * down) + Math.sin(9 * down);
    const shade = wave > 0.8 ? 1.15 : wave < -0.8 ? 0.85 : 1;
    rgba.set([80 * shade, 145 * shade, 65 * shade, 255], (y * width + x) * 4);
  }
}
const texture = renderer.uploadTexture({ id: 40, width, height, rgba });
world.setGroundPicture(1, { texture, tile: [96, 48] });
// Dry, with waves the other way.
world.setGroundPicture(2, { texture, tile: [96, 48], tint: [1.6, 1.1, 0.8], mirrored: true });
world.put({ id: 1, tile: [0, 0], anchor: 'ground', picture: 1 });
world.put({ id: 2, tile: [1, 0], anchor: 'ground', picture: 2 });
```

- Draw the picture as level ground looks on the screen. In an isometric world,
  tile (0, 0) is the diamond whose back corner is the picture's top left corner,
  so its left half lies at the picture's right edge; tile (x, y) starts
  `(x - y) * tile[0] / 2` to the right of it and `(x + y) * tile[1] / 2` below. In a
  top-down world, tile (x, y) starts at `x * tile[0]` and `y * tile[1]`. All of it goes on at
  the opposite edge, and tiles below 0 follow the same rule.
- `tile` is the size of one tile in the picture's own pixels. The picture's
  width and height must be whole numbers of tiles, else `submitWorld` fails with
  `invalid-world`. `frame` takes the picture from a larger texture.
- Every tile is cut exactly along its edges, so tiles meet without a gap at any
  zoom, on slopes and on [bridges](#bridges-and-other-surfaces) too. Isometric art of its
  own ends in pixel steps instead. Where such ground lies next to a picture, single
  pixels along the border show that art over the picture, or what lies behind both.
  Put a picture under it to close them: a second ground object on the same tile, with a
  lower `rank` and `picture`.
- The object takes no `frame`, `pivot` or animation. Its `tint`, `cliff`, `water`
  and all else work as on other ground.
- Setting another picture under the same number changes all of its ground,
  without sending a tile again. For a picture with twice the detail, set one at
  half the size while the zoom is 1 or less: a renderer does not make pictures
  smaller well.
- In an isometric world, level and evenly sloping ground takes one quad a tile and
  one more where the picture's edge runs through it: 1.125 on average for 8 × 8
  tiles. Bent or unevenly shaded ground takes 16, or 20 at that edge.
- In a top-down world, an object takes one quad for each repeat of the picture
  under its footprint. Above 28,672 `submitWorld` fails with `limit-exceeded`: use a
  picture over more tiles, or several objects.

### Light

```ts
world.setLighting({ ambient: [0.25, 0.27, 0.4] }); // night; null shows art as drawn
world.setLight(1, { position: [4.5, 6.5], radius: 6, color: [1.1, 0.8, 0.5], flicker: { depth: 0.2, millis: 120 } });
world.setWalls(0, { origin: [0, 0], width: 24, height: 18, bodies: rock });
world.setAmbient(0, { origin: [0, 0], width: 24, height: 18, tiles: shares }); // darker indoors
world.put({ id: 3000, tile: [4, 6], anchor: 'standing', texture: flame, emissive: true });
```

- A colour of 1 shows art as it was drawn and 0.5 at half its brightness.
- `softness`, the radius of a light's source in tiles, sets how soft the edges
  of its shadows are; 0 makes them sharp.
- `setWalls` takes how much each tile stops, 0 to 255: `bodies` for whole tiles
  and `sides` for thin walls, four a tile, towards lower y, higher x, higher y
  and lower x. A tile whose body is 255 shows the light on its front,
  unless it is round.
- `rounds` in `setWalls` makes a body a round post in the middle of its tile,
  such as a tree's trunk, a pillar or a fence post: how far it reaches from there,
  in 32nds of a tile up to 8. It casts a slim, soft shadow, and the rest of its
  tile stays lit; a body that fills its tile leaves a dark one with hard edges
  behind it. 6 suits most trees and 2 a post. A lamp in the middle of its tile
  is not darkened by it. A post that goes through several levels without floors
  between them lets some light pass where the levels meet.
- `tileHeight` in `setLighting` lets lights reach other levels, up and down. It
  is how many art pixels are as high as a tile is wide, about 0.6 of
  `tileWidth` in isometric views. Each light then has a `height` in art pixels
  above its level, 16 by default, and `floors` in `setWalls` says how much each
  tile's floor stops. Give every level its floors: light falls through a level
  without any.
- `facing` in `setLighting` keeps light off the backs of `faces` and `shapes`:
  a lamp in a room no longer brightens the outside of its walls through a
  window, nor the sun the shaded side of a house. It counts for upright faces
  right behind the tile whose light they show, such as the outsides of walls and
  blocks, if their normals point towards higher x or higher y more than any
  other way. The ground, sprites and the sides of openings keep theirs, and so
  do `inside` panes unless they are set back a whole tile. Very wide views have
  coarser light with it, or light over a smaller area.
- `emissive` art takes no light. It lights nothing around it either, so give a
  lamp a light too.
- With light, fog fades from tile to tile.
- Moving or resizing a light, or changing its softness or the walls or floors
  near it, works out its shadows again. Its colour and `flicker` do not, but a changed
  colour or a flicker updates the light it gives in view on that frame.
- `setSky` lights the world from above, through whatever the walls and floors of
  all levels leave open. It needs `tileHeight`, and adds to `ambient`:

  ```ts
  world.setLighting({ ambient: [0.2, 0.2, 0.25], tileHeight: 29 });
  world.setSky({
    open: [0.45, 0.5, 0.6], // the whole sky: light in the shade, or starlight
    lights: [{ toward: sun(now), next: sun(now + step), blend, color: [0.85, 0.8, 0.7] }],
  });
  ```

  `toward` points at the sun along tile x, tile y and up; below the horizon it
  lights nothing. For a sun that moves, set `next` to its next place a step
  ahead, keep `blend` at 0 for at least 120 frames while its shadows are worked
  out, then raise it to 1. At the end of the step `next` becomes
  `toward`. The page works out the time of day.
- Tiles are under the open sky unless a level above has a floor there. For a
  cave or a house whose upper levels the page does not have, add a level that
  has `floors` in `setWalls` and no objects.
- `shadow` on an object casts a soft shadow that turns with the sun. Leave it
  out for art that has a shadow painted in. A world with a sky and light
  refuses more than about 10,000 slim ones with `limit-exceeded`.
- `setBloom({ threshold: 0.7, strength: 0.6, radius: 24 })` lets the bright parts
  of the world spread over what is around them, with or without lighting. A
  scene takes `bloom` in its options; its interface layer stays clear of it.
- `setRoundFog({ center: [12.5, 8], clear: 6, reach: 9 })` fades the finished world
  around a circle on the ground, on every level alike and with or without lighting,
  and `null` turns it off. `tint` and `grayscale` are as in `setFogStyle`. It moves
  freely and costs next to nothing to change, so let it follow the camera on every
  frame. `setFog` says what is known tile by tile, and changing it works out light
  again; use it for what must stay hidden.
- `setGrade({ tint: [0.8, 0.9, 1], contrast: 0.95, saturation: 0.7 })` changes the
  colours of the finished world, with or without lighting, and `null` turns it
  off. It costs little to change, so set values in between on each frame to go
  from one mood to the next. A scene takes `grade` in its options; its interface
  layer stays clear of it.
- `contact` on a standing object darkens the ground right under it, with or
  without lighting: `contact: { radius: 0.35, strength: 0.5 }`. It moves with
  `offset` and stays on the ground when `z` lifts the object.
- `water` on ground moves ripples and thin glints over its art, in the light that
  falls there: `water: { size: 1, speed: 1, flow: [0, 0], ripple: 0.5,
  glint: 0.5 }`. Give all tiles of a lake or river the same values, and the
  pattern runs on without seams. It moves with the clock of each submit, and
  jumps when `size`, `speed` or `flow` changes. Only worlds have it, not `scene`.
- Lights that reach too many tiles and levels together are refused, but only while there
  is lighting: `setLighting` can then be refused for lights set before it. With
  `tileHeight`, so can `setLevel` and `setStretch`, which bring more levels
  within reach.

### Particle effects

Fire, sparks, smoke and the like come from effect files.
[EFFECTS.md](EFFECTS.md) describes the file and how effects lie in a world; no
page code moves a particle.

```ts
const fire = renderer.effect(await (await fetch('fire.json')).json());
world.setEffect(1, { effect: fire, position: [4.5, 6.5], rank: 3 });

// One that ends by itself starts now, and is taken away once it is over.
// `lengthMillis` is undefined for an effect that goes on.
world.setEffect(2, { effect: blast, position: [8.2, 3.1], startMillis: clock });
if (blast.lengthMillis !== undefined && clock >= started + blast.lengthMillis) world.setEffect(2, null);

// One that somebody carries goes along in each frame, and leaves its flames behind.
world.moveEffect(1, { position: feet });

// One that goes on is told to end. It burns out, and is then gone by itself.
world.endEffect(1, clock);
```

- `renderer.effect(file, art)` checks a file and makes an `Effect` for any
  number of places in this renderer's worlds. A file that breaks a rule is
  refused with `invalid-argument` and the field: `emitters[1].life: the least is
  more than the most`. So is one with a field that is not known. `art` has
  the picture for each name in the file's `art` shapes: `{ leaf: { texture,
  frames } }`. The texture must be uploaded or composed before, and stay as for
  objects. The strips of a [figure library](#figure-library) go when nobody asks for
  them, so an effect should not show one for longer than its figure does.
- `setEffect(id, …)` puts an effect at a place, replaces it, or takes it away at
  once with `null`. IDs are the page's own and have nothing to do with those of
  objects. `clear` keeps effects. `clockMillis` of each submit moves them, so
  nothing has to be sent while they burn. A world holds at most 1,024 effects.
  Those that are over count until they are taken away, unless `endEffect` ended them, and one more refuses the
  submit with `limit-exceeded`.
- `height`, of either end, goes from 0 to 4,096 art pixels above the ground. Less
  than one pixel below it counts as 0, so that a page's own rounding does no harm.
  Anything else outside the limits is refused by `setEffect` with the field.
- `moveEffect(id, { position, height, to, level, surface, subLayer, jump })`
  takes an effect elsewhere at the clock of the next submit. What is left out
  stays as it was, but `surface` is 0 whenever there is a `level` without one,
  also the level it is on. Particles stay where they were born, unless the file
  has them `carried`. Between two submits the effect goes straight; with
  `jump: true`, and to another level or surface, it is put there. [More about moving](EFFECTS.md#in-a-world).
- Take `position` from the same fractional point as the `offset` of who carries
  the effect, and `height` for what flies. For a blade, give `position` and `to`
  as its two ends, and let the file's emitters start `"between"`.
- Moves are collected and handed over together with the submit, and several of
  one effect between two submits are one. Moving an effect that is not there does
  nothing. A page need not remember what it ended.
- `setEffect` on a number that is in use starts over, without the flames of
  before.
- `endEffect(id, clockMillis)` ends one softly. The world forgets it after
  `longestLifeMillis`, or at once if its level or surface is taken away. `endMillis` in `setEffect` ends one too, but the page takes
  it away.
- `rank` and `subLayer` settle its order on its own tile, as for objects. The
  `rank` of a person puts it on both sides of them. Large art and floors count
  strip by strip: see [order](EFFECTS.md#in-a-world).
- `over: true` puts it in front of everything in the world instead, for rain and
  snow. A storm of 12,000 drops then takes about half as much time on top of the
  world's own, and one draw call instead of a hundred or more. Nothing covers such an
  effect: no person, no hill and no roof, and its `flat` rings lie over people. So
  leave out the tiles under a roof, and use it only for what is small and
  everywhere. A fire, or snow around one tree, belongs between things. `rank` and
  `subLayer` order it among other such effects. See
  [over everything](EFFECTS.md#in-a-world).
- `seed` is the `id` when left out, so two fires with different IDs burn
  differently.
- Its `level`, and its `surface` if above 0, must exist when the changes are
  submitted, or the submit is refused.
- An effect's own light is not in the file yet: put a `setLight` beside it.

`setEffectStyle` holds for all effects of a world, for a page's settings:

```ts
const calm = matchMedia('(prefers-reduced-motion: reduce)');
const style = () => world.setEffectStyle({ amount: 1, still: calm.matches });
calm.addEventListener('change', style);
style();
```

- `amount`, from 0 to 1, shows a part of the particles. Those that stay keep
  their places, so a page can lower it at any time when frames take too long.
- `still` shows each effect without motion, and is not set by itself: follow what
  the system asks for, as above. Effects that end by themselves fade instead.
  Flashes and weather are better left out then, by the page.

`npm run bench:effects` measures what fires all over the view cost, standing and
moving, and heavy rain with and without `over`.

### Snow, ash and sand

Something can lie on the ground, the roofs and the tops of walls. [Cover](SCENE.md#cover)
says how it looks, and here is a yard in snow:

```ts
world.setCoverKinds({ yard: { joints: 'dark' }, roof: { joints: 'rows' } });
world.put({ id: 1, tile: [0, 0], anchor: 'ground', texture: paving, cover: 'yard' });
world.setCoverLand(0, {
  origin: [0, 0],
  width: 24,
  height: 18,
  open, // a number a tile: 255 under the sky, 0 in a house, null for one never seen
});
world.setCamera(world.onWholePixels({ center: player }));
// …then, while it snows:
world.setCover([{ least: 31, most: 204 }]);
```

- `setCoverKinds` names kinds of surface, at most 15, and comes before the objects that
  name one as their `cover`. Later calls add kinds or change those they name. What a kind
  leaves out follows from its `joints`: `dark` for paving and other art whose joints fill
  first, `rows` for roof tiles, `none` for grass and sand. Its three shares add up to 178.
- Objects take a `cover` if they are ground without `water`, with a
  [`picture`](#ground-pictures) or art of its own, or stand and have `shapes` or
  `faces`. Pictures that stand take none, nor do `emissive` objects. The upright sides of
  walls stay bare.
- Give walls a kind of their own with `soft: 255`: `wall: { soft: 255 }`. What lies on their
  tops then keeps the colour of the rim, a tone darker, and a garden wall in front of
  snowy ground still reads as a wall.
- `setCover` says how much lies in up to 8 areas: the `least` amid a street and the `most`
  beside walls, 0 to 255. From 179 on every surface that `holds` all is closed. It sends a
  few bytes and may change on every frame. `null` turns it off. So does `[]`, but then the
  land stays on the GPU, and the first flake costs no more than any other.
- `setCoverLand` says where something can lie on a level, row by row. Each list may be left
  out. `openAbove` is for roofs on that level and for surfaces such as bridges; a bridge has
  `open` 0 on the tiles below it. `areas` and `second` let two climates meet, and `place`
  says where more gathers. Three of them have a number for each corner of a tile:
  neighbours meet softly only if they give their common corner the same one.
- Say of a tile only what the viewer has been told, and `null` for what they have not
  seen. The numbers of a tile in view must not follow from a room that is not.
- `setCoverPart` lays new tiles over a level's land, one part or a list of them. That takes
  as long as they are many, and a little for all of the level's land, so keep a land about
  as large as what is in view. `area` is all of the level's land from then on, so a walk can
  send each edge that comes in. A [`TileWindow`](#sending-only-what-changed) does that by
  itself. If `submitWorld` refuses the changes, its parts are gone too: send the whole land
  again. The parts of one submit have at most 4,194,304 tiles together.
- Keep the camera on whole pixels with `onWholePixels`, or the pattern trembles as it moves.
- Without `setLighting`, ground, roofs and tops of walls that have a kind take plain light,
  as what lies needs some. They look as they do without cover, but take their fog tile by
  tile. All else stays as it was. This costs such a world about 1.5 ms more on a step.
- With `setLighting`, ground that has a kind takes its light and fog where its art lies to
  the pixel, up to half a pixel off. So some colours change a little when `setCover` turns
  from `null` to anything else, even if nothing lies: by a few steps of 255, and by up to
  about 20 at the edge of tiles that nobody has seen. Where something will fall, begin with
  `[]`.
- Ground with a `picture` keeps its colours then, with `setLighting` and without. Only
  where its `tint` times the slope light is above 2 is a tile that has a kind brighter
  than without cover: by up to about 30 steps with a tint of 2 and a slope light of 0.8.
- Put a roof on the level above its house, and give that level land of its own. A roof on
  level 0 under a level that has only `floors` lies in the shade of those floors.

`setCoverLook` gives other colours, as `#rrggbb`. This is ash on sand, half of which the
wind takes away again:

```ts
world.setCoverKinds({ dune: { holds: 128, soft: 40 } });
world.setCoverLook({ rim: '#5b5654', body: '#6c6765', deep: '#7b7674', pressed: '#494443' });
world.setCover([{ least: 90, most: 255 }]);
```

`npm run bench:cover` serves a town to try all of this in: how much lies in two climates, by
night and day, with the roof closed and open, and while somebody walks.

`npm run bench:weather` measures what lies on a street costs: none, a thin layer, a closed
one, and one that grows in every frame. It also times the first frames with it. It draws a
scene of the test kit, so it needs a bundle built with
`TILEWRIGHT_WEB_TEST_HOOKS=1 tools/build-web.sh`.

### Bridges and other surfaces

```ts
world.setHeights(heights); // the water and its banks
world.setSurface(0, 1, { origin: [4, 9], width: 2, height: 5, values: road }); // over it, on level 0
world.put({ id: 3000, tile: [4, 9], surface: 1, anchor: 'ground', texture: planks });
world.update(player, { tile: [4, 9], surface: 1 }); // steps onto the bridge
```

- A surface is more ground on the tiles of a level, with its own heights. It
  bends, takes slope light and contact shadows and is picked as the level's own
  ground is, and does not join it. Use a level instead for a storey that a
  cutaway should open or that has its own fog, light and walls.
- `surface` in `put` says which one an object is on. Without it, it is on the
  level's own ground. The page decides when somebody changes from one to the
  other: do so where both have the same height.
- A surface lies only where `values` has a number. Ground on its other tiles is
  refused with `invalid-world`, and so are objects on a surface that is not
  there. `null` removes a surface.
- Number surfaces from the lowest up. Whoever is on a lower one goes under a
  higher one where that lies above them.
- Light, walls and cast shadows stay the level's: a `shadow` falls on a bridge and
  again on the water below it. Give people on a bridge only a `contact` shadow.
- `doubleDraw` does nothing for objects below any higher surface of their level: one
  bridge turns it off for all of its level's own ground.
- For a road whose steps all bend, set `cliffThreshold` to its largest step and
  `linkedCorners`: `world.setStretch({ rule: 'max', cliffThreshold: 8, linkedCorners: true })`.
  Isometric standing art then stands on the bent ground at the front corner of
  its tile instead of at the tile's own height. Between two tiles, move `z` by
  the difference of those corners' heights. A `z` below 0 lowers the picture,
  but the ground then covers only part of what lies below the foot; to sink
  somebody evenly, clip the art instead.
- Bridges want `max`: with `mean` or `min`, a bank within the threshold of the
  water bends down at the corner beside it, and the deck then covers a little of
  who stands there.

### Levels, cutaways and fog

```ts
world.setLevel(1, { elevation: 40 }); // a storey 40 height units up
world.put({ id: 2000, tile: [12, 9], level: 1, anchor: 'ground', texture: floor });
world.put({ id: 2001, tile: [12, 9], level: 1, overhead: true, texture: roof, anchor: 'standing' });
world.setCutaway({ tile: [12, 9] }); // the player's tile: opens what covers it
world.setFog(0, { origin: [0, 0], width: 24, height: 18, tiles: seen });
```

- `setLevel` adds or replaces a level above or below 0, `null` removes it, and
  an object's `level` must exist when the changes are submitted.
- `setCutAtFloors(true)`, or `cutAtFloors` when making the world, ends standing
  art at the floor above its tile, in isometric worlds. Without it, a wall as
  high as its storey shows its top on the floor above, and a tall tree under a
  deck shows over the deck. A floor is ground or `overhead` art of a higher
  level or surface. One the cutaway opens, or drawn at less than half `alpha`,
  cuts nothing. Of art on several tiles only the part under a floor ends there.
  With it, split a wall that goes on past a floor over its own tile by storey,
  each part on its own level, and make a long wall one object a tile. Cut art
  counts as more quads: at zoom 1, a dense town of two storeys fits the limits
  on a screen of 2560 × 1440, but not on one of 3840 × 2160, and below zoom 1
  more is counted (see the table in
  [the architecture](ARCHITECTURE.md)).
- `setCutaway` hides the roof or floor connected over a tile and the walls on
  it, or fades them with `opacity`. Moving it to a tile nothing covers costs
  about as much as moving the camera; opening a surface also takes time for
  the tiles that could open.
- `showThrough` on a standing object, from 0 to 1, shows it faintly where other
  art covers it on the screen: `world.update(player, { showThrough: 0.5 })`. A
  cutaway opens only what is right above a tile, while a high walkway nearer the
  viewer can cover the player too. Parts in sight do not change, and `pick` still
  finds what is in front. Art drawn at less than half `alpha`, or faded that far
  by the cutaway's `opacity`, does not count as a cover; the translucent parts of
  its texture do. An object behind another one that shows through stays
  hidden there. Each such object is drawn twice; leave out what need not be found,
  such as scenery. Only worlds have it, not `scene`.
- `hiddenLine` on a standing object shows only a line along the edge of its art where
  it is covered, in place of the art, by the same rules. An object takes this or
  `showThrough`, not both:

  ```ts
  world.update(player, {
    hiddenLine: { color: [1, 1, 1, 1], inner: [0, 0, 0, 0.75], width: 1, light: 0.5 },
  });
  ```

  `inner` is a second line right inside the first; a dark one sets off a pale one on
  any ground. `width` is how thick each is, from 0 to 16 art pixels, rounded to whole
  pixels of the screen and at least one. `light` is how much of the light on the
  object and of the fog's `tint` they take, from 0, where they shine, to 1; the fog's
  `grayscale` does not change them. They lie on the art, so nothing appears around
  someone in plain sight. `update(id, { hiddenLine: undefined })` takes them away. To change over from `showThrough`, give
  `{ showThrough: undefined, hiddenLine: { … } }` in one update.

  Each such object counts for 10 times the raster samples of its art, or 26 times with
  `inner`, wherever it is: the most that drawing it can take if all of it is covered.
  `doubleDraw` adds the art once more, but no second line. That grows with the square of
  the zoom: 100 people of 48 × 64 pixels with `inner` take about 130 million at zoom 4
  and 290 million at zoom 6, which is above the default limit, so `submitWorld` fails
  with `limit-exceeded`. Give `hiddenLine` to fewer objects then, or raise
  [`maximumRasterSamples`](#limits). A world takes at most 65,535 such objects.
- `hides: false` on a standing object keeps it from counting as a cover for either.
  Give it to grass, lamp posts and other small things: they hide nobody, but would
  show specks of who stands behind.
- `faces` on a standing object draws flat four-cornered pieces instead of a
  texture, for things with a shape such as walls, roofs and rock:

  ```ts
  world.put({
    id: 7,
    tile: [4, 2],
    anchor: 'standing',
    faces: [
      {
        // The south side of the tile, 48 art pixels high.
        texture: brick,
        corners: [[0, 1, 0], [1, 1, 0], [1, 1, 48], [0, 1, 48]],
        uvs: [[0, 1], [1, 1], [1, 0], [0, 0]],
        normal: [0, 1, 0],
        lightTile: [0, 1],
      },
    ],
  });
  ```

  A corner is x and y in tiles from the first corner of the object's tile, and
  art pixels above its base. Faces draw in the order given, back ones first;
  the world has no depth buffer. The object draws where a sprite on
  its tiles would, strip by strip if there are several, so make a long wall one
  object a tile. `slopeLight` shades a
  face by its `normal`, or by `normals`, one a corner, to look round. In a lit
  world it shows the light of its `lightTile`, at most 8 tiles away. Set
  `wallTop` on the top of a wall, so that walls of its own level shade it from the
  sky the less the higher it lies in its storey, and at the storey's top not at
  all; `shapes` do so themselves. Say `'east'` on a wall at its tile's side towards x + 1
  and `'south'`, which `true` also means, on one towards y + 1: what
  [lies](#snow-ash-and-sand) there depends on it. It has no effect with more than 42 levels under
  `facing`. The object is hidden while its own front tile is unseen, so mark a
  wall's tile as seen when either side of it is. Faces do not block light
  (`setWalls` does), and textures do not repeat inside one. `pick` finds
  the object wherever one of its faces shows.
- `shapes` on a standing object describes walls, roofs and rock by what stands
  there, and the renderer builds the faces. They follow the rules above, and can
  stand beside `faces`:

  ```ts
  const stone = { texture: bricks, tiles: [4, 4], rise: 96 };
  const window = {
    span: [0.2, 0.8],
    heights: [16, 40],
    panes: [{ material: glass, alpha: 0.4 }],
    frame: { material: oak, width: 2, bars: true },
  };
  world.put({
    id: 8,
    tile: [4, 2],
    anchor: 'standing',
    shapes: [{ kind: 'wall', south: window, east: 'solid', height: 48, material: stone }],
  });
  ```

  | Shape | What it is |
  | --- | --- |
  | `wall` | A wall on the tile's front edges: its `south` side, its `east` side, both for an outside corner, or neither for the post of an inside one. A side is `solid` or has an opening with an optional arch, frame and panes. `joined` says that another tile's wall hides this one's end. |
  | `block` | A solid whose top has a height at each corner: level, slope, ridge, hip or valley. Its sides show down to the heights given for its neighbours. |
  | `eave` | The edge of a roof, past the tile. Roofs are blocks with eaves around them. |
  | `mound` | Rock or other rough ground: a mesh of heights. |

  A material's art repeats, and is placed by its tile in the world, so it
  runs on from one object to the next: `tiles` says how many tiles it covers
  first, and `rise` how many art pixels up a wall. Each repeat an object shows
  costs a face more, so art that covers several tiles is cheaper than small art,
  and looks less regular. A `mound`'s art lies flat on the screen instead, so that it never stretches.
  An opening belongs to one tile: at the tile's edge the wall still shows its
  thickness, so openings of two tiles do not join into one. One submit builds at
  most 1,048,576 faces from shapes (`limit-exceeded`). `setProjection` with other
  tiles builds every object's shapes anew.
- `setFog` takes 0 (never seen, not drawn), 1 (seen before) or 2 (visible) per
  tile, and `setFogStyle` sets how tiles seen before look.

[The world compiler](ARCHITECTURE.md#world-compiler) gives the exact rules.

### Packed objects

`change` on the binding takes the changed objects as little-endian records,
each a 212-byte head followed by 68 bytes per animation frame, 8 bytes per
animation frame if any has a pivot, 220 bytes per face and the object's shapes. Rust code can
use `tilewright_render_web::world::encode_object`.

| Word | Field |
| --- | --- |
| 0 | semantic ID (`u32`) |
| 1 | flags: bit 0 pickable, bit 1 double draw, bit 2 glow, bit 3 standing; bits 4–5 animation mode (0 loop, 1 ping-pong, 2 once), bit 6 overhead, bit 7 cliff art, bit 8 emissive, bit 9 shadow, bit 10 contact shadow, bit 11 water, bit 12 pivots, bit 13 underfoot, bit 14 hidden line, bit 15 does not count as a cover, bit 16 ground picture |
| 2 | layer rank (`u16`, low half) and sub-layer (`i16`, high half) |
| 3 | footprint width and height (`u16` each) |
| 4 | z (`i32`) |
| 5 | animation phase in milliseconds (`u32`) |
| 6–9 | tile x and y (`f64` each, whole numbers) |
| 10–11 | offset (`f32` x/y) |
| 12–13 | scale (`f32` x/y) |
| 14–15 | rotation in degrees, alpha (`f32`) |
| 16–19 | tint (`f32` RGB), greyscale (`f32`) |
| 20–25 | glow colour (`f32` RGBA), radius (`f32`), pulse in milliseconds (`u32`); zero without the glow flag |
| 26 | number of frames (`u32`); with the picture flag, the number of the ground picture instead, and no frames follow |
| 27 | level (`i16`, low half) and surface (`u16`, high half) |
| 28–30 | shadow height, radius and strength (`f32`); zero without the shadow flag |
| 31–32 | contact shadow radius and strength (`f32`); zero without the contact flag |
| 33–38 | water size, speed, flow x and y, ripple and glint (`f32`); zero without the water flag |
| 39 | how strongly it shows through what covers it (`f32`) |
| 40 | number of faces (`u32`) |
| 41 | number of shapes (`u32`) |
| 42–45 | hidden line colour (`f32` RGBA); zero without the hidden line flag, as are words 46–51 |
| 46–49 | hidden line inner colour (`f32` RGBA) |
| 50–51 | hidden line width and light (`f32`) |
| 52 | kind of surface for cover (`u32`): its place among the kinds, from 1; 0 for none |

Up to 0.57, the head had 208 bytes, without word 52. Up to 0.43, the head had 168 bytes, without words 42 to 51.

Up to 0.28, word 27 was the level alone, as an `i32`. For level 0 and above such
a record still reads the same; one below 0 now names surface 65535 and is
refused, so write the level as an `i16` and the surface as 0.

With bit 7, one more frame record with no duration follows the animation's:
the cliff art.

| Word of a frame | Field |
| --- | --- |
| 0–1 | resource ID, low and high 32 bits |
| 2–3 | resource revision, low and high 32 bits |
| 4–7 | texture rectangle x, y, width, height (`u32`; all zero for the whole texture) |
| 8 | milliseconds shown (`u32`) |
| bytes 36–67 | the texture's SHA-256 digest |

With bit 12, two `f32` for each of the animation's frames come next: its pivot x
and y, or twice NaN for a frame without one.

The faces come next. An object with faces or shapes still has one frame, which
is not drawn; `World` gives it the art of the first shape or face.

| Word of a face | Field |
| --- | --- |
| 0–11 | corners (`f32`, four times tile x, tile y and art pixels up) |
| 12–19 | corner texture coordinates (`f32`, four u/v pairs) |
| 20–31 | corner normals (`f32`, four x/y/up triples) |
| 32–35 | corner shades (`f32`) |
| 36 | alpha (`f32`) |
| 37 | tile whose light it shows, x and y (`i8` each, bytes 0 and 1); byte 2: 1 for the top of a wall on its tile's south side, 2 on its east side, otherwise 0; byte 3: 0 |
| 38–54 | its art, as a frame record with no duration |

With shapes, one word follows with the tile width (low half) and height (high
half; 0 for top-down tiles) they are built for, and then the shapes, one after
the other. Values are `f32` unless a list says otherwise; flags are 0 or 1.
*Art* is a frame record with no duration. A *material* is its tiles along and
down, its rise, and its art for south, east and top.

| Shape | Words in order |
| --- | --- |
| wall | 1; height, base, thickness, soften; flag for coping; south and east (0 open, 1 joined, 2 solid, 3 opening); material; coping, if any; the openings |
| opening | span, heights, arch, depth; number of panes; flag for a frame; each pane's alpha, shade, flag for inside light and material; the frame's width, flag for bars and material |
| block | 2; 4 heights; 2 south, 2 east; base; 4 shades; flag for sides; material; sides, if any |
| eave | 3; side (0 north, 1 east, 2 south, 3 west); height, over, fall, 2 ends, shade, trim height; flag for trim; material; trim, if any |
| mound | 4; steps (`u32`); relief; 2 repeats; flag for shades; art; `(steps + 3)²` heights; `(steps + 1)²` shades, if any |

### Packed cover

`setCover` on the binding takes one buffer: the least and the most of 8 areas, 16 bytes; then
red, green and blue of the rim, the body, the deep parts and the trodden ones, 12 bytes; then
7 bytes for each kind: `holds`, its joints (0 none, 1 dark, 2 rows), the shares of its
patches, joints and grain, `soft` and `trodden`.

`setCoverLand` takes 16 bytes a tile, row by row:

| Byte | Field |
| --- | --- |
| 0 | how open the level's own ground is |
| 1 | the same for what lies above it |
| 2–3 | its two areas; byte 2 is 255 for a tile that the viewer knows nothing of |
| 4–7 | the second area's part at each corner |
| 8–11 | the place of each corner |
| 12–15 | the same for what lies above |

`setCoverParts` takes all parts of a submit in one call: 9 numbers for each, which are the
level and then x, y, width and height of all its land and of the new tiles; and those tiles
of all parts, one after another. Parts come after whole lands and lie over one another in
their order.

## Page helpers

Small modules for what most pages that draw a world need. The renderer does not
use them, and bundlers leave out those that a page does not import.

### Creating a renderer with a fallback

A browser may offer a backend that then does not work, and a canvas that one
backend has begun with is of no use to the other. `createRenderer` takes a
function that makes canvases, and tries each backend on a new one:

```ts
const { renderer, canvas, failures } = await createRenderer(() => document.createElement('canvas'), {
  width: 1280,
  height: 720,
});
document.body.append(canvas);
for (const { backend, error } of failures) console.warn(`${backend} does not work: ${error.message}`);
console.log(`drawing with ${renderer.backend}`);
```

- `backends` is the order, `['webgpu', 'webgl2']` by default. Put the backend a
  viewer chose first. If one stops drawing (`device-lost`, `internal`), call
  `createRenderer` again with that one last.
- Each backend loads its own bundle. WebGPU without an adapter counts as failed
  before its bundle is loaded or a canvas made.
- If no backend works, it rejects with the code of the first and a message with
  every reason; `cause` is an `AggregateError` of them all. `invalid-argument`
  rejects at once, as another backend would not mend it.

### Sending only what changed

Heights, walls, ambient light and fog go to the renderer as rectangles, and a
change of any works out light again. A `TileWindow` is the part of a large map
around a point, moves in steps, and sends a list only if it differs from the last:

```ts
const tiles = new TileWindow(world, { width: 64, height: 48, step: 8, center: player });
const fog = new Uint8Array(tiles.size);

function update() {
  tiles.follow(player); // true when it moved
  fog.fill(0);
  for (const [x, y] of seen) {
    const at = tiles.index(x, y);
    if (at >= 0) fog[at] = 2; // -1: outside the window
  }
  tiles.setFog(0, fog); // true when it was sent
}
```

- `setHeights`, `setLevel`, `setFog`, `setWalls` and `setAmbient` take what the
  world's setters take, for the whole window row by row. They copy what they
  send, so lists can be filled again. `null` takes a level, its fog, walls or
  ambient light away.
- When `follow` returns true, the places in every list belong to other tiles: fill
  and send all of them again.
- Outside the window the world has its defaults: height 0, no walls, all ambient
  light, and *visible* fog. The point stays at least half a side less `step` from
  each edge, so make a side the tiles in view, with what reaches into it, and two
  steps more. Only the outermost tiles then bend and shade differently from those
  of the whole map, as they do not know the heights beyond; keep them out of view.
- `setCoverLand` does not compare: the land has 16 numbers a tile. Its third argument says
  what changed since the last call, as rectangles of the map, and the window adds the tiles
  that came into it. `[]` stands for no change, and without it all of the land is sent:

  ```ts
  tiles.setCoverLand(0, { open, place }, [{ origin: [12, 9], width: 2, height: 2 }]);
  ```
- An `area` as the last argument sends only that rectangle of the window, for
  levels with few tiles. The defaults then begin at its edge.
- Set these things through the window only. If `submitWorld` refuses the changes,
  call `forget()` and send everything again; after `busy` that is not needed. Do the
  same for another map: `forget()` takes away all levels, fog, walls, ambient light
  and land that the window sent, so objects on those levels have to go too.

### Fades

`Fades` lets objects appear and go over a time. `show` and `hide` replace `put`
and `remove`:

```ts
const fades = new Fades(world, { millis: 250 });
fades.show({ id: 900, tile: [12, 9], anchor: 'standing', texture: wolf }, now);
fades.hide(901, now);
// …then, each frame:
const fading = fades.frame(now); // false once nothing fades any more
renderer.submitWorld(world, { clockMillis: Math.floor(now) });
```

- `show` changes an object that is there already without a fade, and one that is
  on its way out comes back from as far as it is. Its third argument is the part
  that shows at once: 1 for no fade, or what `remove` returned for an object with
  another ID that this one replaces.
- `pick` does not report an object on its way out as `object`; ground still counts as
  `ground`, with its old ID. It stays in the world until `frame` removes it.
  `remove` and `removeGhosts` do so at once.
- If a submit is refused while objects are on their way out, for example because
  their ground, level or texture is gone, it is made without them: all of them
  are gone at once. To keep the others, remove the ghosts of a level before it.
- Shadows fade in `shadowSteps`, 4 by default, since each step works out the
  light around the object again. `contact` shadows fade with the art.
- `World.update` may change an object that fades, but not its `alpha`, `shadow`,
  `pickable` or `doubleDraw`; `show` it again for those. `doubleDraw` is off meanwhile.
- `millis: 0` turns fading off, for viewers who prefer reduced motion.
- Whenever you call `world.clear()`, call `fades.clear()` too, or an old fade goes on
  with a new object of the same ID. After a submit that is refused all the same, call
  both and show everything again.

### Outlines

`outline` makes the outline of a picture from its pixels, as a texture to draw
over it, for example under the pointer:

```ts
const line = outline({ width, height, rgba }, {
  lines: [{ color: [1, 0.85, 0.35, 1] }, { color: [0, 0, 0, 0.8] }], // from the inside out
});
const texture = renderer.uploadTexture({ id: 50, ...line });
world.put({ id: 1900, tile: [12, 9], anchor: 'standing', rank: 6, pickable: false, texture, offset: [0, line.edge] });
```

It is `edge` pixels larger than the picture on each side. Standing art hangs from
its bottom centre, so add `edge` to the picture's own vertical `offset`, times its
`scale`.

For a picture with a [`pivot`](#worlds) `[px, py]`, give the outline the pivot
`[px + line.edge, py + line.edge]` and the same `offset` as the picture. That goes
for flat ground too, and keeps the two together at every `scale` and at zooms such
as 1.25, where without pivots they can lie a pixel apart.

`minimumAlpha`, 128 by default, is what counts as part of the picture.

### Checking a PNG

A small file can claim a huge picture, which the browser makes room for when it
decodes it. `checkPng` reads the size it states, from a `Blob` or bytes, and
refuses what is not a PNG (`invalid-texture`) or too large (`limit-exceeded`):

```ts
await checkPng(blob, { maximumSide: 1024 });
renderer.uploadImage(1, await createImageBitmap(blob));
```

With `maximumSide` that is the only limit. A picture of 2,048 × 2,048 passes here, but
is a few bytes too large for one texture. Without it the picture must fit a
texture: 8,192 pixels a side and 16 MiB. Only the first bytes are read, so
decoding can still fail.

## Packed scenes

A scene crosses into WebAssembly as one buffer of 188-byte little-endian
records, one per quad, so a frame of thousands of quads costs one copy. The
scene-wide values (revision, clock, viewport, scale and clear colour) travel
beside it. `SceneBuilder` writes the records; Rust code can use
`tilewright_render_web::packed::encode_quad`.

| Word | Field |
| --- | --- |
| 0 | semantic ID (`u32`) |
| 1 | part (`u16`, low half) and depth (`i16`, high half) |
| 2 | painter order (`u32`) |
| 3 | flags: bit 0 pickable, bit 1 linear, bit 2 glow, bit 3 frame, bit 4 spot; bits 8–9 layer (0 world, 1 effect, 2 interface) |
| 4–5 | resource ID, low and high 32 bits |
| 6–7 | resource revision, low and high 32 bits |
| 8–11 | frame x, y, width, height (`u32`; zero without the frame flag) |
| 12–19 | corner positions (`f32`, four x/y pairs) |
| 20–27 | corner texture coordinates (`f32`, four u/v pairs) |
| 28–31 | colour (`f32` RGBA) |
| 32 | greyscale (`f32`) |
| 33–36 | glow colour (`f32` RGBA; zero without the glow flag) |
| 37–38 | glow radius (`f32` u/v; zero without the glow flag) |
| bytes 156–187 | the texture's SHA-256 digest |

Unknown flags, an unknown layer, frame or glow values without their flag, a
buffer that is not whole records, more quads than the scene limit (checked
before decoding) and a texture the store does not hold under that exact
digest are rejected. `SceneBuilder` stops at the same quad limit before it
allocates more. The
decoded quads then pass the full scene validation.

## Limits

- Scenes have the native limits: 131,072 quads, 8,192 pixels per side,
  16,777,216 pixels, 4,096 distinct textures and, by default, 268,435,456 raster
  samples.
- Raster samples bound overdraw. A world counts every object as if it were in
  view, and the count grows with the square of the zoom, so a dense world kept
  around a player can reach the bound at high zoom although far less is drawn.
  Raise it then with `maximumRasterSamples`, from 1 to 4,294,967,296, when you
  create the renderer: the graphics card still draws only what is in view, but
  `readFrame` and `renderReference` go through all of that on the CPU and can
  block the page for seconds.
- [Particle effects](#particle-effects) take what the objects in view leave of the
  raster samples. An effect without room is left out, and the submit does not fail.
- A texture is at most 8,192 pixels per side and 16 MiB as an envelope
  (about 4.2 megapixels, for example 2,047 × 2,048).
- Each renderer has its own texture store, holding at most 256 MiB of
  envelopes and 16,384 textures; handles do not cross renderers. The
  renderer keeps its own decoded copy of each texture a scene uses, within
  the native 256 MiB working set, plus the GPU copy: 8 MiB as long as they find room
  there, then 128 MiB at once, on phones too, and 256 MiB when those are full. Another
  16 or 48 MiB come once snow or the like can lie on roofs. A texture that is wider or
  higher than 2,048 pixels or finds no room there comes on top
  ([ARCHITECTURE.md](ARCHITECTURE.md#pictures-on-the-card)).
- Devices use wgpu's downlevel limits, WebGL2's for WebGL2, with the
  adapter's 2D texture size up to 8,192, not every limit the adapter
  offers.
- `frame_cpu_micros` and `startup_micros` are zero in browsers, where Rust has
  no clock; measure time with `performance.now()`.
- Readback never blocks the page: the renderer checks once per browser task
  until the mapping settles. WebGPU settles it from the browser's event
  loop; WebGL2 reports finished GPU work only between tasks.

## Browser tests

`packages/tilewright-render/test/smoke.test.mjs` serves the package on
`http://localhost` (WebGPU requires a secure context) and drives headless
Chromium with `playwright-core`. For each of WebGL2 and WebGPU it:

- builds the corpus atlas scene (`test/fixture.js`, a port of testkit's
  `atlas_scene`) with the TypeScript API;
- checks that the CPU reference renders it to the corpus manifest's exact
  digests, so the packed records reproduce the Rust scene exactly;
- checks that the GPU frame's semantic, depth and coverage planes equal the
  reference and that its RGBA is within one 8-bit step or, with smooth edges, up
  to 22 steps in at most 12 pixels;
- checks the presented canvas pixels, typed errors, and a resize;
- builds the corpus world views as [worlds](#worlds) (`test/world-fixture.js`)
  and checks them the same way, changes one and compares it with a world built
  afresh, and checks that a refused change leaves the world and scene as they
  were. In bent terrain a pixel may match a neighbouring pixel of the
  reference instead. In the world with pivots two pixels may match none, where
  narrow ground or a contact shadow changes the neighbours in the reference;
  on flat ground that world has to match in every pixel;
- covers a town (`test/cover-town.js`) with the calls for [snow, ash and sand](#snow-ash-and-sand),
  compares it with the reference, and walks through it with a window that sends only new
  tiles beside one that sends all: every frame has to be the same;
- draws a small world with the [page helpers](#page-helpers), and lets
  `createRenderer` fall back from this backend to the other;
- submits a scene and a world that need exactly `maximumRasterSamples`, and ones
  that need more, and effects with and without room below it.

`test/figures.test.mjs` composes, on both backends, the figure that a Rust test
pins and expects the same digest, draws it, and checks that sheets with a
gamma value, a colour profile or soft edges decode unchanged.

Another test loses WebGL2 contexts through `WEBGL_lose_context`: while idle,
before the first frame and during a readback, each expecting `device-lost`;
and with the loss hidden from the renderer, where only `destroy` ends the
waiting readback, with `destroyed`. It checks that `create` on a lost canvas
fails with `device-lost`, and that renderers created and destroyed 20 times
on one canvas draw each time while another keeps drawing. Two more, one for
each backend, lose the context or the device as the large block of pictures
is made, and expect the next renderers, of either bundle, to draw everything
without blocks. A loss long after a block was made, or `destroy` soon after,
leaves the next renderer its blocks. A third loses the context after a frame
and destroys the renderer without another call.
Three trap tests make the module panic in `submit`, inside a readback and
inside `create`, and expect `internal` from every renderer of the `full`
bundle while a `webgpu` bundle renderer keeps working; they need the test
hooks. Each test fails after two minutes rather than hanging.

The browser is never downloaded. `TILEWRIGHT_CHROMIUM` names a Chromium
executable; otherwise `PLAYWRIGHT_BROWSERS_PATH` selects Playwright's
installed browsers; otherwise the installed Google Chrome is used.

The tests run WebGPU and WebGL2 on SwiftShader, Chromium's CPU
implementation, on every machine:

```text
--enable-unsafe-webgpu --enable-features=Vulkan --use-vulkan=swiftshader
--use-angle=swiftshader --use-webgpu-adapter=swiftshader
```

So a developer machine renders exactly as the GPU-less CI runner does.
SwiftShader has to back Vulkan and ANGLE as well as WebGPU: with any other
compositor, presenting to a WebGPU canvas destroys the device in headless
Chromium.

| Where | WebGL2 | WebGPU |
| --- | --- | --- |
| CI (GitHub `ubuntu-24.04`, no GPU, in the `Validate web-and-release` job, which `Renderer validation` requires) | Chrome, SwiftShader | Chrome, SwiftShader |
| Any developer machine | Chrome, SwiftShader | Chrome, SwiftShader |

Both backends are required, by `npm test` as by `tools/validate-web.sh`.
`TILEWRIGHT_REQUIRE_WEBGPU=0` skips WebGPU, rather than failing, on a browser
that offers no WebGPU adapter, and runs the frame-time bench in
`tools/validate-web.sh` on WebGL2 only. The tests check correctness, not speed,
so they do not need a GPU; the [frame-time harness](FRAME-TIME.md) measures
speed.
