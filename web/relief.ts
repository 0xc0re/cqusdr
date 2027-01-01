// The waterfall in 3D. The flat picture folds into the signal line, which opens behind it as land: the frequency is
// exact along the front edge, height is strength, and time runs back to the horizon. The front edge is what is heard.
// Nothing of this exists before it is switched on, and where the graphics card can't draw it the flat one stays.
import { playhead } from './clock.js';
import { ROW_MS, isWaiting, sampleRow } from './history.js';
import { APART, LOOKS, findHum } from './hum.js';
import { save, station, store, theBand } from './state.js';
import { bright, empty, heightOf, toned } from './tones.js';
import { TOP, askServer, goal, isGliding, land, redraw, view, width } from './view.js';
import { writeWords } from './words.js';
import { $, FONT, calm, clamp, small, toast } from './util.js';
import type { Hum, Job } from './hum.js';
import type { Rgb } from './ramps.js';
import type { View } from './view.js';

/** A strip on the ground: from `a` to `b`, with a line at `f` if it has one, in a color `#rrggbb`, and how clear it is, from 0 to 1. */
export type Strip = { a: Khz, b: Khz, f?: Khz, color: string, part: number };
/** Rows of a part of the band, each with `cols` columns, in a ring: which row lies where, and whether it has changed since.
 *  `near` is how many columns on each side count for the height. */
type Ring = {
  cols: number, lo: Khz, w: Khz, near: number, data: Uint8Array<ArrayBuffer>, rows: Float64Array, old: Uint8Array, hum: Hum | null, texture: WebGLTexture,
};
type Part = View & { near: number };
/** What is done bit by bit: the sharp rows of another part of the band, or a look for hum. */
type Work = { part?: Part, steps: Job<void>, done?: boolean | undefined };
/** The land as the eye sees it, in pixels: `up` is how far it stands, and `flat` how far the flat picture. */
type Camera = { up: number, flat: number, front: number, deep: number, eye: number, sin: number, cos: number, high: number, stand: number };

const PER = 2, ROWS = 512, TICK = ROW_MS * PER;  // slots in a row, rows that are kept, and milliseconds in a row
const WIDE = 1024, NEAR = small.matches ? 1024 : 2048; // columns for the whole band, and for what is in view
const BESIDE = .6;                               // widths of the view on each side that are seen far away
const ACROSS = small.matches ? 420 : 1080, DOWN = small.matches ? 128 : 256, STEP = ROWS / DOWN; // the mesh, three views wide
const REST = 100, SLICE = 6, HUM_EVERY = 1000;   // milliseconds
const FOLD = 900;                                // milliseconds for all of the folding
const FLATTEST = 12, STEEPEST = 56;              // degrees
const DEEP = 2.3, EYE = 1.15, HIGH = .44;        // how far the land reaches, how far away the eye is and how high a hill can be, as parts of its height on the screen
const DIAL = 32, LABELS = 54, LEAST = 120;       // pixels: the numbers, the tags under them, and the least that is worth it
const WORDS = 16_000;                            // milliseconds back that words are written on it
const LANES = 16;                                // strips that can lie on the ground

const root = document.documentElement, mix = (a: number, b: number, k: number) => a + (b - a) * k;
let part = 0, moves = false, foot = 0, looked: ClockMs = -Infinity; // 0 is flat and 1 is land; halfway only the signal line is left
let strips: () => Strip[] = () => [], hang: (on: boolean) => void = () => {}, piece: { lo: Khz, hi: Khz, from: SignalMs, to: SignalMs } | null = null;
let gl: WebGL2RenderingContext | null = null, canvas: HTMLCanvasElement | null = null, spots: Record<typeof NAMES[number], WebGLUniformLocation | null> | null = null, refused = false;
let wide: Ring | null = null, near: Ring | null = null, draft: Ring | null = null, tones: WebGLTexture | null = null, tonesOf = -1, faded: boolean | null = null, band = '';
let job: Work | null = null, humAt: ClockMs = 0, looks = 0, movedAt: ClockMs = 0, seen: View = { lo: 0, w: 0 }, version = 0, painted = '';

