// Finding radios that are plugged in, and how the server gets at each: two pages of the settings.
import { about, editRadio, radioOf } from './radio-store.js';
import { act, ask, field, isSearching, labeled, lead, part, pick, redraw, row } from './settings-kit.js';
import { el, keysOf, text, toast } from './util.js';
import type { ProgramSeen, Radio, RadioKind, RadioProgram, RadioRuns, RadioSearch, Stick } from './protocol-types.js';
import type { Answer, Failed } from './settings-kit.js';

export const KINDS: Record<RadioKind, string> = { sdrplay: 'SDRplay', rtl_sdr: 'RTL-SDR', airspy: 'Airspy R2 or Mini', airspy_hf: 'Airspy HF+', hack_rf: 'HackRF', lime_sdr: 'LimeSDR', pluto_sdr: 'PlutoSDR', other: 'Another kind' };
/** Samples per second to offer; the server checks them again. */
export const RATES: Record<RadioKind, number[]> = {
  sdrplay: [250e3, 500e3, 1e6, 2e6, 3e6, 4e6, 5e6, 6e6, 8e6, 10e6], rtl_sdr: [1.024e6, 1.8e6, 2.048e6, 2.4e6, 2.56e6, 3.2e6],
  airspy: [2.5e6, 3e6, 6e6, 10e6], airspy_hf: [192e3, 256e3, 384e3, 456e3, 768e3, 912e3], hack_rf: [2e6, 4e6, 6e6, 8e6, 10e6],
  lime_sdr: [250e3, 500e3, 1e6, 2e6, 4e6, 6e6, 8e6, 10e6], pluto_sdr: [1e6, 2e6, 3e6, 4e6, 6e6, 8e6, 10e6], other: [250e3, 500e3, 1e6, 2e6, 4e6, 6e6, 8e6, 10e6],
};
/** From and to in megahertz; the server checks this again, too. */
const TUNES: Record<RadioKind, [from: number, to: number][]> = { sdrplay: [[.001, 2000]], rtl_sdr: [[24, 1766]], airspy: [[24, 1700]], airspy_hf: [[.001, 31], [60, 260]], hack_rf: [[1, 6000]], lime_sdr: [[.1, 3800]], pluto_sdr: [[325, 3800]], other: [[.001, 6000]] };
/** How low a stick goes that hears shortwave, in megahertz. */
const lowest = (stick: Stick): number => typeof stick === 'object' ? .001 : .5;
/** What decides where a radio can go. */
type Ears = Pick<Radio, 'kind' | 'stick'>;
export const canHear = (r: Ears, hz: Hz): boolean => TUNES[r.kind].some(([lo, hi]) => hz >= (r.kind === 'rtl_sdr' && r.stick ? lowest(r.stick) : lo) * 1e6 && hz <= hi * 1e6);
/** Where a new band of this kind of radio begins: center and rate. */
const BEGINS: Partial<Record<RadioKind, [center: Hz, rate: number]>> = { rtl_sdr: [146e6, 2.4e6], airspy: [146e6, 2.5e6], pluto_sdr: [435e6, 2e6], airspy_hf: [7.15e6, 384e3], hack_rf: [7.15e6, 2e6] };
export const newBand = (r: Ears): [center: Hz, rate: number] => r.stick ? [7.15e6, 1.024e6] : BEGINS[r.kind] ?? [7.15e6, 500e3];
export const kindWhy = (kind: RadioKind): string => `Decides which frequencies and sample rates it can do.${kind === 'sdrplay' ? '' : ' Not tested by us with a real one.'}`;

const clock = (ms: number): string => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

/** Look again and again while `box` is on the page. */
function watch(box: HTMLElement, look: () => void, every: number): void {
  look();
  const timer = setInterval(() => box.isConnected ? look() : clearInterval(timer), every);
}

