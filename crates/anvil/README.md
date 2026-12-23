# Anvil

A VR engine written from scratch for the Quest browser. No Bevy, wgpu, winit, wasm-bindgen or any other crate:
math, entities, physics, rendering, scenes, input and interactions are all in this folder.

```sh
./forge web anvil_sandbox        # play it, with live updates (add ?emulate to the URL for a pretend Quest 3)
cargo test -p anvil              # engine logic, including a scripted grab, carry and throw
cd tools/webtest && npm i && node anvil-live.mjs   # edits code, a shader and a level during a VR session
```

## How a frame works

1. `web/anvil/anvil.js` writes head, hands and buttons into one block of floats. The desktop simulator fills the same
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

## Not here yet

Textures, glTF models, transparency, particles, text, skinned animation, triangle-mesh colliders, joints, a native
Quest build, and anything that has only been seen on a real headset. Rune Rings still needs the Bevy engine.
