# World-view files

`tilewright-render world VIEW.json OUTPUT.png [--reference]` renders one frame
of a tile world from a `tilewright.view/1` file. The file is plain JSON holding
the same data as `tilewright_render_world::WorldView`. Consumers such as the
world toolkit or a game's content tools write it; the renderer never reads
game content directly.

The command compiles the view with `tilewright-render-world`, renders it with
the wgpu backend (or the CPU reference with `--reference`), and writes a PNG.
The output path must not exist; the write is atomic and never overwrites.

## Inputs and trust

- Every texture is listed explicitly with a path relative to the view file
  and the SHA-256 of the file's bytes as 64 hexadecimal digits in either case,
  checked for form before the file is opened. Paths are at most 4,096 bytes,
  `/`-separated, with no empty, `.` or `..` components. On Unix the view's directory is opened once, and the
  view file and each texture are opened through that handle, one directory at
  a time without following symbolic links and without waiting on FIFOs, so a
  path can neither leave the directory nor stall even if the directory or its
  ancestors change while the view loads.
  Elsewhere a path must stay inside the directory once symbolic links are
  resolved. A mismatch fails before anything is drawn. Nothing else is read
  from disk and nothing is fetched.
- Unknown and repeated keys are errors, so a misspelled or duplicated field
  fails rather than being silently ignored or overridden. A camera takes only
  its own projection's tile keys.
- View files are capped at 64 MiB, and texture files at 16 MiB each and 256 MiB
  together; reads stop at the cap even if a file grows while it is read. A view
  holds at most 2,097,152 JSON values, counted before the file is parsed, and
  lists at most 4,096 textures, 131,072 objects, 1,024 frames per animation and
  262,144 animation frames in total, 4,194,304 height-field cells, and 131,072
  quads: every quad the objects and their double-drawn repeats emit (16 for a
  bent isometric tile, 2 for a glowing object, and all pieces of standing art
  over several tiles: about 20 for 2 × 2 tiles), counted before off-screen
  objects are culled. Counts are checked before their entries are read. Each
  image is at most 8,192 px per side and decodes to at most 16 MiB; all textures
  together decode to at most 256 MiB. Sizes are checked from the image's
  header before decoding. The GPU device may impose a lower bound, which is reported as
  an error. The compiled scene must also fit the default scene limits, including
  268,435,456 raster samples of overdraw and glow work, charged for every object
  as if it were in view.
- PNG input may be RGBA, RGB, greyscale, greyscale with alpha, or indexed;
  16-bit channels are reduced to 8 bits. Text and ICC metadata chunks are
  skipped unread, so no compressed metadata is inflated.
