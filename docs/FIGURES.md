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
| Green | The depth in half art pixels; 128 at the feet, larger is nearer |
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
- Without depth, `lift` alone decides. It then is the order of the layers,
  and the caller chooses it by facing.

Hiding is up to the caller. Depth hides hair inside a helmet but not hair
below it: leave the hair layer out.

A texel less than half solid never covers one at least half solid. Where all
are less than half solid, the most solid one shows, and the nearest only of
equally solid ones. A pixel is as solid as the most solid texel there. So a
soft edge over another layer leaves no hole in the figure, and a figure that is
half clear throughout stays evenly clear.

A pixel where every layer is clear keeps the colour of the nearest clear texel
that has one, dyed like the rest. Smooth sampling mixes such colours into the
edge, so art should carry its colours a little past the edge.

`outline` draws one line, a pixel wide, around the part of the whole figure that
is at least half solid. A soft edge lies over the line, not between it and the
figure. What is fainter than half gets no line. Clear pixels that touch the line
take its colour, so a light line gets no dark rim. The line stays inside the
frame, so leave a clear pixel at the edges.
`ComposedFigure::winners` tells which layer shows at each pixel.

## Dyes

The renderer knows colours, not names: a named dye is data of the game.

A dye replaces the colour of its area and keeps the light and dark. The art's
lightness, `(77 red + 150 green + 29 blue) / 256`, picks a step of the dye's
ramp: 128 is the dye itself, darker steps go towards black and lighter ones
towards white. So draw dye areas such that a plainly lit surface has lightness
128; grey works best. Texels outside the areas, and areas without a dye, stay
as drawn.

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

A figure has at most 24 layers with 4 dye areas each, and the picture must fit
one 16 MiB resource. The device may allow less: see its largest texture side.
