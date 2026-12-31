// Finding radios that are plugged in, and how the server gets at each: two pages of the settings.
import { about, editRadio, radioOf } from './radio-store.js';
import { act, ask, field, isSearching, labeled, lead, part, pick, redraw, row } from './settings-kit.js';
import { el, text, toast } from './util.js';

export const KINDS = { sdrplay: 'SDRplay', rtl_sdr: 'RTL-SDR', airspy: 'Airspy R2 or Mini', airspy_hf: 'Airspy HF+', hack_rf: 'HackRF', lime_sdr: 'LimeSDR', pluto_sdr: 'PlutoSDR', other: 'Another kind' };
/** Samples per second to offer; the server checks them again. */
export const RATES = {
  sdrplay: [250e3, 500e3, 1e6, 2e6, 3e6, 4e6, 5e6, 6e6, 8e6, 10e6], rtl_sdr: [1.024e6, 1.8e6, 2.048e6, 2.4e6, 2.56e6, 3.2e6],
  airspy: [2.5e6, 3e6, 6e6, 10e6], airspy_hf: [192e3, 256e3, 384e3, 456e3, 768e3, 912e3], hack_rf: [2e6, 4e6, 6e6, 8e6, 10e6],
  lime_sdr: [250e3, 500e3, 1e6, 2e6, 4e6, 6e6, 8e6, 10e6], pluto_sdr: [1e6, 2e6, 3e6, 4e6, 6e6, 8e6, 10e6], other: [250e3, 500e3, 1e6, 2e6, 4e6, 6e6, 8e6, 10e6],
};
/** From and to in megahertz; the server checks this again, too. */
const TUNES = { sdrplay: [[.001, 2000]], rtl_sdr: [[24, 1766]], airspy: [[24, 1700]], airspy_hf: [[.001, 31], [60, 260]], hack_rf: [[1, 6000]], lime_sdr: [[.1, 3800]], pluto_sdr: [[325, 3800]], other: [[.001, 6000]] };
export const canHear = (kind, hz) => TUNES[kind].some(([lo, hi]) => hz >= lo * 1e6 && hz <= hi * 1e6);
/** Where a new band of this kind of radio begins: center and rate. */
export const newBand = (kind) => ({ rtl_sdr: [146e6, 2.4e6], airspy: [146e6, 2.5e6], pluto_sdr: [435e6, 2e6], airspy_hf: [7.15e6, 384e3], hack_rf: [7.15e6, 2e6] })[kind] ?? [7.15e6, 500e3];
export const kindWhy = (kind) => `Decides which frequencies and sample rates it can do.${kind === 'sdrplay' ? '' : ' Not tested by us with a real one.'}`;

const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

/** Look again and again while `box` is on the page. */
function watch(box, look, every) {
  look();
  const timer = setInterval(() => box.isConnected ? look() : clearInterval(timer), every);
}

