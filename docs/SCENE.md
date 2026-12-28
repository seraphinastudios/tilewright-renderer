# Scene contract

`tilewright-scene` defines what every renderer draws: a `SceneBundle`, an
immutable, validated, sorted list of textured quads in logical pixel space.
`SceneBundle::version()` reports the contract version below. Consumers build
scenes through the Rust API; the renderer never parses a scene file.

## Versions

| Version | Change |
| --- | --- |
| 1 | Axis-aligned sprites. |
| 2 | Arbitrary textured quads with tint, greyscale, glow, pickability and sampling. |
| 3 | Optional texture frames: a quad can draw one rectangle of an atlas or sprite sheet. |
| 4 | An optional light field, which quads can take their light from. |
| 5 | Spots: quads that draw a soft round spot instead of their texture. |
| 6 | Optional bloom around the bright parts of the world. |
| 7 | Optional water over a quad's texture. |
| 8 | Optional grading of the world's colours. |
| 9 | Quads that show through what is drawn over them. |
| 10 | An optional vignette: an ellipse in which the world is clear, with another look around it. |
| 11 | Particles, in runs between the quads. |
| 12 | Optional relief: a map over a quad's texture, and where the quad's light comes from. |
| 13 | Copies that show only lines along the edge of their art, and quads that lie over others without covering them. |
| 14 | An optional solid world: models in real space, sorted by depth. |
| 15 | Sprites in solid worlds: pictures with four ways to stand. |
| 16 | Optional cover: what lies on ground, roofs and wall tops, such as snow. |
| 17 | The look of solid worlds: light, a line, spots under feet, larger pixels and more samples. |

Version 3 is a superset of version 2. A quad without a frame renders exactly
as it did in version 2, byte for byte, on the CPU reference, and the corpus
digests of every version 2 scenario are unchanged. Rust callers that build
`Quad` or `Sprite` literals add `frame: None` to keep the old behaviour.
Version 4 is a superset of version 3 in the same way: literals add
`light: None`, and a scene without a light field renders as before. So is
version 5, with `spot: false`, version 6, as a scene has no bloom unless
`SceneBundle::with_bloom` gives it one, version 7, with `water: None`,
version 8, as a scene has no grade unless `SceneBundle::with_grade` gives it one,
version 9, with `reveal: Reveal::None`, version 10, as a scene has no vignette
unless `SceneBundle::with_vignette` gives it one, version 11, as a scene has no
particles unless `SceneBundle::with_particles` gives it some, version 12, with
`relief: None`, version 13, with `line: None`, version 14, as a scene has no solid
world unless `SceneBundle::with_solid` gives it one, version 15, with no `sprites`,
version 16, with `cover: None` in `SceneTables` and `cover: QuadCover::NONE` in
`QuadLight`, and version 17, with `look: SolidLook::default()` in `SolidScene` and
`marks: SolidMarks::default()` in its things and sprites.

## Quads

A quad names its texture by resource ID, revision and SHA-256 digest, and
carries:

- `positions`: four corners in logical pixels (top-left, top-right,
  bottom-right, bottom-left);
- `uvs`: the matching texture coordinates;
- `frame`: an optional `TextureRect` of the texture (version 3);
- depth, painter order, layer, tint colour from 0 to 1 with alpha, of which red,
  green and blue may go to 2 on a quad that takes light, greyscale amount, an
  optional glow, sampling (`Nearest` or `Linear`), and a pickable flag;
- `shade`: a brightness from 0 to 2 at each corner, multiplied with the
  colour before greyscale. It blends linearly across the two triangles the
  quad is drawn as. 1 everywhere, the default, changes nothing. Glow quads
  take none, and the browser's packed scenes always use 1;
- `light`: optionally, where the quad lies in the scene's light field
  (version 4);
- `spot`: whether it draws a soft round spot instead of its texture
  (version 5). At texture coordinates (u, v), the spot is white with an alpha
  of (1 − d²)², where d is the distance from (½, ½) in halves, and 0 from
  d = 1. Tint, shade, light and greyscale apply as they do to art. The quad
  still names a texture, which is not sampled, so spots draw in the same batch
  as the art they belong to. A spot cannot glow or be pickable.

