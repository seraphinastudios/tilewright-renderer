# Relief maps

A relief map is a second picture beside a piece of art. It says which way each
point of the art faces, so that stone can catch a light on the side where the
light is.

## The picture

A map is an ordinary RGBA8 texture in the `ATX1` envelope, with an identity,
revision and digest of its own. Its numbers are used as they are, without any
colour conversion. As a file it is a PNG, or a WebP without loss saved with all its
numbers, also where the art is clear: see [Saving sheets](FIGURES.md#saving-sheets).

| Channel | Meaning |
| --- | --- |
| Red | How far the point leans right: (byte − 128) / 127. |
| Green | How far it leans up the picture, in the same way. Blender and glTF do it like this too. |
| Blue | How much it shines, 0 for not at all. Nothing uses it yet. |
| Alpha | How high the point lies: 128 is the art's own level, and 12 steps are one pixel of the art. 255 all over the map means that it has no heights. Nothing uses it yet, and the makers below write 255. |

How far a point faces the viewer is not stored. It follows from the other two:
√(max(0, 1 − right² − up²)). `(128, 128, 0, 255)` is level.

## Drawing with one

A quad draws with a map when its `relief` names an entry of the scene's list
that has one, see the [scene contract](SCENE.md#relief). The world compiler and the browser package do
not set it yet.

## Making one

`tilewright-render-resources` makes maps in two ways. Both return an
`Rgba8Image`, whose `envelope()` is what a resource provider serves.

`relief_from_heights` takes one number for each pixel, row by row from the top
left. A height of 1 stands out as far as a pixel is long. A point's slope comes
from its neighbours on both sides.

- `wrap` says whether the art repeats across and down. The map then repeats
  without a seam. An edge that does not wrap takes its slope from the one
  neighbour it has.
- `strength` multiplies the heights.
- `rise` is how long a pixel is on the surface, across and up the picture.
  Level ground drawn as a diamond twice as wide as high needs `[1.0, 2.0]`: one
  pixel up the picture is twice as much ground as one across.

The same heights give the same bytes on every machine, and so the same digest.

Heights have no alpha, so nothing is filled in around cut-out art. Let its heights
go on falling for two pixels past the outline, corners included: ground at one
height is level, and blends into the outline when the art is drawn larger. In a
sheet, both of those pixels must lie inside the picture's own frame, as slopes are
read across the edges of frames.

`relief_from_normals` takes the RGBA8 pixels of a normal map from another tool.
It expects one with three channels, as most tools write them: right, up and
towards the viewer, where a byte of 0 is −1 and 255 is 1. Each normal is brought
to a length of 1. Points that face clearly away from the viewer become level, such as a
black background; those a little past sideways, as along the outline of a coarse
model, count as sideways. Level, too, are grey points without a direction, where red, green and
blue are each 127 or 128.

Art drawn larger with linear sampling blends the map across the outline. So a
clear pixel that touches others, at a side or a corner, gets the mean of what they
have. Clear pixels further away are level. A pixel that is partly covered, as along
a soft edge, counts in full as soon as its alpha is above 0. **The tool must write
the normal of what covers the pixel there, not one mixed with level or with the
background:** a mixed one draws a light rim on the shadow side. Keep a clear
pixel between the pictures of a sheet and the edges of their frames, so that none
takes over the lean of the next.

- `flip` is for maps in which green points down.
- `shine` is for pictures that are relief maps already, with shine in blue. Their
  numbers are copied. Leave it off for ordinary bluish maps.

A map with two channels, only right and up, has 0 in blue when it is opened as
RGBA8. Every point then faces away, and the relief map is level. Fill blue in
first.

A map with its envelope is at most 16 MiB, as any texture.

## Art for relief

Take painted light out of the art in the same change that gives it a map. With
both, the light is there twice, and one of the two comes from the wrong side.
Dark cracks and dirt belong in the art.
