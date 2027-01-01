// Whom the station tells what it hears, which other programs may use it, and how it is reached from outside.
import { allPlaces } from './elsewhere.js';
import { linkRows } from './link-out.js';
import { overview } from './overview.js';
import { options, optionsReply, port, setOption, setSecret, setStation, stationNow, stationReply } from './station-store.js';
import { act, draftField, field, flip, labeled, lead, note, openPage, part, pick, row, way } from './settings-kit.js';
import { station } from './state.js';
import { keysOf, text, toast } from './util.js';
import type { Choice } from './link-out.js';
import type { NewSecrets, ReportProgress, Topic } from './protocol-types.js';

const SLOW = 'The first goes out a few minutes after something is heard.', SOON = 'It goes out as soon as something is heard.';
/** What each is called, and what goes public there. */
const SITES: Record<'pskreporter' | 'wsprnet' | 'aprs' | 'sondehub' | 'hamdv', [name: string, why: string, first: string]> = {
  pskreporter: ['PSKReporter', 'A public map of who hears whom in FT8 and its relatives, with your call sign and grid square', SLOW],
  wsprnet: ['WSPRnet', 'The public list of WSPR beacons, with your call sign and grid square', SLOW],
  aprs: ['APRS-IS', 'The public network behind aprs.fi: positions and messages, with your call sign', SOON],
  sondehub: ['SondeHub', 'The public map of weather balloons, with your call sign and grid square. They have to let this station in first.', SOON],
  hamdv: ['HamDV map', 'The public map at hamdv.rfcake.com of who is on NORA and Mondrian: your call sign, grid square and frequency, and whom you hear. Only while you listen to one of them yourself, not what visitors do.', 'You are on the map as soon as you listen to NORA or Mondrian yourself.'],
};
/** What can go to the owner's own broker. Speech can't. */
const TOPICS: Record<Exclude<Topic, `${string}_speech` | 'pager'>, [name: string, why: string]> = {
  ham_contact: ['Contacts of amateurs', 'FT8, WSPR, Morse and others, with call signs'],
  public_service: ['Public services', 'Warnings, alerts, weather balloons and station names'],
  aircraft: ['Aircraft', 'Positions and messages'],
  position_report: ['Positions of amateurs and ships', 'APRS, packet, MeshCom and AIS: often a private person\'s car, home or boat'],
  neighborhood: ['The neighborhood', 'Sensors, meters and mesh chat'],
};
/** How reporting to a site is going, in a few words. */
function going({ sent, last_ms, trouble }: Partial<ReportProgress> = {}, first = SOON): string {
  if (!stationReply()?.on_air) return 'Not while a recording is playing.';
  if (trouble) return `Trouble: ${trouble}.`;
  return sent ? `${sent.toLocaleString()} sent, the last at ${new Date(last_ms ?? 0).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}` : `Nothing sent yet. ${first}`;
}
function secret(name: string, why: string, key: keyof NewSecrets, none: string): HTMLElement {
  const set = stationReply()?.secrets?.[key];
  return row(name, why, field('', (v) => { if (key === 'aprs_passcode' && !/^\d{0,5}$/.test(v)) toast('A passcode is a number of up to five digits.'); else if (v) setSecret(key, v, name); return false; }, { type: 'password', autocomplete: 'new-password', maxLength: 128, placeholder: set ? 'Set, and not shown' : none }),
    ...(set ? [labeled(act('Forget it', () => setSecret(key, '', name)), `Forget it: ${name}`)] : []));
}

export function linksPage(): HTMLElement[] {
  const s = stationNow(), all = stationReply(), { links, trusted_proxies, origins } = options();
  if (!all) return [text('p', 'One moment…', 'why')];
  const out = part('Tell others what you hear', 'What “Always decode” hears, and for the HamDV map what you hear yourself. Never what people say.');
  for (const id of keysOf(SITES)) {
    const [name, why, first] = SITES[id];
    out.push(row(name, s[id] ? going(all[id], first) : why, flip(s[id], (v) => setStation({ [id]: v }, `${name}: ${v ? 'on' : 'off'}`))));
    if (id === 'aprs' && s.aprs) out.push(secret('APRS passcode', 'Empty for the one that belongs to your call sign', 'aprs_passcode', 'Automatic'));
  }
  const how = [links.control && 'tune', links.raw && 'raw signal', links.sound && 'sound'].filter(Boolean);
  out.push(...part('On your own network'),
    way('WSJT-X, loggers and other programs', 'They can tune a receiver and hear it', how.length ? 'On' : 'Off', () => openPage('programs')),
    way('Home automation by MQTT', s.mqtt ? going(all.mqtt) : 'To a broker of your own, and to nobody else', s.mqtt ? 'On' : 'Off', () => openPage('mqtt')),
    ...(station.features.has('elsewhere') ? [...part('Other people\'s receivers'), way('Listen from elsewhere', 'Hear a voice from their antennas as well as from yours', allPlaces().length ? String(allPlaces().length) : '', () => openPage('elsewhere'))] : []),
    ...part('From outside'), way('Address and proxy', isUnlisted() ? 'Your proxy isn\'t listed' : trusted_proxies.length ? 'Everyone comes in through one you trust' : origins.length ? origins.join(', ') : 'For a station that others reach through a proxy', '', () => openPage('outside')));
  return out;
}
const isUnlisted = (): boolean => { const { unlisted } = optionsReply() ?? {}; return !!unlisted && !options().trusted_proxies.includes(unlisted) || !!overview()?.needs.some((n) => n.kind === 'proxy'); };

