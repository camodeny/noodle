# Forge — notes for agents

VR game engine on Bevy 0.19.1. Read README.md first. Rust lives in `~/.cargo/bin` (not on PATH by default):
`export PATH=$HOME/.cargo/bin:$PATH`.

## Key versions (keep in lockstep)
bevy 0.19.1 · bevy_mod_openxr/bevy_mod_xr 0.6 (requires bevy 0.19) · avian3d 0.7 · wasm-bindgen 0.2.130 (CLI must match Cargo.lock).
Check dependency source in `~/.cargo/registry/src/*/<crate>-<ver>` instead of guessing APIs.

## Architecture
- Game code only uses `forge::xr` (XrRig/XrHead/XrHand/XrPointer/HandState/HapticPulse). Backends write into it in
  `PreUpdate` (`XrSystems::Sync`): `backend_openxr.rs` (native), `web/mod.rs` (wasm), `flat.rs` (simulator, when `XrMode::Flat`).
- Web: no winit. `web/forge.js` owns the frame loop and calls `forge_frame(Float32Array)`. Layout of that array is
  documented at the top of `web/mod.rs` and must match `forge.js` (VIEW_STRIDE=27, HAND_STRIDE=24).
- Rendering in WebXR: two eye cameras with viewports render into the wgpu WebGL2 canvas; forge.js blits it to the XR layer.

## Verifying changes (do this — screenshots lie when the display sleeps)
- Type-check both targets: `./forge check`
- Native scripted run (desktop simulator), assert on logged events:
  ```sh
  cargo build -p sandbox && cd games/sandbox && BEVY_ASSET_ROOT=$PWD \
    FORGE_SCRIPT="40:yaw=-0.245;40:pitch=-0.305;55:rmb=1;85:lmb=1;88:lmb=0;110:rmb=0;150:shot=/tmp/s.png;160:exit" \
    ../../target/debug/sandbox 2>&1 | grep "forge event"
  ```
  (commands: yaw/pitch/lmb/rmb/key=KeyW:1 (any letter/digit, Space, Tab, arrows)/mouse=dx,dy/move=x,y,z/shot=path/exit;
  see devtools.rs; game systems reading raw input in `PreUpdate` order `.after(forge::devtools::ScriptSystems)`). Rig spawns at (0,0,1.5), eye height 1.6.
  Native screenshots are black if the Mac's display is asleep; rely on `forge event:` log lines then.
- Web: `./forge build-web sandbox && (cd dist/sandbox && python3 -m http.server 8765 &)` then
  `cd tools/webtest && npm i && node webtest.mjs "http://localhost:8765/?emulate&stereo" /tmp/web vr`
  (IWER emulates a Quest 3; headless Chrome renders offscreen so these screenshots work even when the display sleeps).

## Live updates (web dev server)
`tools/devserver.mjs` (started by `./forge web <game>`): serves dist/<game> with no-store, SSE at `/__forge/events`
(`asset`, `code`, `building`, `build-error`, `page`), current build at `/__forge/dev.json`. Code rebuilds go to
`dist/<game>/pkg/v<N>/`; forge.js `swapCode()` calls `forge_snapshot` → `forge_shutdown` → loads the new module →
`forge_restore` (applied by `apply_restore` after Startup). The swap is wrapped in a `Transition` (web/transition.js):
out → hold (JS-drawn space, saves/restores all GL state it touches) → in once the new build has rendered 30 frames. Test: `tools/webtest/livetest.mjs` (step files drive edits).

## Gotchas
- Changing cargo profile/config flags triggers a full rebuild (~5 min). Release web builds use fat LTO and take a long time.
- `bevy::tasks::tick_global_task_pools_on_main_thread` doesn't exist on wasm; async work runs on the browser microtask queue.
- Quest native (`tools/quest.sh`) is written but has not been run: no Android SDK/NDK on the dev machine yet.

## Anvil (crates/anvil, games/anvil_sandbox, web/anvil)
The from-scratch engine. Keep it dependency-free. Read `crates/anvil/README.md` first.
- Wasm imports are in `host.rs` and implemented by `createHost` in `web/anvil/anvil.js`: change both together. Same for the
  per-frame float block (`FRAME` in `app.rs`).
- Painted looks: `look.rs` says what they are, `paint.rs` draws them, `shaders/look.glsl` is what their shaders share. Whatever a
  shader reads per vertex or copy is numbered in both `look.glsl` and `PaintMesh::slot`. `FrameUniforms` mirrors `common.glsl`.
- After touching them, `tools/webtest/anvil-paint.mjs` compares them with three.js and `anvil-live-paint.mjs` tests live edits.
- Verify: `cargo test -p anvil`, then `tools/webtest/anvil-shot.mjs <url> <out> flat vr mv` and look at the pictures.
  `mv` runs the multiview path in software Chrome, the only way to exercise the Quest code path without a Quest.
- GPU timer queries are illegal while a multiview framebuffer is bound: draws get dropped silently.
