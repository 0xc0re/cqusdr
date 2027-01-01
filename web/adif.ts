// The logbook as other logging programs read it: an ADI file, as https://adif.org describes it.
// Whoever listens here worked nobody, so every record is that of a listener (SWL).

import type { Kept, LogEntry } from './state.js';

// The first version that has all the modes below.
const VERSION = '3.1.5';

/** ADIF's mode and submode for ours. */
export const EXACT: Record<string, [mode: string, submode?: string]> = {
  USB: ['SSB', 'USB'], LSB: ['SSB', 'LSB'], AM: ['AM'], FM: ['FM'],
  'Digital voice': ['DIGITALVOICE'], DMR: ['DIGITALVOICE', 'DMR'], 'D-Star': ['DIGITALVOICE', 'DSTAR'], Fusion: ['DIGITALVOICE', 'C4FM'], M17: ['DIGITALVOICE', 'M17'], FreeDV: ['DIGITALVOICE', 'FREEDV'],
  CW: ['CW'], 'Morse, all': ['CW'], 'All Morse': ['CW'], RTTY: ['RTTY'], 'RTTY, all': ['RTTY'], 'All RTTY': ['RTTY'],
  PSK31: ['PSK', 'PSK31'], 'PSK31, all': ['PSK', 'PSK31'], 'All PSK31': ['PSK', 'PSK31'], PSK63: ['PSK', 'PSK63'], 'PSK63, all': ['PSK', 'PSK63'], 'All PSK63': ['PSK', 'PSK63'], PSK125: ['PSK', 'PSK125'],
  QPSK31: ['PSK', 'QPSK31'], QPSK63: ['PSK', 'QPSK63'], QPSK125: ['PSK', 'QPSK125'],
  'Olivia 8/250': ['OLIVIA', 'OLIVIA 8/250'], 'Olivia 8/500': ['OLIVIA', 'OLIVIA 8/500'], 'Olivia 16/500': ['OLIVIA', 'OLIVIA 16/500'], 'Olivia 16/1000': ['OLIVIA', 'OLIVIA 16/1000'], 'Olivia 32/1000': ['OLIVIA', 'OLIVIA 32/1000'],
  MFSK16: ['MFSK', 'MFSK16'], MFSK32: ['MFSK', 'MFSK32'], 'THOR 16': ['THOR', 'THOR16'],
  'DominoEX 8': ['DOMINO', 'DOM8'], 'DominoEX 11': ['DOMINO', 'DOM11'], 'DominoEX 16': ['DOMINO', 'DOM16'], 'DominoEX 22': ['DOMINO', 'DOM22'],
  'Throb 1': ['THRB', 'THROB1'], 'Throb 2': ['THRB', 'THROB2'], 'Throb 4': ['THRB', 'THROB4'], 'ThrobX 1': ['THRB', 'THRBX1'], 'ThrobX 2': ['THRB', 'THRBX2'], 'ThrobX 4': ['THRB', 'THRBX4'],
  'Feld Hell': ['HELL'], 'FM Hell 105': ['HELL', 'FSKH105'], 'FM Hell 245': ['HELL', 'FSKH245'], 'Hell 80': ['HELL', 'HELL80'],
  FT8: ['FT8'], FT4: ['MFSK', 'FT4'], JS8: ['MFSK', 'JS8'], WSPR: ['WSPR'], JT65: ['JT65'], JT9: ['JT9'], FST4: ['MFSK', 'FST4'], FST4W: ['MFSK', 'FST4W'], Q65: ['MFSK', 'Q65'], MSK144: ['MSK144'],
  SSTV: ['SSTV'], 'Weather fax': ['FAX'], NAVTEX: ['TOR', 'NAVTEX'], 'SITOR-B': ['TOR', 'SITORB'], Packet: ['PKT'],
};
/** Those of which it only knows the kind. Which one it was goes into the notes. */
export const KIND: Record<string, [mode: string, submode?: string]> = {
  SAM: ['AM'], WFM: ['FM'], 'Station names': ['FM'], 'Tone calls': ['FM'], Alerts: ['FM'],
  RADE: ['DIGITALVOICE', 'FREEDV'], NXDN: ['DIGITALVOICE'], P25: ['DIGITALVOICE'], TETRA: ['DIGITALVOICE'], 'NORA V2': ['DIGITALVOICE'], 'NORA V1': ['DIGITALVOICE'], Mondrian: ['DIGITALVOICE'],
  'RTTY 450': ['RTTY'], 'RTTY 85': ['RTTY'], 'MT63-500': ['MT63'], 'MT63-1000': ['MT63'], 'MT63-2000': ['MT63'], APRS: ['PKT'],
  'Contestia 8/250': ['CONTESTI'], 'Contestia 8/500': ['CONTESTI'], 'Contestia 16/500': ['CONTESTI'], 'Contestia 16/1000': ['CONTESTI'], 'Contestia 32/1000': ['CONTESTI'],
};
/** Those it has no mode for. They are named in the notes. */
export const NONE = ['HD Radio', 'HD Radio 2', 'HD Radio 3', 'HD Radio 4', 'DRM', 'DAB', 'RSID', 'Pictures', 'Meteor', 'Elektro', 'DSC',
  'Meshtastic', 'MeshCore', 'LoRaWAN', 'LoRa APRS', 'MeshCom', 'FANET', 'Meters', 'Sensors', 'HFDL', 'ACARS', 'VDL2', 'ADS-B', 'UAT', 'Ships',
  'Balloon MTS01', 'Balloon RS41', 'Balloon DFM', 'Balloon M10', 'Balloon M20'];

