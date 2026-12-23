// Forge web runtime: frame loop, input, and the WebXR <-> Bevy bridge.
//
// Flat mode: window.requestAnimationFrame -> forge_frame([]).
// VR mode:   XRSession.requestAnimationFrame -> pack poses -> forge_frame(data)
//            -> Bevy renders both eyes side by side into the canvas
//            -> route wgpu’s final sRGB draw to the XR layer, with a canvas-copy fallback.

import { createTransitionRenderer, anchorFromPose, Transition } from './transition.js';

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
  const state = {
    session: null, refSpace: null, gl: null, ready: false,
    swapping: false, appAlive: true, transition: null, readyFrames: 0,
    perf: { frames: 0, engineMs: 0 }, // XR frames and time inside forge_frame, read by tools/webtest/bench.mjs
  };
  // Only local dev servers receive XR lifecycle and rendering errors. No poses or input.
  const report = (msg) => {
    if (dev) fetch('/__forge/xr', {method:'POST', body: String(msg).slice(0, 500), keepalive:true}).catch(() => {});
  };
  let frames = 0;
  let sampleStart = 0, sampleFrames = 0, engineMs = 0, bridgeMs = 0;
  let wallStart = 0, previousSubmit = 0;
  const intervals = new Float64Array(180);
  let direct = null, switching = false;
  function resetStats(time = 0, submitted = 0) {
    wallStart = previousSubmit = submitted;
    sampleStart = time;
    sampleFrames = engineMs = bridgeMs = 0;
  }
  // wgpu-hal 29 GLES presents its sRGB swapchain via drawBuffers([BACK])
  // followed by a screen triangle. Redirect only that canvas presentation,
  // never the scene, shadow, UI or intermediate passes. If the backend changes
  // and stops issuing BACK, switch to the compatibility renderer.
  function directOutput(gl) {
    const original = gl.drawBuffers;
    let target = null, presented = false;
    gl.drawBuffers = function(buffers) {
      if (target && buffers.length === 1 && buffers[0] === gl.BACK) {
        gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, target);
        presented = true;
        return; // The opaque XR layer already has COLOR_ATTACHMENT0 selected.
      }
      return original.call(gl, buffers);
    };
    return {
      begin(fb) { target = fb; presented = false; },
      end() {
        target = null;
        if (presented) gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, null);
        return presented;
      },
      dispose() { gl.drawBuffers = original; },
    };
  }
  async function makeLayer(session, separate, scale) {
    xrCanvas ??= document.createElement('canvas');
    const gl = separate ? xrCanvas.getContext('webgl2', {
      xrCompatible: true, alpha: true, antialias: false, depth: true, stencil: false,
    }) : canvas.getContext('webgl2');
    if (!gl) throw new Error('WebGL2 canvas unavailable');
    await gl.makeXRCompatible();
    const layer = new XRWebGLLayer(session, gl, {
      antialias: false, depth: true, alpha: true, framebufferScaleFactor: scale,
    });
    report('isolated=' + separate + ' layer ' + layer.framebufferWidth + 'x' + layer.framebufferHeight);
    session.updateRenderState({ baseLayer: layer, depthNear: 0.05, depthFar: 1000 });
    return gl;
  }
  async function useFallback(session, reason) {
    if (switching) return;
    switching = true;
    direct?.dispose();
    direct = null;
    hud?.dispose();
    hud = null;
    presenter?.dispose();
    presenter = null;
    report('switching to isolated output: ' + reason);
    try {
      const gl = await makeLayer(session, true, state.scale);
      if (session !== state.session) return;
      state.gl = gl;
      transitionRenderer = null;
      frames = 0;
      resetStats();
    } catch (err) {
      report('fallback error: ' + err);
      await session.end().catch(() => {});
    } finally {
      switching = false;
    }
  }
  let presenter, hud;
  let showStats = false;
  let xrCanvas;
  canvas.addEventListener('webglcontextlost', () => report('WebGL context lost'));
  canvas.addEventListener('webglcontextrestored', () => report('WebGL context restored'));
  let transitionRenderer = null;
  const overlay = makeFlatOverlay();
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
    const ready = state.appAlive ? wasm.forge_frame(empty) : false;
    if (ready) state.readyFrames++;
    const tr = state.transition;
    overlay.show(tr ? tr.alpha() : 0);
    if (tr?.done) state.transition = null;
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
    if (ui.stats) ui.stats.hidden = !supported;
    if (ui.resolution) ui.resolution.hidden = !supported;
    ui.vrButton.textContent = supported ? 'Enter VR' : 'VR not available';
    ui.vrButton.addEventListener('click', () => (state.session ? state.session.end() : enterVR()));
  }

  async function enterVR() {
    let session;
    let stage = 'request';
    frames = 0;
    const scale = Number(ui.resolution?.value) || xrScale;
    report('request VR scale=' + scale);
    try {
      session = await navigator.xr.requestSession('immersive-vr', {
        requiredFeatures: ['local-floor'],
        optionalFeatures: ['bounded-floor', 'hand-tracking'],
      });
      stage = 'graphics context';
      report('permission granted');
      state.scale = scale;
      showStats = ui.stats?.getAttribute('aria-pressed') === 'true';
      resetStats();
      const separate = new URLSearchParams(location.search).has('separate');
      let gl;
      try {
        gl = await makeLayer(session, separate, scale);
      } catch (err) {
        if (separate) throw err;
        report('shared layer unavailable: ' + err);
        gl = await makeLayer(session, true, scale);
      }
      if (gl.canvas === canvas) direct = directOutput(gl);
      stage = 'reference space';
      state.refSpace = await session
        .requestReferenceSpace('local-floor')
        .catch(() => session.requestReferenceSpace('local'));
      stage = 'session startup';
      session.addEventListener('end', () => {
        report('session ended after ' + frames + ' frames');
        direct?.dispose();
        direct = null;
        hud?.dispose();
        hud = null;
        presenter?.dispose();
        presenter = null;
        transitionRenderer = null;
        state.session = null;
        wasm.forge_set_xr(false);
        ui.vrButton && (ui.vrButton.textContent = 'Enter VR');
        resize();
        requestAnimationFrame(flatLoop);
      });
      state.session = session;
      state.gl = gl;
      wasm.forge_set_xr(true);
      ui.vrButton && (ui.vrButton.textContent = 'Exit VR');
      session.requestAnimationFrame(xrFrame);
      report('waiting for first frame');
    } catch (err) {
      direct?.dispose();
      direct = null;
      report(stage + ': ' + err);
      if (session) await session.end().catch(() => {});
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
    if (frame.session !== state.session) return;
    try {
      if (!frames) report('first XR callback');
      renderXR(time, frame);
      frame.session.requestAnimationFrame(xrFrame);
    } catch (err) {
      report('XR frame ' + frames + ': ' + err + ' ' + err.stack);
      console.error('forge: XR frame failed', err);
      setStatus('VR frame failed: ' + err.message);
      frame.session.end().catch(() => {});
    }
  }

  function renderXR(time, frame) {
    const session = frame.session;
    if (switching) return;
    const pose = frame.getViewerPose(state.refSpace);
    if (!pose) {
      if (!frames) { report('waiting for tracking'); frames = -1; }
      return;
    }
    if (frames < 0) frames = 0;
    frames++;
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

    const tr = state.transition;
    const gl = state.gl, target = layer.framebuffer;
    const fast = !!(direct && target && !tr?.hidesGame);
    const probe = frames === 1 || frames === 5 || frames === 40;
    if (probe && target) {
      gl.bindFramebuffer(gl.FRAMEBUFFER, target);
      const status = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      if (fast && status !== gl.FRAMEBUFFER_COMPLETE) {
        void useFallback(session, 'incomplete target ' + status);
        return;
      }
      gl.getError(); // Discard prior initialization errors before the sampled draw.
    }
    const t0 = performance.now();
    let rendered = false, presented = false;
    if (fast) direct.begin(target);
    try {
      rendered = state.appAlive && wasm.forge_frame(data);
    } finally {
      if (fast) presented = direct.end();
    }
    const t1 = performance.now();
    if (rendered) { state.readyFrames++; state.perf.frames++; state.perf.engineMs += t1 - t0; }
    if (rendered && !tr?.hidesGame && target && !presented) {
      if (fast && frames > 3) {
        void useFallback(session, 'no wgpu canvas present');
        return;
      }
      presenter ??= createPresenter(gl);
      presenter.draw(target, fbW, fbH, probe);
    }
    const t2 = performance.now();
    if (probe && target) {
      const error = gl.getError();
      report(`frame ${frames} direct=${presented} gl=${error} buffer=${canvas.width}x${canvas.height}`);
      if (fast && (error === gl.INVALID_FRAMEBUFFER_OPERATION || (frames > 1 && error))) {
        void useFallback(session, 'GL error ' + error);
        return;
      }
    }
    // JS wall time includes driver stalls, not asynchronous GPU execution.
    if (dev && frames >= 60 && rendered && !tr) {
      if (!sampleStart || t2 - previousSubmit > 1000 || time <= sampleStart) {
        wasm.forge_take_profile?.(); // Exclude flat frames, startup and reloads.
        resetStats(time, t2);
      } else {
        engineMs += t1 - t0;
        bridgeMs += t2 - t1;
        intervals[sampleFrames++] = t2 - previousSubmit;
        previousSubmit = t2;
        if (sampleFrames === intervals.length) {
          // Count submitted frames against a monotonic clock independently of
          // WebXR predicted display timestamps. Neither measures compositor FPS.
          const wallFps = sampleFrames * 1000 / (t2 - wallStart);
          intervals.sort();
          const percentile = q => intervals[Math.ceil(q * sampleFrames) - 1].toFixed(1);
          const profile = wasm.forge_take_profile?.();
          let breakdown = '';
          if (profile?.length === 3) {
            const [main, fixed, ticks] = profile;
            const render = engineMs / sampleFrames - main;
            breakdown = ` main=${main.toFixed(2)}ms fixed=${fixed.toFixed(2)}ms ticks=${ticks.toFixed(1)} render+overhead=${render.toFixed(2)}ms`;
          }
          report(`frame rate ${(sampleFrames*1000/(time-sampleStart)).toFixed(1)} fps at ${fbW}x${fbH} direct=${presented} engine=${(engineMs/sampleFrames).toFixed(2)}ms copy=${(bridgeMs/sampleFrames).toFixed(2)}ms display=${session.frameRate ?? '?'}Hz wall=${wallFps.toFixed(1)}fps p50=${percentile(.5)}ms p95=${percentile(.95)}ms${breakdown}`);
          resetStats(time, t2);
        }
      }
    } else if (sampleStart) resetStats();

    // Transition space (live code swaps): drawn by JS, head-tracked, over or instead of the game.
    if (tr) {
      transitionRenderer ??= createTransitionRenderer(gl);
      tr.anchor ??= anchorFromPose(pose.transform);
      transitionRenderer.draw({
        framebuffer: layer.framebuffer,
        alpha: tr.alpha(),
        time: time / 1000,
        anchor: tr.anchor,
        views: pose.views.slice(0, views).map((v) => ({
          viewMatrix: v.transform.matrix,
          projection: v.projectionMatrix,
          viewport: layer.getViewport(v),
        })),
      });
      if (tr.done) state.transition = null;
    }
    if (showStats && rendered && !tr) {
      try {
        hud ??= createStats(gl);
        hud.update(t2, t1 - t0, t2 - t1, pose, layer, session.frameRate, presented);
      } catch (err) {
        showStats = false; // Diagnostics must never end a VR session.
        report('stats disabled: ' + err);
        console.warn('forge: stats disabled', err);
      }
    }
    if (rendered) sendHaptics(gamepads);
  }

  // XR framebuffers are opaque. In particular, Quest can reject blitFramebuffer
  // even when the canvas has valid pixels. Draw the stereo pair as one triangle.
  // Only the small text texture changes, at most twice a second. The two
  // eye views share it, projected onto a head-relative plane 1.5 m away.
  function createStats(gl) {
    const panel = document.createElement('canvas');
    panel.width = 600;
    panel.height = 204;
    const ctx = panel.getContext('2d', { alpha: false });
    const renderer = createPresenter(gl, true);
    let start, last, count = 0, engine = 0, copy = 0, worst = 0;
    function update(now, work, bridge, pose, layer, hz, direct) {
      const gap = now - last;
      const reset = last == null || gap > 1000 || gap < 0;
      last = now;
      if (!reset) {
        count++;
        engine += work;
        copy += bridge;
        worst = Math.max(worst, gap);
      }
      const elapsed = now - start;
      const refresh = reset || elapsed >= 500;
      if (refresh) {
        const avg = ms => reset ? '--' : (ms / count).toFixed(1);
        const fps = reset ? '--' : (1000 * count / elapsed).toFixed(1);
        ctx.fillStyle = '#0c1a25';
        ctx.fillRect(0, 0, panel.width, panel.height);
        ctx.fillStyle = '#91f4ce';
        ctx.font = 'bold 46px monospace';
        ctx.fillText(fps + ' FPS', 20, 49);
        ctx.font = '30px monospace';
        ctx.fillText(hz ? hz + ' Hz' : '', 290, 46);
        ctx.fillText(Math.round(state.scale * 100) + '%', 488, 46);
        ctx.fillStyle = '#f2f7ff';
        ctx.fillText('Frame ' + avg(elapsed) + ' ms', 20, 97);
        ctx.fillText('Peak ' + (reset ? '--' : Math.round(worst)) + ' ms', 328, 97);
        ctx.fillText('Engine ' + avg(engine) + ' ms', 20, 141);
        ctx.fillText('Copy ' + avg(copy) + ' ms', 328, 141);
        ctx.fillStyle = '#b0c9db';
        ctx.fillText(layer.framebufferWidth + ' × ' + layer.framebufferHeight, 20, 184);
        ctx.fillText(direct ? 'Direct' : layer.framebuffer ? 'Canvas copy' : 'Emulator', 328, 184);
        start = now;
        count = engine = copy = worst = 0;
      }
      renderer.draw(layer.framebuffer, panel.width, panel.height, false, { panel, refresh, pose, layer });
    }
    return { update, dispose: renderer.dispose };
  }

  function createPresenter(gl, stats = false) {
    const program = gl.createProgram();
    function attach(kind, source) {
      const shader = gl.createShader(kind);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(shader));
      gl.attachShader(program, shader);
      gl.deleteShader(shader);
    }
    attach(gl.VERTEX_SHADER, `#version 300 es
      out vec2 uv;
      void main() {
        vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
        uv = p;
        gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
      }`);
    attach(gl.FRAGMENT_SHADER, `#version 300 es
      precision highp float;
      uniform highp sampler2D eyes;
      in vec2 uv;
      out vec4 color;
      void main() { color = ${stats ? 'texture(eyes, vec2(uv.x, 1.0 - uv.y))' :
        'vec4(texelFetch(eyes, ivec2(gl_FragCoord.xy), 0).rgb, 1.0)'}; }`);
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(program));
    const vao = gl.createVertexArray();
    const caps = [gl.BLEND, gl.DEPTH_TEST, gl.CULL_FACE, gl.STENCIL_TEST, gl.SCISSOR_TEST,
      gl.SAMPLE_ALPHA_TO_COVERAGE, gl.SAMPLE_COVERAGE, gl.RASTERIZER_DISCARD];
    let texture, width, height;

    function draw(target, w, h, probe, info) {
      const read = gl.getParameter(gl.READ_FRAMEBUFFER_BINDING);
      const draw = gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING);
      const viewport = gl.getParameter(gl.VIEWPORT);
      const mask = gl.getParameter(gl.COLOR_WRITEMASK);
      const enabled = caps.filter(c => gl.isEnabled(c));
      const prevProgram = gl.getParameter(gl.CURRENT_PROGRAM);
      const prevVao = gl.getParameter(gl.VERTEX_ARRAY_BINDING);
      const active = gl.getParameter(gl.ACTIVE_TEXTURE);
      gl.activeTexture(gl.TEXTURE0);
      const bound = gl.getParameter(gl.TEXTURE_BINDING_2D);
      const sampler = gl.getParameter(gl.SAMPLER_BINDING);
      try {
        for (const cap of enabled) gl.disable(cap);
        gl.bindSampler(0, null);
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        if (width !== w || height !== h) {
          if (texture) gl.deleteTexture(texture);
          texture = gl.createTexture();
          gl.bindTexture(gl.TEXTURE_2D, texture);
          gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, w, h);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, stats ? gl.LINEAR : gl.NEAREST);
          gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, stats ? gl.LINEAR : gl.NEAREST);
          width = w; height = h;
        } else gl.bindTexture(gl.TEXTURE_2D, texture);
        if (info) {
          if (info.refresh) {
            const flip = gl.getParameter(gl.UNPACK_FLIP_Y_WEBGL);
            gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
            try {
              gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, info.panel);
            } finally {
              gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, flip);
            }
          }
        } else if (gl.canvas === canvas) {
          gl.copyTexSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 0, 0, w, h);
        } else {
          gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
          gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, canvas);
        }
        const copyError = probe && gl.getError();
        gl.bindFramebuffer(gl.FRAMEBUFFER, target);
        gl.viewport(0, 0, w, h);
        gl.colorMask(true, true, true, true);
        gl.useProgram(program);
        gl.bindVertexArray(vao);
        if (info) {
          const { pose, layer } = info;
          for (const view of pose.views) {
            const vp = layer.getViewport(view), p = view.projectionMatrix;
            // Transform the panel centre from head space into each eye.
            const head = pose.transform.matrix, eye = view.transform.inverse.matrix;
            // Keep the panel near the lens centres, about 11° left and 12° above aim.
            const center = i => head[12+i] - .29*head[i] + .32*head[4+i] - 1.5*head[8+i];
            const x = center(0), y = center(1), z = center(2);
            const at = i => eye[i]*x + eye[i+4]*y + eye[i+8]*z + eye[i+12];
            const depth = -at(2);
            const sx = vp.width * p[0] / (2 * depth), sy = vp.height * p[5] / (2 * depth);
            gl.viewport(Math.round(vp.x + vp.width * (1-p[8])/2 + sx * (at(0)-.36)),
              Math.round(vp.y + vp.height * (1-p[9])/2 + sy * (at(1)-.36*h/w)),
              Math.round(.72*sx), Math.round(.72*h/w*sy));
            gl.drawArrays(gl.TRIANGLES, 0, 3);
          }
        } else gl.drawArrays(gl.TRIANGLES, 0, 3);
        if (probe) report('triangle copy=' + copyError + ' target=' + gl.checkFramebufferStatus(gl.FRAMEBUFFER));
      } finally {
        gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, draw);
        gl.bindFramebuffer(gl.READ_FRAMEBUFFER, read);
        gl.bindTexture(gl.TEXTURE_2D, bound);
        gl.bindSampler(0, sampler);
        gl.activeTexture(active);
        gl.bindVertexArray(prevVao);
        gl.useProgram(prevProgram);
        gl.viewport(...viewport);
        gl.colorMask(...mask);
        for (const cap of enabled) gl.enable(cap);
      }
    }
    function dispose() {
      if (texture) gl.deleteTexture(texture);
      gl.deleteVertexArray(vao);
      gl.deleteProgram(program);
    }
    return { draw, dispose };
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
  const waitFor = (cond, timeoutMs) =>
    new Promise((resolve) => {
      const t0 = performance.now();
      const tick = () => (cond() || performance.now() - t0 > timeoutMs ? resolve() : setTimeout(tick, 30));
      tick();
    });

  async function swapCode(url) {
    if (state.swapping) return;
    state.swapping = true;
    const t0 = performance.now();
    const tr = (state.transition = new Transition());
    try {
      // 1. Fade the old game into the transition space.
      await tr.opaque();
      // 2. Swap builds behind it; the space keeps rendering (and head-tracking) meanwhile.
      const snapshot = wasm.forge_snapshot?.() ?? [];
      state.appAlive = false;
      wasm.forge_shutdown?.();
      const next = await loadGame(url);
      next.forge_set_xr(!!state.session);
      if (snapshot.length) next.forge_restore(snapshot);
      wasm = next;
      state.readyFrames = 0;
      state.appAlive = true;
      if (!state.session) resize();
      wasm.forge_pointer_lock(document.pointerLockElement === canvas);
      // 3. Let the renderer start and the level load, then fade into the new build.
      await waitFor(() => state.readyFrames >= 30, 15000);
      tr.reveal();
      await tr.finished();
      console.info(`forge: code swapped in ${Math.round(performance.now() - t0)} ms`);
      window.__swaps = (window.__swaps ?? 0) + 1;
      flash('Code updated');
    } catch (e) {
      // The old build is gone; stay in the transition space and show the error.
      console.error('forge: code swap failed', e);
      flash('Code swap failed, see console (fix and save to retry)', true);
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

/// Desktop-mode version of the transition space: a full-page overlay.
function makeFlatOverlay() {
  const style = document.createElement('style');
  style.textContent = `
    #forge-transition { position: fixed; inset: 0; z-index: 4; pointer-events: none; opacity: 0; display: none;
      background: radial-gradient(ellipse at 50% 55%, #2a1630 0%, #0b0d1a 55%, #04050b 100%);
      place-items: center; }
    #forge-transition .ring { width: 26vmin; height: 26vmin; border-radius: 50%;
      border: 0.6vmin dashed #73e6ff; box-shadow: 0 0 4vmin #3fb7ff88, inset 0 0 4vmin #3fb7ff55;
      animation: forge-spin 2.4s linear infinite; }
    #forge-transition .label { position: absolute; top: calc(50% + 17vmin); width: 100%; text-align: center;
      color: #ffb38a; font: 600 14px system-ui, sans-serif; letter-spacing: 0.2em; text-transform: uppercase; }
    @keyframes forge-spin { to { transform: rotate(360deg); } }`;
  document.head.appendChild(style);
  const el = document.createElement('div');
  el.id = 'forge-transition';
  el.innerHTML = '<div class="ring"></div><div class="label">Reforging</div>';
  document.body.appendChild(el);
  return {
    show(alpha) {
      el.style.display = alpha > 0.001 ? 'grid' : 'none';
      el.style.opacity = String(alpha);
    },
  };
}
