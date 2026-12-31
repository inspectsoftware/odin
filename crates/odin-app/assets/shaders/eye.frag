#version 300 es
precision highp float;
in vec2 at;
uniform float awake, time, fire;
uniform vec2 wave;
uniform vec3 palette[4];
uniform vec3 ground;
uniform float day;
vec3 heatColor(float heat) {
  float h = clamp(heat, 0., 1.) * 3.;
  vec3 tone = h < 1. ? mix(palette[0], palette[1], h) : h < 2. ? mix(palette[1], palette[2], h - 1.) : mix(palette[2], palette[3], h - 2.);
  return day > .5 ? max(-log(max(tone, .004) / ground), 0.) : tone;
}

out vec4 color;
void main() {
  float r = length(at);
  float a = atan(at.y, at.x);
  float breath = 1. + .05 * sin(time * .7) + .03 * sin(time * 1.13);
  float body = exp(-pow(r / 2.9, 2.)) * (3.2 + 3. * fire);
  float corona = exp(-r / (2.6 + 2.2 * fire)) * 1.2 * breath;
  float veil = exp(-r / (7. + 5. * fire)) * (.1 + .22 * fire) * (1. + .12 * sin(a * 3. + time * .13) * sin(a * 5. - time * .09));
  vec2 q = abs(at);
  vec2 beams = exp(-q.yx * q.yx * 2.2 / (1. + q * .02)) * exp(-q / (3.6 + 4. * fire));
  float edge = smoothstep(40., 26., r);
  vec3 light = heatColor(1.) * body * mix(1., .5, day) + (heatColor(.64) * corona + heatColor(.52) * veil + heatColor(.85) * (beams.x + beams.y) * (.25 + .5 * fire)) * edge * mix(1., .55, day);
  light *= awake;
  if (wave.y > 0.) {
    float off = r - wave.x;
    light += heatColor(.5) * wave.y * (.12 * exp(-off * off * 2.2) + .035 * exp(-abs(off) * (off < 0. ? .25 : 1.)));
  }
  color = vec4(light, 1.);
}
