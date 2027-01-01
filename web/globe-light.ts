// The surface of the globe: land and sea by day, towns by night, and the air at its sunlit edge.
// The graphics card draws it, sharp while it moves. Without one, or when the browser takes it away,
// the processor does, coarser and without an error.
import * as data from './map-data.js';
import { LAND } from './land.js';
import { cam, RAD } from './map-view.js';
import { clamp } from './util.js';
import type { Direction } from './map-view.js';

const LEVEL = 3, TOWNS = 5, LEAST_TOWN = 3; // levels of the map files, and the smallest towns that have a light
const WORK_MS = 5, FALLBACK = 2048;
const TAU = 2 * Math.PI;

/** Direction of the sun at a moment, fixed to the turning Earth. */
export function sunAt(ms: SignalMs): Direction {
  const d = ms / 864e5 - 10957.5, g = (357.529 + .98560028 * d) * RAD, tilt = 23.439 * RAD;
  const L = (280.459 + .98564736 * d + 1.915 * Math.sin(g) + .02 * Math.sin(2 * g)) * RAD, dec = Math.asin(Math.sin(tilt) * Math.sin(L));
  const lon = Math.atan2(Math.cos(tilt) * Math.sin(L), Math.cos(L)) - (18.697374558 + 24.06570982441908 * d) % 24 * 15 * RAD;
  return [Math.cos(dec) * Math.cos(lon), Math.cos(dec) * Math.sin(lon), Math.sin(dec)];
}

// ---------- a picture of the Earth, to be looked up ----------
/** Red is land, green the lights of towns and blue the coast, with a degree as wide as it is high. */
// A new canvas always has a context to draw with.
function plain(wide: number): HTMLCanvasElement {
  const canvas = document.createElement('canvas'), c = canvas.getContext('2d', { willReadFrequently: wide === FALLBACK })!;
  canvas.width = wide; canvas.height = wide / 2;
  c.fillRect(0, 0, wide, wide / 2);
  c.setTransform(wide / 360, 0, 0, wide / 360, wide / 2, wide / 4);
  const path = new Path2D(LAND);
  c.fillStyle = '#f00'; c.fill(path);
  c.globalCompositeOperation = 'lighter';
  c.strokeStyle = '#00f'; c.lineWidth = .4; c.stroke(path);
  c.setTransform(1, 0, 0, 1, 0, 0);
  return canvas;
}
/** The same from the better map, a few milliseconds at a time. */
async function better(wide: number): Promise<HTMLCanvasElement> {
  const canvas = document.createElement('canvas'), c = canvas.getContext('2d', { willReadFrequently: wide === FALLBACK })!, n = 2 ** LEVEL, k = wide / TAU;
  canvas.width = wide; canvas.height = wide / 2;
  let since = performance.now();
  const rest = async (): Promise<void> => { if (performance.now() - since > WORK_MS) { await new Promise((go) => setTimeout(go, 12)); since = performance.now(); } };
  c.fillRect(0, 0, wide, wide / 2);
  const each = async (kind: number, use: (path: Path2D, coast: Path2D) => void): Promise<void> => {
    for (let ty = 0; ty < n; ty++) for (let tx = 0; tx < n; tx++) {
      const s = data.shapes(LEVEL, kind, tx, ty);
      if (!s) continue;
      const path = new Path2D(), coast = new Path2D();
      let from = 0;
      for (const end of s.ends) {
        for (let i = from, cut = true; i < end; i += 2) {
          const x = (tx + s.points[i]! / data.EXTENT) / n * wide, y = wide / 4 - Math.atan(Math.sinh((.5 - (ty + s.points[i + 1]! / data.EXTENT) / n) * TAU)) * k;
          if (i === from) path.moveTo(x, y); else path.lineTo(x, y);
          cut = i === from || data.isCut(s.points[i - 2]!, s.points[i - 1]!, s.points[i]!, s.points[i + 1]!);
          if (cut) coast.moveTo(x, y); else coast.lineTo(x, y);
        }
        path.closePath();
        from = end;
      }
      use(path, coast);
      await rest();
    }
  };
  const coasts: Path2D[] = [];
  c.fillStyle = '#f00';
  // The map ends at 85 degrees south, but the land there does not.
  c.fillRect(0, wide / 4 + 84.9 * RAD * k, wide, wide / 2);
  await each(data.LAND, (path, coast) => { c.fill(path); coasts.push(coast); });
  c.fillStyle = '#000';
  await each(data.LAKE, (path) => c.fill(path));
  c.globalCompositeOperation = 'lighter';
  c.strokeStyle = '#00f'; c.lineWidth = wide / 1100;
  for (const coast of coasts) c.stroke(coast);
  const glow = document.createElement('canvas'), g = glow.getContext('2d')!, size = 32;
  glow.width = glow.height = size;
  const round = g.createRadialGradient(size / 2, size / 2, 0, size / 2, size / 2, size / 2);
  for (const [at, a] of [[0, 1], [.16, .62], [.4, .16], [1, 0]] as const) round.addColorStop(at, `rgba(0,255,0,${a})`);
  g.fillStyle = round; g.fillRect(0, 0, size, size);
  for (let ty = 0; ty < 2 ** TOWNS; ty++) for (let tx = 0; tx < 2 ** TOWNS; tx++) {
    for (const p of data.places(TOWNS, tx, ty)) {
      if (p.sort !== 2 || p.rank > LEAST_TOWN) continue; // so there are four ranks
      const lat = Math.atan(Math.sinh((.5 - p.v) * TAU)), high = wide / 4096 * [17, 13, 9, 7][p.rank]!, long = high / Math.max(.2, Math.cos(lat));
      c.globalAlpha = [1, .8, .55, .36][p.rank]!;
      c.drawImage(glow, p.u * wide - long / 2, wide / 4 - lat * k - high / 2, long, high);
    }
    await rest();
  }
  return canvas;
}

