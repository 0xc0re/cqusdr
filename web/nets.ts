// Captions, and the nets that everyone may read along with: a list, and a page for each of them.
// The server keeps times in UTC; here they are the owner's own.
import { editNet, options, optionsReply, setOption } from './station-store.js';
import { act, draftField, field, flip, frequencyField, isSearching, labeled, leavePage, once, openPage, part, pick, readFrequency, row, same, way } from './settings-kit.js';
import { canHear } from './radio-finder.js';
import { allRadios, haveRadios } from './radio-store.js';
import { el, mhz, text, toast } from './util.js';
import type { Rules } from './frequencies.js';
import type { BandProfile, Mode, Net } from './protocol-types.js';
import type { NetNow } from './station-store.js';

const DAYS = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'];
const MODES: Record<string, string> = { '': 'Usual mode', lsb: 'LSB', usb: 'USB', am: 'AM', fm: 'FM', cw: 'CW' };
const MOST = 50;

/** A minute of the day and days of the week, moved by so many minutes. Past midnight it is another day. */
export function moved(minute: number, days: number[], by: number): [minute: number, days: number[]] {
  const at = minute + by, over = Math.floor(at / 1440);
  return [((at % 1440) + 1440) % 1440, days.map((d) => ((d - 1 + over) % 7 + 7) % 7 + 1).sort((a, b) => a - b)];
}
const behind = (): number => new Date().getTimezoneOffset(); // UTC is this many minutes later
const clock = (m: number): string => `${String(Math.floor(m / 60) % 24).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`;
const isWork = (days: number[]): boolean => days.join() === '1,2,3,4,5';

/** When and where a net is, in a few words. */
function about(net: NetNow): string {
  const where = `${mhz(net.freq_hz / 1000)} MHz${net.mode ? ` ${net.mode.toUpperCase()}` : ''}`;
  if (net.starts_min == null) return `${where}, always`;
  const [from, days] = moved(net.starts_min, net.days ?? [], -behind()), short = days.map((d) => DAYS[d - 1]?.slice(0, 3));
  return `${where}, ${!days.length ? 'every day' : isWork(days) ? 'Monday to Friday' : short.join(', ')} from ${clock(from)} to ${clock(from + (net.minutes ?? 0))}`;
}

export function netsPage(): HTMLElement[] {
  if (!isSearching()) shown = null;
  const o = options(), reply = optionsReply();
  if (!reply) return [text('p', 'One moment…', 'why')];
  const works = !o.speech ? 'What is said is written down on this computer, by whisper.cpp\'s server. scripts/speech.sh starts it.' : reply.captions ? 'They work.' : 'Nothing answers there yet. scripts/speech.sh starts the speech recognition.';
  // Whoever started the server said where; nothing on this page may send sound to another place.
  const given = reply.speech_given;
  const out: HTMLElement[] = given ? [row('Write captions', reply.captions == null ? `Nothing has answered at ${given} yet. That is where the server was told to look when it was started.` : `${reply.captions ? 'What is said is written down' : 'Nothing answers any more'} at ${given}, as the server was told when it was started.`)] : [row('Write captions', works, flip(!!o.speech, (v) => setOption('speech', v ? lastSpeech : null, `Captions: ${v ? 'on' : 'off'}`)))];
  if (o.speech && !given) {
    lastSpeech = o.speech;
    out.push(row('Speech recognition', 'Its address on this computer, as everything that is said is sent there', field(o.speech, (v): false | void => {
      if (/^\d+$/.test(v)) v = `127.0.0.1:${v}`;
      if (!/^(127\.\d+\.\d+\.\d+|\[::1\]):\d{1,5}$/.test(v)) { toast('It looks like 127.0.0.1:8178.'); return false; }
      setOption('speech', v, `Speech recognition: ${v}`);
    })));
  }
  out.push(...part('Nets', 'What is said on these while they are on can be read and searched by everyone, even if you keep other amateurs to yourself. Ask those who run a net first.'));
  o.nets.forEach((net, i) => out.push(way(net.name, about(net), '', () => openNet(i))));
  if (o.nets.length < MOST) out.push(way('Add a net', '', '', () => openPage('new-net')));
  return out;
}
const USUAL = '127.0.0.1:8178';
let lastSpeech = USUAL; // where it was last, or usually is

