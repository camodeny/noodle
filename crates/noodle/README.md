# Noodle

A VR engine written from scratch for the Quest browser. No Bevy, wgpu, winit, wasm-bindgen or any other crate:
math, entities, physics, rendering, scenes, input and interactions are all in this folder.

```sh
./noodle web noodle_sandbox        # play it, with live updates (add ?emulate to the URL for a pretend Quest 3)
./noodle web noodle_billiards      # a pool table whose scoreboard goes red if the physics makes or loses momentum
./noodle web noodle_gallery        # one of everything the renderer can do
cargo test -p noodle              # engine logic, a scripted grab and throw, and odd experiments (`torture*.rs`)
cd tools/webtest && npm i && node noodle-live.mjs   # edits code, a shader and a level during a VR session
node noodle-chaos.mjs             # late updates, broken levels, crashes, flailing hands (after ./noodle build-web noodle_sandbox)
node noodle-billiards.mjs         # thousands of random shots under the momentum meter (after ./noodle build-web noodle_billiards)
node noodle-paint.mjs <url of noodle_gallery> /tmp/look   # the painted looks next to three.js r128's, and their difference
node noodle-live-paint.mjs        # edits pictures, looks and models while the gallery runs
```

## How a frame works

1. `web/noodle/noodle.js` writes head, hands and buttons into one block of floats. The desktop simulator fills the same
   block, so the engine has a single input path.
2. Walking and turning, then grabbing and clicking, then your game's `update`.
3. Physics takes one step locked to the display rate, so there is no interpolation and no added latency. Then the player
   stands, falls or rides, on where things now are, and your game's `after_physics` (optional) draws what goes with their hands.
4. One forward pass draws both eyes with the same draw calls.

## Why it's quick

- **Multiview.** With WebXR Layers, both eyes are drawn at once straight into the compositor's texture with 4x MSAA
  resolved on-tile and foveation on. Browsers without it get one pass per eye.
- **Few draws.** All copies of a mesh are one instanced draw whatever their materials; static scenery is merged. Painted
  things that stand still cost two WebGL calls each, because the GPU is only told what changed.
- **No post-processing.** Lighting, tone mapping and gamma are one shader, so the image never leaves tile memory.
- **Work only when needed.** The shadow map redraws only when a caster moves (30 times a second if one sways); resting
  bodies sleep.
- **No hitches.** Shaders compile in the background, the headset's versions too, before you put it on.
- **Resolution that gives way before frames do.** When the graphics chip can't keep up, the picture gets up to a quarter smaller
  each way, a little at a time, and sharp again once there is room. `leastScale` in `startNoodle` is the limit; 1 turns it off.
- **VR fades in.** Graphics drivers stumble over every shader the first time it is used in VR. That happens behind black, until
  frames come steadily: half a second to a second and a half. `fadeIn` in `startNoodle` is how long the fade takes; 0 turns it off.
- **Highest refresh rate it can hold.** Up to 120 Hz, but no more than 90 while meshes are still being simplified. It steps down if
  a softer picture isn't enough, and tries the next rate up after a while without trouble.
- **Nothing for the first time in the middle of a game.** The headset's shaders are ready before the loading screen goes, and are
  warmed up one a frame, and canvases that change are painted
  between frames, one at a time.
  `?hz=90` sets a lower ceiling, which saves battery.
- **Physics four pairs at a time.** Contacts are solved in SIMD blocks of four pairs that share no moving body, and
  unchanged contacts are reused. `tools/webtest/noodle-step.mjs old.wasm new.wasm` compares two builds steadily.
- **Few calls.** About 150 WebGL calls for the sandbox.

## On a Quest 3

Measured in VR over USB with `tools/webtest/quest.mjs` (Quest Browser 158, multiview with 4x MSAA, full resolution, 120 Hz).
The sandbox, billiards and the gallery hold 120 fps with 0.3 to 0.4 ms of engine time a frame. What `noodle_bench` got to:

