<img src="assets/icon.svg" width="64" height="64" alt="">

# Forge

A VR-first game engine. **Prototype in the browser, ship native.**

## Anvil: the from-scratch engine

![Billiards in Anvil, with a scoreboard that checks the physics](assets/anvil-billiards.png)

[`crates/anvil`](crates/anvil/README.md) is a VR engine with no dependencies, built for the Quest browser: its own
renderer, physics, entities and live updates. It runs the sandbox at a small fraction of the Bevy engine's CPU cost and
rebuilds in seconds. New browser games should start here. It hasn't been tested on a real headset yet.

```sh
./forge web anvil_sandbox          # grab, throw, teleport, shoot
./forge web anvil_billiards        # pool; the scoreboard goes red if the physics makes or loses momentum
./forge web anvil_bench            # stress tests: add ?bench to the address
```

Add `--https` to play on a headset over Wi-Fi, or `?emulate` to the address for a pretend Quest 3.

The rest of this page is about Forge, the Bevy-based engine. It has more features (textures, glTF models, native builds)
and runs [Rune Rings](games/runerings/README.md). Anvil will replace it once it can do the same.

## Forge: the Bevy-based engine

One Rust codebase runs as:

| Target | Command | XR backend | When to use |
|---|---|---|---|
| Browser (WebXR) | `./forge web sandbox` | Forge's own WebXR bridge | Fast iteration; send a link to a headset |
| Desktop / PC VR | `./forge run sandbox` | OpenXR (SteamVR, Meta Link, Monado, WMR) | Max-perf native |
| Quest standalone | `./forge quest sandbox --install` | OpenXR (Meta runtime) | Ship on-device |

With no headset, every target drops into a **keyboard + mouse VR simulator** with simulated hands, so you can build interactions at your desk.

## What's in the box

