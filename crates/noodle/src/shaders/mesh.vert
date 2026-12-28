layout(location=0) in vec3 aPos;
layout(location=1) in vec4 aNormal;
layout(location=2) in vec4 aColor;
layout(location=3) in vec4 iRow0;
layout(location=4) in vec4 iRow1;
layout(location=5) in vec4 iRow2;
layout(location=6) in vec4 iColor;
layout(location=7) in vec4 iEmissive;
layout(location=8) in vec4 iParams;   // metallic, roughness, highlight, unused

out highp vec3 vWorld;
out highp vec3 vToEye;
out highp vec4 vShadow;
out mediump vec3 vNormal;
flat out mediump vec4 vParams;
out mediump vec3 vColor;
flat out mediump vec3 vEmissive;

void main() {
  vec4 p = vec4(aPos, 1.0);
  vec3 w = vec3(dot(iRow0, p), dot(iRow1, p), dot(iRow2, p));
  vec3 cx = vec3(iRow0.x, iRow1.x, iRow2.x);
  vec3 cy = vec3(iRow0.y, iRow1.y, iRow2.y);
  vec3 cz = vec3(iRow0.z, iRow1.z, iRow2.z);
  // Dividing by the squared column length undoes non-uniform scale for normals.
  vNormal = normalize(cx * (aNormal.x / dot(cx, cx)) + cy * (aNormal.y / dot(cy, cy)) + cz * (aNormal.z / dot(cz, cz)));
  vWorld = w;
  vToEye = eye[VIEW].xyz - w;
  vShadow = sunProj * vec4(w + vNormal * shadowScale.y, 1.0);
  vec3 c = aColor.rgb * iColor.rgb;    // colours are stored as square roots
  vColor = c * c;
  vEmissive = iEmissive.rgb * iEmissive.rgb * (iEmissive.a * iEmissive.a * 16.0);
  vParams = iParams;
  gl_Position = viewProj[VIEW] * vec4(w, 1.0);
}
