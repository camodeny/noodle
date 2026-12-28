in mediump vec2 vUv;
flat in mediump vec4 vColor;
flat in mediump float vHard;
out mediump vec4 color;
void main() {
  mediump float r2 = dot(vUv, vUv);
  // Soft ones fade towards the rim; hard ones are plain discs.
  mediump float a = max(1.0 - r2, 0.0);
  color = vColor * (vHard > 0.5 ? step(r2, 1.0) : a * a);
}