// ---------- whether, and how far ----------
/** What a browser can't do is told only once somebody asks for it: to find out costs what 3D costs. */
const canDraw = () => !refused && 'WebGL2RenderingContext' in window;
/** World, Conversations and a receiver on the whole screen leave nothing to see of it. */
const isSeen = () => !!station.band && canDraw() && !root.matches('.world,.talk,.wholly') && width() > 20;
/** Whether the flat pictures can't be seen, so that nobody has to draw them. */
export const covers = (): boolean => land.on && store.relief && part >= .5;
export const isFolding = (): boolean => part > 0 && part < 1;

/** Where the front edge can lie: above the buttons and the line of captions, with room for the tags. */
function measure(): number {
  const scope = $('scope').getBoundingClientRect();
  let end = scope.bottom;
  // On a phone the buttons for the zoom stand at the top meanwhile.
  for (const e of [$('dock'), small.matches ? null : $('zoom'), $('capt').matches('.line') ? $('capt') : null]) {
    const b = e?.getBoundingClientRect();
    if (b?.height && b.top > scope.top + LEAST) end = Math.min(end, b.top - 4);
  }
  return Math.round(end - scope.top - LABELS - DIAL);
}
/** Called once in each frame, before anything is placed. */
export function tickRelief(now: ClockMs): void {
  const button = $('three');
  if (button.hidden === canDraw()) button.hidden = !canDraw();
  if (!store.relief && !part) return;
  const seen = isSeen();
  if (seen && now - looked > 250) {
    looked = now;
    const was = foot;
    foot = measure();
    if (was !== foot && part) { place(); redraw(); }
  }
  const able = seen && foot >= LEAST && (gl || start()), to = able && store.relief ? 1 : 0;
  if (part === to) { moves = false; if (part) hang(true); return; }
  const before = part;
  part = able && moves && !calm.matches ? clamp(part + Math.sign(to - part) * Math.min(100, now - tickRelief.at) / FOLD, 0, 1) : to;
  tickRelief.at = now;
  if (part === to) moves = false;
  place();
  if (!before !== !part) { hang(!!part); askServer(); }
  if (!part && !able) forget();
  // The tags and the marks only come once everything has arrived.
  if (part === to || !before) redraw();
}
tickRelief.at = 0;
/** Put the numbers and the signal line where they are now. */
function place() {
  const q = camera(), { style } = root;
  land.on = part > 0;
  land.front = q.front;
  root.classList.toggle('relief', land.on);
  root.classList.toggle('folding', isFolding());
  $('three').setAttribute('aria-pressed', store.relief);
  if (canvas) canvas.hidden = !q.up;
  if (!land.on) { for (const name of ['--front', '--stand', '--flat']) style.removeProperty(name); return; }
  style.setProperty('--front', `${q.front}px`);
  style.setProperty('--stand', `${q.stand}px`);
  style.setProperty('--flat', String(q.flat));
}
/** Switch it on or off by hand, which is when it folds. */
export function setRelief(on: boolean): void {
  if (on && !gl && !start()) { store.relief = false; save(); return toast(refusal); }
  store.relief = on;
  moves = true;
  tickRelief.at = performance.now();
  looked = -Infinity;
  $('three').setAttribute('aria-pressed', on);
  save();
}
export const canRelief = canDraw;
/** `lanes` tells what lies on the ground, and `turn` is told when the windows have to go to the other end. */
export function setupRelief(lanes: () => Strip[], turn: (on: boolean) => void): void {
  strips = lanes;
  hang = turn;
  $('three').onclick = () => setRelief(!store.relief);
  $('three').setAttribute('aria-pressed', store.relief);
}
/** Lean the land by some degrees: more shows it from above. */
export function lean(degrees: number): void {
  if (!land.on) return;
  store.tilt = clamp(store.tilt + degrees, FLATTEST, STEEPEST);
  place();
  save();
}