// ---------- by the graphics card ----------
const CORNERS = `#version 300 es
void main() { gl_Position = vec4(gl_VertexID == 1 ? 3. : -1., gl_VertexID == 2 ? 3. : -1., 0., 1.); }`;
const SURFACE = `#version 300 es
precision highp float;
uniform vec2 middle;     // of the globe, in pixels from the lower left
uniform float size;      // its radius
uniform mat3 axes;       // right, up and towards us, as directions on the Earth
uniform vec3 sun;
uniform sampler2D earth;
uniform float wide;      // of that picture
out vec4 color;
const float PI = 3.14159265;
void main() {
  vec2 p = (gl_FragCoord.xy - middle) / size;
  float far = length(p), inside = clamp((1. - far) * size + .5, 0., 1.);
  vec3 light = sun * axes, sky = vec3(4., 9., 12.) / 255.;
  if (far > .9) {
    float lit = smoothstep(-.12, .55, dot(p / far, light.xy) + .25 * light.z);
    float air = max(0., far - 1.);
    sky += (vec3(.22, .72, .82) * exp(-air * 26.) * .62 + vec3(.10, .34, .46) * exp(-air * 8.) * .34) * lit;
  }
  vec3 ground = vec3(0.);
  if (inside > 0.) {
    vec2 q = p / max(1., far * 1.0001);
    float z = sqrt(max(0., 1. - dot(q, q)));
    vec3 n = axes * vec3(q, z);
    vec2 at = vec2(atan(n.y, n.x) / (2. * PI) + .5, .5 - asin(clamp(n.z, -1., 1.)) / PI);
    float texels = wide / (2. * PI * size);
    vec4 here = textureLod(earth, at, max(0., log2(texels / max(.12, sqrt(z)))));
    // The edge of the land is where half is covered, as sharp as the screen can show it.
    float slope = max(fwidth(here.r), .02), land = smoothstep(.5 - .6 * slope, .5 + .6 * slope, here.r);
    float coast = 1. - smoothstep(.3, 1.3, abs(here.r - .5) / slope);
    float high = dot(n, sun), day = smoothstep(-.1, .2, high), dark = 1. - smoothstep(-.14, .03, high);
    vec3 bright = mix(vec3(14., 46., 64.), vec3(118., 130., 86.), land) + coast * vec3(26., 40., 32.);
    bright *= mix(.7, 1.06, sqrt(clamp(high, 0., 1.)));
    float glint = pow(max(0., dot(vec3(q, z), normalize(light + vec3(0., 0., 1.)))), 70.);
    bright += vec3(120., 128., 112.) * glint * .22 * (1. - land);
    vec3 night = mix(vec3(4., 9., 15.), vec3(9., 14., 20.), land) + coast * vec3(9., 14., 17.);
    float dusk = exp(-pow((high + .005) / .07, 2.));
    ground = mix(night, bright, day);
    ground += vec3(255., 126., 52.) * dusk * mix(.15, .27, land);
    ground += vec3(255., 184., 104.) * here.g * dark * .72;
    ground += vec3(34., 122., 134.) * pow(1. - z, 3.) * smoothstep(-.12, .5, high);
    ground /= 255.;
  }
  // A little noise, or the night would show steps.
  float grain = fract(sin(dot(gl_FragCoord.xy, vec2(12.9898, 78.233))) * 43758.5453) - .5;
  color = vec4(mix(sky, ground, inside) + grain / 255., 1.);
}`;

