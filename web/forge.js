// Forge web runtime: frame loop, input, and the WebXR <-> Bevy bridge.
//
// Flat mode: window.requestAnimationFrame -> forge_frame([]).
// VR mode:   XRSession.requestAnimationFrame -> pack poses -> forge_frame(data)
//            -> Bevy renders both eyes side by side into the canvas
//            -> blit the canvas into the XRWebGLLayer framebuffer.

const VIEW_STRIDE = 27;
const HAND_STRIDE = 24;

/// Load a wasm-bindgen game module and run its `main` (which builds the Bevy app).
export async function loadGame(url) {
  const mod = await import(url);
  try {
    await mod.default();
  } catch (e) {
    // Bevy apps may throw a control-flow exception from main on the web; that's fine.
    if (!String(e).includes('Using exceptions for control flow')) throw e;
  }
  return mod;
}

export async function startForge({ wasm, canvas, ui = {}, xrScale = 0.9, dev = false }) {
  const state = { session: null, refSpace: null, gl: null, ready: false, swapping: false };
  const data = new Float32Array(3 + 2 * VIEW_STRIDE + 7 + 2 * HAND_STRIDE);
  const empty = new Float32Array(0);
  const setStatus = (msg) => ui.status && (ui.status.textContent = msg);

  // ---- sizing ------------------------------------------------------------
  const resize = () => {
    if (state.session) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = Math.max(1, Math.round(canvas.clientWidth * dpr));
    const h = Math.max(1, Math.round(canvas.clientHeight * dpr));
    wasm.forge_resize(w, h, dpr);
  };
  new ResizeObserver(resize).observe(canvas);
  resize();

  // ---- input -------------------------------------------------------------
  const keyTarget = window;
  keyTarget.addEventListener('keydown', (e) => {
    if (e.repeat) return;
    if (['Space', 'Tab', 'ArrowUp', 'ArrowDown'].includes(e.code)) e.preventDefault();
    wasm.forge_key(e.code, true);
  });
  keyTarget.addEventListener('keyup', (e) => wasm.forge_key(e.code, false));
  canvas.addEventListener('contextmenu', (e) => e.preventDefault());
  canvas.addEventListener('mousedown', (e) => {
    if (document.pointerLockElement !== canvas) {
      canvas.requestPointerLock?.();
      return; // the capturing click is not a trigger pull
    }
    wasm.forge_mouse_button(e.button, true);
  });
  window.addEventListener('mouseup', (e) => wasm.forge_mouse_button(e.button, false));
  window.addEventListener('mousemove', (e) => {
    if (document.pointerLockElement === canvas) wasm.forge_mouse_move(e.movementX, e.movementY);
  });
  canvas.addEventListener('wheel', (e) => { e.preventDefault(); wasm.forge_wheel(e.deltaY); }, { passive: false });
  document.addEventListener('pointerlockchange', () => {
    const locked = document.pointerLockElement === canvas;
    wasm.forge_pointer_lock(locked);
    ui.hint && ui.hint.classList.toggle('hidden', locked);
  });

  // ---- flat loop ---------------------------------------------------------
  const flatLoop = () => {
    if (state.session) return;
    if (state.swapping) return requestAnimationFrame(flatLoop);
    const ready = wasm.forge_frame(empty);
    if (ready && !state.ready) {
      state.ready = true;
      setStatus('');
      ui.loading && ui.loading.classList.add('hidden');
    }
    requestAnimationFrame(flatLoop);
  };
  requestAnimationFrame(flatLoop);

  // ---- WebXR -------------------------------------------------------------
  const supported = navigator.xr && (await navigator.xr.isSessionSupported('immersive-vr').catch(() => false));
  if (ui.vrButton) {
    ui.vrButton.disabled = !supported;
    ui.vrButton.textContent = supported ? 'Enter VR' : 'VR not available';
    ui.vrButton.addEventListener('click', () => (state.session ? state.session.end() : enterVR()));
  }

  async function enterVR() {
    try {
      const session = await navigator.xr.requestSession('immersive-vr', {
        requiredFeatures: ['local-floor'],
        optionalFeatures: ['bounded-floor', 'hand-tracking'],
      });
      // wgpu already created a WebGL2 context on this canvas; getContext returns the same one.
      const gl = canvas.getContext('webgl2');
      await gl.makeXRCompatible();
      const layer = new XRWebGLLayer(session, gl, {
        antialias: false,
        depth: false,
        alpha: false,
        framebufferScaleFactor: xrScale,
      });
      session.updateRenderState({ baseLayer: layer, depthNear: 0.05, depthFar: 1000 });
      state.refSpace = await session
        .requestReferenceSpace('local-floor')
        .catch(() => session.requestReferenceSpace('local'));
      state.session = session;
      state.gl = gl;
      wasm.forge_set_xr(true);
      ui.vrButton && (ui.vrButton.textContent = 'Exit VR');
      session.addEventListener('end', () => {
        state.session = null;
        wasm.forge_set_xr(false);
        ui.vrButton && (ui.vrButton.textContent = 'Enter VR');
        resize();
        requestAnimationFrame(flatLoop);
      });
      session.requestAnimationFrame(xrFrame);
    } catch (err) {
      console.error('forge: failed to enter VR', err);
      setStatus(`Could not enter VR: ${err.message ?? err}`);
    }
  }

  const writePose = (off, t) => {
    data[off] = t.position.x; data[off + 1] = t.position.y; data[off + 2] = t.position.z;
    data[off + 3] = t.orientation.x; data[off + 4] = t.orientation.y;
    data[off + 5] = t.orientation.z; data[off + 6] = t.orientation.w;
  };

  function xrFrame(time, frame) {
    const session = frame.session;
    session.requestAnimationFrame(xrFrame);
    const pose = frame.getViewerPose(state.refSpace);
    if (!pose) return;
    const layer = session.renderState.baseLayer;
    const fbW = layer.framebufferWidth, fbH = layer.framebufferHeight;
    const views = Math.min(pose.views.length, 2);
    data.fill(0);
    data[0] = fbW; data[1] = fbH; data[2] = views;
    for (let i = 0; i < views; i++) {
      const v = pose.views[i];
      const off = 3 + i * VIEW_STRIDE;
      writePose(off, v.transform);
      data.set(v.projectionMatrix, off + 7);
      const vp = layer.getViewport(v);
      data[off + 23] = vp.x; data[off + 24] = vp.y; data[off + 25] = vp.width; data[off + 26] = vp.height;
    }
    const headOff = 3 + views * VIEW_STRIDE; // must match head_base in web/mod.rs
    writePose(headOff, pose.transform);
    const handBase = headOff + 7;
    const gamepads = [null, null];
    for (const src of session.inputSources) {
      const side = src.handedness === 'left' ? 0 : src.handedness === 'right' ? 1 : -1;
      if (side < 0) continue;
      const off = handBase + side * HAND_STRIDE;
      const grip = src.gripSpace && frame.getPose(src.gripSpace, state.refSpace);
      const aim = frame.getPose(src.targetRaySpace, state.refSpace);
      if (!grip && !aim) continue;
      data[off] = 1;
      writePose(off + 1, (grip ?? aim).transform);
      writePose(off + 8, (aim ?? grip).transform);
      const gp = src.gamepad;
      if (gp) {
        gamepads[side] = gp;
        const b = (i) => gp.buttons[i] ? gp.buttons[i].value : 0;
        const p = (i) => (gp.buttons[i] && gp.buttons[i].pressed ? 1 : 0);
        data[off + 15] = b(0);           // trigger
        data[off + 16] = b(1);           // squeeze
        data[off + 17] = gp.axes[2] ?? 0; // thumbstick x
        data[off + 18] = -(gp.axes[3] ?? 0); // thumbstick y (up = +)
        data[off + 19] = p(3);           // thumbstick click
        data[off + 20] = p(4);           // A / X
        data[off + 21] = p(5);           // B / Y
        data[off + 22] = p(6);           // menu (if exposed)
      } else if (src.hand) {
        // Hand tracking without a gamepad: treat as pinch-less tracked hand.
        data[off + 15] = 0;
      }
    }

    // During a code hot-swap, or while the new build's renderer starts, skip the frame
    // (the headset keeps showing the last one) instead of copying a stale canvas.
    if (state.swapping || !wasm.forge_frame(data)) return;

    // Compositor bridge: copy what Bevy drew into the XR layer.
    const gl = state.gl;
    // Emulators (and some runtimes) hand back the canvas itself (null framebuffer): nothing to copy.
    if (layer.framebuffer) blit(gl, layer.framebuffer, fbW, fbH);
    sendHaptics(gamepads);
  }

  function blit(gl, target, fbW, fbH) {
    const scissor = gl.isEnabled(gl.SCISSOR_TEST);
    if (scissor) gl.disable(gl.SCISSOR_TEST);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, null);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, target);
    gl.blitFramebuffer(0, 0, fbW, fbH, 0, 0, fbW, fbH, gl.COLOR_BUFFER_BIT, gl.NEAREST);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    if (scissor) gl.enable(gl.SCISSOR_TEST);
  }

  function sendHaptics(gamepads) {
    const pulses = wasm.forge_take_haptics();
    for (let i = 0; i + 2 < pulses.length; i += 3) {
      const gp = gamepads[pulses[i]];
      const act = gp && gp.hapticActuators && gp.hapticActuators[0];
      if (act && act.pulse) act.pulse(pulses[i + 1], pulses[i + 2]);
      else if (gp && gp.vibrationActuator) gp.vibrationActuator.playEffect?.('dual-rumble', { duration: pulses[i + 2], strongMagnitude: pulses[i + 1] });
    }
  }

  // ---- live updates (dev server) ----------------------------------------
  // Swap in a freshly compiled game without leaving VR: the new build renders into the
  // same canvas / WebGL context, which the XR layer is bound to, so the session survives.
  async function swapCode(url) {
    if (state.swapping) return;
    const t0 = performance.now();
    state.swapping = true;
    try {
      const snapshot = wasm.forge_snapshot?.() ?? [];
      wasm.forge_shutdown?.();
      const next = await loadGame(url);
      next.forge_set_xr(!!state.session);
      if (snapshot.length) next.forge_restore(snapshot);
      wasm = next;
      if (!state.session) resize();
      wasm.forge_pointer_lock(document.pointerLockElement === canvas);
      console.info(`forge: code swapped in ${Math.round(performance.now() - t0)} ms`);
      window.__swaps = (window.__swaps ?? 0) + 1;
      flash('Code updated');
    } catch (e) {
      console.error('forge: code swap failed', e);
      flash('Code swap failed, see console', true);
    } finally {
      state.swapping = false;
    }
  }

  let flashTimer;
  function flash(msg, error = false) {
    setStatus(msg);
    if (ui.status) ui.status.style.color = error ? '#ff6b6b' : '';
    clearTimeout(flashTimer);
    if (!error) flashTimer = setTimeout(() => setStatus(''), 2000);
  }

  if (dev && 'EventSource' in window) {
    const events = new EventSource('/__forge/events');
    events.addEventListener('asset', (e) => {
      const { path } = JSON.parse(e.data);
      wasm.forge_reload_asset(path);
      flash(`Reloaded ${path}`);
    });
    events.addEventListener('code', (e) => swapCode(JSON.parse(e.data).url));
    events.addEventListener('building', () => flash('Building…'));
    events.addEventListener('build-error', (e) => {
      const { message } = JSON.parse(e.data);
      console.error('forge: build failed\n' + message);
      flash('Build failed, see the terminal', true);
    });
    // Engine runtime (this file / index.html) changed: needs a real page reload.
    events.addEventListener('page', () => {
      if (state.session) flash('forge.js changed: exit VR and reload to apply', true);
      else location.reload();
    });
  }

  return { enterVR, state, swapCode, get wasm() { return wasm; } };
}

/// Install Meta's Immersive Web Emulation Runtime so VR can be tested on a desktop browser.
export async function installEmulator({ devUI = false } = {}) {
  const IWER = await import('https://cdn.jsdelivr.net/npm/iwer@2.8.0/+esm');
  const device = new IWER.XRDevice(IWER.metaQuest3);
  device.installRuntime({ forceInstall: true });
  if (devUI) try {
    const { DevUI } = await import('https://cdn.jsdelivr.net/npm/@iwer/devui@2.8.0/+esm');
    new DevUI(device);
  } catch (e) {
    console.warn('forge: IWER DevUI unavailable (emulator still works)', e);
  }
  window.forgeXrDevice = device;
  return device;
}