// ---------- the eye ----------
/** All that the chip, the hand and what is written on the land have to agree on. */
function camera(): Camera {
  const e = part * part * (3 - 2 * part), up = clamp(2 * e - 1, 0, 1), a = clamp(store.tilt, FLATTEST, STEEPEST) * up * Math.PI / 180, H = Math.max(LEAST, foot);
  const cos = Math.cos(a), high = H * HIGH * up;
  return { up, flat: clamp(1 - 2 * e, 0, 1), front: Math.round(mix(TOP - DIAL, H, e)), deep: H * DEEP, eye: H * EYE, sin: Math.sin(a), cos, high, stand: Math.max(2, Math.round(mix(TOP - DIAL, H * HIGH * cos + 6, e))) };
}
const scaleAt = (q: Camera, age: number) => q.eye / (q.eye + age * q.deep * q.cos);
/** How far back the ground at a height of the screen is, from 0 at the front edge to 1. Below that edge it goes on. */
function ageAt(q: Camera, y: number): number {
  const d = q.front - y, under = q.deep * (q.sin * q.eye - d * q.cos);
  return under <= 0 ? 1 : clamp(d * q.eye / under, -.2, 1);
}
land.across = (u, y) => { const q = camera(); return .5 + (u - .5) / scaleAt(q, Math.max(0, ageAt(q, y))); };
/** Milliseconds before what is heard, for the ground at a height of the screen. */
export const agoAt = (clientY: number): number => ageAt(camera(), clientY - $('scope').getBoundingClientRect().top) * ROWS * TICK;
/** The height that the signal line has to fill, or null where it stands as on the flat waterfall. */
export const stands = (): { tall: number } | null => land.on && part >= .5 ? { tall: camera().stand } : null;

/** What is seen at a point of the screen, where hills hide what lies behind them: its frequency, how many milliseconds
 *  before what is heard that was, and how many pixels a hand may miss it by. Null for the sky. */
export function pick(clientX: number, clientY: number): { f: Khz, ago: number, px: number } | null {
  const b = $('scope').getBoundingClientRect(), q = camera(), x = clientX - b.left, y = clientY - b.top, W = width(), row = rowNow(), { lo, hi } = theBand();
  if (y >= q.front) return { f: view.lo + x / W * view.w, ago: 0, px: 9 };
  for (let n = 0; n < ROWS; n++) {
    const age = n / ROWS, s = scaleAt(q, age), f = view.lo + (.5 + (x / W - .5) / s) * view.w;
    if (q.front - (hillAt(f, row - n) * q.high * q.cos + age * q.deep * q.sin) * s <= y) return f < lo || f > hi ? null : { f, ago: n * TICK, px: 9 / s };
  }
  return null;
}
function hillAt(f: Khz, n: number): number {
  if (!near || !wide) return 0;
  const r = f >= near.lo && f < near.lo + near.w ? near : wide, x = Math.floor((f - r.lo) / r.w * r.cols), y = (n % ROWS + ROWS) % ROWS * r.cols;
  let most = 0;
  // Here and below `y` is the beginning of a row and `end` lies in it.
  for (let i = Math.max(0, x - r.near), end = Math.min(r.cols - 1, x + r.near); i <= end; i++) most = Math.max(most, r.data[y + i]!);
  return most ? heightOf(most) : 0;
}
/** Mark a piece of the ground, from one frequency to another and between two moments, or none. */
export function mark(lo: Khz | null, hi: Khz = 0, from: SignalMs = 0, to: SignalMs = 0): void { piece = lo == null ? null : { lo, hi, from, to }; }