type Uniform = 'middle' | 'size' | 'axes' | 'sun' | 'earth' | 'wide';
const canvas = document.createElement('canvas');
canvas.id = 'light';
canvas.setAttribute('aria-hidden', true);
let gl: WebGL2RenderingContext | null = null, at: Record<Uniform, WebGLUniformLocation | null> | null = null, texture: WebGLTexture | null = null, wide = 0, version = 0, painted = '', broken = false, begun = false;
let changed: () => void = () => {};

/** Put the picture under the canvas `over`. `fn` is told when it has to be drawn again. */
export function setupLight(over: Element, fn: () => void): void {
  changed = () => { version++; fn(); };
  over.before(canvas);
  canvas.addEventListener('webglcontextlost', (e) => { e.preventDefault(); gl = null; canvas.hidden = true; changed(); });
  canvas.addEventListener('webglcontextrestored', () => { start(); changed(); });
}
export const onCard = (): boolean => !!gl;

function start(): void {
  gl = null;
  painted = '';
  canvas.hidden = true;
  if (broken) return;
  // Where a program only plays the graphics card, our own drawing is faster.
  const g = canvas.getContext('webgl2', { alpha: false, antialias: false, depth: false, stencil: false, failIfMajorPerformanceCaveat: true });
  if (!g || g.isContextLost()) return;
  const program = g.createProgram();
  for (const [kind, words] of [[g.VERTEX_SHADER, CORNERS], [g.FRAGMENT_SHADER, SURFACE]] as const) {
    const shader = g.createShader(kind);
    if (!shader) return; // the browser took the card away just now, and says so when it gives it back
    g.shaderSource(shader, words);
    g.compileShader(shader);
    g.attachShader(program, shader);
  }
  g.linkProgram(program);
  if (!g.getProgramParameter(program, g.LINK_STATUS)) { broken = !g.isContextLost(); return; }
  g.useProgram(program);
  g.bindVertexArray(g.createVertexArray());
  at = Object.fromEntries(['middle', 'size', 'axes', 'sun', 'earth', 'wide'].map((name) => [name, g.getUniformLocation(program, name)])) as Record<Uniform, WebGLUniformLocation | null>; // all of its names are there
  texture = g.createTexture();
  g.bindTexture(g.TEXTURE_2D, texture);
  g.texParameteri(g.TEXTURE_2D, g.TEXTURE_MIN_FILTER, g.LINEAR_MIPMAP_LINEAR);
  g.texParameteri(g.TEXTURE_2D, g.TEXTURE_WRAP_T, g.CLAMP_TO_EDGE);
  g.pixelStorei(g.UNPACK_COLORSPACE_CONVERSION_WEBGL, g.NONE);
  // A phone's small globe has no use for the larger picture.
  wide = Math.min(g.getParameter(g.MAX_TEXTURE_SIZE), Math.min(screen.width, screen.height) * (devicePixelRatio || 1) > 1000 ? 4096 : 2048);
  gl = g;
  give(plain(wide));
  improve();
}
function give(picture: HTMLCanvasElement): void {
  if (!gl || !at) return;
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, picture);
  gl.generateMipmap(gl.TEXTURE_2D);
  gl.uniform1f(at.wide, wide);
}
let improving = 0;
/** Once the better map is here, use it. */
export async function improve(): Promise<void> {
  if (!begun || !data.haveWorld()) return; // asking for the map fetches it
  const mine = ++improving, card = gl;
  const picture = await better(card ? wide : FALLBACK);
  if (mine !== improving || card !== gl) return;
  if (gl) give(picture); else mask = read(picture);
  changed();
}

/** Draw the globe under the light of `sun`. False when the processor has to do it. */
export function paint(sun: Direction, dense: number): boolean {
  // Most visitors never open World, so nothing is made ready before.
  if (!begun) { begun = true; start(); }
  if (!gl || !at) return false;
  const { W, H, R, x, y, axes: { E, N, O } } = cam, w = Math.round(W * dense), h = Math.round(H * dense);
  const state = [w, h, x.toFixed(1), y, R.toFixed(2), O.map((v) => v.toFixed(5)), sun.map((v) => v.toFixed(3)), version].join();
  canvas.hidden = false;
  if (state === painted) return true;
  painted = state;
  if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; }
  gl.viewport(0, 0, w, h);
  gl.uniform2f(at.middle, x * dense, h - y * dense);
  gl.uniform1f(at.size, R * dense);
  gl.uniformMatrix3fv(at.axes, false, [...E, ...N, ...O]);
  gl.uniform3fv(at.sun, sun);
  gl.drawArrays(gl.TRIANGLES, 0, 3);
  return true;
}
/** The flat map covers it, or nobody looks. */
export function cover(): void { canvas.hidden = true; }

