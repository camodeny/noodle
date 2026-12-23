out highp vec3 vDir;
void main() {
  vec2 p = vec2(gl_VertexID == 1 ? 3.0 : -1.0, gl_VertexID == 2 ? 3.0 : -1.0);
  vec2 t = p * 0.5 + 0.5;
  vDir = skyRay[VIEW * 3].xyz + skyRay[VIEW * 3 + 1].xyz * t.x + skyRay[VIEW * 3 + 2].xyz * t.y;
  gl_Position = vec4(p, 1.0, 1.0);
}
