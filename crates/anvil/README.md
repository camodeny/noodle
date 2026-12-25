# Anvil

A VR engine written from scratch for the Quest browser. No Bevy, wgpu, winit, wasm-bindgen or any other crate:
math, entities, physics, rendering, scenes, input and interactions are all in this folder.

```sh
./forge web anvil_sandbox        # play it, with live updates (add ?emulate to the URL for a pretend Quest 3)
./forge web anvil_billiards      # a pool table whose scoreboard goes red if the physics makes or loses momentum
cargo test -p anvil              # engine logic, a scripted grab and throw, and odd experiments (`torture*.rs`)
cd tools/webtest && npm i && node anvil-live.mjs   # edits code, a shader and a level during a VR session
node anvil-chaos.mjs             # late updates, broken levels, crashes, flailing hands (after ./forge build-web anvil_sandbox)
node anvil-billiards.mjs         # thousands of random shots under the momentum meter (after ./forge build-web anvil_billiards)
```

## How a frame works

1. `web/anvil/anvil.js` writes head, hands and buttons into one block of floats. The desktop simulator fills the same
   block, so the engine has a single input path.
2. Walking and turning, then grabbing and clicking, then your game's `update`.
3. Physics takes one step locked to the display rate, so there is no interpolation and no added latency. Then the player
   stands, falls or rides, on where things now are.
4. One forward pass draws both eyes with the same draw calls.

## Why it's quick

- **Multiview.** With WebXR Layers, both eyes are drawn at once straight into the compositor's texture with 4x MSAA
  resolved on-tile and foveation on. Browsers without it get one pass per eye.
- **Few draws.** All copies of a mesh are one instanced draw whatever their materials; static scenery is merged.
- **No post-processing.** Lighting, tone mapping and gamma are one shader, so the image never leaves tile memory.
- **Work only when needed.** The shadow map redraws only when a caster moves; resting bodies sleep.
- **Highest refresh rate it can hold.** Starts at the headset's maximum (up to 120 Hz) and steps down if frames drop.
  `?hz=90` sets a lower ceiling, which saves battery.
- **Physics four pairs at a time.** Contacts are solved in SIMD blocks of four pairs that share no moving body, and
  unchanged contacts are reused. `tools/webtest/anvil-step.mjs old.wasm new.wasm` compares two builds steadily.
- **Few calls.** About 150 WebGL calls for the sandbox.

## Measured (M1 Pro, headless Chrome, emulated Quest, 3360x1760)

Engine CPU time per frame. "4x slower CPU" is Chrome's throttling, a rough stand-in for a headset, not a headset.
Bevy is the optimised `--fast` build (no LTO). The stress level is 600 stacked bodies at rest and 400 pillars.

| | Forge on Bevy | Anvil |
|---|---|---|
| Sandbox | 3.5 ms | 0.1 ms |
| Sandbox, 4x slower CPU | 15.2 ms | 0.3 ms |
| Stress level | 14.7 ms | 0.4 ms |
| Stress level, 4x slower CPU | 77 ms | 4.5 ms |
| WebGL calls, sandbox | 4,253 | 151 |

With all 600 stress bodies awake and in contact, a frame costs about 1.3 ms (native build, same machine).

## Limits

`anvil_bench` raises one thing at a time until frames no longer fit. In a headset: `./forge web anvil_bench --https`,
open the address with `?bench` added, enter VR, and read the terminal. On a desktop: `tools/webtest/anvil-stress.mjs`.

Milliseconds per frame on an M1 Pro in an emulated Quest 3 at 1680x1760 per eye. CPU is slowed 4x; GPU is the Mac's
own, which is much faster than a Quest's, so read the GPU rows as shapes, not predictions.

| | amount | CPU, 4x slower | GPU (Mac) |
|---|---|---|---|
| Awake, touching physics boxes | 500 / 1,000 / 2,000 | 3.6 / 6.6 / 19 | small |
| Moving objects | 5,000 / 20,000 / 50,000 | 1.6 / 5.8 / 14.5 | 3.5 / 3.9 / 5.9 |
| Different meshes in view | 500 / 1,000 / 2,000 | 1.3 / 2.6 / 4.9 | 8.7 / 8.1 / 11.3 |
| Particles | 10,000 / 50,000 / 100,000 | 0.3 / 1.5 / 2.9 | 2.5 / 3.3 / 5.1 |
| Triangles per eye | 1M / 4M / 16M | small | 5.9 / 8.3 / 21 |
| Full-screen see-through layers | 20 / 80 / 160 | small | 6.9 / 12.6 / 47 |

