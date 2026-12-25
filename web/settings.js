// Radios and bands, for the owner. Changes gather in a draft; Save sends all of them at once
// and the radio follows without a restart.
import { $, clamp, el, mhz, narrow, text, toast } from './util.js';
import { levelBar, paintLevel } from './levels.js';
import { forgetDay } from './day.js';
import { openGallery } from './gallery.js';
import { linksPart } from './link-out.js';
import { listenersPage } from './listeners.js';
import { KINDS, RATES, finderPage, kindWhy, newBand, runsRows } from './radio-finder.js';
import { capital, heardOn, howToAdd, isMissing, joined, overviewPage } from './overview.js';
import { peoplePage } from './people.js';
import { isHelper, station as here } from './state.js';
import { themesPage } from './theme-settings.js';
import { alike, together } from './together.js';

const MODES = ['usb', 'lsb', 'cw', 'am', 'sam', 'fm', 'wfm'];
const DECODERS = {
  ft8: 'FT8', ft4: 'FT4', wspr: 'WSPR', jt65: 'JT65', jt9: 'JT9', fst4: 'FST4', fst4w: 'FST4W', q65: 'Q65', msk144: 'MSK144', cwskim: 'all Morse', rttyskim: 'all RTTY',
  sstv: 'pictures (SSTV)', fax: 'weather charts', alerts: 'storm alerts', js8: 'JS8', navtex: 'NAVTEX', sitorb: 'SITOR-B', dsc: 'DSC', meshtastic: 'Meshtastic', meshcore: 'MeshCore', loraaprs: 'LoRa APRS', meshcom: 'MeshCom', fanet: 'FANET', ais: 'ships', meteor: 'Meteor satellites', elektro: 'Elektro satellites', hfdl: 'HFDL', acars: 'ACARS', vdl2: 'VDL2', adsb: 'ADS-B', uat: 'UAT', aprs: 'APRS', packet: 'packet', ism: 'sensors',
};
const box = $('set');
let station = null; // saved with every change, unlike the rest
let server = null, draft = null, where = { radio: 0, band: null }, before = null;
let clash = null; // what was changed here and elsewhere, while the owner is asked which counts
let explained = null; // the decoder whose missing program is explained

const copy = (o) => JSON.parse(JSON.stringify(o));
/** How a radio that is on is doing, if it runs already. */
const runs = (r) => r.on ? server.running.find((q) => q.id === r.id) : undefined;
const changed = () => JSON.stringify(draft) !== JSON.stringify(server.radios);
const big = (hz) => hz >= 1e6 ? `${+(hz / 1e6).toFixed(3)} million` : `${Math.round(hz / 1000)} thousand`;
const near = (hz) => String(+(hz / 1e6).toFixed(5));
/** How far to each side of its center a radio hears well; the server uses the same. */
const reach = (rate) => rate * (rate <= 500_000 ? .49 : .4);

async function ask(method, path, body) {
  try {
    const reply = await fetch(path, { method, headers: { 'Content-Type': 'application/json' }, body });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'That did not work. Try again.');
    return { failed: reply.status };
  } catch { toast('The server can\'t be reached. Nothing was changed.'); return { failed: 0 }; }
}

/** On the overview, or on the page of the radio that is on. */
export async function openSettings(radio) {
  // A helper has nothing to set, and only sees who is listening.
  if (isHelper()) {
    before ??= document.activeElement;
    take({ radios: { radios: [] }, running: [] });
    where = { people: true };
    return show();
  }
  const [reply, mine] = await Promise.all([ask('GET', '/api/radios'), ask('GET', '/api/station')]);
  if (reply.failed != null || mine.failed != null) return;
  station = mine;
  before ??= document.activeElement;
  take(reply);
  explained = null;
  const on = draft.radios.filter((r) => r.on), ours = on.find((r) => runs(r)?.band === here.band?.id) ?? on[0];
  where = radio === true ? { radio: draft.radios.indexOf(ours), band: null } : { overview: true };
  show();
}
function show() {
  box.hidden = false;
  cover(true);
  draw();
  box.querySelector('[aria-current]')?.focus();
}
/** Behind the settings nothing can be reached. */
function cover(on) { for (const s of ['.bar', '#desk', '#time']) document.querySelector(s).inert = on; }
function take(reply) { server = reply; draft = copy(reply.radios); clash = null; }
function close() {
  if (changed()) return toast('Save your changes or discard them first.');
  box.hidden = true;
  cover(false);
  box.replaceChildren();
  before?.focus();
  before = null;
}
box.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); close(); } });

async function save(radios, words) {
  // Undo sends what was there before, and leaves in the draft what was changed since.
  const old = server.radios, mine = copy(radios), sent = radios === draft ? mine : copy(old), reply = await ask('PUT', '/api/radios', JSON.stringify({ revision: server.revision, radios }));
  if (reply.failed === 409) return bringTogether(mine, sent);
  if (reply.failed != null) return;
  saved(reply, sent);
  toast(words, words === 'Saved.' ? () => save(old, 'Back as it was.') : undefined);
}
/** What was changed since `sent` was the draft stays, still to be saved. */
function saved(reply, sent) {
  const later = alike(draft, sent) ? copy(reply.radios) : { ...copy(reply.radios), radios: together(sent.radios, draft.radios, reply.radios.radios, () => 'mine').radios };
  keepPlace(() => { server = reply; draft = later; clash = null; });
  draw();
}
/** Another device saved something meanwhile. `mine` goes on top of that, and the owner is asked where both
 *  changed the same. Until all of it is saved the draft stays as it is, so nothing is lost on the way. */
