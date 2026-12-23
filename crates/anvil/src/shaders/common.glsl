layout(std140) uniform Frame {
  highp mat4 viewProj[2];
  highp vec4 eye[2];
  highp vec4 skyRay[6];     // per eye: corner direction, then the steps across X and Y
  highp mat4 sunProj;
  highp vec4 sunDir;        // towards the sun; w = shadow strength
  mediump vec4 sunColor;
  mediump vec4 sky;         // w = fog density
  mediump vec4 ground;
  highp vec4 lightPos[4];   // w = 1 / range
  mediump vec4 lightColor[4];
};
