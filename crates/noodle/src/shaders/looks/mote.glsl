// Motes that drift for ever (scenery.rs), one swarm copy each: aData0 = home and radius (below zero for one that
// rises), aData1 = how it moves.
VARYING mediump vec3 vColor;

#ifdef VERTEX
void main() {
  vec3 at = aData0.xyz;
  float t = now(), size = abs(aData0.w), phase = aData2.y * 6.2832;
  if (aData0.w >= 0.0) {
    // Orbit (radius, bob) and blink up to a size.
    at += vec3(sin(t * 0.4 + phase) * aData1.x, sin(t * 0.9 + phase * 2.0) * aData1.y, cos(t * 0.31 + phase * 1.7) * aData1.x);
    float blink = 0.5 + 0.5 * sin(t * 2.3 + phase * 3.0);
    size += (aData1.z - size) * blink * blink;
  } else {
    // Rise (speed) from a floor to a ceiling, swaying.
    float span = aData1.z - aData1.y;
    at.y = aData1.y + mod(at.y - aData1.y + aData1.x * t, span);
    at.x += (cos(phase) - cos(t * 0.3 + phase)) * (aData1.w / 0.3);
  }
  vColor = aCopyTint.rgb * iTint.rgb * iTint.a;
  gl_Position = project(place(at + aPos * size));
}
#else
void main() {
  color = vec4(vColor, 1.0);
}
#endif
