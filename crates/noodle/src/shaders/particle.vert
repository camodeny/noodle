layout(location=0) in vec3 aPos;
layout(location=3) in vec4 iPlace;   // position, size (below zero: a hard-edged disc)
layout(location=6) in vec4 iColor;
out mediump vec2 vUv;
flat out mediump vec4 vColor;
flat out mediump float vHard;
void main() {
  // The sky's view rays already hold this eye's right and up directions.
  vec3 right = normalize(skyRay[VIEW * 3 + 1].xyz), up = normalize(skyRay[VIEW * 3 + 2].xyz);
  vUv = aPos.xy;
  vColor = iColor;
  vHard = step(iPlace.w, 0.0);
  gl_Position = viewProj[VIEW] * vec4(iPlace.xyz + (right * aPos.x + up * aPos.y) * abs(iPlace.w), 1.0);
}
