#version 300 es
precision highp float;
uniform sampler2D picture;
uniform vec2 texel;
in vec2 uv;
out vec4 color;
vec4 t(float x, float y) { return texture(picture, uv + vec2(x, y) * texel); }
void main() {
  color = t(0., 0.) * .125
    + (t(-1., -1.) + t(1., -1.) + t(-1., 1.) + t(1., 1.)) * .125
    + (t(0., -2.) + t(-2., 0.) + t(2., 0.) + t(0., 2.)) * .0625
    + (t(-2., -2.) + t(2., -2.) + t(-2., 2.) + t(2., 2.)) * .03125;
}