// ---------- by the processor ----------
const read = (picture: HTMLCanvasElement): Uint8ClampedArray => picture.getContext('2d')!.getImageData(0, 0, picture.width, picture.height).data;
const globe = { key: '', image: document.createElement('canvas') };
let mask: Uint8ClampedArray | null = null;
const smooth = (a: number, b: number, v: number): number => { v = clamp((v - a) / (b - a), 0, 1); return v * v * (3 - 2 * v); };

/** The picture of the globe, coarser while it moves, and only as much of it as fits the screen. No place in `mask` lies outside. */
function shade(s: Direction, busy: boolean): void {
  if (!mask) { mask = read(plain(FALLBACK)); improve(); }
  const { E, N, O } = cam.axes, MW = FALLBACK, MH = FALLBACK / 2;
  const r0 = Math.min(busy ? 200 : 560, Math.round(cam.R)), D = r0 * 2;
  const wide = Math.min(r0, Math.ceil(Math.max(cam.x, cam.W - cam.x) / cam.R * r0) + 1), high = Math.min(r0, Math.ceil(cam.H / 2 / cam.R * r0) + 1);
  globe.image.width = globe.image.height = D;
  const x = globe.image.getContext('2d')!, picture = x.createImageData(D, D), d = picture.data;
  for (let j = r0 - high; j < r0 + high; j++) {
    for (let i = r0 - wide; i < r0 + wide; i++) {
      const X = (i + .5) / r0 - 1, Y = 1 - (j + .5) / r0, q = X * X + Y * Y;
      if (q > 1) continue;
      const Z = Math.sqrt(1 - q), a = X * E[0] + Y * N[0] + Z * O[0], b = X * E[1] + Y * N[1] + Z * O[1], e = Y * N[2] + Z * O[2];
      const u = ((Math.atan2(b, a) / Math.PI + 1) * MW / 2) & MW - 1, v = Math.min(MH - 1, (.5 - Math.asin(clamp(e, -1, 1)) / Math.PI) * MH | 0);
      const m = (v * MW + u) * 4, land = mask[m]! / 255, town = mask[m + 1]! / 255, coast = mask[m + 2]! / 255, up = a * s[0] + b * s[1] + e * s[2];
      const day = smooth(-.1, .2, up), k = day * (.7 + .36 * Math.sqrt(clamp(up, 0, 1))), n = 1 - day, dusk = Math.abs(up) < .2 ? Math.exp(-((up / .07) ** 2)) * (.15 + .12 * land) : 0;
      const lamp = town * .72 * (1 - smooth(-.14, .03, up)), rim = (1 - Z) ** 3 * smooth(-.12, .5, up), o = (j * D + i) * 4;
      d[o] = (14 + land * 104 + coast * 26) * k + (4 + land * 5 + coast * 6) * n + 255 * (dusk + lamp) + rim * 34;
      d[o + 1] = (46 + land * 84 + coast * 40) * k + (9 + land * 5 + coast * 9) * n + 126 * dusk + 184 * lamp + rim * 122;
      d[o + 2] = (64 + land * 22 + coast * 32) * k + (15 + land * 5 + coast * 11) * n + 52 * dusk + 104 * lamp + rim * 134;
      d[o + 3] = 255 * Math.min(1, (1 - Math.sqrt(q)) * r0);
    }
  }
  x.putImageData(picture, 0, 0);
}
export function paintPlain(c: CanvasRenderingContext2D, sun: Direction, busy: boolean): void {
  const { W, H, R, x, y, axes: { E, N, O } } = cam, key = [W, H, x | 0, cam.lon.toFixed(2), cam.lat.toFixed(2), R | 0, busy, sun.map((v) => v.toFixed(2)), version].join();
  if (key !== globe.key) { globe.key = key; shade(sun, busy); }
  if (cam.drawn === 0) { // otherwise it fills the screen
    // The air glows towards the sun: pushed that way, the glow hides behind the globe on the dark side.
    const to = [E, N].map((v) => v[0] * sun[0] + v[1] * sun[1] + v[2] * sun[2]), cx = x + to[0]! * R * .1, cy = y - to[1]! * R * .1; // two came in
    const halo = c.createRadialGradient(cx, cy, R * .9, cx, cy, R * 1.06);
    halo.addColorStop(0, 'rgba(70,200,205,.42)');
    halo.addColorStop(1, 'rgba(70,200,205,0)');
    c.fillStyle = halo;
    c.beginPath(); c.arc(cx, cy, R * 1.06, 0, TAU); c.fill();
  }
  c.drawImage(globe.image, x - R, y - R, R * 2, R * 2);
}