// ---------- how the server gets at a radio ----------
/** How it is gotten at, with everything it can have, while it is being changed. */
type Runs = { where?: 'here' | 'there', program?: RadioProgram, driver?: string, serial?: string, host?: string, port?: number, control?: number };
const PROGRAMS: Record<RadioProgram, string> = { soapy_connector: 'cqusdr-soapy', rtl_connector: 'rtl_connector', rtl_tcp: 'rtl_tcp' };
/** Whether this leads to another stick. What is at the antenna of that one nobody has said. */
const isOther = (was: Runs | undefined, now: Runs | null): boolean => (['where', 'host', 'port', 'serial'] as const).some((k) => was?.[k] !== now?.[k]);
let named: string | null = null; // the radio of another kind that waits for the name of its driver
/** The page about it. Every radio is driven by a small program of its own. */
export function programPage(id: string): HTMLElement[] | null {
  const r = radioOf(id);
  if (!r) return null;
  const { runs } = r, installed = about().installed ?? {}, fits = keysOf(PROGRAMS).filter((p) => p === 'soapy_connector' || r.kind === 'rtl_sdr'), usual = fits.find((p) => installed[p]) ?? fits.at(-1) ?? 'soapy_connector';
  const set = (words: string, change: (o: Runs) => Runs | null) => editRadio(id, r.bias_tee && isOther(runs, change({ ...runs })) ? `${words.replace(/\.$/, '')}. The bias tee is off now, as this may be another stick.` : words, (o) => {
    const next = change({ ...o.runs });
    if (isOther(o.runs, next)) delete o.bias_tee;
    // After a change of kind the old choice may be impossible.
    if (next && !(next.program && fits.includes(next.program))) next.program = usual;
    if (next && (next.where !== 'here' || o.kind !== 'other')) delete next.driver;
    if (next) o.runs = next as RadioRuns; /* each choice below puts in all that its `where` needs */ else delete o.runs;
  });
  const put = <K extends keyof Runs>(key: K, words: string, value: Runs[K]) => set(words, (o) => { if (value) o[key] = value; else delete o[key]; return o; });
  const waits = named === id && r.kind === 'other' && runs?.where !== 'here', driver = (v: string): false | void => {
    if (!v) return false;
    named = null;
    return void (waits ? set('This server starts it.', () => ({ where: 'here', program: usual, driver: v })) : put('driver', `Driver: ${v}`, v));
  };
  const out: HTMLElement[] = [lead('The server can start it and keep it running, or connect to one that runs already.'),
    row('Who starts it', runs?.where === 'here' ? 'Only one program can use a radio, so stop any other first.' : runs ? 'Someone else, here or on another computer' : 'Its address is given when the server is started. That counts for the first radio that is on and has this choice.',
      pick([['', 'As the server was started'], ['here', 'This server'], ['there', 'It runs already']], waits ? 'here' : runs?.where ?? '', (v) => {
        named = null;
        if (v === 'here' && r.kind === 'other') { named = id; toast('Say which driver it needs.'); return redraw(); }
        if (v === 'here') set('This server starts it.', () => ({ where: v, program: usual })); else if (v) set('It runs already.', () => ({ where: 'there', program: usual, host: '127.0.0.1', port: usual === 'rtl_tcp' ? 1234 : 4590 })); else set('As the server was started.', () => null);
      }))];
  const itsDriver = (now: string | undefined): HTMLElement => row('Driver', 'SoapySDR\'s name for it, such as bladerf', field(now, driver));
  if (waits) return [...out, itsDriver('')];
  if (!runs) return out;
  out.push(row('Program', fits.length > 1 ? 'rtl_connector and rtl_tcp are for sticks, cqusdr-soapy for all kinds.' : 'It comes with cqusdr and uses SoapySDR. Without it, soapy_connector of OpenWebRX is used.',
    pick(fits.map((p) => [p, runs.where === 'here' && installed[p] === false ? `${PROGRAMS[p]}, not installed` : PROGRAMS[p]]), runs.program, (typed) => {
      const v = fits.find((p) => p === typed);
      if (v) set(`Program: ${PROGRAMS[v]}`, (o) => { o.program = v; if (v === 'rtl_tcp') delete o.control; return o; });
    })));
  if (runs.where === 'here') {
    if (r.kind === 'other') out.push(itsDriver(runs.driver));
    out.push(row('Serial number', 'Which one it is. Empty if there is only one of this kind.', field(runs.serial, (v) => void put('serial', v ? `Serial number: ${v}` : 'No serial number', v))), going(id));
  } else {
    const port = (key: 'port' | 'control') => (v: number): false | void => { if (!(Number.isInteger(v) && v > 0 && v < 65536)) { toast('A port is a number from 1 to 65535.'); return false; } put(key, `Port: ${v}`, v); };
    const more: { numeric: true, className: string } = { numeric: true, className: 'short' };
    out.push(row('Computer', 'Its name or address', labeled(field(runs.host, (v) => v ? void put('host', `Computer: ${v}`, v) : false), 'Computer')), row('Port', 'Where the samples come from', field(runs.port, port('port'), more)));
    if (runs.program !== 'rtl_tcp') out.push(row('Port for commands', '', field(runs.control ?? runs.port + 1, port('control'), more)));
  }
  return out;
}
let shown: { id: string, box: HTMLElement } | null = null; // the lines go on where they are while the page around them is drawn anew
/** How the program the server started is doing, and the last it said. */
function going(id: string): HTMLElement {
  if (shown?.id === id && shown.box.isConnected) return shown.box;
  if (isSearching()) return el('div');
  const box = el('div'), log = el('div', 'said'), again = act('Start it again', async () => { const all = await ask('POST', '/api/radios/program', { restart: id }); if (all.failed == null) draw(all); });
  shown = { id, box };
  log.tabIndex = 0;
  log.setAttribute('role', 'log');
  log.setAttribute('aria-live', 'off');
  log.setAttribute('aria-label', 'What it said last');
  let line: HTMLElement | null = null;
  const draw = (all: Record<string, ProgramSeen> | undefined): void => {
    const now = all?.[id], state = !now ? 'It begins when this radio is on.' : now.since_ms ? `Running since ${clock(now.since_ms)}.${now.starts > 1 ? ` Started ${now.starts} times.` : ''}` : now.trouble ? `Trouble: ${now.trouble}.` : 'Starting.';
    if (!line || !!now !== !!line.querySelector('button')) { line = now ? row('How it is doing', state, again) : row('How it is doing', state); box.replaceChildren(line, log); }
    line.querySelector('small')!.textContent = state; // row() made it for these words
    const low = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
    log.hidden = !now?.log.length;
    log.replaceChildren(...(now?.log ?? []).map((l) => { const p = el('p'); p.append(text('time', clock(l.at_ms)), ` ${l.text}`); return p; }));
    if (low) log.scrollTop = log.scrollHeight;
  };
  draw(about().programs);
  watch(box, async () => {
    try { const reply = await fetch('/api/radios/program'); if (reply.ok) draw(await reply.json() as Record<string, ProgramSeen>); /* the types are made from the server's own */ } catch { /* it is asked again soon */ }
  }, 3000);
  return box;
}