// ---------- the rows ----------
const slotNow = () => Math.floor(playhead() / ROW_MS), rowNow = () => Math.floor(slotNow() / PER);
/** Rows of a part of the band, in a ring: here to be found by the hand, and on the chip to be drawn. */
function ring(gl: WebGL2RenderingContext, cols: number): Ring {
  const r: Ring = { cols, lo: 0, w: 1, near: 2, data: new Uint8Array(cols * ROWS), rows: new Float64Array(ROWS).fill(-1), old: new Uint8Array(ROWS), hum: null, texture: gl.createTexture() };
  clear(gl, r);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.REPEAT]] as const) gl.texParameteri(gl.TEXTURE_2D, k, v);
  return r;
}
function clear(gl: WebGL2RenderingContext, r: Ring): void {
  r.data.fill(0);
  gl.bindTexture(gl.TEXTURE_2D, r.texture);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RG8, r.cols, ROWS, 0, gl.RG, gl.UNSIGNED_BYTE, new Uint8Array(r.cols * ROWS * 2));
}
const one = new Float32Array(2048), other = new Float32Array(2048), both = new Uint8Array(2048 * 2);
/** Read one row anew. The stronger of its slots counts, or the short dots of Morse would be lost. */
function read(r: Ring, n: number): void {
  if (!gl) return;
  const a = one.subarray(0, r.cols), b = other.subarray(0, r.cols), y = (n % ROWS + ROWS) % ROWS, out = r.data.subarray(y * r.cols, (y + 1) * r.cols), { hum } = r;
  sampleRow(n * PER, r.lo, r.w, a);
  sampleRow(n * PER + 1, r.lo, r.w, b);
  for (let x = 0; x < r.cols; x++) {
    let v = a[x]! > b[x]! ? a[x]! : b[x]!; // each has a place for every column
    if (hum?.fade[x] && v > hum.usual[x]!) v = Math.max(hum.usual[x]!, v - hum.fade[x]!);
    out[x] = v < 0 ? 0 : v < 1 ? 1 : v; // 0 is for where nothing was received
  }
  // Beside each level goes the strongest near by, for the height: thin signals would come and go between the points of the mesh.
  for (let x = 0; x < r.cols; x++) {
    let most = 0;
    for (let i = Math.max(0, x - r.near), end = Math.min(r.cols - 1, x + r.near); i <= end; i++) if (out[i]! > most) most = out[i]!;
    both[x * 2] = out[x]!;
    both[x * 2 + 1] = most;
  }
  r.rows[y] = n;
  r.old[y] = 0;
  gl.bindTexture(gl.TEXTURE_2D, r.texture);
  gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, y, r.cols, 1, gl.RG, gl.UNSIGNED_BYTE, both);
}
/** Read what is missing or has changed, the newest first, until `end`. True once nothing is. */
function fill(r: Ring, row: number, end: ClockMs): boolean {
  for (let k = 0; k < ROWS; k++) {
    const n = row - k, y = (n % ROWS + ROWS) % ROWS;
    if (r.rows[y] === n && !r.old[y]) continue;
    if (performance.now() > end) return false;
    read(r, n);
    version++;
  }
  return true;
}
/** Look for lines that never change, bit by bit, as the flat pictures do. */
function* humOf(r: Ring, slot: number): Job<Hum> {
  const rows: Float32Array[] = [];
  for (let k = 0; store.calm && k < LOOKS; k++) {
    const row = new Float32Array(r.cols);
    if (sampleRow(slot - k * APART, r.lo, r.w, row)) rows.push(row);
    if (k % 8 === 7) yield;
  }
  return yield* findHum(rows, r.cols);
}
/** Look again. Only where it looks much different is everything read again. */
function* watch(r: Ring, slot: number): Job<void> {
  const { lo, w } = r, hum = yield* humOf(r, slot);
  if (r.lo !== lo || r.w !== w) return;
  let changed = 0;
  for (let x = 0; x < r.cols; x++) if (Math.abs(hum.fade[x]! - (r.hum?.fade[x] ?? 0)) > 6) changed++;
  if (!r.hum || changed > r.cols * .004) { r.hum = hum; r.old.fill(1); }
}
/** The sharp rows of another part of the band are made beside those that are shown. */
function* renew(slot: number, to: Part): Job<void> {
  if (!draft) return;
  Object.assign(draft, to, { hum: null } satisfies Partial<typeof draft>);
  draft.rows.fill(-1);
  draft.hum = yield* humOf(draft, slot);
  while (!fill(draft, rowNow(), performance.now() + 1)) yield;
}
function reachOf({ lo, w }: View): Part {
  const b = theBand(), from = Math.max(b.lo, lo - w * BESIDE), to = Math.min(b.hi, lo + w * (1 + BESIDE));
  return { lo: from, w: to - from, near: Math.max(1, Math.round(.8 * 3 / ACROSS * w / (to - from) * NEAR)) };
}