- A texture may also be a WebP [saved without loss](FIGURES.md#saving-sheets), told
  apart by its first bytes, whatever its `path` ends in. One with loss or an
  animation is refused. A WebP has no checksum of its own; its `sha256` in the view
  finds any damage. The decoder can take hundreds of megabytes for a file made to
  need them, so draw only views whose files you trust. It is exact for files from
  the usual encoders, but reads some rare valid ones otherwise than a browser does.
- Every object is validated whether or not it is in view, and every animation
  frame whether or not the clock selects it, so panning or advancing the clock
  never turns a valid view into an invalid one. Object IDs are nonzero and
  unique, and each object names exactly one of `texture` and `animation`.
  A `pivot` goes with `texture`, or with a frame of an `animation`, and both its
  numbers are from -16,384 to 16,384.
  Ground objects take no `offset`, `z`, `scale`, `rotation` or `glow`,
  top-down ground takes no `pivot`, isometric ground keeps the 1 × 1 footprint (cut a picture over several tiles into one-tile pictures), only standing objects take `underfoot`, and no ground footprint covers
  a tile whose height is `null`. A glow radius is at most the width and height
  of every frame of its object. A frame `rect` is nonempty and lies inside its
  texture, an animation's frame durations sum to at most 4,294,967,295 ms, and
  in an animation of several frames either every frame lasts at least 1 ms or
  every frame lasts 0 ms (see [animation](#animation)). These animation
  checks fail while the view loads, naming the object, the frame and the
  reason, for example `objects[2].animation.frames[1]: lasts 0 ms while other
  frames last longer; give "millis" or "frame_millis"`. `double_draw` is for opaque art: it is
  rejected together with an `alpha` below 1 or a `glow`, and translucent
  texels inside double-drawn art still composite twice by design. Isometric
  views rarely need it since 0.9 (see [isometric draw order](#isometric-draw-order)).
  View files have no fields for `show_through`, `hidden_line`, `hides`, `cover` and
  [ground pictures](ARCHITECTURE.md#world-compiler), which are for Rust and the browser
  package.
  Every quad an object produces, after zoom, scale, rotation, glow padding and
  terrain bending, spans at most 8,191 px on each axis.

## Fields

```jsonc
{
  "format": "tilewright.view/1",      // required
  "revision": 1,                      // default 1
  "clock_millis": 0,                  // drives animation and glow pulses
  "camera": {
    "projection": "isometric",        // or "top_down"
    "tile_width": 48,                 // isometric only
    "tile_height": 24,                // isometric only
    "tile_size": 32,                  // top_down only
    "center": [24.0, 24.0],           // tile coordinates at the viewport centre
    "zoom": 1.0,                      // default 1
    "width": 1024,                    // output size in pixels
    "height": 768,
    "sampling": "nearest"             // or "linear"
  },
  "clear_color": [0.0, 0.0, 0.0, 1.0],
  "stretch": {
    "enabled": true,                  // default true
    "rule": "mean",                   // "mean", "max" or "min"
    "cliff_threshold": 24,            // optional
    "linked_corners": false,          // default false; see "Linked corners"
    "pixels_per_unit": 1.0            // screen pixels per height unit
  },
  "ground_layer_ranks": 3,            // ranks below this are ground layers
  "heights": {                        // optional
    "origin": [0, 0],
    "width": 48,
    "height": 48,
    "values": [0, 0, 8, null]         // row-major; null means no ground there
  },
  "textures": [
    {"id": 1, "path": "art/grass.png", "sha256": "…64 hex digits…"}
  ],
  "objects": [
    {
      "id": 1,                        // semantic ID reported in picking
      "tile": [3, 4],                 // head tile
      "rank": 1,                      // render-layer rank
      "anchor": "ground",             // "ground" or "standing"
      "texture": 1                    // or "animation" below
    },
    {
      "id": 2, "tile": [5, 5], "rank": 3, "anchor": "standing",
      "animation": {"frames": [1, 2], "frame_millis": 200, "phase_millis": 0},
                                      // or frames from a sheet; see "Animation"
      "footprint": [2, 1],            // default [1, 1]
      // "pivot": [8.0, 24.0],         // with "texture" only; see "Pivots"
      // "underfoot": true,           // standing art that others stand on, such as a bed
      "sub_layer": 0,
      "offset": [0.0, -4.0],          // art pixels
      "z": 6,                         // extra height units
      "scale": [1.0, 1.0],
      "rotation": 0.0,                // degrees clockwise
      "alpha": 1.0,
      "tint": [1.0, 1.0, 1.0],
      "grayscale": 0.0,
      "glow": {"color": [1.0, 0.6, 0.1, 0.9], "radius": 3.0, "pulse_millis": 1000},
      "double_draw": false,
      "pickable": true
    }
  ]
}
```

The comments above are for this document only; view files are strict JSON.

## Footprints

A footprint of several tiles is for things that fill those tiles from the
ground up, such as a wall or a table. What stands on one spot and only spreads
above, such as a tree, a lamp or a sign, gets the footprint of its foot.
In an isometric world the art draws in strips, each in its place among what
stands before and behind that part of the footprint.

## Pivots

Standing art has the middle of its bottom edge at the front of its footprint.
A `"pivot": [x, y]` beside an object's `texture`, or in a frame of its
animation, names another point of the picture to lie there: in the picture's own
pixels to the right of and down from its top left corner, also outside it. Frames
of different sizes hold still when each names the same point of what it shows.

A pivot scales with the object and moves its picture, glow and picking, but not
its shadows or its place in the order. The picture takes the light where it then
lies, as with `offset`. `rotation` turns the placed picture around its own
centre. In isometric views it also places ground art that is narrower than its
tile, with the pivot on the tile's front corner. Top-down ground is stretched over
its footprint and takes none.

Pictures that must stay together, such as the layers of a figure or its standing
and walking animations, should all name a pivot or none. Where a texel is not a
whole number of pixels wide, one with a pivot and one without shift against each
other by a pixel as the camera moves, even if the pivot is the middle of the
bottom edge. At a zoom with many decimals, such as 1.3797, frames of other sizes
may also differ in one row or column of pixels, since each edge is rounded to
1/256 px.

## Linked corners

Without `linked_corners`, each tile leaves out the neighbours at a corner that
differ from itself by more than `cliff_threshold`. On a hillside that rises
along both axes, the tile across a corner is twice as far away as the ones
beside it. With a tight threshold one tile then leaves it out and its
neighbour does not, and a crack opens between the two.

With `"linked_corners": true`, the tiles around a corner that share a side and
differ by at most the threshold are linked, and all tiles linked to each other,
even through others, give the corner one height by the `rule`. Tiles that are
linked therefore always meet along their whole edge:

- A difference of exactly the threshold links, as it blends without the option.
- A tile whose height is `null` links to nothing and adds nothing.
- A tile outside the field links as height 0, so ground there meets the
  field's, but adds no height of its own: the field's edge does not sag.
- A step past the threshold stays sharp, except at a corner where the other
  tiles around it lead from one side to the other in steps within the
  threshold. There the cliff runs out, and its faces narrow to nothing.
- The slope light counts slopes between linked neighbours, not the cliffs
  between tiles that are linked only through others.
- Isometric standing art without `faces` stands on the bent ground at the front
  corner of its tile, not at the tile's own height: on a slope it moves by up
  to one step, or two where the ground rises along both axes.

A view file holds one level with one surface. Fields for what lies above that,
such as `cut_at_floors`, are only in `WorldView`.

## Animation

An object's `animation` lists its frames in order. Each frame is either a
texture ID, which shows the whole texture, or an object:

```jsonc
{"texture": 4, "rect": [32, 0, 16, 24], "millis": 120, "pivot": [8, 24]}
```

- `rect` is `[x, y, width, height]` in texels: one frame of a sprite sheet or
  atlas. Without it the frame shows the whole texture. The rectangle must be
  nonempty and lie inside the texture. The frame then is art of the
  rectangle's size: standing art puts the rectangle's bottom centre, or the
  frame's `pivot`, on the front of its footprint, ground maps the rectangle onto its tile, and scale,
  the glow radius limit and picking all use the rectangle, never the rest of
  the sheet. Frames from one sheet count as one texture.
- `millis` is how long the frame shows. A frame without it lasts the
  animation's `frame_millis` (default 0).
- `mode` is `"loop"` (the default), `"ping_pong"` or `"once"`.
- `phase_millis` (default 0) is added to the view's `clock_millis`, so objects
  sharing an animation need not move in step. `"once"` ignores it.

Frame i shows from the sum of the durations before it until that sum plus
its own duration. With total duration T:

- **loop** shows the frame at (clock + phase) mod T.
- **ping_pong** runs forward through every frame, then back through the inner
  frames only, so neither end frame shows twice in a row: frames 0, 1, 2, 1,
  0, 1, … for three frames, and 0, 1, 0, 1, … for two. One turn lasts T plus
  the inner frames' durations.
- **once** runs from clock 0, not from the phase, and shows the last frame
  from clock T on for good. Every such object therefore starts together, and
  a consumer replays it by moving the clock back to 0.

An animation whose frames all last 0 ms shows its first frame in every
mode, as `"frame_millis": 0` always did. Otherwise every frame of a
multi-frame animation lasts at least 1 ms. The durations sum to at most
4,294,967,295 ms (about 49.7 days). The clock is a full 64-bit value and the
arithmetic is exact at every clock, so a given clock shows the same frame on
every backend and in the CPU reference.

A worked example. A 64 × 32 sheet holds four 16 × 32 frames of a lantern in a
row; texture 4 is that sheet:

```json
"animation": {
  "mode": "ping_pong",
  "phase_millis": 50,
  "frames": [
    {"texture": 4, "rect": [0, 0, 16, 32], "millis": 300},
    {"texture": 4, "rect": [16, 0, 16, 32], "millis": 100},
    {"texture": 4, "rect": [32, 0, 16, 32], "millis": 100},
    {"texture": 4, "rect": [48, 0, 16, 32], "millis": 500}
  ]
}
```

T is 1,000 ms and one turn 1,200 ms: forward 0–300 frame 0, 300–400 frame 1,
400–500 frame 2, 500–1,000 frame 3, then back 1,000–1,100 frame 2 and
1,100–1,200 frame 1. At clock 0 the time is 50, so frame 0 shows; at clock
1,000 it is 1,050, frame 2; at clock 1,150 it is 0 again, frame 0. With
`"mode": "once"` the phase is ignored: clock 0 shows frame 0, clock 450
frame 2, and every clock from 1,000 on frame 3. The lantern always draws
16 × 32 px at zoom 1, standing on its tile like a 16 × 32 image would.

### Migrating from 0.9

The 0.9 file form, `{"frames": [1, 2], "frame_millis": 200}`, loads
unchanged and draws the same frames; a uniform animation now only fails
where its frame count times `frame_millis` passes the period bound. In the
Rust API (`tilewright-render-world` 0.10):

- `Animation` holds `frames: Vec<AnimationFrame>`, `mode: AnimationMode` and
  `phase_millis`. `frame_millis` is gone; each `AnimationFrame` has a
  `texture`, an optional `rect`, its own `millis` and, since 0.27, an optional
  [`pivot`](#pivots). As that holds floats, `AnimationFrame` is no longer `Eq`
  or `Hash`; code that builds one field by field adds `pivot: None`.
- `Animation::still(texture)` is unchanged. Replace
  `Animation { frames, frame_millis, phase_millis }` with
  `Animation::uniform(frames, frame_millis, phase_millis)`, which builds the
  same loop of whole textures. `Animation::sheet(texture, rects,
  frame_millis, phase_millis)` builds a one-rate loop of sheet rectangles, for
  example from `SpriteSheet::frame`. Set `mode` with
  `Animation { mode: AnimationMode::PingPong, ..Animation::sheet(…) }`.
- Code that read `animation.frames[i]` as a `TextureRef` reads
  `animation.frames[i].texture`; a frame's drawn size is
  `AnimationFrame::size()`.
- Consumers that step, scrub or redraw on a timer ask the animation itself
  rather than repeating the arithmetic:
  - `frame_index_at(clock)` is the index of the frame `compile` draws at that
    clock; both go through one function.
  - `next_change_after(clock)` is the first later clock at which that frame
    changes, taking the phase and the ping-pong turn into account. It is
    `None` for a still, for frames that all last 0 ms, for a once animation
    on its last frame, and when the change would fall past `u64::MAX`. A
    single step can jump to it. It covers frame choice only: a glow pulse
    and any other clock-driven effect change on their own schedule, so a
    timed redraw wakes at the earliest of this and those, never later.
  - `period_millis()` is T for a loop or once and one whole turn for a
    ping-pong, or `None` when the frame never changes.
  - `validate(limits)`, which takes `SceneLimits` by value as `compile`
    does, runs the checks `compile` makes on an animation and returns an `AnimationError` naming the problem: no frames, too many, a
    bad texture identity, a rect empty or outside its texture (with the
    frame index), a pivot that is not finite or lies more than 16,384 px away
    (with the frame index), a 0 ms frame among timed ones (with the frame
    index), or a period past the bound. A consumer can lint with it before compiling.
    It covers the animation on its own: `compile` still refuses a pivot on
    top-down ground and on an object with faces, and checks, per object,
    the glow radius against the smallest side of every frame, the span and
    raster-sample limits for each frame size and pivot, and, across the view, the
    frame and texture budgets, so a view can fail to compile even when
    every animation validates.
- Still and uniform animations compile to byte-identical scenes, so their
  frames and picking planes do not change. Only frames with a `rect` set
  `Quad.frame`.
- A consumer that builds only `Animation::still`, as the editor's preview
  does with 0.9, needs no change beyond pinning every renderer crate to
  `=0.61.0`; consumers that only pin the renderer crates, such as the shared
  UI crates, bump their pins with it. Sheets, per-frame durations and modes are
  then available to it without a further renderer release.

## Isometric draw order

Since 0.9, isometric views draw flat ground before the standing art behind
it, so tall or wide art is no longer cut where its lower corners overlap the
ground of the next diagonal. The diagonal of an object is x + y of its front
tile. Slot k draws the ground of diagonal k that does not rise above the
standing art behind it, then the standing art of diagonal k − 1, then the
rest of the ground of diagonal k. See
[architecture](ARCHITECTURE.md#world-compiler) for the exact rule and its
cost. Top-down views are unchanged.

A worked example: ground on tiles (0, 0), (1, 0), (0, 1) and (1, 1), and a
tree 40 × 90 px standing on (0, 0), in 48 × 24 tiles. The tree's foot is the
front corner of (0, 0), so its lower corners lie over the top halves of
(1, 0) and (0, 1), on diagonal 1.

| Heights of (0, 0), (1, 0), (0, 1), (1, 1) | Order | What shows |
|---|---|---|
| all 0 | (0, 0), (0, 1), (1, 0), tree, (1, 1) | the whole tree |
| all 8 | the same | the whole tree |
| 0, 16, 0, 0, no stretching | (0, 0), (0, 1), tree, (1, 0), (1, 1) | (1, 0) rises 16 above the tree's foot and hides its lower right |
| 0, 16, 0, 0, tree `z` 16 | as with all 0 | (1, 0) is level with the floating tree's foot |
| 0, 8, 0, 0, mean stretching | (0, 0), tree, (0, 1), (1, 0), (1, 1) | a ramp: the corner both tiles share with the tree rises to 2, so both hide its lower corners |

0.8 drew (0, 0), tree, (0, 1), (1, 0), (1, 1) in every case, cutting both
lower corners of the tree even on flat ground.

What this changes for consumers:

- Every consumer of `tilewright-render-world` sees different isometric
  frames, and different semantic, depth and coverage planes, wherever
  standing art met flat ground on the next diagonal. Picking there now
  selects the standing art, as drawn.
- Translucent and glowing tall art now draws over flat ground on the next
  diagonal and blends once. Glow halos and rotated or downward-offset art can
  still reach ground two diagonals ahead and be cut there, as before.
- Opaque tall art no longer needs `double_draw` for flat ground; the flag
  still works as before and only matters for raised ground or standing art
  on the next diagonal. Its repeat now draws after the standing art of the
  next diagonal, can draw after the flat ground two diagonals ahead that
  does not rise above the object's base, and draws before the rest of that
  diagonal's ground. A double-drawn ground object's repeat still draws before
  the ground it can reach two diagonals ahead, so near such a tile, standing
  art on the next diagonal is cut by flat ground two diagonals ahead, as in
  0.8.
- Ground-anchored objects in isometric views draw before the standing art of
  their own diagonal whatever their layer ranks, and ground tiles of one
  diagonal can change order with each other where some rise above nearby
  standing art and others do not. That split overrides layer rank within
  the diagonal. Where such neighbours' bent meshes overlap by their seam
  bleed, a few pixels can change owner, and ground art wider than its
  diamond can change owner over everything it overlaps. Because the split
  depends on which standing art is near, those owners can also flip as
  standing art moves past.
