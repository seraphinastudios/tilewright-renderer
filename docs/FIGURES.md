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
best saved as PNG without colour profile and gamma value (the chunks iCCP, gAMA,
cHRM, cICP and sRGB), because some decoders apply those whatever they are told.
In browsers, `decodeSheet` ignores them.

Load colour sheets by a way that keeps faint texels exactly, too. A browser's
canvas does not: it loses colour where alpha is low, and all of it where alpha is
0. `decodeSheet` reads both kinds of sheet from PNG files.

A layer without a guide has no dye areas and lies at depth 128 everywhere.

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

Hiding is up to the caller. Depth hides hair inside a helmet but not hair
below it: leave the hair layer out.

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

## Limits

A figure has at most 32 layers with 4 dye areas each, and the picture must fit
one 16 MiB resource and be at most 32,768 pixels wide, all frames together. The
device may allow less: see its largest texture side.

Soft texels take longer than opaque ones. That hardly matters where only the rims
are soft, but a picture that is soft all over takes several times as long.