async function bringTogether(mine, sent, choices = new Map()) {
  for (let patience = 0; patience < 3; patience++) {
    const newer = await ask('GET', '/api/radios');
    if (newer.failed != null) return;
    const { radios, asks } = together(server.radios.radios, mine.radios, newer.radios.radios, (key) => choices.get(key)), whole = { ...newer.radios, radios };
    if (asks.length) {
      $('toast').style.display = 'none';
      clash = { mine, sent, choices, asks, back: where.clash ? clash.back : where };
      where = { clash: true };
      if (box.hidden) show(); else draw(); // Undo can be pressed after they were closed
      return box.querySelector('main button')?.focus();
    }
    const reply = alike(whole, newer.radios) ? newer : await ask('PUT', '/api/radios', JSON.stringify({ revision: newer.revision, radios: whole }));
    if (reply.failed === 409) continue;
    if (reply.failed != null) {
      // Together they make no sense, and the message says why. Here they are, to be put right.
      if (reply.failed === 422) { keepPlace(() => { server = newer; draft = whole; clash = null; }); draw(); }
      return;
    }
    saved(reply, sent);
    return toast('Saved, together with what you changed elsewhere.');
  }
}
/** Bands may have moved, come or gone, so the page that is open is found again by its ids. */
function keepPlace(change) {
  if (where.clash) where = clash.back;
  const r = draft.radios[where.radio], b = where.band == null ? null : r?.bands[where.band];
  change();
  const radio = r ? draft.radios.findIndex((q) => q.id === r.id) : -1;
  if (radio > -1) {
    const band = b ? draft.radios[radio].bands.findIndex((q) => q.id === b.id) : -1;
    where = { radio, band: band > -1 ? band : where.band };
  }
  settle();
}
/** The place shown may be gone after an import, an undo or a removal. */
function settle() {
  if (where.radio == null) return;
  where.radio = clamp(where.radio, 0, draft.radios.length - 1);
  const { bands } = draft.radios[where.radio];
  if (where.band != null) where.band = bands.length ? clamp(where.band, 0, bands.length - 1) : null;
}

// ---------- the parts of a page ----------
function row(name, why, ...controls) {
  const e = el('div', 'opt'), words = el('div'), hold = el('div', 'ctl');
  words.append(text('b', name), text('small', why));
  for (const c of controls) if (!c.getAttribute('aria-label')) c.setAttribute('aria-label', name);
  hold.append(...controls);
  e.append(words, hold);
  return e;
}
/** A part of a page under its own heading. */
const section = (name, why) => [Object.assign(text('h4', name), { id: `set-${name.split(' ')[0].toLowerCase()}` }), text('p', why, 'why')];
function field(value, set, numeric) {
  const i = el('input');
  i.value = value;
  if (numeric) i.inputMode = 'decimal'; else i.maxLength = 40;
  i.onchange = () => { if (set(numeric ? parseFloat(i.value.replace(',', '.')) : i.value.trim()) === false) i.value = value; else draw(); };
  return i;
}
function pick(options, value, set) {
  const s = el('select');
  s.append(...options.map(([v, name]) => Object.assign(text('option', name), { value: v })));
  s.value = value;
  s.onchange = () => { set(s.value); draw(); };
  return s;
}
function flip(on, set) {
  const b = el('button', 'sw');
  b.setAttribute('role', 'switch');
  b.setAttribute('aria-checked', !!on);
  b.onclick = () => { set(!on); draw(); };
  return b;
}
/** Automatic, or a level. `usual` names what "nothing chosen" means. */
function gain(of, usual) {
  const own = of.gain != null, controls = [pick([['auto', usual], ['own', 'Set by hand']], own ? 'own' : 'auto', (v) => { if (v === 'own') of.gain = 60; else delete of.gain; })];
  if (own) {
    const bar = levelBar('Gain', 'gain'), i = bar.querySelector('input');
    i.value = of.gain;
    i.addEventListener('input', () => { of.gain = +i.value; showFoot(); });
    paintLevel(i);
    controls.push(bar);
  }
  return controls;
}
function act(name, go, off) { const b = text('button', name); b.onclick = go; b.disabled = !!off; return b; }

// ---------- drawing ----------
function draw() {
  const was = [...box.querySelectorAll('button,input,select')], spot = was.indexOf(document.activeElement), scrolled = box.querySelector('main')?.scrollTop, listed = box.querySelector('nav')?.scrollTop;
  const nav = el('nav'), main = el('main');
  nav.append(text('h2', 'Settings'), ...(isHelper() ? [] : [item('Overview', { overview: true }, 'radio'), item('Station', { station: true }, 'radio'), item('People', { accounts: true }, 'radio')]), item('Listeners', { people: true }, 'radio'));
  if (!isHelper()) nav.append(item('Themes', { themes: true }, 'radio'));
  draft.radios.forEach((r, i) => {
    const top = item(r.name, { radio: i, band: null }, 'radio own');
    top.append(text('small', r.on ? 'On' : 'Off'));
    nav.append(top);
    r.bands.forEach((b, k) => {
      const e = item(b.name, { radio: i, band: k });
      if (runs(r)?.band === b.id) e.append(text('small', 'On now'));
      else if (b.owner_only) e.append(text('small', 'Only you'));
      nav.append(e);
    });
    nav.append(act('Add a band', () => addBand(r, i)));
    nav.lastChild.className = 'add';
  });
  if (!isHelper()) nav.append(item('Find radios', { find: true }, 'radio own'));
  const foot = el('div', 'foot');
  nav.append(foot);
  const r = draft.radios[where.radio], b = where.band == null ? null : r?.bands[where.band];
  main.append(...(where.clash ? clashPage() : where.overview ? overviewPage(act, goTo, decoderName) : where.station ? stationPage() : where.accounts ? peoplePage({ row, section, act }) : where.people ? listenersPage(row, act) : where.themes ? themesPage(row, act) : where.find ? finderPage({ row, act }, addRadio) : b ? bandPage(r, b) : radioPage(r)));
  box.replaceChildren(nav, main);
  showFoot();
  // Stay on the control that was used, unless the page is another one now.
  const all = [...box.querySelectorAll('button,input,select')];
  if (spot > -1) (all.length === was.length ? all[spot] : box.querySelector('[aria-current]'))?.focus({ preventScroll: true });
  if (scrolled) main.scrollTop = scrolled;
  // On phones the pages are in one row, which scrolls sideways.
  const here = nav.querySelector('[aria-current]');
  if (narrow.matches && here) nav.scrollLeft = here.offsetLeft - 16;
  else if (listed) nav.scrollTop = listed;
  // The buttons at the bottom cover the end of the list.
  const hidden = here && !narrow.matches ? here.getBoundingClientRect().bottom + 8 - foot.getBoundingClientRect().top : 0;
  if (hidden > 0) nav.scrollTop += hidden;
}
function item(name, to, cls) {
  const e = el('button', cls), here = alike(to, where);
  e.append(text('span', name));
  if (here) e.setAttribute('aria-current', 'page');
  e.onclick = () => { where = to; explained = null; draw(); box.querySelector('main').scrollTop = 0; box.querySelector('[aria-current]').focus({ preventScroll: true }); };
  return e;
}
function showFoot() {
  const foot = box.querySelector('.foot'), dirty = changed();
  if (!foot) return;
  foot.replaceChildren(...(dirty
    ? [act('Discard', () => { keepPlace(() => { draft = copy(server.radios); clash = null; }); draw(); }), act('Save', () => save(draft, 'Saved.'))]
    : [act('Done', close)]));
  foot.lastChild.className = 'go';
}

