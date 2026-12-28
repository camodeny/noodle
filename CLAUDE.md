# Noodle: notes for agents

A from-scratch VR engine for the Quest browser. Keep it dependency-free. Read `crates/noodle/README.md` first.
It was called Anvil until 2026-12-25, and the engine before it was Forge: older commits and branches use those names.
Rust lives in `~/.cargo/bin` (not on PATH by default): `export PATH=$HOME/.cargo/bin:$PATH`.

## What belongs here
The engine, and small demos and tests of it. Real games live in their own repos and depend on `crates/noodle` by path. If a
game needs something from the engine, add it here as a feature any game could use, with nothing about that game in it.

## How it fits together
- Wasm imports are in `host.rs` and implemented by `createHost` in `web/noodle/noodle.js`: change both together. Same for the
  per-frame float block (`FRAME` in `app.rs`).
- `tools/devserver.mjs` (started by `./noodle web <game>`) serves the built page and pushes changes over SSE at
  `/__noodle/events` (`asset`, `code`, `building`, `build-error`, `page`). Code rebuilds go to `game.v<N>.wasm`; `swapCode()`
  in `noodle.js` carries the player and named bodies over between two frames.

## Verifying changes
- `./noodle check`: types for wasm, then `cargo test -p noodle`. Odd experiments with known answers are in `torture*.rs`.
- Browser tests are in `tools/webtest` (`npm i` first; they need Chrome):
  - `noodle-shot.mjs <url> <out> flat vr mv`: look at the pictures. `mv` runs the multiview path in software Chrome, the only
    way to exercise the Quest code path without a Quest.
  - `quest.mjs dist/<game> [--shot out.png] [--run script.js]`: the real thing over USB, with nobody wearing it. The emulator
    is kinder than a Quest, so use this after touching how VR starts or draws. Someone has to press Allow in the headset once.
  - `noodle-live.mjs` (live updates), `noodle-chaos.mjs` (abuse; build `noodle_sandbox` first), `noodle-billiards.mjs` (momentum
    under thousands of shots; build `noodle_billiards` first).
  - `noodle-step.mjs old.wasm new.wasm`: steady physics timing. Check it after touching the solver.

## Gotchas
- Painted looks: `look.rs` says what they are, `paint.rs` draws them, `shaders/look.glsl` is what their shaders share. Whatever a
  shader reads per vertex or copy is numbered in both `look.glsl` and `PaintMesh::slot`. `FrameUniforms` mirrors `common.glsl`.
- After touching them, `tools/webtest/noodle-paint.mjs` compares them with three.js and `noodle-live-paint.mjs` tests live edits.
- Tuning on a Quest: most guesses are wrong, so measure. Its clock speed moves with the load, so compare variants by drawing every
  frame several times until the frame rate drops, take turns within one session, and look at a screenshot of both eyes. Found
  to make no difference there: vertex layout, index order, drawing near things first, throwing away depth.
- GPU timer queries are illegal while a multiview framebuffer is bound: draws get dropped silently.
- `detail.rs` runs in two workers: more copies of the game's wasm, started by `help()` in `noodle.js`, that is only ever asked for
  `noodle_work` and `noodle_simplify`. Native builds have no worker, so tests hand over the result themselves (`simplify_now`).
- Wasm must be built with `tools/wasm.toml` (SIMD); without them physics falls back to slow plain arrays.
