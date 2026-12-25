layout(std140) uniform Frame {
  highp mat4 viewProj[2];
  highp vec4 eye[2];
  highp vec4 skyRay[6];     // per eye: corner direction, then the steps across X and Y (w = the zoom along each)
  highp mat4 sunProj;
  highp vec4 sunDir;        // towards the sun; w = shadow strength
  mediump vec4 sunColor;
  mediump vec4 sky;         // w = fog density
  mediump vec4 ground;
  highp vec4 lightPos[4];   // w = 1 / range
  mediump vec4 lightColor[4];
  highp vec4 shadowScale;   // size of a shadow map texel, how far to nudge a surface off its own shadow (m)
  highp vec4 clock;         // seconds (starts over every hour), wind, width and height of the picture in pixels
  // The painted looks' own daylight (PaintSky), in screen colours.
  mediump vec4 paintSky;
  mediump vec4 paintGround;
  mediump vec4 paintSun;    // w = light left in shadows
  mediump vec4 paintCool;   // w = haze density per metre
  mediump vec4 paintWarm;
  mediump vec4 paintRim;
  mediump vec4 paintHaze;   // w = strength
  highp vec4 paintReach;    // haze start, fog start, fog end
  mediump vec4 paintFog;
  highp vec4 lampAt;        // PaintSky::lamp; w = 1 / range
  mediump vec4 lampColor;
};
