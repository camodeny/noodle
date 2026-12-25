# Anvil: notes for agents

A from-scratch VR engine for the Quest browser. Keep it dependency-free. Read `crates/anvil/README.md` first.
Rust lives in `~/.cargo/bin` (not on PATH by default): `export PATH=$HOME/.cargo/bin:$PATH`.

## How it fits together
- Wasm imports are in `host.rs` and implemented by `createHost` in `web/anvil/anvil.js`: change both together. Same for the
  per-frame float block (`FRAME` in `app.rs`).
- `tools/devserver.mjs` (started by `./forge web <game>`) serves `dist/<game>` and pushes changes over SSE at
  `/__forge/events` (`asset`, `code`, `building`, `build-error`, `page`). Code rebuilds go to `game.v<N>.wasm`; `swapCode()`
  in `anvil.js` carries the player and named bodies over between two frames.

## Verifying changes
- `./forge check`: types for wasm, then `cargo test -p anvil`. Odd experiments with known answers are in `torture*.rs`.
- Browser tests are in `tools/webtest` (`npm i` first; they need Chrome):
  - `anvil-shot.mjs <url> <out> flat vr mv`: look at the pictures. `mv` runs the multiview path in software Chrome, the only
    way to exercise the Quest code path without a Quest.
  - `anvil-live.mjs` (live updates), `anvil-chaos.mjs` (abuse; build `anvil_sandbox` first), `anvil-billiards.mjs` (momentum
    under thousands of shots; build `anvil_billiards` first).
  - `anvil-step.mjs old.wasm new.wasm`: steady physics timing. Check it after touching the solver.

## Gotchas
- GPU timer queries are illegal while a multiview framebuffer is bound: draws get dropped silently.
- Wasm must be built with the flags in `./forge` (SIMD); without them physics falls back to slow plain arrays.
