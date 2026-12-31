#version 300 es
precision highp float;
uniform vec2 screen;
uniform vec3 mark;
uniform mat3 view;
uniform vec2 glance, wave;
out vec2 at;
void main() {
  vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2. - 1.;
  at = corner * (wave.y > 0. ? max(40., wave.x + 12.) : 40.);
  vec2 spot = (mark.xy + ((view * vec3(glance, 0.)).xy + at) * mark.z) / screen * 2. - 1.;
  gl_Position = vec4(spot.x, -spot.y, 0., 1.);
}
