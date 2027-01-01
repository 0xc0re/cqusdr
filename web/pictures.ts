// Pictures received line by line: in the receiver's window as they come, and all of them side by side.
// The lines of Hellschreiber are columns, which are laid out like text, one row under the other.
import { openGallery } from './gallery.js';
import { isHell } from './modes.js';
import { station } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { el, mhz, tap, text, toast, utc } from './util.js';
import type { ModeName } from './modes.js';
import type { Payload } from './protocol-types.js';
import type { ReceiverWindow } from './windows.js';

/** A picture that a receiver draws, or drew. */
export type Picture = {
  rid: ReceiverWindow['rid'], id: number, f: Khz, mode: ModeName, at_ms: SignalMs, width: number, canvas: HTMLCanvasElement,
  /** How many lines there are, and when the last came. */
  lines: number, lineAt: ClockMs,
  /** By how many dots it was turned, so that its edge is at the left. */
  left: number,
};
/** What a receiver keeps of the picture it draws: that, and the copy in its window. */
export type Pictured = { pic?: Picture | null, view?: HTMLCanvasElement };
type Line = Extract<Payload, { type: 'picture' }>;
type Canvas = CanvasRenderingContext2D;

const win = side('pics', 'Pictures', 90, 420, 380, () => shutSide(win)), list = el('div', 'shots'), kept = text('button', 'Earlier ones are in the gallery');
kept.onclick = openGallery;
win.body.append(list, kept);
const KEEP = 24, ROOM = 24e6, LONG_AGO = 24 * 3600_000; // pictures, pixels of all of them together, and milliseconds
const COMES = 60_000, AT_ONCE = 6; // one of the newest with a line in this time is still being received
let all: Picture[] = []; // the newest first
const COLUMNS = 160, DOT = 2, GAP = 6; // of Hellschreiber in a row, the size of its dots, and what is between two rows
const FAX_LINE = 1200 / 1810; // a chart's lines lie closer together than its dots

/** One line for a receiver. */
export function onLine(r: Pick<ReceiverWindow, 'rid' | 'f' | 'mode' | 'q'> & Pictured, p: Line, at_ms: SignalMs): void {
  let pic = all.find((q) => q.rid === r.rid && q.id === p.id);
  if (!pic) {
    pic = { rid: r.rid, id: p.id, f: r.f, mode: r.mode, at_ms, width: p.width, lines: 0, lineAt: performance.now(), left: 0, canvas: el('canvas') };
    pic.canvas.width = isHell(r.mode) ? COLUMNS * DOT : p.width;
    pic.canvas.height = 64;
    pic.canvas.setAttribute('role', 'img');
    pic.canvas.setAttribute('aria-label', `Picture received on ${mhz(r.f)}`);
    all = [pic, ...all].slice(0, KEEP);
    if (win.on) draw();
  }
  if (p.width !== pic.width || p.rgb.length !== p.width * 3 || p.line > 4000) return;
  const last = isHell(pic.mode) ? column(pic, p) : line(pic, p);
  pic.lines = Math.max(pic.lines, last + 1);
  pic.lineAt = performance.now();
  if (p.line % 64 === 0) tidyPictures();
  shape(pic);
  const box = r.q('.tx');
  if (r.pic !== pic) {
    r.pic = pic;
    r.view = pic.canvas.cloneNode() as HTMLCanvasElement; // as what it was made of
    r.view.title = 'Show all pictures';
    r.view.setAttribute('aria-hidden', true); // the same picture is in the window with all of them
    r.view.onclick = openPictures;
    box.replaceChildren(r.view);
  }
  mirror(r);
}
// Each canvas here has only been asked for this kind of context, and onLine() has seen that a line has three numbers for each dot.
/** Draw one line. Returns the lowest row of the picture that is used. */
function line(pic: Picture, p: Line): number {
  if (p.line >= pic.canvas.height) grow(pic, p.line);
  const image = new ImageData(p.width, 1), d = image.data;
  for (let i = 0; i < p.width; i++) {
    const from = (i + pic.left) % p.width * 3;
    d[i * 4] = p.rgb[from]!; d[i * 4 + 1] = p.rgb[from + 1]!; d[i * 4 + 2] = p.rgb[from + 2]!; d[i * 4 + 3] = 255;
  }
  pic.canvas.getContext('2d')!.putImageData(image, 0, p.line);
  return p.line;
}
function column(pic: Picture, p: Line): number {
  const tall = p.width * DOT, top = Math.floor(p.line / COLUMNS) * (tall + GAP), image = new ImageData(DOT, tall);
  if (top + tall + GAP > pic.canvas.height) grow(pic, top + tall + GAP - 1);
  const c = pic.canvas.getContext('2d')!;
  if (p.line % COLUMNS === 0 || !pic.lines) { c.fillStyle = '#fff'; c.fillRect(0, top, pic.canvas.width, tall + GAP); }
  for (let i = 0; i < image.data.length; i++) image.data[i] = i % 4 === 3 ? 255 : p.rgb[Math.floor(i / 4 / DOT / DOT) * 3 + i % 4]!;
  c.putImageData(image, p.line % COLUMNS * DOT, top);
  return top + tall - 1;
}
/** The window shows a copy, because one canvas can't be in two places. */
function mirror(r: Pick<ReceiverWindow, 'q'> & Pictured): void {
  const { pic, view: v } = r;
  if (!pic || !v) return;
  const { canvas } = pic;
  if (v.width !== canvas.width || v.height !== canvas.height) { v.width = canvas.width; v.height = canvas.height; }
  v.style.aspectRatio = canvas.style.aspectRatio;
  v.getContext('2d')!.drawImage(canvas, 0, 0);
  const box = r.q('.tx');
  // The canvas has room for lines that are still to come. Show the latest one instead.
  box.scrollTop = v.clientHeight * pic.lines / canvas.height - box.clientHeight;
}
function redrawn(pic: Picture, height: number, paint: (c: Canvas, old: HTMLCanvasElement) => void): void {
  const old = el('canvas'), { canvas } = pic, c = canvas.getContext('2d')!;
  old.width = canvas.width; old.height = canvas.height;
  old.getContext('2d')!.drawImage(canvas, 0, 0);
  canvas.height = height;
  paint(c, old);
}
function grow(pic: Picture, line: number): void { redrawn(pic, Math.max(line + 1, Math.min(4096, pic.canvas.height * 2)), (c, old) => c.drawImage(old, 0, 0)); }
function shape(pic: Picture): void { pic.canvas.style.aspectRatio = `${pic.canvas.width} / ${pic.canvas.height * (pic.mode === 'Weather fax' ? FAX_LINE : 1)}`; }