// ---------- finding what is plugged in ----------
let looking: HTMLElement | null = null;
/** Somebody else could be reading now. */
export function forgetFinder(): void { looking = shown = named = null; }
/** The page's contents. `add` takes a radio with its first bands. */
export function finderPage(add: (found: Radio) => void): HTMLElement[] {
  if (looking?.isConnected) return [looking];
  const box = looking = el('div');
  let state: RadioSearch | null = null, timer = 0;
  const good = (reply: Answer<'POST', '/api/radios/find'> | Failed): RadioSearch | null => reply.failed == null ? reply : null;
  const look = async (interrupt: string[] = []): Promise<void> => {
    const now = good(await ask('POST', '/api/radios/find', { interrupt }));
    if (now) { state = now; draw(); follow(); }
  };
  const follow = (): void => {
    clearTimeout(timer);
    if (state?.running && box.isConnected) timer = setTimeout(async () => { state = good(await ask('GET', '/api/radios/find')) ?? (state && { ...state, running: false }); draw(); follow(); }, 700);
  };
  const draw = (): void => {
    if (!state) return box.replaceChildren(text('p', 'One moment…', 'why'));
    const { running, at_ms, found, notes, in_use, can_look } = state, none = !can_look.sticks && !can_look.others;
    const out: HTMLElement[] = [lead('Radios that are plugged into this computer. One you add is switched off and has a few bands to begin with.'), row('Look for radios', none ? 'There is no program to look with here. Install rtl-sdr for RTL-SDR sticks and cqusdr-soapy for the others.' : can_look.others ? 'It takes a few seconds, and can interrupt another program that uses a radio.' : 'Finds only RTL-SDR sticks. For other kinds, install cqusdr-soapy.',
      act(running ? 'Looking…' : at_ms ? 'Look again' : 'Look for radios', () => look(), running || none))];
    if (in_use.length && !none) {
      const names = in_use.map((r) => r.name).join(' and ');
      out.push(row(`Not while ${names} ${in_use.length > 1 ? 'are' : 'is'} on`, 'Radios of the same kind are left out. Looking for them too stops the sound for a moment.', act('Look for these too', () => look(in_use.map((r) => r.id)), running)));
    }
    for (const n of notes) out.push(text('p', n, 'why'));
    if (at_ms && !running) out.push(...part(found.length ? 'Found' : 'No radio was found'));
    if (at_ms && !running && !found.length) out.push(text('p', 'Check the cable, and that no other program is using it.', 'why'));
    for (const f of found) {
      const about = [KINDS[f.kind], f.serial ? `serial number ${f.serial}` : 'no serial number', f.kind !== 'sdrplay' && 'not tested by us with a real one'].filter(Boolean).join(', ');
      if (f.there) out.push(row(f.name, `${about}. It is there already, as ${f.there}.`));
      else {
        const more = act('Add', () => add(f.device));
        more.setAttribute('aria-label', `Add ${f.name}`);
        out.push(row(f.name, `${about}.${f.perhaps ? ` This may be ${f.perhaps}, which has no serial number in its settings.` : ''}`, more));
      }
    }
    box.replaceChildren(...out);
  };
  draw();
  ask('GET', '/api/radios/find').then(good).then((now) => { if (now) { state = now; draw(); follow(); } });
  return [box];
}
