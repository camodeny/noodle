// A painted sky (scenery.rs, SkyDome): one landscape round half the horizon and mirrored for the other half, fading
// into a zenith colour above and a haze below, with a glow round the sun. Drawn over whatever is still empty.
// look[0] = turn scale and offset, v offset and scale; [1] zenith; [2] below; [3] the two blending bands;
// [4] sun glow; [5] glow strength, power, disc power, strength; [6] event tint, w = amount; [7] event light.
VARYING highp vec3 vDir;

#ifdef VERTEX
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0), t = p * 0.5 + 0.5;
  vDir = skyRay[VIEW * 3].xyz + skyRay[VIEW * 3 + 1].xyz * t.x + skyRay[VIEW * 3 + 2].xyz * t.y;
  gl_Position = vec4(p, 1.0, 1.0);
}
#else
void main() {
  vec3 d = normalize(vDir);
  float turn = atan(d.x, -d.z) / PI * look[0].x + look[0].y;
  float u = 1.0 - abs(mod(turn, 2.0) - 1.0), v = look[0].z + look[0].w * asin(clamp(d.y, -1.0, 1.0));
  vec3 c = mix(textureLod(uTex0, vec2(u, clamp(1.0 - v, 0.0, 1.0)), 0.0).rgb, look[1].rgb, smoothstep(look[3].x, look[3].y, v));
  c = mix(look[2].rgb, c, smoothstep(look[3].z, look[3].w, v));
  float s = max(dot(d, sunDir.xyz), 0.0);
  c += look[4].rgb * (look[5].x * pow(s, look[5].y) + look[5].w * pow(s, look[5].z));
  color = vec4(mix(c, c * look[6].rgb + look[7].rgb, look[6].w), 1.0);
}
#endif
