# Particle effects

An effect is data: up to eight *emitters*, each a source of particles that all
behave alike, such as the flames, the smoke and the embers of one fire. The
renderer has no list of effects and names none; consumers bring their own.

`tilewright-render-world` holds the data (`EffectSpec`), checks it
(`Effect::new`) and works out the particles of any moment
(`Effect::particles`). It draws nothing yet and reads no files: a consumer
fills `EffectSpec`. The file format below is what the readers to come accept,
and its rules are the ones `Effect::new` enforces.

## Nothing is remembered

Which particles there are, and where, follows from the effect, its seed and
the clock alone. No frame depends on the one before. So any moment can be
asked for directly, in any order: a timeline can be dragged, a page that was
hidden catches up at once, and a test repeats to the bit.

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
start. Emitters are drawn in the order of the list.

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

## Using one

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
  particles, in the same places.
- `most_particles` bounds what an effect can ever show at once, for budgets.

Things to know when making effects:

- Colours add up to 255 at most, so many bright particles with `shine` 1 in one
  spot burn out to flat white. Fewer and fainter ones, drawn after the smoke,
  keep their colour.
- A `flake` under about 6 pixels on the screen is drawn faint. Use `spot` for
  small snow.
- Particles do not notice walls.
- The moments of landing and of rest after a bounce are found to within a
  hundredth of a millisecond.
- Births are exact up to 2^56 milliseconds after the start, two million years.
