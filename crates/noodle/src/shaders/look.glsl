// What every look's shader can use, the engine's own and a game's. One file holds both stages:
//
//   VARYING vec2 vUv;                      // out of the vertex stage, into the fragment stage
//   #ifdef VERTEX
//   void main() { vUv = aUv; gl_Position = project(place(aPos)); }
//   #else
//   void main() { color = vec4(fogged(texture(uTex0, vUv).rgb), 1.0); }
//   #endif
//
// Colours are screen colours, lit and blended as they are: what you write is what the headset shows.

layout(std140) uniform Look { highp vec4 look[LOOK_SIZE]; };   // the look's own numbers
const float PI = 3.14159265;

/// Seconds. Starts over every hour, so far-off times keep their precision. `Renderer::clock` in Rust.
highp float now() { return clock.x; }
/// 1 on a normal day, 0 when it's still.
highp float wind() { return clock.y; }
highp vec2 pictureSize() { return clock.zw; }

/// The eye being drawn: where it is, and its right, up and backwards directions.
highp vec3 eyePos() { return eye[VIEW].xyz; }
highp vec3 eyeRight() { return normalize(skyRay[VIEW * 3 + 1].xyz); }
highp vec3 eyeUp() { return normalize(skyRay[VIEW * 3 + 2].xyz); }
highp vec3 eyeBack() { return cross(eyeRight(), eyeUp()); }
/// How much the lens magnifies vertically: a thing `h` tall at distance `d` covers h * zoom / (2 d) of the picture.
highp float eyeZoom() { return skyRay[VIEW * 3 + 2].w; }

float luma(vec3 c) { return dot(c, vec3(0.3, 0.59, 0.11)); }
highp float hash(highp vec2 p) { return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.54); }
/// 1 up to `near`, 0 from `far`.
highp float fadeOut(highp float d, highp float near, highp float far) { return 1.0 - smoothstep(near, far, d); }
/// A soft round dot: 1 in the middle, 0 from r = 1. Three.js's usual glow sprite.
float softDot(float r) { return r < 0.3 ? mix(1.0, 0.6, r / 0.3) : max(mix(0.6, 0.0, (r - 0.3) / 0.7), 0.0); }

mat3 rotX(float a) { float c = cos(a), s = sin(a); return mat3(1.0, 0.0, 0.0, 0.0, c, s, 0.0, -s, c); }
mat3 rotY(float a) { float c = cos(a), s = sin(a); return mat3(c, 0.0, -s, 0.0, 1.0, 0.0, s, 0.0, c); }
mat3 rotZ(float a) { float c = cos(a), s = sin(a); return mat3(c, s, 0.0, -s, c, 0.0, 0.0, 0.0, 1.0); }

#ifdef VERTEX
#define VARYING out
layout(location=0) in vec3 aPos;
layout(location=1) in vec4 aNormal;
layout(location=2) in vec4 aColor;     // as picked on a screen
layout(location=3) in vec4 iRow0;
layout(location=4) in vec4 iRow1;
layout(location=5) in vec4 iRow2;
layout(location=6) in vec4 iTint;      // Painted: tint,
layout(location=7) in vec4 iGlow;      // glow and extra,
layout(location=8) in vec4 iUv;        // and which part of the picture (offset, size)
layout(location=9) in vec2 aUv;
layout(location=10) in vec4 aData0;    // Mesh::data. In a swarm: the copy's `a`,
layout(location=11) in vec4 aData1;    // `b`,
layout(location=12) in vec4 aData2;    // its number and a random seed (0 to 1),
layout(location=13) in vec4 aCopyTint; // and its colour (white when it isn't a swarm).

/// Something nobody can see: give it to `gl_Position` to drop a triangle.
const vec4 NOWHERE = vec4(2.0, 2.0, 2.0, 1.0);