/** Bring the rows up to date. `late` slots before `slot` have changed, or all with `released`. */
function follow(gl: WebGL2RenderingContext, slot: number, late: number, released: boolean, now: ClockMs): void {
  if (!wide || !near || !draft) return;
  const row = Math.floor(slot / PER), b = theBand(), here = `${b.id} ${b.lo} ${b.hi}`;
  if (band !== here || faded !== store.calm) {
    // Of another band nothing is worth keeping, not even for a moment.
    for (const r of [wide, near]) { if (band !== here) clear(gl, r); r.old.fill(1); r.hum = null; }
    Object.assign(wide, { lo: b.lo, w: b.hi - b.lo } satisfies Partial<typeof wide>);
    if (band !== here) Object.assign(near, reachOf(goal()));
    band = here; faded = store.calm; job = null; humAt = -Infinity;
  }
  if (released) for (const r of [wide, near, draft]) r.old.fill(1);
  else if (late) for (let k = 0, all = Math.min(ROWS, Math.ceil(late / PER) + 1); k < all; k++) { const y = ((row - k) % ROWS + ROWS) % ROWS; wide.old[y] = near.old[y] = draft.old[y] = 1; }
  if (view.lo !== seen.lo || view.w !== seen.w) { seen = { ...view }; movedAt = now; }

  const end = now + SLICE, gliding = isGliding(), wanted = reachOf(gliding ? goal() : view), fits = (r: View) => Math.abs(r.lo - wanted.lo) < view.w * 1e-6 && Math.abs(r.w / wanted.w - 1) < 1e-6;
  // What is new goes first, or the front edge would lag behind.
  read1(near, row); read1(wide, row);
  // A hand that goes on gets sharp rows on its way, too, before it leaves these.
  const away = view.lo < near.lo - 1e-9 && near.lo > b.lo || view.lo + view.w > near.lo + near.w + 1e-9 && near.lo + near.w < b.hi || view.w < near.w / 5;
  if ((!job || !job.part) && !fits(near) && (gliding || away || now - movedAt >= REST && !isWaiting())) job = { part: wanted, steps: renew(slot, wanted) };
  else if (job?.part && gliding && !fits(job.part)) job = { part: wanted, steps: renew(slot, wanted) };
  if (!job && fill(near, row, end) && fill(wide, row, end) && now - humAt > HUM_EVERY) { humAt = now; job = { steps: watch(looks++ % 4 === 1 ? wide : near, slot) }; }
  while (job && !job.done && performance.now() < end) job.done = job.steps.next().done;
  if (!job?.done) return;
  if (!job.part) job = null;
  else if (!gliding) { [near, draft] = [draft, near]; job = null; version++; }
}
/** The newest row, if it isn't there yet. */
function read1(r: Ring, row: number): void { const y = row % ROWS; if (r.rows[y] !== row || r.old[y]) { read(r, row); version++; } }

