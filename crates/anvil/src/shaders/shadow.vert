layout(location=0) in vec3 aPos;
layout(location=3) in vec4 iRow0;
layout(location=4) in vec4 iRow1;
layout(location=5) in vec4 iRow2;
void main() {
  vec4 p = vec4(aPos, 1.0);
  gl_Position = sunProj * vec4(dot(iRow0, p), dot(iRow1, p), dot(iRow2, p), 1.0);
}
