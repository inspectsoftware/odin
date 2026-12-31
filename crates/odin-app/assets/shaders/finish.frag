#version 300 es
precision highp float;
uniform sampler2D picture, haze;
uniform vec3 ground;
uniform vec2 texel;
uniform float day, dim, soft, mist, darkest;
uniform vec2 screen;
uniform vec4 words[2];
uniform float edge;
uniform float quiet;
uniform float ragged;
uniform float grain;
float clearOf(vec2 p) {
  if (quiet == 0.) return 1.;
  float bend = 1.;
  if (ragged > 0.) {
    vec2 q = p * grain;
    bend += ragged * (.24 * sin(q.x * 4.1 + 1.7 * sin(q.y * 3.3 + 1.)) + .16 * sin(q.y * 7.3 + 2. * sin(q.x * 5.9 + 4.)));
  }
  float clear = 1.;
  for (int i = 0; i < 2; i++) clear *= smoothstep(0., 1., length(max(abs(p - words[i].xy) - words[i].zw, 0.)) / edge * bend);
  return mix(1., clear, quiet);
}

in vec2 uv;
out vec4 color;
void main() {
  vec3 light = vec3(0.);
  if (soft > 0.) for (int i = 0; i < 4; i++) light += texture(picture, uv + (vec2(i & 1, i >> 1) - .5) * texel * soft).rgb * .25;
  else light = texture(picture, uv).rgb;
  light = (light * .5 + texture(haze, uv).rgb * mix(.19, .14, day) * mist) * dim;
  light *= mix(darkest, 1., clearOf(vec2(uv.x, 1. - uv.y) * screen));
  vec3 c = day > .5 ? ground * exp(-light * .9) : 1. - (1. - ground) * exp(-light * 1.25);
  c = mix(c * 12.92, 1.055 * pow(c, vec3(1. / 2.4)) - .055, step(.0031308, c));
  float noise = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(.06711056, .00583715)))) - .5;
  color = vec4(c + noise * .98 / 255., 1.);
}