export function mqttPage(): HTMLElement[] {
  const s = stationNow(), all = stationReply();
  if (!all) return [text('p', 'One moment…', 'why')];
  const topics = s.mqtt_topics ?? [], word = (key: 'mqtt_host' | 'mqtt_user' | 'mqtt_prefix', most: number, name: string, hint = '') => field(s[key], (v) => void setStation({ [key]: v }, `${name}: ${v || 'none'}`), { maxLength: most, placeholder: hint });
  const out: HTMLElement[] = [lead('It is not encrypted, so keep it on your own network. What people say is never sent.'),
    row('Address of the broker', 'Such as 192.168.1.5', word('mqtt_host', 253, 'Broker', 'None')),
    row('Send to it', s.mqtt ? going(all.mqtt) : '', flip(s.mqtt, (v) => setStation({ mqtt: v }, `MQTT: ${v ? 'on' : 'off'}`))),
    row('Port', 'Usually 1883', field(s.mqtt_port || 1883, (v) => port(v) && void setStation({ mqtt_port: v }, `Port: ${v}`), { numeric: true, className: 'short' })),
    row('User name', 'Empty if the broker asks for none', word('mqtt_user', 128, 'User name')),
    secret('Password', 'Kept on the server and never shown again', 'mqtt_password', 'None'),
    row('Names begin with', 'Messages are then called, for example, cqusdr/ham_contact/ft8', word('mqtt_prefix', 64, 'Names begin with')),
    ...part('What is sent')];
  for (const id of keysOf(TOPICS)) {
    const [name, why] = TOPICS[id];
    out.push(row(name, why, flip(topics.includes(id), (v) => setStation({ mqtt_topics: (all) => v ? [...all.filter((t) => t !== id), id] : all.filter((t) => t !== id) }, `${name}: ${v ? 'on' : 'off'}`))));
  }
  return out;
}

const ports = { control: '4532', raw: '1235' }; // where each was last, or usually is
/** What switches a link on: a place to choose, and a port. */
function choice(one: Parameters<Choice>[0], name: string): HTMLElement[] {
  if (one === 'sound') return [flip(options().links.sound, (v) => setOption('sound', v, `Live sound: ${v ? 'on' : 'off'}`))];
  const at = options().links[one] ?? '', cut = at.lastIndexOf(':'), place = at.slice(0, cut), number = at.slice(cut + 1), which = !at ? '' : /^127\.|^\[::1\]/.test(place) ? 'here' : place === '0.0.0.0' ? 'all' : 'own';
  if (at) ports[one] = number;
  const where: Record<string, string> = { '': 'Off', here: 'For this computer', all: 'For my whole network', ...(which === 'own' && { own: `At ${place}` }) };
  const choose = pick(Object.entries(where), which, (v) => setOption(one, v ? `${v === 'all' ? '0.0.0.0' : '127.0.0.1'}:${ports[one]}` : null, `${name}: ${(where[v] ?? v).toLowerCase()}`));
  return at ? [choose, labeled(field(number, (v) => port(v) && void setOption(one, `${place}:${v}`, `${name}: port ${v}`), { numeric: true, maxLength: 5, className: 'short' }), `Port: ${name}`)] : [choose];
}
export const programsPage = (): HTMLElement[] => [lead('Such as WSJT-X, fldigi and VLC. The first two have no password, and addresses from the internet are turned away.'), ...linkRows(choice)];

/** A list that few ever change. */
function list(one: 'trusted_proxies' | 'origins', { mine, says, add, why, hint }: { mine: (each: string) => boolean, says: string, add: string, why: string, hint: string }): HTMLElement[] {
  const all = options()[one], i = labeled(draftField({ placeholder: hint, maxLength: 200 }), add), send = async () => {
    const v = i.value.trim();
    if (!v) return i.focus();
    if (await setOption(one, (now) => now.includes(v) ? now : [...now, v], `${v} is added.`)) i.value = '';
  };
  i.onkeydown = (e) => { if (e.key === 'Enter') send(); };
  return [...all.map((each) => row(each, mine(each) ? says : '', labeled(act('Remove', () => setOption(one, (now) => now.filter((o) => o !== each), `${each} is removed.`), mine(each)), `Remove ${each}`))), row(add, why, i, labeled(act('Add', send), `Add: ${add}`))];
}
export function outsidePage(): HTMLElement[] {
  const { through, unlisted } = optionsReply() ?? {}, { trusted_proxies } = options(), out: HTMLElement[] = [lead('Only for a station that others reach through a proxy, such as Caddy or nginx. What you use right now can\'t be removed, so you can\'t lock yourself out.')];
  if (unlisted && !trusted_proxies.includes(unlisted)) {
    out.push(note('Everyone seems to come from one address', `They come through ${unlisted}, which isn't listed as your proxy. So all of them share one person's limits, and rules for visitors don't work. If your own proxy runs there, list it.`, act('It is my proxy', () => setOption('trusted_proxies', (now) => [...now, unlisted], `${unlisted} is listed.`))));
  }
  return [...out, ...part('Your proxy', 'What it says about who is visiting is believed, so never list anything else.'), ...list('trusted_proxies', { mine: (p) => p === through, says: 'You come through it now', add: 'Another proxy', why: 'Its address', hint: '172.18.0.1' }),
    ...part('Web address', 'Needed only if the page opens through the proxy and then never connects.'), ...list('origins', { mine: (p) => p === location.origin, says: 'You are there now', add: 'Another address', why: 'As people type it', hint: 'https://radio.example.org' })];
}
