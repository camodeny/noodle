in highp vec3 vWorld;
in highp vec3 vToEye;
in highp vec4 vShadow;
in mediump vec3 vNormal;
flat in mediump vec4 vParams;
in mediump vec3 vColor;
flat in mediump vec3 vEmissive;
uniform mediump sampler2DShadow uShadow;
out mediump vec4 color;

vec3 tonemap(vec3 c) {
  c = clamp(c * (2.51 * c + 0.03) / (c * (2.43 * c + 0.59) + 0.14), 0.0, 1.0);
  return pow(c, vec3(0.4545));
}

float shadow() {
  highp vec3 s = vShadow.xyz * 0.5 + 0.5;
  // Four bilinear comparisons cover a soft 3x3 texel area.
  const highp float o = 0.75 / SHADOW_SIZE;
  float lit = texture(uShadow, s + vec3(-o, -o, 0.0)) + texture(uShadow, s + vec3(o, -o, 0.0))
            + texture(uShadow, s + vec3(-o, o, 0.0)) + texture(uShadow, s + vec3(o, o, 0.0));
  highp vec2 e = abs(vShadow.xy);
  float fade = smoothstep(0.85, 1.0, max(e.x, e.y));
  return mix(1.0, mix(lit * 0.25, 1.0, fade), sunDir.w);
}

void main() {
  vec3 n = normalize(vNormal);
  highp float dist2 = dot(vToEye, vToEye);
  vec3 v = vToEye * inversesqrt(dist2);
  float metal = vParams.x;
  float rough = max(vParams.y, 0.08);
  vec3 f0 = mix(vec3(0.04), vColor, metal);
  vec3 diffuse = vColor * (1.0 - metal);
  float nv = max(dot(n, v), 0.0);

  // Sky and ground light, plus a cheap reflection of the same two colours.
  float up = n.y * 0.5 + 0.5;
  vec3 c = diffuse * mix(ground.rgb, sky.rgb, up);
  float grazing = 1.0 - nv;
  vec3 fEnv = f0 + (max(vec3(1.0 - rough), f0) - f0) * (grazing * grazing * grazing * grazing * grazing);
  c += fEnv * mix(ground.rgb, sky.rgb, smoothstep(-rough, rough, reflect(-v, n).y)) * (1.0 - 0.5 * rough);

  float nl = dot(n, sunDir.xyz);
  if (nl > 0.0) {
    vec3 h = normalize(v + sunDir.xyz);
    float a2 = rough * rough * rough * rough;
    highp float nh = max(dot(n, h), 0.0);
    highp float d = nh * nh * (a2 - 1.0) + 1.0;
    float lh = max(dot(sunDir.xyz, h), 0.1);
    // GGX with the visibility and Fresnel terms folded together, the usual mobile form.
    float spec = min(a2 / (d * d * max(0.1, lh * lh) * (rough * 4.0 + 2.0)), 32.0);
    c += (diffuse + f0 * spec) * sunColor.rgb * (nl * shadow());
  }
  for (int i = 0; i < 4; i++) {
    highp vec3 l = lightPos[i].xyz - vWorld;
    highp float d2 = dot(l, l);
    float fade = clamp(1.0 - d2 * lightPos[i].w * lightPos[i].w, 0.0, 1.0);
    c += diffuse * lightColor[i].rgb * (max(dot(n, l * inversesqrt(d2)), 0.0) * fade * fade / (d2 + 0.1));
  }
  c += vEmissive;
  c += vec3(1.0, 0.75, 0.25) * (vParams.z * (0.12 + grazing * grazing));
  c = mix(sky.rgb * 1.6, c, exp(-dist2 * sky.w * sky.w));
  color = vec4(tonemap(c), 1.0);
}