/** The oldest go when all together are too large, as charts and satellites soon are, and everything after a day. */
export function tidyPictures(): void {
  const now = performance.now();
  let room = ROOM;
  const left = all.filter((pic, i) => {
    const age = now - pic.lineAt;
    room -= pic.canvas.width * pic.canvas.height;
    return !(age > LONG_AGO) && (!i || i < AT_ONCE && age < COMES || room >= 0);
  });
  if (left.length === all.length) return;
  all = left;
  if (win.on) draw();
}
export const picturesHere = (): boolean => all.length > 0;
win.news = draw;
export function openPictures(): void { openSide(win); draw(); }
function draw(): void {
  kept.hidden = !station.features.has('gallery');
  list.replaceChildren(...all.map((pic) => {
    const one = el('figure'), words = el('figcaption'), keep = text('button', 'Save');
    keep.onclick = () => save(pic);
    words.append(text('span', `${utc(pic.at_ms)}  ${mhz(pic.f)}  ${pic.mode}`), keep);
    if (pic.mode === 'Weather fax') {
      pic.canvas.title = tap('Click where the left edge belongs');
      pic.canvas.onclick = (e) => {
        const by = Math.round(e.offsetX / pic.canvas.clientWidth * pic.width);
        pic.left = (pic.left + by) % pic.width;
        redrawn(pic, pic.canvas.height, (c, old) => { c.drawImage(old, -by, 0); c.drawImage(old, pic.width - by, 0); });
      };
    }
    one.append(pic.canvas, words);
    return one;
  }));
}
function save(pic: Picture): void {
  const out = el('canvas'), tall = pic.mode === 'Weather fax' ? FAX_LINE : 1;
  out.width = pic.canvas.width;
  out.height = Math.max(1, Math.round(pic.lines * tall));
  out.getContext('2d')!.drawImage(pic.canvas, 0, 0, out.width, pic.lines, 0, 0, out.width, out.height);
  out.toBlob((file) => {
    if (!file) return toast('This browser could not make the file.');
    const link = el('a');
    link.href = URL.createObjectURL(file);
    link.download = `${pic.mode} ${mhz(pic.f)} ${new Date(pic.at_ms).toISOString().slice(0, 16).replace('T', ' ').replace(':', '')} UTC.png`;
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  });
}