// ---------- how the server gets at a radio ----------
const PROGRAMS = { soapy_connector: 'soapy_connector', rtl_connector: 'rtl_connector', rtl_tcp: 'rtl_tcp' };
let named = null; // the radio of another kind that waits for the name of its driver
/** The page about it. Every radio is driven by a small program of its own. */
export function programPage(id) {
  const r = radioOf(id);
  if (!r) return null;
  const { runs } = r, installed = about().installed ?? {}, fits = Object.keys(PROGRAMS).filter((p) => p === 'soapy_connector' || r.kind === 'rtl_sdr'), usual = fits.find((p) => installed[p]) ?? fits.at(-1);
  const set = (words, change) => editRadio(id, words, (o) => {
    const next = change({ ...o.runs });
    // After a change of kind the old choice may be impossible.
    if (next && !fits.includes(next.program)) next.program = usual;
    if (next && (next.where !== 'here' || o.kind !== 'other')) delete next.driver;
    if (next) o.runs = next; else delete o.runs;
  });
  const put = (key, words, value) => set(words, (o) => { if (value) o[key] = value; else delete o[key]; return o; });
  const waits = named === id && r.kind === 'other' && runs?.where !== 'here', driver = (v) => {
    if (!v) return false;
    named = null;
    return void (waits ? set('This server starts it.', () => ({ where: 'here', program: usual, driver: v })) : put('driver', `Driver: ${v}`, v));
  };
  const out = [lead('The server can start it and keep it running, or connect to one that runs already.'),
    row('Who starts it', runs?.where === 'here' ? 'Only one program can use a radio, so stop any other first.' : runs ? 'Someone else, here or on another computer' : 'Its address is given when the server is started. That counts for the first radio that is on and has this choice.',
      pick([['', 'As the server was started'], ['here', 'This server'], ['there', 'It runs already']], waits ? 'here' : runs?.where ?? '', (v) => {
        named = null;
        if (v === 'here' && r.kind === 'other') { named = id; toast('Say which driver it needs.'); return redraw(); }
        if (v === 'here') set('This server starts it.', () => ({ where: v, program: usual })); else if (v) set('It runs already.', () => ({ where: v, program: usual, host: '127.0.0.1', port: usual === 'rtl_tcp' ? 1234 : 4590 })); else set('As the server was started.', () => null);
      }))];
  const itsDriver = (now) => row('Driver', 'SoapySDR\'s name for it, such as bladerf', field(now, driver));
  if (waits) return [...out, itsDriver('')];
  if (!runs) return out;
  out.push(row('Program', fits.length > 1 ? 'rtl_connector and rtl_tcp are for sticks, soapy_connector for all kinds.' : 'It comes with OpenWebRX and uses SoapySDR.',
    pick(fits.map((p) => [p, runs.where === 'here' && installed[p] === false ? `${PROGRAMS[p]}, not installed` : PROGRAMS[p]]), runs.program, (v) => set(`Program: ${v}`, (o) => { o.program = v; if (v === 'rtl_tcp') delete o.control; return o; }))));
  if (runs.where === 'here') {
    if (r.kind === 'other') out.push(itsDriver(runs.driver));
    out.push(row('Serial number', 'Which one it is. Empty if there is only one of this kind.', field(runs.serial, (v) => void put('serial', v ? `Serial number: ${v}` : 'No serial number', v))), going(id));
  } else {
    const port = (key) => (v) => { if (!(Number.isInteger(v) && v > 0 && v < 65536)) { toast('A port is a number from 1 to 65535.'); return false; } put(key, `Port: ${v}`, v); };
    const more = { numeric: true, className: 'short' };
    out.push(row('Computer', 'Its name or address', labeled(field(runs.host, (v) => v ? void put('host', `Computer: ${v}`, v) : false), 'Computer')), row('Port', 'Where the samples come from', field(runs.port, port('port'), more)));
    if (runs.program !== 'rtl_tcp') out.push(row('Port for commands', '', field(runs.control ?? runs.port + 1, port('control'), more)));
  }
  return out;
}
let shown = null; // { id, box }: the lines go on where they are while the page around them is drawn anew
/** How the program the server started is doing, and the last it said. */
function going(id) {
  if (shown?.id === id && shown.box.isConnected) return shown.box;
  if (isSearching()) return el('div');
  const box = el('div'), log = el('div', 'said'), again = act('Start it again', async () => { const all = await ask('POST', '/api/radios/program', { restart: id }); if (all.failed == null) draw(all); });
  shown = { id, box };
  log.tabIndex = 0;
  log.setAttribute('role', 'log');
  log.setAttribute('aria-live', 'off');
  log.setAttribute('aria-label', 'What it said last');
  let line = null;
  const draw = (all) => {
    const now = all?.[id], state = !now ? 'It begins when this radio is on.' : now.since_ms ? `Running since ${clock(now.since_ms)}.${now.starts > 1 ? ` Started ${now.starts} times.` : ''}` : now.trouble ? `Trouble: ${now.trouble}.` : 'Starting.';
    if (!line || !!now !== !!line.querySelector('button')) { line = now ? row('How it is doing', state, again) : row('How it is doing', state); box.replaceChildren(line, log); }
    line.querySelector('small').textContent = state;
    const low = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
    log.hidden = !now?.log.length;
    log.replaceChildren(...(now?.log ?? []).map((l) => { const p = el('p'); p.append(text('time', clock(l.at_ms)), ` ${l.text}`); return p; }));
    if (low) log.scrollTop = log.scrollHeight;
  };
  draw(about().programs);
  watch(box, async () => {
    try { const reply = await fetch('/api/radios/program'); if (reply.ok) draw(await reply.json()); } catch { /* it is asked again soon */ }
  }, 3000);
  return box;
}

// ---------- finding what is plugged in ----------
let looking = null;
/** Somebody else could be reading now. */
export function forgetFinder() { looking = shown = named = null; }
/** The page's contents. `add` takes a radio with its first bands. */
export function finderPage(add) {
  if (looking?.isConnected) return [looking];
  const box = looking = el('div');
  let state = null, timer = 0;
  const good = (reply) => reply.failed == null ? reply : null;
  const look = async (interrupt = []) => {
    const now = good(await ask('POST', '/api/radios/find', { interrupt }));
    if (now) { state = now; draw(); follow(); }
  };
  const follow = () => {
    clearTimeout(timer);
    if (state?.running && box.isConnected) timer = setTimeout(async () => { state = good(await ask('GET', '/api/radios/find')) ?? { ...state, running: false }; draw(); follow(); }, 700);
  };
  const draw = () => {
    if (!state) return box.replaceChildren(text('p', 'One moment…', 'why'));
    const { running, at_ms, found, notes, in_use, can_look } = state, none = !can_look.sticks && !can_look.others;
    const out = [lead('Radios that are plugged into this computer. One you add is switched off and has a few bands to begin with.'), row('Look for radios', none ? 'There is no program to look with here. Install rtl-sdr for RTL-SDR sticks and SoapySDR\'s tools for the others.' : can_look.others ? 'It takes a few seconds, and can interrupt another program that uses a radio.' : 'Finds only RTL-SDR sticks. For other kinds, install SoapySDR\'s tools.',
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
