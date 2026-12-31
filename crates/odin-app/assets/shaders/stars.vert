#version 300 es
precision highp float;
layout(location = 0) in vec4 home;
layout(location = 1) in vec4 look;
uniform vec2 screen;
uniform vec3 mark;
uniform vec4 sides;
uniform mat3 view;
uniform float fine;
uniform int first;
uniform float facing;
uniform float time, since, turn, arrival, share, awake, fire;
uniform vec2 wave;
uniform vec4 spark;
uniform vec2 lean;
uniform int keep;
uniform float spare;
uniform vec3 palette[4];
uniform vec3 ground;
uniform float day;
vec3 heatColor(float heat) {
  float h = clamp(heat, 0., 1.) * 3.;
  vec3 tone = h < 1. ? mix(palette[0], palette[1], h) : h < 2. ? mix(palette[1], palette[2], h - 1.) : mix(palette[2], palette[3], h - 2.);
  return day > .5 ? max(-log(max(tone, .004) / ground), 0.) : tone;
}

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

flat out vec3 glow;
flat out vec2 form;
out vec2 at;
vec4 chance(uint n) {
  uvec4 v = uvec4(n, n ^ 0x9e3779b9u, n * 0x85ebca6bu, n + 0xc2b2ae35u) * 1664525u + 1013904223u;
  v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
  v ^= v >> 16u;
  v.x += v.y * v.w; v.y += v.z * v.x; v.z += v.x * v.y; v.w += v.y * v.z;
  return vec4(v >> 8u) / 16777216.;
}

vec2 spin(vec2 p, float a) { float c = cos(a), s = sin(a); return vec2(c * p.x - s * p.y, s * p.x + c * p.y); }
float nearness(float z) { return 190. / max(190. - z, 12.); }
vec2 seen(vec3 p) { vec3 q = view * p; return mark.xy + q.xy * nearness(q.z) * mark.z; }
vec3 fall(vec3 goal, vec4 r, vec4 more, float s, out float left, out float cloud) {
  float far = 1. / (.4 + 1.5 * pow(more.x, 6.));
  float wide = length(max(abs(sides.xy), abs(sides.zw)));
  float b = atan(goal.y, goal.x);
  float within = home.w * 3.14159;
  vec2 field;
  float turns;
  if (more.y < .74) {
    float out01 = pow(r.x, .6);
    float bell = sqrt(-2. * log(max(r.y, 1e-5))) * cos(6.2832 * r.z);
    float a = b - within - 1.5 + 1.75 * log(out01 + .15) + within * .22 + bell * (.07 + .3 * more.w * more.w);
    if (more.y < .1) {
      out01 = .085 * sqrt(-2. * log(max(r.y, 1e-5)));
      a += (r.z - .5) * 6.28318;
    }
    field = vec2(cos(a), sin(a)) * out01 * wide * vec2(1.1, .9);
    turns = b - a;
  } else {
    field = mix(sides.xy, sides.zw, r.xy * 1.2 - .1);
    turns = 2.6;
  }
  cloud = sin(field.x * .052 + 2. * sin(field.y * .037 + 1.)) * sin(field.y * .061 + 1.8 * sin(field.x * .041 + 2.)) + .35 * sin(field.x * .17 + 2.2 * sin(field.y * .13));
  cloud = mix(.3, 1.9, smoothstep(-.7, 1., cloud));
  vec3 from = vec3(field * far, 190. - 190. * max(far - s * .55, .16));
  float a = atan(from.y, from.x);
  turns = mod(b - a - turns + 3.14159, 6.28318) + turns - 3.14159;
  float size01 = clamp(length(field) / wide, 0., 1.);
  float start = .02 + .16 * r.w * r.w + .16 * size01;
  float t = clamp((s - start) / (1.38 + .03 * more.w - start), 0., 1.);
  float pull = 1. - pow(1. - pow(t, 2.5), 1.9);
  float round = 1. - pow(1. - pow(t, 2.), 1.7);
  left = 1. - pull;
  a += turns * round;
  float reach = mix(length(from.xy), length(goal.xy), pull);
  return vec3(vec2(cos(a), sin(a)) * reach, mix(from.z, goal.z, pull));
}

vec3 gather(vec3 goal, vec4 r, float s, out float left) {
  float t = clamp((s - .12 * r.x) / 0.48, 0., 1.);
  left = r.z < .12 ? (1. - t) * (1. - t) * (1. - t) : 0.;
  vec2 p = spin(goal.xy * (1. + left * (.05 + .4 * r.w * r.w)), -left * (.2 + .35 * r.w));
  return vec3(p, goal.z + left * (r.x - .5) * 60.);
}

vec3 wander(float t) {
  float a = -2.2 + t * .27;
  float reach = 48.8 + 1.4 * sin(a * 2. + t * .11);
  return vec3(cos(a) * reach, sin(a) * reach * .97, sin(a + .6) * 7.);
}

