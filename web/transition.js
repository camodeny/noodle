// Forge transition space: a small head-tracked scene drawn with raw WebGL2, used while the
// game itself can't render (e.g. during a live code swap). It is drawn per eye, straight into
// the XR layer, so you can keep looking around instead of staring at a frozen frame.
//
// It shares the WebGL context with wgpu, so every bit of GL state it touches is saved and restored.

const VERT = `#version 300 es
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

const FRAG = `#version 300 es
precision highp float;
uniform mat4 uInvVP;
uniform vec4 uVp;          // viewport x, y, w, h (pixels)
uniform float uTime;
uniform float uAlpha;
uniform vec3 uRingC;       // portal center
uniform vec3 uRingN;       // portal normal (towards the viewer)
uniform vec3 uRingR;       // portal right axis
out vec4 outColor;

float hash(vec3 p) {
  p = fract(p * 0.3183099 + 0.1);
  p *= 17.0;
  return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

void main() {
  vec2 ndc = (gl_FragCoord.xy - uVp.xy) / uVp.zw * 2.0 - 1.0;
  vec4 a = uInvVP * vec4(ndc, -1.0, 1.0);
  vec4 b = uInvVP * vec4(ndc, 1.0, 1.0);
  vec3 ro = a.xyz / a.w;
  vec3 rd = normalize(b.xyz / b.w - ro);

  // Night sky with a warm horizon.
  vec3 col = mix(vec3(0.10, 0.05, 0.09), vec3(0.015, 0.02, 0.045), smoothstep(-0.05, 0.6, rd.y));

  // Twinkling stars.
  vec3 cell = floor(rd * 220.0);
  float s = hash(cell);
  col += vec3(0.9, 0.95, 1.0) * step(0.9965, s) * (0.55 + 0.45 * sin(uTime * 3.0 + s * 60.0)) * smoothstep(-0.1, 0.2, rd.y);

  // Infinite grid floor with energy waves rolling out from the portal.
  if (rd.y < -0.001) {
    float t = -ro.y / rd.y;
    vec3 p = ro + rd * t;
    vec2 g = abs(fract(p.xz) - 0.5) / max(fwidth(p.xz), vec2(1e-4));
    float line = 1.0 - min(min(g.x, g.y), 1.0);
    float fade = exp(-t * 0.09);
    float d = length(p.xz - uRingC.xz);
    float wave = pow(0.5 + 0.5 * sin(d * 2.5 - uTime * 3.5), 4.0);
    col += vec3(1.0, 0.48, 0.24) * line * fade * (0.25 + 0.9 * wave);
    col += vec3(0.4, 0.15, 0.05) * fade * wave * 0.08;
  }

  // Portal ring: spinning dashes plus a soft core.
  float denom = dot(rd, uRingN);
  if (abs(denom) > 1e-4) {
    float t = dot(uRingC - ro, uRingN) / denom;
    if (t > 0.0) {
      vec3 p = ro + rd * t - uRingC;
      vec3 up = cross(uRingN, uRingR);
      float r = length(p);
      float ang = atan(dot(p, up), dot(p, uRingR));
      float ring = exp(-abs(r - 0.55) * 45.0);
      float dash = 0.5 + 0.5 * sin(ang * 10.0 - uTime * 5.0);
      float outer = exp(-abs(r - 0.68) * 90.0) * (0.5 + 0.5 * sin(ang * 3.0 + uTime * 2.0));
      col += vec3(0.45, 0.9, 1.0) * ring * (0.5 + 1.2 * dash);
      col += vec3(1.0, 0.55, 0.3) * outer * 0.8;
      col += vec3(0.25, 0.45, 0.9) * exp(-r * 3.0) * (0.35 + 0.15 * sin(uTime * 2.5));
    }
  }

  outColor = vec4(col * uAlpha, uAlpha); // premultiplied
}`;

function invert(m) {
  const [a00, a01, a02, a03, a10, a11, a12, a13, a20, a21, a22, a23, a30, a31, a32, a33] = m;
  const b00 = a00 * a11 - a01 * a10, b01 = a00 * a12 - a02 * a10, b02 = a00 * a13 - a03 * a10;
  const b03 = a01 * a12 - a02 * a11, b04 = a01 * a13 - a03 * a11, b05 = a02 * a13 - a03 * a12;
  const b06 = a20 * a31 - a21 * a30, b07 = a20 * a32 - a22 * a30, b08 = a20 * a33 - a23 * a30;
  const b09 = a21 * a32 - a22 * a31, b10 = a21 * a33 - a23 * a31, b11 = a22 * a33 - a23 * a32;
  const det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06 || 1e-12;
  const d = 1 / det;
  return new Float32Array([
    (a11 * b11 - a12 * b10 + a13 * b09) * d, (a02 * b10 - a01 * b11 - a03 * b09) * d,
    (a31 * b05 - a32 * b04 + a33 * b03) * d, (a22 * b04 - a21 * b05 - a23 * b03) * d,
    (a12 * b08 - a10 * b11 - a13 * b07) * d, (a00 * b11 - a02 * b08 + a03 * b07) * d,
    (a32 * b02 - a30 * b05 - a33 * b01) * d, (a20 * b05 - a22 * b02 + a23 * b01) * d,
    (a10 * b10 - a11 * b08 + a13 * b06) * d, (a01 * b08 - a00 * b10 - a03 * b06) * d,
    (a30 * b04 - a31 * b02 + a33 * b00) * d, (a21 * b02 - a20 * b04 - a23 * b00) * d,
    (a11 * b07 - a10 * b09 - a12 * b06) * d, (a00 * b09 - a01 * b07 + a02 * b06) * d,
    (a31 * b01 - a30 * b03 - a32 * b00) * d, (a20 * b03 - a21 * b01 + a22 * b00) * d,
  ]);
}

function multiply(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++)
    for (let r = 0; r < 4; r++)
      o[c * 4 + r] = a[r] * b[c * 4] + a[4 + r] * b[c * 4 + 1] + a[8 + r] * b[c * 4 + 2] + a[12 + r] * b[c * 4 + 3];
  return o;
}

export function createTransitionRenderer(gl) {
  let program = null, vao = null, loc = null;

  function init() {
    const sh = (type, src) => {
      const s = gl.createShader(type);
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
      return s;
    };
    program = gl.createProgram();
    gl.attachShader(program, sh(gl.VERTEX_SHADER, VERT));
    gl.attachShader(program, sh(gl.FRAGMENT_SHADER, FRAG));
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(program));
    vao = gl.createVertexArray();
    loc = {};
    for (const n of ['uInvVP', 'uVp', 'uTime', 'uAlpha', 'uRingC', 'uRingN', 'uRingR']) loc[n] = gl.getUniformLocation(program, n);
  }

  // Save everything we touch; wgpu assumes its own GL state is intact.
  const CAPS = ['BLEND', 'DEPTH_TEST', 'CULL_FACE', 'STENCIL_TEST', 'SCISSOR_TEST', 'SAMPLE_ALPHA_TO_COVERAGE', 'POLYGON_OFFSET_FILL', 'RASTERIZER_DISCARD'];
  function save() {
    const s = { caps: {} };
    for (const c of CAPS) s.caps[c] = gl.isEnabled(gl[c]);
    s.program = gl.getParameter(gl.CURRENT_PROGRAM);
    s.vao = gl.getParameter(gl.VERTEX_ARRAY_BINDING);
    s.draw = gl.getParameter(gl.DRAW_FRAMEBUFFER_BINDING);
    s.read = gl.getParameter(gl.READ_FRAMEBUFFER_BINDING);
    s.viewport = gl.getParameter(gl.VIEWPORT);
    s.colorMask = gl.getParameter(gl.COLOR_WRITEMASK);
    s.depthMask = gl.getParameter(gl.DEPTH_WRITEMASK);
    s.blend = [gl.BLEND_SRC_RGB, gl.BLEND_DST_RGB, gl.BLEND_SRC_ALPHA, gl.BLEND_DST_ALPHA].map((p) => gl.getParameter(p));
    s.blendEq = [gl.BLEND_EQUATION_RGB, gl.BLEND_EQUATION_ALPHA].map((p) => gl.getParameter(p));
    return s;
  }
  function restore(s) {
    for (const c of CAPS) (s.caps[c] ? gl.enable : gl.disable).call(gl, gl[c]);
    gl.useProgram(s.program);
    gl.bindVertexArray(s.vao);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, s.draw);
    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, s.read);
    gl.viewport(s.viewport[0], s.viewport[1], s.viewport[2], s.viewport[3]);
    gl.colorMask(...s.colorMask);
    gl.depthMask(s.depthMask);
    gl.blendFuncSeparate(...s.blend);
    gl.blendEquationSeparate(...s.blendEq);
  }

  /// Draw the transition space over whatever is in `framebuffer`.
  /// views: [{ viewMatrix: camera-to-world Float32Array(16), projection: Float32Array(16), viewport: {x,y,width,height} }]
  function draw({ framebuffer, views, alpha, time, anchor }) {
    if (alpha <= 0.001) return;
    if (!program) init();
    const s = save();
    try {
      for (const c of CAPS) gl.disable(gl[c]);
      gl.enable(gl.BLEND);
      gl.blendFuncSeparate(gl.ONE, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      gl.blendEquationSeparate(gl.FUNC_ADD, gl.FUNC_ADD);
      gl.colorMask(true, true, true, true);
      gl.depthMask(false);
      gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, framebuffer);
      gl.useProgram(program);
      gl.bindVertexArray(vao);
      gl.uniform1f(loc.uTime, time);
      gl.uniform1f(loc.uAlpha, Math.min(1, alpha));
      gl.uniform3fv(loc.uRingC, anchor.center);
      gl.uniform3fv(loc.uRingN, anchor.normal);
      gl.uniform3fv(loc.uRingR, anchor.right);
      for (const v of views) {
        const vp = v.viewport;
        gl.viewport(vp.x, vp.y, vp.width, vp.height);
        gl.uniform4f(loc.uVp, vp.x, vp.y, vp.width, vp.height);
        gl.uniformMatrix4fv(loc.uInvVP, false, multiply(v.viewMatrix, invert(v.projection)));
        gl.drawArrays(gl.TRIANGLES, 0, 3);
      }
    } finally {
      restore(s);
    }
  }

  return { draw };
}

/// Where to put the portal: ~2.2 m in front of the viewer, at eye height.
export function anchorFromPose(transform) {
  const p = transform.position, q = transform.orientation;
  // forward = rotate (0,0,-1) by q, flattened onto the floor
  let fx = -(2 * (q.x * q.z + q.w * q.y));
  let fz = -(1 - 2 * (q.x * q.x + q.y * q.y));
  const len = Math.hypot(fx, fz) || 1;
  fx /= len; fz /= len;
  return {
    center: [p.x + fx * 2.2, p.y, p.z + fz * 2.2],
    normal: [-fx, 0, -fz],
    right: [-fz, 0, fx],
  };
}

/// Fade timeline: out (game -> space), hold (space only), in (space -> game).
export class Transition {
  constructor({ outMs = 450, inMs = 650, minHoldMs = 700 } = {}) {
    Object.assign(this, { outMs, inMs, minHoldMs });
    this.phase = 'out';
    this.t0 = performance.now();
    this.holdStart = 0;
    this.anchor = null;
    this.done = false;
    this._opaque = new Promise((r) => (this._resolveOpaque = r));
    this._finished = new Promise((r) => (this._resolveFinished = r));
  }
  /// Resolves once the screen is fully covered by the transition space.
  opaque() { return this._opaque; }
  finished() { return this._finished; }
  /// Start revealing the new game (respects the minimum hold so it never strobes).
  reveal() { this._wantReveal = true; }
  alpha(now = performance.now()) {
    const ease = (x) => x * x * (3 - 2 * x);
    if (this.phase === 'out') {
      const k = Math.min(1, (now - this.t0) / this.outMs);
      if (k >= 1) {
        this.phase = 'hold';
        this.holdStart = now;
        this._resolveOpaque();
      }
      return ease(k);
    }
    if (this.phase === 'hold') {
      if (this._wantReveal && now - this.holdStart >= this.minHoldMs) {
        this.phase = 'in';
        this.t0 = now;
      }
      return 1;
    }
    const k = Math.min(1, (now - this.t0) / this.inMs);
    if (k >= 1 && !this.done) {
      this.done = true;
      this._resolveFinished();
    }
    return 1 - ease(k);
  }
  /// True while the game should not be shown at all.
  get hidesGame() { return this.phase === 'hold'; }
}