See [architecture](ARCHITECTURE.md#quads-rasterisation-and-effects) for
rasterisation, ordering and limits.

## Light fields

A scene made with `SceneBundle::from_lit_quads` can carry one `LightField`: a
grid of tiles on up to 128 levels. A tile has 2 to 4 samples along each side,
the first and last right on its edges. Every tile owns its samples, so light
can differ sharply across the line between two tiles, as it does at a wall,
and still blend smoothly where both agree. A level has two planes, on the
ground and raised above it. A sample holds a brightness of red, green and blue
from 0 to 2 and a greyscale amount from 0 to 1, as whole numbers of 1/32,767.

A quad's `QuadLight` names its level, the rectangle of tiles whose light it may
show, and for each corner a point in tiles and how raised it is, from 0 to 1.
Between the corners these blend as `shade` does. At each pixel the renderer
takes the tile the point is in, or the nearest one of the quad's, blends its
four nearest samples on both planes, then the planes. It multiplies the art's
colour by the result, after `shade` and before greyscale, and uses the greater
of the light's greyscale and the quad's. Coverage and picking do not change.
Glow quads take no light. Validation rejects a light without a field, one
outside it and one on a glow quad.

A field is made of squares of 4 × 4 tiles, each with both planes of one level
(`LightField::from_squares`; `LightField::new` cuts plain samples into them).
Fields can share squares, and a square where all is 0 can be left out.
`LightField::place` says where in the world the first tile is, and squares lie on
whole multiples of 4 tiles of the world. That changes no light: it lets the GPU
renderer find a square that it already has, so a field that shares most of them
with the last one costs little to send. The CPU reference reads them one by one.

A field holds at most 4,194,304 samples, 32 MiB, and 2,048 along a side, so it
fits a WebGL2 texture. Only the samples of its own tiles count, but memory and
the texture take whole squares, up to 128 MiB for a very narrow field. Its
samples are whole numbers and both renderers blend them with the same arithmetic,
so no backend's texture filtering is involved.

## Cover

Something can lie on the ground, the roofs and the wall tops of a painted world:
snow, or with other colours ash or sand. `SceneTables::cover` holds a `SceneCover`,
which says how much lies where, what kinds of surface there are and what lies looks
like. It needs a light field, as `QuadLight::cover` names the kind of each quad's
surface. A quad without a kind, such as the front of a wall, stays as it is.

The CPU reference and the GPU renderer draw it, and [ARCHITECTURE.md](ARCHITECTURE.md)
says how. The world compiler makes it for ground and for objects with faces, such as
roofs and walls, and the [browser package](WEB.md#snow-ash-and-sand) has calls for it;
pictures that stand are yet to come.

### Where it lies

`CoverLand` holds layers of tiles, each as large as the light field and from the same
first tile. A quad reads one layer. Two surfaces over the same tile need two: a floor
under a roof is dry while the roof is white. The top of a wall belongs with the less
open of the floors beside it, so that it is dry around a room and not on a garden wall.
A window sill takes the light of the tile in front of its wall, but what lies there is
its own tile's: `QuadCover::behind` says so. That tile must be in the light field too.

A `CoverTile` has at each of its corners:

- `second`: how much of the second of its two areas counts there. A scene has 8 areas,
  each with a `CoverAmount` of its own, so two climates can meet softly over as many
  tiles as the caller likes;
- `place`: where the corner lies between the least amount of the areas, 0, and the
  most, 255. High numbers beside walls and trees and low ones in the middle of a way
  let a thin layer gather where it would. As both amounts rise, it closes from there;
- `open`: how far it lies under open sky.

So more or less of it needs other amounts, 16 bytes in all, and never other land or
quads. Scenes share the land through its `Arc`. Neighbours that give their common
corner the same numbers meet softly, and hard where they do not, as at a wall.

Land belongs to the tiles of one light field. When the field begins at another tile or
has another size, make the land anew for it. Another size is refused, but no check
notices another first tile. Land is made of squares of 4 × 4 tiles that lie on whole
squares of the world, as the light field's do, and lands can share those:
`CoverLand::from_squares` takes the ones of the last land with the new ones, and only
the new ones are sent to the card.

### The rule

`covered` in `tilewright-render-resources` is the one place that decides what a point
shows. It uses whole numbers only, no clock and no chance. `share(n)` is
(n + 127) / 255, rounded down.

```text
here      = share(amount at the point × open)                          cover_here
lies      = share(share(here × holds) × stays)
threshold = share(patches × patch_share + joint × joint_share + grain × grain_share)
covered where lies > threshold
```

- The amount at the point comes from its place, the blend of `QuadLight::at` there.
  First 1/1023 of a tile is added along x and y, as for light. The tile is that number
  rounded down, but one of the quad's own. The place on it is what is left × 64,
  rounded down and held to 0 to 64. Centres of pixels often lie exactly on a 64th, and
  thanks to the small addition renderers whose blends differ in the last bits still agree.
- With that place, `second`, `place` and `open` blend between the corners. Each corner
  counts (64 − its distance along x) × (64 − its distance along y), which is 4,096 for
  all four, and the blend is (sum + 2,048) / 4,096, rounded down. `least` and `most`
  are then each share(first area × (255 − `second`) + second area × `second`), and the
  amount is share(`least` × (255 − `place`) + `most` × `place`).
- `stays` is (up − 64) × 4, held to 0 to 255, where up is 255 for level ground and 0
  for a wall. So it is 255 for a surface that looks up at least halfway and 0 for one
  steeper than about 75°. Every painted surface with a kind counts as level.
- `patches` and `grain` come from `cover_pattern`, 256 × 256 texels that code makes,
  the same bytes everywhere. Both have every number from 0 to 255 equally often. They
  are read at the point's `cover_cell`: the pixel of the world it lies on, which is the
  pixel of the viewport plus `corner`, × 256 / `cell`, rounded down. `grain` is read at
  that square (x, y). `patches` are read at column x / 2, and at a row that the quad's
  `CoverWay` gives: y / 2 for `Round`, y for `Flat`, y + x / 2 for `Rising` and y − x / 2
  for `Falling`, with halves rounded down. All of it repeats after 512 squares.
- `joint` is how late the art fills there. With `CoverJoints::Dark` it is the texel's
  brightness, `cover_joint`, so dark joints fill first. `CoverJoints::Rows` is for
  roofs: `cover_rows` works out one number for each texel, once for each frame of a
  texture. It keeps the dark rows and drops the short joints between the tiles of a row,
  which would look like a grid. Nothing outside the frame counts, so a roof in an atlas
  fills as one in a texture of its own. Cut a picture into quads by texture coordinates,
  not by frames, or each piece fills by itself. The numbers of each frame count towards
  the textures of the scene, a byte for each texel, right after the quad's art and
  relief map.

The three shares of a kind add up to 178. So whatever the kind and the art, a surface
that `holds` all is closed at the latest when 179 of 255 lie there. It closes as soon as
more lies there than its highest threshold: about `patch_share` + `grain_share` +
`joint_share` × the greatest `joint` that its art shows / 255. That is 178 without joints
and often less with them. With the numbers below, stone no brighter than 160 has 133, so
it closes from 134 on, while sand beside it still has bare points. A roof of one tone has
a `joint` of 127 everywhere and closes from 116 on. With less than 255, `holds` makes a
kind close later and stay thinner, and never if it is not above that threshold.

Good first numbers for patches, joints and grain are 40, 122 and 16 for stone, 100, 0
and 78 for sand and other art without joints, and 24, 126 and 28 for roofs with rows.

**Amounts that look restless.** Between about 0.15 and 0.9 of what closes a surface,
a layer that is even everywhere is a crowd of small spots, and people are hard to see
on it. Let such an amount pass, not stay. A thin layer that stays looks calm if it
gathers by `place`, and with little in the open: 31 for `least` and 204 for `most` are
good first numbers. More patches make large blots, and more grain makes flicker.

### How it looks

A covered point takes one of three tones: `rim` up to `soft` over its threshold,
`deep` more than 128 over it, and `body` between them. `trodden` moves all three
towards `pressed`, for streets: closed as well, but in another tone. Each channel
changes by ((`pressed` − `body`) × `trodden` + 127) / 255, rounded down below 0 too, and
is held to 0 to 255.

The tone takes the place of the tinted colour, so tint does not change it. Its alpha
stays the art's and so do picking, coverage and depth. Shade, light and relief then
apply, but never make it brighter than its tone, or it would burn out under a lamp:
if they come to more than 1 in a channel, all three are divided by the largest, so
the lamp keeps its colour. Greyscale and the rest follow as ever.

Only art takes cover: water, spots, glows, lines and the interface have none.

### Keeping it still

What lies must not swim when the view moves. It does not if `corner` moves as the art
does, so the camera must stand on whole pixels of the viewport. `cell` is best the size
of an art pixel. The corner can be at most 4,194,304 from 0. A larger world leaves out
any multiple of 2 × `cell` pixels, after which the pattern repeats.

## Water

A quad's `QuadWater` changes the colour of its texture before tint, shade and
light: ripples brighten and darken it, and thin glints add white. It does not
move the texture, so outlines, coverage and picking stay as they are.

- `at` is where each corner lies in the pattern. Its waves are about 1 unit
  long, and it repeats every `WATER_REPEAT` units. Between the corners the points
  blend as `shade` does. Quads that agree along a shared edge join without a seam.
- `time` runs from 0 to 1, and 1 looks as 0 does. The caller works it out, so a
  scene looks the same whenever it is drawn.
- `ripple` and `glint` are how strong the two parts are, from 0 to 1.

Glow quads and spots take no water. Renderers may differ by one step in the
result, as for any tint, while points stay within about 500 units of 0. Further out
they hold too few digits for that.

## Relief

A `QuadRelief` names a [relief map](MATERIALS.md) and says where a quad's
light comes from. Points of the art that face the light are brighter,
and points that face away are darker.

- The scene keeps them in a list, `SceneTables::reliefs`, given to
  `SceneBundle::from_tables`, and a quad's `relief` is the place of its entry in
  that list. Several quads may share an entry. Entries that no quad names are
  allowed, and checked as the others are. A place outside the list is refused,
  and so are more entries than `maximum_quads`. Whoever joins the quads of two
  scenes joins their lists too, and raises the places of the second ones by the
  length of the first list.
- The map is a texture with an identity of its own. `origin` is its texel that
  belongs to the first one of the quad's frame; the part from there, as large
  as the frame, must lie inside the map. So a map can be shared, and it need
  not be laid out as the art is. It is read with the quad's `sampling`, and linear
  sampling does not round to whole bytes as it does for art.
- `ways` holds, for each corner and each of red, green and blue, the place of
  the light as seen from the corner, in tiles along the art's right, along its
  up and out of it, and a share. A mirrored or turned quad needs its places
  turned too. A place is at most 8 tiles away. The share is how much of the
  light comes from there times the strength of the relief, from 0 to 2.

Between the corners the ways blend as `shade` does, so quads that agree along a
shared edge join without a seam. At each pixel, with `n` the
way the point faces, `place` the blended place and `share` the blended share:

```
bend = clamp(1 + (n − (0, 0, 1)) · place / |place| × share, 0, 2)
```

The colour is multiplied by `bend` after `shade` and light and before greyscale.
A level point has a bend of exactly 1, so a level map changes no byte. A place
less than 1/16 of a tile away counts as that far, so light in the surface itself
bends nothing. Outlines, coverage and picking stay as they are.

A map counts as a texture in every limit, and a quad with one counts twice in
`maximum_raster_samples`. Relief needs no light field. Glow quads, spots and
water have none. Ways are kept in steps of 1/4,095 tile and 1/16,383 share.

Renderers may differ by one step in the result with nearest sampling, as for any
tint. Linear sampling rounds art to whole bytes twice, across and then down, and on
some cards a tie falls to the other side each time, on straight quads as on slanted
ones. So linear art can differ by 2 by itself. What makes art brighter multiplies
that: relief, `shade` and light by up to 2 each. It can differ by 4 with relief
alone, and by up to 16 with all three at 2. Where cover has dark joints, a step in linear
art can also decide whether something lies on a pixel. With joints in rows, a pixel whose
centre lies on the border of two texels of a slanted quad may take the number of either,
with linear art too, and so be covered or not.

## Showing through

Art can show faintly where something covers it. Each pixel has a mark, clear at
the start of a frame, and a quad's `reveal` says what it does to the marks of the
pixels where it draws anything at all:

- `None`, the default, clears them: the quad covers what is behind it.
- `Seen` sets them: the art can be seen there.
- `Copy` draws only where the mark is clear, and sets it. It is a second quad
  of the same art, with less alpha, ordered after everything that may cover it.
- `Aside` leaves them alone: the quad draws over what is behind it, but does not
  count as a cover. Grass is an example.

So a copy leaves the parts in sight exactly as they are. Copies drawn front ones
first do not add up: a pixel shows one at most. A `None` quad whose colour alpha
is below 0.5 leaves the marks alone, since what is behind it is still in sight.
Only the quad's alpha counts, so a texture's own translucent parts still cover.
Each quad is judged alone, so several faint ones together do not cover either.
Glow quads and spots also leave the marks alone, and like interface quads their
`reveal` can only be `None`. A copy cannot be pickable, so picking stays as it is. Copies count as quads and in
`maximum_raster_samples` like any other. A scene without copies costs nothing
extra. In one with copies, the GPU keeps the marks in the stencil buffer.

### Lines instead of the art

A copy with a `line` draws one or two lines along the edge of its art, and not the
art. The lines are an `EdgeLine` in `SceneTables::lines`, and `line` is a
`LinePlace`, its place in that list. As for reliefs, several quads may name one entry,
entries that no quad names are allowed, and quads joined from two scenes need their
lists joined too. More than 65,535 entries are `Error::TooManyLines`, and more than
`maximum_quads` are `Error::LimitExceeded`. `step_uv` is how thick each is, in texture
coordinates of the quad's frame. The art is there where its alpha is at least a half:

- A point of the art is on the first line, in `color`, if the art is missing one
  step to the left, right, above or below, and also two steps further that way.
  A gap narrower than that counts as a flaw of the art and gets no line.
- Another point is on the second line, in `inner`, if the same holds from two steps
  away along an axis, or from one step along both. An `inner` without alpha means no
  second line.
- The rest of the art draws nothing but still sets the marks, so another copy
  further back does not show inside the outline.

The lines lie on the art, so nothing is drawn beyond its edge, and outside the
frame there is no art, whatever the texture holds there. They keep their own colours: such
a quad has a `color` and `shade` of 1 and no greyscale, water or relief. `light`
says how much of the quad's light they take, from 0, where they shine, to 1.

A pixel counts as 9 texture samples in `maximum_raster_samples`, or as 25 with an
inner line. That is the most it can take: the art there, and two each way for the
first line and in eight ways for the second. Most take fewer. The search stops at the
first free way, a pixel without art takes 1, and one amid whole art takes 5, or 13 with
an inner line. The rest is for art full of gaps too narrow for a line, which nothing
rules out.

## Particles

A scene can carry up to 32,768 `Particle`s: small pictures for fire, smoke,
sparks and snow. They are much cheaper than quads, 32 bytes each instead of 256,
and can add light instead of covering what is behind them. They have no
identity, are never pickable, and leave the marks of [showing through](#showing-through)
alone.

```rust
let scene = scene.with_particles(particles, runs, limits)?;
```

A `ParticleRun` takes the next `count` particles and says after how many of
`SceneBundle::quads()`, in their sorted order, they are drawn. So a run can lie
behind one wall and before another. No run lies over the interface: particles are
part of the world, under its bloom, vignette and grade.

- `center` and `half` place and size it, in eighths of a pixel, up to 2,048 pixels
  across.
- `turn` is where its first axis points, as a vector 16,384 long.
  `Particle::turn_toward` makes one from any direction.
- `color` is red, green, blue and opacity.
- `shine` at 255 adds the colour to what is behind it, and at 0 covers that.
  Between them it does some of both, so fire can turn into smoke.
- `shape` is `Spot`, `Ring`, `Streak`, `Flake`, or `Art`: a rectangle of the run's
  texture, sampled as `Nearest`. Art that is not turned shows the pixels that a
  quad of the same size in the same place would.

A shape is looked at in the middle of each pixel. A tiny one that moves would
blink as it passes between them, so one with a half below the least for its shape
is drawn at the least, and as much fainter as it is larger: it adds as much light
in all. `Particle::drawn` gives that form, which every renderer uses.

| Shape | Least half, in eighths of a pixel | What it adds over the places in a pixel |
| --- | --- | --- |
| `Spot` | 8 | 0.8 to 1.2 of the mean |
| `Streak` | 10 long, 8 wide | 0.7 to 1.3 |
| `Ring` | 16 | 0.7 to 1.35 |
| `Flake` | 24 | 0.5 to 2 |

The table is for opaque particles and leaves rounding aside: the fainter and
smaller one is, the coarser its steps are.

So a flake under about 6 pixels across is drawn faint: use `Spot` for small snow.
Art keeps its size, and art smaller than a pixel may blink as a quad does.

Everything about a pixel is worked out in whole numbers, and the colour is
multiplied with the opacity before it reaches the blending unit. That leaves it a
single product to round, which no value puts in doubt. Where the unit rounds it to
the nearest, particles give the same picture as the reference to the last bit,
however many lie on each other. Mesa's software renderer in version 25.2 rounds 24
of the 65,536 products the wrong way, by one step. Sums end at 255: many bright particles in one spot burn out to white.

A particle takes no light. Callers multiply light into the colour of smoke or
snow. Its bounds count towards `maximum_raster_samples`, and the textures of runs
towards the 4,096 a scene may name. Renderers load those textures before any of
the quads', and reject art outside its texture with `FrameOutOfBounds`.

## Solid worlds

A scene shows its world in one of two ways and never mixes them: painted, with
quads and particles in the order above, or solid, with models and pictures that stand in
real space. `SceneBundle::with_solid` gives a scene a solid world. All of its quads must
then be `Layer::Interface`, and it can have no particles and no `cover`. None of its
quads can have a `line`, as only copies have one and the interface has no copies. Bloom,
the vignette and grading cover a solid world as they do a painted one.

Without more they show their colours as they are. [The look](#the-look-of-a-solid-world)
adds light, a line and shadows, and says how large their pixels are.

A `SolidScene` holds no shapes, only the names of [model files](MODELS.md), which
the resource provider supplies like textures. Ground and walls are still models that
the caller makes with `Model::make`.

- **Models** name a file and one texture for each of its surfaces, or `None` for a
  surface without a picture.
- **Things** are models that stand somewhere: a place in 4,096ths of a tile side, a
  turn in 65,536ths, a pose, a level of detail and up to four dyes. A piece also
  names the body it hangs on, and `pose` is that body's.
- **The camera** has a middle, a turn, a tilt in hundredths of a degree and a scale.
  There is no perspective. When its middle moves, the picture moves by whole pixels.
- **The reading** says how sprites and pictures on models are read. With `calm` at 0 a
  pixel shows one texel, which is crisp. At 256 it shows the mean of the slanted spot that
  it covers, which stays calm while the camera turns. Values between blend the two.
  `softness` makes calm pictures smaller, in 256ths of a size.

Which of two things shows is decided by depth alone. At the same depth the later one
shows, in this order, which `solid_parts` gives:

1. the names of the model's file and of its textures, each by identity, revision and
   digest;
2. the level of detail that shows;
3. the surface;
4. the thing's semantic identity and part.

Sprites come after all things, by semantic identity and part. So the things of one model
can be drawn together, and the place of a model in the scene's list never matters, nor
which others are there. All of this settles surfaces with the same corners. Others in one
plane, such as a rug that lies turned on the ground, show through each other in specks,
because corners are rounded to parts of a pixel. Raise the upper one by a step or two of
its place, and never lay two models in one plane.

Whether a model fits its body, has the pose and gets the right textures shows only
when the scene is drawn: `render` then returns `Error::Resource`. More than 4,194,304
triangles, where a sprite counts as six, are `Error::LimitExceeded`. A body without shapes
shows nothing. Three limits belong to one renderer only:

- The CPU reference refuses more pixels to look at than the default
  `maximum_raster_samples` with `Error::LimitExceeded`.
- A graphics card refuses poses that have more than 2,097,152 points together with
  `Error::Resource`. Each pose counts as the next multiple of 64 points. That is room for
  some 1,300 different poses of a person with 1,536 points, however many people share them.
- `render` on a graphics card reads 16 bytes a pixel back, in rows filled up to 256 bytes,
  and refuses more than 268,435,456 together with `Error::LimitExceeded`. Only pictures of
  more than 16,600,000 pixels whose width is no multiple of 16 can have more.

`FrameOutput::solid` holds the real depth of each pixel and which way its surface
faces, below the interface. `semantic_ids` and `coverage` work as ever. `depth` is at its
lowest for the solid world, and interface quads write theirs as ever.

### Sprites

A `SolidSprite` is a picture in a solid world: a frame of a texture, the texel that is
its foot, and the place of that foot. `SolidScene::art` says once for which view all
sprites were painted. From there, at the same scale and with `calm` at 0, a sprite whose
foot falls on a whole pixel looks just as it was painted. Calm reading softens it there
too. A texel shows if half of it or more is covered. The art has at least one texel for a
tile side.

| `Stands` | Where it is | Seen from |
|---|---|---|
| `Free` | Upright on its foot; it turns with the viewer. What is below the foot lies on the ground. | all sides |
| `Along` | In the upright plane through its foot that faces `side`. What is below the foot in that plane lies on the ground. | both sides |
| `OnWall` | All of it in that plane, for what hangs on a wall | the front |
| `Flat` | Level, at the height of its foot | above |

`Along` and `OnWall` refuse a side that the art's viewer sees almost edge-on, and
`OnWall` also one that this viewer sees from behind.

- **Rank** orders sprites in one plane: the higher shows. It goes from 0 to 63, and a
  scene with a higher one is refused with `InvalidValue`. A rank is 1/256 of a tile side
  nearer, and rank 0 is that much nearer than the surface of a model there. A sprite that
  stands on a `Flat` one needs a higher rank than that one, or the `Flat` one covers its
  lower part. Neighbouring ranks are safe while a tile of the ground and one of their
  plane are at least 2 pixels across in the picture where they are narrowest.
- **The price of a high rank:** the sprite also covers what is a little in front of it,
  and shows through a thin wall there. Upright and facing the viewer, that is 1/256 of a
  tile side for each rank and one more, times the cosine of the tilt: at a tilt of 30
  degrees 0.003 of a tile side at rank 0, and 0.22 at rank 63. A `Flat` one covers the feet
  of whoever stands on it or before it, as high as that times the sine of the tilt: at
  rank 63 0.125 of a tile side at 30 degrees, and 0.22 at 60. So begin at 0 in each place,
  count on by 1, and leave no large gaps.
- **Stepping back** (`back`) puts a sprite behind whoever stands in the same place, such
  as a chest. 0.3 of a tile side is enough for a person. More can reach into a wall at the
  edge of the tile, and half a tile side is refused. The sprite never sinks into the
  ground, nor into a `Flat` sprite of a lower rank.
- **Loot on a table that is a sprite** would vanish behind the table's plane.
  `place_on_sprite` gives the place in that plane that looks the same in the view of the
  art. Put the loot there, `Along` the same side and with a higher rank. On a table of two
  sprites, take the plane of the one that the loot is painted over.
- **A model on such a table** would sink in with its rear part. Give `place_on_sprite` a
  foot that is as much further out from the plane as the model reaches back from its
  place, and no more, or it shows before people who stand at the table.

Which stand to take:

| Thing | Stand |
|---|---|
| Tree, statue, also over 2 x 2 tiles | `Free`, its foot in its middle |
| Fence, door | `Along` its long side |
| Long table | Two sprites, its art cut from top to bottom at the corner nearest to the viewer. That corner is the foot of both, and each stands `Along` the side that it shows. As one sprite `Along` its front, it covers part of whoever stands beside its near end. |
| Curtain, hanging sign | `Along`, its foot at its lower edge, or it hides who stands in front of it |
| Painting | `OnWall` |
| Carpet, deck | `Flat` |
| Bed of 1 x 2 tiles in one picture | `Free`, its foot in its middle, 0.3 of a tile side back; try other sizes first. Whoever sleeps in it moves as far towards the viewer, by `place_on_sprite` with a plane that faces the viewer. Right in the view of the art only. |
| Bed whose art is cut | Four sprites: the top `Flat` at the height of the mattress, the head, the foot and the side `Along`. People stand before and behind it rightly from every side. |

A sprite has no other side. As the camera turns, one that stands `Along` leans and gets
narrower until it is gone, and a `Free` bed keeps its old direction. Tables and beds need
a model before the camera may turn.

The different frames of a scene may have 67,108,864 texels together, as many as its
textures: a renderer keeps a copy of each with its smaller sizes. Frames that do not
overlap never come to more.

### The look of a solid world

`SolidScene::look` says how the picture is made, and `marks` how each thing and sprite
takes part. The defaults change nothing. The graphics card refuses everything else with
`Error::Resource` for now; only the CPU reference draws it.

A picture is made in this order:

1. **Things and sprites** are drawn small, with `samples` x `samples` samples a pixel.
   Dyes and shades come first, then the light.
2. **Spots** darken the samples under them.
3. **The line** darkens samples along edges.
4. A small pixel gets the mean of its samples. What it shows, its depth and its facing
   are those of its sample nearest to the viewer.
5. **Bloom, vignette and grade** cover the small picture. They still count pixels of the
   target.
6. Each small pixel becomes a square of `step` x `step` pixels.
7. **The interface** lies over it in pixels of the target.

`SolidCamera::scale` counts small pixels, so a tile is `step` times as wide in the target.
With `step` above 1 the small picture still moves by whole small pixels, which keeps it
the same while the view scrolls, and its squares move by single pixels of the target.
`SmallPicture::screen` says where a place shows, for names and bars.

- **Two samples across** calm the edges of things and of texels while the camera turns.
  They cost four times the samples: more than 33,554,432 together are
  `Error::LimitExceeded`.
- **`hold`** moves whatever is `held` by up to half a small pixel, so that its foot is
  always on a whole one. Then somebody who walks keeps their pixels from step to step. Give
  a body and all its pieces the same mark, and leave it off things that touch each other.

**Light** comes from the scene's `LightField`, the one that quads use, and multiplies the
stored colour as it does there: level ground looks the same painted and solid, to 1 of 255.
`light_from` is the tile at which the field begins.

| `SolidLight` | For | Light |
|---|---|---|
| `Full` | what shines by itself | none is taken |
| `At` | people, furniture, plants, sprites | that of one place, usually the foot, over the whole thing |
| `Own` | pieces of the map | each point that of its own place |

A light without a field, or with a level that the field lacks, and a sprite with `Own` are
refused with `InvalidValue`. `At` never looks at more than the tile of its place, and `Own` at no more than its `tiles`,
so no light leaks in from the other side of a wall. Give a piece of the map the tiles that
it covers. The upright faces of a wall lie between two tiles, and `sides` gives them the
one in front. It names two more levels of the field, whose samples mean something else:

| Level | First row of a tile | Last row of a tile |
|---|---|---|
| `front` | in front of faces to the south, from west to east | in front of faces to the east, from north to south |
| `back` | in front of faces to the north, from west to east | in front of faces to the west, from north to south |

Each has a ground and a raised plane, as every level does. A face counts as upright within
37 degrees of it. It looks beyond the piece's own tiles only the way it faces, never past
its ends. `out` is how far in front of a face its tile is looked for. For flat walls on the
edge of a tile it is 0. The faces of round rock lie further in: with half a tile side they
still find the tile in front. Without `sides`, steep faces take light like others, which is
right for roofs and hills.
Leave out the faces between two pieces of a wall: at a corner a hair of them can show, with
the light inside the wall.

`SolidLook::sides` makes faces brighter or darker by the way they face, so that the
corner of a house shows in flat light too. It leaves sprites alone, as they are painted
with that.

**The line** is the thing's own colour, darkened to `line` of 256. It lies on the nearer
of two things, where what is behind is further away than its surface goes on: over 0.07 of a
tile side for `SolidLine::Thing` and 0.16 for `SolidLine::Map`. Slanted surfaces have none
against themselves, from whichever side they are seen. `Map` also darkens the bend between
two of its faces to `crease`, and what shows of it right behind another piece, to the left
of that and below it.

**A spot** is a soft round shadow around a thing's place. It lies on what
`takes_spots` and looks up, so on ground, stairs and slopes, but never on people. It fades
out up and down as it does around: somebody on a high bridge has none on the ground below.
The spot of who is `held` moves along the ground with their foot.

### On the graphics card

`tilewright-render-wgpu` draws a solid world as the CPU reference does, pixel by pixel
but for two things. A pixel whose middle lies almost on the border of two surfaces may
show the other one, and two different surfaces that lie in one plane by chance may show
through each other in other places. Cards keep the corners of a triangle in parts of a
pixel. Nearly all keep 8 bits: then another thing shows at some 0.001 of 1,000 pixels.
They must keep 4: then it is 0.5 of 1,000, 2 in the worst picture of a usual view, and
more where a surface is seen exactly from its edge. Corners are up to 1/32 pixel off
there, so the depth of every slanted surface is a little off too, and a crisp pixel near
the border of two texels may show the other one. `SUBPIXEL_BITS` in WebGL 2 is the least
that a browser promises: it can be 4 for a card that keeps 8. Where the camera looks
almost level, at a tilt of less than a degree, depths on level surfaces are off on every
card, by up to a third of a tile side. `SolidDifference` in the test kit counts all this
and has the limits that the tests hold.

A pose of a model is worked out once and then stays on the card, whichever things take
it, until its room is needed for others. `RecoveryMetrics::poses_made` counts those that a
frame had to make. So a frame in which only the camera moves sends 96 bytes, and one in
which people move into poses that somebody had before sends 44 bytes for each surface of
each thing.

### For a renderer on the GPU

It must choose the size of a picture, on a model or a sprite, by the rule of the CPU
reference, not by the card's own. A crisp pixel takes the smaller of two sizes from 1.45
on, counted in texels of the larger one along its spot's longer side. The card's own
border is near the square root of 2, where the ground of an isometric view lies if its
tiles are 48 pixels wide with 48 texels a side: its triangles would then show different
sizes side by side.

The four samples of a calm pixel reach as far along the longer side of its spot as the
spot is longer than wide, by the root of the difference of the squares. A round spot, as
of ground seen from straight above, has no longer side. Rounding would choose one, another
for each pixel, so the samples must come together there.

A crisp pixel shows the texel at its place plus 1/1,024 of a texel, rounded down. A
place on the border of two texels then shows the second one, however it was rounded: the
numbers of cards are off by some 10,000ths of a texel. That holds for up to 4,096 texels
across all repeats of a surface. With more, a card may show the first one. A picture that
repeats may begin anew in the last 1,024th of a texel before its far edge. Others end with
their last texel.

`SolidView::steps` gives nine factors of 32 bits and three starts of 64 for each thing.
Each corner is a sum of three products and a start, rounded down once by a shift.
A card can do that in whole numbers and gets the same corners. Their places in the picture
fit in 32 bits, but their depth may not: a card that drops the upper bits before it looks
at them shows things that are 1,024 tile sides away as if they were near. For a thing so
far away that no picture shows any of it, the result is `OutsidePicture`, and it is left
out. So is each triangle of a sprite with a corner more than 2,097,152 pixels from the
picture's top left one, which takes art with very few texels for a tile side.

It must also hold the camera's middle on a whole pixel and on a whole step of
`FrameOutput::solid`'s depth. Otherwise surfaces that lie in one plane change their
pixels while the view scrolls.

The smaller sizes of a sprite's art are made for each frame by itself, as if the frame
were a texture. Neighbouring frames of a sheet must not mix in them, and reading holds at
the edges of the frame. On sprites and on surfaces that are cut out, alpha shows from
127.7 of 255 on. Calm reading gives 127.5 on the border of an opaque and a clear texel,
128 for texels of 128, and even mixes of the two, each a little off by rounding. A limit
on one of these values would leave specks. `SolidView::boards` gives the pieces of a
sprite. They cover the same pixels with the same texels where they overlap, so drawing
them all with a depth test is enough.

## Overlays

`SceneBundle::with_overlay` adds quads to the interface of a finished scene, painted or
solid, and keeps everything else. Use it to put a user interface over a world; a scene
built anew from another's quads loses what the builder does not know of.

## Bloom

A scene can carry a `Bloom`: a blurred copy of its bright parts, screened over
its world and effect layers. Interface quads draw over it, unchanged. It never
changes alpha or the picking planes.

- `threshold` is how bright a pixel's strongest channel must be to spread. What
  lies above it spreads, in the pixel's own colour.
- `strength` is how much of the blurred copy shows, up to 2.
- `radius` is how far light spreads, up to `MAXIMUM_BLOOM_RADIUS` pixels.

The blur conserves light: a small lamp has a faint halo, a large window a strong
one. The bright parts are averaged over blocks of 4 × 4 pixels and blurred
there, in whole numbers, so every renderer computes the same bloom from the same
picture. Renderers may differ by one step in the picture, and bloom adds at most
its strength, rounded up, to that: two steps in all for a strength of up to 1. It
reads at most 15 texels a pixel, whatever its values, and is not counted in
`maximum_raster_samples`.

## Vignettes

A scene can carry a `Vignette`: an ellipse in which its world and effect layers
stay as they are, and around which they fade into another look, after bloom and
before grading. Interface quads draw over it, unchanged. It never changes alpha or
the picking planes.

- `center` and `radius` place it, in pixels of the viewport. The fade ends at the
  radius.
- `clear` is the share of the way there that stays as drawn. From there on the
  look changes slowly at first, and slowly again at the end.
- `tint` multiplies red, green and blue outside, and `grayscale` is how grey it is
  there.

Everything is in whole numbers, so every renderer gets the same colours from the
same picture.

## Grading

A scene can carry a `Grade`, which changes the colours of its world and effect
layers after bloom. Interface quads draw over it, unchanged. It never changes
alpha or the picking planes.

- `saturation` moves each colour away from its own grey, or towards it below 1.
- `contrast` then moves it away from middle grey, or towards it below 1. Below 1,
  black becomes a dark grey, in empty parts of the view too.
- `tint` then multiplies red, green and blue.

Each is from 0 to 2, and 1 changes nothing. Results are cut off at black and white
only at the end. The three together are one matrix of whole numbers, so every
renderer gets the same colours from the same picture. As renderers may differ by
one step in the picture, a strong grade can make that difference larger.

## Texture frames

A `TextureRect { x, y, width, height }` is a rectangle of texels inside the
quad's texture: one frame of an atlas or sprite sheet. With a frame:

- **Coordinates are frame-relative.** UV (0, 0) is the frame's top-left
  corner and (1, 1) its bottom-right corner, exactly as they span the whole
  texture without a frame. Code that draws a frame changes only the frame,
  not its UVs.
- **Nothing outside the frame is ever sampled.** Coordinates outside 0–1 are
  transparent, as before. Nearest sampling reads texel
  `floor(clamp(u, 0, 1 − ε) × width)` of the frame. Linear sampling blends
  the two nearest texel columns at `u × width − 0.5`, then the two rows, with
  both clamped to the frame's edge, so neighbouring frames never bleed in.
  Glow halos sample around the frame's own silhouette only. Bilinear ground
  meshes and glow padding that extend UVs past 0–1 keep working.
- **Atlas and separate textures are interchangeable.** Drawing a frame of an
  atlas gives exactly the pixels of drawing the same texels cut out into a
  texture of their own, with either sampling and with glow. The resources
  crate tests this property for every frame of a fixture atlas.

Validation:

- The scene rejects an empty frame and one that does not fit inside
  `SceneLimits::maximum_dimension` on both axes.
- Every renderer rejects a frame that does not lie inside its decoded texture
  with the resource error `FrameOutOfBounds`. Like the reference, the GPU
  backend takes quads in scene order: a texture is charged to the scene's
  working set at its first quad, before its envelope is inspected, and each
  quad's frame is checked before the next quad touches anything, so the
  first failure is the one the reference reaches, whatever the cache holds.
  Textures of particles are loaded before every quad's, and a quad's relief
  map right after its art.
  A texture's first frame is checked against its envelope header before the
  texture is admitted to the cache. No texture is
  uploaded and nothing is drawn until every frame has been checked. As with
  any other resource failure, admitting an earlier texture of a failing
  scene may already have evicted cached textures the scene does not name;
  that costs a later re-upload and never changes a frame.

### Sprite sheets

`SpriteSheet` numbers the frames of a regular grid, row by row from the
top-left frame:

```rust
use tilewright_scene::{SpriteSheet, TextureRect};

// A sheet of 64 × 64 frames, 13 columns by 21 rows.
let sheet = SpriteSheet::grid(64, 64, 13, 21);
assert_eq!(sheet.frame(14), Some(TextureRect { x: 64, y: 64, width: 64, height: 64 }));
assert_eq!(sheet.frame_at(12, 20), sheet.frame(272));
assert_eq!(sheet.frame(273), None);
```

A sheet may start at an `origin` and leave `spacing` texels between frames.
Sheets with irregular frames list their `TextureRect`s directly.

### Layered characters

A layered character draws one quad per layer from the same frame position
of each layer's sheet: body, then clothing, then hair, each a `part` of one
semantic ID with increasing painter order. Consecutive quads are drawn in one GPU batch,
whatever their textures and frames, unless their sampling or their effect on the marks
differs, only one has a relief map, or one lies in another block or a texture of its own
([ARCHITECTURE.md](ARCHITECTURE.md#pictures-on-the-card)). A batch also ends where
particles come between two quads, and where something lies on a quad and the next is a
glow, a spot, water or a line, or the other way round. The corpus scenario
`atlas-layered-characters` draws such characters from a procedural atlas.

## Cost

Frames cost nothing on the CPU reference. A quad's record on the GPU carries the
frame as four 16-bit integers, plus flat physical/UV rectangles for stable
sampling, and takes 256 bytes. The inter-stage variables fit the WebGL2 downlevel
limits. The fragment shader
checks frame-relative coordinates and directly loads texels inside that frame.
The nearest and linear pipelines serve both atlas frames and whole textures.
Linear sampling rounds horizontal then vertical blends to RGBA8, like the
reference, rather than depending on hardware filtering precision. See
[architecture](ARCHITECTURE.md#cost-and-memory) for cost and sampling details.
