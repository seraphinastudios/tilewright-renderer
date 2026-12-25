# Relief maps

A relief map is a second picture beside a piece of art. It says which way each
point of the art faces, so that stone can catch a light on the side where the
light is.

## The picture

A map is an ordinary RGBA8 texture in the `ATX1` envelope, with an identity,
revision and digest of its own. Its numbers are used as they are, without any
colour conversion.

| Channel | Meaning |
| --- | --- |
| Red | How far the point leans right: (byte − 128) / 127. |
| Green | How far it leans up the picture, in the same way. Blender and glTF do it like this too. |
| Blue | How much it shines, 0 for not at all. Nothing uses it yet. |
| Alpha | 255. Reserved. |

How far a point faces the viewer is not stored. It follows from the other two:
√(max(0, 1 − right² − up²)). `(128, 128, 0, 255)` is level.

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

`relief_from_normals` takes the RGBA8 pixels of a normal map from another tool.
It expects one with three channels, as most tools write them: right, up and
towards the viewer, where a byte of 0 is −1 and 255 is 1. Each normal is brought
to a length of 1. Clear pixels become level. So do points that face away from the
viewer, such as a black background, and grey points without a direction, where
red, green and blue are each 127 or 128.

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
