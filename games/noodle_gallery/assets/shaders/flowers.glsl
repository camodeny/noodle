// Grass, poppies and daisies from the three layers of one texture. aData0 = root (x, z), breeze and layer.
// look[0] = when a gust started and where.
VARYING vec3 vUvLayer;
VARYING vec3 vColor;
VARYING float vPulse;

#ifdef VERTEX
void main() {
  vec3 p = place(aPos);
  float up = 1.0 - aUv.y, t = now();
  vec2 off = aData0.xy - look[0].yz;
  vPulse = max(0.0, 1.0 - abs(length(off) - (t - look[0].x) * 3.0) * 0.8);
  float wave = sin(t * 1.83 - dot(aData0.xy, vec2(0.81, 0.36))) + 0.32 * sin(t * 3.6 + dot(aData0.xy, vec2(-1.34, 0.62)));
  p.xz += vPulse * 0.27 * up * off / max(0.2, length(off)) + vec2(1.0, 0.34) * aData0.z * up * up * wave * wind();
  vUvLayer = vec3(aUv, aData0.w);
  vColor = aColor.rgb;
  gl_Position = project(p);
}
#else
void main() {
  vec4 texel = texture(uTex0, vUvLayer);
  if (texel.a < 0.43) discard;
  color = vec4(fogged(texel.rgb / texel.a * vColor + vPulse * vec3(0.41, 0.24, 0.055)), 1.0);
}
#endif
