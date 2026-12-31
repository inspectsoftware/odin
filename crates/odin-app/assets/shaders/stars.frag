#version 300 es
precision highp float;
flat in vec3 glow;
flat in vec2 form;
in vec2 at;
out vec4 color;
void main() {
  float far = dot(at, at);
  float light = max(exp(-.5 * far) - .0149, 0.);
  if (form.x > 0.) light += form.x * max(exp(-far * .055) - .0116, 0.);
  if (form.y > 0.) {
    vec2 q = abs(at);
    vec2 ray = exp(-q.yx * q.yx * .9) * exp(-q * .4) * smoothstep(15., 6., q);
    light += form.y * .3 * (ray.x + ray.y);
  }
  color = vec4(glow * light, 1.);
}
