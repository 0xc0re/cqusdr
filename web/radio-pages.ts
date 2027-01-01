// Radios and bands: what each radio is, whether it is in use, and its list of bands.
import { levelBar, paintLevel } from './levels.js';
import { KINDS, RATES, canHear, kindWhy, newBand } from './radio-finder.js';
import { restRows } from './rest-page.js';
import { NO_GAIN, stickRows } from './stick-page.js';
import { allRadios, change, editRadio, isHere, near, needsFirst, newId, radioOf, rangeOf, reach, runs } from './radio-store.js';
import { act, ask, choose, draftField, field, flip, labeled, leavePage, letGo, note, once, openPage, part, pick, readFrequency, redraw, row, way } from './settings-kit.js';
import { meant } from './frequencies.js';
import { el, keysOf, text, toast } from './util.js';
import type { Rules } from './frequencies.js';
import type { BandProfile, Radio, RadioKind } from './protocol-types.js';

const some = (n: number, one: string): string => `${n} ${n === 1 ? one : `${one}s`}`;
/** How it is doing, in a sentence. */
function stateOf(r: Radio): string {
  const run = runs(r), now = r.bands.find((b) => b.id === run?.band);
  if (!r.on) return `Switched off, ${some(r.bands.length, 'band')} kept`;
  return !run ? 'It starts in a moment.' : run.trouble ? `Trouble: ${run.trouble}.` : now ? `Receiving ${now.name}` : 'Receiving';
}
const inUse = (r: Radio): HTMLElement => row('In use', '', flip(r.on, (on) => {
  if (!on && !allRadios().some((o) => o.on && o.id !== r.id)) return toast('One radio is always on. Switch another one on first.');
  if (on && !r.bands.length) return toast('Give it a band first.');
  editRadio(r.id, `${r.name} is ${on ? 'on' : 'off'}`, (o) => { o.on = on; });
}));
const bandWay = (r: Radio) => (b: BandProfile): HTMLElement => way(b.name, rangeOf(b), isHere(r, b) ? 'On now' : b.owner_only ? 'Only you' : '', () => openPage('band', b.id), isHere(r, b));
const newWay = (r: Radio): HTMLElement => way('Add a band', '', '', () => openPage('new-band', r.id));

let brought: HTMLElement | null = null; // what an import said, until this page is left
export const forgetImport = (): void => { brought = null; };
export function radiosPage(): HTMLElement[] {
  const all = [...allRadios()].sort((a, b) => Number(b.on) - Number(a.on)), out: HTMLElement[] = brought ? [brought] : [], first = needsFirst();
  const find = way('Find radios', 'Looks what is plugged into this computer', '', () => openPage('find-radios'));
  if (first) out.push(...part('No radio is set up yet', 'Find yours and add it. For one that another program or computer drives, open “Gain, antenna and filters” of the one below, then “Its program”.'), find);
  for (const r of all) {
    out.push(...part(r.name, stateOf(r)), inUse(r), way('Gain, antenna and filters', '', r.gain == null ? 'Automatic' : `Gain ${r.gain}`, () => openPage('radio', r.id)));
    if (!r.on) { out.push(way('Its bands', '', String(r.bands.length), () => openPage('bands', r.id))); continue; }
    out.push(...restRows(r), ...part(all.length > 1 ? `Bands of ${r.name}` : 'Its bands'), ...r.bands.map(bandWay(r)), newWay(r));
  }
  return [...out, ...part('More'), ...(first ? [] : [find]), row('Bring in bands from OpenWebRX', 'From its settings.json. What you have stays.', ...choose('Choose a file', '.json,application/json', bringIn, 'Settings of OpenWebRX'))];
}
export const bandsPage = (id: string): HTMLElement[] | undefined => { const r = radioOf(id); return r && [...r.bands.map(bandWay(r)), newWay(r)]; };

async function bringIn(file: File): Promise<void> {
  const reply = await ask('POST', '/api/radios/import', await file.text());
  if (reply.failed != null) return;
  const old = JSON.stringify(allRadios()), done = await change('Brought in.', (all) => { all.splice(0, all.length, ...reply.radios.radios); });
  if (!done && JSON.stringify(allRadios()) === old && !reply.notes.length) return toast('Nothing new in that file.');
  brought = note(done ? 'Brought in' : 'Nothing new in that file', ...reply.notes);
  redraw();
}

