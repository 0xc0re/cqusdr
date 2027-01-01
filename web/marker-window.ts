// Where the owner puts markers on the map for everyone, changes them, and reads lists of them from files.
import { middleOf } from './grid.js';
import { show as showLayer, shown } from './map-items.js';
import { allMarkers, changeMarkers, importMarkers, KINDS, refreshMarkers, setDraft, written } from './markers.js';
import { cam } from './map-view.js';
import { openSide, shutSide, side } from './windows.js';
import { isHeld } from './hold.js';
import { save } from './state.js';
import { el, small, text, toast } from './util.js';
import type { LatLon } from './map-view.js';
import type { Marker } from './markers.js';
import type { MarkerKind } from './protocol-types.js';

/** What the form is about: a marker, or one that is new and has no id yet. */
type Draft = LatLon & Pick<Marker, 'name' | 'kind' | 'text' | 'link'> & { id?: number };

const MOST_SHOWN = 200;
const win = side('places', 'Markers', 80, 330, 500, () => { shutSide(win); editing = null; setDraft(null); });
const ask = el('div', 'ask'), box = el('input'), list = el('div', 'hits'), foot = el('div', 'foot'), form = el('form');
let editing: Draft | null = null, fly: (m: Marker) => void = () => {}; // the marker in the form, without an id if it is new
Object.assign(box, { placeholder: 'Find a marker', autocomplete: 'off' });
box.setAttribute('aria-label', 'Find a marker');
box.oninput = draw;
ask.append(box);
win.body.append(ask, list, form, foot);

const field = (name: string, input: HTMLElement): HTMLElement => { const l = el('label'); l.append(text('span', name), input); return l; };
const input = (most: number, words = ''): HTMLInputElement => Object.assign(el('input'), { maxLength: most, placeholder: words, autocomplete: 'off' });
const name = input(60), kind = el('select'), note = input(200, 'Frequency, tone, meeting times'), link = input(300, 'https://'), where = input(60, '42.36, -71.06 or FN42'), warns = text('p', ''), go = text('button', 'Save', 'go'), no = text('button', 'Cancel'), buttons = el('div', 'do');
kind.append(...Object.entries(KINDS).map(([id, words]) => Object.assign(text('option', words), { value: id })));
link.inputMode = 'url';
no.type = 'button';
buttons.append(no, go);
form.append(warns, field('Name', name), field('What it is', kind), field('Note', note), field('Its own page', link), field('Where', where), buttons);

const kindNow = (): MarkerKind => kind.value as MarkerKind; // its options are the names in KINDS
const placeWords = ({ lat, lon }: LatLon): string => `${lat.toFixed(5)}, ${lon.toFixed(5)}`;
/** From degrees as maps write them, or a grid square, whose middle it is. */
export function readPlace(words: string): LatLon | null {
  const m = words.trim().match(/^(-?\d{1,2}(?:\.\d+)?)°?[\s,;]+(-?\d{1,3}(?:\.\d+)?)°?$/);
  if (!m) return middleOf(words.trim());
  const lat = Number(m[1]), lon = Number(m[2]);
  return Math.abs(lat) <= 90 && Math.abs(lon) <= 180 ? { lat, lon } : null;
}
/** The form's marker is put where somebody pressed on the map. */
export function putHere(place: LatLon | null | undefined): void {
  if (!editing || !place) return;
  where.value = placeWords(place);
  show();
}
function show(): void {
  const p = readPlace(where.value);
  if (p) setDraft({ ...p, kind: kindNow() });
  where.toggleAttribute('data-wrong', !p);
  warns.textContent = `${editing?.id ? '' : 'Press on the map to put it there. '}${kind.value === 'home' ? 'Everyone who visits sees where this is. A grid square tells less than the exact place.' : 'Everyone who visits sees it.'}`;
}
where.oninput = kind.onchange = show;

