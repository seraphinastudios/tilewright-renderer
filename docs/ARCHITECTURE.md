# Architecture and limits

Dependencies point inward toward contracts:

```text
scene <- resources <- render-api <- testkit
  ^          ^            ^          ^
  |          |            |          |
  +----------+------------+------ render-wgpu <- tilewright-render
  +-----------------------+------ render-sdl3
  +------------------------------ render-ui
  +------------------------------ render-world (used by testkit and the CLI)
  +------------------------------ render-web (wasm32 bindings; uses wgpu and testkit)
```

`tilewright-scene` owns immutable, versioned, sorted render inputs: textured
quads with per-quad effects, each optionally drawing one frame of an atlas or
sprite sheet (see the [scene contract](SCENE.md)). `render-api`
owns targets, lifecycle errors, output planes, and a renderer trait. Resource
providers receive explicit content identity, revision, SHA-256 digest, and byte
budget; this grants no ambient path or URL access. The provider is deliberately
a synchronous ready-cache lookup: consumers perform filesystem/network work
before submission, so rendering never nests an async executor or waits for I/O.
`render-testkit` supplies the
fake provider and exact CPU reference. wgpu device/queue/pipeline/texture types
remain private to `render-wgpu`; SDL owns presentation only. Consumers translate
their state into these contracts through adapters in their own repositories.

