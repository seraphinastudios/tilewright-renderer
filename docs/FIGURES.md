# Figures put together from layers

A figure is a body and what is on it: clothes, a cloak, a helmet, a shield.
`tilewright_render_resources::compose_figure` puts the layers together once,
on the CPU, into one ordinary RGBA8 picture. Everything that works on a
picture then works on the figure without knowing about layers: painter order,
picking, shadows, glow, fading and see-through.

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

Guide sheets hold numbers, not colours. Decode them without colour
correction, or areas and depths shift; a dye area above 4 is refused.

A layer without a guide has no dye areas and lies at depth 128 everywhere.

## Frames

All frames of a composed picture share one box around the feet, so nothing
bobs and nothing jumps. `Figure::frame` is that box, and the frames lie side
by side. For every frame a layer names a rectangle of its sheet and where it
goes in the box, or nothing where it does not show.

A whole sheet is dyed as one frame that covers it. Do not outline it then: the
outline treats the sheet as one picture.

## Which layer shows

At each pixel the layer with the largest depth plus `lift` shows. Of equal
ones the last listed shows.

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

A texel less than half solid never covers one at least half solid. Where all
are less than half solid, the most solid one shows, and the nearest only of
equally solid ones. A pixel is as solid as the most solid texel there. So a
soft edge over another layer leaves no hole in the figure, and a figure that is
half clear throughout stays evenly clear.

A clear pixel that touches the figure, corners included, takes the mean colour
of what it touches there, and of the line alone if it touches the line, because
smooth sampling mixes it into the edge. So neither a figure without an outline
nor one with a light line gets a dark rim, even where the sheets lost the colours
of their clear texels. Farther away a clear pixel keeps the colour of the nearest
layer that has one there.

`outline` is `None` for a figure without a line, or draws one, a pixel wide,
around the part of the whole figure that is at least half solid. A soft edge
lies over the line, not between it and the figure. What is fainter than half
gets no line. The line is one of two:

- `Outline::Color`: one colour, such as `Outline::Color([16, 12, 20, 255])`.
- `Outline::Shade`: at each pixel a share of the mean of the pixels at least half
  solid that it touches, so red cloth gets a dark red line and skin a brown one.
  The share is in 256ths, from 1 to 255: `Outline::Shade(165)` gives a faint line,
  `Outline::Shade(115)` a clear one.

The line stays inside the frame. Leave a clear pixel at the edges of a frame for
smooth sampling, and one more for a line.
`ComposedFigure::winners` tells which layer shows at each pixel.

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
one 16 MiB resource. The device may allow less: see its largest texture side.
