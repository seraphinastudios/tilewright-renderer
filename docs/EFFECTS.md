# Particle effects

An effect is data: up to eight *emitters*, each a source of particles that all
behave alike, such as the flames, the smoke and the embers of one fire. The
renderer has no list of effects and names none; consumers bring their own.

`tilewright-render-world` holds the data (`EffectSpec`), checks it
(`Effect::new`), works out the particles of any moment (`Effect::particles`)
and shows [effects in a world](#in-a-world). It reads no files: a consumer
fills `EffectSpec`. The [browser package](WEB.md#particle-effects) reads the
file format below, whose rules are the ones `Effect::new` enforces.

## Nothing is remembered

Which particles there are, and where, follows from the effect, its seed and
the clock alone. No frame depends on the one before. So any moment can be
asked for directly, in any order: a timeline can be dragged, a page that was
hidden catches up at once, and a test repeats to the bit.

Only an effect that [moves in a world](#in-a-world) has a past: where it was
while its particles were born, and no longer than the longest of them lives. To
show an earlier moment of it, set it again and send its moves again.

For one emitter at one clock:

1. **Who is alive.** With births at an even pace, particle `i` is born at the
   first whole millisecond that is not before `i / per_second` seconds. Whole
   numbers give the few `i` that can still live, so an effect that has run for
   a year costs as much as one that has just started.
2. **Its luck.** SplitMix64 turns the seed, the emitter's number and `i` into
   the numbers that choose its life, direction, speed and the rest.
3. **Its way.** `speed * t / (1 + drag * t)` along the ground and upwards, a
   fall that ends in an even speed, sway made of parabolas, and a turn around
   the middle.
4. **Its look.** Size, colour and shine come from tables of 64 entries, made
   once when the effect is checked, and run straight from one to the next.

Only `+`, `-`, `*`, `/`, square roots, rounding down and whole numbers are
used, which native code and WebAssembly compute alike. A test pins the bits.

## The file

`tilewright.effect/1` is plain JSON. Places are in tiles, heights and sizes in
art pixels, times in milliseconds. A pair is the least and the most; each
particle gets a value between them.

```json
{ "format": "tilewright.effect/1", "name": "fire", "still": 400,
  "emitters": [
    { "name": "flames", "births": { "per_second": 60 }, "life": [500, 900],
      "from": { "disc": 0.18 }, "rise": [30, 52],
      "sway": { "tiles": 0.06, "per_second": 1.7 },
      "size": [[0, 7], [0.3, 11], [1, 2]], "shine": [[0, 1], [1, 0.8]],
      "color": [[0, "#ffd26e00"], [0.1, "#ffbe50b3"], [0.5, "#ff60188c"], [1, "#78140800"]] },
    { "name": "smoke", "births": { "per_second": 8 }, "life": [1200, 2000],
      "from": { "disc": 0.12 }, "height": 22, "rise": [22, 34],
      "sway": { "tiles": 0.15, "per_second": 0.5 }, "lit": true,
      "size": [[0, 8], [1, 22]], "shine": [[0, 0]],
      "color": [[0, "#5a504c00"], [0.3, "#504c4a38"], [1, "#3c3c3e00"]] } ] }
```

`still` is the moment to show when motion is turned off, counted from the
start. It is needed: at 0, an effect that goes on has hardly begun, and would
be all but gone for people who ask for less motion. Emitters are drawn in the
order of the list.

| Field | Meaning | Limits | When left out |
| --- | --- | --- | --- |
| `births` | `{ "per_second": n }` with `after` and `lasts`, or `{ "burst": n }` with `after` | 4,096 alive at once; 0.001 to 256,000 a second, in steps of 0.001; `lasts` from 1 | needed |
| `life` | shortest and longest | 16 to 20,000 | needed |
| `from` | `"point"`, `{ "disc": r }`, `{ "ring": r }`, `{ "line": [x, y, height] }` from the effect's place to there, or `"between"`: the line between the two points of its place | 16 tiles, 4,096 px | `"point"` |
| `height` | how far above the effect's place they start | 0 to 4,096 | 0 |
| `out` | speed along the ground, away from the middle; below 0 inwards | -64 to 64 tiles a second | 0 |
| `aim` | `{ "toward": [x, y], "spread": part of a full turn }`: `out` goes there instead | not both 0; spread 0 to 1 | all around |
| `rise` | speed upwards | -4,096 to 4,096 px a second | 0 |
| `pull` | falling | 0 to 4,096 px a second squared; below 0.000000001 it counts as 0 | 0 |
| `drag` | slowing down | 0 to 64 | 0 |
| `sway` | `{ "tiles": how far, "per_second": how often }` | 16 tiles, 16 a second | none |
| `spin` | turns a second around the middle | -16 to 16 | 0 |
| `ground` | on reaching the ground: `"end"`, `"stay"`, or `{ "bounce": part of the speed }` once | 0 to 1 | `"end"` |
| `shape` | `"spot"`, `"ring"`, `{ "streak": times longer than wide }`, `"flake"`, or `{ "art": "name", "frames": n }` with `millis` for each frame | 1 to 64; a name of a to z, 0 to 9 and _; 1 to 1,024 frames; `millis` from 1 | `"spot"` |
| `size` | `[part of life, pixels]` points; a streak's length | 0 to 255 px, 8 points | needed |
| `color` | `[part of life, "#rrggbbaa"]` points | 8 points | needed |
| `shine` | `[part of life, 0 to 1]` points: 1 adds light, 0 covers | 8 points | 0 |
| `lit` | takes the light of the world, as smoke does | | false |
| `flat` | lies on the ground | | false |
| `carried` | moves along the ground with what the effect hangs on, instead of staying where it was born | | false |

Points come in order of time. Values run straight from one to the next, and
stay level before the first and after the last.

An effect that breaks a rule is refused with the emitter and the field:
`emitters[1].life: the least is more than the most`.

`area`, `trail`, `then` and an effect's own `light` are planned and not in the
data yet.

## In a world

`WorldView::effects` holds up to 1,024 `PlacedEffect`s, each under a number of
its own. A kept world takes them in `WorldUpdate::effects`:

```rust
update.effects.insert(7, Some(Arc::new(PlacedEffect {
    level: 1,
    layer_rank: 3,
    start_millis: clock,
    seed: 7,
    ..PlacedEffect::new(fire, EffectPoint { tile: [4.5, 4.5], height: 0.0 })
})));
```

`WorldUpdate::effect_ends` ends one softly at a clock: nothing more is born, and
once the rest has lived out the world forgets it. `None` for its number takes it
away at once. Others that are over count until they are taken away, and an update
that would make more than 1,024 is refused. Effects never make a kept world sort
again. Particles cannot be picked, and leave the picking of what is behind them
alone.

**Height.** An effect starts from the drawn ground under its place. All its
heights count from there, wherever its particles drift.

**Moving.** `WorldUpdate::effect_moves` takes an effect elsewhere:

```rust
let step = EffectMove { tile: [4.7, 4.5], ..EffectMove::default() };
update.effect_moves.insert(7, step);
```

- It is there from the clock of that frame on. What burns stays where it was
  born, at the height it had there and on that level and surface; `carried`
  particles come along. Between two moves the effect went straight, at an even
  pace, from where the last frame showed it. So a page that moves an effect in
  each frame gets a trail without gaps, and one that stood still for a while
  does not smear it.
- `height` can change with each step: a shot in an arc or a falling rock leaves
  its trail in the air.
- With `jump`, and always with a step to another level or surface, nothing is
  born on the way between.
- Moves of numbers that the world does not hold do nothing. An effect that is set
  again starts without a past.
- Flames on a level or a surface that is taken away go with it, and so does an
  effect there that `effect_ends` ended. One that goes on has to be moved or taken
  away first, or the update is refused. A cutaway counts
  the effect where it is now, and its flames with it.
- The way is part of the `PlacedEffect`, as `EffectWay`, for as long as its
  longest particle lives, and in at most 62 steps. If there are more, those close
  together become one, so flames of 2 seconds may move by a few hundredths of a
  tile where the way turns sharply. A consumer without a kept world calls
  `PlacedEffect::go` itself.
- If the clock goes back, what came later is forgotten.
- `still` effects have no trail.

**Order.** A particle belongs to the tile it is over, on its effect's level and
surface.

- What stands on the tiles behind is behind it, and what stands on the tiles in
  front is in front of it, however high it flies.
- On its own tile it goes by `layer_rank` and `sub_layer`, as objects do. Of
  things with the same two, a particle behind the middle of the tile draws
  before them and the others after. So a fire around somebody's feet is on both
  sides of them if it has their rank. The rank of a new `PlacedEffect` is 0,
  which is behind everybody on the tile. The second copy of a `double_draw`
  object covers particles on its tile, as it covers other objects.
- Whoever walks is drawn by the tile their feet are on. Within one tile of an effect
  that has moved, particles are therefore behind or before its own place instead of the
  middle of the tile. So what burns behind somebody's feet does not flicker over
  them on the way. Move the effect to the very point the feet are on. Where such
  a particle is between the feet and what stands on a tile right beside theirs, it
  can be on the wrong side of that: the feet come first.
- Art over several tiles that draws in [strips](ARCHITECTURE.md) is behind or in
  front strip by strip, each on its own tile. A fire at the rear end of a long
  table is over the table if its rank is higher, and behind somebody who stands
  beside that end. It goes past every strip of the table that its tile's
  particles touch, so a wide glow on a table may also draw over somebody beside
  the nearer ones.
- Two effects on one tile keep their order whether somebody stands there or
  not, and however wide their particles are: by rank, then the one farther back
  first. Each draws whole, unless something of its rank stands there. Under a
  deck or behind a bank there is an exception, below.
- Ground that rises in front of it, such as a bank, covers it as far as it is
  lower, whatever its rank. A deck, or the floor of another level, covers what
  is under it. What rises to a deck or a floor from below ends there, unless a
  cutaway opened it, and so does what comes from above it and sinks to it, such
  as snow. With `cut_at_floors`, a floor also covers what is close under it on the
  tile of a lamp, a stove or a table of lower rank. Without it,
  such flames show over the floor, as that art does. With `cut_at_floors`, what
  stands under a floor also does not get in the way of a wide glow on the floor.
  Without it, it does.
- `flat` particles are under everything that stands on their tile, standing
  particles too.

**Over everything.** `PlacedEffect::over` puts an effect in front of all of its
world: of every level, and of the copies that
[show through](SCENE.md#showing-through). It is for weather: thousands of drops all
over the view, where nobody sees which of them is behind whom. The interface still
draws over it.

- Nothing looks for places between things for them, and with no other effects in
  view nothing of that is worked out at all. All without pictures draw in one go.
  Pictures cost one more for each change of texture.
- Among themselves they go by `layer_rank` and `sub_layer`, whatever tile they are
  on, and then from the back to the front as above. All others are behind them,
  also those of a higher rank on the same tile.
- `flat` ones are over everybody too, but under all others that are `over`,
  whatever their rank. Only a search would tell who stands on them. For rings of
  rain that people cover, put a second effect there without `over`.
- No deck, floor or bank covers or ends them, though they still start from the
  ground, deck or floor that their effect is on. Rain also shows on people under a
  roof. So give the tiles under one no such effect, and mind how far the drops of
  those beside it reach.
- Sight, a cutaway, light, `importance`, the limits below, `effect_style` and moves
  are as for all effects. A step does not change `over`; set the effect again.

**Sight.** Particles show only over tiles that are `Visible` in the fog of
their level. A cutaway takes the effects of the levels it opens along, and those
marked `overhead` on its own, over what it cut and one tile around.

**Light.** `lit` particles take the light of the point of the ground they are
over, at their height. Others shine by themselves. The light that only
[tops of walls](ARCHITECTURE.md) get is not for particles: over a wall in the
shade, smoke is as dark as a person there.

**Too many.** A scene draws at most 32,768 particles. If the effects in view ask
for more, those with the highest `importance` get theirs first, and of equal
ones the nearest to the camera's centre. The one that does not fit whole gets
thinner. An effect whose pixels or pictures are past the scene's limits is left
out. Neither is an error, and the same view always gives the same picture.

**Pictures.** `PlacedEffect::art` gives the texture and the frames for each
name that `art` shapes use. A name without enough frames is an invalid view.

`WorldView::effect_style` holds for all effects:

- `amount` thins them, as below.
- `still` is for people who ask for less motion. Each effect shows its `still`
  moment and does not move. One that ends by itself fades from there over its
  length; one that is told to end fades over its longest life. An effect that
  should not show at all then, such as a flash, has a `still` at which it has no
  particles, or is left out by the consumer.

Limits to know:

- Particles do not notice walls. A blast beside one can show on the other side,
  if that side is in sight.
- In isometric views, ground further in front draws over what stands behind it.
  Particles low over the ground go past it, all over one tile as far as the
  widest of them, but not past somebody who stands on that tile, or in front
  where they touch. A wide `flat` ring around somebody's feet is therefore cut off
  a tile ahead. Make wide rings of many small spots.
- The order by rank, and `flat` under standing ones, holds over one tile. In
  isometric views a particle wider than about half a tile can draw over a small
  one on the next tile in front as long as nobody stands there, and one wider
  than a tile often does.
- In isometric views each particle is behind or before a deck or a bank by
  itself. Where one covers a tall particle and not a `flat` one on the same tile,
  the `flat` one draws over the tall one.
- Ground more than eight tiles in front covers nothing by its height. In
  isometric views a standing particle wider than about one and a half tiles can
  draw over a bank right beside it, and one wider than two over one farther
  aside; `flat` ones do so from about two and a half tiles on.
- What a floor cuts draws its last art pixel right before the floor. A fire
  behind it that the floor itself does not cover may show over that one row.
- With `cut_at_floors`, a floor goes before rank. Where a particle on a lamp or a
  table touches the floor above with its upper edge, all of it is under the floor,
  and so behind the lamp, or behind the strips of the table that draw after that
  floor. These then cover the lower part of a wide glow or of a flame that rises.
- Beside a table that is long along x, a fire wide enough to touch two of its strips
  draws over somebody of the table's own rank right beside the fire's tile. Give
  such tables a lower rank than people.
- What large art has below the front edges of its footprint, such as a picture
  with a level lower edge, draws with its front strip, and so may cover the lower
  part of a fire beside it or on it. Art that follows those edges has nothing
  there.
- A particle is left out only while it is over the deck or the floor it came to.
  One that drifts past the edge shows again beside it.

## Working one out

```rust
let effect = Effect::new(&spec)?;
let moment = EffectMoment {
    clock_millis,
    start_millis,
    end_millis: None,
    seed,
    amount: 1.0,
};
effect.particles(&moment, |clock| place_at(clock), |particle| draw(particle));
```

- `place_at` says where the effect was at a clock since its start. Particles
  that are not `carried` stay where it was at their birth, so a moving fire
  leaves its flames behind.
- A place may have a second point (`EffectPlace::to`), such as the tip of a
  blade whose hilt is the first. Particles `from` `"between"` start anywhere on
  the line between them, as it is at their birth: a swung blade leaves flames
  along its whole way. Without a second point they start at the one.
- `carried` particles keep the height of their birth, whatever the effect does
  then, so their landing does not move. Those that can never come down, with no
  `pull` and no `rise` below 0, also go up and down with it, like a ring of
  light around something that flies.
- `end_millis` ends an effect softly: nothing more is born, and what is there
  lives out. `longest_life_millis` later it is empty.
- `length_millis` is how long an effect lasts that ends by itself.
- `amount` thins an effect. Every particle has a fixed number and shows when
  that is below the amount, so a smaller amount shows a part of the same
  particles, in the same places. The first particle of a burst shows with any
  amount above 0, so that no hit goes without a sign.
- `most_particles` bounds what an effect can ever show at once, for budgets.

Things to know when making effects:

- Colours add up to 255 at most, so many bright particles with `shine` 1 in one
  spot burn out to flat white. Fewer and fainter ones, drawn after the smoke,
  keep their colour.
- A `flake` under about 6 pixels on the screen is drawn faint. Use `spot` for
  small snow.
- The moments of landing and of rest after a bounce are found to within a
  hundredth of a millisecond.
- Births are exact up to 2^56 milliseconds after the start, two million years.