Forge builds on [Bevy 0.19](https://bevyengine.org) (ECS, PBR renderer, glTF, audio, UI, assets) and adds the VR layer:

- **One XR API on every backend.** `XrRig`, `XrHead`, `XrHand(Side)`, `XrPointer(Side)` and `HandState` (trigger, grip, stick, A/B/X/Y, menu, all with edge detection). Game code never sees OpenXR or WebXR.
- **WebXR for Bevy.** Bevy has no WebXR support, so Forge adds it: the browser drives the frame loop from `XRSession.requestAnimationFrame`, poses and controllers go to Rust, Bevy renders both eyes into its WebGL2 canvas, and Forge copies that into the XR layer.
- **OpenXR native** via [bevy_mod_openxr](https://crates.io/crates/bevy_mod_openxr), with action bindings for Quest Touch/Touch Plus/Pro, Index, Pico 4 and the generic Khronos controller. Includes haptics and hand tracking.
- **Physics** via [Avian](https://crates.io/crates/avian3d), at 90 Hz with render interpolation.
- **Interactions.** `Grabbable` covers near grab and distance (ray) grab. Held objects move by velocity, so they still collide with the world, and they throw using the hand's smoothed velocity. You can pass objects between hands, and `Activated` messages fire on the trigger, which is useful for guns and tools. Put `GrabSuppressed` on a hand while its grip means something else (e.g. adjusting a spell).
- **Locomotion:** smooth move, snap turn, and an arc teleport that rejects slopes and dynamic objects.
- **Data-driven scenes.** `*.scene.ron` files describe primitives, glTF models, lights, physics and tags. They hot-reload with `--dev`.
- **Dev tools.** F3 shows an FPS overlay. `FORGE_AUTOSHOT=out.png` takes an automated screenshot for smoke tests. Add `?emulate` to the web URL to emulate a Quest 3 with Meta's [IWER](https://github.com/meta-quest/immersive-web-emulation-runtime) in any desktop browser.

## Quick start

```sh
./forge run sandbox          # native window (or headset if an OpenXR runtime is active)
./forge run sandbox --dev    # + asset hot reload: edit games/sandbox/assets/*.scene.ron live
./forge web sandbox          # http://localhost:8080   (?emulate for a fake Quest 3)
./forge web sandbox --https  # HTTPS on your LAN for wireless headset testing
./forge web sandbox --release
./forge release sandbox      # LTO'd native build in dist/native/sandbox
./forge new mygame           # scaffold games/mygame
```

### Live updates in VR

`./forge web <game>` runs a dev server that pushes changes into the running page, even while you're in VR:

| You change | What happens | Typical time |
|---|---|---|
| `games/<game>/assets/**` (levels, textures, models, audio) | that asset re-loads in place; scenes rebuild | ~1 s |
| Rust (`games/<game>/src`, `crates/**`) | wasm rebuilds, then the new build is hot-swapped into the live XR session; your position is kept | rebuild time + <1 s |
| `web/forge.js`, `web/index.html` (engine runtime) | page reload (you'll leave VR) | — |

During a code swap the game fades into a head-tracked **transition space** (starfield, glowing grid, spinning
portal; drawn by `web/transition.js` in raw WebGL so it needs no running game), holds there while the new build
boots and its level loads, then fades into the new build. On the desktop it's a full-page overlay.

The XR session survives a code swap because the new build renders into the same canvas/WebGL context that the
headset layer is bound to. Game state other than your position is reset (the level reloads), like a fresh run.
Build errors print in the terminal and the page keeps running the last good build.

**On a Quest, from the browser:** run `./forge web sandbox`, connect the headset over USB, run `adb reverse tcp:8080 tcp:8080`, then open `http://localhost:8080` in the Quest Browser and press **Enter VR**. For wireless testing, run `./forge web sandbox --https` with Node.js and OpenSSL installed. On the same trusted Wi-Fi network, open the printed HTTPS address in Quest Browser. Confirm the address before accepting the self-signed certificate warning. Anyone who can reach that LAN port can load the game. Stop the server with Ctrl+C.

Forge binds to one private IPv4 address. Use `--host 192.168.1.25` to select a specific local interface, or `--port 8443` to change ports. The certificate and private key stay in ignored `target/forge-tls/`, outside the served files. Development builds retain live updates. Adding `--release` serves a static build.

**Quest native:** see the one-time setup at the top of [`tools/quest.sh`](tools/quest.sh) (Android NDK, `cargo-apk`, the Khronos OpenXR loader).

### Desktop simulator controls

| Input | Action |
|---|---|
| Click / Esc | Capture / release mouse |
| Mouse, WASD, Shift, Space/Ctrl | Look, move, run, up/down |
| LMB / RMB | Right trigger / right grip (grab) |
| Mouse wheel | Push / pull the right hand |
| E / R | Right A / B |
| Z / X / F / G | Left trigger / grip / X / Y |
| Tab | Menu |
| F3 | FPS overlay |

## Writing a game

```rust
use forge::prelude::*;

pub fn main() -> AppExit {
    let mut app = forge::app(ForgeSettings::new("My Game"));
    app.add_systems(Startup, setup).add_systems(Update, shoot);
    forge::run(app)
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(ForgeSceneRoot(assets.load("main.scene.ron")));
}

fn shoot(input: XrInput, mut activated: MessageReader<Activated>) {
    if input.state(Side::Right).primary.just_pressed { /* A pressed */ }
    for ev in activated.read() { /* trigger pulled while holding ev.entity */ }
}
```

Everything Bevy can do still works: write systems, spawn glTF models, add plugins. See [`games/sandbox`](games/sandbox) for a working example. It has a table of throwable objects, a block tower, teleport platforms and a blaster. [`games/runerings`](games/runerings) is a larger one: a gesture-driven spell-weaving game in a painted meadow.

## Layout

```
crates/forge/src/
  xr.rs             unified XR API (rig, head, hands, pointers, input, haptics, velocity)
  backend_openxr.rs native OpenXR backend (actions, bindings, spaces, haptics)
  web/mod.rs        browser platform + WebXR backend (frame loop, input, eye cameras)
  flat.rs           desktop VR simulator
  interact.rs       grab / throw / distance grab / activate
  locomotion.rs     smooth move, snap turn, teleport
  scene.rs          *.scene.ron loader with hot reload
  visuals.rs        default controller models
  devtools.rs       FPS overlay, automated screenshots
  scenery/          painted scenery: PaintMaterial (toon/lambert/unlit, sway), foliage, merged meshes, glTF
                    model libraries, painted sky dome, glow fields, shared stereo shadows
  particles.rs      batched sparks and ambient motes
web/                forge.js runtime (WebXR session, input, compositor blit) + index.html
games/sandbox/      demo game
tools/quest.sh      Quest APK build
forge               CLI
```

## Performance notes

- Native release builds use fat LTO, `codegen-units = 1` and `panic = abort`. Pipelined rendering is off for lower pose latency.
- The desktop mirror window uses vsync only in flat mode, so it never throttles the headset's frame pacing.
- Choose VR resolution beside Enter VR. Quest defaults to 80%, other browsers to 90%. The browser remembers your choice. A URL override such as `?scale=0.7` takes precedence on load. Exit and re-enter VR to apply a different setting.

## License

Public domain, via [the Unlicense](LICENSE). Use it for anything, no attribution required.