// ---------- the chip ----------
const COMMON = `#version 300 es
precision highp float;precision highp sampler2D;
uniform sampler2D wide,near;
uniform vec4 parts;    // where the rows of the whole band and the sharp ones begin, and how wide they are. All frequencies count from the left edge of the view
uniform float newest;  // the row at the front edge
vec2 levels(float f,float n){ // its level, and the strongest near by
  float t=(min(n,newest)+.5)/${ROWS}.,b=(f-parts.z)/parts.w;
  return b>0.&&b<1.?texture(near,vec2(b,t)).rg:texture(wide,vec2((f-parts.x)/parts.y,t)).rg;
}
uniform sampler2D tones; // the color of each level, and how high it stands
vec4 tone(float v){return texture(tones,vec2((v*255.+.5)/256.,.5));}
`;
const HILLS = `${COMMON}
in vec2 p;
uniform vec2 size;     // of the canvas
uniform vec2 part;     // of a row that has passed at the front, and between this row and the one the mesh is tied to
uniform float across,shift,front,deep,eye,sine,cosine,high;
out float f,n,age,h;
float rise(float f,float n){return tone(levels(f,n).g).a;}
void main(){
  bool first=p.y==0.;
  age=first?0.:min(1.,p.y+part.x/${ROWS}.);
  n=newest-part.y-p.y*${ROWS}.+(first?part.y:0.);
  f=(p.x+shift)*across;
  h=(rise(f,n)*2.+rise(f,n-1.)+rise(f,n+1.))/4.;
  float s=eye/(eye+age*deep*cosine),x=size.x*.5+(p.x+shift-.5)*size.x*s,y=front-(h*high*cosine+age*deep*sine)*s;
  gl_Position=vec4(x/size.x*2.-1.,1.-y/size.y*2.,age*1.8-.9,1.);
}`;
const COLORS = `${COMMON}
in float f,n,age,h;
uniform float up,ten,cell; // how far it has opened, rows in ten seconds, and from one point of the mesh to the next
uniform vec3 sky;
uniform vec4 lanes[${LANES}]; // strips on the ground: from, to, the line in it, and how clear
uniform vec3 inks[${LANES}];
uniform int count;
uniform vec4 piece;      // a marked one: from, to, and between which rows back
out vec4 color;
void main(){
  float v=levels(f,n).r,back=age*${ROWS}.,px=max(fwidth(f),1e-6);
  // Light comes from the left, so what counts is how steeply the ground rises along the band.
  float turn=dFdx(f)*dFdy(n)-dFdy(f)*dFdx(n),lit=turn==0.?0.:(dFdx(h)*dFdy(n)-dFdy(h)*dFdx(n))/turn*cell*1.5;
  vec3 c=tone(v).rgb*(1.+clamp(lit*2.2,-.35,.5)*up);
  float mark=abs(mod(back+ten*.5,ten)-ten*.5)/max(fwidth(back),1e-6);
  if(back>ten*.5&&v>0.)c+=vec3(.10,.13,.14)*up*(1.-smoothstep(.4,1.4,mark));
  for(int i=0;i<count;i++){
    vec4 l=lanes[i];
    if(f>l.x-px&&f<l.y+px)c=mix(c,inks[i],l.w*up*smoothstep(l.x-px,l.x,f)*(1.-smoothstep(l.y,l.y+px,f)));
    c=mix(c,inks[i],.6*up*step(-1e8,l.z)*(1.-smoothstep(.4,1.2,abs(f-l.z)/px)));
  }
  if(piece.y>piece.x&&f>piece.x&&f<piece.y&&back>piece.z&&back<piece.w)c=mix(c,vec3(.95,.76,.31),.3);
  color=vec4(mix(c,sky,up*smoothstep(.5,1.,age)),1.);
}`;
const NAMES = ['wide', 'near', 'tones', 'parts', 'newest', 'size', 'part', 'across', 'shift', 'cell', 'front', 'deep', 'eye', 'sine', 'cosine', 'high', 'up', 'ten', 'sky', 'lanes', 'inks', 'count', 'piece'] as const;
let refusal = '3D needs WebGL 2 on a graphics chip, and this browser has none to offer. The waterfall stays flat.';