void main() {
  int kind = int(look.w * 255. + .5);
  uint n = uint(first + gl_InstanceID);
  vec4 r = chance(n);
  float heat = look.z;
  float size = .045 + .3 * look.y;
  float least = max(.74 * fine, .85);
  float power;
  float halo = 0., rays = 0., left = 0., near = 1.;
  vec2 now, before;
  float more01 = 0., cloud = 1.;
  if (kind == 2) {
    float depth = .25 + .75 * r.z;
    now = before = ((r.xy * 2.1 - 1.05) - lean * depth * .02) * screen * .5 + screen * .5;
    float px = max(fine * (.66 + .4 * look.y), .85);
    size = px / mark.z;
    power = look.x * look.x * 9. * px * px / (mark.z * mark.z) * (.75 + .25 * sin(time * (.25 + r.w * .7) + r.z * 40.));
    power *= mix(1., .25, day) * (arrival > 1.5 ? smoothstep(.7, 1.7, since) : awake);
    halo = .05 * step(.55, look.x);
    rays = .4 * step(.8, look.x);
  } else if (kind == 4) {
    now = before = seen(spark.xyz);
    size = .34;
    heat = .95;
    power = 2.6 * spark.w * mix(1., .5, day);
    halo = .06;
    rays = .3;
  } else if (kind == 3) {
    float old = fract(time / 8. + r.x);
    float age = old * 8.;
    float bell = sqrt(-2. * log(max(r.y, 1e-5)));
    vec3 p = wander(time - age) + vec3(vec2(cos(r.z * 6.2832), sin(r.z * 6.2832)) * bell * (.05 + .8 * old), 0.);
    now = before = seen(p);
    power = .05 * (.12 + 2.2 * r.w * r.w * r.w * r.w) * pow(1. - old, 1.8) * smoothstep(0., .02, old) * spark.w * step(age, time);
    heat = mix(.8, .3, sqrt(old));
  } else {
    vec3 goal = vec3(spin(home.xy * facing, turn), home.z) * 50.;
    vec3 p = goal;
    if (arrival > 1.5) {
      vec4 more = chance(n + 0x40000000u);
      more01 = more.y;
      vec2 ignored;
      before = seen(fall(goal, r, more, since - .003, ignored.x, ignored.y));
      p = fall(goal, r, more, since, left, cloud);
    } else if (arrival > .5) {
      float ignored;
      p = gather(goal, r, since, left);
      before = seen(gather(goal, r, since - .008, ignored));
    }
    now = seen(p);
    if (arrival < .5) before = now;
    near = nearness((view * p).z);
    float swell = .12 * sin(home.w * 6. - time * .5 + r.x);
    float ring = wave.y * exp(-pow((length(p.xy) - wave.x) / 5., 2.));
    vec3 apart = p - spark.xyz;
    float lit = spark.w * exp(-dot(apart, apart) / 40.);
    power = look.x * (1. + swell + .8 * ring + .7 * lit + .4 * fire) * mix(.7, 1., awake);
    heat += .12 * ring + .12 * lit + .08 * fire - .05 * (1. - awake) + (r.w - .5) * .14;
    if (kind == 0) {
      if (gl_InstanceID >= keep) power *= spare;
      power *= share * 4. * (.86 - .14 * log(1. - r.y * .999));
      size = mix(.115, size, min(left * 4., 1.));
    } else {
      power *= look.x * look.x * 6. * (.78 + .22 * sin(time * (.4 + r.y * .9) + r.z * 40.));
      halo = .05 * smoothstep(.35, .8, look.x);
      rays = smoothstep(.45, .8, look.x) * .45;
    }
    if (arrival > 1.5) {
      float uneven = more01 < .74 ? fract(more01 * 97.) : fract(more01 * 61.);
      float bright = pow(uneven, 40.);
      uneven = kind == 0 ? ((more01 < .74 ? 1. : 2.) * (1.1 + 3. * pow(uneven, 7.) + 65. * bright)) * cloud : 5.;
      power *= mix(1., uneven / near, pow(left, .75)) * smoothstep(0., .2, since) * mix(1., smoothstep(8., 24., length(goal.xy)), min(left * 4., 1.));
      heat = mix(heat, .26 + .42 * r.w * r.w + .3 * bright, min(left * 1.3, 1.));
      power *= smoothstep(8., 3.5, near);
      float loud = max(smoothstep(1.2, 2., near), kind == 0 ? smoothstep(.001, .1, bright) : 1.);
      if (loud > 0.) power *= mix(1., clearOf(now), loud);
    } else if (arrival > .5) power *= smoothstep(0., .3, since) * mix(1., .7, left);
  }
  float px = max(size * near * mark.z, least);
  float peak = power * near * near * mark.z * mark.z / (6.2832 * px * px);
  vec2 way = now - before;
  float path = min(length(way), 18. * fine);
  bool still = path < .05;
  way = still ? vec2(1., 0.) : normalize(way);
  float longer = sqrt(1. + path * path / (px * px * 5.));
  peak /= longer;
  rays *= 1. - smoothstep(.5, 3. * fine, path);
  if (peak < .0004) { gl_Position = vec4(2., 2., 2., 1.); return; }
  if (rays > 0.) { way = vec2(1., 0.); longer = 1.; }
  float reach = rays > 0. ? 15. : halo > 0. ? 9. : 2.9;
  at = (vec2(gl_VertexID & 1, gl_VertexID >> 1) * 2. - 1.) * reach;
  vec2 spot = now + way * at.x * px * longer + vec2(-way.y, way.x) * at.y * px;
  form = vec2(halo, rays);
  glow = heatColor(heat) * peak;
  vec2 ndc = spot / screen * 2. - 1.;
  gl_Position = vec4(ndc.x, -ndc.y, 0., 1.);
}