/** The bands of ADIF, in megahertz. */
const BANDS: [name: string, lo: number, hi: number][] = [['2190m', .1357, .1378], ['630m', .472, .479], ['560m', .501, .504], ['160m', 1.8, 2], ['80m', 3.5, 4], ['60m', 5.06, 5.45], ['40m', 7, 7.3], ['30m', 10.1, 10.15], ['20m', 14, 14.35], ['17m', 18.068, 18.168],
  ['15m', 21, 21.45], ['12m', 24.89, 24.99], ['10m', 28, 29.7], ['8m', 40, 45], ['6m', 50, 54], ['5m', 54.000001, 69.9], ['4m', 70, 71], ['2m', 144, 148], ['1.25m', 222, 225], ['70cm', 420, 450], ['33cm', 902, 928], ['23cm', 1240, 1300],
  ['13cm', 2300, 2450], ['9cm', 3300, 3500], ['6cm', 5650, 5925], ['3cm', 10000, 10500]];

/** Letters that don't come apart into a plain one and an accent, and signs people type or paste. */
const PLAIN: Record<string, string> = { ß: 'ss', æ: 'ae', Æ: 'AE', œ: 'oe', Œ: 'OE', ø: 'o', Ø: 'O', đ: 'd', Đ: 'D', ð: 'd', Ð: 'D', ł: 'l', Ł: 'L', þ: 'th', Þ: 'Th', ı: 'i', '‘': "'", '’': "'", '“': '"', '”': '"', '„': '"', '–': '-', '—': '-', '−': '-', '⁄': '/', '€': 'EUR' };
/** ADI has nothing but ASCII. Accents go, and what has no plain form becomes a question mark. */
const ascii = (v: unknown): string => String(v ?? '').normalize('NFKD').replace(/\p{M}/gu, '').replace(/\s+/g, ' ').replace(/[^ -~]/g, (c) => PLAIN[c] ?? c).replace(/[^ -~]+/g, '?').trim();
const field = (name: string, v: string | undefined): string => v ? `<${name}:${v.length}>${v} ` : '';

const CALL = /^((?:[A-Z\d]{1,4}\/)?(?:[A-Z]{1,2}|[A-Z]\d|\d[A-Z]{1,2})\d{1,4}[A-Z]{1,4}(?:\/[A-Z\d]{1,4}){0,2})(?:-\d{1,2})?$/i;
/** Squares such as FN42aa, and names of modes, emissions and balloons. They look like call signs. */
const OTHERS = /^(?:[A-R]{2}\d\d[A-X]{2}|C4FM|JT65[A-C]|Q65[A-E]|A1A|[AFHJ]3E|RS41SGP?)$/i;
/** Whose the entry is: the call sign that its note begins with, or else the one it was logged with, or ''.
 *  Many write its zero as Ø. */
export function callOf({ n, c }: Pick<Kept<LogEntry>, 'n' | 'c'>): string {
  const word = String(n ?? '').trim().split(/[\s,;:.!()]/, 1)[0]!.replace(/ø/gi, '0'); // split() gives at least one
  const typed = OTHERS.test(word) ? null : CALL.exec(word)?.[1];
  return typed ? typed.toUpperCase() : typeof c === 'string' && /^(?=.*[A-Z])[A-Z\d/]{3,12}$/.test(c) ? c : '';
}

// What the browser kept may be damaged.
function dateOf(d: unknown): string {
  const ms = typeof d === 'string' && /^\d{4}-\d\d-\d\d$/.test(d) ? Date.parse(`${d}T00:00:00Z`) : NaN;
  return ms >= Date.UTC(1930, 0) && new Date(ms).toISOString().slice(0, 10) === d ? d.replaceAll('-', '') : '';
}
const timeOf = (t: unknown): string => typeof t === 'string' && /^([01]\d|2[0-3]):[0-5]\d(:[0-5]\d)?$/.test(t) ? t.replaceAll(':', '') : '';

function record({ f, m, n, t }: Kept<LogEntry>, call: string, date: string): string {
  const name = m ? String(m) : '', known = Object.hasOwn(EXACT, name) ? EXACT[name] : null, [mode, submode] = known ?? (Object.hasOwn(KIND, name) ? KIND[name]! : []);
  const at = Number(f), mhz = /^\d+(\.\d+)?$/.test(String(f)) && at > 0 ? String(f) : '', band = mhz && BANDS.find(([, lo, hi]) => at >= lo && at <= hi)?.[0];
  const notes = [!known && name && `Mode: ${ascii(name)}`, ascii(n)].filter(Boolean).join('. ');
  return `${field('CALL', call)}${field('QSO_DATE', date)}${field('TIME_ON', timeOf(t))}${field('FREQ', mhz)}${field('BAND', band)}${field('MODE', mode)}${field('SUBMODE', submode)}${field('NOTES', notes)}${field('SWL', 'Y')}<EOR>\r\n`;
}

/** The file, and how many entries aren't in it because they have no call sign, no date, or neither. */
export function adif(entries: Kept<LogEntry>[], now = Date.now()): { text: string, left: { call: number, date: number, both: number } } {
  const left = { call: 0, date: 0, both: 0 }, at = new Date(now).toISOString().replace(/[-:]/g, '');
  let words = `Logbook of a listener\r\n${field('ADIF_VER', VERSION)}\r\n${field('CREATED_TIMESTAMP', `${at.slice(0, 8)} ${at.slice(9, 15)}`)}\r\n${field('PROGRAMID', 'cqusdr')}\r\n<EOH>\r\n`;
  for (const entry of entries) {
    const call = callOf(entry), date = dateOf(entry.d);
    if (call && date) words += record(entry, call, date);
    else left[call ? 'date' : date ? 'call' : 'both']++;
  }
  return { text: words, left };
}
