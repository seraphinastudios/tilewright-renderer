# Checking a figure in every pose

A body can look right while it stands and still be broken: a finger that bends with the
wrong bone, a thigh that goes through the back when it sits. `tilewright-render compare`
looks for that in all movements and works with numbers only, without a graphics card:

```sh
tilewright-render compare RIG.json FIGURE.glb [--original ORIGINAL.glb] [--meshes NAME,...]
tilewright-render compare RIG.json BODY.twmodel [PIECE.twmodel...] --scale NUMBER
```

Both also take `--known FAULTS.json` and `--report OUTPUT.json`.

- **`RIG.json`** says [what the skeleton is like](#the-rig).
- **`ORIGINAL.glb`** is the untouched figure that this one was made from, with all its
  bones and the same clothes. Without it only faults that no body may have are found.
- **`--meshes`** takes only some nodes with a mesh, by their names. What hangs loose, such
  as a cloak, and plates that do not follow the skin belong in no comparison with skin.
- **`--scale`** is the `scale` of the [recipe](MODELS.md#making-a-file) that the finished
  files were made with. They have lost their original, so they are tested without one.

One unit of a `.glb` is a metre, as glTF says, y is up, and the ground is at 0.

## What it tests

| Check | Refused if |
| --- | --- |
| `bones` | A bone of the rig is missing and the rig does not say who takes its points |
| `ties` | More than 24 edges of a mesh join points on bones that are three or more steps apart in the skeleton, and the original does not have it so |
| `like` | More than two points of a mesh are farther from where the original has them than 2 cm, plus 1.5 times their height above its surface at rest |
| `inside` | A limb is more than 2.5 cm deeper in the trunk or in another limb than in the original at the same moment, or deeper than 5 cm and not on the list of [known faults](#known-faults) |
| `ground` | Something is more than 2.5 cm deeper in the ground than in the original at the same moment |

**What is as bad as the original is not refused, but counted in one line.** The exception
is `inside`: an original may be wrong too, so there a depth of 5 cm needs a name on the
list. Without an original, what is more than 2.5 cm in the ground is reported and not
refused, because somebody who falls or sits may have to be there.

Every pose is tested: a figure at all keys of its clips, and at least twelve times a
second where the keys are farther apart and not stepped. A clip is compared with the clip of
the same name at the same second. What the original does between two keys of the figure is not
looked at, because a figure may have fewer keys or steps on purpose. Movements that the figure
has lost, or that end sooner, are reported.

How each works:

- **`like`.** For each point the tool finds the place on the original at rest that it
  belongs to: at most 2 cm away, facing the same way, in a mesh of the same name if there
  is one. Then the bones of that place move the point, and the result is compared with
  where the point really is. A figure may therefore have other points than its original.
  The inner side of cloth is left out. The line at the end says how many points could be
  compared. A mesh with more than 24 others is reported with the bones that hold them: they
  are the inner side of cloth, too far from the original, or inside out.
- **`ties`.** An edge counts if the bones that hold most of its two ends are three or more
  steps apart. The tool finds where both ends belong on the original. If the bones that hold most
  there are as far apart, the original has it so. Where two bones hold as much of a place, either
  of them may be the one. Where layers lie at one place, an end has the bones of each layer. If
  only some of them are so far apart, the middle of the edge decides: in one layer there, two bones
  so far apart have to hold more than a tenth each. Such layers may therefore be refused in a good
  figure whose edges are much longer than those of the original, or whose points hang nearly evenly
  on more than five bones.
- **Pieces that only touch in the original** may have grown together in the figure. `ties` does
  not find that if the piece on which the edges at the seam lie already hangs on the far bone by
  more than a tenth, or if the figure has no points where the two touch.
- **`inside`.** At rest the tool measures how thick the body is around each bone. In a
  pose it looks how far the points of a limb are below that surface. The fourth deepest
  place counts, so that a single one does not. Left out are the first half of a limb's first
  bone, which always lies at the trunk, the rest of it against the bone that the limb hangs
  on, and bones that are [`fine`](#the-rig). Bones with too few points around them, such as
  skin that is cut out below clothes, are reported as `not_measured`: nothing is tested
  against them. The head and what hangs on the last joint of a limb are not measured either.
- **The limits of `inside`** are the same for every size, and nothing is deeper in a limb than
  from its skin to its bone. Where that is less than 5 cm, as on a forearm, something in it is
  only found with an original.
- **Short legs** may bring a knee or a shin to the hips in a run or a fall. That is found like
  any other limb in the trunk. If it is meant to be so, it belongs on the list.
- **A mesh without bones** may have a shape for each moment (morph targets with stepped
  weights), such as cloth that another program has moved. It is compared too, also with such
  a mesh of the original. It has to stand where the bones rest. No bone holds its points. Those
  that belong to a place on bones are tested for `inside` as if these held them, and all of them
  for `like` and `ground`. `ties` leaves such a mesh out. If more than 16 of its corners are at
  exactly one place at rest and move apart later, such as the panels of a round cloth, only 16 of
  them are looked at, and `like` may refuse a point there that is right.

Compare clothes with their own original. Cloth is not tied like the skin below it: good
trousers can be 12 cm from where the skin of the lap would take them.

## The rig

A rig describes a kind of skeleton. Many bodies can share one.

```json
{
  "format": "tilewright.rig/1",
  "bones": [
    { "name": "hips" },
    { "name": "back", "parent": "hips" },
    { "name": "neck", "parent": "back" },
    { "name": "arm.l", "parent": "back" },
    { "name": "elbow.l", "parent": "arm.l" },
    { "name": "wrist.l", "parent": "elbow.l" },
    { "name": "finger.l", "parent": "wrist.l" },
    { "name": "finger.end.l", "parent": "finger.l" }
  ],
  "folds": { "finger.end.l": "finger.l" },
  "fine": ["finger.l"],
  "trunk": ["hips", "back", "neck"],
  "limbs": { "arm_l": ["arm.l", "elbow.l", "wrist.l"] }
}
```

| Key | |
| --- | --- |
| `bones` | At most 128, each after its parent |
| `folds` | Bones that a file may leave out, and which bone takes their points |
| `fine` | Bones of fingers and of held things. They touch everything, so `inside` leaves them out |
| `trunk` | The joints of the trunk, from the hips to the neck |
| `limbs` | At most 16, each with a name and its joints from the trunk outward |

`trunk` and `limbs` may be missing, and then `inside` tests nothing. Both name joints, at
most 16: the body is measured from each to the next, and what hangs on the last one belongs
to the limb too. Names are changed as in a [model file](MODELS.md#names): small letters, and
`_` for what a name cannot have. An unknown key is an error.

A bone of the figure that the rig does not name is counted as `unknown`. Points on it are
not tested for `ties` and `inside`.

## Known faults

Old art may have faults that somebody will repair later. A list gives each a name, so that
the figure passes until then and nothing new hides behind it:

```json
{
  "format": "tilewright.known-faults/1",
  "faults": [
    {
      "name": "thigh in the back",
      "repair": "2027-02-01, with the new way to sit",
      "between": ["leg_l", "trunk"],
      "movements": ["sit"],
      "cm": 9.4
    }
  ]
}
```

- `between` names two limbs, or a limb and `trunk`.
- `movements` can be left out if it is all of them.
- `cm` is how deep it is, as the tool printed it. Half a centimetre more is still the
  same fault, anything deeper is refused.
- A limb that is deeper than in the original is refused, whatever the list says.
- `repair` is for people. It stands in the report.
- A fault that is not there any more is reported, so that the list gets shorter. One that is
  deeper than the list says is still there.

The numbers differ from body to body, so each has a list of its own. At most 64 faults. A
finished file has its poses at slightly other moments than its original, and so slightly other
numbers. In a list for both, take the larger one. With an entry for each movement a small fault
cannot grow behind a large one.

## What it prints

One line for each fault, and one for all that is fine in a check. So a check can have both:
what `ok` says there is about the rest.

```text
check=bones bones=53 folded=12 unknown=0 result=ok
check=ties edges=29030 apart=0 result=ok
check=like compared=11670 of=11670 cm=0.5 result=ok
check=inside between=trunk,leg_l cm=9.4 at=back original_cm=9.4 movement=sit seconds=1.433 movements=sit why="too deep" result=refused
check=inside a_little=3 cm=4.1 result=ok
check=ground cm=1.2 result=ok
figure=person.glb metres=1.81 points=11670 movements=16 moments=870 result=refused
```

`metres` is how tall the figure is at rest. A finished file with a wrong `--scale` shows it
there.

`result` is `ok`, `reported`, `known` or `refused`. The command fails if anything is
refused, and also if it cannot compare at all, for instance if a bone rests more than half
a centimetre from where it rests in the original. `--report` writes the same as JSON,
`tilewright.compare-report/1`, with all lines under `lines`. The file must not exist yet.

## Limits

| | At most |
| --- | --- |
| Meshes, points and triangles of a figure | 256, 262,144 and 524,288 |
| Bones that hold a point | 8 |
| Shapes of a mesh that count at one key | 64 |
| Moments of all movements, and seconds of one | 16,384 and 3,600 |
| Points in all moments together, also those of the original at the figure's moments | 134,217,728 |

If so many triangles of the original lie at the same places that a search would take minutes, the
command stops with an error.