| | about 120 fps up to | then |
|---|---|---|
| Triangles in the scene, of detailed meshes | 80M, the most tried | |
| Triangles drawn, with `render.detail` at 0 | 1M | 2M: 92 fps |
| Moving objects | 20,000 | 50,000: 70 fps |
| Different meshes in view | 500 | 1,000: 114 fps, 2,000: 67 fps |
| The same, painted and still | 500 | 1,000: 115 fps, 2,000: 66 fps |
| Awake, touching physics boxes | 500 | 1,000: 109 fps, 2,000: 96 fps, 4,000: 22 fps |
| Particles | 100,000 | not tried |
| Full-screen see-through layers | 40 | 80: 85 fps |

The graphics chip gives out first in all of these but physics.

## Measured (M1 Pro, headless Chrome, emulated Quest, 3360x1760)

Engine CPU time per frame. "4x slower CPU" is Chrome's throttling, a rough stand-in for a headset, not a headset.
Forge was this repo's first engine, since removed (its last version is commit 620d1b8). Bevy is the optimised `--fast` build (no LTO). The stress level is 600 stacked bodies at rest and 400 pillars.

| | Forge on Bevy | Noodle |
|---|---|---|
| Sandbox | 3.5 ms | 0.1 ms |
| Sandbox, 4x slower CPU | 15.2 ms | 0.3 ms |
| Stress level | 14.7 ms | 0.4 ms |
| Stress level, 4x slower CPU | 77 ms | 4.5 ms |
| WebGL calls, sandbox | 4,253 | 151 |

With all 600 stress bodies awake and in contact, a frame costs about 1.3 ms (native build, same machine).

## Limits

`noodle_bench` raises one thing at a time until frames no longer fit. In a headset: `./noodle web noodle_bench --https`,
open the address with `?bench` added, enter VR, and read the terminal. On a desktop: `tools/webtest/noodle-stress.mjs`.

Milliseconds per frame on an M1 Pro in an emulated Quest 3 at 1680x1760 per eye. CPU is slowed 4x; GPU is the Mac's
own, which is much faster than a Quest's, so read the GPU rows as shapes, not predictions.

| | amount | CPU, 4x slower | GPU (Mac) |
|---|---|---|---|
| Awake, touching physics boxes | 500 / 1,000 / 2,000 | 3.6 / 6.6 / 19 | small |
| Moving objects | 5,000 / 20,000 / 50,000 | 1.6 / 5.8 / 14.5 | 3.5 / 3.9 / 5.9 |
| Different meshes in view | 500 / 1,000 / 2,000 | 1.3 / 2.6 / 4.9 | 8.7 / 8.1 / 11.3 |
| The same, painted and still | 500 / 1,000 / 2,000 | 0.9 / 1.7 / 3.1 | 2.6 / 3.0 / 2.5 |
| Particles | 10,000 / 50,000 / 100,000 | 0.3 / 1.5 / 2.9 | 2.5 / 3.3 / 5.1 |
| Triangles per eye | 1M / 4M / 16M | small | 5.9 / 8.3 / 21 |
| Full-screen see-through layers | 20 / 80 / 160 | small | 6.9 / 12.6 / 47 |

Physics is the first CPU limit. Sleeping bodies cost almost nothing, so what counts is how many are moving at once.

## Detail

A Quest 3 sets up about one triangle per clock tick, whatever its size and whatever the shaders: 3.5 ms for each million per eye,
even out of sight. So the engine avoids sending those that show nothing. Every mesh of 256 triangles or more is cut into patches
of up to 2,048, and each patch gets simpler versions of itself (`detail.rs`). Every frame, each patch in sight is drawn with the
simplest version that nowhere looks more than `render.detail` pixels off: 1 to begin with, 0 for every triangle always.

- It happens by itself for meshes from `add_mesh` and `add_painted`, in the background, on two cores of their own. Until a mesh is
  done it is drawn whole. When all are, the headset goes to its highest refresh rate. `replace_painted` meshes, swarms and meshes with `bounds` of their own are always drawn whole.
- Vertices stay as they are, so shaders, wind and pictures work the same on every version.
- Cards of grass and leaves can't be simplified: they are two triangles each already. They only get skipped out of sight.
- One mesh drawn many times has one level for each copy, not for each patch.

## Two ways to draw

A `Model` is lit like the real thing: `Material` with metal and roughness, point lights, tone mapping. A `Painted` thing is
artwork: it wears a `Look`, whose colours are screen colours, lit and blended as they are, the way three.js r128 did without
colour management (`noodle-paint.mjs` finds 99% of pixels within 2 of 255 steps). Both share the picture, its depth and its
shadows, so a game can mix them. `games/noodle_gallery` has a working example of everything below.