/** Automatic, or a level. `usual` names what "nothing chosen" means. */
export function gainRow(why: string, of: Pick<Radio, 'gain'>, usual: string, set: (gain: number | null) => void): HTMLElement {
  const isOwn = of.gain != null, controls: HTMLElement[] = [pick([['auto', usual], ['own', 'Set by hand']], isOwn ? 'own' : 'auto', (v) => set(v === 'own' ? 60 : null))];
  if (isOwn) {
    const bar = levelBar('Gain', 'gain'), i = bar.querySelector('input')!; // levelBar() made it
    i.defaultValue = String(of.gain);
    paintLevel(i);
    letGo(i, set);
    controls.push(bar);
  }
  return row('Gain', why, ...controls);
}
const put = <T extends object, K extends keyof T>(one: T, key: K, value: T[K] | null | undefined): void => { if (value == null || value === '') delete one[key]; else one[key] = value; };

/** With which rate, and from which center, another kind of radio hears a band, or nothing if it can't. */
function rateFor(kind: RadioKind, b: BandProfile): Partial<Pick<BandProfile, 'rate' | 'center_hz'>> | undefined {
  const all = RATES[kind];
  if (kind === 'airspy_hf' ? all.includes(b.rate) : b.rate >= Math.min(...all) && b.rate <= Math.max(...all)) return {};
  const half = Math.max(b.high_hz - b.center_hz, b.center_hz - b.low_hz), there = all.find((q) => reach(q) >= half);
  if (there) return { rate: there };
  const rate = all.find((q) => 2 * reach(q) >= b.high_hz - b.low_hz);
  return rate ? { rate, center_hz: Math.round((b.low_hz + b.high_hz) / 2000) * 1000 } : undefined;
}
/** What another kind means for the bands, in words. Nothing, after having said why, if one of them is too wide for it. */
function suit(r: Radio, kind: RadioKind): string | undefined {
  const wide = r.bands.find((b) => !rateFor(kind, b));
  if (wide) return void toast(`${wide.name} is too wide for that kind, which hears ${+(2 * reach(Math.max(...RATES[kind])) / 1e6).toFixed(2)} MHz at once at most.`);
  return r.bands.some((b) => rateFor(kind, b)?.rate) ? '. Its bands have other sample rates now' : '';
}
export function radioPage(id: string): HTMLElement[] | null {
  const r = radioOf(id);
  if (!r) return null;
  const edit = (words: string, fn: (o: Radio) => void) => editRadio(id, words, fn);
  const out: HTMLElement[] = [text('p', stateOf(r), 'why lead'),
    row('Name', 'Only you see this', field(r.name, (v) => v ? void edit(`It is called ${v} now.`, (o) => { o.name = v; }) : false)),
    row('Kind', kindWhy(r.kind), pick(Object.entries(KINDS), r.kind, (typed) => { const v = keysOf(KINDS).find((k) => k === typed), words = v && suit(r, v); if (!v) return; if (words == null) return redraw(); edit(`Kind: ${KINDS[v]}${words}`, (o) => {
      o.kind = v;
      if (v !== 'rtl_sdr') { delete o.stick; delete o.bias_tee; }
      for (const b of o.bands) Object.assign(b, rateFor(v, b));
      // What the server starts has to fit, and another kind needs the name of its driver first.
      if (o.runs && (v === 'other' && o.runs.where === 'here' || v !== 'rtl_sdr' && o.runs.program !== 'soapy_connector')) delete o.runs; else if (o.runs?.where === 'here') delete o.runs.driver;
    }); })),
    ...stickRows(r),
    gainRow(`Automatic backs off by itself when a strong station overloads the radio.${r.stick === 'direct' ? ` ${NO_GAIN}` : ''}`, r, 'Automatic', (v) => edit(v == null ? 'Gain: automatic' : `Gain: ${v}`, (o) => put(o, 'gain', v))),
    row('Antenna', 'The input\'s name, as the driver calls it. Empty for the usual one.', field(r.antenna, (v) => edit(v ? `Antenna: ${v}` : 'Antenna: the usual one', (o) => put(o, 'antenna', v))))];
  if (r.kind === 'sdrplay') {
    const filter = (name: string, why: string, key: 'block_fm' | 'block_dab') => row(name, why, flip(r[key], (v) => edit(`${name}: ${v ? 'on' : 'off'}`, (o) => { o[key] = v; })));
    out.push(filter('Block FM and AM broadcast', 'Keeps strong local stations out. Off by itself on bands where you listen to them.', 'block_fm'),
      filter('Block digital broadcast', 'A filter for 155 to 235 MHz, off by itself on bands inside it', 'block_dab'));
  }
  out.push(row('Frequency correction', 'In parts per million. 0 if stations are where they should be.', field(r.ppm, (v) => edit(`Frequency correction: ${v}`, (o) => { o.ppm = v; }), { numeric: true, className: 'short' })),
    way('Its program', 'What drives the radio, and who starts it', !r.runs ? '' : r.runs.where === 'here' ? 'Started here' : 'Runs already', () => openPage('program', id)));
  if (!r.on) out.push(row('Remove this radio', 'With its bands', act('Remove', () => { leavePage(); change(`${r.name} is removed.`, (all) => { all.splice(all.findIndex((o) => o.id === id), 1); }); })));
  return out;
}

