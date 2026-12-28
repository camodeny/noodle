// Moths circling a lamp: a swarm, so one draw and nothing for the CPU to do. Each copy has its home in aData0 and its
// pace in aData1.x. look[0..3] are the swarm's own settings; look[4 + i] belongs to moth i: xyz = where it was
// startled from, w = when (Renderer::clock).
VARYING vec2 vWing;
VARYING vec3 vColor;

#ifdef VERTEX
void main() {
  int i = int(aData2.x);
  vec4 fright = look[4 + i];
  float t = now(), a = t * aData1.x + aData2.y * 6.283;
  float scared = fright.w > 0.0 ? exp(-max(t - fright.w, 0.0)) : 0.0;
  vec3 at = aData0.xyz + vec3(sin(a), 0.4 * sin(a * 1.7), cos(a)) * aData0.w * (1.0 + 2.0 * scared);
  // Wings beat about the spine.
  float beat = 0.6 + 0.7 * sin(t * 14.0 + aData2.y * 40.0);
  vec3 p = vec3(aPos.x * cos(beat), aPos.y, abs(aPos.x) * sin(beat));
  vWing = aPos.xy;
  vColor = aCopyTint.rgb;
  gl_Position = project(place(at + eulerYXZ(vec3(-0.6, a + 1.57, 0.4 * sin(a))) * p * look[0].x));
}
#else
void main() {
  float r = length(vWing);
  if (r > 1.0) discard;
  float mark = smoothstep(0.7, 0.8, r) + 1.0 - smoothstep(0.1, 0.16, length(abs(vWing) - vec2(0.5, 0.3)));
  color = vec4(fogged(mix(vColor, vec3(1.0, 1.0, 0.8), min(mark, 1.0))), 1.0);
}
#endif
