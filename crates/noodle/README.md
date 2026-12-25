# Noodle

A VR engine written from scratch for the Quest browser. No Bevy, wgpu, winit, wasm-bindgen or any other crate:
math, entities, physics, rendering, scenes, input and interactions are all in this folder.

```sh
./noodle web noodle_sandbox        # play it, with live updates (add ?emulate to the URL for a pretend Quest 3)
./noodle web noodle_billiards      # a pool table whose scoreboard goes red if the physics makes or loses momentum
cargo test -p noodle              # engine logic, a scripted grab and throw, and odd experiments (`torture*.rs`)
cd tools/webtest && npm i && node noodle-live.mjs   # edits code, a shader and a level during a VR session
node noodle-chaos.mjs             # late updates, broken levels, crashes, flailing hands (after ./noodle build-web noodle_sandbox)
node noodle-billiards.mjs         # thousands of random shots under the momentum meter (after ./noodle build-web noodle_billiards)
```

## How a frame works

1. `web/noodle/noodle.js` writes head, hands and buttons into one block of floats. The desktop simulator fills the same
   block, so the engine has a single input path.
2. Walking and turning, then grabbing and clicking, then your game's `update`.
3. Physics takes one step locked to the display rate, so there is no interpolation and no added latency.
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
  unchanged contacts are reused. `tools/webtest/noodle-step.mjs old.wasm new.wasm` compares two builds steadily.
- **Few calls.** About 150 WebGL calls for the sandbox.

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
| Particles | 10,000 / 50,000 / 100,000 | 0.3 / 1.5 / 2.9 | 2.5 / 3.3 / 5.1 |
| Triangles per eye | 1M / 4M / 16M | small | 5.9 / 8.3 / 21 |
| Full-screen see-through layers | 20 / 80 / 160 | small | 6.9 / 12.6 / 47 |

Physics is the first CPU limit. Sleeping bodies cost almost nothing, so what counts is how many are moving at once.

## Not here yet

Textures, glTF models, see-through materials (particles only), text, skinned animation, triangle-mesh colliders, joints, a native
Quest build, and anything that has only been seen on a real headset.
