// What the station always decodes: each band with the modes that are usual on it, to tap on and off.
import { foundOn, howToAdd, isMissing, joined } from './overview.js';
import { about, allRadios, bandOf, editBand, radioWith } from './radio-store.js';
import { lead, openPage, part, redraw, way } from './settings-kit.js';
import { el, text } from './util.js';
import type { BandProfile } from './protocol-types.js';

const DECODERS: Record<string, string> = {
  ft8: 'FT8', ft4: 'FT4', wspr: 'WSPR', js8: 'JS8', jt65: 'JT65', jt9: 'JT9', fst4: 'FST4', fst4w: 'FST4W', q65: 'Q65', msk144: 'MSK144', cwskim: 'All Morse', rttyskim: 'All RTTY', pskskim: 'All PSK31', psk63skim: 'All PSK63',
  olivia8_250: 'Olivia 8/250', olivia8_500: 'Olivia 8/500', olivia16_500: 'Olivia 16/500', olivia16_1000: 'Olivia 16/1000', olivia32_1000: 'Olivia 32/1000', contestia8_250: 'Contestia 8/250', contestia8_500: 'Contestia 8/500', contestia16_500: 'Contestia 16/500', contestia16_1000: 'Contestia 16/1000', contestia32_1000: 'Contestia 32/1000', rsid: 'RSID',
  mfsk16: 'MFSK16', mfsk32: 'MFSK32', dominoex8: 'DominoEX 8', dominoex11: 'DominoEX 11', dominoex16: 'DominoEX 16', dominoex22: 'DominoEX 22', thor16: 'THOR 16',
  qpsk31: 'QPSK31', qpsk63: 'QPSK63', qpsk125: 'QPSK125', mt63_500: 'MT63-500', mt63_1000: 'MT63-1000', mt63_2000: 'MT63-2000', throb1: 'Throb 1', throb2: 'Throb 2', throb4: 'Throb 4', throbx1: 'ThrobX 1', throbx2: 'ThrobX 2', throbx4: 'ThrobX 4', hellfeld: 'Feld Hell', hellfm105: 'FM Hell 105', hellfm245: 'FM Hell 245', hell80: 'Hell 80',
  sstv: 'SSTV', fax: 'Weather fax', alerts: 'Storm alerts', navtex: 'NAVTEX', sitorb: 'SITOR-B', dsc: 'DSC', aprs: 'APRS', packet: 'Packet', meshtastic: 'Meshtastic', meshcore: 'MeshCore', loraaprs: 'LoRa APRS', meshcom: 'MeshCom', fanet: 'FANET', ais: 'AIS', meteor: 'Meteor satellites', elektro: 'Elektro satellites', hfdl: 'HFDL', acars: 'ACARS', vdl2: 'VDL2', adsb: 'ADS-B', uat: 'UAT', ism: 'Sensors',
};
const BALLOONS: Record<string, string> = { rs41: 'RS41', dfm: 'DFM', m10: 'M10', m20: 'M20', mts01: 'MTS01' };
export const decoderName = (id: string): string => DECODERS[id] ?? BALLOONS[id] ?? id;
const MOST = 24; // as many as the server takes for one band

const fits = (b: BandProfile): [decoder: string, dial: Hz][] => about().dials.filter(([, hz]) => hz >= b.low_hz && hz + 3000 <= b.high_hz);
/** What can be decoded here, and what is although nobody expects it on this band. */
function modesOf(b: BandProfile): string[] {
  const all = new Set([...fits(b), ...b.background].map(([d]) => d).filter((d) => !BALLOONS[d]));
  return [...Object.keys(DECODERS).filter((d) => all.has(d)), ...[...all].filter((d) => !DECODERS[d])];
}
const isOn = (b: BandProfile, id: string): boolean => b.background.some(([d]) => d === id);
/** The names of what is always decoded on a band. */
export const onHere = (b: BandProfile): string[] => modesOf(b).filter((id) => isOn(b, id)).map(decoderName);