/// From the mesh's own space to the world, where the entity's Transform puts it.
vec3 place(vec3 p) { vec4 q = vec4(p, 1.0); return vec3(dot(iRow0, q), dot(iRow1, q), dot(iRow2, q)); }
vec3 placeNormal(vec3 n) {
  vec3 x = vec3(iRow0.x, iRow1.x, iRow2.x), y = vec3(iRow0.y, iRow1.y, iRow2.y), z = vec3(iRow0.z, iRow1.z, iRow2.z);
  return normalize(x * (n.x / dot(x, x)) + y * (n.y / dot(y, y)) + z * (n.z / dot(z, z)));
}
/// From the world to the picture (or to the shadow map, when that is being drawn).
vec4 project(vec3 world) {
#ifdef SHADOW_PASS
  return sunProj * vec4(world, 1.0);
#else
  return viewProj[VIEW] * vec4(world, 1.0);
#endif
}
/// The light of `PaintSky::lamp` here. Pass it on, multiply it by the surface's colour, and add that as a glow. `steps`: 1 for the
/// toon look, whose far side gets some too.
vec3 lamplight(vec3 world, vec3 normal, float steps) {
  vec3 to = lampAt.xyz - world;
  float d = length(to), near = max(1.0 - d * lampAt.w, 0.0), facing = dot(normal, to) / max(d, 0.001);
  float ramp = mix(105.0 / 255.0, 1.0, clamp(facing * 2.0 + 0.5, 0.0, 1.0));
  return lampColor.rgb * (near * near * mix(max(facing, 0.0), ramp, steps));
}
/// Pass this to the fragment stage for `sunlight`.
vec4 shadowCoord(vec3 world, vec3 normal) { return sunProj * vec4(world + normal * shadowScale.y, 1.0); }
/// A corner (-1 to 1 each way) of a square that faces the eye.
vec3 facing(vec3 center, vec2 corner, float radius) { return center + (eyeRight() * corner.x + eyeUp() * corner.y) * radius; }
/// Radius of a three.js point of this `size` (PointsMaterial, sizeAttenuation).
float pointRadius(float size) { return 0.5 * size / eyeZoom(); }
/// Bend a world position in the wind. `data` is (root x, root z, flex, phase), the rest as `Sway` packs them.
vec3 swayed(vec3 p, vec4 data, vec4 a, vec4 b, vec4 c) {
  float flex = data.z * wind(), t = now() + data.w;
  float ripple = sin(t * a.y + dot(data.xy, b.zw));
  float bend = c.x + c.y * sin(t * a.x - dot(data.xy, b.xy)) + c.z * ripple;
  return p + flex * vec3(bend, -bend * bend * a.w, bend * c.w + a.z * ripple);
}
/// three.js Euler angles, in its two usual orders.
mat3 eulerXYZ(vec3 r) { return rotX(r.x) * rotY(r.y) * rotZ(r.z); }
mat3 eulerYXZ(vec3 r) { return rotY(r.y) * rotX(r.x) * rotZ(r.z); }

#else
#define VARYING in
out vec4 color;
uniform mediump sampler2DShadow uShadow;

/// How far in front of the eye this pixel is.
highp float viewDepth() { return 1.0 / gl_FragCoord.w; }
/// How deep in the fog it is, 0 to 1.
float fogAmount() { return smoothstep(paintReach.y, paintReach.z, viewDepth()) * paintFog.w; }
/// Fade a colour into the fog.
vec3 fogged(vec3 c) { return mix(c, paintFog.rgb, fogAmount()); }

/// 1 in the sun, 0 in the shade. `at` comes from `shadowCoord`.
float sunlight(highp vec4 at) {
#ifdef SHADOW_PASS
  return 1.0;
#else
  highp vec3 s = at.xyz * 0.5 + 0.5;
  highp float o = 0.75 * shadowScale.x;
  float lit = texture(uShadow, s + vec3(-o, -o, 0.0)) + texture(uShadow, s + vec3(o, -o, 0.0))
            + texture(uShadow, s + vec3(-o, o, 0.0)) + texture(uShadow, s + vec3(o, o, 0.0));
  // No shadow map out there: lit.
  highp vec2 e = abs(at.xy);
  return mix(1.0, mix(lit * 0.25, 1.0, smoothstep(0.85, 1.0, max(e.x, e.y))), sunDir.w);
#endif
}
/// Skylight from above and below, plus the sun, which shade takes away.
vec3 paintLambert(vec3 c, vec3 n, float sunlit) {
  return c * (mix(paintGround.rgb, paintSky.rgb, 0.5 * n.y + 0.5) + paintSun.rgb * (max(dot(n, sunDir.xyz), 0.0) * sunlit));
}
/// The toon look: two steps of light, cool shade and warm light, a rim, and haze with distance.
vec3 paintToon(vec3 c, vec3 glow, vec3 n, highp vec3 toEye, float sunlit, float rim) {
  float ramp = mix(105.0 / 255.0, 1.0, clamp((dot(n, sunDir.xyz) * 0.5 + 0.125) * 4.0, 0.0, 1.0));
  vec3 light = c * (mix(paintGround.rgb, paintSky.rgb, 0.5 * n.y + 0.5) + paintSun.rgb * (ramp * mix(paintSun.w, 1.0, sunlit))) + glow;
  float lit = smoothstep(0.6, 0.95, luma(light) / max(luma(c), 0.02));
  highp float d = length(toEye);
  float edge = 1.0 - clamp(dot(n, vec3(toEye / d)), 0.0, 1.0);
  light = light * mix(paintCool.rgb, paintWarm.rgb, lit) + rim * edge * edge * edge * (0.3 + 0.7 * lit) * paintRim.rgb;
  return mix(light, paintHaze.rgb, (1.0 - exp(-max(d - paintReach.x, 0.0) * paintCool.w)) * paintHaze.w);
}
#endif