Physics is the first CPU limit. Sleeping bodies cost almost nothing, so what counts is how many are moving at once.

## Physics

Units are metres, kilograms and seconds. A body is static, kinematic (moves by its velocity, pushes, is never pushed) or
dynamic. `engine.physics` works on body ids; `engine.body(e)`, `body_mut(e)`, `teleport(e, ..)` and `resize(e, ..)` find the
body of an entity.

```rust
// Shapes: Sphere, Capsule, cuboid, cylinder, ellipsoid, and a landscape of heights (static or kinematic only).
let ground = Shape::heights(samples, 201, 1.0); // 201 to a row, 1 m apart, centred on the body
engine.attach_body(land, &Body::fixed(ground));
engine.attach_body(e, &Body::dynamic(Shape::cylinder(0.3, 0.6)).mass(4.0).friction(0.7).bounce(0.15).gravity(0.5).drag(0.1, 0.5));
engine.attach_body(zone, &Body::kinematic(Shape::Sphere(1.0)).sensor()); // seen by queries, felt by nothing

// Everything can change in play. `body_mut` wakes a body; so do all of these.
engine.body_mut(e).unwrap().vel = vec3(0.0, 5.0, 0.0);      // also ang, gravity, drag, spin_drag, friction, restitution
physics.set_mass(id, 12.0);
physics.set_kind(id, BodyKind::Kinematic);                  // freeze it in place; Dynamic lets go
physics.set_sensor(id, true);
engine.resize(e, Vec3::splat(1.4));                         // looks and body; the mass stays

// Take a kinematic body somewhere over the coming frame, carrying what stands on it. It stops when the calls do.
physics.move_to(platform, pos, rot);

// Welds hold two bodies exactly as they are. They may be cut at any time, and go when either body does.
let weld = physics.weld(a, b);
physics.unweld(weld);
physics.unweld_all(a);
let welded = physics.joints().iter().any(|j| j.a == a || j.b == a);

// Queries return body, entity, distance, point and normal. They see sensors too, unless `keep` says no.
let solid = |b: &BodyState| !b.is_sensor() && !b.is_held();
physics.raycast_where(eye, dir, 70.0, solid);
physics.sweep(&Shape::Sphere(0.2), from, Quat::IDENTITY, dir, 5.0, solid); // push a shape along
physics.overlap(&shape, pos, rot, solid);                   // everything in this space
physics.touching(zone, |b| b.kind == BodyKind::Dynamic);    // what a sensor senses
physics.near(point, 0.5, solid);                            // nearest first
```

A landscape's squares are each cut from their +X corner to their +Z corner; draw the mesh the same way and it fits exactly.
Its size costs nothing: rays and bodies only look at the squares under them.

## The player

The rig, `engine.input.rig`, is the play space; move it to move the player. The engine walks, snap-turns and teleports it, and
each can be turned off. By default it stays at whatever height it is put. `on_foot` gives the player gravity:

```rust
engine.player.on_foot = true;            // stand on static and kinematic bodies, fall off them, ride moving ones
engine.player.leap(2.5);                 // metres up
engine.player.glide_to(ledge, 0.8);      // fly the feet to a spot in 0.8 s, for ropes and climbing
engine.player.walk = false;              // also turn, teleport
engine.player.grounded;                  // also standing_on, rise (speed upwards), velocity, gliding()
physics.body_mut(id).footing = Footing::Holds; // for a platform that follows the player: hold them up, don't carry them
```

This runs after physics, so a platform, its rider and what they hold move together. What a hand lets go of keeps the
player's speed. Turning platforms carry the player round but never turn the view. Walls don't stop the player.

Hands: `engine.can_grab[side as usize] = false` keeps a hand from picking things up while the grip means something else (it
keeps what it holds), `engine.focus(side)` says what it touches and points at, `engine.show_lasers` hides the pointing rays,
and `engine.haptic(side, strength, seconds)` buzzes. `hand.velocity` and `hand.angular` are smoothed for throwing.

On the desktop, the mouse looks and is trigger (left) and grip (right), the wheel moves the hand, WASD walks, Space and Ctrl
float, arrow keys look, E and R (or B) are A and B, F and G are X and Y, Z and X are the left trigger and grip, and Tab is
menu. Set `engine.input.take_mouse` to steer something else with the mouse: the view and the hand hold still, and
`engine.input.mouse` has its movement and wheel.

## Not here yet

Textures, glTF models, see-through materials (particles only), text, skinned animation, triangle-mesh colliders (only grids of
heights), hinges and other joints that move (only welds), walls that stop the player, a native Quest build, and anything that
has only been seen on a real headset.