function start(): boolean {
  if (!canDraw()) return false;
  if (!canvas) {
    canvas = document.createElement('canvas');
    canvas.id = 'relief';
    canvas.setAttribute('aria-hidden', true);
    canvas.hidden = true;
    $('spec').before(canvas);
    canvas.addEventListener('webglcontextlost', (e) => {
      e.preventDefault();
      gl = null;
      refused = true;
      if (part) toast('3D ended: the browser took the graphics chip away (WebGL context lost). It comes back when the browser gives it back.');
    });
    canvas.addEventListener('webglcontextrestored', () => { refused = false; });
  }
  // Where a program only plays the graphics chip, a few pictures a second would be all there is.
  const g = canvas.getContext('webgl2', { alpha: false, antialias: true, stencil: false, failIfMajorPerformanceCaveat: true });
  if (!g || g.isContextLost()) { refused = true; return false; }
  const program = g.createProgram();
  for (const [kind, words] of [[g.VERTEX_SHADER, HILLS], [g.FRAGMENT_SHADER, COLORS]] as const) {
    const shader = g.createShader(kind);
    if (!shader) { refused = true; return false; } // the browser took the chip away just now, and says so when it gives it back
    g.shaderSource(shader, words);
    g.compileShader(shader);
    g.attachShader(program, shader);
  }
  g.linkProgram(program);
  if (!g.getProgramParameter(program, g.LINK_STATUS)) {
    refused = true;
    refusal = '3D could not start: the graphics chip refused the program that draws it. The waterfall stays flat.';
    return false;
  }
  gl = g;
  gl.useProgram(program);
  spots = Object.fromEntries(NAMES.map((name) => [name, gl!.getUniformLocation(program, name)])) as NonNullable<typeof spots>; // one for each name; `gl` was set above
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  // Three views wide, as far away there is room for what lies beside.
  const mesh = new Float32Array((ACROSS + 1) * (DOWN + 1) * 2), faces = new Uint32Array(ACROSS * DOWN * 6);
  for (let y = 0, i = 0; y <= DOWN; y++) for (let x = 0; x <= ACROSS; x++) { mesh[i++] = 3 * x / ACROSS - 1; mesh[i++] = y / DOWN; }
  // Column by column, so that those that can't be seen are left out.
  for (let x = 0, i = 0; x < ACROSS; x++) for (let y = 0; y < DOWN; y++) { const a = y * (ACROSS + 1) + x, b = a + ACROSS + 1; faces.set([a, b, a + 1, a + 1, b, b + 1], i); i += 6; }
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, mesh, gl.STATIC_DRAW);
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, faces, gl.STATIC_DRAW);
  const p = gl.getAttribLocation(program, 'p');
  gl.enableVertexAttribArray(p);
  gl.vertexAttribPointer(p, 2, gl.FLOAT, false, 0, 0);
  gl.enable(gl.DEPTH_TEST);
  tones = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tones);
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.LINEAR], [gl.TEXTURE_MAG_FILTER, gl.LINEAR], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]] as const) gl.texParameteri(gl.TEXTURE_2D, k, v);
  wide = ring(gl, WIDE); near = ring(gl, NEAR); draft = ring(gl, NEAR);
  band = painted = '';
  tonesOf = -1;
  job = null;
  return true;
}
/** When it can't be shown for now, half-made rows are dropped; the next time they are read anew. */
function forget(): void { job = null; painted = ''; piece = null; }

/** Here from 0 to 1, as the chip has them. One comes out for each of the three. */
const rgb = (word: string) => [16, 8, 0].map((n) => (parseInt(word.slice(1), 16) >> n & 255) / 255) as Rgb;
const skyNow = () => [0, 8, 16].map((n) => (empty >> n & 255) / 255) as Rgb;
function takeTones(gl: WebGL2RenderingContext): void {
  if (tonesOf === toned) return;
  tonesOf = toned;
  const table = new Uint8Array(256 * 4);
  new Uint32Array(table.buffer).set(bright);
  for (let v = 0; v < 256; v++) table[v * 4 + 3] = Math.round(heightOf(v) * 255);
  new Uint32Array(table.buffer)[0] = empty & 0xffffff;
  gl.bindTexture(gl.TEXTURE_2D, tones);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, 256, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, table);
}

