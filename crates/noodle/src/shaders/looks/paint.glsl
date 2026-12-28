// The painted looks (look.rs): unlit, Lambert and toon, matched to three.js r128's materials without colour
// management. Colour on a surface = look x vertex colour x tint x texture.
//
// look[0] colour, [1] glow, w = brush up cut-out edges, [2] rim, cutoff, [3] uv scale and offset, [4..6] sway.
VARYING highp vec3 vToEye;
VARYING highp vec2 vUv;
VARYING mediump vec3 vNormal;
VARYING mediump vec4 vColor;
flat VARYING mediump vec3 vGlow;
#ifdef LIT
VARYING mediump vec3 vLamp;
#endif
#ifdef SHADOWED
VARYING highp vec4 vShadow;
#endif

#ifdef VERTEX
void main() {
  vec3 w = place(aPos);
#ifdef SWAY
  w = swayed(w, aData0, look[4], look[5], look[6]);
#endif
  gl_Position = project(w);
  vToEye = eyePos() - w;
  vNormal = placeNormal(aNormal.xyz);
  vUv = (iUv.xy + aUv * iUv.zw) * look[3].xy + look[3].zw;
  vColor = aColor * aCopyTint * iTint * look[0];
  vGlow = iGlow.rgb + look[1].rgb;
#ifdef LIT
  vLamp = lamplight(w, vNormal, SHADING == 2 ? 1.0 : 0.0);
#endif
#ifdef SHADOWED
  vShadow = shadowCoord(w, vNormal);
#endif
}

#else
precision mediump float;
void main() {
  vec4 c = vColor;
#ifdef TEXTURE
  vec4 texel = texture(uTex0, vUv);
#ifdef PREMULTIPLIED
  c = vec4(c.rgb * c.a, c.a) * texel;
#else
  // Filtering mixes in black from see-through texels. Undoing that keeps the edges of a cut-out their own colour.
  if (look[1].w > 0.5) texel.rgb /= max(max(look[2].y, 0.004), texel.a);
  c *= texel;
#endif
#endif
#ifdef CUTOUT
  if (c.a < look[2].y) discard;
  c.a = 1.0;
#endif
#ifndef SHADOW_PASS
  vec3 n = normalize(vNormal);
  if (!gl_FrontFacing) n = -n;
#ifdef SHADOWED
  float lit = sunlight(vShadow);
#else
  float lit = 1.0;
#endif
#if SHADING == 2
  c.rgb = paintToon(c.rgb, vGlow + c.rgb * vLamp, n, vToEye, lit, look[2].x);
#elif SHADING == 1
  c.rgb = paintLambert(c.rgb, n, lit) + c.rgb * vLamp + vGlow;
#else
  c.rgb += vGlow;
#endif
#ifdef FOG
#ifdef PREMULTIPLIED
  c.rgb = mix(c.rgb, paintFog.rgb * c.a, fogAmount());
#else
  c.rgb = fogged(c.rgb);
#endif
#endif
#endif
  color = c;
}
#endif