let explained: string | null = null; // the band and the decoder whose missing program is explained, or a balloon alone
export const explain = (band: string | null | undefined, id: string): void => { explained = band ? `${band} ${id}` : null; };
export const noProgram = (id: string): HTMLElement[] => [howToAdd(id, decoderName(id))];
const since = (n: number): string => n ? n.toLocaleString() : '';

function bandModes(b: BandProfile): HTMLElement[] {
  const box = el('div', 'modes'), dials = fits(b), all = modesOf(b), can = all.filter((id) => !isMissing(id) && dials.some(([d]) => d === id)), found = foundOn(b.id);
  box.setAttribute('role', 'group');
  box.setAttribute('aria-label', b.name);
  const chip = (name: string, on: boolean, press: () => void): HTMLButtonElement => { const c = text('button', name); c.setAttribute('aria-pressed', on); c.onclick = press; box.append(c); return c; };
  for (const id of all) {
    const on = isOn(b, id), name = decoderName(id), mine = dials.filter(([d]) => d === id), gone = isMissing(id), n = on && !gone && found[id]?.[0];
    const c = chip(name, on, () => {
      if (gone) explain(explained === `${b.id} ${id}` ? null : b.id, id);
      if (gone && !on) return redraw();
      editBand(b.id, `${name} on ${b.name}: ${on ? 'off' : 'on'}`, (o) => { o.background = o.background.filter(([d]) => d !== id); if (!on) o.background.push(...mine); });
    });
    if (n) c.append(text('small', since(n)));
    if (gone) { c.dataset.missing = ''; c.title = 'Its program isn\'t on this computer'; c.setAttribute('aria-label', `${name}, its program isn't on this computer`); c.setAttribute('aria-expanded', explained === `${b.id} ${id}`); } else {
      c.title = `At ${joined(mine.map(([, hz]) => String(+(hz / 1e6).toFixed(5))))} MHz${n ? `, ${since(n)} heard since the start` : ''}`;
      if (n) c.setAttribute('aria-label', `${name}, ${since(n)} heard`);
    }
  }
  if (can.length > 2) {
    const own = b.background.filter(([d]) => BALLOONS[d]), most = dials.filter(([d]) => can.includes(d)).slice(0, MOST - own.length), has = ([d, hz]: [string, Hz]): boolean => b.background.some(([e, f]) => e === d && f === hz), on = most.every(has);
    chip('Everything', on, () => editBand(b.id, `Everything on ${b.name}: ${on ? 'off' : 'on'}`, (o) => { o.background = on ? own : [...own, ...most]; })).classList.add('every');
  }
  const shown = explained?.startsWith(`${b.id} `) && all.find((id) => explained === `${b.id} ${id}`);
  return [box, ...(shown ? noProgram(shown) : [])];
}
/** One band, or all of each radio that is on. */
export function decodePage(id?: string): HTMLElement[] | null {
  const one = id ? bandOf(id) : undefined, its = id ? radioWith(id) : undefined, all = its ? [its] : allRadios().filter((r) => r.on), off = one ? [] : allRadios().filter((r) => !r.on && r.bands.length), out: HTMLElement[] = [];
  if (id && !one) return null;
  for (const r of all) {
    const bands = one ? [one] : r.bands;
    for (const b of bands) {
      if (!modesOf(b).length) continue;
      out.push(...part(all.length > 1 ? `${b.name} on ${r.name}` : b.name), ...bandModes(b));
    }
  }
  const none = one && !out.length ? 'No mode is usual here.' : 'Even while nobody listens, on the band the radio is on. What is heard shows in Activity, on World and in Search.';
  for (const r of off) out.push(way(`Bands of ${r.name}`, 'It is switched off', '', () => openPage('decode-radio', r.id)));
  return [lead(none), ...out];
}
export function decodeRadioPage(id: string): HTMLElement[] | undefined {
  const r = allRadios().find((o) => o.id === id);
  return r && r.bands.filter((b) => modesOf(b).length).flatMap((b) => [...part(b.name), ...bandModes(b)]);
}