// ---------- the overview, and where its buttons lead ----------
const decoderName = (id) => DECODERS[id] ?? BALLOONS[id] ?? id;
function goTo(what, need) {
  if (what === 'gallery') { close(); if (box.hidden) openGallery(); return; }
  const radio = Math.max(0, draft.radios.findIndex((r) => r.id === need.radio)), at = draft.radios[radio].bands.findIndex((b) => b.id === need.band);
  where = what === 'report' ? { station: true } : { radio, band: at < 0 ? null : at };
  explained = what === 'program' ? need.decoders.find((id) => draft.radios[radio].bands[at]?.background.some(([d]) => d === id)) : null;
  draw();
  const main = box.querySelector('main'), place = what === 'report' ? '#set-reports' : explained && '[aria-expanded=true]';
  main.scrollTop = 0;
  if (place) main.querySelector(place)?.scrollIntoView({ block: 'center' });
  box.querySelector('[aria-current]').focus({ preventScroll: true });
}

// ---------- changed here and elsewhere ----------
const FIELDS = {
  name: 'The name', kind: 'Its kind', on: '“In use”', gain: 'The gain', antenna: 'The antenna', ppm: 'The frequency correction', block_fm: '“Block FM and AM broadcast”', block_dab: '“Block digital broadcast”',
  rest: 'The plan for when nobody listens', runs: 'Its program', owner_only: '“Only for me”', opens_with: 'What it opens with', recorders: 'What is recorded', place: 'The part to show',
};
const short = (words) => words.length > 36 ? `${words.slice(0, 35)}…` : words;
/** A value in a few words, or nothing if it takes more than that. */
function said(field, v, radio) {
  const id = field.startsWith('background ') && field.slice(11);
  if (id) return !v.length ? 'off' : BALLOONS[id] ? `at ${joined(v.map(([, hz]) => near(hz)))} MHz` : 'on';
  switch (field) {
    case 'name': case 'antenna': return v ? `“${v}”` : 'the usual one';
    case 'kind': return KINDS[v] ?? v;
    case 'gain': return v == null ? 'automatic' : String(v);
    case 'ppm': return String(v ?? 0);
    case 'on': case 'owner_only': case 'block_fm': case 'block_dab': return v ? 'on' : 'off';
    case 'place': return `${near(v.low_hz)} to ${near(v.high_hz)} MHz`;
    case 'opens_with': return v ? `${near(v[0])} MHz ${v[1].toUpperCase()}` : 'the strongest signals';
    case 'recorders': return v?.length ? `${joined(v.map(([hz]) => near(hz)))} MHz` : 'nothing';
    case 'rest': return v?.length ? joined(v.map(([, band]) => radio?.bands.find((b) => b.id === band)?.name ?? 'another band')) : 'none';
  }
  return '';
}
/** One question: the sentence, and the words for what was chosen here and elsewhere. */
function question({ field, radio, band, mine, theirs }) {
  const name = band?.name ?? radio?.name;
  if (field === 'order') return [`${radio ? `The bands of ${radio.name}` : 'The radios'} were put in another order here and on another device.`, 'The order here', 'The other order'];
  if (field === 'gone') return mine ? [`${name} was removed on another device and changed here.`, 'Keep it', 'Remove it'] : [`${name} was changed on another device and removed here.`, 'Remove it', 'Keep it'];
  const [here, there] = [mine, theirs].map((v) => short(said(field, v, radio)));
  if (field === 'whole') return [`${name} was changed here and on another device, and the two don't fit together.`, 'As it is here', 'As it is there'];
  if (!here || !there || here === there) return [`${FIELDS[field] ?? 'Something'} of ${name} was changed here and on another device.`, 'As it is here', 'As it is there'];
  if (field === 'name') return [`${name} is called ${there} on another device and ${here} here.`, here, there];
  const what = field.startsWith('background ') ? `“Always decode ${decoderName(field.slice(11))}”` : FIELDS[field] ?? 'Something';
  return [`${what} of ${name} is ${there} on another device and ${here} here.`, capital(here), capital(there)];
}
function clashPage() {
  const { mine, sent, choices, asks } = clash;
  return [text('h3', 'Which one counts?'), text('p', `${asks.length === 1 ? 'This was' : 'These were'} changed here and on another device. Everything else fits together and is saved with your answer.`, 'why'),
    ...asks.map((one) => {
      const [words, here, there] = question(one), e = el('div', 'need'), both = el('div', 'ctl');
      const answer = (name, which, title) => Object.assign(act(name, () => {
        choices.set(one.key, which);
        clash.asks = asks.filter((o) => o !== one);
        if (clash.asks.length) { draw(); box.querySelector('main button').focus(); } else bringTogether(mine, sent, choices);
      }), { title });
      both.append(answer(there, 'theirs', 'As on the other device'), answer(here, 'mine', 'As on this page'));
      e.append(text('p', words), both);
      return e;
    })];
}

