# Figures put together from layers

A figure is a body and what is on it: clothes, a cloak, a helmet, a shield.
`tilewright_render_resources::compose_figure` puts the layers together once,
on the CPU, into one ordinary RGBA8 picture. Everything that works on a
picture then works on the figure without knowing about layers: painter order,
picking, shadows, glow, fading and see-through.

In browsers, [`composeTexture`](WEB.md#figures-and-dyes) does this; there an
outline is a colour or a `{ shade: 165 }`, and a dye takes a `level`.

The same function with one layer dyes an ordinary picture, such as an item,
an animal or a banner.

It computes in whole numbers only, so every machine and browser makes the
same bytes from the same sheets.

## Sheets

Each layer has a colour sheet, unpremultiplied RGBA8, and may have a guide
sheet of the same size:

| Channel | Holds |
| --- | --- |
| Red | The dye area, 1 to 4; 0 for none |
| Green | The [depth](#which-layer-shows) in half art pixels; 128 at the feet, larger is nearer |
| Blue | How much the texel shines by itself. Not used yet |
| Alpha | 255. Not used, but a clear texel can lose its colour in storage |

The guide counts wherever the colour sheet's alpha is above 0, also on the faint
rim of a soft edge.

Guide sheets hold numbers, not colours. Decode them without colour
correction, or areas and depths shift; a dye area above 4 is refused. They are
best saved without colour profile and gamma value (in a PNG the chunks iCCP, gAMA,
cHRM, cICP and sRGB), because some decoders apply those whatever they are told.
In browsers, `decodeSheet` ignores them.

Load colour sheets by a way that keeps faint texels exactly, too. A browser's
canvas does not: it loses colour where alpha is low, and all of it where alpha is
0. `decodeSheet` reads both kinds of sheet from PNG and WebP files.

A layer without a guide has no dye areas and lies at depth 128 everywhere.

## Saving sheets

A sheet is a PNG, or a WebP **saved without loss**, which is often smaller and holds
the same numbers. The first bytes tell which it is, not the name. A WebP with loss or
with an animation is refused.

Many tools change the colour of clear texels in a WebP even without loss, unless told
to be exact: `cwebp -lossless -exact`, or `lossless=True, exact=True` in Pillow. Save
every sheet so. To make a file smaller, set the texels that never show to 0 in all four
channels yourself before saving, but only where this table allows it:

| Sheet | Texels that may be set to 0 |
| --- | --- |
| Colour sheet of a figure, drawn through `composeTexture` or the figure library | Where its alpha is 0 |
| Guide sheet | Where the alpha of **every** colour sheet used with it is 0. Its own alpha says nothing |
| Relief map | None: its alpha is a height, and its clear parts are read beside an edge |
| Art drawn as it is, with nearest sampling | Where its alpha is 0 |
| Art drawn as it is, with linear sampling | Where its alpha is 0 and no texel beside it, also across a corner, has more. The others give their colour to the edge |
| Picture on a model with `cut_out`, or a sprite in a solid world | Where its alpha is 0 |
| Picture on a model without `cut_out` | None: its alpha does not count, so all its colours show |

If a sheet is used in more than one way, all its rows must allow it.

A WebP has no checksum, unlike a PNG, so a damaged one can decode to wrong pixels
without an error. Compare the SHA-256 of files that you fetch with the one you know.

## Frames

All frames of a composed picture share one box around the feet, so nothing
bobs and nothing jumps. `Figure::frame` is that box, and the frames lie side
by side. For every frame a layer names a rectangle of its sheet and where it
goes in the box, or nothing where it does not show.

A whole sheet is dyed as one frame that covers it. Do not outline it then: the
outline treats the sheet as one picture.

## Which layer shows

At each pixel the layer with the largest depth plus `lift` is the nearest. Of
equal ones the last listed is. What is nearer covers what is farther, as far as
it is solid: see [soft edges](#soft-edges).

- With depth, one layer can be both behind and in front, as a cloak is that
  hangs down the back and closes at the neck. Small lifts keep clothes over
  the skin they touch.
- Depth counts pixels of the art, however large the art is drawn: art at double
  detail has twice the steps from front to back. Hold what lies further than the
  byte reaches at 0 or 255, never let it wrap around: about 63 art pixels either
  way are enough for a figure 74 art pixels tall, but for a few outstretched
  limbs.
- `lift` counts in the same half art pixels. Keep lifts just large enough for one
  piece to lie over the next, for example 1 for boots, 2 for trousers, 3 for a
  shirt, 4 for armour, 5 for hair, 6 for a hood or helmet and 8 for a cloak:
  a large lift pushes a sleeve in front of a hand that is nearer.
- Without depth, `lift` alone decides. It then is the order of the layers,
  and the caller chooses it by facing.

Depth hides hair inside a helmet but not hair below it. Leave the hair layer
out, as [figure files](#figure-files) do with `takes`.

## Soft edges

A pixel at the rim of a piece is covered only in part, and its alpha says how
much. At each pixel the layers are dyed and then laid over each other from the
farthest to the nearest, each covering its alpha's share of what is behind it.
Art without soft edges is the simple case: the nearest layer shows.

Make soft sheets so:

- **Colour**: the mean colour of what covers the pixel, without the background,
  and alpha the share that is covered.
- **Guide**: the depth and dye area of something that covers the pixel. Never a
  mean: a depth between two pieces belongs to neither, and an area between 1 and
  3 is another area. A rim without its depth and area falls behind the piece below
  it, or keeps the grey of undyed art.
- **Where areas of one layer meet**, a pixel can name only one. Name the area
  that covers most of it, 0 included, and take depth and colour from that area
  alone; the alpha still counts everything. Mixed with it, the grey of cloth yet to
  be dyed would stay visible around a golden clasp.
- **A lower layer runs on under the upper one.** Where the upper layer's alpha
  is between 1 and 254, the layer below it should be opaque. A rim is one pixel
  wide, and two along an edge that is nearly level or upright, so let the lower
  layer go on for two pixels past the last opaque pixel of the upper one, and
  its own soft rim come after that. Two rims that only meet do not fill the
  pixel: two halves cover three quarters, and the ground shines through, or the
  line shows. Two pixels are enough however large the figure is drawn, because
  the layers are put together before the picture is enlarged. Art of another
  size, such as a half-size set, needs them at its own size.

A figure that is to look half clear as a whole, such as a ghost, is put together
solid and then drawn with less opacity. Layers of half clear art would show each
other.

A clear pixel that touches the figure, corners included, takes the mean colour
of what it touches there, each pixel counted by its alpha, and of the line alone
if it touches the line, because smooth sampling mixes it into the edge. So
neither a figure without an outline nor one with a light line gets a dark rim,
even where the sheets lost the colours of their clear texels. Farther away a clear
pixel keeps the colour of the nearest layer that has one there.

A click hits every pixel with an alpha above 0, so also a soft rim and its line.

## The line

`outline` is `None` for a figure without a line, or draws one, a pixel wide,
around the whole figure. The line is as soft as the edge it follows: each pixel
is filled up to the alpha of the most solid pixel beside, above or below it.
So the line also lies under a soft rim, between it and the ground, and the pixel
after a rim that is a quarter solid gets a quarter of a line. Inside art that is
evenly clear, such as a veil, there is none. The line is one of two:

- `Outline::Color`: one colour, such as `Outline::Color([16, 12, 20, 255])`.
- `Outline::Shade`: at each pixel a share of the mean colour of the pixels it
  touches, each counted by its alpha, so red cloth gets a dark red line and skin
  a brown one. The share is in 256ths, from 1 to 255: `Outline::Shade(165)` gives
  a faint line, `Outline::Shade(115)` a clear one.

The line stays inside the frame. Leave a clear pixel at the edges of a frame for
smooth sampling, and one more for a line.
`ComposedFigure::winners` tells which layer gives most to each pixel, or that the
line gives more than all layers together.

## Dyes

The renderer knows colours, not names: a named dye is data of the game.

A dye replaces the colour of its area and keeps the light and dark. The art's
lightness, `(77 red + 150 green + 29 blue) / 256`, picks a step of the dye's
ramp: 128 is the dye itself, darker steps go towards black and lighter ones
towards white. Grey art with a lightness of 128 where it is plainly lit works
best. For art drawn darker or lighter, `Dye::level` says how light it is there:
with `level: 62`, art of lightness 62 becomes the dye itself, 31 is as dark as 64
is at the usual level of 128, and 124 or more is as light as it gets. The level
changes nothing where the art is not dyed. Texels outside the areas, and areas
without a dye, stay as drawn.

`DyeMaterial` says how far the ramp goes, so that one red suits both a cape
and a breastplate:

| Material | Shadows | Lights |
| --- | --- | --- |
| `Cloth` | soft | medium |
| `Leather` | soft | weak |
| `Metal` | deep | strong |

A dye whose strongest channel is below 36 is raised to it, and one whose
weakest is above 232 is lowered to it. Pure black and white would otherwise
lose their shadows or lights.

## Figure files

A figure file, `tilewright.figure/1`, is JSON beside its sheets. It says which
bodies and shapes there are, where their art lies, and how they go together.

```json
{
  "format": "tilewright.figure/1",
  "pixels": 1,
  "frame": [56, 64],
  "feet": [28, 54],
  "sheets": [
    {
      "size": [256, 128],
      "color": "human.png",
      "guide": "human.guide.png",
      "relief": "human.relief.png"
    }
  ],
  "actions": {
    "stand": { "millis": [1000] },
    "strike": { "millis": [80, 80, 120], "mode": "once" }
  },
  "rest": "stand",
  "places": [
    { "name": "legs", "lift": 1 },
    { "name": "hair", "lift": 1 },
    { "name": "head", "lift": 2, "plain": "helmet" },
    { "name": "shield", "lift": [0, 1, 1, 1, 1, 1, 0, 0] },
    { "name": "weapon" }
  ],
  "bodies": {
    "human_male": {
      "build": "human",
      "areas": ["leather"],
      "wears": ["bare_legs"],
      "art": {
        "frames": {
          "stand": [
            [[0, 0, 64, 20, 48, 18, 7]],
            null, null, null, null, null, null, null
          ]
        }
      }
    }
  },
  "shapes": {
    "bare_legs": {
      "place": "legs",
      "areas": ["leather"],
      "art": {
        "human": {
          "frames": {
            "stand": [
              [[0, 64, 64, 12, 24, 22, 30]],
              null, null, null, null, null, null, null
            ]
          }
        }
      }
    },
    "hood": {
      "place": "head",
      "areas": ["cloth"],
      "takes": ["hair"],
      "art": {
        "human": {
          "frames": {
            "stand": [
              [[0, 24, 0, 14, 14, 21, 9]],
              null, null, null, null, null, null, null
            ]
          }
        }
      }
    },
    "helmet": {
      "place": "head",
      "areas": [{ "material": "metal", "level": 90 }, "cloth"],
      "hides": ["hair"],
      "art": {
        "human": {
          "frames": {
            "stand": [
              [[0, 0, 0, 12, 14, 22, 9]],
              [[0, 12, 0, 12, 14, 22, 9]],
              null, null, null, null, null, null
            ]
          },
          "points": {
            "crest": {
              "stand": [[[28, 9.5, 1]], [[28, 9.5, 1]], null, null, null, null, null, null]
            }
          }
        }
      }
    }
  }
}
```

| Field | Holds |
| --- | --- |
| `pixels` | How many art pixels lie side by side in one pixel of the world, 1 to 4; 1 by default. With 2, art of double detail is drawn at half size, so a figure stays as large |
| `frame` | Width and height of the box all frames share, in art pixels |
| `feet` | The point of the box that stands on the ground |
| `sheets` | Each with its `size`, the address of its `color` sheet and, if it has them, of its `guide` and `relief` sheets, each a PNG or a WebP [without loss](#saving-sheets), relative to the file |
| `actions` | By name: `millis`, how long each frame shows, which also says how many there are; `mode`, `loop` (the default), `ping-pong` or `once` |
| `rest` | The action shown for one that a body does not have. Every body has it |
| `places` | In the order of their layers, the first listed drawn first. `lift` is one number, or one for each facing; 0 by default. `plain` is the shape shown there for one the file does not know |
| `bodies` | By name: the `build`, which says whose clothes fit; `areas`, for dye areas 1 to 4; `wears`, shapes it has on without being told; and `art` |
| `shapes` | By name: `place`, `areas`, `takes`, `hides`, `instead` and `art`, by build |
| `parts` | Files with further shapes, if there are any; see [below](#parts) |

Bodies, shapes and actions may also say [whom they are for](#children-and-teens).

**Art** is `frames`, by action, and `points`, by name and then by action. Both
hold a list of the eight facings, each a list with one entry for each frame of
the action. An entry is `null` where nothing shows, and so may be a whole
facing. A shape may leave an action out, as a bow does that shows only while
shooting. If the body leaves out the action that is asked for, the whole figure
shows `rest` instead. The order of an object's members never means anything.

- An entry of `frames` is `[sheet, x, y, width, height, left, top]`: the
  rectangle in the sheet, counted from 0, and where its top left corner goes in
  the box. All frames of one action and facing of an art lie in one sheet.
- An entry of `points` is `[x, y, front]`: a point of the box, which may lie
  between pixels or outside the box, and 1 if it is in front of the body or 0
  if it is behind. Points are places for effects, such as a hand or the tip of
  a sword. A reader gives the body's points by name, `hand`, and those of a
  shape by its place and name, `weapon.tip`, so that a sword's and a torch's do
  not clash. For a replacement that is the replacement's place.

**The body** is drawn first, with lift 0, and the places follow in their order.
Two shapes at one place are drawn in the order the look names them. Of a point
that both have, the later one's counts.

**Areas.** Each is the name of its material, `cloth`, `leather` or `metal`, or an
object such as `{ "material": "metal", "level": 90 }`: art as light as `level`,
from 1 to 255 and 128 by default, becomes the [dye](#dyes) itself. Skin uses
`leather`, whose lights are weak, and hair `cloth`.

**Rims.** Art may have [soft edges](#soft-edges). The guide's depth and area count
for every pixel whose colour has an alpha above 0. So write them for the faintest
rim pixel, too, and take both from one thing that covers part of that pixel,
never as a mean. Where the alpha is 0 they mean nothing. A sheet of half-size art
is made the same way from the fine art, not by shrinking a finished guide.

**Relief.** A `relief` sheet is a [relief map](MATERIALS.md), saved [exactly](#saving-sheets). It has
the size of its `color` sheet and is loaded with it. Only its size is checked, and
nothing is drawn with it yet. A page fetches it all the same, so leave it out until
it is used.

**Facings** are numbered 1 to 8 clockwise on screen: 1 is up and to the right,
2 right, 4 towards the viewer, 6 left and 8 away.

**Taken places.** A shape may take places besides its own, listed in `takes`.
A shape whose place another one takes is drawn as its `instead`, or not at all
without one:

- A hood takes `hair`. A braid's `instead` is `braid_hood`, which fits under it.
- A two-handed sword takes `shield`. A round shield's `instead` is
  `round_shield_back`, a shape of its own that hangs on the back.
- A shield takes `light`. A lamp's `instead` is `lamp_belt`.

**Hidden places.** What is at a place listed in `hides` is left out, whatever its
`instead`, also if another shape takes that place. So a closed helmet with
`"hides": ["hair"]` leaves no braid hanging below it, where a hood trims it.

Both rules are applied once, to the shapes a look names and those its body wears:
a replacement neither takes nor hides places, nor is it replaced or hidden
itself. If two shapes take each other's places, both are replaced; if they hide
each other's, both are left out. An `instead` without art for the body's build is
left out; it is not looked up by a shorter name.

**Names** are 1 to 40 of `a` to `z`, `0` to `9` and `_`, which separates words.
A shape that the file does not have, or not for the body's build, is looked up
again without its last word until one fits: `sword_long_flame`, `sword_long`,
`sword`. Then the `plain` shape of its place is taken, and without one it is
left out. A body is never replaced.

Names of shapes in [parts](#parts) count like those of the file itself, whether
their part is loaded or not.

**What a body wears** is part of it, such as bare legs, but gives way to clothes:
trousers with `"hides": ["legs"]` leave out `bare_legs`, so that no skin shows at
their edge. These shapes are drawn right after the body, in the order of their
places and below everything a look names. They take the body's dyes by the number
of the area, and can take and hide places themselves. Each needs art for the
body's build. Give them places of their own, as a shape cannot hide its own. A
look does not name them.

**A look's dyes** go by the number of the area to whatever is shown in place of
the shape it names: a shorter name, `plain` or `instead`. So give a shape and
what may stand in for it the same areas in the same order.

**The name of a look is public.** Everybody who is sent a look can read its
names, and a page that drops the last word learns that a variant exists. A
sender must use only names that everybody may know: if nobody is to learn that
a sword is enchanted, it must be called `sword_long`, not `sword_long_flame`.

### Children and teens

A game may have people of the world who are not grown up. These words keep them
apart from the bodies that players choose, and always dressed:

| Word | At | Values | Without it |
| --- | --- | --- | --- |
| `age_group` | a body | `child`, `teen` or `adult` | `adult` |
| `playable` | a body | whether a player may choose it, `true` or `false` | `true`; a child or teen must say `false` |
| `age_groups` | a shape, an action | a list of those it is for, at least one | `["adult"]` |

```json
{
  "actions": {
    "stand": { "millis": [1000], "age_groups": ["child", "teen", "adult"] },
    "strike": { "millis": [80, 80, 120], "mode": "once" }
  },
  "bodies": {
    "child": {
      "build": "child",
      "age_group": "child",
      "playable": false,
      "areas": ["leather", "cloth", "cloth", "leather"],
      "art": {
        "frames": {
          "stand": [
            [[0, 0, 64, 20, 48, 18, 7]],
            null, null, null, null, null, null, null
          ]
        }
      }
    }
  }
}
```

**A child or teen is drawn dressed**, as one layer: its plain clothes are in the
art of its body. So no look, no `takes` or `hides` and no missing file can take
them off. Other clothes are drawn over them. For quite different ones, make another
body of the same build, which the same hair and hats fit.

A reader refuses a file, or a part, that breaks one of these rules:

- A child or teen has `"playable": false`, and no `wears`.
- Its art shows it in every frame of each facing in which it shows at all.
- All bodies of one build are of one age group.
- A shape has art for a build only if its `age_groups` name the group of that build.
- Art of a body or a shape for an action needs the group in the `age_groups` of that
  action. So the action at `rest` is for everybody in the file.

Drawing needs no rule of its own. A shape that a child cannot wear is not found for
its build, so it is looked up by a shorter name and then left out. For an action
that is not for it, it shows `rest`.

A reader cannot see whether art shows clothes: whoever draws it has to look. And
`playable` is only a word in a file: a server decides what a player may be.

### Parts

A file may leave shapes to files of their own, so that a page loads only what
somebody wears. It lists them all with their places:

```json
{
  "parts": {
    "braid": {
      "file": "human.braid.json",
      "shapes": { "hair_braid": "hair", "hair_braid_tips": "hair" }
    }
  }
}
```

The name of a part is only a label, and how its file is called means nothing.
`file` is relative to the figure file, and the sheets of a part are relative to the
part. A part is JSON as well:

```json
{
  "format": "tilewright.figure-part/1",
  "pixels": 1,
  "frame": [56, 64],
  "feet": [28, 54],
  "sheets": [
    { "size": [128, 64], "color": "human.braid.png", "guide": "human.braid.guide.png" },
    { "size": [128, 64], "color": "human.braid_tips.png", "guide": "human.braid.guide.png" }
  ],
  "shapes": {
    "hair_braid": {
      "place": "hair",
      "areas": ["cloth"],
      "art": {
        "human": {
          "frames": {
            "stand": [
              [[0, 24, 0, 14, 14, 21, 9]],
              null, null, null, null, null, null, null
            ]
          }
        }
      }
    },
    "hair_braid_tips": {
      "place": "hair",
      "areas": ["cloth"],
      "art": { "human": { "like": "hair_braid", "sheets": { "0": 1 } } }
    }
  }
}
```

- `pixels`, `frame` and `feet` are those of the figure file. Rectangles count the
  part's own `sheets`. Actions, places and builds are those of the figure file.
- A part holds exactly the shapes that the figure file lists for it, at the places
  it lists. No name is in two parts, or in a part and the figure file.
- An `instead` in a part names a shape of the same part or of the figure file. In
  the figure file it names a shape of that file, and so does `wears`. `plain` may
  name any.
- A new shape changes its part and the list in the figure file. A new place needs a
  new figure file.
- Give a part whose shapes change a new file name, and keep the old file while
  pages may still have the old figure file: they refuse a part that does not match
  its list, with all its shapes.
- Sheets are not shared between files. One that two files name is loaded and stored
  twice, so keep shapes on the same sheet in the same part.
- Readers from before parts refuse a figure file with `parts` or `like`, although its
  `format` is the same. A page needs a newer reader before such files.

**Like another.** Art on the same rectangles as that of another shape, such as
streaks over hair, may say so instead of repeating them:
`{ "like": "hair_braid", "sheets": { "0": 1 } }` has the frames and points of the
art of `hair_braid` for the same build, from sheet 1 wherever that takes sheet 0.
`sheets` names one for each sheet that the other art uses, of the same size. The
other shape is in the same file and has art of its own. Where nothing is to show,
leave the sheet clear. A figure file may use this for its own shapes as well.

### What a reader refuses

A reader refuses a file with a field it does not know, a rectangle outside its
sheet or box, or a name that leads nowhere, which includes a build that no body
has and a `plain` that belongs to another place. It refuses a [part](#parts) by the
same rules, all of it or nothing. It also refuses a file beyond
these limits:

| What | Limit |
| --- | --- |
| Sheets | 4,096 in the figure file and in each part |
| A sheet | 8,192 pixels a side, and 16 MiB less 12 bytes at 4 bytes a pixel: 2,048 × 2,048 is just too large, 2,048 × 2,047 fits |
| Actions | 64, each of 1 to 64 frames |
| An action's picture, its frames side by side | the same as a sheet |
| The time of a frame | 1 to 60,000 whole milliseconds |
| Places | 64 |
| `lift` | whole numbers from -255 to 255 |
| Bodies, shapes | 4,096 each, with the shapes of all parts counted |
| Parts | 4,096, each of at most 16 MiB |
| Shapes a body wears, and shapes a look names | 32 each |
| Layers of a look: the body and all that is left once hidden shapes are gone | 32 |
| Names of points | 64 for each art |
| `feet` and points | numbers from -8,192 to 8,192 |

A device may allow less than 8,192 pixels a side. Pack art that shows together
into the same sheets, such as one shape on one build: a page loads the whole
sheet for one picture in it.

## Limits

A figure has at most 32 layers with 4 dye areas each, and the picture must fit
one 16 MiB resource and be at most 32,768 pixels wide, all frames together. The
device may allow less: see its largest texture side.

Soft texels take longer than opaque ones. That hardly matters where only the rims
are soft, but a picture that is soft all over takes several times as long.
