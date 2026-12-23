in highp vec3 vDir;
out mediump vec4 color;
void main() {
  highp vec3 d = normalize(vDir);
  float s = max(dot(d, sunDir.xyz), 0.0);
  vec3 c = mix(sky.rgb * 1.6, sky.rgb * vec3(0.55, 0.75, 1.15), smoothstep(0.0, 0.6, d.y));
  c = mix(c, ground.rgb * 1.6, smoothstep(0.0, -0.15, d.y));
  c += sunColor.rgb * (pow(s, 900.0) * 4.0 + pow(s, 12.0) * 0.08);
  c = clamp(c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14), 0.0, 1.0);
  c = pow(c, vec3(0.4545));
  // A touch of noise hides banding in the gradient.
  c += (fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5) - 0.5) / 255.0;
  color = vec4(c, 1.0);
}