// ---------- who runs it, and what it tells others ----------
const SLOW = 'The first goes out a few minutes after something is heard.', SOON = 'It goes out as soon as something is heard.';
const SITES = {
  pskreporter: ['PSKReporter', 'Shows on a public map which stations you hear in FT8, FT4 and other weak-signal modes, with your call sign and grid square.', SLOW],
  wsprnet: ['WSPRnet', 'Adds the WSPR beacons you hear to the public list, with your call sign and grid square.', SLOW],
  aprs: ['APRS-IS', 'Passes the APRS packets you hear on to the public network behind maps such as aprs.fi: where other amateurs are, what they write, and your call sign as the one who heard it. Packets marked to stay off the internet do.', SOON],
  sondehub: ['SondeHub', 'Puts the weather balloons you hear on the public map at sondehub.org, with your call sign and, if your grid square has six characters, its middle. They have to let a new program in first, so ask them if nothing appears.', SOON],
};
/** What can go to the owner's own broker. Speech can't. */
const TOPICS = {
  ham_contact: ['Contacts of amateurs', 'FT8, WSPR, Morse and others, with call signs'],
  public_service: ['Public services', 'Warnings, alerts, weather balloons and station names'],
  aircraft: ['Aircraft', 'Positions and messages'],
  position_report: ['Positions of amateurs and ships', 'APRS, packet, MeshCom and AIS: often a private person\'s car, home or boat'],
  neighborhood: ['The neighborhood', 'Sensors, meters and mesh chat'],
};
async function setStation(change) {
  const reply = await ask('PUT', '/api/station', JSON.stringify({ ...station.station, ...change }));
  if (reply.failed == null) {
    station = reply;
    toast('Saved.');
    // Whoever comes next sees it, and so does this page.
    if ('name' in change || 'about' in change) {
      document.title = here.name = reply.station.name || reply.usual_name;
      document.querySelector('meta[name=description]').content = reply.station.about || reply.usual_about;
    }
    // Where decoders listen and when the sun rises depend on these.
    if ('grid' in change || 'region' in change) {
      const now = await ask('GET', '/api/radios');
      if (now.failed == null) { server.dials = now.dials; server.sun = now.sun; }
    }
  }
  draw();
}
/** Passwords only go in; the page learns whether there is one. */
async function setSecret(key, value) {
  const reply = await ask('PUT', '/api/station/secrets', JSON.stringify({ [key]: value }));
  if (reply.failed == null) { station = reply; toast('Saved.'); }
  draw();
}
function secret(name, why, key, none) {
  const i = el('input'), set = station.secrets?.[key];
  Object.assign(i, { type: 'password', autocomplete: 'new-password', maxLength: 128, placeholder: set ? 'Set, and not shown' : none });
  i.onchange = () => i.value && setSecret(key, i.value);
  return row(name, why, i, ...(set ? [act('Forget it', () => setSecret(key, ''))] : []));
}
/** How reporting to a site is going, in a few words. */
function going({ sent, last_ms, trouble } = {}, on, first = SOON) {
  if (!station.on_air) return 'Not while a recording is playing.';
  if (!on) return '';
  if (trouble) return `Trouble: ${trouble}.`;
  return sent ? `${sent} sent since the server started, the last at ${new Date(last_ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}.` : `Nothing sent yet. ${first}`;
}
const REGIONS = { americas: 'The Americas', europe_africa: 'Europe, Africa, north of Asia', asia_oceania: 'Rest of Asia, Oceania' };
function region(s) {
  const e = pick([['', 'By the grid square'], ...Object.entries(REGIONS)], s.region ?? '', () => {});
  e.onchange = () => setStation({ region: e.value || null });
  return e;
}
/** What visitors see first, as it is typed. */
function frontDoor(s) {
  const door = el('div', 'door'), name = el('input'), about = el('input'), title = el('b'), words = el('p');
  Object.assign(name, { value: s.name ?? '', maxLength: 40, placeholder: station.usual_name });
  Object.assign(about, { value: s.about ?? '', maxLength: 140, placeholder: station.usual_about });
  const show = () => { title.textContent = name.value.trim() || station.usual_name; words.textContent = about.value.trim() || station.usual_about; };
  name.oninput = about.oninput = show;
  name.onchange = () => setStation({ name: name.value });
  about.onchange = () => setStation({ about: about.value });
  show();
  door.append(title, words);
  door.setAttribute('aria-label', 'What visitors see first');
  door.setAttribute('role', 'group');
  return [row('Name', 'What visitors see first, and in the title of the page', name), row('A sentence for visitors', 'Below the name', about), door];
}
function stationPage() {
  const s = station.station, mark = (value, key, most) => { const i = el('input'); Object.assign(i, { value, maxLength: most, autocapitalize: 'characters', spellcheck: false }); i.onchange = () => setStation({ [key]: i.value }); return i; };
  return [text('h3', 'Station'), text('p', 'Changes here are saved at once.', 'why'), ...frontDoor(s),
    row('Call sign', 'Yours, as the holder of the license', mark(s.call, 'call', 12)),
    row('Grid square', 'Where the antenna is, such as FN42. Four characters mean an area of about 70 by 100 miles; six narrow it to 3 by 4.', mark(s.grid, 'grid', 6)),
    row('Part of the world', `Decides what the parts of bands are called and where digital modes are looked for. New bands use it; those you have stay as they are.${s.region ? '' : ` Now: ${REGIONS[station.region_guess] ?? REGIONS.americas}.`}`, region(s)),
    row('Anyone can change the band', 'At once and for everybody. When this is off, visitors ask and the other listeners vote. Bands that are “Only for me” stay yours either way.', flip(s.open_bands, () => setStation({ open_bands: !s.open_bands }))),
    row('Captions of amateurs for everyone', 'What is said on the amateur bands and CB, as it is said. Visitors can never search it later, and business, police and other talk stays with you.', flip(!s.keep_captions, () => setStation({ keep_captions: !s.keep_captions }))),
    row('Remember who was heard', 'On World and in Activity, everyone sees who was heard in the last 24 hours. What is kept is the call sign, the time, the band and frequency, how strong it was and the place it gave, from FT8, WSPR and the like. Never what was said or written, and nothing of any other kind.',
      pick([['', 'For a day'], ['1', 'Not at all']], s.forget_heard ? '1' : '', (v) => { setStation({ forget_heard: !!v }).then(() => { if (v) forgetDay(); }); }), forgetHeard()),
    ...section('Reports to others', 'Each is off until you switch it on. Only what bands with “Always decode” hear live is told, and never what people say.'),
    ...Object.entries(SITES).flatMap(([id, [name, why, first]]) => {
      const one = row(`Report to ${name}`, `${why} ${going(station[id], s[id], first)}`, flip(s[id], () => setStation({ [id]: !s[id] })));
      return id === 'aprs' && s.aprs ? [one, secret('APRS passcode', 'Leave it empty to use the one that belongs to your call sign.', 'aprs_passcode', 'Automatic')] : [one];
    }),
    ...section('Home automation', 'What is decoded can go to a broker of your own, by MQTT, and to nobody else.'), ...brokerRows(s),
    ...linksPart(row, section, act)];
}
function forgetHeard() {
  const b = act('Forget it now', async () => {
    const reply = await ask('POST', '/api/heard', '{"do":"forget"}');
    if (reply.failed == null) { forgetDay(); toast('Forgotten.'); }
  });
  b.setAttribute('aria-label', 'Forget who was heard now');
  return b;
}
function brokerRows(s) {
  const word = (key, most, hint = '') => { const i = el('input'); Object.assign(i, { value: s[key] ?? '', maxLength: most, placeholder: hint, autocapitalize: 'off', spellcheck: false }); i.onchange = () => setStation({ [key]: i.value }); return i; };
  const port = field(s.mqtt_port || 1883, (v) => { if (!(Number.isInteger(v) && v > 0 && v < 65536)) return false; setStation({ mqtt_port: v }); }, true);
  const topics = s.mqtt_topics ?? [], out = [
    row('Your own MQTT broker', 'Its address, such as 192.168.1.5', word('mqtt_host', 253, 'None')),
    row('Send to your MQTT broker', `Only the kinds you allow, as they are decoded. It is not encrypted, so keep it on your own network. What people say is never sent. ${going(station.mqtt, s.mqtt)}`, flip(s.mqtt, () => setStation({ mqtt: !s.mqtt })))];
  if (!s.mqtt) return out;
  out.push(row('Port', 'Usually 1883', port), row('User name', 'Leave it empty if the broker asks for none', word('mqtt_user', 128)),
    secret('Password', 'Kept on the server and never shown again', 'mqtt_password', 'None'),
    row('Names begin with', 'Messages are then called, for example, cqusdr/ham_contact/ft8', word('mqtt_prefix', 64)));
  for (const [id, [name, why]] of Object.entries(TOPICS)) {
    const on = topics.includes(id);
    out.push(row(`Send: ${name}`, why, flip(on, () => setStation({ mqtt_topics: on ? topics.filter((t) => t !== id) : [...topics, id] }))));
  }
  return out;
}

