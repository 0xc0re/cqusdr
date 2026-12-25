// Finding radios that are plugged in, and how the server gets at each: a page and a part of the settings.
import { el, text, toast } from './util.js';

export const KINDS = { sdrplay: 'SDRplay', rtl_sdr: 'RTL-SDR', airspy: 'Airspy R2 or Mini', airspy_hf: 'Airspy HF+', hack_rf: 'HackRF', lime_sdr: 'LimeSDR', pluto_sdr: 'PlutoSDR', other: 'Another kind' };
/** Samples per second to offer; the server checks them again. */
export const RATES = {
  sdrplay: [250e3, 500e3, 1e6, 2e6, 3e6, 4e6, 5e6, 6e6, 8e6, 10e6], rtl_sdr: [1.024e6, 1.8e6, 2.048e6, 2.4e6, 2.56e6, 3.2e6],
  airspy: [2.5e6, 3e6, 6e6, 10e6], airspy_hf: [192e3, 256e3, 384e3, 456e3, 768e3, 912e3], hack_rf: [2e6, 4e6, 6e6, 8e6, 10e6],
  lime_sdr: [250e3, 500e3, 1e6, 2e6, 4e6, 6e6, 8e6, 10e6], pluto_sdr: [1e6, 2e6, 3e6, 4e6, 6e6, 8e6, 10e6], other: [250e3, 500e3, 1e6, 2e6, 4e6, 6e6, 8e6, 10e6],
};
/** Where a new band of this kind of radio begins: center and rate. */
export const newBand = (kind) => ({ rtl_sdr: [146e6, 2.4e6], airspy: [146e6, 2.5e6], pluto_sdr: [435e6, 2e6], airspy_hf: [7.15e6, 384e3], hack_rf: [7.15e6, 2e6] })[kind] ?? [7.15e6, 500e3];
export const kindWhy = (kind) => `Decides which frequencies and sample rates it can do.${kind === 'sdrplay' ? '' : ' Not tested by us with a real one.'}`;

const clock = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });

async function ask(method, path, body) {
  try {
    const reply = await fetch(path, { method, headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'That did not work. Try again.');
  } catch { toast('The server can\'t be reached.'); }
  return null;
}
/** Look again and again while `box` is on the page. */
function watch(box, look, every) {
  look();
  const timer = setInterval(() => box.isConnected ? look() : clearInterval(timer), every);
}

// ---------- how the server gets at a radio ----------
const PROGRAMS = { soapy_connector: 'soapy_connector', rtl_connector: 'rtl_connector', rtl_tcp: 'rtl_tcp' };
/** The rows on a radio's page. `parts` are the builders all settings use. */
export function runsRows(r, server, { row, section, pick, field, act }) {
  const { runs } = r, installed = server.installed ?? {}, saved = server.radios.radios.find((o) => o.id === r.id);
  const fits = Object.keys(PROGRAMS).filter((p) => p === 'soapy_connector' || r.kind === 'rtl_sdr'), usual = fits.find((p) => installed[p]) ?? fits.at(-1);
  // After a change of kind the old choice may be impossible.
  if (runs && !fits.includes(runs.program)) runs.program = usual;
  if (runs?.where === 'here' && r.kind !== 'other') delete runs.driver;
  const optional = (key, value) => { if (value) runs[key] = value; else delete runs[key]; };
  const out = [...section('Its program', 'Every radio is driven by a small program of its own. The server can start it and keep it running, or connect to one that runs already.'),
    row('Who starts it', runs?.where === 'here' ? 'Only one program can use a radio, so stop any other first.' : runs ? 'Someone else, here or on another computer' : 'Its address is given when the server is started. That counts for the first radio that is on and has this choice.',
      pick([['', 'As the server was started'], ['here', 'This server'], ['there', 'It runs already']], runs?.where ?? '', (v) => {
        if (v === 'here') r.runs = { where: v, program: usual }; else if (v) r.runs = { where: v, program: usual, host: '127.0.0.1', port: usual === 'rtl_tcp' ? 1234 : 4590 }; else delete r.runs;
      }))];
  if (!runs) return out;
  out.push(row('Program', fits.length > 1 ? 'rtl_connector and rtl_tcp are for sticks, soapy_connector for all kinds.' : 'It comes with OpenWebRX and uses SoapySDR.',
    pick(fits.map((p) => [p, runs.where === 'here' && installed[p] === false ? `${PROGRAMS[p]}, not installed` : PROGRAMS[p]]), runs.program, (v) => { runs.program = v; if (v === 'rtl_tcp') delete runs.control; })));
  if (runs.where === 'here') {
    if (r.kind === 'other') out.push(row('Driver', 'SoapySDR\'s name for it, such as bladerf', field(runs.driver ?? '', (v) => optional('driver', v))));
    out.push(row('Serial number', 'Which one it is. Leave it empty if there is only one of this kind.', field(runs.serial ?? '', (v) => optional('serial', v))));
    if (saved?.runs?.where === 'here') out.push(...going(r, server, { row, act }));
  } else {
    const port = (key) => (v) => Number.isInteger(v) && v > 0 && v < 65536 ? void (runs[key] = v) : false;
    const at = [field(runs.host, (v) => v ? void (runs.host = v) : false), field(runs.port, port('port'), true)];
    at[0].setAttribute('aria-label', 'Computer');
    at[1].setAttribute('aria-label', 'Port');
    if (runs.program !== 'rtl_tcp') { at.push(field(runs.control ?? runs.port + 1, port('control'), true)); at[2].setAttribute('aria-label', 'Port for commands'); at[1].className = at[2].className = 'half'; }
    out.push(row('Address', at.length > 2 ? 'The computer, the port with the samples and the port for commands' : 'The computer and the port', ...at));
  }
  return out;
}
/** How the program the server started is doing, and the last it said. */
function going(r, server, { row, act }) {
  const box = el('div'), log = el('div', 'said'), again = act('Start it again', () => ask('POST', '/api/radios/program', { restart: r.id }).then((all) => all && draw(all)));
  log.tabIndex = 0;
  log.setAttribute('role', 'log');
  log.setAttribute('aria-live', 'off');
  log.setAttribute('aria-label', 'What it said last');
  let line = null;
  const draw = (all) => {
    const now = all?.[r.id], state = !now ? 'It begins when this radio is on.' : now.since_ms ? `Running since ${clock(now.since_ms)}.${now.starts > 1 ? ` Started ${now.starts} times.` : ''}` : now.trouble ? `Trouble: ${now.trouble}.` : 'Starting.';
    if (!line) { line = now ? row('How it is doing', state, again) : row('How it is doing', state); box.replaceChildren(line, log); }
    line.querySelector('small').textContent = state;
    const low = log.scrollTop + log.clientHeight >= log.scrollHeight - 4;
    log.hidden = !now?.log.length;
    log.replaceChildren(...(now?.log ?? []).map((l) => { const p = el('p'); p.append(text('time', clock(l.at_ms)), ` ${l.text}`); return p; }));
    if (low) log.scrollTop = log.scrollHeight;
  };
  draw(server.programs);
  watch(box, async () => {
    try { const reply = await fetch('/api/radios/program'); if (reply.ok) draw(await reply.json()); } catch { /* it is asked again soon */ }
  }, 3000);
  return [box];
}

// ---------- finding what is plugged in ----------
/** The page's contents. `add` takes a radio with its first bands. */
export function finderPage({ row, act }, add) {
  const box = el('div');
  let state = null, timer = 0;
  const look = async (interrupt = []) => {
    const now = await ask('POST', '/api/radios/find', { interrupt });
    if (now) { state = now; draw(); follow(); }
  };
  const follow = () => {
    clearTimeout(timer);
    if (state?.running && box.isConnected) timer = setTimeout(async () => { state = await ask('GET', '/api/radios/find') ?? { ...state, running: false }; draw(); follow(); }, 700);
  };
  const draw = () => {
    if (!state) return box.replaceChildren(text('p', 'One moment…', 'why'));
    const { running, at_ms, found, notes, in_use, can_look } = state, none = !can_look.sticks && !can_look.others;
    const out = [row('Look for radios', none ? 'There is no program to look with here. Install rtl-sdr for RTL-SDR sticks and SoapySDR\'s tools for the others.' : can_look.others ? 'It takes a few seconds. If another program on this computer uses a radio, looking can interrupt it for a moment.' : 'Finds only RTL-SDR sticks. For other kinds, install SoapySDR\'s tools.',
      act(running ? 'Looking…' : at_ms ? 'Look again' : 'Look for radios', () => look(), running || none))];
    if (in_use.length && !none) {
      const names = in_use.map((r) => r.name).join(' and '), yes = `Yes, interrupt ${in_use.length > 1 ? 'them' : 'it'} for a moment`;
      const sure = act('Look for these too', () => { if (sure.textContent === yes) look(in_use.map((r) => r.id)); else sure.textContent = yes; }, running);
      sure.onblur = () => { sure.textContent = 'Look for these too'; };
      out.push(row(`Not while ${names} ${in_use.length > 1 ? 'are' : 'is'} on`, 'Radios of the same kind are left out, because looking for them may stop the sound for everyone who listens.', sure));
    }
    for (const n of notes) out.push(text('p', n, 'why'));
    if (at_ms && !running) out.push(text('h4', found.length ? 'Found' : 'No radio was found'));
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
  ask('GET', '/api/radios/find').then((now) => { if (now) { state = now; draw(); follow(); } });
  return [text('h3', 'Find radios'), text('p', 'Radios that are plugged into this computer. One you add is switched off and has a few bands to begin with.', 'why'), box];
}