const bands = (): BandProfile[] => allRadios().flatMap((r) => r.bands), isOn = (hz: Hz): boolean => bands().some((b) => hz >= b.low_hz && hz <= b.high_hz);
const rules = (): Rules => ({ bands: bands(), ...(haveRadios() && { covers: (hz: Hz) => allRadios().some((r) => canHear(r.kind, hz)) }) });
const mhzOf = (hz: Hz): string => mhz(hz / 1000);
/** Somebody else could be reading now. */
export function forgetNets(): void { shown = null; lastSpeech = USUAL; }
let shown: { i: number, net: NetNow | undefined } | null = null; // the net whose page is open, and the place in the list it was opened by
/** That net now. The list may have become another one on another device, and then its place is another one, too. */
export function netAt(i: number): NetNow | undefined {
  const all = options().nets;
  if (shown?.i !== i) shown = { i, net: all[i] };
  const { net } = shown;
  if (!net) return all[i];
  const now = all.find((n) => same(n, net)) ?? all.find((n) => n.name === net.name) ?? all.find((n) => n.freq_hz === net.freq_hz);
  shown.net = now ?? net;
  return now;
}
const openNet = (i: number): void => { shown = null; openPage('net', i); };
/** The page of one net. It goes by its place in the list when it was opened, as a net has no other name of its own. */
export function netPage(i: number): HTMLElement[] | null {
  const net = optionsReply() && netAt(i);
  if (!net) return optionsReply() ? null : [text('p', 'One moment…', 'why')];
  const set = (words: string, change: Partial<Net>) => editNet(net, change, words);
  const timed = net.starts_min != null, [from, days] = moved(net.starts_min ?? 0, net.days ?? [], -behind()), at = (minute: number, on: number[]): Pick<Net, 'starts_min' | 'days'> => { const [starts_min, moves] = moved(minute, on, behind()); return { starts_min, days: moves }; };
  const out: HTMLElement[] = [row('Name', '', field(net.name, (v) => v ? void set(`It is called ${v} now.`, { name: v }) : false)),
    row('Frequency', haveRadios() && !isOn(net.freq_hz) ? 'In MHz. No band of this station has it.' : 'In MHz', labeled(frequencyField(net.freq_hz, mhzOf, rules(), (hz) => void set(`${net.name}: ${mhzOf(hz)} MHz`, { freq_hz: hz })), 'Frequency in MHz'),
      labeled(pick(Object.entries({ ...MODES, ...(net.mode && !MODES[net.mode] && { [net.mode]: net.mode.toUpperCase() }) }), net.mode ?? '', (v) => set(`${net.name}: ${MODES[v] ?? v}`, { mode: v ? v as Mode : null } /* one of those above */)), 'Mode')),
    row('It is on', '', pick([['', 'At a time of day'], ['1', 'Always']], timed ? '' : '1', (v) => set(`${net.name}: ${v ? 'always on' : 'at a time of day'}`, v ? { starts_min: null, minutes: 60, days: [] } : { ...at(1200, []), minutes: 60 })))];
  if (timed) {
    out.push(row('Begins', 'Your local time. Check it when the clocks change.', field(clock(from), (v) => { const [h = NaN, m = NaN] = v.split(':').map(Number); return Number.isFinite(h + m) && void set(`${net.name} begins at ${v}.`, at(h * 60 + m, days)); }, { type: 'time', required: true })),
      row('Lasts', 'Minutes', field(net.minutes, (v): false | void => { if (!(Number.isInteger(v) && v >= 1 && v <= 1440)) { toast('A net lasts from a minute to a day.'); return false; } set(`${net.name} lasts ${v} minutes.`, { minutes: v }); }, { type: 'number', numeric: true, min: '1', max: '1440', step: '5', className: 'short' })),
      row('Days', 'None means every day.', week(days, (next) => set(`${net.name}: ${next.length ? next.map((d) => DAYS[d - 1]).join(', ') : 'every day'}`, at(from, next)))));
  }
  out.push(row('Remove this net', '', act('Remove', () => { leavePage(); setOption('nets', (all) => { const at = all.findIndex((n) => same(n, net)), by = at > -1 ? at : all.findIndex((n) => n.name === net.name); return all.filter((_, k) => k !== by); }, `${net.name} is removed.`); })));
  return out;
}
function week(days: number[], set: (days: number[]) => void): HTMLDivElement {
  const e = el('div', 'days');
  e.setAttribute('role', 'group');
  DAYS.forEach((name, n) => {
    const on = days.includes(n + 1), b = text('button', name.charAt(0));
    b.onclick = () => set(on ? days.filter((d) => d !== n + 1) : [...days, n + 1].sort((a, c) => a - c));
    b.setAttribute('aria-label', name);
    b.setAttribute('aria-pressed', on);
    e.append(b);
  });
  return e;
}
/** A net needs a name and a frequency before there is one; the rest is set on its page. */
export function newNetPage(): HTMLElement[] {
  const box = el('div'), name = labeled(draftField({}), 'Name'), freq = labeled(draftField({ inputMode: 'decimal', placeholder: '3.905', className: 'short' }), 'Frequency in MHz');
  const add = once(async () => {
    const title = name.value.trim();
    if (!title) { toast('Give the net a name first.'); return name.focus(); }
    if (!freq.value.trim()) { toast('Say on which frequency the net is, in MHz.'); return freq.focus(); }
    const hz = readFrequency(freq, rules());
    if (!hz) return freq.focus();
    if (!await setOption('nets', (all) => [...all, { name: title, freq_hz: hz }], `${title} is added.`)) return;
    const i = options().nets.findIndex((n) => n.name === title && Math.abs(n.freq_hz - hz) < 1);
    leavePage();
    if (i > -1) openNet(i);
  });
  for (const i of [name, freq]) i.onkeydown = (e) => { if (e.key === 'Enter') add(); };
  box.append(row('Name', '', name), row('Frequency', 'In MHz', freq), row('', 'It is on all the time until you say when.', act('Add the net', add)));
  return [box];
}