/** `fn` moves the map to a marker. */
export function setupMarkers(fn: (m: Marker) => void): void { fly = fn; }
export function openMarkers(): void {
  editing = null;
  setDraft(null);
  // Who hid them would not see what they do.
  if (!shown('markers')) { showLayer('markers', true); save(); }
  openSide(win);
  draw();
  refreshMarkers().then(() => { if (!editing) draw(); });
}
/** Only the owner has it. What was being written goes, too. */
export function forgetMarkers(): void { closeMarkers(); for (const i of [box, name, note, link, where]) i.value = ''; list.replaceChildren(); }
export function closeMarkers(): void { if (win.on || isHeld(win)) win.close(); }
win.news = draw;
export function editMarker(m: Draft): void {
  openSide(win); // first, as this closes it if Help had taken its place
  editing = m;
  name.value = m.name;
  kind.value = m.kind;
  note.value = m.text;
  link.value = m.link;
  where.value = placeWords(m);
  draw();
  show();
  win.body.scrollTop = 0;
  // On a phone the keyboard would cover the map, where the place is chosen.
  if (!m.id && !small.matches) name.focus({ preventScroll: true });
}
function back(): void { editing = null; setDraft(null); draw(); }
no.onclick = back;
form.onsubmit = async (e) => {
  e.preventDefault();
  const p = readPlace(where.value), page = link.value.trim();
  if (!name.value.trim()) { name.focus(); return toast('Give it a name first.'); }
  const mine = editing;
  if (!mine) return;
  if (!p) { where.focus(); return toast('Write the place as latitude and longitude, or as a grid square.'); }
  go.disabled = true;
  const good = await changeMarkers({ put: [{ id: mine.id ?? 0, name: name.value, kind: kindNow(), note: note.value, link: page && !/^[a-z]+:/i.test(page) ? `https://${page}` : page, ...p }] });
  go.disabled = false;
  if (!good) return;
  toast(mine.id ? 'Changed for everyone.' : 'Everyone sees it now.');
  if (editing === mine) back(); else draw(); // another one may be in the form meanwhile
};

async function remove(m: Marker): Promise<void> {
  if (!await changeMarkers({ remove: [m.id] })) return draw();
  draw();
  toast(`Removed ${m.name}`, async () => { if (await changeMarkers({ put: [written(m)] })) draw(); });
}
function row(m: Marker): HTMLElement {
  const e = el('div', 'mk'), open = el('button'), rm = text('button', '×', 'rm');
  open.append(text('span', KINDS[m.kind]), text('span', m.name));
  open.title = 'Go there and change it';
  open.onclick = () => { fly(m); editMarker(m); };
  rm.setAttribute('aria-label', `Remove ${m.name}`);
  rm.onclick = () => remove(m);
  e.append(open, rm);
  return e;
}
function draw(): void {
  if (!win.on) return;
  const all = allMarkers();
  form.hidden = !editing;
  list.hidden = foot.hidden = !!editing;
  ask.hidden = !!editing || all.length < 8;
  if (editing) return;
  const wanted = ask.hidden ? '' : box.value.trim().toLowerCase(), hits = all.filter((m) => `${m.name} ${KINDS[m.kind]} ${m.text}`.toLowerCase().includes(wanted)).sort((a, b) => +!!a.fromFile - +!!b.fromFile || a.name.localeCompare(b.name));
  const out = hits.slice(0, MOST_SHOWN).map(row), files = all.filter((m) => m.fromFile).length;
  if (hits.length > MOST_SHOWN) out.push(text('p', `${hits.length - MOST_SHOWN} more. Type part of a name to find them.`));
  if (!all.length) out.push(text('p', 'Mark repeaters, clubs or towers for everyone who looks at the map.'), text('p', 'A list can be a table saved as CSV, with name, latitude and longitude in its first line, or the map page of receiverbook.de as your browser saves it.'));
  else if (!hits.length) out.push(text('p', `Nothing is called “${box.value.trim()}”.`));
  list.replaceChildren(...out);
  const add = text('button', 'Add a marker'), load = text('button', 'Import a list'), pick = Object.assign(el('input'), { type: 'file', accept: '.csv,.txt,.json,.html,.htm', hidden: true });
  add.onclick = () => editMarker({ name: '', kind: 'repeater', text: '', link: '', lat: cam.lat, lon: cam.lon });
  load.title = 'A CSV file with name, latitude and longitude, or the saved map page of receiverbook.de';
  load.onclick = () => pick.click();
  pick.onchange = async () => {
    const file = pick.files?.[0];
    if (!file) return;
    load.disabled = true;
    const got = await importMarkers(file);
    load.disabled = false;
    if (!got) return;
    draw();
    toast([got.new ? `Added ${got.new.toLocaleString('en')}. They stay for a year.` : 'Nothing new.', got.known && `${got.known} were there already, or twice in the file.`, got.left_out && `${got.left_out} without a name or a place left out.`, got.too_many && `${got.too_many} don't fit: there is room for 2,000.`].filter(Boolean).join(' '));
  };
  foot.replaceChildren(add, load, pick);
  if (files) {
    const clear = text('button', files === 1 ? 'Remove the one from a file' : `Remove all ${files.toLocaleString('en')} from files`);
    clear.onclick = async () => { clear.disabled = true; if (await changeMarkers({ remove_from_files: true })) toast('Removed. Import the list again to bring them back.'); draw(); };
    foot.append(clear);
  }
}
