# Model files

A model file, `tilewright.model/1`, holds one model with real depth: a body with
its movements, a piece of gear, or a still thing such as a chest or a tree. It
is small and binary, and its numbers go to a graphics card as they are.

**The format is a draft.** `tilewright.model/1` stays a draft until the first
release in which a page can show models. Until then it can change without a new
number. Keep the art a file was made from, and make the file again after an
update.

The reader is in `tilewright-render-resources`. This page says everything a
reader in another language needs.

## Contents

- [Three kinds](#three-kinds)
- [Space and size](#space-and-size)
- [The file](#the-file)
- [Surfaces](#surfaces)
- [Levels of detail](#levels-of-detail)
- [Movements and poses](#movements-and-poses)
- [Named points and boxes](#named-points-and-boxes)
- [Blocks](#blocks)
- [Children and teens](#children-and-teens)
- [What a reader checks](#what-a-reader-checks)
- [Limits](#limits)
- [On a graphics card](#on-a-graphics-card)
- [Making a file](#making-a-file)
- [What does not fit](#what-does-not-fit)

## Three kinds

| Kind | | Holds |
| --- | --- | --- |
| 0 | Still | Shapes only |
| 1 | Body | Bones and movements, and shapes if it has any of its own |
| 2 | Piece | Shapes that hang on the bones of a body. No bones and no movements of its own |

A piece is drawn in the pose of the body that wears it. So any mix of pieces
works, and each loads only when it is seen.

**Which piece fits.** A piece says for how many bones it was made, and holds the
checksum of those bones. A body says how many of its bones a piece has to know at
least: its *least number*, which is all of them unless byte 31 of its header says
less. A piece for `n` bones fits a body if all of this is true:

- `n` is not below the body's least number and not above its number of bones.
- The checksum in the piece is the SHA-256 of the body's first `n` [bones](#bones).
- Both have the same [age group](#children-and-teens).

Otherwise the piece is refused with `wrong-skeleton`. Compare all three: a piece alone
does not show whether its number of bones is right, and with a wrong one its points could
hang on bones that the body does not have.

So a change of a single resting place makes all pieces of that body unfit until they
are made again, on purpose. That a piece fits says that the bones agree, not that a
coat is wide enough for a belly.

**One bone more.** A body can get a new bone, such as a jaw, without a new version of its
gear. The bone comes after all others, and the least number stays what it was. That is right
only as long as old gear looks right without the new bone: if a new thumb takes over a part
of the hand, an old glove would stay behind, and the least number has to be raised. No
reader can see that. It is up to whoever makes the body.

Things that move by themselves, such as a door or an animal, are bodies too.

## Space and size

- **Axes.** x points east, y up and z south. These are right-handed, as in glTF.
  On a map whose rows run south, x is the tile's x, z the tile's y, and y the
  height.
- **North.** At turn 0 a model looks north, towards negative z. East is at its
  right hand.
- **Origin.** The middle of its foot, on the ground. A thing that flies has it
  where it is to be turned, such as the middle of an arrow.
- **Unit.** One side of a tile, in all three directions.

A model therefore grows with the tiles of a world and is never squeezed. To get
height units, multiply y by the number of height units that are as long as a tile
side. A larger or smaller copy is up to whoever places the model. The file has no
scale for it.

**Places are whole numbers.** The file's `grid` says how fine they are: a place
in tile sides is the number divided by 2 to the power of `grid`. Bodies and pieces
always have `grid` 12, so 4,096 steps for a tile side and a reach of 8 tile sides
either way. Still things may be coarser and larger:

| `grid` | Steps for a tile side | Reach either way, in tile sides |
| --- | --- | --- |
| 12 | 4,096 | 8 |
| 11 | 2,048 | 16 |
| 10 | 1,024 | 32 |
| 9 | 512 | 64 |
| 8 | 256 | 128 |

## The file

All numbers are little-endian. `u8`, `u16` and `u32` are whole numbers from 0 up,
`i8` and `i16` can be negative (two's complement). The file is a header of 64
bytes and then these parts, in this order and with nothing between them:

| Part | Bytes | In kind |
| --- | --- | --- |
| [Credits](#credits) | the three lengths added, then padding | all |
| [Bones](#bones) | 48 × bones | 1 |
| [Movements](#movements) | 48 × movements | 1 |
| [Named points](#named-points) | 56 × named points | all |
| [Surfaces](#surface-records) | 52 × surfaces | all |
| [Levels](#level-records) | 4 × levels × (1 + surfaces) | all |
| [Poses](#pose-records) | 16 × poses × bones | 1 |
| [Points](#point-records) | 16 × points | all |
| [Weights](#weight-records) | 8 × points | 1 and 2 |
| [Corners](#corners) | 2 × corners, then padding | all |
| [Named blocks](#blocks) | what is left of the file | all |

Padding is up to 3 bytes, all 0, to the next multiple of 4. So every part begins
at a multiple of 4. The counts in the header alone give the place of each part and the end
of the corners. A file can end there. If it is longer, named blocks follow.

### Header

| Offset | Type | |
| --- | --- | --- |
| 0 | 4 bytes | `TWMD` (54 57 4D 44) |
| 4 | u16 | Version: 1 |
| 6 | u8 | Kind: 0, 1 or 2 |
| 7 | u8 | `grid` |
| 8 | u32 | Length of the whole file in bytes |
| 12 | u32 | Points |
| 16 | u32 | Corners: three for each triangle |
| 20 | u16 | Poses, of all movements together |
| 22 | u8 | Levels of detail |
| 23 | u8 | Surfaces |
| 24 | u8 | Bones: of its own for a body, of the skeleton it fits for a piece |
| 25 | u8 | Movements |
| 26 | u8 | Named points |
| 27 | u8 | Bytes of the licence |
| 28 | u8 | Bytes of the author |
| 29 | u8 | Bytes of the source |
| 30 | u8 | [Age group](#children-and-teens): 0 for an adult and for what is no person, 1 for a teen, 2 for a child. 0 for a still thing |
| 31 | u8 | For a body, how many of its bones [a piece has to know](#three-kinds), at most all; 0 for all. 0 for a still thing and a piece |
| 32 | 32 bytes | Checksum of the skeleton: the body's own, or the one a piece was made for; all 0 for a still thing |

What the counts may be:

| | Still | Body | Piece |
| --- | --- | --- | --- |
| `grid` | 8 to 12 | 12 | 12 |
| Bones | 0 | 1 or more | 1 or more |
| Movements, poses | 0 | 1 or more | 0 |
| Levels | 1 or more | 0 or more | 1 or more |
| Points, corners, surfaces | 1 or more | 1 or more, or all 0 without a level | 1 or more |

How large a count may be is under [Limits](#limits).

### Names

A name takes 40 bytes: 1 to 40 of `a` to `z`, `0` to `9`, `_`, `.` and `-`, then
zeros. It does not begin with `.` or `-`. These are the letters of the identifiers in
world files, and every name of a [figure](FIGURES.md#figure-files) is allowed too,
also one that begins with `_`. Only the length is that of figures. No two bones have
the same name, no two movements and no two named points.

### Credits

Licence, author and source, one right after the other, in UTF-8 and without
control characters (below U+0020, and U+007F). None is empty. The licence is an
SPDX expression, such as `CC-BY-4.0`. A reader does not check that, but shows all
three.

### Bones

| Offset | Type | |
| --- | --- | --- |
| 0 | 40 bytes | Name |
| 40 | 3 × i16 | Where its joint is at rest: x, y, z |
| 46 | u8 | The bone it hangs on, its parent, plus 1; 0 if it hangs on none or the file does not say |
| 47 | u8 | 1 for a fine bone, plus 2 for a bone of the upper body, plus 4 for a cloth bone |

A bone's number is its place in the part, from 0. **A parent comes before its bones**, so one
walk from the first bone to the last meets every parent first.

The SHA-256 of this part, all bones together, is the checksum in the header. For it the
last two bytes of each bone count as 0. So a file may say later what hangs on what, and its
pieces still fit.

To draw a stored pose nobody needs parents, because a [pose](#movements-and-poses) says for
each bone where it is in the model. They are for programs that make or change poses. The
resting place also tells skeletons apart: a dwarf's bones have the names of a man's, but not
their places.

- **Fine** bones are those that no cloth follows: fingers, a jaw, things held in a hand.
- **Upper body** is what may play another movement than the legs, so usually the spine and
  all that hangs on it.
- **Cloth** bones hang and swing by themselves: a skirt, long hair, a tail.
  [`CLTH`](#clth-what-hangs-and-swings) says how.

### Movements

| Offset | Type | |
| --- | --- | --- |
| 0 | 40 bytes | Name, such as `walk` |
| 40 | u16 | How long it takes, in milliseconds: 1 to 60,000 |
| 42 | u16 | Its poses, 1 or more |
| 44 | u16 | Its stride: how far the model goes in one round, in 256ths of a tile side; 0 if it stays on the spot |
| 46 | u8 | 0 if it begins again at its end, 1 if it stops at its last pose |
| 47 | u8 | 0 |

The poses of the first movement come first, then those of the second, and so on.
Together they are the poses of the header.

### Named points

| Offset | Type | |
| --- | --- | --- |
| 0 | 40 bytes | Name, such as `head`, `hand` or `tip` |
| 40 | 3 × i16 | x, y, z, with the model at rest |
| 46 | u8 | The bone it hangs on; 0 for a still thing |
| 47 | u8 | 1 if what hangs here is mirrored |
| 48 | 4 × i16 | Its direction, with the model at rest: a turn x, y, z, w, times 32,767. (0, 0, 0, 32767) for none |

The same rule holds for this turn as for those of [poses](#pose-records).
[Named points and boxes](#named-points-and-boxes) says how to use it.

### Surface records

| Offset | Type | |
| --- | --- | --- |
| 0 | 40 bytes | Name of its picture, or all 0 for none |
| 40 | 3 × u8 | Colour: red, green, blue |
| 43 | 3 × u8 | Dye level: red, green, blue, each 1 or more |
| 46 | u8 | Dye area: 0 for none, or 1 to 4 |
| 47 | u8 | Finish: 0 to 5 |
| 48 | u8 | 1 for seen from both sides, plus 2 for cut out by the picture, plus 4 for a direction that stays from behind, plus 8 for a place where cover may lie, plus 16 for clothes |
| 49 | u8 | Repeat, 1 or more |
| 50 | u8 | Glow: how much of its colour shines by itself, in 255ths |
| 51 | u8 | 0 |

[Surfaces](#surfaces) says what they mean.

### Level records

For each level, the finest first:

| Type | |
| --- | --- |
| u32 | Its points, 1 or more |
| u32 for each surface | Its corners on this surface: a multiple of 3, or 0 |

The points of the first level come first, then those of the next. The corners lie
level by level, and in each level surface by surface. All added up are the points
and corners of the header. Each level has at least one triangle.

### Pose records

For each pose, one record for each bone:

| Offset | Type | |
| --- | --- | --- |
| 0 | 4 × i16 | Its turn: a quaternion x, y, z, w, times 32,767 |
| 8 | 3 × i16 | Its move: x, y, z |
| 14 | u16 | 0 |

None of the four numbers of the turn is -32,768. Their squares, added up, lie between
32,766² and 32,768², both included. A quaternion of length 1, rounded to the nearest whole
numbers, always does.

### Point records

| Offset | Type | |
| --- | --- | --- |
| 0 | 3 × i16 | Place: x, y, z, with the model at rest |
| 6 | u16 | Shade, 0 to 255: how much of the light the art keeps here |
| 8 | 3 × i8 | Which way the surface faces: x, y, z. Only the direction counts. Not all three are 0 |
| 11 | u8 | Its surface |
| 12 | 2 × u16 | Place in the picture, [see below](#pictures) |

### Weight records

One for each point, in the order of the points:

| Offset | Type | |
| --- | --- | --- |
| 0 | 4 × u8 | Four bones |
| 4 | 4 × u8 | How much each of them counts, in 255ths. The four make 255 |

Also a bone that counts 0 must be one of the skeleton's.

### Corners

Each is a `u16`: the number of a point, counted from the first point of the file.
Three make a triangle. It uses only points of its own level and its own surface.
Seen from the front, the three run counterclockwise.

## Surfaces

A surface is a part of the model with one look: the steel of a breastplate, or
its golden rim.

### Pictures

The file names a picture and does not hold it, so many models share one. Which
texture has that name is up to the caller.

A point's place in the picture is `number × repeat / 65,536`, where 0, 0 is the top
left corner and 1, 1 the bottom right one. With a `repeat` of 1 the surface shows
at most one picture. With a larger one the picture runs on beyond its edges, as
planks do along a table. Without a picture the surface is white, and the place
means nothing.

Shapes whose surfaces share one picture can be drawn together. So give each piece
one picture, not one for each surface.

### Colour and dyes

A point of a surface has the picture's colour times the shade. That is the art.
Colours are bytes as pictures store them (sRGB) and are multiplied as light, so
after conversion; the shade is a share of light already.

- **Without a dye** the art is multiplied by the surface's colour. White, 255 three
  times, leaves it as painted.
- **With a dye** it is multiplied by the dye and divided by the dye level, each
  channel by itself, instead of by the colour. So art as light as the level gets
  exactly the dye's colour. For grey art the three numbers are equal.

The dye area is the number a dye goes by, 1 to 4, as in the guide sheets of
[figures](FIGURES.md). Several surfaces can have the same area. A surface with area
0 is never dyed.

### Finish

How a surface shines, so that steel stays steel in the pixel look:

| Number | Finish |
| --- | --- |
| 0 | Plain: no shine of its own. Skin, stone, leaves |
| 1 | Cloth |
| 2 | Trim: polished edges and clasps |
| 3 | Metal |
| 4 | Leather |
| 5 | Wood |

A finish changes the look only. It is not a dye's
[material](FIGURES.md#dyes).

### Sides and holes

- **Both sides.** Without this flag only the front of a triangle shows. With it the
  back shows too, and there the surface faces the other way.
- **Keeps its direction** from behind. With this flag the back faces the same way as
  the front. It is for leaves, whose directions are bent to point out of the crown:
  turned round, half of a crown would be dark in the light. It needs both sides.
- **Cut out.** Where the picture covers less than half, nothing shows. Elsewhere the
  surface is solid. [SCENE.md](SCENE.md#for-a-renderer-on-the-gpu) has the exact limit.
  This is for leaves, fences and webs. It needs a picture.

### Cover and glow

- **Cover** is what lies on the skin and is chosen for each person: fur, scales, marks. It is
  a second picture over the first. The flag says on which surfaces it may lie, so not on eyes
  or nails. It uses the point's place in the picture, also if the surface has no picture of
  its own.
- **Glow** takes no light and no shadow: 0 for all that is lit as usual, 255 for eyes or a gem
  that stay bright at night.

The renderer keeps both numbers but does not draw them yet.

The flag for clothes changes nothing in the look. It is for people who
[have to be dressed](#children-and-teens).

A surface that is not cut out shows whole, whatever the picture's alpha. Nothing in a model is
half clear.

## Levels of detail

A model has up to three levels, each a whole model by itself, the finest first.
The scene says which one shows (`SolidThing::level`). All have the same surfaces,
though a simple level can leave some empty. About 3,000 triangles for a whole
dressed person are a good aim for the level that shows most.

## Movements and poses

A file holds finished poses. A reader never blends two of them, and a movement
goes on from one to the next in steps.

**Which pose shows.** `t` is the time since the movement began, in whole
milliseconds. `length` is how long it takes, and `poses` how many it has:

- It begins again: `(t mod length) × poses / length`, rounded down.
- It stops at its end: the smaller of `t × poses / length`, rounded down, and
  `poses - 1`.

**By the way walked.** A movement with a stride can follow the ground instead of the
clock, so that no foot slides at any speed. Then `t` is the way that was walked since
it began, in 256ths of a tile side, and `length` is the stride. For a way back, take
the `mod` that is never negative; a movement that stops shows its pose 0 there. A
stride reaches from 1/256 of a tile side, much finer than a foot can be seen to
slide, to almost 256 tile sides, enough for any mount.

**By its number.** A caller may also choose the pose itself, for instance by a share
of the movement from 0 to 1, when somebody sits down between two messages of a
server. The poses of a movement are numbered from 0.

Calculate with at least 64 bits, or limit `t` first. A movement has as many poses a
second as its maker chose; about 12 suits the pixel look.

### From a record to a matrix

Every machine gets the same bits, so follow this exactly. `x`, `y`, `z` and `w`
are the four whole numbers of the turn, and `n = x² + y² + z² + w²`. First come
nine whole numbers, all of which fit into 32 bits with a sign, because no part of a
turn is -32,768:

```text
a00 = n - 2(yy + zz)    a01 = 2(xy - zw)        a02 = 2(xz + yw)
a10 = 2(xy + zw)        a11 = n - 2(xx + zz)    a12 = 2(yz - xw)
a20 = 2(xz - yw)        a21 = 2(yz + xw)        a22 = n - 2(xx + yy)
```

Each is divided by `n` as a 64-bit float, and the result is rounded to a 32-bit
float. The move becomes the fourth column: each of its numbers divided by 4,096,
which a 32-bit float holds exactly. All rounding is to the nearest, and to even
from the middle (IEEE 754, the usual way).

The matrix takes a point from where it is at rest to where it is in the pose. It
already contains the resting place of the bone, so nothing has to be inverted.

A program that makes poses needs the turn of a bone against its parent. Both turns are in
the pose, so it is the parent's turn the other way round, times the bone's.

### From a matrix to a point

For a point with the whole numbers `p0`, `p1`, `p2` of its place, all in 64-bit
floats, one operation after the other and never two joined into one ("fused
multiply-add"):

```text
sum = 0, 0, 0
for each of its four bones, in order, that counts more than 0:
    m = matrix of the bone, w = how much it counts
    for r = 0, 1, 2:
        v = m[r][0] × p0
        v = v + m[r][1] × p1
        v = v + m[r][2] × p2
        v = v / 4096
        v = v + m[r][3]
        sum[r] = sum[r] + w × v
result = sum / 255, each rounded to a 32-bit float
```

Some compilers join a product and a sum on their own. In Go, write `float64(a*b)`
around each product; C and C++ compilers need `-ffp-contract=off`.

The result is in tile sides. A named point is worked out in the same way, with its
one bone counting 255. The points of a still thing are their numbers divided by 2
to the power of `grid`, which is exact.

For the way a surface faces, leave out the division by 4,096 and the fourth
column. Its length then means nothing: bring it to a length of 1 before anything is
blended between the corners of a triangle.

Shaders calculate less exactly. These rules are for what must be the same
everywhere, such as picking and test pictures.

### An example

One pose with two bones. The records are (9000, -12000, 15000, 24974; 1024, -512,
300) and (0, 23170, 0, 23170; 0, 0, 0). The second is a quarter turn that takes
south to east. As 32-bit floats, in hexadecimal:

```text
3ea014a8 bf66229c be9d1092 3e800000      00000000 00000000 3f800000 00000000
3efe44d4 3edc2a1b bf4103ce be000000      00000000 3f800000 00000000 00000000
3f4f4889 3daac679 3f14b521 3d960000      bf800000 00000000 00000000 00000000
```

A point at (1000, 2000, -300), of which the first bone holds 200 and the second
55, comes to about (-0.0865, 0.3104, 0.1584): `bdb12781 3e9ee78c 3e223288`.

## Named points and boxes

**Named points** are places for effects, names and hands: `head` on a body, `tip`
on a sword. The point of a piece is asked for by the piece's place and the point's
name, `weapon.tip`, as with [figures](FIGURES.md#figure-files), so that a sword's
and a torch's do not clash. The file has only `tip`. The name of a place has no dot, so
the first dot ends it, also if the point's own name has one.

**A thing in a hand.** A named point also has a direction, so that a sword lies in the hand
as it should. The matrix that takes the thing from its own space into the space of the model
is worked out in this way, in 64-bit floats and without joined operations:

```text
B = matrix of the point's bone; for a still thing the one that changes nothing
D = the nine numbers of the point's turn, each divided by n, as for a pose,
    and rounded to a 32-bit float

for r = 0, 1, 2:
    for c = 0, 1, 2:
        M[r][c] = (B[r][0] × D[0][c] + B[r][1] × D[1][c]) + B[r][2] × D[2][c]
    M[r][3] = the place of the point in the pose, as above
each rounded to a 32-bit float
if the point is mirrored: M[0][0], M[1][0] and M[2][0] change their signs
```

**Mirrored** changes the sign of x of what hangs there, before its turn. So one file serves
for a right ear and a left one, or for both gloves. Every triangle then shows its other side:
whoever draws it has to exchange two corners of each.

**Two figures at one place.** If two bodies each have a point for it, such as `seat` on a
rider and `saddle` on a horse, then `S × R⁻¹` puts the rider onto the saddle: `S` is the
matrix of the saddle in the pose of the horse, and `R` that of the seat in the pose of the
rider. The same goes for a wing that is a body of its own, on the back of another.

**The box** around a model is not in the file, so it cannot be wrong. A reader
works it out while it checks the points: the smallest and largest x, y and z of
all levels. For bodies and pieces it does so for each bone, from the points for
which that bone counts more than 0. In a pose the model lies inside the box around
all of these boxes once their corners are moved by the matrices of their bones.

## Blocks

After the corners a file can have blocks with names. They hold what is not needed to draw a
stored pose: how movements go over into each other, which bones are a leg, how a skirt
swings. **A file without them is complete.** A program does without what is not said.

| Bytes | |
| --- | --- |
| 4 | Its name: four of `A` to `Z` and `0` to `9` |
| u32 | How many bytes of data it has |
| data | and then up to 3 zeros to the next multiple of 4 |

One block follows the other up to the end of the file, in any order. No name is there twice,
and there are 32 at most. **A reader skips a block whose name it does not know.** So a file
with a new kind of block can still be read by an old program, and the tool can [write blocks
into a finished file](#blocks-for-a-finished-file) without touching anything before them.

The known blocks:

| Name | In kind | Data |
| --- | --- | --- |
| [`MOVE`](#move-from-one-movement-to-the-next) | 1 | 12 × movements |
| [`LIMB`](#limb-legs-and-arms) | 1 | 24 × limbs |
| [`MARK`](#mark-feet-on-the-ground) | 1 | 4 × poses |
| [`HELP`](#help-half-turns) | 1 | 1 × bones |
| [`FLSH`](#flsh-how-thick-a-body-is) | 1 | 2 × bones |
| [`CLTH`](#clth-what-hangs-and-swings) | 1 and 2 | see there |

A known block with other data than this page says is an error, and so is one in a file of
another kind. If a block ever needs another layout, it gets another name.

The renderer reads and tests these blocks and hands them on. It does not make or change
poses with them yet.

### `MOVE`: from one movement to the next

One record for each movement, in their order:

| Offset | Type | |
| --- | --- | --- |
| 0 | u8 | Posture at its beginning: 0 for standing, and a number for each seat or way to lie |
| 1 | u8 | Posture at its end |
| 2 | u8 | How long the change into it takes, in 60ths of a second; 0 for a jump |
| 3 | u8 | How long the change out of it takes, in 60ths of a second; 0 for a jump |
| 4 | u8 | 1 if its feet may be led to the ground, plus 2 if its upper body may lie over the legs of another movement, plus 4 if it may be played backwards |
| 5 | u8 | Gait: movements of the same gait keep their beat when one follows the other; 0 for none |
| 6 | u16 | The shortest round, in milliseconds |
| 8 | u16 | The longest round, in milliseconds |
| 10 | u16 | 0 |

Two movements can follow each other softly if the first ends in the posture in which the
second begins. The two rounds say how quick and how slow the movement still looks right. Both
are 0 if the file does not say; otherwise both are 1 to 60,000, and the shortest is not above
the longest.

### `LIMB`: legs and arms

1 to 16 records, one for each leg and each arm. At most 8 are legs. **Legs are numbered from
0** in the order of these records, without the arms.

| Offset | Type | |
| --- | --- | --- |
| 0 | u8 | 0 for a leg, 1 for an arm |
| 1 | u8 | The bone of the trunk that it hangs on, such as the pelvis |
| 2 | u8 | Upper bone |
| 3 | u8 | Lower bone |
| 4 | u8 | A third long bone below that, plus 1, as in the hind leg of a horse; 0 for none |
| 5 | u8 | End: foot, paw, hoof or hand |
| 6 | u8 | Tip, plus 1: toes or fingers; 0 for none |
| 7 | 3 × i8 | Hinge: the axis x, y, z around which it bends, with the model at rest. Only the direction counts. Not all three are 0 |
| 10 | u8 | The least that the lower bone is bent against the upper one, in degrees; 0 is straight |
| 11 | u8 | The most, 180 at most and not below the least |
| 12 | u8 | The most that the end is turned against the bone above it, in degrees, 180 at most |
| 13 | u8 | The same for the tip; 0 without one |
| 14 | 3 × u8 | Named points of heel, ball and toe, each plus 1; 0 for none. They are where the foot meets the ground |
| 17 | u8 | 0 |
| 18 | u16 | How far the end may be led up, in 4,096ths of the length of the limb, 4,096 at most |
| 20 | u16 | How far down, in the same way |
| 22 | u16 | 0 |

A turn around the hinge that bends the limb is counterclockwise if the hinge points at
whoever looks.

Each of these bones hangs on the one before it, directly or with other bones between, so the
body has to say its [parents](#bones). No bone is in two limbs or twice in one, and the bone
of a trunk is in none. The three points hang on the end or on the tip. An arm has none.

The numbers are shares and angles, not lengths. So one description suits an adult, a child
and a dwarf whose bones have the same numbers.

### `MARK`: feet on the ground

One record for each pose, in their order:

| Offset | Type | |
| --- | --- | --- |
| 0 | u16 | For leg `k`, bit `2k` if its heel is on the ground, bit `2k + 1` if its ball is |
| 2 | u8 | How much of the height of a heel the body rises, in 255ths: 255 while standing and walking, 0 on a seat |
| 3 | u8 | Beat: where in its round the pose is, in 256ths; 0 where leg 0 lands |

A bit of a leg that is not there is an error. So the file needs `LIMB` if any foot is on the
ground.

### `HELP`: half turns

One `u8` for each bone: 0, or the number plus 1 of the bone whose turn it halves. Such a
helper keeps an elbow or a knee round. When a program changes the turn of that bone, it
gives the helper half of it.

Both have the same parent. A helper does not halve its own turn or that of another helper.

### `FLSH`: how thick a body is

One `u16` for each bone: how far the body reaches around it, in steps of the `grid`, so that
cloth can stay outside; 0 where nothing has to. It is a radius around the line from the bone
to the next one.

### `CLTH`: what hangs and swings

First 8 bytes:

| Offset | Type | |
| --- | --- | --- |
| 0 | u8 | Chains, 0 to 12 |
| 1 | u8 | 0 |
| 2 | u16 | Clearance: how far the hem is above the ground at rest, in steps of the `grid` |
| 4 | u32 | 0 |

A robe without chains can still say its clearance, so that nobody steps through it. Then the
chains, 12 bytes each:

| Offset | Type | |
| --- | --- | --- |
| 0 | u8 | The bone that it hangs on, which is no cloth bone |
| 1 | u8 | Links, 1 to 6 |
| 2 | u8 | 1 if it stays outside the legs, plus 2 for the trunk and the arms, plus 4 if it stays above the ground |
| 3 | u8 | The chain beside it, plus 1, up to which the cloth goes on; 0 for none. In a ring the last one names the first |
| 4 | 3 × i16 | Where its top is at rest: x, y, z |
| 10 | u16 | 0 |

Then the links of all chains, those of the first chain first and each from the top down, 28
bytes each:

| Offset | Type | |
| --- | --- | --- |
| 0 | 3 × i16 | Its knot, the lower end of its bone, at rest: x, y, z |
| 6 | u16 | How far the knot may be shown from its place, in steps of the `grid` |
| 8 | 4 × f32 | Its spring `a`, `b`, `c`, `d`, see below |
| 24 | u8 | Its bone, a cloth bone |
| 25 | u8 | How much of a turn of the model drives it, in 255ths |
| 26 | u8 | How much of a change of its way drives it, in 255ths |
| 27 | u8 | 0 |

Last comes one `u8` for each movement of the file: how much of the swinging shows in it, in
255ths. A piece has no movements, so there is nothing.

The first bone of a chain hangs directly on the bone of the chain, and each other on the one
before it. No bone is in two chains. A knot is not where the one before it is, or for the first
link the top. The first number of a link is at most nine tenths of the length of its chain,
which is the way from the top through all knots.

**The spring** moves a knot by a 60th of a second. `x` is how far it is off and `v` how fast
that changes, in seconds:

```text
new x = a × x + b × v
new v = c × x + d × v
```

The file holds the finished numbers, so that no machine has to work out an exponential
function, which not all do alike. Each lies from -256 to 256. After 120 steps, two
seconds, at most a tenth of a swing is left: with `m = (a + d) / 2`, `n = a × d - b × c` and
`e = m² - n`, all in 64-bit floats, take the square root of `n` if `e` is below 0, otherwise
`|m|` plus the square root of `e`. Multiplied 120 times, beginning with 1, this is at most 0.1.

**In a piece** there are no chains yet, only the clearance, because a piece has no bones of its
own. For [a child or a teen](#children-and-teens) clothes never swing, whatever a file says,
because the test that they are dressed looks at the model at rest. Hair may swing.

## Children and teens

A body can be a child or a teen, as one of the people of a world. Two rules hold for
them: **nobody plays them, and they are always dressed.** The clothes are part of the
body's own shapes. Skin shows only at the head, the neck, the forearms and the hands,
and there is none below the clothes. So nothing is bare if a piece is missing or has
not loaded.

The file says two things about it: the header has the age group, and each surface
that is clothes has a flag. **Whatever has no flag counts as skin**, so one that was
forgotten is found. A piece has the age group of the body it is made for, and fits no
other. A program that lets somebody choose a body must offer only those with age group
0.

A reader checks the two numbers and no more. The tool that [makes a
file](#making-a-file) tests the shapes, with the model at rest and each level of detail
by itself. For an age group other than 0:

- **Skin only where it may be.** A triangle without the flag must hang by more than
  half on bones that may be bare: those whose names begin with the word `head`, `neck`,
  `lowerarm`, `hand`, `thumb`, `index`, `middle`, `ring` or `pinky`. Every other bone,
  also one the tool does not know, holds clothes only. This holds for pieces too, so
  long hair hangs on the head.
- **Clothes all around.** The tool looks at a body from outside, from 32 directions at
  each place along the pelvis, the spine, the upper arms, the thighs and the calves.
  There are 90 places for the height from the ankle to the neck, so about one for each
  centimetre. A look must meet something from its front, or from behind if the surface
  shows [both sides](#sides-and-holes). What is cut out does not count, because it can
  have holes. At most 2 of 100 looks at a bone may meet nothing, and 5 at the uppermost
  bone of the spine, where some go into the collar. At most 30 may meet only what may
  be bare, such as a hand that rests at a thigh.
- **The bones for it.** A body needs `pelvis`, `spine_01` and as many more as there are
  (`spine_02` and so on), `neck_01`, and for each side, `_l` and `_r`, `upperarm`,
  `lowerarm`, `thigh`, `calf` and `foot`. No two that follow each other rest at one
  place, and the body stands upright: the neck is farther above the lower foot than any
  of these bones is long.

`tilewright-render check FILE.twmodel...` tests finished files again. For a piece of
such an age group, name the file of its body as well. It prints the age group, the
movements and the result of each file, and fails if one is refused or cannot be read. So a build can test
what it was sent.

**What no tool finds**, and somebody has to look at in pictures:

- A gap between a cuff and the wrist, or a collar and the neck, and a hole narrower than
  about 10 centimetres. No skin is behind it, because the file has none there.
- Skin that is marked as clothes, or painted onto them.
- Shoes or feet that are missing. No look goes below the ankle.
- Clothes that part in a movement, and movements that do not suit the age.

## What a reader checks

A file is untrusted. The length is worked out from the counts and compared before
any memory is taken for them. There are no links and no code. What a reader does not know is
an error, with one exception: it skips a [named block](#blocks) whose name it does not know,
but tests its name, its length and its padding.

A reader reports the first of these that is true, from the top down, and within one
row the first place in the file:

| Error | When |
| --- | --- |
| `too-large` | More than 4 MiB |
| `not-a-model` | Shorter than 64 bytes, or the first four are not `TWMD` |
| `unknown-version` | The version is not 1 |
| `bad-header` | An unknown kind, a `grid` or a count that the kind does not allow, a checksum on a still thing or none on another, an unknown age group or one other than 0 on a still thing, a least number of bones above the bones or on what is no body |
| `too-many` | A count above its [limit](#limits) |
| `wrong-length` | The length in the header is not that of the file, or the corners end behind it |
| `bad-text` | An empty or broken credit, or padding after it that is not 0 |
| `bad-bone` | A broken name, a name twice, a parent that does not come before its bone, an unknown flag |
| `bad-skeleton` | A body's checksum is not that of its bones |
| `bad-movement` | A broken name, a name twice, a time or an end that is not allowed, no poses, or together not the poses of the header |
| `bad-named-point` | A broken name, a name twice, a bone that is not there, an unknown flag, a turn of the wrong length or with a -32,768 |
| `bad-surface` | A broken picture name, an unknown area, finish or flag, a dye level or `repeat` of 0, cut out without a picture, a direction that stays without both sides, a spare number that is not 0 |
| `bad-level` | No points, no triangle, corners that are not a multiple of 3, or together not the points and corners of the header |
| `bad-pose` | A turn of the wrong length or with a -32,768, a spare number that is not 0 |
| `bad-point` | A shade above 255, no direction, a surface that is not there |
| `bad-weight` | A bone that is not there, or weights that do not make 255 |
| `bad-corner` | A point of another level or surface or none at all, or padding that is not 0 |
| `bad-block` | A named block with a broken name, a name twice, more bytes than are left, padding that is not 0, or one block too many |
| `bad-move-block` | `MOVE` breaks a rule of [its section](#move-from-one-movement-to-the-next), or is in a file of another kind |
| `bad-limb-block` | The same for [`LIMB`](#limb-legs-and-arms) |
| `bad-mark-block` | The same for [`MARK`](#mark-feet-on-the-ground) |
| `bad-help-block` | The same for [`HELP`](#help-half-turns) |
| `bad-flesh-block` | The same for [`FLSH`](#flsh-how-thick-a-body-is) |
| `bad-cloth-block` | The same for [`CLTH`](#clth-what-hangs-and-swings) |

`wrong-skeleton` is not an error of a file. It says that a piece and a body do not
fit.

## Limits

| What | Limit |
| --- | --- |
| A file | 4 MiB |
| Points, all levels together | 65,535 |
| Triangles, all levels together | 131,072 |
| Levels of detail | 3 |
| Surfaces | 16 |
| Bones | 128 |
| Bones that hold one point | 4 |
| Movements | 64 |
| Poses, all movements together | 2,048 |
| Named points | 64 |
| Named blocks | 32 |
| Legs | 8 |
| Legs and arms together | 16 |
| Chains of cloth bones | 12 |
| Links of a chain | 6 |
| A credit | 255 bytes |

There are 65,535 points, not one more, because WebGL 2 takes the corner 65,535 for
the end of a strip, even among single triangles.

## On a graphics card

The parts can be sent as they are, also with WebGL 2:

| Part | As |
| --- | --- |
| Points | A vertex buffer, 16 bytes a point: `sint16x4` (place and shade), `sint8x4` (direction and surface), `uint16x2` (place in the picture) |
| Weights | A second vertex buffer, 8 bytes a point: `uint8x4` (bones), `unorm8x4` (how much each counts) |
| Corners | An index buffer of `uint16` |
| Poses | A texture of whole numbers, `rgba16sint`, two texels a bone and one row a pose; or the matrices as `rgba32float`, three texels a bone |

A still thing has no second buffer. The surface is part of the point, so one draw
call can show all surfaces of a piece whose pictures are the same.

## Making a file

`tilewright-render model` makes a model file from a `.glb` (binary glTF 2.0), as most
modelling programs export it, and a recipe that says what glTF cannot:

```sh
tilewright-render model RECIPE.json INPUT.glb OUTPUT.twmodel [--body BODY.twmodel]
tilewright-render blocks BLOCKS.json INPUT.twmodel OUTPUT.twmodel
tilewright-render check FILE.twmodel...
```

The second command [writes named blocks](#blocks-for-a-finished-file) into a finished file.
The third tests finished files again, for [children and
teens](#children-and-teens). One more, `compare`, [checks a figure in every
pose](FIGURE-CHECKS.md). A piece needs `--body`, the model file of the body that wears it. The output must not
exist yet. The same input gives the same file on every machine.

```json
{
  "format": "tilewright.model-recipe/1",
  "kind": "body",
  "license": "CC-BY-4.0",
  "author": "Somebody",
  "source": "person.blend",
  "scale": 0.6,
  "looks": "+z",
  "levels": [["head", "shirt"], ["head-simple", "shirt-simple"]],
  "surfaces": [
    { "material": "Skin", "picture": "person", "area": 1, "level": "#e2d2da" },
    { "material": "Shirt", "picture": "person", "color": "#e6decb", "finish": "cloth", "both_sides": true }
  ],
  "named_points": [{ "name": "head", "bone": "Head", "place": [0, 1.8, 0] }],
  "movements": [
    { "name": "walk", "clip": "Walk", "stride": 0.8 },
    { "name": "strike", "clip": "Strike", "stops": true }
  ]
}
```

| Key | |
| --- | --- |
| `kind` | `still`, `body` or `piece` |
| `license`, `author`, `source` | The [credits](#credits) |
| `scale` | How many tile sides one unit of the `.glb` is |
| `looks` | Which way the model looks in the `.glb`: `+z`, as glTF wants it, or `-z` |
| `grid` | Only for a still thing: [8 to 12](#space-and-size), usually 12 |
| `levels` | For each level, the finest first, the names of the nodes that hold its meshes. A body can do without |
| `surfaces` | In the order of the file; see below |
| `named_points` | [Where they are](#named-points-of-a-recipe) |
| `fine`, `cloth` | Only for a body: lists of its [fine bones and cloth bones](#bones) |
| `upper_body` | Only for a body: the lowest bone of the upper body. All that hangs on it belongs to it |
| `later_bones` | Only for a body: the bones that a piece [need not know](#three-kinds), in the order in which they came |
| `movements` | Only for a body: `name`, `clip` (the animation in the `.glb`), `stops` if it does not begin again, `stride` in tile sides, `age_groups` if it is not for adults only |
| `age_group` | Not for a still thing: `adult`, `teen` or `child`, usually `adult`; see [below](#an-age-group) |
| `poses_per_second` | Only for a body: 1 to 60, usually 12 |
| `rest_from` | Not for a still thing: from where [the bones rest](#where-the-bones-rest), `scene` or the name of a node |
| `ignore_alpha` | `true` if the alpha of `COLOR_0` means nothing |

A surface has these keys. All but the first can be left out:

| Key | |
| --- | --- |
| `material` | The name of the material in the `.glb`. Its own settings there do not count |
| `picture` | The name of its [picture](#pictures) |
| `color` | Its colour without a dye, usually `#ffffff` |
| `area`, `level` | [Dye area](#colour-and-dyes) and dye level; both or neither |
| `finish` | `plain`, `cloth`, `trim`, `metal`, `leather` or `wood` |
| `both_sides`, `keeps_facing`, `cut_out` | [Sides and holes](#sides-and-holes) |
| `cover` | `true` if [cover](#cover-and-glow) may lie on it. Then it needs `TEXCOORD_0`, as with a picture |
| `glow` | [Glow](#cover-and-glow), 0 to 255, usually 0 |
| `clothes` | `true` if these are clothes; needed for [children and teens](#children-and-teens) |
| `repeat` | How many copies of the picture, edge to edge, each mesh lies on at most, usually 1. A mesh from 0.6 to 1.5 lies on two |

An unknown key is an error, and so is all in the used parts of the `.glb` that would
get lost: required extensions, shapes that change by themselves (morph targets), more
than four bones for a point, stretched bones, curved keys, a second picture layout,
tangents, a coloured `COLOR_0`. That attribute is the shade, so it must be grey. Bake
such clips, apply such scales and leave out such data before the export.

The bones and all nodes that they hang on may be 1,024 at most. What is used of the
`.glb` may have 33,554,432 numbers at most, and what is used twice counts twice, for
instance a clip of two movements.

What the tool does by itself:

- Names of bones get small letters, and `_` for what a name cannot have.
- A bone's parent is the nearest node above it that is a bone too. The bones keep the order
  of the skin, but one that comes before its parent there moves behind it, and those of
  `later_bones` come last.
- A piece's bones are found in the body by their names, and must rest at the same
  places. Bones that hold nothing may be missing there.
- A movement that begins again has its poses at equal steps, without the end, which is
  its beginning. One that stops has its last pose at its end. A clip begins at its
  first key, whatever its time, so a clip of one moment is one pose.
- Points that are the same become one, and a triangle that has one of them twice goes.
- Weights that miss 1 by less than a hundredth are put right.

### Named points of a recipe

A named point has a `name` and is given in one of two ways. `"mirrored": true` can stand in
both:

```json
{ "name": "head", "bone": "Head", "place": [0, 1.8, 0] },
{ "name": "grip", "node": "Grip.R" }
```

- By a `place` in the units and axes of the `.glb`, and a `bone` unless it is a still thing.
  It has no direction.
- By a `node` of the `.glb`, such as an empty one that hangs on the hand. The point is where
  that node is with the model at rest, turned as the node is turned, and hangs on the nearest
  bone above it, or on the node itself if that is a bone. Neither the node nor what is
  between it and the bone may be scaled. In a still thing the node counts as it stands in the
  scene.

The tool turns such a direction into the axes of the file. A thing made for that point looks
north in its own file, and an unturned node leaves it so.

### Blocks for a finished file

`tilewright-render blocks` writes [named blocks](#blocks) into a model file and changes
nothing else in it: bones, shapes and poses stay byte for byte. So a figure is packed once, and
how its skirt swings can be tuned later. Only the blocks that `BLOCKS.json` names are
replaced; all others stay, also unknown ones. The output must not exist yet.

```json
{
  "format": "tilewright.model-blocks/1",
  "movements": {
    "stand": { "into": 0.3, "out": 0.2, "feet_reach": true },
    "walk": { "into": 0.2, "out": 0.25, "feet_reach": true, "gait": 1, "rounds": [500, 1500] }
  },
  "limbs": [
    { "name": "left leg", "kind": "leg", "trunk": "pelvis", "upper": "thigh_l", "lower": "calf_l",
      "end": "foot_l", "tip": "ball_l", "hinge": [-1, 0, 0], "bend": [2, 150], "end_turn": 40,
      "tip_turn": 35, "heel": "heel_l", "ball": "sole_l", "toe": "toe_l", "up": 0.13, "down": 0.07 }
  ],
  "marks": {
    "stand": [{ "heels": ["left leg"], "balls": ["left leg"], "rise": 1 }],
    "walk": [{ "heels": ["left leg"], "rise": 1, "beat": 0 }, { "rise": 1, "beat": 0.5 }]
  },
  "helpers": { "knee_l": "calf_l" },
  "flesh": { "thigh_l": 0.05 },
  "cloth": {
    "clearance": 0.03,
    "movements": { "stand": 1, "walk": 0.8 },
    "chains": [
      { "name": "back", "bone": "pelvis", "place": [0, 0.6, 0.08], "off_legs": true,
        "links": [{ "bone": "skirt_1", "knot": [0, 0.4, 0.1], "most": 0.06, "swings": 1.8,
                    "damping": 0.45, "turn": 0.3, "way": 0.25 }] }
    ]
  }
}
```

Each of the six keys makes one block. Bones, named points and movements go by their names in
the model file. All lengths are in tile sides, and all places and directions in the
[axes of the file](#space-and-size), not in those of a `.glb`: the model looks towards
negative z.

| Key | |
| --- | --- |
| `movements` | `MOVE`. Every movement of the model must be there. `begins` and `ends` are postures, usually 0; `into` and `out` are seconds, usually 0; `feet_reach`, `over_legs`, `backwards`; `gait`, usually 0; `rounds`, the shortest and the longest in milliseconds |
| `limbs` | `LIMB`. `third`, `tip`, `heel`, `ball` and `toe` can be left out. Angles are whole degrees, `up` and `down` shares from 0 to 1. The `name` is only for `marks` and for errors; the file does not keep it |
| `marks` | `MARK`. Needs `limbs` in the same file. For every movement a list with one entry for each of its poses: the legs whose `heels` and `balls` are on the ground, and `rise` and `beat` from 0 to 1. What is left out is none or 0 |
| `helpers` | `HELP`. Each helper with the bone whose turn it halves |
| `flesh` | `FLSH`. Each bone with how thick the body is around it; 0 for those left out |
| `cloth` | `CLTH`. `movements` says for every movement how much of the swinging shows, 0 to 1; a piece has none. `chains` can be left out. A chain has a `name`, which the file does not keep, and `next` names the one beside it; `off_legs`, `off_trunk` and `above_ground` are its flags. A link has `swings`, how often it swings in a second, above 0 to 10, and `damping`, above 0 to 2, where 1 just does not swing over. The tool works out the spring. `turn` and `way` are from 0 to 1 |

An unknown key is an error, and so is a block that breaks a rule of its section.

### An age group

A body for a child, and each piece for it, says so twice. The recipe has
`"age_group": "child"`, and the `.glb` has this in its `asset`:

```json
"extras": { "age_group": "child", "playable": false }
```

The tool refuses the model if only one of them says it, or if they differ. Many programs
lose `extras` when they save, and a child must not become an adult that way. If both are
silent, it is an adult; no tool can know better. A `.glb` with `"playable": false` alone
is not silent and is refused, so an adult whom nobody plays has `"age_group": "adult"`
too. For a piece, the body of `--body` must
be of the same age group.

Each movement of such a body names the group too, such as
`"age_groups": ["adult", "teen", "child"]`. Without that a movement is for adults only.
The file does not keep this list; it is there so that somebody decides it.

### Where the bones rest

A `.glb` says for each bone where it rests, but not from where that counts. For most
files it is the scene. In others it is a node, for instance one above the skeleton that
turns a model whose z is up, or the node of the mesh. Then the whole model at rest must
be turned and moved as that node is.

`rest_from` says which it is: `scene`, or the name of a node. The tool does what it says,
and takes the node as it stands in the file without a clip. A node that is itself called
`scene` cannot be named, nor one that is scaled. With the wrong word the movements still
look right, but named points are off, and pieces do not fit a body whose recipe has the
right word.

Without `rest_from` it is the scene, unless the file speaks against that. The tool
refuses a file and asks for `rest_from` if the bones do not stand in it as they rest in
the scene, and one of these is true:

- A node above all bones, or the node of the mesh, is turned or moved.
- All bones are off by the same turn and move.

If all bones stand as they rest from a node, the tool names that node. That is only good
advice if the file was saved with the model at rest.

One case cannot be seen: the matrices count from a bone, or from one of several nodes
side by side, and the file was saved in a pose. Then write `rest_from`, or save the file
with the model at rest.

A body and its pieces can be saved in different poses. What counts is that each recipe
says the right thing about its own file.

## What does not fit

New knowledge about a model can go into new blocks. These wishes need more, a new version of
the format:

- **Bones that stretch**, and shapes that change by themselves. A pose turns and moves a bone
  and never scales it, so a slime that flattens needs several models.
- **A shape between two bodies**, such as reins or a rope. A piece hangs on one skeleton. A
  rider and a horse are two bodies that [meet at a point](#named-points-and-boxes).
- **A piece on the bones of another piece.** What hangs on a swinging cloak can only be a
  thing at a named point.
- **A limb with more than three long bones**, or more than 8 legs. Such a body can have all
  its movements as stored poses, but `LIMB` cannot describe it.
- **What an old program must not overlook.** It skips an unknown block without a word. So a
  block can only add to a model; whatever makes the rest wrong if ignored needs a new version.