```rust
let render = &mut engine.render;
let grass = render.load_texture("textures/grass.png", Wrap::Clamp);           // PNG or JPG, with mipmaps
let look = render.add_look(Look::unlit().texture(grass).cutout(0.38).swaying(Sway::MEADOW));
let mesh = render.add_painted(&Mesh::plane(0.6, 0.4));                        // any size; replace_painted, remove_painted
engine.world.spawn((Transform::xyz(0.0, 0.2, -2.0), Painted::new(mesh, look).tint(hex(0xffdc67))));
```

**Big textures.** `node tools/ktx2.mjs stuff.ktx2 6x6 a.png b.png ..` packs pictures into ASTC blocks, which stay packed on the graphics
chip: 42 materials of 1024x1024 take 26 MB instead of 235. Load it like any picture, with `load_texture_array` if it has layers.
Every headset reads ASTC, and so do Macs with Apple chips; most other desktops don't.

Make one look for each kind of surface, not for each object. Things with the same mesh and look are one draw, whatever their
`tint`, `glow` (light one up), `uv` (which part of the picture) and `extra` (yours, for your own shader).

**Looks.** `Look::toon(rim)`, `lambert()`, `unlit()`; then `.color(..)`, `.glow(..)`, `.texture(..)`, `.blend(Blend::Alpha)` (or
`Add`, `Premultiplied`, `Cutout(alpha)`), `.cutout(alpha)` for cards of leaves, `.double_sided()`, `.swaying(..)`, `.no_fog()`,
`.unshaded()` (shade doesn't fall on it), `.on_top()`. Change one later with `render.look_mut(id)`.

**Daylight.** `render.paint_sky` is the light, shade, haze, fog and wind of all of them, and `paint_sky.lamp` one light for flashes; `render.env.sun_dir` is where the sun is.
`render.shadows` sets the shadow map's size and how much ground it covers. `render.dome` puts a painted sky behind everything:

```rust
let sky = SkyDome { turn_offset: 0.4, ..SkyDome::new(render.load_texture("textures/sky.jpg", Wrap::Clamp)) };
let dome = render.add_look(sky.look());
render.dome = Some(dome);
render.look_mut(dome).uniforms = SkyDome { event: 0.5, ..sky }.uniforms().to_vec();       // changed later
```

**Shadows.** Solid looks cast them. `.casts(Casts::Yes)` makes a cut-out cast one too, in the shape of its picture and swaying
with it. `Casts::Only` is a stand-in that only the sun sees, `Casts::No` casts none. Looks with your own shader cast none
unless you say `Yes`; add `.moving()` to the look if the shader moves them.

**Order.** Solid, then cut-out, then the sky, then see-through things from far to near, then lines and particles. `.order(n)`
overrides distance: higher is later. Use it for signs, and for big see-through meshes, whose distance means little.

**Showing and hiding.** `Painted::shown` for one thing; for many, a group, which can also depend on distance:

```rust
let village = render.add_group(Group { shown: true, near: Some((centre, 40.0)) });
engine.world.spawn((at, Painted::new(mesh, look).group(village)));
render.group_mut(village).shown = false;
```

**Merged scenery.** Pieces that never move belong in one mesh per patch of ground:

```rust
let mut meadow = Scenery::new(24.0);                                   // 24 m patches; 0 for one mesh
meadow.add(&stone, &at, hex(0xa4927c));
meadow.plant(&card, &at, tint, Flex::Height(1.0), 0.0);                // sways, if the look does
meadow.spawn(engine, Painted::new(MeshId::NONE, look));
```

`Mesh::merge` does the same by hand. Vertex colours are screen colours (`pack_shade`), (0, 0) in `uv` is the picture's top left,
and `Mesh::data` holds three more numbers-by-four for each vertex. `engine.render.add_mesh` is for `Model`s: adding one uploads
all of them again, so do that at the start.

**Models.** `.glb` files, read whole:

```rust
engine.assets.load("models/village.glb");                              // in `new`
// In `update`, once `engine.assets.get(path)` has it. `engine.assets.arrived` lists it again when the file is saved.
let village = Models::read(engine.assets.get("models/village.glb").unwrap(), Colors::Linear)?;
meadow.add(village.get("House").unwrap(), &at, Vec3::ONE);
```

`Colors::Screen` is for files whose vertex colours were written without converting to linear light. `scene()` is everything
where the file puts it. Pictures inside the file, skins and animation are not read.

`engine.loaded()` says whether every file, level and texture asked for is here. The page's loading screen waits for them too.

**Your own shaders.** One GLSL file with both stages, from the game's assets; saving it updates the look in place, and one that
doesn't compile leaves the last good one in use. `shaders/look.glsl` has what it can call: `place`, `project`, `now`, `wind`,
`eyePos`, `facing`, `swayed`, `rotX`.., `eulerXYZ`, `fogged`, `sunlight`, `lamplight`, `paintToon`, `paintLambert`, `softDot` and more. Don't
declare functions or globals with those names, or with the names in `shaders/common.glsl`.

```rust
let look = render.add_look(Look::custom(&["shaders/path.glsl", "shaders/fish.glsl"]).define("GOLD")
    .texture(scales).uniforms(&[[0.0; 4]; 132]));                      // uTex0; look[0..132]
render.set_uniform(look, 4 + i, [x, y, z, render.clock()]);            // sent once a frame, only if it changed
```

```glsl
VARYING vec2 vUv;                        // out of one stage, into the other
#ifdef VERTEX
void main() {                            // aPos aNormal aColor aUv aData0..2, and iTint iGlow iUv from Painted
  vUv = aUv;
  gl_Position = project(place(aPos) + vec3(0.0, sin(now()) * look[0].x, 0.0));
}
#else
void main() { color = vec4(fogged(texture(uTex0, vUv).rgb), 1.0); }
#endif
```

It is compiled for one eye, for both at once and for the shadow map, so take the eye from `eyePos()` and its friends and use
`project`, never a matrix of your own. `load_texture_array` makes several pictures of one size into a `sampler2DArray`, and
`add_texture` makes one from pixels.

**Swarms.** Many copies of a small mesh that the shader moves, in one draw and with nothing for the CPU to do:

```rust
let fish = Mesh { bounds: Some((lowest, highest)), ..fish };           // everywhere they can get to, or Mesh::EVERYWHERE
let school = render.add_swarm(&fish, &[SwarmCopy::new([x, y, z, radius], [speed, size, 0.0, 0.0]).tint(c), ..]);
engine.world.spawn((Transform::default(), Painted::new(school, look)));   // aData0 and aData1; aData2 = number, random; aCopyTint
```

`render.add_glows(&[Glow { .. }], &GlowLook::default())` and `render.add_motes(&[Mote { .. }])` are ready-made ones.

**Words.** `Canvas` draws text and shapes with the browser's 2D canvas into a texture, once or when something changes; `Labels`
puts many short words on one texture; `render.text(&at, "42", height, color)` writes a line for one frame.

```rust
let mut c = Canvas::new(1024, 232);
c.fill("rgba(23, 41, 33, 0.88)").round_rect(8.0, 8.0, 1008.0, 216.0, 40.0);
c.font("600 62px Georgia").fill("#fff").text("Well done", 512.0, 80.0, Align::Center);
c.font("40px system-ui").paragraph(&long_text, 40.0, 120.0, 944.0, 48.0, Align::Left);
let panel = render.add_canvas(&c);                                     // set_canvas(panel, &c) to draw it again
let look = render.add_look(Look::sheet(panel));
```

**For one frame.** `render.paint(painted, &transform)`, `render.stroke(&points, width, rgba)`, `render.stroke_circle(..)`.
**Sparks.** `engine.particles.burst(n, &Burst { .. })` for soft ones, `engine.particles.spark(&Spark::new(at, velocity, seconds, size,
color))` for a hard-edged glow of your choosing.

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

## Testing a game

`trial::Trial` plays a game natively in `cargo test`, without a browser: set `head` and `hands`, `run` for some seconds, then look
at `engine()` and `game()`. Everything runs but the drawing. Files arrive when the test `give`s them; pictures never do.

## Not here yet

Textures and see-through `Material`s (painted looks have both), more than one lamp on painted looks, skinned animation, pictures inside
model files, triangle-mesh colliders (only grids of
heights), hinges and other joints that move (only welds), walls that stop the player, and a native Quest build.
