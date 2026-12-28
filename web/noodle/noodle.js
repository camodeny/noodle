// Noodle's browser runtime: WebGL, WebXR, input, sound and live updates. No libraries.
//
// The game is a plain .wasm file. It calls the functions in `createHost` and we call its `noodle_*` exports. Each frame
// we write poses and buttons into one float block (layout: crates/noodle/src/app.rs) and call `noodle_frame`.

const VIEWS = 8, HEAD = 56, HANDS = 64, MOUSE = 88;

export async function startNoodle({ canvas, ui = {}, assets = './assets/', wasmUrl, dev = false, xrScale = 1, leastScale = 0.75, fadeIn = 0.6, maxHz = 120, mvTest = false }) {
  const gl = canvas.getContext('webgl2', {
    xrCompatible: true, antialias: true, alpha: false, stencil: false, powerPreference: 'high-performance',
  });
  if (!gl) throw new Error('This browser has no WebGL 2');
  const multiviewExt = gl.getExtension('OCULUS_multiview') ?? gl.getExtension('OVR_multiview2');
  const timer = gl.getExtension('EXT_disjoint_timer_query_webgl2');
  const parallel = gl.getExtension('KHR_parallel_shader_compile');
  const aniso = gl.getExtension('EXT_texture_filter_anisotropic');
  const astc = gl.getExtension('WEBGL_compressed_texture_astc');

  const state = { session: null, perf: { frames: 0, engineMs: 0 }, swaps: 0, mode: 'flat', stats: null, gl, knobs: [0, 0, 0, 0], probe: null };
  const status = (m) => { if (ui.status) ui.status.textContent = m; };
  const report = (m) => { if (dev) fetch('/__noodle/xr', { method: 'POST', body: String(m).slice(0, 500) }).catch(() => {}); };

  // Where the main pass draws: the page, an XRWebGLLayer, or a two-layer multiview texture.
  const target = { kind: 'canvas', fb: null, viewports: [], width: 0, height: 0, multiview: false };

  // ---- the wasm side --------------------------------------------------------------------------------------------
  const programs = new Map(); // survives code swaps, so a new build doesn't recompile shaders
  const files = new Map();    // the same for assets
  const pictures = new Map(); // and for textures made from image files
  // What GL was last told, to skip telling it again. `SCRATCH` is the texture unit no shader reads.
  const SCRATCH = gl.TEXTURE7, was = { program: null, view: 0, bits: 0, bound: [] };
  gl.enable(gl.CULL_FACE);
  gl.vertexAttrib4f(13, 1, 1, 1, 1); // the tint of meshes that have no copies of their own
  let game = null;

  async function loadGame(url) {
    const host = createHost();
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url}: ${res.status}`);
    const { instance, module } = await WebAssembly.instantiateStreaming(res, { host: host.imports });
    host.attach(instance.exports, module);
    return host;
  }

  // Work that would hold up a frame waits for the gap after it, one piece at a time.
  const repaint = new Map(); // textures to paint again
  function between() {
    const [next] = repaint;
    if (next) {
      repaint.delete(next[0]);
      if (!next[0].gone) paintTexture(next[0], ...next[1]);
    } else if (game.answers && !game.dead) {
      try { game.takeAnswer(); } catch (e) { crashed(e); }
    }
  }

  function createHost() {
    let ex, module, u8, f32, vao = 0;
    const enabled = []; // per vertex array object, a bit for each attribute switched on
    const objects = [null], owned = new Map(), borrowed = new Map(), spare = [];
    const own = (o, free) => {
      const id = spare.pop() ?? objects.length;
      objects[id] = o; enabled[id] = 0;
      owned.set(id, () => free.call(gl, o));
      return id;
    };
    const views = () => { if (u8.buffer !== ex.memory.buffer) { u8 = new Uint8Array(ex.memory.buffer); f32 = new Float32Array(ex.memory.buffer); } };
    const mem = () => { views(); return u8; };
    const text = (p, n) => new TextDecoder().decode(mem().subarray(p, p + n));
    const pending = [], levels = [];
    // Meshes are simplified by more copies of the game in workers, on cores of their own, so frames keep coming.
    const helpers = [];
    let turn = 0, unfinished = 0, answer = null;
    const help = () => {
      const url = URL.createObjectURL(new Blob([`(${simplifier})()`], { type: 'text/javascript' }));
      const helper = new Worker(url);
      helpers.push(helper);
      URL.revokeObjectURL(url);
      helper.onmessage = (e) => levels.push(e.data);
      helper.onerror = (e) => console.error('noodle: simplifying meshes failed:', e.message);
      helper.postMessage(module);
    };
    const self = {
      framePtr: 0, waiting: 0, compiling: false,
      attach(exports, compiled) {
        ex = exports; module = compiled;
        u8 = new Uint8Array(ex.memory.buffer); f32 = new Float32Array(ex.memory.buffer);
      },
      init(saved) {
        self.framePtr = ex.noodle_init() >> 2;
        if (saved) { mem().set(saved, ex.noodle_alloc(saved.length)); mem().set(saved, ex.noodle_blob()); ex.noodle_load(); }
      },
      block() { views(); return f32.subarray(self.framePtr, self.framePtr + 128); },
      frame(now) {
        was.program = null; was.bound.length = 0;
        for (const p of pending.splice(0)) self.asset(p, files.get(p));
        ex.noodle_frame(now);
      },
      stats() { views(); const p = ex.noodle_stats() >> 2; return f32.slice(p, p + 10); },
      asset(path, data) {
        const name = new TextEncoder().encode(path);
        const p = ex.noodle_alloc(name.length + data.length);
        mem().set(name, p); u8.set(data, p + name.length);
        ex.noodle_asset(name.length);
      },
      get answers() { return levels.length; },
      get busy() { return unfinished > 0; },
      /// Take in one simplified mesh. Its indices go straight to the graphics chip.
      takeAnswer() {
        const { job, out, rest } = levels.shift(), at = ex.noodle_alloc(out.length);
        mem().set(out, at);
        answer = rest;
        ex.noodle_levels(job);
        answer = null;
        if (!--unfinished) lighter();
      },
      save() { const n = ex.noodle_save(); const p = ex.noodle_blob(); return mem().slice(p, p + n); },
      // Pictures stay for the next build, which most likely wants them again.
      dispose() { owned.forEach((f) => f()); borrowed.forEach((t) => t.users--); helpers.forEach((h) => h.terminate()); },
      picture(t, i) { self.waiting++; return loadPicture(t, i).catch((e) => status(String(e))).finally(() => self.waiting--); },
    };
    self.imports = {
      log(level, p, n) { (level ? console.error : console.log)(`noodle ${text(p, n)}`); if (level) status(text(p, n)); },
      request_asset(p, n) {
        const path = text(p, n);
        if (files.has(path)) return void pending.push(path);
        self.waiting++;
        fetchFile(path).then(() => pending.push(path)).catch((e) => status(String(e))).finally(() => self.waiting--);
      },
      haptic(side, amplitude, seconds) {
        for (const s of state.session?.inputSources ?? []) {
          if (s.handedness === (side ? 'right' : 'left')) s.gamepad?.hapticActuators?.[0]?.pulse(amplitude, seconds * 1000);
        }
      },
      tone,
      program(vp, vn, fp, fn) {
        const src = [text(vp, vn), text(fp, fn)], key = src.join('\0');
        if (!programs.has(key)) programs.set(key, compile(...src));
        objects.push(programs.get(key));
        return objects.length - 1;
      },
      program_state(p, wait) { const done = finish(objects[p], wait); self.compiling ||= !done; return done; },
      use_program(p) {
        const o = objects[p];
        if (!o.done && finish(o, true) !== 1) throw new Error(o.error);
        if (was.program !== o) gl.useProgram((was.program = o).program);
        if (o.view && o.at !== was.view) gl.uniform1i(o.view, (o.at = was.view));
      },
      create_buffer: () => own(gl.createBuffer(), gl.deleteBuffer),
      bind_buffer(t, b) { gl.bindBuffer(t, objects[b]); },
      buffer_data(t, p, n, usage) { gl.bufferData(t, mem(), usage, p, n); },
      buffer_size(t, n, usage) { gl.bufferData(t, n, usage); },
      buffer_sub_data(t, off, p, n) { if (n) gl.bufferSubData(t, off, mem(), p, n); },
      bind_uniform_buffer(slot, b) { gl.bindBufferBase(gl.UNIFORM_BUFFER, slot, objects[b]); },
      create_vao: () => own(gl.createVertexArray(), gl.deleteVertexArray),
      bind_vao(v) { vao = v; gl.bindVertexArray(objects[v]); },
      attrib(loc, size, type, norm, stride, off, divisor) {
        gl.vertexAttribPointer(loc, size, type, !!norm, stride, off);
        // Enabling sticks to the vertex array object, so it only has to happen once for each.
        const on = enabled[vao] ?? 0;
        if (on & (1 << loc)) return;
        enabled[vao] = on | (1 << loc);
        gl.enableVertexAttribArray(loc);
        if (divisor) gl.vertexAttribDivisor(loc, divisor);
      },
      draw(count, type, first, instances) { gl.drawElementsInstanced(gl.TRIANGLES, count, type, first, instances); },
      buffer_answer(t, usage) { gl.bufferData(t, answer, usage); },
      keep_loading() { self.compiling = true; },
      /// `all`: the game wants the indices too.
      simplify(job, all, p, n) {
        if (helpers.length < 2) help();
        const mesh = mem().slice(p, p + n);
        unfinished++;
        helpers[turn++ % helpers.length].postMessage({ job, all, mesh }, [mesh.buffer]);
      },
      delete(id) {
        owned.get(id)?.(); owned.delete(id);
        const t = borrowed.get(id);
        if (t && !--t.users) { pictures.delete(t.key); freeTexture(t); }
        borrowed.delete(id);
        objects[id] = null; spare.push(id);
      },

      // Textures. Flags: 1 repeat, 2 sRGB, 4 no mipmaps, 8 blocky.
      create_texture: (flags) => own(newTexture(1, flags), freeTexture),
      load_texture(p, n, flags) {
        const names = text(p, n), key = flags + ' ' + names;
        let t = pictures.get(key);
        if (!t) {
          const paths = names.split('\n');
          pictures.set(key, (t = { ...newTexture(paths.length, flags), paths, key, users: 0 }));
          paths.forEach((_, i) => self.picture(t, i));
        }
        t.users++;
        objects.push(t); borrowed.set(objects.length - 1, t);
        return objects.length - 1;
      },
      texture_pixels(id, w, h, p) {
        fillTexture(objects[id], w, h, mem().slice(p, p + w * h * 4));
      },
      // The first time at once. After that it can wait for the gap between two frames: `between` takes one at a time, and
      // only the latest of each.
      texture_canvas(id, w, h, p, n) {
        const t = objects[id], ops = text(p, n);
        if (!t.width) return paintTexture(t, w, h, ops);
        repaint.delete(t);
        repaint.set(t, [w, h, ops]);
      },
      measure_text(fp, fn, p, n) { const c = pad(); c.font = text(fp, fn); return c.measureText(text(p, n)).width; },
      bind_texture(unit, id) {
        const t = objects[id];
        if (was.bound[unit] === t) return;
        was.bound[unit] = t;
        gl.activeTexture(gl.TEXTURE0 + unit);
        gl.bindTexture(t.target, t.tex);
      },
      loads: () => loads,
      waiting: () => self.waiting,
      can_multiview: () => (multiviewExt && (navigator.xr || mvTest) ? 1 : 0),
      view_width: () => target.viewports[0]?.width ?? 1,
      view_height: () => target.viewports[0]?.height ?? 1,
      draw_fullscreen() { gl.drawArrays(gl.TRIANGLES, 0, 3); },
      /// The program and state in use, for real, but nowhere: graphics chips put off work until the first draw.
      draw_nowhere() {
        const v = gl.getParameter(gl.VIEWPORT);
        gl.viewport(0, 0, 0, 0);
        gl.bindVertexArray(null); vao = 0;
        gl.drawArrays(gl.TRIANGLES, 0, 3);
        gl.viewport(...v);
      },
      create_shadow_map(size) {
        const tex = gl.createTexture();
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, tex);
        gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT16, size, size);
        for (const [k, v] of [
          [gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR],
          [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE],
          [gl.TEXTURE_COMPARE_MODE, gl.COMPARE_REF_TO_TEXTURE], [gl.TEXTURE_COMPARE_FUNC, gl.LEQUAL],
        ]) gl.texParameteri(gl.TEXTURE_2D, k, v);
        const fb = gl.createFramebuffer();
        gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
        gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, tex, 0);
        gl.drawBuffers([gl.NONE]);
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        was.bound[0] = null;
        return own({ tex, fb, target: gl.TEXTURE_2D }, (o) => { gl.deleteTexture(o.tex); gl.deleteFramebuffer(o.fb); });
      },
      begin_shadow(id, size) {
        self.imports.state(0);
        was.view = 0;
        gl.bindFramebuffer(gl.FRAMEBUFFER, objects[id].fb);
        gl.viewport(0, 0, size, size);
        gl.enable(gl.DEPTH_TEST);
        gl.enable(gl.POLYGON_OFFSET_FILL);
        gl.polygonOffset(1.5, 3);
        gl.clear(gl.DEPTH_BUFFER_BIT);
      },
      end_shadow() { gl.disable(gl.POLYGON_OFFSET_FILL); },
      begin_main(view) {
        gl.bindFramebuffer(gl.FRAMEBUFFER, target.fb);
        const v = target.viewports[view];
        was.view = view;
        gl.viewport(v.x, v.y, v.width, v.height);
        gl.enable(gl.DEPTH_TEST);
        // Clearing colour too saves a tiled GPU from loading last frame's pixels.
        if (view === 0) gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
      },
      now: () => performance.now(),
      // Bits (render.rs has their names): 0-1 blending (solid, alpha, additive, premultiplied), 2 both sides,
      // 3 leave depth alone, 4 ignore depth, 5 draw at the far plane too.
      state(bits) {
        const changed = bits ^ was.bits, blend = bits & 3;
        if (!changed) return;
        was.bits = bits;
        if (changed & 3) {
          if (blend) {
            gl.enable(gl.BLEND);
            gl.blendFuncSeparate(blend === 3 ? gl.ONE : gl.SRC_ALPHA, blend === 2 ? gl.ONE : gl.ONE_MINUS_SRC_ALPHA, gl.ZERO, gl.ONE);
          } else gl.disable(gl.BLEND);
        }
        if (changed & 4) (bits & 4 ? gl.disable : gl.enable).call(gl, gl.CULL_FACE);
        if (changed & 8) gl.depthMask(!(bits & 8));
        if (changed & 48) gl.depthFunc(bits & 16 ? gl.ALWAYS : bits & 32 ? gl.LEQUAL : gl.LESS);
      },
    };
    return self;
  }

  /// The worker's whole program.
  function simplifier() {
    let ready;
    onmessage = async ({ data }) => {
      if (data instanceof WebAssembly.Module) {
        const host = Object.fromEntries(WebAssembly.Module.imports(data).map((i) => [i.name, () => 0]));
        ready = WebAssembly.instantiate(data, { host });
        return;
      }
      const { job, all, mesh } = data, { exports: ex } = await ready;
      let out = new Uint8Array(0), rest = out;
      try {
        const into = ex.noodle_work(mesh.length);
        new Uint8Array(ex.memory.buffer).set(mesh, into);
        const n = ex.noodle_simplify(), at = ex.noodle_work(0);
        out = new Uint8Array(ex.memory.buffer).slice(at, at + n);
        const count = new Uint32Array(out.buffer)[3], points = new Uint32Array(mesh.buffer)[0];
        if (!all && count) {
          rest = new Uint32Array(out.buffer, n - count * 4);
          rest = points > 0xffff ? rest.slice() : new Uint16Array(rest);
          out = out.slice(0, n - count * 4);
        }
      } catch (e) { console.error('noodle: a mesh could not be simplified, so it is always drawn whole:', e.message); }
      postMessage({ job, out, rest }, out.buffer === rest.buffer ? [out.buffer] : [out.buffer, rest.buffer]);
    };
  }

  // Compiling happens in the background where the browser can; `finish` collects the result.
  function compile(vs, fs) {
    const program = gl.createProgram();
    const shaders = [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]].map(([type, src]) => {
      const s = gl.createShader(type);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      gl.attachShader(program, s);
      return s;
    });
    gl.linkProgram(program);
    return { program, shaders, done: 0 };
  }
  /// 0 still compiling, 1 ready, 2 broken.
  function finish(o, wait) {
    if (o.done) return o.done;
    if (!wait && parallel && !gl.getProgramParameter(o.program, parallel.COMPLETION_STATUS_KHR)) return 0;
    if (!gl.getProgramParameter(o.program, gl.LINK_STATUS)) {
      o.error = 'shader: ' + (o.shaders.map((s) => gl.getShaderInfoLog(s)).find((l) => l) || gl.getProgramInfoLog(o.program));
      console.error(o.error); status(o.error);
      o.done = 2;
    } else {
      gl.useProgram(o.program); was.program = o;
      for (const [slot, name] of ['Frame', 'Look'].entries()) {
        const block = gl.getUniformBlockIndex(o.program, name);
        if (block !== gl.INVALID_INDEX) gl.uniformBlockBinding(o.program, block, slot);
      }
      // The shadow map is texture unit 0, the default; a look's own textures follow it.
      for (let i = 0; i < 4; i++) gl.uniform1i(gl.getUniformLocation(o.program, 'uTex' + i), i + 1);
      o.view = gl.getUniformLocation(o.program, 'uView'); o.at = 0;
      o.done = 1;
    }
    o.shaders.forEach((s) => gl.deleteShader(s));
    return o.done;
  }

  // ---- textures -------------------------------------------------------------------------------------------------
  let loads = 0; // pictures that have arrived, so far
  function newTexture(layers, flags) {
    const t = { tex: gl.createTexture(), target: layers > 1 || flags & 16 ? gl.TEXTURE_2D_ARRAY : gl.TEXTURE_2D, layers, flags, width: 0, height: 0 };
    gl.activeTexture(SCRATCH);
    gl.bindTexture(t.target, t.tex);
    const wrap = flags & 1 ? gl.REPEAT : gl.CLAMP_TO_EDGE, flat = flags & 8 ? gl.NEAREST : gl.LINEAR;
    gl.texParameteri(t.target, gl.TEXTURE_WRAP_S, wrap);
    gl.texParameteri(t.target, gl.TEXTURE_WRAP_T, wrap);
    gl.texParameteri(t.target, gl.TEXTURE_MAG_FILTER, flat);
    gl.texParameteri(t.target, gl.TEXTURE_MIN_FILTER, flags & 4 ? flat : flags & 8 ? gl.NEAREST_MIPMAP_LINEAR : gl.LINEAR_MIPMAP_LINEAR);
    if (aniso && !(flags & 12)) gl.texParameteri(t.target, aniso.TEXTURE_MAX_ANISOTROPY_EXT, 4);
    // Until the real thing arrives: one see-through texel.
    if (t.target === gl.TEXTURE_2D_ARRAY) gl.texImage3D(t.target, 0, gl.RGBA8, 1, 1, layers, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(layers * 4));
    else gl.texImage2D(t.target, 0, gl.RGBA8, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array(4));
    return t;
  }
  function freeTexture(t) { t.gone = true; gl.deleteTexture(t.tex); }
  /// `pixels`: bytes, or anything the browser can draw.
  function fillTexture(t, width, height, pixels, layer = 0) {
    gl.activeTexture(SCRATCH);
    gl.bindTexture(t.target, t.tex);
    const format = t.flags & 2 ? gl.SRGB8_ALPHA8 : gl.RGBA8, resized = t.width !== width || t.height !== height;
    Object.assign(t, { width, height });
    if (t.layers > 1) {
      if (resized) gl.texImage3D(t.target, 0, format, width, height, t.layers, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      gl.texSubImage3D(t.target, 0, 0, 0, layer, width, height, 1, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    } else if (resized) gl.texImage2D(t.target, 0, format, width, height, 0, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    else gl.texSubImage2D(t.target, 0, 0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, pixels);
    if (!(t.flags & 4)) gl.generateMipmap(t.target);
    loads++;
  }
  /// A KTX2 file of ASTC blocks, with its smaller versions and all its layers. It stays compressed on the graphics chip.
  function fillCompressed(t, data, path) {
    const v = new DataView(data), u32 = (o) => v.getUint32(o, true), kind = u32(12) - 157;
    const [width, height, , layers, faces, levels, packing] = [20, 24, 28, 32, 36, 40, 44].map(u32);
    if (v.getUint32(0) !== 0xab4b5458 || kind < 0 || kind > 27 || packing || faces !== 1) throw new Error(`${path}: only plain ASTC is read from .ktx2 files`);
    if (!astc) throw new Error(`${path}: this device can't read ASTC pictures`);
    if (Math.max(1, layers) > 1 && t.target !== gl.TEXTURE_2D_ARRAY) throw new Error(`${path}: has layers, so load it with load_texture_array`);
    const format = (kind & 1 && t.flags & 2 ? 0x93d0 : 0x93b0) + (kind >> 1), n = Math.max(1, layers), array = t.target === gl.TEXTURE_2D_ARRAY;
    gl.activeTexture(SCRATCH);
    gl.bindTexture(t.target, t.tex);
    for (let i = 0; i < levels; i++) {
      const w = Math.max(1, width >> i), h = Math.max(1, height >> i), blocks = new Uint8Array(data, Number(v.getBigUint64(80 + i * 24, true)), Number(v.getBigUint64(88 + i * 24, true)));
      if (array) gl.compressedTexImage3D(t.target, i, format, w, h, n, 0, blocks);
      else gl.compressedTexImage2D(t.target, i, format, w, h, 0, blocks);
    }
    gl.texParameteri(t.target, gl.TEXTURE_MAX_LEVEL, levels - 1);
    Object.assign(t, { width, height });
    loads++;
  }
  async function loadPicture(t, layer) {
    const turn = ++asked, path = t.paths[layer];
    const res = await fetch(assets + path, { cache: 'no-store' });
    if (!res.ok) throw new Error(`${path}: ${res.status}`);
    if (path.endsWith('.ktx2')) {
      const data = await res.arrayBuffer();
      if (isLatest(`picture ${layer} ${t.key}`, turn) && !t.gone) fillCompressed(t, data, path);
      return;
    }
    // The colours exactly as painted: no profile conversion, and nothing multiplied by alpha.
    const image = await createImageBitmap(await res.blob(), { premultiplyAlpha: 'none', colorSpaceConversion: 'none' });
    if (isLatest(`picture ${layer} ${t.key}`, turn) && !t.gone) {
      if (t.width && t.layers > 1 && (t.width !== image.width || t.height !== image.height)) {
        status(`${path}: every picture in a texture array has to be ${t.width}x${t.height}`);
      } else fillTexture(t, image.width, image.height, image, layer);
    }
    image.close();
  }

  // A canvas the game paints on by name: each line of `ops` is a method or `property=` of the browser's 2D canvas
  // and its arguments, split by tabs. Strings start with a quote. (See crates/noodle/src/canvas.rs.)
  let sheet = null;
  // In ordinary memory: the browser would rather paint on the graphics chip, and fetching it from there holds up a frame.
  const pad = () => (sheet ??= document.createElement('canvas').getContext('2d', { willReadFrequently: true }));
  function paintTexture(t, w, h, ops) {
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
    fillTexture(t, w, h, paintCanvas(w, h, ops));
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false); // array textures refuse it
  }
  function paintCanvas(width, height, ops) {
    const c = pad();
    c.canvas.width = width; c.canvas.height = height; // also clears it and forgets every setting
    for (const line of ops.split('\n')) {
      const [name, ...words] = line.split('\t'), args = words.map((w) => (w[0] === "'" ? w.slice(1) : Number(w)));
      if (!name) continue;
      if (!name.endsWith('=')) { c[name](...args); continue; }
      const [property, kind] = name.slice(0, -1).split(':');
      if (!kind) { c[property] = args[0]; continue; }
      const g = kind === 'linear' ? c.createLinearGradient(...args.splice(0, 4)) : c.createRadialGradient(...args.splice(0, 6));
      while (args.length) g.addColorStop(...args.splice(0, 2));
      c[property] = g;
    }
    return c.canvas;
  }

  // Answers can come back in another order than they were asked for: an older one never replaces a newer one.
  let asked = 0;
  const arrived = new Map();
  const isLatest = (what, turn) => (arrived.get(what) ?? 0) < turn && !!arrived.set(what, turn);
  async function fetchFile(path) {
    const turn = ++asked;
    const res = await fetch(assets + path, { cache: 'no-store' });
    if (!res.ok) throw new Error(`${path}: ${res.status}`);
    const data = new Uint8Array(await res.arrayBuffer());
    if (isLatest('file ' + path, turn)) files.set(path, data);
  }

  // ---- sound ----------------------------------------------------------------------------------------------------
  let audio = null, noiseBuffer = null;
  const wakeAudio = () => {
    audio ??= new AudioContext();
    if (audio.state === 'suspended') audio.resume();
  };
  window.addEventListener('pointerdown', wakeAudio);
  function tone(from, to, seconds, volume, noise, x, y, z) {
    if (audio?.state !== 'running') return;
    const t = audio.currentTime, end = t + seconds;
    const pan = new PannerNode(audio, { panningModel: 'HRTF', refDistance: 1, positionX: x, positionY: y, positionZ: z });
    const env = new GainNode(audio, { gain: volume });
    env.gain.exponentialRampToValueAtTime(0.0001, end);
    env.connect(pan).connect(audio.destination);
    const osc = new OscillatorNode(audio, { type: 'triangle', frequency: from });
    osc.frequency.exponentialRampToValueAtTime(to, end);
    osc.connect(new GainNode(audio, { gain: 1 - noise })).connect(env);
    osc.start(t); osc.stop(end);
    osc.onended = () => pan.disconnect();
    if (noise > 0) {
      if (!noiseBuffer) {
        noiseBuffer = audio.createBuffer(1, audio.sampleRate / 2, audio.sampleRate);
        noiseBuffer.getChannelData(0).forEach((_, i, a) => { a[i] = Math.random() * 2 - 1; });
      }
      const n = new AudioBufferSourceNode(audio, { buffer: noiseBuffer });
      n.connect(new GainNode(audio, { gain: noise })).connect(env);
      n.start(t); n.stop(end);
    }
  }

  // ---- desktop simulator ----------------------------------------------------------------------------------------
  // Mouse and keyboard produce the same head, hands and buttons a headset would.
  const sim = { yaw: 0, pitch: 0, reach: 0.45, keys: new Set(), mouse: [false, false, false], moved: [0, 0, 0], taken: false, last: 0 };
  window.addEventListener('keydown', (e) => {
    if (['Space', 'Tab', 'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(e.code)) e.preventDefault();
    sim.keys.add(e.code);
  });
  window.addEventListener('keyup', (e) => sim.keys.delete(e.code));
  window.addEventListener('blur', () => { sim.keys.clear(); sim.mouse.fill(false); });
  canvas.addEventListener('contextmenu', (e) => e.preventDefault());
  canvas.addEventListener('mousedown', (e) => {
    if (document.pointerLockElement !== canvas) return void canvas.requestPointerLock?.();
    sim.mouse[e.button] = true;
  });
  window.addEventListener('mouseup', (e) => { sim.mouse[e.button] = false; });
  window.addEventListener('mousemove', (e) => {
    if (document.pointerLockElement !== canvas) return;
    sim.moved[0] += e.movementX; sim.moved[1] += e.movementY;
    if (!sim.taken) look(e.movementX * 0.0025, e.movementY * 0.0025);
  });
  const look = (right, down) => { sim.yaw -= right; sim.pitch = Math.max(-1.54, Math.min(1.54, sim.pitch - down)); };
  canvas.addEventListener('wheel', (e) => {
    e.preventDefault();
    sim.moved[2] -= Math.sign(e.deltaY);
    if (!sim.taken) sim.reach = Math.max(0.2, Math.min(1.5, sim.reach - Math.sign(e.deltaY) * 0.05));
  }, { passive: false });
  document.addEventListener('pointerlockchange', () => {
    const locked = document.pointerLockElement === canvas;
    ui.hint?.classList.toggle('hidden', locked);
    ui.crosshair?.classList.toggle('hidden', !locked);
  });

  function simulate(d, now) {
    const key = (k) => (sim.keys.has(k) ? 1 : 0);
    const dt = Math.min(0.05, (now - sim.last) / 1000);
    sim.last = now;
    look((key('ArrowRight') - key('ArrowLeft')) * 1.8 * dt, (key('ArrowDown') - key('ArrowUp')) * 1.2 * dt);
    // The game may want the mouse to itself: it is always told what the mouse did, and says when to leave the head alone.
    sim.taken = d[MOUSE + 3] > 0;
    d.set(sim.moved, MOUSE);
    sim.moved.fill(0);
    const cy = Math.cos(sim.yaw / 2), sy = Math.sin(sim.yaw / 2), cp = Math.cos(sim.pitch / 2), sp = Math.sin(sim.pitch / 2);
    const q = [cy * sp, sy * cp, -sy * sp, cy * cp], head = [0, 1.6, 0];
    const at = ([x, y, z]) => {
      const [a, b, c, w] = q;
      const tx = 2 * (b * z - c * y), ty = 2 * (c * x - a * z), tz = 2 * (a * y - b * x);
      return [head[0] + x + w * tx + b * tz - c * ty, head[1] + y + w * ty + c * tx - a * tz, head[2] + z + w * tz + a * ty - b * tx];
    };
    d[1] = 1;
    d[2] = key('Space') - key('ControlLeft');
    d.set([...head, ...q], HEAD);
    const count = mvTest ? 2 : 1;
    d[0] = count;
    const aspect = target.width / target.height, f = 1 / Math.tan((75 * Math.PI) / 360), near = 0.05, far = 1000;
    for (let i = 0; i < count; i++) {
      d.set([...at([count === 2 ? (i - 0.5) * 0.064 : 0, 0, 0]), ...q], VIEWS + i * 24);
      const p = VIEWS + i * 24 + 7;
      d.fill(0, p, p + 16);
      d[p] = f / aspect; d[p + 5] = f; d[p + 10] = (far + near) / (near - far); d[p + 11] = -1; d[p + 14] = (2 * far * near) / (near - far);
    }
    const run = key('ShiftLeft') ? 2.5 : 1;
    const hand = (o, grip, aim, b) => { d[o] = 1; d.set([...at(grip), ...q], o + 1); d.set([...at(aim), ...q], o + 8); d.set(b, o + 15); };
    const [lx, ly] = [key('KeyD') - key('KeyA'), key('KeyW') - key('KeyS')], l = Math.hypot(lx, ly) || 1;
    hand(HANDS, [-0.22, -0.28, -0.35], [-0.22, -0.28, -0.35],
      [key('KeyZ'), key('KeyX'), (lx / l) * run, (ly / l) * run, 0, key('KeyF'), key('KeyG'), key('Tab')]);
    // The right ray leaves from the eye, so the crosshair aims it. Q/C snap-turn, T aims a teleport.
    hand(HANDS + 32, [0.18, -0.22, -sim.reach], [0, 0, 0],
      [sim.mouse[0] ? 1 : 0, sim.mouse[2] ? 1 : 0, key('KeyC') - key('KeyQ'), key('KeyT'), 0, key('KeyE'), key('KeyR') || key('KeyB'), 0]);
  }

  // ---- frames ---------------------------------------------------------------------------------------------------
  const meter = createMeter();
  let ready = false;
  // A crash in the game mustn't take the page or the VR session with it: stop calling it and wait for a fixed build.
  function crashed(e) {
    game.dead = true;
    console.error('noodle: the game crashed', e);
    status(`The game crashed (${e.message ?? e}). Fix it and save, or reload.`);
    report(`game crashed: ${e}`);
  }
  function giveAsset(path) {
    if (game.dead) return;
    try { game.asset(path, files.get(path)); } catch (e) { crashed(e); }
  }
  function runFrame(now) {
    if (game.dead) return;
    game.block().set(state.knobs, 4);
    game.compiling = false;
    const t0 = performance.now();
    meter.gpuBegin();
    try { game.frame(now / 1000); } catch (e) { crashed(e); } finally { meter.gpuEnd(); }
    const ms = performance.now() - t0;
    state.perf.frames++; state.perf.engineMs += ms;
    meter.add(t0, ms); fit.cpu = ms;
    if (repaint.size || game.answers) setTimeout(between);
    if (cloths.some((c) => c && !finish(c, false))) game.compiling = true;
    if (!ready && !game.waiting && !game.compiling) { ready = true; ui.loading?.classList.add('hidden'); }
  }

  const resize = () => {
    if (state.session) return;
    const dpr = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.max(1, Math.round(canvas.clientWidth * dpr));
    canvas.height = Math.max(1, Math.round(canvas.clientHeight * dpr));
  };
  new ResizeObserver(resize).observe(canvas);
  resize();

  let mvDebug = null;
  function flatLoop(now) {
    if (state.session) return;
    requestAnimationFrame(flatLoop);
    const { width, height } = canvas;
    const d = game.block();
    if (mvTest) {
      if (mvDebug?.width !== width >> 1 || mvDebug?.height !== height) mvDebug = createMultiviewTest(width >> 1, height);
      Object.assign(target, { kind: 'mvtest', fb: mvDebug.fb, viewports: [{ x: 0, y: 0, width: width >> 1, height }], width: width >> 1, height, multiview: true });
    } else {
      Object.assign(target, { kind: 'canvas', fb: null, viewports: [{ x: 0, y: 0, width, height }], width, height, multiview: false });
    }
    simulate(d, now);
    d[3] = target.multiview ? 1 : 0;
    runFrame(now);
    mvDebug?.present(width, height);
  }

  // ---- WebXR ----------------------------------------------------------------------------------------------------
  let xr = null;
  const supported = !!navigator.xr && (await navigator.xr.isSessionSupported('immersive-vr').catch(() => false));
  if (ui.vrButton) {
    ui.vrButton.disabled = !supported;
    ui.vrButton.textContent = supported ? 'Enter VR' : 'VR not available';
    ui.vrButton.onclick = () => (state.session ? state.session.end() : enterVR());
  }

  // Start at the headset's highest refresh rate. If the game can't hold it, a steady lower rate looks far better than
  // a high one with dropped frames, so step down.
  // After a while without trouble, try the next rate up; twice as long after each time that didn't work out.
  let rates = [], allRates = [], hz = 0, slow = 0, calm = 0, enough = 8;
  async function nextRate(session) {
    if (!rates.length) return;
    hz = rates.shift(); slow = calm = 0;
    await session.updateTargetFrameRate(hz).catch((e) => report(`${hz} Hz refused: ${e}`));
    report(`asked for ${hz} Hz, running at ${session.frameRate ?? '?'} Hz`);
  }
  // When the graphics chip can't quite keep up, a slightly softer picture is far easier on the eyes than missed frames.
  // Lower the resolution a little at a time, and try for more again once all has been well for a while.
  const fit = (state.fit = { scale: 1, last: 0, lost: [], frame: 0, wait: 0, patience: 240, raised: 0, cpu: 0 });
  function fitResolution(time, views) {
    const rate = state.session.frameRate ?? hz, frames = ((time - fit.last) * rate) / 1000, n = ++fit.frame;
    fit.last = time;
    // How many frames' worth of time went missing in the last second. Not how many came late: the headset evens out its
    // clock. One or two are normal: with less to do it slows its graphics chip down, sometimes a little too far. Long gaps are hitches or pauses, and a busy processor isn't helped by fewer pixels.
    fit.lost.push(frames < 3.5 && fit.cpu < 600 / rate ? frames - 1 : 0);
    if (fit.lost.length > rate) fit.lost.shift();
    const lost = fit.lost.reduce((a, b) => a + b, 0);
    if (rate && !state.probe && n > fit.wait) {
      if (lost > 4.5 && fit.scale > leastScale) {
        // Going back up was a mistake: leave it longer next time.
        if (fit.raised && n - fit.raised < rate * 10) fit.patience = Math.min(fit.patience * 2, 10000);
        fit.scale = Math.max(leastScale, fit.scale - 0.08);
        fit.lost.length = 0; fit.wait = n + rate / 3; fit.raised = 0;
      } else if (lost < 2.5 && fit.scale < 1 && n > fit.wait + fit.patience) {
        fit.scale = Math.min(1, fit.scale + 0.08);
        fit.wait = fit.raised = n;
      }
    }
    for (const v of views) v.requestViewportScale?.(state.probe ? 1 : fit.scale);
  }
  // VR starts in the dark. The graphics driver stumbles over each shader the first time it is used there, so the game is
  // drawn behind a black curtain until frames come steadily, and then fades in.
  const curtain = (state.curtain = { dark: 0, since: 0, last: 0, steady: 0, lifting: 0 });
  const cloth = (both) => compile(
    `#version 300 es\n${both ? '#extension GL_OVR_multiview2 : require\nlayout(num_views=2) in;\n' : ''}void main() { gl_Position = vec4(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0, 0.0, 1.0); }`,
    '#version 300 es\nprecision mediump float;\nuniform float dark;\nout vec4 color;\nvoid main() { color = vec4(0.0, 0.0, 0.0, dark); }');
  const cloths = fadeIn ? [cloth(false), multiviewExt && cloth(true)] : [];
  function drawCurtain(time) {
    if (!curtain.dark) return;
    curtain.since ||= time;
    const gap = time - curtain.last, period = 1000 / (state.session.frameRate || 72), age = time - curtain.since;
    curtain.last = time;
    curtain.steady = gap < period * 1.5 ? curtain.steady + gap : 0;
    // A quarter of a second without trouble will do, and nobody waits longer than a second and a half.
    if (!curtain.lifting && ((age > 500 && curtain.steady > 250) || age > 1500)) curtain.lifting = time;
    const t = curtain.lifting ? Math.min(1, (time - curtain.lifting) / (fadeIn * 1000)) : 0;
    curtain.dark = 1 - t * t * (3 - 2 * t);
    const o = cloths[target.multiview ? 1 : 0];
    if (!curtain.dark || finish(o, true) !== 1) return void (curtain.dark = 0);
    game.imports.state(1 | 4 | 8 | 16); // blend, both sides, leave depth alone, over everything
    gl.useProgram((was.program = o).program);
    gl.uniform1f((o.dark ??= gl.getUniformLocation(o.program, 'dark')), curtain.dark);
    game.imports.bind_vao(0);
    for (const v of target.viewports) { gl.viewport(v.x, v.y, v.width, v.height); gl.drawArrays(gl.TRIANGLES, 0, 3); }
    game.imports.state(0);
  }
  // The meshes have their simpler versions now, so a rate that was too much while loading may be fine after all.
  function lighter() {
    if (!state.session || state.probe || !(hz < allRates[0])) return;
    rates = [...allRates];
    nextRate(state.session);
  }
  function holdRate(fps) {
    if (state.probe) return; // a stress test overloads things on purpose
    slow = fps < hz * 0.95 && fit.scale <= leastScale ? slow + 1 : 0;
    // Two bad stretches in a row, so one hitch while loading doesn't count.
    if (slow >= 2 && rates.length && state.session) return void nextRate(state.session);
    calm = fps > hz * 0.98 && fit.scale === 1 && hz < allRates[0] ? calm + 1 : 0;
    if (calm < enough) return;
    enough = Math.min(enough * 2, 128);
    rates = allRates.slice(allRates.indexOf(hz) - 1);
    nextRate(state.session);
  }

  async function enterVR() {
    wakeAudio();
    let session;
    try {
      session = await navigator.xr.requestSession('immersive-vr', {
        requiredFeatures: ['local-floor'], optionalFeatures: ['layers', 'hand-tracking'],
      });
      await gl.makeXRCompatible();
      xr = (await multiviewTarget(session)) ?? (await plainTarget(session));
      xr.space = await session.requestReferenceSpace('local-floor');
      allRates = [...(session.supportedFrameRates ?? [])].filter((r) => r >= 72 && r <= maxHz).sort((x, y) => y - x);
      rates = [...allRates]; enough = 8;
    } catch (e) {
      console.error('noodle: could not enter VR', e);
      report(`could not enter VR: ${e}`);
      status(`Could not enter VR: ${e.message ?? e}`);
      await session?.end().catch(() => {});
      return;
    }
    session.addEventListener('end', () => {
      state.session = null; state.mode = 'flat';
      if (ui.vrButton) ui.vrButton.textContent = 'Enter VR';
      if (state.stats) status(`Last VR session: ${meter.line(state.stats)}`);
      meter.reset();
      resize();
      requestAnimationFrame(flatLoop);
    });
    state.session = session; state.mode = xr.kind;
    Object.assign(fit, { scale: 1, last: 0, lost: [], wait: fit.frame + 60, patience: 240, raised: 0 });
    status('');
    meter.reset();
    if (ui.vrButton) ui.vrButton.textContent = 'Exit VR';
    report(`VR started: ${xr.kind} ${xr.width}x${xr.height} per eye, ${session.frameRate ?? '?'} Hz`);
    Object.assign(curtain, { dark: fadeIn ? 1 : 0, since: 0, steady: 0, lifting: 0 });
    session.requestAnimationFrame(xrFrame);
    // Not before: a Quest only answers once frames are coming. While meshes are still drawn whole, 90 Hz is plenty: `lighter`
    // asks for more.
    if (game.busy) rates = rates.filter((r) => r <= 90);
    nextRate(session);
  }

  // Best case: the compositor's own two-layer texture, filled for both eyes at once with on-tile antialiasing.
  async function multiviewTarget(session) {
    if (!multiviewExt || typeof XRWebGLBinding === 'undefined' || !session.enabledFeatures?.includes('layers')) return null;
    try {
      const binding = new XRWebGLBinding(session, gl);
      const layer = binding.createProjectionLayer({
        textureType: 'texture-array', colorFormat: gl.RGBA8, depthFormat: gl.DEPTH_COMPONENT24, scaleFactor: xrScale,
      });
      // Render the edges of the lens at lower resolution; the eye can't resolve them there anyway.
      if ('fixedFoveation' in layer) layer.fixedFoveation = 1;
      await session.updateRenderState({ layers: [layer], depthNear: 0.05, depthFar: 1000 });
      const fb = gl.createFramebuffer();
      const msaa = !!multiviewExt.framebufferTextureMultisampleMultiviewOVR;
      const width = layer.textureWidth, height = layer.textureHeight;
      let ownDepth = null;
      return {
        kind: msaa ? 'multiview + 4x MSAA' : 'multiview', width, height,
        begin(pose) {
          const sub = binding.getViewSubImage(layer, pose.views[0]);
          // Not used, but the headset has to hear which part of its own picture the other eye gets, too.
          if (pose.views[1]) binding.getViewSubImage(layer, pose.views[1]);
          let depth = sub.depthStencilTexture;
          if (!depth) {
            if (!ownDepth) {
              ownDepth = gl.createTexture();
              gl.activeTexture(SCRATCH);
              gl.bindTexture(gl.TEXTURE_2D_ARRAY, ownDepth);
              gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, gl.DEPTH_COMPONENT24, width, height, 2);
            }
            depth = ownDepth;
          }
          gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, fb);
          for (const [point, tex] of [[gl.COLOR_ATTACHMENT0, sub.colorTexture], [gl.DEPTH_ATTACHMENT, depth]]) {
            if (msaa) multiviewExt.framebufferTextureMultisampleMultiviewOVR(gl.DRAW_FRAMEBUFFER, point, tex, 0, 4, 0, 2);
            else multiviewExt.framebufferTextureMultiviewOVR(gl.DRAW_FRAMEBUFFER, point, tex, 0, 0, 2);
          }
          Object.assign(target, { kind: 'multiview', fb, viewports: [sub.viewport], width, height, multiview: true });
        },
        end() {
          if (ownDepth) gl.invalidateFramebuffer(gl.DRAW_FRAMEBUFFER, [gl.DEPTH_ATTACHMENT]);
          // Pictures may be uploaded before the next frame; make sure it binds afresh.
          gl.bindFramebuffer(gl.FRAMEBUFFER, null);
        },
      };
    } catch (e) {
      report(`multiview unavailable: ${e}`);
      return null;
    }
  }

  // Works everywhere: one wide framebuffer, each eye drawn in turn.
  async function plainTarget(session) {
    const layer = new XRWebGLLayer(session, gl, { antialias: true, alpha: false, framebufferScaleFactor: xrScale });
    if ('fixedFoveation' in layer) layer.fixedFoveation = 1;
    await session.updateRenderState({ baseLayer: layer, depthNear: 0.05, depthFar: 1000 });
    return {
      kind: 'two-pass', width: layer.framebufferWidth >> 1, height: layer.framebufferHeight,
      begin(pose) {
        const viewports = pose.views.slice(0, 2).map((v) => layer.getViewport(v));
        Object.assign(target, { kind: 'layer', fb: layer.framebuffer, viewports, width: layer.framebufferWidth, height: layer.framebufferHeight, multiview: false });
      },
      end() {},
    };
  }

  const grips = [];
  function xrFrame(time, frame) {
    const session = frame.session;
    if (session !== state.session) return;
    session.requestAnimationFrame(xrFrame);
    const pose = frame.getViewerPose(xr.space);
    if (!pose) return;
    const d = game.block();
    const put = (o, t) => {
      const { position: p, orientation: q } = t;
      d[o] = p.x; d[o + 1] = p.y; d[o + 2] = p.z; d[o + 3] = q.x; d[o + 4] = q.y; d[o + 5] = q.z; d[o + 6] = q.w;
    };
    d.fill(0);
    d[0] = Math.min(2, pose.views.length);
    for (let i = 0; i < d[0]; i++) {
      put(VIEWS + i * 24, pose.views[i].transform);
      d.set(pose.views[i].projectionMatrix, VIEWS + i * 24 + 7);
    }
    put(HEAD, pose.transform);
    for (const src of session.inputSources) {
      const side = ['left', 'right'].indexOf(src.handedness);
      if (side < 0) continue;
      const aim = frame.getPose(src.targetRaySpace, xr.space);
      if (!aim) continue;
      // If only the grip is lost, the hand stays put for a moment: the aim pose is somewhere else entirely.
      const found = src.gripSpace && frame.getPose(src.gripSpace, xr.space);
      if (found) grips[side] = { pose: found, time };
      const grip = found || (src.gripSpace && time - grips[side]?.time < 200 ? grips[side].pose : aim);
      const o = HANDS + side * 32;
      d[o] = 1;
      put(o + 1, grip.transform);
      put(o + 8, aim.transform);
      const g = src.gamepad;
      if (!g) continue;
      const b = (i) => g.buttons[i]?.value ?? 0;
      d[o + 15] = b(0);
      // Tracked hands have no grip button; pinching both uses and grabs.
      d[o + 16] = src.hand ? b(0) : b(1);
      d[o + 17] = g.axes[2] ?? 0; d[o + 18] = -(g.axes[3] ?? 0);
      // Button 6 is the thumb's resting place, not a button. Menu comes after it, or at 12 in some Quest browsers.
      for (const [k, i] of [[19, 3], [20, 4], [21, 5], [22, 7], [22, 12]]) d[o + k] ||= g.buttons[i]?.pressed ? 1 : 0;
    }
    fitResolution(time, pose.views);
    xr.begin(pose);
    d[3] = target.multiview ? 1 : 0;
    runFrame(time);
    drawCurtain(time);
    xr.end();
  }

  // ---- measuring ------------------------------------------------------------------------------------------------
  function createMeter() {
    let cpu = [], gaps = [], last = 0, query = null, waiting = [], gpu = [];
    const mid = (a, q) => (a.length ? [...a].sort((x, y) => x - y)[Math.min(a.length - 1, Math.floor(a.length * q))] : NaN);
    return {
      reset() { cpu = []; gaps = []; gpu = []; last = 0; },
      gpuBegin() {
        // Drawing both eyes at once isn't allowed while a timer is running: the draws would be dropped.
        if (!timer || target.multiview || waiting.length > 4) return;
        query = gl.createQuery();
        gl.beginQuery(timer.TIME_ELAPSED_EXT, query);
      },
      gpuEnd() {
        if (query) { gl.endQuery(timer.TIME_ELAPSED_EXT); waiting.push(query); query = null; }
        while (waiting.length && gl.getQueryParameter(waiting[0], gl.QUERY_RESULT_AVAILABLE)) {
          const q = waiting.shift();
          if (!gl.getParameter(timer.GPU_DISJOINT_EXT)) { const g = gl.getQueryParameter(q, gl.QUERY_RESULT) / 1e6; gpu.push(g); state.probe?.gpu.push(g); }
          gl.deleteQuery(q);
        }
      },
      add(now, ms) {
        if (state.probe) { const s = game.stats(), p = state.probe; p.cpu.push(ms); if (last) p.gap.push(now - last); p.physics.push(s[6]); p.particles.push(s[7]); p.render.push(s[8]); }
        if (last) gaps.push(now - last);
        last = now; cpu.push(ms);
        if (cpu.length < 240) return;
        const s = game.stats();
        const frame = gaps.reduce((a, b) => a + b, 0) / gaps.length;
        state.stats = { mode: state.mode, fps: 1000 / frame, cpu: mid(cpu, 0.5), cpu95: mid(cpu, 0.95), gpu: mid(gpu, 0.5), worst: mid(gaps, 0.99), scale: fit.scale, draws: s[0], triangles: s[2], awake: s[5], bodies: s[4] };
        if (state.session) { report(this.line(state.stats)); holdRate(state.stats.fps); }
        cpu = []; gaps = []; gpu = [];
      },
      line: (s) => `${s.mode} | ${s.fps.toFixed(1)} fps, engine ${s.cpu.toFixed(2)} ms (95%: ${s.cpu95.toFixed(2)}), gpu ${Number.isNaN(s.gpu) ? 'n/a' : s.gpu.toFixed(2) + ' ms'}, slowest frame ${s.worst.toFixed(1)} ms, ${s.draws} draws, ${s.triangles} tris, ${s.awake}/${s.bodies} bodies awake${s.scale < 1 ? `, resolution ${Math.round(s.scale * 100)}%` : ''}`,
    };
  }

  // Draw to a two-layer texture the way a headset would, then show both layers side by side on the page.
  function createMultiviewTest(width, height) {
    if (!multiviewExt) throw new Error('?mvtest needs a browser with OVR_multiview2');
    const array = (fmt) => {
      const t = gl.createTexture();
      gl.activeTexture(SCRATCH);
      gl.bindTexture(gl.TEXTURE_2D_ARRAY, t);
      gl.texStorage3D(gl.TEXTURE_2D_ARRAY, 1, fmt, width, height, 2);
      return t;
    };
    const color = array(gl.RGBA8), depth = array(gl.DEPTH_COMPONENT24), fb = gl.createFramebuffer(), read = gl.createFramebuffer();
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, fb);
    multiviewExt.framebufferTextureMultiviewOVR(gl.DRAW_FRAMEBUFFER, gl.COLOR_ATTACHMENT0, color, 0, 0, 2);
    multiviewExt.framebufferTextureMultiviewOVR(gl.DRAW_FRAMEBUFFER, gl.DEPTH_ATTACHMENT, depth, 0, 0, 2);
    return {
      fb, width, height,
      present() {
        // The page's canvas is antialiased and can't be a blit target of another size, so read back instead.
        const px = new Uint8Array(width * height * 4);
        // Both bindings at once: Chrome can lose track of which is which after a picture or canvas was uploaded, and
        // the attachment below would then land on the framebuffer we draw to.
        gl.bindFramebuffer(gl.FRAMEBUFFER, read);
        mvTest.canvas.width = width * 2; mvTest.canvas.height = height;
        const ctx = mvTest.canvas.getContext('2d');
        for (let i = 0; i < 2; i++) {
          gl.framebufferTextureLayer(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, color, 0, i);
          gl.readPixels(0, 0, width, height, gl.RGBA, gl.UNSIGNED_BYTE, px);
          const img = ctx.createImageData(width, height);
          for (let y = 0; y < height; y++) img.data.set(px.subarray((height - 1 - y) * width * 4, (height - y) * width * 4), y * width * 4);
          ctx.putImageData(img, i * width, 0);
        }
        gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      },
    };
  }

  // ---- live updates ---------------------------------------------------------------------------------------------
  // The new build is downloaded and compiled while the old one keeps running. The switch itself happens between two
  // frames: carry the state over, start the new build with cached shaders and assets, and carry on.
  async function swapCode(url) {
    const turn = ++asked, next = await loadGame(url);
    if (!isLatest('code', turn)) return next.dispose();
    const t0 = performance.now(), old = game;
    try {
      // What a crashed game remembers may be what crashed it.
      next.init(old.dead ? undefined : old.save());
    } catch (e) {
      next.dispose();
      console.error('noodle: the new build failed to start, keeping the old one', e);
      return status(`New build failed to start: ${e.message ?? e}`);
    }
    game = next;
    old.dispose();
    state.swaps++; state.swapMs = performance.now() - t0;
    status('');
    console.log(`noodle: new build live in ${state.swapMs.toFixed(1)} ms`);
    report(`new build live in ${state.swapMs.toFixed(1)} ms`);
  }
  if (dev) {
    const events = new EventSource('/__noodle/events');
    const on = (name, f) => events.addEventListener(name, (e) => f(JSON.parse(e.data)));
    on('asset', async ({ path }) => {
      const used = [...pictures.values()].filter((t) => t.paths.includes(path));
      if (used.length) return void used.forEach((t) => game.picture(t, t.paths.indexOf(path)));
      await fetchFile(path); giveAsset(path);
    });
    on('building', () => status('Building…'));
    on('build-error', ({ message }) => { console.error(message); status(message); });
    on('code', ({ url }) => swapCode(url).catch((e) => status(String(e))));
    on('page', () => (state.session ? status('The page runtime changed: reload when you leave VR') : location.reload()));
  }

  game = await loadGame(wasmUrl);
  game.init();
  requestAnimationFrame(flatLoop);
  return { state, enterVR, report, swapCode, sim, wasm: {}, get game() { return game; } };
}

/// Meta's headset emulator, for trying VR in a desktop browser.
export async function installEmulator() {
  const { XRDevice, metaQuest3 } = await import('https://cdn.jsdelivr.net/npm/iwer@2.8.0/+esm');
  const device = new XRDevice(metaQuest3);
  device.installRuntime({ forceInstall: true });
  window.noodleXrDevice = device;
}
