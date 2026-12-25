in mediump vec2 vUv;
flat in mediump vec4 vColor;
out mediump vec4 color;
void main() {
  mediump float a = max(1.0 - dot(vUv, vUv), 0.0);
  color = vColor * (a * a);
}