function radioPage(r) {
  const run = runs(r), now = r.bands.find((b) => b.id === run?.band), others = draft.radios.some((o) => o.on && o !== r);
  const state = !r.on ? 'Switched off. Its bands are kept.' : !run ? 'It starts when you save, or in a moment.' : run.trouble ? `Trouble: ${run.trouble}.` : now ? `Receiving ${now.name}.` : 'Receiving.';
  const file = el('input');
  Object.assign(file, { type: 'file', accept: '.json,application/json', hidden: true });
  file.onchange = () => file.files[0] && bringIn(file.files[0]);
  const out = [text('h3', r.name), text('p', state, 'why'),
    row('Name', 'Only you see this', field(r.name, (v) => v ? void (r.name = v) : false)),
    row('Kind', kindWhy(r.kind), pick(Object.entries(KINDS), r.kind, (v) => { r.kind = v; })),
    row('In use', r.on && !others ? 'One radio is always on' : 'Several can be on at once, each on a band of its own. They share the memory for going back in time.', flip(r.on, (v) => { if (v || others) r.on = v; else toast('Switch another radio on first.'); })),
    row('Gain', 'Automatic backs off by itself when a strong station overloads the radio.', ...gain(r, 'Automatic')),
    row('Antenna', 'The input\'s name, as the driver calls it. Leave empty for the usual one.', field(r.antenna ?? '', (v) => { if (v) r.antenna = v; else delete r.antenna; }))];
  if (r.kind === 'sdrplay') {
    out.push(row('Block FM and AM broadcast', 'Keeps strong local stations out. It is off by itself on bands where you listen to them.', flip(r.block_fm, (v) => { r.block_fm = v; })),
      row('Block digital broadcast', 'A filter for 155 to 235 MHz, off by itself on bands inside it', flip(r.block_dab, (v) => { r.block_dab = v; })));
  }
  out.push(row('Frequency correction', 'In parts per million. 0 if stations are where they should be.', field(r.ppm, (v) => Number.isFinite(v) ? void (r.ppm = v) : false, true)),
    ...resting(r),
    row('Bring in bands from OpenWebRX', 'Choose its settings.json. You see what it adds before you save.', act('Choose a file', () => file.click()), file),
    ...runsRows(r, server, { row, section, pick, field, act }));
  if (!r.on) out.push(doing(act('Remove this radio', () => { draft.radios.splice(where.radio, 1); where = { radio: 0, band: null }; draw(); })));
  return out;
}
/** Times are kept in UTC and shown in the owner's own. */
const local = (minute) => { const m = (minute - new Date().getTimezoneOffset() + 1440) % 1440; return `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`; };
const CLOCKS = { clock: 'At', rise: 'Sunrise', set: 'Sunset' };
/** Today's minute of a band that begins with the sun, in UTC. */
function today({ sun, offset = 0 }) {
  const { sun: now } = server;
  return now?.day === 'usual' ? (now[sun] + offset + 1440) % 1440 : null;
}
function sunWhy(when) {
  if (!server.sun) return 'Needs your grid square, on the Station page';
  if (server.sun.day === 'always_light') return when.sun === 'rise' ? 'The sun doesn\'t set today, so it is day all the time' : 'Not today: the sun doesn\'t set';
  if (server.sun.day === 'always_dark') return when.sun === 'set' ? 'The sun doesn\'t rise today, so it is night all the time' : 'Not today: the sun doesn\'t rise';
  const { offset = 0 } = when;
  return `Today at ${local(today(when))}. ${offset ? `${Math.abs(offset)} minutes ${offset < 0 ? 'before' : 'after'} the sun ${when.sun === 'rise' ? 'rises' : 'sets'}` : 'Minutes after it, or with a minus before it'}.`;
}
function resting(r) {
  const rest = (r.rest ?? []).filter(([, id]) => r.bands.some((b) => b.id === id));
  // A band that was removed can't stay in the plan.
  if (rest.length !== (r.rest ?? []).length) r.rest = rest;
  const byClock = ([w]) => typeof w === 'number' ? w : 1440 + (w.sun === 'set') * 1440 + (w.offset ?? 0);
  const same = (a, b) => typeof a === 'number' ? a === b : a.sun === b.sun && (a.offset ?? 0) === (b.offset ?? 0);
  const keep = (list) => { list.sort((a, b) => byClock(a) - byClock(b)); r.rest = list; };
  /** Another time for this one, unless a band begins then already. */
  const move = (one, to, list) => { if (list.some((o) => o !== one && same(o[0], to))) toast('Another band begins at that time.'); else { one[0] = to; keep(list); } };
  const out = [row('When nobody listens', rest.length ? 'After five minutes alone, the radio goes to the band for that time of day. These are your local times; check them when the clocks change.' : 'It stays on the last band. Or give it a plan, such as 20 m by day and 80 m at night.',
    act('Add a time', () => { let at = 720; while (rest.some(([m]) => m === at)) at = (at + 60) % 1440; keep([...rest, [at, r.bands[0].id]]); draw(); }, !r.bands.length || rest.length >= 24))];
  rest.forEach((one, i) => {
    const time = el('input'), gone = act('×', () => { keep(rest.filter((_, k) => k !== i)); draw(); });
    const fixed = typeof one[0] === 'number', clock = pick(Object.entries(CLOCKS), fixed ? 'clock' : one[0].sun, (v) => {
      let at = v === 'clock' ? today(one[0]) ?? 720 : { sun: v, offset: fixed ? 0 : one[0].offset ?? 0 };
      while (rest.some((o) => o !== one && same(o[0], at))) at = v === 'clock' ? (at + 60) % 1440 : { ...at, offset: at.offset + 30 };
      move(one, at, rest);
    });
    if (fixed) Object.assign(time, { type: 'time', value: local(one[0]), required: true }); else Object.assign(time, { type: 'number', value: one[0].offset ?? 0, min: -360, max: 360, step: 5 });
    clock.setAttribute('aria-label', 'Begins with');
    time.setAttribute('aria-label', fixed ? 'From' : `Minutes after ${CLOCKS[one[0].sun].toLowerCase()}`);
    gone.setAttribute('aria-label', 'Remove this time');
    time.onchange = () => {
      if (!fixed) {
        const offset = Math.round(+time.value);
        if (Math.abs(offset) <= 360) move(one, { sun: one[0].sun, offset }, rest); else toast('Up to 360 minutes before or after.');
        return draw();
      }
      const [h, m] = time.value.split(':').map(Number), minute = (h * 60 + m + new Date().getTimezoneOffset() + 1440) % 1440;
      if (Number.isFinite(minute)) move(one, minute, rest);
      draw();
    };
    const band = pick(r.bands.map((b) => [b.id, b.name]), one[1], (v) => { one[1] = v; });
    clock.className = time.className = 'half';
    band.className = 'most';
    band.setAttribute('aria-label', 'Go to');
    out.push(row('From', !fixed ? sunWhy(one[0]) : i ? '' : 'Your local time', clock, time, band, gone));
  });
  return out;
}
async function bringIn(file) {
  const reply = await ask('POST', '/api/radios/import', await file.text());
  if (reply.failed != null) return;
  if (changed()) return toast('Save or discard your other changes first, then choose the file again.');
  draft = reply.radios;
  settle();
  draw();
  const note = el('div', 'keep');
  note.append(text('b', changed() ? 'Ready to save' : 'Nothing new in that file'), ...reply.notes.map((n) => text('p', n)));
  box.querySelector('main').prepend(note);
}
function doing(...buttons) { const e = el('div', 'do'); e.append(...buttons); return e; }

