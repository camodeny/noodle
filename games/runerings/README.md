# Rune Rings (Forge)

A playable vertical slice of Rune Rings, the radial "verb" magic system, built on Forge. You cast in a
painted meadow called the Painted Wilds. It has swaying grass, wishing trees, a pond, floating islands, blue
distance, fireflies and props to play with.

```sh
./forge run runerings            # desktop simulator, or a PC VR headset when an OpenXR runtime is active
./forge web runerings            # http://localhost:8080 (add ?emulate for an emulated Quest 3)
```

For wireless Quest testing, run `./forge web runerings --https` on a trusted Wi-Fi network. Open the printed address in Quest Browser on that network, confirm the address, accept the local certificate warning and press **Enter VR**.

For USB testing, run `./forge web runerings`, run `adb reverse tcp:8080 tcp:8080`, open
`http://localhost:8080` in the Quest Browser and press **Enter VR**.

## Casting

Two upright rings cross like an X seen from above. Reveal sits at the crown and Break at the base, and both
rings share them. Ten verbs sit around the rings:

| Ring 1 (right side swings away from you) | Ring 2 (right side swings toward you) | Shared |
|---|---|---|
| Create, Shape, Transform, Divide | Force, Bind, Animate, Influence | Reveal, Break |

1. **Hold the trigger.** The rings open where your hand is.
2. **Move your hand into a verb rune.** In VR the depth of the motion counts, so you can tell the two rings apart.
3. **Move into one of that verb's forms.** They appear on a flat ring.
4. **Keep going** to weave more verb › form pairs into the same spell, or **release the trigger to cast**.
5. **Your other hand aims.** On the desktop, the crosshair aims.

Aim at a creation and cast pairs to **edit** it. A pair that fails ("fizzles") discards the whole cast.
Six creations can be alive at once.

Pause on **Duplicate** and the count rises from 2 to 8. You feel a haptic tick for each copy. Move on to the
next verb to lock the count.

**Grip adjusts the last form.** After choosing Grow, Shrink, Plane, Compress, Orbit, Spin, Push, Pull, Line or
Lift, squeeze grip with the trigger still held and move the casting hand:

| Form | How to adjust it |
|---|---|
| Grow, Shrink, Plane, Compress, Orbit | Spread or close your hands |
| Spin | Twist your wrist |
| Push, Pull | Flick |
| Lift | Raise or lower your hand. Lowering it brings a platform down |
| Line | Draw a path; the copies follow it |

Release grip to keep weaving.

### What the verbs do

**On a creation** (start with Create, or aim at an existing creation):

| Verb | Forms |
|---|---|
| Create | **Stone** is hard and walkable. A loose stone sphere is a real rolling body. **Light** glows, **Water** and **Fire** are soft, and **Plant** grows leaves |
| Shape | **Plane** (slab), **Sphere**, **Wall**, **Ring**, **Line**. With several copies, Ring and Line arrange them |
| Transform | **Grow** and **Shrink** change size. **Harden** makes it walkable and **Soften** makes it ghostly. **Freeze** turns it to ice: hard and still |
| Divide | **Duplicate** (count 2–8), **Split** (doubles the pieces at a smaller size), **Scatter** |
| Force | **Lift** raises it, by 1.2 m or as adjusted. **Push** and **Pull** set it drifting along your aim. **Spin**, **Compress** |
| Bind | **Self**: it follows you. A Plane bound to you becomes a platform under your feet. **Target**: it rides the prop it was cast on. **Ground**: it hugs the meadow. **Together**: copies pack tight |
| Animate | **Orbit**, **Follow**, **Seek** (the nearest prop), **Wander**, **Repeat** (bob) |
| Influence | A field with a 4.5 m reach. **Attract** makes a gravity well, **Repel** pushes things away, **Slow** and **Accelerate** change their speed |
| Reveal (on its own) | **Properties** and **Connections** describe it. **Memory** lists its last edits. **Hidden** works too |
| Break | **Undo** steps back one edit. **Dispel** and **Shatter** must be cast on their own, and remove it (Shatter in a burst). **Sever** strips its bindings, motion and field |

**Without a creation**, the verbs act directly on what you aim at.

On a prop (crate, barrel, pebble):

| Verb | What it does to the prop |
|---|---|
| Force | **Lift**, **Push** and **Pull** launch it (Pull sends it toward you). **Spin** spins it. **Compress** gathers nearby props to it |
| Bind | **Self** tethers it to your aim; pull either trigger to throw it. **Target** pins it in the air for 20 s, which makes a stepping stone. **Ground** slams it down and pins it there. **Together** glues it to the nearest prop |
| Transform | **Grow** and **Shrink** change its size and mass. **Harden** makes it heavy, **Soften** makes it bouncy, and **Freeze** holds it for 6 s |
| Divide | **Duplicate** makes the counted number of copies. **Split** halves it. **Scatter** blasts the props around it outward |
| Animate | For 20 s the prop orbits you, follows you, seeks other props, wanders or bounces |
| Influence | The prop carries a field for 20 s. **Attract on a prop you then throw is a moving gravity well** |
| Break | **Shatter** breaks it into shards. **Dispel** and **Sever** free it of spells and joints |

At the world:

| Spell | Effect |
|---|---|
| Force › Pull at a rock, tree or the ground | **Grapple**: you zip there and mantle onto ledges up to 6 m above where you hit |
| Force › Lift | A leap |
| Force › Push | A shockwave |
| Force › Compress or Influence › Attract | Gathers the props near the aim point |
| Reveal at a runestone | Shows two recipes |
| Reveal › Hidden into open sky | Calls a starfall |

