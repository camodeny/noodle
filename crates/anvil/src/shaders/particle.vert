layout(location=0) in vec3 aPos;
layout(location=3) in vec4 iPlace;   // position, size
layout(location=6) in vec4 iColor;
out mediump vec2 vUv;
flat out mediump vec4 vColor;
void main() {
  // The sky's view rays already hold this eye's right and up directions.
  vec3 right = normalize(skyRay[VIEW * 3 + 1].xyz), up = normalize(skyRay[VIEW * 3 + 2].xyz);
  vUv = aPos.xy;
  vColor = iColor;
  gl_Position = viewProj[VIEW] * vec4(iPlace.xyz + (right * aPos.x + up * aPos.y) * iPlace.w, 1.0);
}