function bandPage(r, b) {
  // Radios that are on share the memory by the highest sample rate of each.
  const { rate } = b, most = (o) => Math.max(...o.bands.map((q) => q.rate), 1), all = draft.radios.filter((o) => o.on || o === r).reduce((sum, o) => sum + most(o), 0), minutes = server.history_bytes * most(r) / all / (rate * 4) / 60, side = reach(rate), dials = server.dials.filter(([, hz]) => hz >= b.low_hz && hz + 3000 <= b.high_hz);
  const list = r.bands, at = list.indexOf(b), swap = (to) => { list.splice(at, 1); list.splice(to, 0, b); where.band = to; draw(); };
  const edges = (lo, hi) => {
    if (!(lo > 0 && hi > lo)) { toast('It has to begin below where it ends.'); return false; }
    if (lo < b.center_hz - rate / 2 || hi > b.center_hz + rate / 2) {
      const enough = RATES[r.kind].find((q) => 2 * reach(q) >= hi - lo);
      if (!enough) { toast(`This radio hears ${big(2 * reach(RATES[r.kind].at(-1)))} hertz at once at most.`); return false; }
      b.rate = enough;
      b.center_hz = Math.round((lo + hi) / 2000) * 1000;
    }
    refit(lo, hi);
  };
  const refit = (lo, hi) => {
    const inside = (hz) => hz >= lo && hz <= hi;
    if (lo !== b.low_hz || hi !== b.high_hz) b.segments = []; // the server names them again
    b.low_hz = lo; b.high_hz = hi;
    b.background = b.background.filter(([, hz]) => inside(hz));
    b.recorders = (b.recorders ?? []).filter(([hz]) => inside(hz));
    if (b.opens_with && !inside(b.opens_with[0])) delete b.opens_with;
  };
  /** After a new center or sample rate, show everything the radio hears there. */
  const everything = () => refit(Math.max(1000, Math.ceil((b.center_hz - reach(b.rate)) / 1000) * 1000), Math.floor((b.center_hz + reach(b.rate)) / 1000) * 1000);
  const rates = [...new Set([...RATES[r.kind], rate])].sort((a, c) => a - c).map((q) => [q, big(q)]);
  const from = field(near(b.low_hz), (v) => edges(Math.round(v * 1e6), b.high_hz), true), to = field(near(b.high_hz), (v) => edges(b.low_hz, Math.round(v * 1e6)), true);
  from.setAttribute('aria-label', 'Begins at, in MHz');
  to.setAttribute('aria-label', 'Ends at, in MHz');
  from.className = to.className = 'half';
  const opens = [pick([['auto', 'The strongest signals'], ['own', 'A frequency']], b.opens_with ? 'own' : 'auto', (v) => { if (v === 'own') b.opens_with = [Math.round((b.low_hz + b.high_hz) / 2000) * 1000, b.high_hz < 10e6 ? 'lsb' : b.low_hz < 30e6 ? 'usb' : 'fm']; else delete b.opens_with; })];
  if (b.opens_with) {
    const f = field(mhz(b.opens_with[0] / 1000), (v) => { const hz = Math.round(v * 1e6); if (hz >= b.low_hz && hz <= b.high_hz) b.opens_with[0] = hz; else { toast(`This band goes from ${near(b.low_hz)} to ${near(b.high_hz)} MHz.`); return false; } }, true);
    const m = pick(MODES.map((q) => [q, q.toUpperCase()]), b.opens_with[1], (v) => { b.opens_with[1] = v; });
    f.setAttribute('aria-label', 'Opens at, in MHz');
    m.setAttribute('aria-label', 'Opens in this mode');
    f.className = m.className = 'half';
    opens.push(f, m);
  }
  const out = [text('h3', b.name), text('p', `${near(b.low_hz)} to ${near(b.high_hz)} MHz on ${r.name}.${runs(r)?.band === b.id ? ' The radio is here now.' : ''}`, 'why'),
    row('Name', 'On the button everyone sees', field(b.name, (v) => v ? void (b.name = v) : false)),
    row('From and to', 'The part to show, in MHz', from, to),
    row('Sample rate', `Hears ${near(b.center_hz - side)} to ${near(b.center_hz + side)} MHz. The time machine reaches back ${minutes < 1.5 ? `${Math.round(minutes * 60)} seconds` : `about ${Math.round(minutes)} minutes`}; twice the rate, half the time.`, pick(rates, rate, (v) => { b.rate = +v; everything(); })),
    row('Center', 'In MHz. Move it if something in the middle disturbs you.', field(near(b.center_hz), (v) => { if (!(v > 0)) return false; b.center_hz = Math.round(v * 1e6); everything(); }, true)),
    row('Opens with', 'What someone hears who has never been here', ...opens),
    row('Gain', 'Only if this band needs something else', ...gain(b, 'The same as the radio')),
    row('Only for me', 'Visitors don\'t see the button. While the radio is here they can still listen.', flip(b.owner_only, (v) => { b.owner_only = v; }))];
  const always = Object.keys(DECODERS).filter((id) => dials.some(([d]) => d === id));
  const flipped = (name, on, set) => { const b = flip(on, set); b.setAttribute('aria-label', `Always decode ${name}`); return b; }, can = always.filter((id) => !isMissing(id));
  if (always.length) out.push(...section('Always decode', 'Even while nobody listens. What is heard shows in Activity, on the World map and in Search; pictures and charts are kept in the gallery.'));
  if (can.length > 1) {
    const all = dials.filter(([d]) => can.includes(d)), has = ([d, hz]) => b.background.some(([e, f]) => e === d && f === hz);
    // The server takes at most this many for one band.
    const own = b.background.filter(([d]) => BALLOONS[d]), most = all.slice(0, 24 - own.length);
    out.push(row('Everything', 'Every digital mode that is usual on this band', flipped('everything', most.every(has), (v) => { b.background = v ? [...own, ...most] : own; })));
  }
  for (const id of always) {
    const mine = dials.filter(([d]) => d === id), on = b.background.some(([d]) => d === id), name = DECODERS[id];
    const line = row(capital(name), `At ${mine.map(([, hz]) => near(hz)).join(', ')} MHz`, flipped(name, on, (v) => { b.background = b.background.filter(([d]) => d !== id); if (v) b.background.push(...mine); }));
    if (isMissing(id)) noProgram(line, id, on); else if (on) soFar(line, b, id);
    out.push(line);
  }
  if (b.low_hz < 406e6 && b.high_hz > 400e6 || b.low_hz < 1700e6 && b.high_hz > 1660e6) out.push(...balloons(b));
  out.push(...recorders(b), doing(act('Move up', () => swap(at - 1), at === 0), act('Move down', () => swap(at + 1), at === list.length - 1),
    act('Remove this band', () => { list.splice(at, 1); settle(); draw(); }, r.on && list.length === 1)));
  return out;
}

