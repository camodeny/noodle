// A field of soft glows (scenery.rs), one swarm copy each: aData0 = centre and three.js point size, aData1.x = phase.
// look[0] = twinkle, twinkle speed, size, fog on; look[1] = pulse, pulse speed.
VARYING highp vec2 vCorner;
flat VARYING mediump vec4 vColor;

#ifdef VERTEX
void main() {
  vCorner = aPos.xy;
  float steady = 1.0 - look[0].x * (0.5 + 0.5 * sin(now() * look[0].y + aData1.x));
  vColor = aCopyTint * iTint;
  vColor.a *= steady * (1.0 + look[1].x * sin(now() * look[1].y));
  gl_Position = project(facing(place(aData0.xyz), aPos.xy, pointRadius(aData0.w * look[0].z)));
}
#else
precision mediump float;
void main() {
  color = vec4(look[0].w > 0.5 ? fogged(vColor.rgb) : vColor.rgb, vColor.a * softDot(length(vCorner)));
}
#endif