### Recipes

| Recipe | Spell |
|---|---|
| Flying platform | Create › Stone, Shape › Plane, Bind › Self. Then look down and cast Force › Lift on it. Squeeze grip and raise your hand to go higher, or lower it to come down. Walk and the platform flies with you |
| Wandering gravity well | Create › Light, Influence › Attract, Animate › Wander |
| Rolling boulders | Create › Stone, Transform › Grow, Divide › Duplicate (hold for the count) |
| Orbiting lanterns | Create › Light, Divide › Duplicate, Animate › Orbit, Bind › Self |
| Ice bridge | Create › Water, Shape › Line, Transform › Freeze, Transform › Grow |
| Grapple | Force › Pull at the lookout rock east of the glade |

Floating islands hang over the meadow. Ride a platform up to them.

## Controls

| Action | VR (Quest Touch) | Desktop simulator |
|---|---|---|
| Cast | Hold **trigger**, move the hand through the runes, release | Click to capture the mouse. Hold **LMB**, drag the mouse into runes, release |
| Aim | The other hand's pointer | The crosshair. Mouse-look pauses while casting; the arrow keys still turn |
| Adjust the last form | **Grip** on the casting hand while the trigger is held | **RMB** while LMB is held |
| Grab or throw a prop | **Grip** (near or by ray) | **RMB** |
| Move or turn | Left stick moves, right stick snap-turns, right stick forward teleports | **WASD**. **Space** floats you up, gravity brings you down |
| Spellbook | **B / Y** | **B** (or **R / G**, the simulated B and Y) |
| Reset the meadow | **Menu** | **Tab** |

**Grip conflicts.** While a hand is casting, its grip adjusts the spell. Forge's
`GrabSuppressed` component stops that hand from grabbing, and the hand stays suppressed until you let go of
grip after the cast. So a squeeze that adjusts a spell never picks up the crate under your aim. Your other
hand grabs as usual. A hand that is already holding something does not start a cast.

## Code

| File | What it holds |
|---|---|
| `src/spell.rs` | The vocabulary, ring geometry, picking and the weaving rules. Pure logic, unit tested |
| `src/cast.rs` | Opening the rings, gesture picking, grip adjustment, the Duplicate count, off-hand aim, the desktop cursor and drawing the rings |
| `src/weave.rs` | Creations. Kinematic bodies move by velocity, so they push props and carry you. Also loose stone bodies, fields and gravity wells, Reveal, and the reset |
| `src/direct.rs` | Spells with no creation: on props (tether, pins, clones, possession, prop fields) and at the world (grapple, leap, shockwave) |
| `src/player.rs` | Standing on the meadow and on hard creations, gravity, riding moving platforms, grapple motion |
| `src/world.rs` | The meadow: terrain, sky, sun, fog, trees, rocks, pond, islands, clouds, fireflies, props, runestones |
| `src/grass.rs` | ~25k grass blades and wildflowers in chunk meshes. `assets/shaders/grass.wgsl` sways them on the GPU |
| `src/text.rs` | Render-to-texture UI: the rune label atlas, the floating message panel and the spellbook, plus desktop overlays |
| `src/fx.rs` | Sparks, bursts and the inward spiral of gravity wells |

## Testing

```sh
cargo test -p runerings                     # weaving rules, ring geometry and picking

# Desktop simulator, scripted with real mouse gestures (tools/weave_script.py turns a scenario into FORGE_SCRIPT)
cargo build -p runerings && cd games/runerings
S=$(python3 tools/weave_script.py tools/scenarios/platform.txt | sed "s#SHOTS#/tmp#g")
BEVY_ASSET_ROOT=$PWD FORGE_SCRIPT="$S" ../../target/debug/runerings 2>&1 | grep "rune event"
#   scenarios: platform.txt, meadow.txt (rings, gravity well, stones, grapple), props.txt (direct spells,
#   grip/grab split, runestone, starfall, reset), creations.txt (edit/undo/memory/shatter, spellbook, reset)

# WebXR with an emulated Quest 3 (IWER): real trigger, hand and grip gestures in VR
./forge build-web runerings && (cd dist/runerings && python3 -m http.server 8766 &)
node games/runerings/tools/vrtest.mjs "http://localhost:8766/?emulate&stereo" /tmp/rr
```

The script tool's frame counts assume a vsynced 120 Hz display.

## Limitations

- **Not tested on a real headset.** WebXR was exercised only through IWER emulation in headless Chrome.
  Native OpenXR and Quest native builds were not run. Hand-gesture distances and the
  grip-adjust scales are first guesses and need tuning on hardware.
- **Performance is untuned.** The meadow uses ~25k grass blades (about 140k vertices), shadows and a dozen
  point lights. No Quest frame-rate measurement was done, and the release (`--release`) web build was not
  produced. Only the dev wasm was built.
- **No audio.** The original's synthesized sound was not ported.
- Text uses Bevy's built-in monospace font. Its glyphs are ASCII-only on the web, so the UI writes `>` and `-`
  where the original used `›` and `·`.
- In this slice the Moon Tide sky event is a short starfall. The original's outer gardens, puzzles and
  Blender models are not included.
- Platforms carry you by translation only, so spinning platforms move you without turning your view.
  Creations ride props by following them (`Bind › Target`), not through physics joints.