/** Called after the flat waterfall had its turn, with what is new in the rows. */
export function drawRelief(slot: number, late: number, released: boolean, now: ClockMs): void {
  if (!part || !gl) return;
  follow(gl, slot, late, released, now);
  if (canvas && !canvas.hidden) { takeTones(gl); paint(gl, canvas, slot); }
}
function paint(gl: WebGL2RenderingContext, canvas: HTMLCanvasElement, slot: number): void {
  if (!wide || !near || !spots) return;
  const q = camera(), W = width(), H = Math.max(LEAST, foot), dense = Math.min(small.matches ? 1.5 : 2, devicePixelRatio || 1), w = Math.round(W * dense), h = Math.round(H * dense);
  const lanes = strips().slice(0, LANES), box: [number, number, number, number] | null = piece && [piece.lo - view.lo, piece.hi - view.lo, (playhead() - piece.to) / TICK, (playhead() - piece.from) / TICK];
  // Nothing changes while somebody pauses, and then nothing is drawn.
  const state = [slot, view.lo, view.w, w, h, part, store.tilt, toned, version, box, ...lanes.flatMap(({ a, b, f, color, part }) => [a, b, f, color, part])].join();
  if (state === painted) return;
  painted = state;
  if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h; canvas.style.height = `${H}px`; }
  const row = Math.floor(slot / PER), tied = row - row % STEP, cell = 3 / ACROSS, sky = skyNow();
  gl.viewport(0, 0, w, h);
  gl.clearColor(...sky, 1);
  gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
  [wide.texture, near.texture, tones].forEach((texture, i) => { gl.activeTexture(gl.TEXTURE0 + i); gl.bindTexture(gl.TEXTURE_2D, texture); });
  gl.activeTexture(gl.TEXTURE0);
  gl.uniform1i(spots.wide, 0); gl.uniform1i(spots.near, 1); gl.uniform1i(spots.tones, 2);
  gl.uniform4f(spots.parts, wide.lo - view.lo, wide.w, near.lo - view.lo, near.w);
  gl.uniform2f(spots.size, W, H);
  // The mesh is tied to the rows and to the frequencies, or thin lines would shimmer as they move. The number of a
  // row has more digits than the chip can count with, so it gets what is left after whole rings.
  gl.uniform1f(spots.newest, row % ROWS);
  gl.uniform2f(spots.part, slot / PER - tied, row - tied);
  gl.uniform1f(spots.shift, -(view.lo / view.w / cell % 1) * cell);
  gl.uniform3fv(spots.sky, sky);
  gl.uniform4fv(spots.lanes, new Float32Array(LANES * 4).map((_, i) => { const l = lanes[i >> 2]; return !l ? 0 : i % 4 === 3 ? l.part : i % 4 === 2 && l.f == null ? -1e9 : [l.a, l.b, l.f][i % 4]! - view.lo; })); // the third, too, or it had been -1e9
  gl.uniform3fv(spots.inks, new Float32Array(LANES * 3).map((_, i) => lanes[i / 3 | 0] ? rgb(lanes[i / 3 | 0]!.color)[i % 3]! : 0));
  gl.uniform1i(spots.count, lanes.length);
  gl.uniform4f(spots.piece, ...box ?? [0, 0, 0, 0] as const);
  for (const [name, v] of [['across', view.w], ['cell', cell * view.w], ['front', q.front], ['deep', q.deep], ['eye', q.eye], ['sine', q.sin], ['cosine', q.cos], ['high', q.high], ['up', q.up], ['ten', 10_000 / TICK]] as const) gl.uniform1f(spots[name], v);
  const half = .5 / scaleAt(q, 1), b = theBand(), column = (u: number) => clamp(Math.floor((u + 1) / cell), 0, ACROSS);
  const first = column(Math.max(.5 - half, (b.lo - view.lo) / view.w) - cell), end = column(Math.min(.5 + half, (b.hi - view.lo) / view.w) + 2 * cell);
  gl.drawElements(gl.TRIANGLES, Math.max(0, end - first) * DOWN * 6, gl.UNSIGNED_INT, first * DOWN * 6 * 4);
  write(q, W, H);
}
/** How long ago, beside the land, and what was said or decoded, where it was sent. */
function write(q: Camera, W: number, H: number): void {
  const over = $('over'), dense = Math.min(2, devicePixelRatio || 1), w = Math.round(W * dense), h = Math.round(H * dense), c = over.getContext('2d')!;
  if (over.width !== w || over.height !== h) { over.width = w; over.height = h; }
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, W, H);
  if (part < 1) return;
  const used: [x: number, y: number, wide: number][] = [], spot = (f: Khz, ms: number): [x: number, y: number, size: number] => {
    const age = ms / TICK / ROWS;
    const s = scaleAt(q, age);
    return [W / 2 + ((f - view.lo) / view.w - .5) * W * s, q.front - age * q.deep * q.sin * s, s];
  };
  c.textBaseline = 'middle';
  c.font = `13px ${FONT}`;
  c.fillStyle = '#a8b5b0';
  const right = Math.min(view.lo + view.w, theBand().hi);
  for (let s = 10; s <= 40; s += 10) { const [x, y] = spot(right, s * 1000); if (x + 44 < W) { c.fillText(`${s} s`, x + 8, y); used.push([x, y, 30]); } }
  // Farther back they would be too small to read, and too many.
  if (store.words) writeWords(c, W, (f: Khz, ms: number) => ms < WORDS ? spot(f, ms) : null, used);
}