/** What a decoder that runs all the time has heard on this band. One that isn't saved yet hasn't begun. */
function soFar(line, b, id) {
  const e = line.querySelector('small'), saved = server.radios.radios.flatMap((r) => r.bands).find((o) => o.id === b.id);
  if (saved?.background.some(([d]) => d === id)) heardOn(e, `${e.textContent}.`, b.id, id);
}
/** It can't run here. A switch that is on can still be switched off. */
function noProgram(line, id, on) {
  const open = explained === id, how = act('How to add it', () => { explained = open ? null : id; draw(); }), sw = line.querySelector('.sw');
  line.querySelector('small').textContent = 'Its program isn\'t on this computer';
  how.className = 'how';
  how.setAttribute('aria-expanded', open);
  if (sw) { sw.dataset.missing = ''; sw.disabled = !on; }
  line.firstChild.append(how, ...(open ? [howToAdd(id, capital(decoderName(id)))] : []));
}

const RECORDS = ['usb', 'lsb', 'am', 'sam', 'fm'], MOST_RECORDERS = 8;
function recorders(b) {
  const all = b.recorders ?? [], keep = (list) => { b.recorders = list; };
  const out = section('Record what is said', 'Each transmission of more than two seconds goes to the gallery. Only you can hear them, and the oldest go when it is full. Check whether the law where you live lets you keep what others say.');
  all.forEach((one, i) => {
    const f = field(mhz(one[0] / 1000), (v) => { const hz = Math.round(v * 1e6); if (hz >= b.low_hz && hz <= b.high_hz) one[0] = hz; else { toast(`This band goes from ${near(b.low_hz)} to ${near(b.high_hz)} MHz.`); return false; } }, true);
    const m = pick(RECORDS.map((q) => [q, q.toUpperCase()]), one[1], (v) => { one[1] = v; }), gone = act('×', () => { keep(all.filter((_, k) => k !== i)); draw(); });
    f.setAttribute('aria-label', 'Record at, in MHz');
    m.setAttribute('aria-label', 'Record in this mode');
    gone.setAttribute('aria-label', 'Remove this recorder');
    f.className = m.className = 'third';
    out.push(row('Record at', 'In MHz', f, m, gone));
  });
  out.push(row(all.length ? 'Another frequency' : 'A frequency to record', `Up to ${MOST_RECORDERS} on each band`,
    act('Add a recorder', () => { keep([...all, [Math.round((b.low_hz + b.high_hz) / 2000) * 1000, b.high_hz < 10e6 ? 'lsb' : b.low_hz < 30e6 ? 'usb' : 'fm']]); draw(); }, all.length >= MOST_RECORDERS)));
  return out;
}