/** A radio that was found, with ids nothing else has. */
export const addRadio = once(async (found: Radio) => {
  const taken = new Set(allRadios().flatMap((q) => [q.id, ...q.bands.map((b) => b.id)])), radio = JSON.parse(JSON.stringify(found)) as Radio; // plain data
  for (const one of [radio, ...radio.bands]) {
    if (taken.has(one.id)) one.id = newId(one.id);
    taken.add(one.id);
  }
  if (await change(`${radio.name} is added.`, (all) => { all.push(radio); })) { leavePage(); openPage('radio', radio.id); }
});

/** The new band as it is typed. It only exists once it has a name and a place. */
export function newBandPage(id: string): HTMLElement[] | null {
  const r = radioOf(id);
  if (!r) return null;
  const box = el('div'), [middle] = newBand(r), side = middle < 30e6 ? .15e6 : 1e6;
  const name = labeled(draftField({ placeholder: '20 m' }), 'Name'), from = labeled(draftField({ inputMode: 'decimal', placeholder: near(middle - side), className: 'short' }), 'From'), to = labeled(draftField({ inputMode: 'decimal', placeholder: near(middle + side), className: 'short' }), 'To');
  const add = once(async () => {
    const title = name.value.trim(), missing = [name, from, to].find((i) => !i.value.trim());
    if (missing) { missing.focus(); return toast(missing === name ? 'Give the band a name first.' : 'Say where it begins and where it ends, in MHz.'); }
    // Each edge tells how the other one is meant.
    const beside = (other: HTMLInputElement): Rules => { const rules = { covers: (hz: Hz) => canHear(r, hz) }; const { hz } = meant(other.value, rules); return hz == null ? rules : { ...rules, near: hz }; };
    const lo = readFrequency(from, beside(to));
    if (!lo) return from.focus();
    const hi = readFrequency(to, beside(from));
    if (!hi) return to.focus();
    if (hi <= lo) { to.focus(); return toast(`It begins at ${near(lo)} MHz, so it has to end above that.`); }
    const place = placeFor(r.kind, lo, hi);
    if (!place) return;
    const band: BandProfile = { id: newId(title), name: title, low_hz: lo, high_hz: hi, ...place, owner_only: false, background: [] }; // the server names its parts
    if (await editRadio(id, `${title} is added.`, (o) => { o.bands.push(band); })) { leavePage(); openPage('band', band.id); }
  });
  for (const i of [name, from, to]) i.onkeydown = (e) => { if (e.key === 'Enter') add(); };
  box.append(row('Name', 'On the button everyone sees', name), row('From', 'In MHz', from), row('To', 'In MHz', to), row('', '', act('Add the band', add)));
  return [box];
}

/** The center and rate with which a kind of radio hears all of this, or nothing after having said so. */
export function placeFor(kind: RadioKind, lo: Hz, hi: Hz): Pick<BandProfile, 'center_hz' | 'rate'> | undefined {
  const rate = RATES[kind].find((q) => 2 * reach(q) >= hi - lo);
  if (!rate) return void toast(`This radio hears ${+(2 * reach(Math.max(...RATES[kind])) / 1e6).toFixed(2)} MHz at once at most.`);
  return { center_hz: Math.round((lo + hi) / 2000) * 1000, rate };
}
