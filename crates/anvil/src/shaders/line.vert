layout(location=0) in vec3 aPos;     // a quad, -1 to 1
layout(location=3) in vec4 iFrom;    // w = width in metres
layout(location=4) in vec4 iTo;
layout(location=6) in vec4 iColor;
flat out mediump vec4 vColor;
void main() {
  vec3 p = mix(iFrom.xyz, iTo.xyz, aPos.y * 0.5 + 0.5);
  vec4 at = viewProj[VIEW] * vec4(p, 1.0);
  vec3 side = cross(iTo.xyz - iFrom.xyz, eye[VIEW].xyz - p);
  // Never thinner than a pixel and a half, or a distant line breaks into dots.
  float thinnest = 1.5 * max(at.w, 0.0) / (clock.w * 0.5 * skyRay[VIEW * 3 + 2].w);
  p += side * (aPos.x * 0.5 * max(iFrom.w, thinnest) / max(length(side), 1e-6));
  vColor = vec4(iColor.rgb * iColor.a, iColor.a);
  gl_Position = viewProj[VIEW] * vec4(p, 1.0);
}
