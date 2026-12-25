<img src="assets/icon.svg" width="64" height="64" alt="">

# Anvil

A VR engine for the browser, written from scratch in Rust. No Bevy, no three.js, no dependencies at all: the renderer,
physics, entities, input and live updates are all in [`crates/anvil`](crates/anvil/README.md).

![Billiards in Anvil, with a scoreboard that checks the physics](assets/anvil-billiards.png)

Built for the Quest browser: both eyes are drawn at once, physics runs in SIMD, and a game is a download of about
150 KB. It has only been tested on a Mac with an emulated headset so far, not on a real Quest.

## Try it

You need [Rust](https://rustup.rs) and [Node.js](https://nodejs.org).

```sh
./forge web anvil_sandbox          # grab, throw, teleport, shoot
./forge web anvil_billiards        # pool; the scoreboard goes red if the physics makes or loses momentum
./forge web anvil_bench            # stress tests: add ?bench to the address
```

Open http://localhost:8080. Without a headset you get a desktop simulator; add `?emulate` for a pretend Quest 3.

**On a Quest over Wi-Fi:** add `--https`, open the printed address in the Quest Browser, and accept the certificate
warning after checking that the address matches. Anyone on your network can open it while it runs. Use `--host` to pick
an address and `--port` to change the port.

**On a Quest over USB:** run `adb reverse tcp:8080 tcp:8080`, then open http://localhost:8080 in the Quest Browser.

| Desktop | |
|---|---|
| Click, Esc | Capture, release the mouse |
| Mouse, WASD, Shift, Space / Ctrl | Look, move, run, up / down |
| Left / right button | Right trigger / grab |
| Wheel | Reach further or nearer |
| Q / C, T | Snap turn, teleport |
| E / R | Right A / B |
| Z / X / F / G, Tab | Left trigger / grab / X / Y, menu |

## Make a game

```sh
./forge new mygame
./forge web mygame
```

```rust
use anvil::prelude::*;

anvil::game!(MyGame);

struct MyGame;

impl Game for MyGame {
    fn new(engine: &mut Engine) -> Self {
        engine.load_scene("main.scene.ron");
        MyGame
    }

    /// Runs every frame, just before physics.
    fn update(&mut self, engine: &mut Engine) {
        for event in engine.events.clone() {
            if let Event::Grabbed { side, .. } = event {
                engine.haptic(side, 0.5, 0.05);
            }
        }
    }
}
```

Leave `./forge web` running while you work. Saving Rust, a shader or a level changes the running game, even inside VR:
you stay where you are and things keep moving. If a build fails or the game crashes, VR stays open until you save a fix.

`./forge build-web mygame` makes `dist/mygame`, a folder any web host can serve.

## What it can't do yet

Textures, glTF models, see-through materials, animation, joints and native builds. The
[engine's README](crates/anvil/README.md) has the full list, how it works, and measured limits.

## Layout

```
crates/anvil/      the engine
games/             sandbox, billiards, stress tests
web/anvil/         the page: WebGL, WebXR, sound, live updates
tools/             dev server, browser tests
forge              the command line tool
```

## License

Public domain, via [the Unlicense](LICENSE). Use it for anything, no attribution required.