/** A radio that was found, with ids nothing else in the draft has. */
function addRadio(found) {
  const taken = new Set(draft.radios.flatMap((q) => [q.id, ...q.bands.map((b) => b.id)])), radio = copy(found);
  for (const one of [radio, ...radio.bands]) {
    let id = one.id;
    for (let n = 2; taken.has(id); n++) id = `${one.id}-${n}`;
    one.id = id;
    taken.add(id);
  }
  draft.radios.push(radio);
  where = { radio: draft.radios.length - 1, band: null };
  draw();
  toast(`${radio.name} is added. Save to keep it.`);
}

/** Every launch site has its own frequency, so the owner has to say which. */
const BALLOONS = { rs41: 'RS41', dfm: 'DFM', m10: 'M10', m20: 'M20', mts01: 'MTS01' };
function balloons(b) {
  const mine = b.background.filter(([d]) => BALLOONS[d]);
  const out = section('Always listen for weather balloons', 'On the frequency your nearest launch site uses. They fly for about two hours, mostly around noon and midnight UTC.');
  for (const one of mine) {
    const kind = pick(Object.entries(BALLOONS), one[0], (v) => { one[0] = v; }), gone = act('×', () => { b.background = b.background.filter((o) => o !== one); draw(); });
    const at = field(near(one[1]), (v) => { const hz = Math.round(v * 1e6); if (!(hz >= b.low_hz && hz <= b.high_hz)) { toast(`This band goes from ${near(b.low_hz)} to ${near(b.high_hz)} MHz.`); return false; } one[1] = hz; }, true);
    kind.className = at.className = 'third';
    kind.setAttribute('aria-label', 'Kind of balloon');
    at.setAttribute('aria-label', 'Frequency in MHz');
    gone.setAttribute('aria-label', 'Remove this balloon');
    const line = row('Balloon', 'Kind, and frequency in MHz', kind, at, gone);
    if (isMissing(one[0])) noProgram(line, one[0], true); else soFar(line, b, one[0]);
    out.push(line);
  }
  out.push(row(mine.length ? 'Another balloon' : 'A balloon to listen for', 'Any kind, on any frequency of this band',
    act('Add a balloon', () => { b.background.push(['rs41', Math.round((b.low_hz + b.high_hz) / 2e4) * 1e4]); draw(); }, b.background.length >= 24)));
  return out;
}

function addBand(r, index) {
  const taken = new Set(draft.radios.flatMap((q) => q.bands.map((b) => b.id))), [center, rate] = newBand(r.kind);
  let n = 1;
  while (taken.has(`new-${n}`)) n++;
  r.bands.push({ id: `new-${n}`, name: 'New band', low_hz: Math.ceil((center - reach(rate)) / 1000) * 1000, high_hz: Math.floor((center + reach(rate)) / 1000) * 1000, center_hz: center, rate, owner_only: false, segments: [], background: [] });
  where = { radio: index, band: r.bands.length - 1 };
  draw();
  const name = box.querySelector('main input');
  name.focus();
  name.select();
}