Default limits are 131,072 quads, 8,192 pixels on either axis, 16,777,216 total
pixels, 8× scale, 268,435,456 raster samples, and 16 MiB per resource request.
Raster samples bound overdraw: an axis-aligned quad counts its viewport-clipped
bounding box in pixels and any other quad the boxes of both its triangles, 33
times over for a glow quad with a nonzero radius, twice for one with a relief
map, and 9 or 25 times for one that draws lines. The GPU device is created with
downlevel limits except for the 2D texture dimension, which follows the adapter
up to the same 8,192 bound; targets and textures beyond the device's bound are
rejected with a typed error. All float inputs must be finite; color channels are
within 0–1; zero identities/revisions and all-zero digests are rejected. Each
(semantic ID, part) pair is unique, so one object may own several quads, and a
scene names at most 4,096 distinct textures and holds at most 32,768
[particles](SCENE.md#particles), whose bounds count as raster samples too. Sorting is stable by layer, depth,
painter order, semantic ID, then part.

## Quads, rasterisation and effects

A quad is four screen-space corners (top-left, top-right, bottom-right,
bottom-left) with matching texture coordinates, relative to the quad's
optional texture frame or else to the whole texture. It carries a color tint with
alpha, a greyscale amount, an optional glow, sampling, a pickable flag, and the
legacy effect fields. Axis-aligned quads use half-open rectangle coverage. Every
other quad is split into the triangles (0, 1, 2) and (0, 2, 3), snapped to 1/256
px, and filled with an exact integer edge test. Only pixel centres inside each
triangle's clipped bounding box are tested, and the top-left tie rule gives each
pixel on a shared edge to exactly one triangle, as GPU rasterisers do. The CPU
reference and the GPU backend's returned picking planes share this CPU
rasteriser, so semantic, depth, and coverage planes match exactly. These planes
are not independent GPU coverage measurements; GPU colour comparisons separately
check that visible sampling agrees with the contract. The GPU backend submits positions already rounded to the same 1/256 px
grid, so drivers with different snapping and rounding rules start from identical
fixed-point corners.

Texture lookups outside 0–1 are transparent, and no lookup reads a texel
outside the quad's frame: nearest and linear sampling clamp to the frame's
edge, and renderers reject a frame that does not lie inside its texture. The GPU uses two sampling pipelines for whole textures and atlas frames.
Nearest sampling loads the texel `floor(clamp(u, 0, 1 − ε) × width)` in frame
space. Linear sampling loads four frame-clamped texels and rounds the horizontal
then vertical blends to RGBA8, matching the reference. Tint, grayscale, effect
and glow staging also preserve the reference's byte rounding before blending.
Axis-aligned geometry with aligned (possibly flipped) UVs computes coordinates
from the fragment's physical pixel center and flat snapped bounds, avoiding UV
roundoff at included edges and exact nearest-texel ties. Rotated/skewed geometry
and non-aligned UV mappings retain triangle interpolation. A glow quad extends its art by
the glow radius and draws a halo from 16 fixed sample directions around the
art's alpha (a zero radius samples only the centre); it is never pickable,
and scene validation rejects a pickable glow quad. Greyscale uses Rec. 601 luma
weights before the legacy effect swap.

### Smooth edges

A renderer can draw the world with four samples a pixel and show their mean:
`WgpuRenderer::set_smooth_edges`, or `setSmoothEdges` in the
[browser package](WEB.md#smooth-edges). It is off at first, and off means the
bytes a renderer without the option gives. It smooths the edges of quads. Edges
inside a picture, such as those drawn into ground art or cut out by its alpha,
stay as they are drawn.

A shape's edge that falls one pixel in two often lies exactly on two of the
four samples in every pixel, and would still look stepped. So a world compiled
with `WorldView::smooth_edges` in an isometric view has the quads of faces, and
so of shapes, a quarter pixel higher. Below zoom 1 the thin foot that hides
where a side meets the ground stays in place. The quarter pixel sits right at
whole zooms, where faces are on the pixel grid; at other zooms an edge can
change between smooth and stepped while the view glides. Below zoom 1, ground
that follows its corners also overlaps its neighbours by a whole pixel of the
screen, so that no sample between two tiles goes without. At zooms that are not
whole, and at all zooms where tiles are not twice as wide as high, the parts of
large art overlap by half a pixel where ground draws between them, or that ground
would show through in a dotted line; where the art is half clear, that line is a
little denser. The flag belongs to the view, not the scene: set it to
what `WgpuRenderer::smooth_edges` returns each frame, and leave it off for
scenes that no smooth renderer draws.

With smooth edges on:

| Part | What happens |
| --- | --- |
| Semantic, depth and coverage planes, picking | One sample at the pixel's centre, as ever. The quads carry the quarter pixel, so a click finds what is seen there; a pixel an edge crosses belongs to what covers its centre. |
| Art | Read once a pixel, at its centre. Where the centre lies outside the quad, art whose coordinates stay within 0 to 1 is held at its edge, so neither a clear pixel nor the next frame of a sheet shows. Where a wall's edge crosses the edge of a ground picture, a pixel can show a little of the tile behind. |
| Shade, light, relief, contact shadows, water | Worked out once a pixel too, for the samples the quad covers. The shade stays between those of the quad's corners. |
| Particles | Worked out at the pixel's centre and drawn into all of its samples, so a particle keeps its own soft edge. |
| Glow, spots | Fade out within their quads, whose edges are clear. |
| Showing through, cutaways, fog | The marks that say what covers a thing are kept for every sample, so its outline is smooth where a wall cuts it. |
| Bloom, vignettes, grading | Work on the mean, once a pixel. |
| Interface | Drawn afterwards with one sample a pixel: text and widgets keep their bytes. |

The CPU reference draws the same with
`ReferenceRenderer::set_smooth_edges`, at the sample places that Vulkan, Metal,
Direct3D and WebGPU share. WebGL2 and OpenGL do not promise those places, and
software renderers work out less closely what lies beyond an edge, so there a
few pixels at edges may differ more. The visual corpus holds no
smooth case, and the command line has no switch for it.

An adapter needs colour targets of four samples that it can resolve, and depth
of as many. Where it has not, `set_smooth_edges(true)` returns `false` and
frames stay as they are without. A surface whose format cannot be resolved
turns the option off at its first frame, so read `smooth_edges` again each
frame.

The samples take 32 bytes a pixel: four of colour, and four of depth with its
marks. Cards that keep marks apart from depth take up to 48. That is 66 MB at
1920 × 1080, 118 MB at 2560 × 1440 and 265 MB at 3840 × 2160, or up to 400 MB
there. A resize or turning the option off frees them.

Measured on an RTX 3090 with a town of 9,300 quads: 66 MB more at 1920 × 1080
and 265 MB more at 3840 × 2160. Drawing it took 1.66 ms rather than 1.54 at
1920 × 1080, and 2.11 ms rather than 1.91 at 3840 × 2160, or 2.34 rather than
2.13 with bloom and grading. On lavapipe it took 1.4 times as long, and in
other scenes up to 2.2 times, so leave it off without a GPU. No laptop or phone
has been measured.

## World compiler

`tilewright-render-world` turns a world view (camera, height field, stretch
settings, and objects) into a scene. It depends only on `tilewright-scene` and
knows nothing about any game or content format.

`compile` turns one whole view into a scene. `RetainedWorld` keeps a view
between frames instead: each `frame` applies a `WorldUpdate` (objects put or
removed by semantic ID, heights, settings) and returns exactly the scene
`compile` gives for the resulting view. An update applies whole or not at all.
Draw order is kept while only the camera centre, sampling, clear colour,
cutaway, fog, light, effects and clock change. It is kept too when objects of
any kind, however many, change only their looks where they are, such as land
that fades in: their opacity, tint, greyscale, shadow or water, whether they
hide others or can be picked, or how strongly they show through. An object that
is put as it was has not changed. When other objects come, go, move or stand on
ground whose heights changed, land and roofs included, the kept order is
repaired (`repair.rs`): their draws are taken out and put in anew, with those of
what stands under floors that are not what they were, and of ground that now
draws elsewhere. A new order is made if more than half of all objects, and more
than 64, come, go, move or stand on such ground; what is made again because of
them does not count. So it is if very wide ground or floors of very many tiles
are among them, if a level or a further surface comes or goes, even one without
any ground, if a level is raised, if a further surface gets its first ground or
loses its last, on whatever tile, as art draws twice only under none, if heights
change in a view from above, if a ground picture is set, exchanged or removed,
or if the projection, zoom, viewport size or one of the settings that the order
follows changes. What an object cut into pieces counts towards the limits is
kept until more than its looks change, or the floors that cut it, or the heights
within two tiles of it on its own surface, or a level or surface comes, goes, is
raised or gets its first ground or loses its last, or the stretch, slope light,
ground ranks, ground pictures, projection, zoom or viewport size change, or
light begins or ends. Heights that are sent again are compared tile by tile of
the world, wherever the field that holds them begins (`differences.rs`). Objects
count as listed in ascending semantic ID, so a scene never depends on the order
of earlier updates.

A camera on a whole pixel moves all it sees by whole pixels. For such a camera
quads are made around their object's tile and then placed (`kept.rs`), by
`compile` too, so both give the same bits. `RetainedWorld` keeps the quads of
draws in and near the view and only places them again, until their object, its
animation frame, its fog or cutaway, the floors that cut it or the ground
within two tiles of it changes, or their level gets another elevation, another
place among the levels or, in light, walls of another height: when a level above
it comes, goes or moves, or the sky begins, ends or gets another wall height.
Heights elsewhere, other objects, the rest of the sky, lights, effects and the
clock leave them alone; water and glows only get their new time. The projection,
zoom, view size, stretch, slope light, smooth edges, light that begins or ends,
and its fade height and facing drop them all. A ground picture that is exchanged
drops those of the ground that shows it. A frame begins to keep only so many
quads, so that one that is all new does not take much longer for it. The light
field, the draw order and the checks of the scene are as for any camera. A camera
between pixels has its quads made for that frame alone.
`Camera::on_whole_pixels` moves one onto them.

- **Projection.** Isometric tiles step by half the tile size along each axis;
  top-down tiles step by the tile size. Switching projection changes only the
  camera.
- **Levels.** Every object is on level 0 or on one the view names, above it
  (positive) or below (negative). A level has an elevation in height units and
  its own height field, relative to that elevation; elevations never fall from
  one level to the next one up. A level only lifts what is on it and orders
  it (below), so tiles keep their x and y on every level. At most 64 levels.
- **Surfaces.** A level can have more ground on the same tiles, such as a
  bridge over water: `surfaces`, by level and by number from 1 up, each with
  its own height field relative to the level's elevation. An object names its
  `surface`; 0, the default, is the level's own ground. Ground art, bending,
  corners, slope light, cliffs, contact shadows, standing height and picked
  ground use the object's surface, and surfaces never join each other. Fog,
  light, walls and cutaways stay the level's.
  - A surface lies only where it has a height. Ground on its other tiles is
    refused, inside the field or out, and its edge has no side faces. Art may
    stand there, at height 0.
  - Where two surfaces tie in the order (below) the higher number draws later,
    so it should lie higher. Nothing checks that.
  - Light stays the level's, and so do cast shadows: a `shadow` falls on every
    surface it reaches, on a deck and again on the water below. Give art on a
    deck a contact shadow only.
  - At most 256 surfaces, whose tiles count with the levels' towards the
    height fields' limit (see Validation).
- **Cutaways.** Objects on higher levels, and `overhead` objects on the same
  level, cover the tiles below. A view's cutaway names a tile and its level.
  If ground or overhead art covers that tile, the whole surface connected to
  it through shared tile sides opens, together with the other covering art on
  it or on the tiles around it, such as a storey's walls. Its opacity scales
  what was cut away, which cannot be picked either way; 0 leaves it out.
  Double-drawn art that is faded draws once. A page can name its player's
  tile every frame: where nothing covers it, nothing opens. The art that could open may cover
  at most 2¹⁸ tiles (512 × 512) together.
- **Showing through.** Standing art with a `show_through` above 0 also shows
  where other art covers it on the screen, such as a walkway some levels up and
  nearer the viewer, which a cutaway leaves alone. It shows its own art, in its
  own light, at that share of its opacity. Parts in sight stay exactly as they
  are, and picking still finds what covers it. Art that the object's `alpha` or
  the cutaway's opacity draws at less than half does not count as a cover, and
  neither does art with `hides: false`, such as grass, which would show specks of
  who stands behind it, but the translucent parts of a texture do. Where several
  such objects are covered, the front one shows, and none shows through another in sight. A
  glow and a contact shadow do not show through, nor does an object that the
  cutaway opens or the fog hides. The object's quads count once more towards
  the view's limits.
- **Hidden lines.** With a `hidden_line` instead, only a line along the edge of the
  art shows where it is covered, and perhaps a second one inside it, by the same
  rules. A line is as thick as its width in art pixels of the world, rounded to whole
  pixels of the screen and at least one, whatever the object's scale and the
  texture's size, so it is the same on art with one or two texels to a pixel. It fades
  with the object's `alpha`, and its `light` sets its share of the object's light and
  of the fog's tint; the fog's greyscale does not change it. The edge is that of the
  whole art: cutting it into strips or at floors adds no lines. Each pixel of the copy takes up to 9 samples, or 25 with the inner line. That
  many are charged for the whole object ahead of time, in view and covered or not, so
  walking behind a house cannot exceed the limit. The lines are made anew for every
  frame, one entry of `SceneTables::lines` for each object that shows any, so kept quads
  know nothing of them. A view has at most 65,535 objects with a hidden line, in view or
  not. Quads with a line have a shader and pipelines of their own, which a renderer
  makes when a scene first has lines. As a branch of the common shader they slowed
  every quad down on SwiftShader, with which browsers draw without a graphics card.
- **Faces.** A standing object can draw flat four-cornered faces in the world,
  such as the sides of a wall or a roof, instead of upright art. A corner is a
  point on the tile plane and a height in art pixels above the object's base,
  so whatever the zoom or terrain scale, faces of neighbouring objects that
  share a corner share its point on screen, unless their bases differ. All faces
  move a small part of a pixel left and up, which keeps pixel centres off
  their edges and texel boundaries. The
  object's faces draw in the order listed, at the object's place in the painter
  order, or strip by strip if it covers several tiles (Large art); there is no
  depth buffer. The slope light shades a face by its normal at
  each corner, falling evenly to nothing right opposite the light, so upright
  faces keep their texture where terrain would turn black. In a lit view a face shows the light
  of a tile it names, at most 8 tiles away, so the two sides of a wall can differ.
  That light carries the tile's fog, which fades at its edges as on the ground;
  the object as a whole is hidden while its own front tile is unseen. Faces
  block no light themselves. What sprites have and faces do not (scale,
  rotation, glow, contact shadow, showing through, double draw and animation)
  is rejected, not ignored.
- **Shapes.** `shape_faces` turns walls, blocks, eaves and mounds into such
  faces, before anything is compiled, so the compiler knows only faces. It is
  pure, and its result depends on the shapes, the object's tile and the
  projection. A material's art repeats and is placed by world tile, so the
  pattern runs on between objects; a surface is cut into one face for each repeat
  it shows, and too many are refused before they are built. A tile's walls stand
  on its two front edges, the only ones the viewer sees, and a wall behind it
  belongs to the tile behind. The foot of walls and blocks reaches
  `SEAM_BLEED_PX` below height 0, because ground art reaches that far past its
  tile; for the order of ground and objects it still stands at 0.
- **Fog.** A level's fog marks tiles unseen, remembered or visible; tiles
  outside it are visible. Objects whose front tile is unseen are not drawn or
  picked. Remembered ones take the view's fog style, a tint and a least
  greyscale. The page decides what is remembered, objects included.
- **Terrain stretching.** Each tile corner takes the mean, max, or min of the
  surrounding tile heights; neighbours beyond an optional cliff threshold keep
  a hard edge. With `linked_corners`, tiles that share a side and differ by at
  most the threshold are linked, and all tiles around a corner that are linked
  to each other share its height, so linked tiles never tear apart; see
  [linked corners](WORLD-VIEW.md#linked-corners). A flat tile is one rectangle. A bent isometric tile maps its art
  onto a 4 × 4 bilinear mesh one art pixel larger than the lattice cell, so
  neighbouring meshes overlap instead of leaving hairline seams. Top-down
  ground shifts up by its tile height without bending. Isometric tiles must be
  wider than twice the seam bleed, and tile coordinates and the camera centre
  stay within ±2⁴⁰; a view whose projected corners overflow is rejected rather
  than culled.
- **Ground pictures.** Ground can show its part of one picture that lies over many
  tiles, instead of art of its own: `WorldView::ground_pictures` holds such pictures by
  number, and an object names one with `picture` (`pictures.rs`). The part follows from
  the object's tile alone, so the pattern runs on over tiles, levels and surfaces
  wherever their ground shows the same picture.
  - *Place.* The picture is drawn as level ground looks on the screen. The back
    corner of isometric tile (0, 0) lies at its top left corner, and tile (x, y)
    starts `(x − y) · w/2` to the right of it and `(x + y) · h/2` below, where w × h
    is one tile in the picture, both taken around the picture's size. Top-down tiles
    step by w and h. Its size must be a whole number of tiles, or the view is
    refused. A picture drawn at several pixels to an art pixel shows them where the
    zoom does; it is not made smaller well, so exchange it for a smaller one below
    that zoom. That sends no object again.
  - *Shape.* A tile's art of its own ends in pixel steps and overlaps its
    neighbours. A picture is cut exactly along the tile instead: one quad, whose
    corners neighbours share down to the last bit, so that every pixel belongs to
    one tile at any zoom, with smooth edges too. The corners move as the ground does,
    1/16 pixel left and up, which keeps the middle of every pixel off the edges and,
    at whole zooms, off the borders of texels. For bent ground, where a border can
    still run through the middle of a row of pixels, the picture lies a few
    thousandths of a texel further that way. Beside isometric art of its own, single
    pixels between that art's steps and the picture's edge show what lies behind both,
    unless ground with a picture lies under that art.
  - *The picture's edge.* A diamond over the left or right edge of the picture
    takes two quads, and so does one over its upper or lower edge. In a picture of
    8 × 8 tiles one tile in eight does, 1.125 quads a tile. Quads never blend over that
    edge with linear sampling, which a soft pattern can show as a fine line there.
  - *Slopes.* A bent tile takes the same 4 × 4 mesh as other ground, 16 quads, or 20
    where the picture's edge runs through it. It does not reach past its tile, as
    neighbours meet exactly. The sides of cliff faces under ground with a picture reach
    out to its edge or to the pixel edge where those of other ground end, whichever is
    further, so faces of both kinds meet. A floor with a picture cuts art below it along
    its edge.
  - *Look.* A picture has a tint, whose factors go to 2 and which the slope light
    multiplies up to that limit, and can be mirrored: one picture then serves
    several kinds of ground, with lines that run two ways. The object's own tint,
    greyscale, alpha, water, cliff, fog and light work as on other ground, and so
    does what [lies on it](SCENE.md#cover): each quad takes the kind, the land and its
    place on the tile. What lies takes the shade of the slope but not the tint, so on
    ground of a kind the quad's colour has all of that. The limit of 2 then holds for the
    slope light alone, so where the two come to more, such ground is a little brighter.
  - *Kept worlds.* A new picture under a number makes only the quads of its own
    ground anew.
- **Slope light.** An optional light shades ground by how its slope faces it,
  as a brightness of each corner of its quads. Level ground keeps its
  brightness, slopes towards the light gain and slopes away lose, up to the
  chosen strength. The slope at a corner comes from the four tiles around it,
  and only from pairs that blend, so tiles with the same blending neighbours
  shade it alike and slopes run on smoothly, beside cliffs and holes too;
  across a cliff each side uses its own tiles. Slopes that face right away
  from the light turn black at full strength. A flat tile beside a slope is cut into
  4 × 4 parts along whole pixels, which moves no texel.
- **Light.** A view with `lighting` turns ambient light, coloured lights and
  walls into the scene's [light field](SCENE.md#light-fields). Colours say what
  they do to art: 1 leaves it as it was drawn. Lights add up as light does,
  squared, and the sum shows as its square root; a sum past the chosen maximum
  is scaled back, which keeps its hue.
  - *Lights* belong to one level and light nothing on others, unless the view
    asks for that (see *Storeys* below). They fall off as
    (1 − (d / radius)²)², so they end without an edge. Each has a source of its
    own size: a sample sees all, none or some of the 8 points on its rim,
    which gives shadows soft edges that widen with distance. A light may
    flicker with the view's clock, by the same amounts on every machine.
  - *Walls* stop some or all of the light through a tile's body or through
    any of its four sides. The body of the tile a sample is in, and of the one
    a light stands in, never stands in its way. A tile whose body stops
    everything is solid: it shows the light beside its open sides towards the
    viewer, the brightest if there are two, or beside the others if those are
    solid too. A *round* body is a post in the middle of its tile instead, which
    is never solid and lets ambient light pass. Its slim, soft shadow falls on
    what is behind its middle, in its own tile as well. In a light's own tile it
    counts less the further inside the light is, and not at all from a quarter
    of a tile on.
  - *Ambient light* can reach each tile in part, to darken a cave or a room.
    A corner takes the mean of the tiles around it that open onto each other,
    so shares blend across open ground and not through walls. The light of
    lamps meets across open tiles too, except that right at a shadow's edge
    neighbours can take slightly different sides of it.
  - *Storeys.* With `tile_height`, which says how many art pixels are as high
    as a tile is wide, light works in all three directions. A light then has a
    height above its level and reaches every level within its radius, by its
    distance through the air. Its rays go through the walls of each storey
    they pass, and through the `floor` of each tile where they cross from one
    level to the next, up or down alike. A tile without one is a hole, and a
    floor can stop part of the light. A lamp taller than its storey counts as
    standing in the one it reaches into, so it lights the roofs around it and
    those shade the ground below. A level's ground takes the light half a tile
    above it, or half way to the next level if that is nearer, and standing
    art fades from there to the light at `fade_height`, or just below the next
    level. Only storeys count: the height of terrain within a level does not.
  - *Sky.* A view can have a sky over all of its levels: up to four suns and
    moons, each with a direction, a colour and a softness, and the colour of
    the open sky. It needs `tile_height`, and its light adds to the ambient
    light. A sample gets a sun's light if the way there is clear: past the
    walls of its own level and, through what the floors leave open, past those
    of every level above. Walls reach up to the next level, or to `wall_height`
    on the highest one. Of the open sky it gets the part it sees, along 13 ways
    from straight up to low. So a street lies in the shade of its houses, light
    falls through windows and doors, and the sun reaches a cavern floor down a
    shaft when it stands high enough. Where the caller has no upper level to
    draw, a level with floors alone still covers what is below. Rock with rock
    all around it shows its top.
  - *Tops of walls.* A face marked as the top of a wall (`ObjectFace::wall_top`,
    which wall shapes set on theirs) is not shaded by walls of its own level. It
    goes evenly from the light on the ground to the sky's light above the walls
    by its height in its storey, so a low wall in the shade stays nearly as dark
    as its front, and one as high as its storey is shaded only by walls of the
    levels above, by floors farther up or to the side and by taller objects.
    Where a floor lies right over the storey, whichever level it belongs to,
    the light at the top goes from the sky's light there towards the light on
    the ground, if that is brighter, by how much light the floor stops: all the
    way under a solid floor, 90 of 255 of it under one of opacity 90. Shadows of
    objects do not take it below that share of the ground's own, shaded light.
    So under a solid floor a top is never darker than the ground, also with
    somebody on that floor, but it can change at once where the floor ends, as
    at the edge of a terrace beside a taller house. A storey reaches up to the
    next level, or to the sky's `wall_height` on the highest one. Lamps light
    such a face as they do any, though one lower than its storey is lit as if
    `fade_height` were at least the storey's height. A marked face above the top
    of its storey, in a storey of no height or without a sky shows what all other
    art does. The light on tops is kept beside a level's own, only for levels that
    show one, and in room of its own, so it never makes other light coarser, and
    where the camera is does not matter. Only in a view of more than 42 levels
    with `facing` has a light field too few layers for it. There marked faces show
    what all other art does.
  - *Object shadows.* An object with a `shadow` stands in the sky's light as an
    upright column, and shades the ground and what stands there, but not
    itself or the ground of its own level that it covers. Shadows fall as if the
    ground were level, up to 16 tiles far, spread by at most 2 tiles, and pass
    through walls. `MAXIMUM_SHADOW_TILES` bounds how many a view may have, about
    10,000 slim ones. Art with a shadow painted in should have none.
  - *Contact shadows.* An object's `contact` is not part of the light: it is a
    dark spot on the ground under standing art, drawn right before the art and
    the same in any light. It follows the slope of the ground and the object's
    `offset_px`, but not its `z`. Its radius is at most half the footprint, so
    on level ground it stays on the object's own tiles until the object is moved
    off them. It draws with its object, after the ground in front, so a step
    along either axis does not cut it. For a step along both at once, put the
    object on the tile nearer the viewer and move it back with `offset_px`. In
    return it also darkens the foot of art drawn earlier that it touches, such
    as a wall right behind, and shows over higher ground in front of a lifted
    object or beside a larger footprint.
    Like all art, it must span less than the largest viewport side, which counts
    on slopes of thousands of pixels.
  - *Water.* An object's `water` lays moving ripples and glints over ground art,
    before its light. The pattern belongs to the world and not to the tile, so it
    runs on over neighbours and slopes with the same values. It moves with the
    view's clock. Changing its size, speed or flow makes the pattern jump, as
    both count from a clock of 0.
  - *Bloom.* A view's `bloom` is the scene's, with its radius scaled by the
    zoom. It works with or without light; under light, emissive art stands out
    most.
  - *Round fog.* A view's `round_fog` is a circle on the ground, on every level
    alike, around which the finished view fades into another look. It becomes the
    scene's vignette. Unlike fog by tile it is no part of the light, so it can
    follow a walking player on every frame without light being worked out again.
  - *Grading.* A view's `grade` is the scene's. It is not part of the world's
    state over time: to blend from one mood to the next, the caller gives each
    frame values in between.
  - *Moving suns.* The view says where a sun stands `next` and how much of its
    light already comes from there, so shadows blend from one place to the
    next. The caller works out both from its own time of day. While none comes
    from there, a kept world works its shadows out over 120 frames ahead,
    which never changes what a frame shows.
  - *What takes it.* Ground takes the light of the point each pixel shows, and
    a cliff face that of its edge. Standing art takes it across its width: in
    isometric views along the diagonal of its tile, or along both front sides
    of a larger footprint, which takes two quads, and from above along its
    front row. Turned art on a larger footprint only roughly follows those
    sides, and where the two quads meet a texel can fall the other way. Up the
    art, lights fade to the chosen share at the chosen height. Emissive art and glows take none, so they stay bright.
  - *Light in front.* The light of the ground before a wall includes what comes
    from behind the wall, through its windows. With `Lighting::facing`, upright
    faces right behind the tile they take light from show only the lights in
    front of that line; one whose soft source crosses it counts in part, unless
    a wall there holds the source to one side as it does for shadows, and
    the sun or moon by the way it stands. Such faces need the light along two
    edges of a tile only, so the field keeps both as the first and last row of
    one more level for each level that has such faces in view. Shadows are not
    worked out again for it, and the scene and renderers know nothing of it.
  - *Fog* moves into the field: what is remembered or unseen fades in over the
    samples beside its border instead of ending at it; with two samples a
    side it ends there. The middle of a visible tile always shows clearly.
    Emissive art keeps its tile's fog style.
  - *Cost.* A light's shadows are kept until it, or a wall near it, changes, or
    with `tile_height` the height of a level in its reach. Where only walls
    change, just the tiles are worked out again whose straight ways to the
    light may meet one of them, so a step that uncovers a few walls costs far
    less than new lights do, and a level that comes or goes leaves the
    shadows on the storeys nearer the light alone. The field covers the
    tiles in view, in steps of 4. When a light, its flicker, a wall, the fog or
    the ambient light changes, or other tiles show, a kept world writes only the
    tiles which that can reach, and shares all squares of 4 × 4 tiles without
    any with its last field, bit for bit what a fresh view gives. Tiles that
    fog shows as never seen are dark whatever light they get, so lamps do not
    look for ways there until they are seen. Light is only worked out
    for the tiles that a quad takes light from, and that of the ground, of
    faces and of wall tops each only where one takes it: an isometric
    view shows about half the tiles of its rectangle, and upper levels mostly
    a few roofs. Light is 0 on all other tiles, and the field has no squares
    without any that show. A tile that comes to show, with the camera or under
    somebody who steps on it, is written in that same frame, and is dark
    again once nothing shows it. The sky's light goes by whole squares. A view
    too wide for its samples uses fewer a tile, and past that lights only the
    tiles around the camera, giving the rest the light of the nearest edge. It
    holds at most 1,024 lights, of radius 32 or less, that reach 2,097,152
    samples together; between storeys, each further level in reach counts
    twice. The sky's light is kept too, and when walls change or a level comes
    or goes, just the tiles are worked out again whose ways to a sun or up to
    the open sky pass a changed one, and of their ways only those that do:
    whether nothing or everything gets down each of the others is kept. That
    takes 2.5 kB for each square of 4 × 4 tiles near walls and 1.7 kB for each
    place of a sun, and goes with its level or once it is out of view. Views of
    more than 65,536 tiles, counted over their levels, do without it and
    follow all ways of such tiles. Ways to a sun end after 32 tiles, and with more than
    2,097,152 samples in view, counted over all of the view's levels, its
    shadows are worked out at the tiles' corners only. Objects that move with
    their shadows cost only those shadows and the encoding of the field, as a
    flickering light does; ones out of reach cost nothing. All of that bounds
    the work but does not make it cheap: with wide, soft lights among many
    walls it is about a second, and with four soft suns over 160,000 tiles
    under two storeys nearly three. Low suns, suns that blend into their next
    place, many levels and walls that let most light through multiply that:
    views made to be slow take more than a minute to open. So do object
    shadows: moving 10,000 tall ones, all in view, takes about 0.4 s a frame
    with one soft sun and 3 s with four soft ones that blend, and more on
    several levels.
- **What lies on ground, roofs and walls**, such as snow (`land.rs`). `WorldView::cover`
  says how much lies in each of 8 areas, which kinds of surface there are and what it
  looks like, `WorldView::land` how openly each level's tiles lie, and
  `WorldObject::cover` which kind a piece of ground or an object with faces is. The
  compiler makes the scene's [cover](SCENE.md#cover) of that, with two layers for each
  level: one for its own ground and one for `overhead` objects, such as roofs, and further
  surfaces, such as a bridge, which lie as openly as `LandTile::open_above` says and not
  as what is below them. While the tops of walls are in view, their level has two more.
  - *Faces.* Their corners, not their normals, say what can lie on one: nothing if it is
    steeper than about 73° or its normals look down, and in isometric views lines down the
    slope if it is not level. A face lies on its own tile whatever light it takes, so a
    window sill is as its wall's tile is and not as the one in front. One past the tiles
    its object stands on, such as an eave, is as the tile whose light it shows. A
    face that something can lie on takes the same light with `facing` as without.
  - *Tops of walls.* One lies as openly as the less open of the two tiles it stands
    between, so those around a room are bare and that of a garden wall is not, whichever
    tile the wall belongs to. It blends along the wall only: what comes in by a door does
    not reach the top above it. Beside a tile that nobody has seen its own tile counts
    alone. Tops along a tile's two sides have different neighbours, hence two layers.
  - *Not yet:* standing art without faces has no kind.
  - *Corners.* Each tile has its own `areas`, `second` and `place`, so give neighbours the
    same numbers at common corners. How openly a corner lies is worked out: it is the mean
    of the tiles around it. On a level's own ground only tiles count that open onto each
    other, so a floor is dry right up to the wall that snow leans on outside. Doors and
    windows, which let some light through, count as open.
  - *What nobody has seen.* A tile that is `None`, or that the fog calls unseen, has no
    land, and nothing about it changes another tile: neither its land nor its walls. Its
    neighbours look as if it were not there, and can change when it comes in sight. Of the
    fog only that counts, so land that fades in costs nothing here.
  - *Light.* What lies takes the light of what it lies on. In a view without `lighting`,
    ground and faces that something can lie on take plain light, which has only the fog of
    their tiles, and look as they do without cover, but for the brightest ground pictures
    on slopes (*Look* above). For a face that is the tile whose light it shows
    (`light_tile`), so at the edge of what is seen it can have other fog than the rest of
    its object, as in lit views. All else there takes no light, and lamps, walls, shares of
    ambient light and the sky still count for nothing. With `lighting`, level ground with a
    kind takes light and fog where its art lies to the pixel, which changes it by a few
    steps of 255, and by up to about 20 at the edge of what is unseen. In a view too wide
    for its light, ground past the lit tiles is bare, but on a quad of several tiles that
    reaches past them, what lies goes on as at the edge. Ground with a kind has the fog of
    the nearest lit tile, as all has in lit views.
  - *The pattern* lies fast on the world if the camera stands on whole pixels
    (`Camera::on_whole_pixels`). Between them it is up to half a pixel off.
  - *Cost.* Amounts, the look and more kinds change no quad and no land. A walk can send
    the edge that comes in as a `LandPart`, which costs what the part does and a little
    for each square of the level's land: about 0.5 ms for 1,024 × 1,024 tiles, and next
    to nothing for as many as are in view. A kept world
    works out only the squares of 4 × 4 tiles beside a tile whose land or walls changed, or
    that was seen for the first time, and shares the others with its last scene, bit for bit
    what a fresh view gives. With `lighting`, 4 levels of 60 × 60 tiles add 0.3 to 0.4 ms
    to a step of a walk and nothing to a frame at rest. Without it they add about 1.5 ms
    and 0.3 ms, as their ground then takes light that it does without otherwise. An update
    that is refused leaves the land as it was.
- **Cliff faces.** Ground of one tile may name art for its cliffs. Where its
  front edges end higher than the neighbours in front, a face covers the drop:
  both front sides in isometric views, the lower one in top-down views. The
  art spans the edge once and repeats downwards from the top, at most 64
  times, then stretches, and is cut off where the face ends. Faces belong to their tile: they pick as it and draw
  just before its ground, which covers their top edge, as the ground in front
  covers the bottom one. They reach a pixel under both, so translucent ground
  shows a stronger line there. A neighbour without a height of its own, such as one
  outside the field, gets no face.
- **Standing art** sits with its bottom centre on the front of its footprint,
  raised by the tile height and the object's `z`. With `linked_corners`,
  isometric art without faces is raised by the drawn ground there instead (see
  Draw order). Art over several tiles draws in parts (Large art).
- **Draw order.** Top-down scenes draw ground ranks first, then order by
  row. Isometric scenes walk the diagonals (x + y of an object's front tile)
  in slots. Slot k draws, each part by layer rank, sub-layer and column:
  1. the ground of diagonal k that does not rise above the standing art
     behind it (below);
  2. the standing art of diagonal k − 1;
  3. the rest of the ground of diagonal k.

  Standing art is anchored at the front corner of its tile, so its lower
  corners overlap the ground of the next diagonal and nothing further: ground
  two diagonals ahead starts below the art's foot. Ground on diagonal k goes
  in part 1 unless a standing object on diagonal k − 1 whose art can overlap
  it horizontally stands lower, in screen pixels of lift, than the ground's
  highest corner. An object's base is its tile's height plus its `z`;
  ground corners are taken after stretching. Screen x does not depend on
  heights, so the overlap test uses only each object's widest frame, pivots,
  scale, rotation, glow and offset, widened by two screen pixels for snapping;
  when it cannot rule a pair out, the ground stays in part 3.

  A double-drawn object's repeat draws in the slot two diagonals past its
  own, so a standing one also holds back the ground there that rises above
  its base, and a ground one holds back all the ground there it can reach,
  as 0.8 drew it. Each object marks at most 16 ground tiles per diagonal it
  holds back, and wider art holds back that whole diagonal. The marks are
  sorted vectors of the keys ground occupies, built with one sort, so with
  n objects and g ground objects the work is O(g log g + n log g) whatever
  the coordinates. A column range that lies wholly outside where ground can
  lie is skipped before any integer arithmetic, so no offset or zoom can
  overflow it.

  Large art: isometric standing art over several tiles, pictures and faces
  alike, draws in upright strips half a tile wide. Above each lies one front
  side of one tile of its footprint, and the strip sorts as if it stood on that
  tile, so what stands beside the rear of a long thing covers it. Art wider than
  its footprint sorts with the outermost tile. What lies lower than all ground
  that draws before a strip, such as the feet of art that does not follow the
  edge of its footprint, draws with the front one instead, so no ground in front
  cuts it. With linked corners that line follows the drawn ground where it runs
  on from the strip's own tile, so a house stays whole on an even slope, while a
  tile raised behind a cliff covers it. Where two large things touch on a slope,
  a few pixels of the rear one's foot may show on the front one. Halo, contact
  shadow, light and copies that show through are cut in the same way and look
  like one; every strip has the object's identity. Strips meet on whole pixels.
  Art no wider than its front tile stays whole, and so does art that would fall
  into too many pieces.

  Pixel-art ground ends in steps, which reach up to one art pixel over the line
  a strip is cut along. The last art pixel of each strip above the ground in
  front of it therefore draws right after that ground, before whoever stands
  there. At a front corner of a tile, that ground may still cover up to two art
  pixels of the lowest row of a wide foot.

  A footprint of several tiles is for things that fill those tiles from the
  ground up, such as a wall or a table. What stands on one spot and only
  spreads above, such as a tree, a lamp or a sign, gets the footprint of its
  foot. Where standing art is cut at floors, a floor over some tiles of a
  footprint ends the art above those only, and a floor beside the foot of a
  tree leaves all of it whole.

  Art that is `underfoot`, such as a bed, sorts one diagonal further back
  wherever there is a tile of its footprint behind, so whoever stands on its
  rear tile covers it. This fits things of 1 × 2 or 2 × 1 tiles on level ground:
  one of 2 × 2 still covers whoever stands on its rear tile. Whoever stands
  behind it, right beside its front tile, may show over its edge. Larger floors
  are ground, one tile each: cut a picture over several tiles into one-tile
  pictures.

  Strips cost more of the scene's budgets than one picture does, wherever they
  lie. The upper part of each strip is an upright rectangle and is charged once;
  the part that follows the ground in front, and all of turned art and of art
  close to a floor that cuts it, is charged a box for each triangle. A house of
  5 × 4 tiles with a picture of 220 × 260 pixels is charged 1.6 to 1.8 times the
  samples of the uncut picture from a zoom of 1 on, art of 96 × 100 pixels on 2
  × 2 tiles 1.9 to 2.3 times. Flatter art costs more, as less of it is above the
  ground in front: a table of 96 × 60 pixels 3 times, one of 96 × 30 5 times.
  Turned art costs up to 7 times, and all of it more below a zoom of 1. That
  house counts as 44 quads and art on 2 × 2 tiles as 20, below a zoom of 1 as up
  to 68 and 33, and twice that if drawn twice. Unevenly shaded faces, and in light
  art that is turned but not by quarters, count for two triangles in each strip:
  a picture of 48 × 144 pixels on 1 × 3 tiles counts as 14 quads upright, 24 at 90
  degrees and 46 at 45, at a zoom of 1. With the default limits a world
  of 100 × 100 tiles holds some 2,400 such houses at zoom 1 and 570 at zoom 2.

  Flat ground therefore no longer cuts standing art where its foot meets the
  next diagonal, and the art draws once, so translucent and glowing tall art
  looks right there. Heights, cliffs and ramps that rise above an object's
  base in front of it still hide it as before. Other pairs keep their 0.8
  relative order, with three exceptions: ground of one diagonal can split
  between parts 1 and 3; isometric ground now draws before the standing art
  of its own diagonal whatever their ranks; and a double-draw repeat now
  draws after the part-1 ground two diagonals ahead, where 0.8 drew it
  before all of that diagonal. The order does not depend on the camera
  centre or the clock.

  Within a level, only double drawing changes. Top-down scenes draw level by
  level. Isometric scenes walk all levels together: within a slot each level
  draws its three parts, lowest level first. Upper ground therefore covers
  lower art and ground on the diagonals behind it, and art in front of a house
  covers its upper floor. Art on the tile under an upper floor draws after
  that floor, so the part of it taller than its storey shows above the floor;
  the two floor tiles in front still trim that part's lower corners. A wall
  shape exactly one storey high shows its top there, and a picture of one its
  upper face. `cut_at_floors`, below, ends such art at the floor. Double-drawn isometric art draws once
  if the view has any level above its own, even an empty one, since the repeat
  would cover that level's floors.

  The surfaces of a level share its part of the slot. What stands there draws
  surface by surface, and ground of any surface goes first unless it rises above
  the base of somebody it can reach, as within one surface; it then draws right
  after the art of the highest surface it does so for. On one tile, what lies
  under ground that draws first draws first too, so nobody makes what a deck
  covers show over it. A deck therefore covers whoever stands under it, but
  nobody on a bank as high as its start, and a hill that rises in front of a
  deck covers who is on it. With the `mean` or `min` rule, a bank within the
  threshold of the water beside it bends down there, and the deck covers a
  little of who stands on that corner; bridges want `max`, which keeps banks
  level. As with storeys, the part of somebody's art that is taller than the gap
  to the deck right above them shows over it, unless `cut_at_floors` ends it
  there. Double-drawn isometric art draws
  once if a higher surface of its level lies anywhere.

  With `linked_corners`, isometric standing art without faces stands on the
  drawn ground at the front corner of its footprint, not at its tile's own
  height, so its feet neither sink into a slope nor hang over it. Ground then
  counts as rising above it by the corner nearest to its feet instead of by its
  highest. The next tile of a slope is floor, which never cuts who stands
  before it, and the next tile past a cliff's edge still hides their feet. A
  `z` below 0 lowers the picture but not that comparison. The contact shadow of
  a footprint above 1×1 lies level at the height the art stands at.

  With `cut_at_floors`, off by default, nothing standing in an isometric view
  reaches through the floor above its own tile. A floor is ground or `overhead`
  art of a higher level, or of a higher surface of the same level, whose tile
  lies above the art's foot; of several, the lowest that is drawn counts. One
  that the cutaway opens, the fog hides or that is fainter than half does not.
  Art ends along the edge the floor turns to the viewer, as bent as the floor
  is drawn there: from the front corner up along both sides of the footprint.
  Footprints of several tiles are cut half a tile's width at a time, each by
  the floor over the front tile there, so a tree half under a roof keeps its
  other half. Art wider than its footprint goes on as if the outer floor did.
  Floors beside the art's tiles do not cut it, but those in front of its rear
  tiles cover it there, as each strip of large art has its own place (Large
  art).
  The cut applies to faces, turned and scaled art, halos, contact shadows and
  the copies that show through alike, and cut art cannot be picked there.
  Where heights take no pixels (a scale of 0), level floors cut nothing.
  Light, texture and shade stay where they were. The foot of an object with
  faces, and the height of overhead art with faces, is their lowest corner.

  Art belongs to the tile it stands on, also where it passes in front of a
  floor's edge: split a wall that goes on past a floor over its own tile by
  storey, each part on its own level. Faces beyond the footprint are cut in the
  same steps as wide pictures, so make a long wall one object a tile.

  A floor's art may end in steps short of its edge. The last pixel of the cut
  art on either side of the edge (an art pixel, at least one on screen)
  therefore draws right before the floor, which covers it wherever it has art.
  That leaves neither a gap nor a rim, but a floor with holes at its edge shows
  that pixel there, and so does, faintly, one with an `alpha` from 0.5 to below
  1. The last pixels under one floor follow each other as their objects do.
  Where one tile of a deck is overhead art and those beside it are ground of the
  same level, art under it that is wider than its tile shows a thin line on that
  ground, on both sides of the overhead tile.

  Pieces count against the scene's quads, as many as the art may take in view and
  some to spare: a wall picture under a floor draws about 6 and counts 13, and an
  unevenly shaded wall face, which is cut as two triangles, counts 22. The
  spare ones are there so that moving the camera alone does not make a world that
  was accepted fail. How much is counted does not depend on where the camera is.
  Below a zoom of 1 more is counted for the same objects: up to about a third for
  a whole town with its ground, and up to twice as much for single art. A world
  close to the limit can thus fail when zoomed out. With the default limits, a
  town of evenly shaded houses of 9 × 7 tiles, with tiles of 48 × 24 and only what
  a screen shows of it, fits as far as this:

  | Screen | Zoom | Fits | Refused |
  |---|---|---|---|
  | 1920 × 1080 | 1 | 3 storeys of pictures or of walls of two faces, 2 storeys of three faces | 3 storeys of three faces |
  | 2560 × 1440 | 1 | 3 storeys of pictures, 2 storeys of two faces | 3 storeys of two faces, 2 storeys of three faces |
  | 3840 × 2160 | 1 | 1 storey of pictures or of one face | 1 storey of two faces, 2 storeys |
  | 3840 × 2160 | 2 | 2 storeys of pictures or of two faces | 3 storeys of pictures or of two faces, 2 storeys of three faces |

  All of these fit without the option. An object may fall into at most 14,336
  pieces. The floors of a view that uses this, with the front sides of what
  stands in it, may cover at most 262,144 tiles, and the floors over each cut
  object may not add up to more than the scene's quad limit. Views without the
  option, or with nothing on a higher level or surface, do no extra work.

  Seen from above, whatever lies under a higher surface draws right before the
  ground of the lowest one above it, and each surface's ground draws whole;
  everything else on the level follows row by row. A surface that only passes
  beside somebody covers them only if a lower one lies above them, and ground
  never covers anybody on it. People under different surfaces draw surface by
  surface, the lowest first and those in the open last, whatever their rows, so
  one behind can cover a part of one in front.

  Isometric ground here means ground-anchored art, whatever its layer rank;
  `ground_layer_ranks` still applies only to top-down. Some art still reaches
  ground two or more diagonals ahead, which draws after it and cuts it as
  before: art that hangs below its foot (a downward offset, or a pivot above
  its bottom edge), a glow halo, whose padding extends below the foot, and
  rotated art, whose corners can swing below it. Ground art taller than its diamond can likewise overlap
  art behind it.

  Double-drawn objects repeat after the standing art of the next diagonal
  (isometric) or after the next row (top-down) so tall art is not cut by
  later neighbours; the repeat is not pickable. Double draw is
  for opaque art: the repeat composites over the first copy, so it is
  rejected together with alpha below 1 or a glow, and translucent texels
  inside double-drawn art still composite twice by design. Since 0.9 it is
  rarely needed in isometric views: it only lets tall art draw over raised
  ground or standing art on the next diagonal.

  Semantic, depth and coverage planes are written in this painter order, so a
  click where tall art used to be cut by flat ground now picks the art.
- **Effects.** Offset, scale, rotation, alpha, tint, greyscale, a pulsing glow,
  and clocked animation frames are compiled into the quad fields.
- **Particle effects.** Fire, smoke and the like are worked out from their data
  and the clock, and find their places in the painter order without changing
  it. See [particle effects](EFFECTS.md#in-a-world).
- **Animation.** Each frame is a texture, or one rectangle of it (a sprite
  sheet or atlas frame) that becomes the quad's texture frame, with its own
  duration. A frame is art of its rectangle's size wherever the compiler uses
  a frame's size: anchoring and projection, scale, the glow radius limit,
  span and raster-sample checks and, through the quad's frame, picking
  coverage. Frame i shows from the sum of the durations before it for its own
  duration. `Loop` shows the frame at (clock + phase) mod the total;
  `PingPong` runs forward through every frame and back through the inner
  ones, so no end frame shows twice in a row; `Once` ignores the phase, runs
  from clock 0 and holds the last frame. An animation whose frames all last
  0 ms shows its first frame. Times are widened to 128 bits before the
  modulus, so any 64-bit clock keeps its place, and frame choice is pure
  integer arithmetic, so every backend shows the same frame at the same clock.
  Per object, the compiler writes the running sums of the durations into one
  buffer reused for every object, then binary-searches it: O(n) for n frames,
  which validating them already costs, and O(log n) for the choice, with no
  allocation per object or frame. Uniform loops of whole textures compile to
  exactly the scenes 0.9 produced. `Animation::frame_index_at`,
  `next_change_after`, `period_millis` and `validate` expose the same choice
  and checks to consumers. See
  [world-view files](WORLD-VIEW.md#animation) for a worked example.
- **Pivots.** Standing art has its bottom centre at the front of its footprint,
  whatever a frame's size. A frame's `pivot`, in the frame's own pixels from its
  top left corner, names another point to lie there, so frames of different
  widths or trimmed ones hold still. It scales with the object and moves the
  picture and what comes with it: glow, picking, culling and the copy that shows
  through. Contact and cast shadows and the order key stay, and so does the
  light in the world, which the picture takes where it then lies. Rotation turns
  the placed picture about its own centre. Isometric ground takes a pivot too,
  which lies on the front corner of its tile and places art narrower than the
  tile, flat or bent; what the art covers is still ordered by its tile.
- **Pixel grid.** Flat ground (top-down tiles and flat isometric tiles)
  snaps each of its four edges to whole pixels on its own. Neighbouring
  ground computes a shared world edge from the same value, so tiles that meet
  in the world meet at the same pixel edge at every zoom, view size and camera
  centre: tiled ground leaves no gap or overlap between quads, and a quad
  covers exactly the pixels whose centres lie inside its art. Its texture
  coordinates keep every texel where the unsnapped art puts it, so one world
  point samples the same texel of whichever tile draws it, and isometric
  diamonds interlock along their diagonals at fractional zoom as they do at
  zoom 1. A texture-coordinate margin of 1/65,536 keeps every sampled centre
  inside the art on every backend; a pixel centre on the boundary between
  neighbouring art, to within that margin, is drawn by both and painter order
  picks the one that shows. Art under one pixel across uses its sole covered
  centre's texture coordinate at both edges, preserving that centre's texel
  while keeping the coordinates bounded. At whole-number zooms ground art first
  moves by at most half a pixel onto the grid, rounding halves up, so pixel centres sample
  texel centres and every backend picks the same texels, as before. All ground
  whose edges lie whole art pixels apart at one height moves by the same
  amount, so where an edge falls within floating-point error of half a pixel
  the whole set rounds one way; before, neighbours there could round apart
  and leave a seam, so such views can differ from earlier output by whole
  quads moving one pixel. At other
  zooms all ground moves 1/128 px up and left instead, so where the unsnapped
  art puts a pixel centre exactly on a texel boundary, as cameras on tile
  corners do at zooms such as 0.5, 0.75, 1.25 and 1.5, the centre takes the
  later texel across the whole tile, as nearest sampling does. Such ties can
  still split a tile between the two texels when the camera sits exactly
  1/128 px off a round position, and in art more than 512 px across on
  screen, whatever its texture size: 128 px tiles pass that above zoom 4, and
  1,024 px tiles above zoom 0.5. The margin scales with the art's on-screen
  size S along each axis. At the left and top it pushes the same way as the
  offset. Past the middle it pushes against it, and from (S + 512) / 2 to S, in
  the right and lower part of the art, it outweighs it, so tied centres there
  take the earlier texel. Standing art snaps its top-left corner the same way
  and keeps its exact scaled size, so a sprite never gains or loses a pixel of
  width as it or the camera moves. Both snap positions rounded to 1/1,024 px, so
  an edge exactly between two pixels, such as that of a figure the camera
  follows in a window of odd size, does not flicker with the rounding noise of
  each frame. Where a texel is not a whole number of pixels wide, snapping each
  frame's corner would shift frames of other sizes against each other by a
  pixel, so art with pivots snaps the point its pivots name instead, less the
  same 1/128 px as ground. Their edges are still rounded to 1/256 px one by one,
  so at a zoom with many decimals frames of other sizes may differ in one row or
  column. Bent ground keeps its unsnapped mesh and overlap. Quads entirely
  outside the viewport are culled.
- **What content provides.** Geometry closes every seam between flat ground
  quads and keeps texels consistent between tiles, but whether art covers the
  boundary between its own texels and a neighbour's is the art's job. Flat
  ground that tiles exactly at zoom 1 with nearest sampling, such as opaque 2:1
  diamonds one pixel shorter than the tile, leaves no gap at fractional zooms
  either (the tests sweep 0.25× to 3× in steps of 0.01). Bent ground meets bent
  ground without gaps too, but where flat ground meets bent ground such art can
  still leave small specks at fractional zooms. A bent tile stretches its art
  over its whole cell, so its stepped edges no longer interlock with those of a
  flat neighbour. With the default mean corner rule and ramps of at most 2 px
  per tile (the height step times pixels per unit, in zoom-1 pixels), whole
  zooms stay clean; steeper ramps, or max or min corners, can leave specks at
  whole zooms too.
  Diamond art with soft or translucent edges, art that does not tile exactly,
  and linearly sampled art, whose edge texels blend with the transparent
  texels beside them, need about a texel of opaque bleed past the diamond's
  edge to stay closed. So does standing art meant to abut its neighbours, such
  as walls built from segments.
- **Validation.** Every quad the objects and their double-draw repeats will
  emit (16 for a bent or unevenly shaded isometric tile and 4 more where the edge
  of its ground picture runs through it, 2 for a level or evenly sloping one there, 1
  for each repeat of such a picture under a top-down footprint, 2 for a glowing
  object, 1 more for a contact shadow, up to 65 for a cliff face, 1 for each of an
  object's faces, at most 1,024, the most pieces that the strips of large art and
  cuts under floors may take, and all of an
  object's once more if it shows through or has a hidden line) is counted
  against the scene's quad budget before anything is ordered or culled,
  animations list at most 1,024 frames each and twice that budget together,
  naming at most 4,096 distinct textures across every frame (a sheet counts
  once however many of its rectangles are frames), height fields
  hold at most 4,194,304 cells, and raster samples are charged for every
  object's costliest frame as if it were in view (its box widened a pixel and
  capped at the viewport, doubled when skewed). Every object and every
  animation frame is validated before culling or frame selection, so a view's
  validity never depends on the camera's place or the clock: semantic IDs are nonzero and
  unique, frames carry full resource identities within the scene's dimension
  limit, frame rectangles are nonempty and inside their texture, frame
  durations sum to at most 2³² − 1 ms with no 0 ms frame in a multi-frame
  animation that moves, every quad an object produces (after scale, rotation,
  glow padding and terrain bending) spans at most that limit less one pixel,
  a glow radius stays within every frame, and a pivot lies at most 16,384 px
  from its frame's corner. Top-down ground and objects with faces take no pivot.
  Ground objects reject the offset, `z`,
  scale, rotation and glow they cannot apply, isometric ground covers one
  tile, and no ground footprint covers a tile the height field marks as having
  none.

Lighting and weather are not part of this version.

## Cost and memory

CPU work is O(pixels + quads), making the quads' records is O(quads), and GPU
readback is O(pixels). A completed frame owns 11 bytes per pixel across RGBA,
semantic, depth, and coverage planes. The GPU path additionally owns a color
target, private depth/stencil target, at most 255 bytes of readback row padding
per row, and three textures for quads' records. A frame sends 256 bytes per quad, with
128 more for a quad with relief, in whole rows of 32 KiB; each of the three has room
for that, rounded up to a power of two of rows.
Checked arithmetic precedes every size-derived allocation. Offscreen
targets/readback buffers are reused until resize; immutable textures are reused
by ID/revision/digest with a hard 4,096-entry cache. A scene's missing textures
are decoded before the cache changes; cached and staged textures share the
256 MiB CPU budget, and textures the scene does not use are evicted before a
decode or admission would exceed it or the entry bound, and a texture that still
does not fit is refused before it is decoded, so the cache never holds more than
one bounded working set. Scene validation and every renderer, the CPU reference
included, reject a scene naming more than 4,096 distinct textures before loading
any. Retained texture pixels and each scene's distinct texture working set are
also capped at 256 MiB, and prepared quads share decoded immutable pixels
instead of cloning them. For a solid world the CPU reference makes copies of
pictures with all smaller sizes, which do not count towards that: at most four of a
texture for its models, and one of each different frame of its sprites. The scene
allows those frames 256 MiB together, before their smaller sizes. The GPU renderer keeps
the same copies as textures, with the models and the sheets of its frames. It frees what a
frame did not need, the oldest first, while all of it is over 256 MiB or 4,096 entries,
so what the scene itself needs always stays. A solid world also takes a texture of 32 MiB
for posed points from the first one on, and a depth buffer of 4 bytes a pixel, which goes
with the next painted scene. Reading a frame back takes 16 bytes a pixel more, twice.
Consecutive quads with the same sampling, all with a relief map or all without, and, in
a scene with copies, the same effect on the marks share a draw call if their pictures lie in
the same texture, as nearly all do: see [Pictures on the card](#pictures-on-the-card).

The records of a scene's quads are in a texture, which the vertex shaders read by
the number of the vertex (`records.rs`). There are no vertex buffers for quads: on
WebGL2, wgpu sets every vertex attribute anew whenever the pipeline changes, with
five calls for each, and Firefox pays for a call twice, in the page and in the
process that draws. The texture is 2,048 texels wide, holds 128 quads a row, and
grows to the next power of two of rows, up to the device's largest texture; scenes
with more are rejected before anything is loaded. Three such textures take turns, so
that none is written while the graphics card may still read it. They are reused
until a scene needs a larger one. Bind groups go from what stays longest to what
changes most, as wgpu binds a group again after any before it changes: first the
records, the light and what lies on surfaces for the whole frame, then the texture with
the pictures. Particles between quads have the same groups, and what is bound stays.
All pipelines for quads share both groups, though most read only a part of them, so
that none binds them again.

A light field goes into one texture that stays from scene to scene. It has room
for two more squares of 4 × 4 tiles along each side than the field that it was
made for, and for a quarter more levels, unless that comes to more than the
largest field, 32 MiB. Every square of the world has a fixed place there, which
begins again at the first after the last (`light.rs`). The renderer keeps what
it wrote to each place, shared with the fields, and writes only squares that
another one takes the place of, neighbours together. A field that does not fit,
or for which a new texture would be less than a quarter as large, gets a new one.

### Pictures on the card

A quad needs a draw call of its own when its picture lies in another texture than the
one before. So all art, the relief maps and the art of particles lie side by side on the
layers of one texture, a *block* (`pictures.rs`, `pictures.wgsl`). A record says on which
layer its frame is. The solid world keeps the textures of its models, which it reads with
smaller sizes of them.

- **Blocks.** The first has 8 MiB. Once all pictures take more than that or find no room
  there, a block of 128 MiB takes its place at once. What the scene needs is sent again,
  from memory, and the small one goes. A second of 128 MiB comes when that is full, also of
  pictures that no scene needs any more. Blocks then stay as long as the renderer does.
- **One texture for each draw call.** A shader never chooses among several. Without a
  graphics card, each texture that a pixel might come from costs time, whether it is used
  or not: with a choice of five, a street took a fifth longer. So a draw call ends between
  quads whose pictures lie in different blocks.
- **Nothing is copied.** No block grows, and no picture moves on the card. On WebGL2 the
  first copy from a texture takes about 6 ms for each 16 MiB of it, so that a texture that
  grows would stop a game for up to a tenth of a second.
- **Places.** A layer is divided into shelves. A picture goes on the lowest shelf that is
  high enough and at most twice as high, or takes a new one. With a usual mix of sizes
  more than three quarters of the texels are in use. Pictures a little wider and higher
  than half a layer waste the most: of 1,100 × 1,100 texels, one fits on each.
- **When they are full.** The cache forgets what the scene does not need when it would
  hold more than its 256 MiB or 4,096 textures, and otherwise only once, when the large
  block takes the place of the small one. So scenes that take turns are sent once. What
  goes leaves gaps, which the next pictures fill.
- **Textures of their own.** A picture that finds no room in either, or is wider or higher
  than 2,048 texels, gets one, until the cache forgets it. So does one above 1,024 texels
  while the small block lasts, such as a backdrop. wgpu makes no array with one layer on
  WebGL2, so such a picture is folded: it goes on at the top of the next layer after an
  eighth to a sixteenth of its rows. That way it mostly takes at most an eighth more than
  its texels, and in rare sizes a fifth, where a second layer as high as the picture would
  take as much again. On WebGL2 each draw call with such a picture takes about 17 calls
  where 7 would do, as the relief map and the rows are in the same bind group and are bound
  again with it.
- **No memory.** A card may have no room for a block. A browser that then keeps the WebGL2
  context says so when asked, right after the block is made: there are no more blocks, and
  pictures get textures of their own. Chrome ends the context or the WebGPU device instead,
  and that frame or the next call fails with `device-lost`. So in a browser, after a loss or
  an error of memory within 120 frames of a new block, renderers made from then on have no
  blocks, until the page is loaded again: the next one draws everything. If the loss had
  another reason, such as Chrome ending the oldest of more than 16 contexts, they draw the
  same, with a draw call for each change of picture. The mark is on the page's global object,
  so both bundles read it, and a worker has its own. Natively missing memory is an error, and
  the renderer has to be made anew.
- **What counts.** The 256 MiB count texels, as in the CPU reference. What is empty in a
  block does not count. So one picture of 1,280 × 720 texels takes 4 MiB on the card, but
  three take 128 MiB. The worst are 52 pictures of 1,100 × 1,100: 16 lie in the blocks and
  the others in textures of their own, which is 430 MiB for 240 MiB of texels.

WebGL2 allows a pipeline 16 textures. Those for quads bind 7, with cover and relief
maps too, so nine are free:

| Group | Textures |
|---|---|
| Frame | the records, the light, the land and the pattern of cover |
| Pictures | the art, the relief maps, the rows of cover |

### Cover on the card

What lies on surfaces ([SCENE.md](SCENE.md#cover)) is drawn by two pipelines of its own,
one for art with a relief map and one for art without (`cover.wgsl`, `cover.rs`). The
common shader knows nothing of it, so scenes without cover cost what they did, on
machines without a graphics card too.

- **When they are made.** As soon as a scene has a `cover`, even if nothing lies yet,
  and not when the first of it falls. Give the scene its land while it loads. Those for
  relief follow with the first scene that has cover and a quad with relief.
- **While all amounts are 0** the scene draws with the common pipelines, in the same
  draw calls. It costs one look at the 8 amounts, so land can stay all year.
- **Draw calls.** Neighbours share one as ever. If something can lie on
  any of them, the whole call uses the pipelines for cover, so that a wall and its top
  need no two. A quad without a kind leaves the added work out there. A call without
  any that stands between two such calls uses them as well: to change the pipeline
  there and back costs a processor more than the longer shader costs the card. Quads
  that these pipelines cannot draw, which are glows, spots, water and lines, end the
  call.
- **What is bound.** The land, the pattern and the numbers are in the frame's group. A
  frame in which nothing lies binds the smallest there are in their place. The rows are
  beside the pictures.
- **What is sent.** The quads carry their cover in bytes of their records that are 0
  without. The land is a whole-number texture of 16 bytes a tile with a layer for each
  of its own. As with light, it stays from scene to scene, every square of 4 × 4 tiles of
  the world has a fixed place there, and only squares are sent that are not those of the
  last land (`land.rs`). The pattern, 128 KiB, is sent once. The
  amounts are 16 bytes, and all that is sent while more falls; the view of the pattern
  is another 16 when the corner moves, where the land begins in its texture is 16 when
  that moves, and the 15 kinds are 240. Nothing is sent at rest.
- **Rows.** The numbers for roofs are worked out once a frame of a texture, a byte for
  each texel, and lie side by side in a block of 16 MiB of their own, which is made for the
  first of them. When that is full, one of 32 MiB follows. The rows count towards the
  256 MiB where the CPU reference counts them, even while nothing lies.
- **Reads.** A covered pixel reads three texels more than one that is lit, which reads
  nine: one of the land and two of the pattern. A roof reads one more for its rows, and
  a pixel that nothing reaches, such as one under a roof, only the land's.
- **What is kept.** The land stays on the card until a scene without cover is drawn.

Particles take 32 bytes each in a buffer of their own, and a draw call for each
run. Their shader, pipeline and buffer are made when a scene first has some; a
scene without any does no extra work. Runs split the batches of the quads around
them.

The following historical fill-cost measurements describe the 0.3 sampling
implementation, before staged RGBA8 sampling and physical-coordinate UVs.
Current performance evidence must be measured for the new implementation.

Fill cost is measured with the `fill_rate` example of `tilewright-render-wgpu`
(32 translucent 1,024 × 1,024 layers, or 7 glow layers, readback included;
median of three interleaved runs of the release build, Rust 1.97.1). All three
devices ran on one Ryzen 9 9950X3D host under Linux 7.0, each selected with
`VK_DRIVER_FILES`, through wgpu 30.0.1's Vulkan backend with the renderer's
downlevel limits (2D textures up to 8,192 px):

| Column | Adapter | Driver | Vulkan | Adapter limits |
| --- | --- | --- | --- | --- |
| lavapipe | llvmpipe (LLVM 21.1.8, 256 bits), CPU | Mesa 26.0.8 | 1.4.335 | 16,384 px textures, 2 GiB buffers |
| RADV | AMD Ryzen 9 9950X3D iGPU (RAPHAEL_MENDOCINO), integrated | Mesa 26.0.8 | 1.4.335 | 16,384 px textures, 2 GiB buffers |
| RTX 3090 | NVIDIA GeForce RTX 3090, discrete | NVIDIA 595.91.07 | 1.4.329 | 32,768 px textures, 4 GiB buffers |

`tilewright-render probe` prints the adapter, driver, backend and limits for
another machine.

| Mode | lavapipe | RADV | RTX 3090 |
| --- | --- | --- | --- |
| whole texture, nearest | 11.0 → 10.9 ms | 7.1 → 7.0 ms | 1.8 → 1.4 ms |
| whole texture, linear | 12.6 → 11.9 ms | 6.0 → 5.9 ms | 1.4 → 1.3 ms |
| whole texture, glow | 13.9 → 13.3 ms | 12.6 → 13.7 ms | 1.4 → 1.4 ms |
| frame, nearest | 13.0 ms | 8.5 ms | 1.4 ms |
| frame, linear | 16.0 ms | 8.8 ms | 1.5 ms |
| frame, glow | 29.1 ms | 21.1 ms | 1.6 ms |

Arrows run from version 0.2 to 0.3. The budget is: whole-texture quads stay
within 10% of 0.2 apart from run-to-run noise, and a frame smaller than its
texture costs at most 1.7× a whole-texture quad, except glow halos on
lavapipe, a software rasteriser, at up to 2.2×. The integrated GPU's frame
rows are medians of six runs.

No public dependency or type points to a client, editor, protocol, server, or
game implementation. `tools/check-architecture.sh` validates exact direct
crate edges from Cargo metadata and rejects forbidden sibling sources.

## Compatibility and cross-repository checklist

All ten crates are one compatibility set: they share one SemVer version and
are packaged/released from one tag. Consumers pin the same exact version of
every renderer crate. `SceneBundle::version` is the serialized logical-scene
contract (version 17; see [scene contract](SCENE.md)); the embedded shader ships
in the matching `render-wgpu` crate.

- A scene field, identity, ordering, semantic mask, or serialized bundle change
  requires renderer, protocol producer, client adapter, editor adapter, and
  corpus review.
- A resource envelope/digest/revision change requires renderer, world toolkit,
  content packaging, client/editor providers, and corpus/provenance review.
- A shader/material/sampling/depth change requires renderer and visual corpus
  review; exact masks must not change silently.
- A world-compiler change to projection, stretching, ordering, or effects
  requires world toolkit, client and editor adapter, and corpus review.
- SDL/window/lifecycle changes require client and editor platform-shell review.
- UI/text contracts require renderer, client UI, editor UI, font asset license,
  and corpus review.
- Pure consumer session/document adaptation remains in that consumer repository
  and must not add a reverse renderer dependency.
