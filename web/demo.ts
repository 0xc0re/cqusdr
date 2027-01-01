// A made-up station for "?demo". It stands in for the websocket and speaks the real protocol,
// so everything else in the page runs unchanged. All signals, sound and text here are invented.
import type { ClientOf, ServerOf, Socket } from './connection.js';
import type { At, Band, ClientMsg, Decoded, Epoch, HeardAnswer, Mode, Payload, Position, RxSpec, ServerMsg, Topic, TraceColumns } from './protocol-types.js';

type Kind = 'cw' | 'psk31' | 'rtty' | 'ft8' | 'js8' | 'olivia' | 'usb' | 'lsb' | 'am' | 'fm';
type Sent = [f: Khz, kind: Kind, strength: number, name?: string];
type MadeUp = [name: string, lo: Khz, hi: Khz, segments: [Khz, string][], signals: Sent[]];
/** Kinds the station reads by itself, letter by letter. */
type Read = 'cw' | 'psk31' | 'rtty' | 'olivia';
/** One of the page's receivers. `sent` is up to where it has its sound, and `back` how far a replay is behind, in milliseconds. */
type Receiver = { id: number, stream: number, spec: RxSpec, decoder: string | null | undefined, phase: number, loud: number, sent: SignalMs, back: number, written: SignalMs };
/** What tells its place: the decoder that reads it, its name and words. */
type Moves = [decoder: string, name: string, words: string, position: Position];

const TRACE: TraceColumns = 24, RATE = 500_000, AUDIO_RATE = 12_000, FRAME = 480, ROW_MS = 100, HISTORY_S = 600;
const hash = (a: number, b: number): number => { const x = Math.sin(a * 127.1 + b * 311.7) * 43758.5453; return x - Math.floor(x); };

// Signals: kilohertz, kind, strength 0 to 1, name.
const cw = (...f: Khz[]) => f.map((x, i): Sent => [x, 'cw', .5 + (i * 3 % 5) / 10]), psk = (...f: Khz[]) => f.map((x, i): Sent => [x, 'psk31', .85 - (i * 2 % 4) / 10]);
const lsb = (...f: Khz[]) => f.map((x, i): Sent => [x, 'lsb', .92 - (i * 2 % 5) / 10]), usb = (...f: Khz[]) => f.map((x, i): Sent => [x, 'usb', .92 - (i * 2 % 5) / 10]);
const named = (list: Sent[], f: Khz, name: string): Sent[] => { list.find((s) => s[0] === f)![3] = name; return list; }; // it is one of the list
const BANDS: [MadeUp, MadeUp, MadeUp, MadeUp] = [
  ['80 m', 3500, 4000, [[3500, 'Morse'], [3570, 'Data'], [3600, 'Voice']], named([...cw(3512, 3525, 3541), ...psk(3580.4, 3580.9, 3581.3), [3573, 'ft8', .8], ...lsb(3817, 3862, 3885, 3920, 3963)], 3920, 'Evening net')],
  ['40 m', 7000, 7300, [[7000, 'Morse'], [7070, 'Data'], [7125, 'Voice']], [...cw(7012, 7024, 7030, 7043), ...psk(7070.5, 7071, 7071.6), [7074, 'ft8', .8], [7078, 'js8', .6], [7082, 'rtty', .7], ...lsb(7158, 7185, 7200, 7228, 7255), [7290, 'am', .7, 'Sample broadcaster']]],
  ['20 m', 14000, 14350, [[14000, 'Morse'], [14070, 'Data'], [14150, 'Voice']], named([...cw(14008, 14021, 14030, 14043, 14052), ...psk(14070.9, 14070.45, 14071.4, 14072.2), [14074, 'ft8', .8], [14078, 'js8', .6], [14083, 'rtty', .7], [14106.5, 'olivia', .55], ...usb(14205, 14178, 14230, 14262, 14285, 14318)], 14262, 'Afternoon net')],
  ['2 m', 144000, 144400, [[144000, 'Weak signal'], [144300, 'FM']], [...cw(144050), [144174, 'ft8', .8], ...usb(144200), [144350, 'fm', .95, 'Sample repeater']]],
];
const SHAPE: Record<Kind, [lo: Khz, hi: Khz, mode: Mode, decoder: string | null]> = { // offsets in kilohertz, and the protocol's mode and decoder
  cw: [-.05, .05, 'cw', null], psk31: [-.04, .04, 'cw', 'psk31'], rtty: [-.12, .12, 'cw', 'rtty'], ft8: [.1, 3, 'usb', 'ft8'], js8: [.1, 3, 'usb', 'js8'], olivia: [-.26, .26, 'usb', null],
  usb: [.2, 2.7, 'usb', null], lsb: [-2.7, -.2, 'lsb', null], am: [-3.5, 3.5, 'am', null], fm: [-6, 6, 'fm', null],
};
const WHY: { [kind in Kind]?: string } = { cw: 'one tone, switched on and off', psk31: 'a very narrow, steady trace', rtty: 'two tones side by side', ft8: 'several thin wavering tones', js8: 'several thin wavering tones', usb: 'speech rhythm', lsb: 'speech rhythm', am: 'a steady center with matching sides', fm: 'a wide, even block' };
// What the station reads by itself, for each kind of signal: its decoder, letters a second, and what the first, the second and so on of a band send.
const READS: Record<Read, [decoder: string, speed: number]> = { cw: ['cwskim', 2], psk31: ['pskskim', 4], rtty: ['rttyskim', 6], olivia: ['olivia8_500', 2] };
const SAID: Record<Read, string[]> = {
  cw: ['CQ CQ DE Q9XYZ Q9XYZ K\nQ9XYZ DE Q4LMN GM UR 579 579 NAME PAT QTH OHIO HW? Q9XYZ DE Q4LMN K\n', 'Q2DXA UP\nQ7RS 5NN\nTU Q2DXA UP\nQ3KLM 5NN\nTU UP\n', 'CQ POTA DE Q0PRK Q0PRK K\nQ5TAA GM UR 559 559 CO BK\nBK TU 73 E E\n', 'CQ SOTA DE Q3SOT/P Q3SOT/P K\nQ8GHJ 449 449 BK\n', 'CQ TEST DE K1ABC K1ABC\n'],
  psk31: ['CQ CQ CQ de K1ABC K1ABC pse K\nK1ABC de W9XYZ Good morning and thanks for the call. You are 599 here. Running 25 watts to a dipole at 30 feet. BTU K1ABC de W9XYZ K\n', 'CQ CQ CQ de Q4PLM Q4PLM Q4PLM pse K\n', 'Station here is a homebrew transceiver and an end fed wire at 40 feet. BTU Q6WAV de Q7RDO K\nQ7RDO de Q6WAV Very nice signal, no errors at all. The bands were good here last night. 73 73 Q7RDO de Q6WAV SK\n', 'CQ CQ de Q8BRT Q8BRT London pse K\n'],
  rtty: ['CQ TEST Q0TTY Q0TTY CQ\nQ7RS 599 014 014 Q7RS\nTU Q0TTY CQ\n'],
  olivia: ['CQ CQ de Q2OLV Q2OLV Boston pse K\n'],
};
const REST = 7, JS8 = ['Q8JSC: @ALLCALL CQ CQ CQ EM89', 'Q8JSC: Q4LMN SNR -08']; // seconds between two rounds
const saidBy = new Map<Sent, { words: string, decoder: string, speed: number }>(); // signal -> its words, and how the station reads them
for (const [, , , , list] of BANDS) for (const kind of ['cw', 'psk31', 'rtty', 'olivia'] as const) {
  const all = SAID[kind], [decoder, speed] = READS[kind];
  list.filter((q) => q[1] === kind).forEach((q, i) => saidBy.set(q, { words: all[i % all.length]!, decoder, speed })); // % stays inside, here and below
}
/** What a signal says between two moments. After its words it rests, and is not on the air. */
function letters(s: Sent, from: SignalMs, to: SignalMs): string {
  const said = saidBy.get(s);
  if (!said) return '';
  const { words, speed } = said, round = words.length + REST * speed, at = (ms: SignalMs): number => Math.floor(ms / 1000 * speed + s[0] * 7);
  let out = '';
  for (let i = at(from); i < at(to); i++) out += words[i % round] ?? '';
  return out;
}
const sends = (s: Sent, ms: SignalMs): boolean => !!letters(s, ms, ms + 1000 / (saidBy.get(s)?.speed ?? 1));
/** Everybody in FT8 keeps to a place of their own, in kilohertz above the dial. */
const placeIn = (i: number): Khz => .412 + i * .45, JS8_AT = 1.12;
const MESSAGES: [words: string, from: string, lat: number, lon: number][] = [['CQ K1ABC FN42', 'K1ABC', 42.5, -71], ['K1ABC W9XYZ EN37', 'W9XYZ', 47.5, -93], ['CQ DX G0XYZ IO91', 'G0XYZ', 51.5, -1], ['CQ JA1XYZ PM95', 'JA1XYZ', 35.5, 139], ['CQ PY2XYZ GG66', 'PY2XYZ', -23.5, -47]];
// People who take turns: an over in each line, "/" where they pause for a moment.
const OVERS = [
  'Good evening everyone and welcome. / Tonight we talk about antennas for small gardens. / Who has one?',
  'I do. / I put up a wire last week, between the house and the old pear tree.',
  'Very good. / How high is it?',
  'About eight meters at the house, and five at the tree. / The noise is much lower than on the vertical.',
  'Your signal is very strong here. / What do you use for the feed line?',
  'Plain ladder line, / and a tuner by the window. / It works better than I had hoped.',
  'Thank you. / Any other stations, please call now.',
  'Only a short report from the hill. / The wind is getting up, so I may lower the mast tonight.',
];
const LULL = .9, SPOKEN = .3; // seconds: a pause for breath, and a word
const speaking = (f: Khz, ms: SignalMs): boolean => Math.sin(ms / 2250 + f * 1.7) > -.55,
  /** The words of the over that goes on at `ms`, in the pieces between its pauses. The voice is there for 9.7 of 14.1 seconds. */
  overAt = (f: Khz, ms: SignalMs, who: number) => {
    const wave = 2 * Math.PI, early = Math.asin(.55), n = Math.floor((ms / 2250 + f * 1.7 + early) / wave), from = (n * wave - early - f * 1.7) * 2250;
    let s = .2, pause = 4.4;
    return OVERS[(n + who * 3) % OVERS.length]!.split(' / ').map((piece) => {
      const words = piece.split(' ').map((text, i) => { const w = { ms: from + s * 1000, text, sure: .3 + hash(n * 40 + s * 3, 5), ...i ? {} : { pause } }; s += SPOKEN; return w; });
      const till = from + s * 1000;
      s += pause = LULL;
      return { words, till };
    });
  },
  keyed = (f: Khz, ms: SignalMs): boolean => hash(Math.floor(ms / 150), f) > .42;

// What is moving around the made-up station, for the map. Each says where it is every few seconds.
const HERE = { lat: 42.4, lon: -71.2 }, KNOT = 1.852 / 3600 / 111.2; // degrees a second
const PLANES = Array.from({ length: 26 }, (_, i) => ({ name: `${['EXA', 'SKY', 'TST'][i % 3]}${100 + i * 37}`, way: hash(i, 1) * 6.28, knots: 130 + hash(i, 2) * 340, off: (hash(i, 3) - .5) * 2.4, feet: Math.round(30 + hash(i, 4) * 350) * 100, start: hash(i, 5) * 4000 }));
const NEARBY: [decoder: string, name: string, lat: number, lon: number, words: string][] = [
  ['aprs', 'K1XYZ-9', .1, -.7, 'Driving home, 48 km/h'], ['aprs', 'W1XYZ-3', .55, -.4, 'Repeater on the hill'], ['aprs', 'N1XYZ', -.35, .15, 'Weather: 3 °C, wind 12 km/h from the north'], ['loraaprs', 'K1ABC-7', -.1, -.5, 'On foot'],
  ['meshtastic', '!0a1b2c3d', .05, .1, 'is here'], ['meshtastic', '!0a1b2c4e', .12, -.12, 'is here'], ['meshtastic', '!0a1b2c5f', -.08, .02, 'is here'], ['meshcore', 'Hill repeater', .3, -.25, 'is here'],
];
function moving(second: number): Moves[] {
  const out: Moves[] = [], place = (lat: number, lon: number, ft: number | null = null): Position => ({ lat, lon, radius_km: 0, altitude_ft: ft });
  PLANES.forEach((p, i) => {
    if ((second + i) % 12) return;
    // Along a straight line past the station, and then again from its beginning.
    const along = ((second + p.start) * p.knots * KNOT) % 6 - 3, lat = HERE.lat + along * Math.cos(p.way) - p.off * Math.sin(p.way), lon = HERE.lon + (along * Math.sin(p.way) + p.off * Math.cos(p.way)) * 1.35;
    out.push(['adsb', p.name, `${p.name}, ${p.feet} ft, ${Math.round(p.knots)} knots`, place(lat, lon, p.feet)]);
  });
  NEARBY.forEach(([decoder, name, lat, lon, words], i) => {
    if ((second + i * 5) % 20) return;
    const drive = name.endsWith('-9') ? (second % 3600) * .00012 : 0;
    out.push([decoder, name, `${name}: ${words}`, place(HERE.lat + lat, HERE.lon + lon - drive)]);
  });
  const up = second % 5400;
  if (second % 5 === 0) out.push(['rs41', 'X1234567', `X1234567, ${Math.round(up * 5)} m high, −${Math.round(up / 90)} °C`, place(HERE.lat - .5 + up * .00004, HERE.lon - .9 + up * .0002, Math.round(up * 16.4))]);
  return out;
}

// ---------- a made-up day ----------
// Areas where many radio amateurs live: call signs begin with, latitude, longitude, how far around, how many.
const AREAS: [prefix: string, lat: number, lon: number, around: number, many: number][] = [
  ['K1', 42, -73, 3, 9], ['K4', 34, -83, 4, 9], ['K5', 32, -97, 4, 7], ['K7', 44, -120, 4, 6], ['K6', 36, -119, 3, 7], ['K9', 41, -88, 3, 8], ['K0', 41, -98, 4, 5], ['VE3', 45, -78, 3, 4], ['VE7', 50, -122, 2, 2], ['XE1', 20, -100, 3, 3], ['CO2', 22.5, -81, 1, 2],
  ['G4', 52, -1.5, 2, 7], ['F5', 47, 2, 3, 6], ['DL2', 51, 10, 3, 8], ['EA3', 40, -3, 3, 5], ['I2', 44, 11, 3, 6], ['SP5', 52, 20, 2, 4], ['SM5', 60, 16, 3, 3], ['OH2', 62, 25, 2, 3], ['UR5', 49, 31, 3, 3], ['SV1', 38, 23, 1, 2],
  ['JA1', 36, 138, 2, 7], ['JA8', 43, 142, 1, 2], ['HL2', 37, 127, 1, 2], ['BY1', 38, 115, 5, 2], ['VU2', 15, 77, 4, 2], ['YB1', -7, 108, 2, 2], ['VK2', -34, 149, 3, 4], ['VK6', -32, 117, 2, 1], ['ZL2', -40, 175, 2, 3], ['KH6', 21, -157, 1, 2],
  ['PY2', -23, -48, 4, 5], ['LU1', -35, -60, 3, 4], ['CE3', -33, -71, 1, 1], ['ZS6', -27, 28, 2, 2], ['CT3', 32.7, -17, .5, 1], ['EA8', 28.3, -16, .8, 2], ['4X1', 32, 35, .5, 1],
];
/** What /api/heard would tell. The bands open where they do on a winter's day: 20 m while the sun is
 *  up halfway, 40 and 80 m in the dark. No call sign with a Q after its number belongs to anybody. */
export function demoDay(now = Math.floor(Date.now() / 1000)): HeardAnswer {
  const since = now - 86_400, bands = BANDS.slice(0, 3).map(([name]): [string, string] => [name, name]), heard: HeardAnswer['heard'] = [], on: HeardAnswer['on'] = [];
  // One radio follows the sun, and rests for a while in the night.
  const bandAt = (s: number): number => { const h = ((s / 3600 + HERE.lon / 15) % 24 + 24) % 24; return h > 2.5 && h < 4.2 ? -1 : h < 6.5 || h > 21.5 ? 0 : h < 8.5 || h > 16 ? 1 : 2; };
  for (let s = 0, from = 0; s <= 86_400; s += 300) if (s === 86_400 || bandAt(since + s) !== bandAt(since + from)) { if (bandAt(since + from) >= 0) on.push([from, s, 0, bandAt(since + from)]); from = s; }
  const sin = (deg: number): number => Math.sin(deg * Math.PI / 180), cos = (deg: number): number => Math.cos(deg * Math.PI / 180);
  const height = (lat: number, lon: number, s: number): number => { const low = -23.4 * cos((s / 86_400 - 10_582) / 365.25 * 360); return sin(lat) * sin(low) + cos(lat) * cos(low) * cos((s % 86_400 / 240) - 180 + lon); };
  AREAS.forEach(([prefix, lat0, lon0, around, many], a) => {
    for (let i = 0; i < many; i++) {
      const n = a * 20 + i, lat = lat0 + (hash(n, 21) - .5) * 2 * around, lon = lon0 + (hash(n, 22) - .5) * 2.4 * around, call = `${prefix}Q${String.fromCharCode(65 + hash(n, 23) * 26, 65 + hash(n, 24) * 26)}`;
      const far = Math.hypot(lat - HERE.lat, (lon - HERE.lon) * .7), busy = .035 + .13 * hash(n, 25);
      for (let s = 0; s < 86_400; s += 900) {
        const band = bandAt(since + s);
        if (band < 0) continue;
        const there = height(lat, lon, since + s), half = height((lat + HERE.lat) / 2, (lon + HERE.lon) / 2, since + s);
        const open = band === 2 ? clamp01(half * 3 + .2) * (far > 9 ? 1 : .15) : band === 1 ? clamp01(.7 - there * 3) * clamp01(.9 - half * 3) : clamp01(.5 - half * 4) * clamp01(1.3 - far / 60);
        if (hash(n * 97 + s / 900, 26) > busy * open * 2) continue;
        // It is one of these bands, and FT8 is on each.
        const first = Math.min(86_300, s + Math.floor(hash(n + s, 27) * 700)), times = 1 + Math.floor(hash(n + s, 28) * 6);
        heard.push([first, Math.min(86_390 - first, times * 15), band, 0, (BANDS[band]![4].find((q) => q[1] === 'ft8')![0] + .3 + hash(n + s, 29) * 2.3) * 1000, call, times, Math.round(-20 + 22 * hash(n + s, 30)), [lat, lon, 60]]);
      }
    }
  });
  return { volume: 1, now, since, bands, decoders: ['ft8'], heard: heard.sort((a, b) => a[0] - b[0]), on };
}
const clamp01 = (x: number): number => Math.min(1, Math.max(0, x));

export function demoSocket(): Socket {
  const socket: Socket = {
    onopen: null, onmessage: null, onclose: null,
    send(data) { const m = JSON.parse(data) as ClientMsg; setTimeout(() => requests[m.type]?.(m as never)); }, // send() of connection.ts wrote it, and each of them is for its own kind
    close() {},
  };
  let band: MadeUp = BANDS[2], epoch: Epoch | null = null, epochs = 0, view: ClientOf<'view'> | null = null, asked: ClientOf<'traces'> | null = null, traced = new Set<number>(), head = { back: 0, paused: 0 };
  const receivers = new Map<number, Receiver>(), text = <K extends ServerMsg['type']>(type: K, fields: Omit<ServerOf<K>, 'type'>): void => socket.onmessage?.({ data: JSON.stringify({ type, ...fields }) });
  /** Where aircraft and others speak: at the upper end of the band, where nobody else is. */
  const edge = (): Khz => band[2] - (band[2] - band[1]) * .02;
  const live = (): SignalMs => Date.now(), now = (): SignalMs => head.paused || live() - head.back;
  // Before hello there is no epoch, and nothing is told or asked either.
  const at = (ms: SignalMs): At => ({ epoch: epoch!.id, sample: Math.max(0, Math.round((ms - epoch!.started_ms) / 1000 * RATE)) });
  const newEpoch = (): Epoch => epoch = { id: ++epochs, center_hz: (band[1] + band[2]) * 500, rate: RATE, started_ms: Date.now() - HISTORY_S * 1000 };
  const describe = ([name, lo, hi, segments]: MadeUp): Band => ({ id: name, name, low_hz: lo * 1000, high_hz: hi * 1000, center_hz: (lo + hi) * 500, rate: RATE, segments: segments.map(([f, t]): Band['segments'][number] => [f * 1000, t]), opens_with: null, owner_only: false, on: name === band[0] });

  function header(kind: number, count: number, stream: number, ms: SignalMs, bytes: number): DataView<ArrayBuffer> {
    const v = new DataView(new ArrayBuffer(20 + bytes)), a = at(ms);
    v.setUint8(0, kind);
    v.setUint16(2, count, true);
    v.setUint32(4, stream, true);
    v.setUint32(8, a.epoch, true);
    v.setBigUint64(12, BigInt(a.sample), true);
    return v;
  }
  function closeUp(r: Receiver, ms: SignalMs): void {
    const { freq_hz, low_hz, high_hz } = r.spec, middle = freq_hz + (low_hz + high_hz) / 2, half = Math.max(6000, 3.6 * (high_hz - low_hz)) / 2;
    row(ms, { low_hz: middle - half, high_hz: middle + half, columns: 512 }, 3, r.stream);
  }
  function row(ms: SignalMs, { low_hz, high_hz, columns }: ClientOf<'view'>, kind = 1, stream = 0): void {
    const v = header(kind, columns, stream, ms, columns + 16);
    fill(new Uint8Array(v.buffer, 20, columns), ms, low_hz, high_hz);
    v.setFloat64(20 + columns, low_hz, true);
    v.setFloat64(28 + columns, high_hz, true);
    socket.onmessage?.({ data: v.buffer });
  }
  function traces(ms: SignalMs): void {
    if (!asked) return;
    const { serial, spots } = asked, v = header(4, spots.length * TRACE, serial, ms, spots.length * TRACE);
    spots.forEach(({ freq_hz: f, width_hz: w }, i) => { if (f - w / 2 >= band[1] * 1000 && f + w / 2 <= band[2] * 1000) fill(new Uint8Array(v.buffer, 20 + i * TRACE, TRACE), ms, f - w / 2, f + w / 2); });
    socket.onmessage?.({ data: v.buffer });
  }
  /** What is received at one moment between two frequencies. */
  function fill(levels: Uint8Array, ms: SignalMs, low_hz: Hz, high_hz: Hz): void {
    const columns = levels.length, per = (high_hz - low_hz) / 1000 / columns, lo = low_hz / 1000;
    for (let i = 0; i < columns; i++) levels[i] = 30 + Math.random() * 5 + Math.random() * 4;
    const add = (a: Khz, b: Khz, level: (part: number) => number): void => {
      const from = Math.floor((a - lo) / per), to = Math.max(from, Math.floor((b - lo) / per));
      for (let i = Math.max(0, from); i <= Math.min(columns - 1, to); i++) levels[i] = Math.min(255, Math.max(levels[i]!, 30 + level((i - from + .5) / (to - from + 1))));
    };
    for (const signal of band[4]) {
      const [f, kind, strength] = signal, [a, b] = SHAPE[kind];
      if (f + b < lo || f + a > high_hz / 1000 || saidBy.has(signal) && !sends(signal, ms)) continue;
      const s = strength * 62 * (.82 + .18 * Math.sin(ms / 3000 + f * 9));
      if (kind === 'cw') { if (keyed(f, ms)) add(f - .01, f + .01, () => s); }
      if (kind === 'psk31') add(f - .018, f + .018, () => s * (.7 + .3 * Math.random()));
      if (kind === 'rtty') {
        const mark = hash(ms, f) > .5;
        add(f - .1, f - .07, () => s * (mark ? 1 : .4));
        add(f + .07, f + .1, () => s * (mark ? .4 : 1));
      }
      if (kind === 'ft8' && ms % 15000 < 12700) {
        MESSAGES.forEach((_, i) => { const tone = f + placeIn(i) + Math.floor(hash(Math.floor(ms / 160), i) * 8) * .00625; add(tone, tone + .006, () => s * (.7 + .3 * hash(i, 6))); });
        for (let i = 0; i < 9; i++) {
          const tone = f + .2 + hash(i, Math.floor(ms / 15000)) * 2.6 + hash(Math.floor(ms / 160), i) * .04;
          add(tone, tone + .02, () => s * (.3 + .4 * hash(i, 4)));
        }
      }
      if (kind === 'js8' && ms % 15000 < 12700) { const tone = f + JS8_AT + Math.floor(hash(Math.floor(ms / 160), f) * 8) * .00625; add(tone, tone + .006, () => s); }
      if (kind === 'olivia') { const tone = f - .25 + Math.floor(hash(Math.floor(ms / 32), 9) * 8) * .0625; add(tone, tone + .0624, () => s); }
      if (kind === 'am') { add(f + a, f + b, () => s * .6 * Math.random()); add(f - .05, f + .05, () => s); }
      if (/usb|lsb|fm/.test(kind) && speaking(f, ms)) {
        const syllable = .5 + .5 * hash(Math.floor(ms / 150), f), slope = (u: number): number => kind === 'fm' ? Math.sin(Math.PI * u) : 1 - .5 * (kind === 'lsb' ? 1 - u : u);
        add(f + a, f + b, (u) => s * syllable * slope(u) * (.5 + .5 * Math.random()));
      }
    }
  }
  function rows(seconds: number): void { if (view) for (let ms = Math.floor(now() / ROW_MS) * ROW_MS - seconds * 1000; ms <= now(); ms += ROW_MS) row(ms, view); }

  function sound(r: Receiver, ms: SignalMs): void {
    const v = header(2, FRAME, r.stream, ms, FRAME * 2), { spec } = r, f0 = spec.freq_hz / 1000, s = band[4].find(([f, kind]) => f + SHAPE[kind][0] < f0 + spec.high_hz / 1000 && f + SHAPE[kind][1] > f0 + spec.low_hz / 1000);
    const hiss = .03 * 10 ** (-spec.clarity.noise * .12 / 20), kind = s?.[1], isTone = !!kind && SHAPE[kind][2] === 'cw', on = !!s && (kind === 'cw' ? keyed(s[0], ms) : isTone || kind === 'am' || speaking(s[0], ms)), syllable = Math.floor(ms / 160);
    const pitch = isTone ? 700 : 95 + hash(s?.[0] ?? 0, 3) * 90 + hash(syllable, 8) * 28;
    for (let i = 0; i < FRAME; i++) {
      r.phase = (r.phase + pitch / AUDIO_RATE) % 1;
      let x = 0;
      if (on) { r.loud += ((isTone ? .2 : .1 + .3 * hash(syllable, s[0])) - r.loud) * .01; } else r.loud *= .99;
      if (s) x = isTone ? Math.sin(r.phase * 2 * Math.PI) : Math.sin(r.phase * 6 * Math.PI) * .5 + Math.sin(r.phase * (12 + 2 * Math.floor(hash(syllable, 5) * 8)) * Math.PI) * .4;
      v.setInt16(20 + i * 2, (x * r.loud + (spec.quiet_gaps && !on ? 0 : (Math.random() * 2 - 1) * hiss)) * 32767, true);
    }
    socket.onmessage?.({ data: v.buffer });
  }
  function decoded(id: number | null, decoder: string, f: Khz, ms: SignalMs, payload: Payload, topic: Topic = 'ham_contact'): void { text('decoded', { id, item: { decoder, at: at(ms), freq_hz: f * 1000, snr_db: -8, topic, payload } }); }

  function move(to: string): void {
    const next = BANDS.find((b) => b[0] === to);
    if (!next) return;
    band = next; receivers.clear(); head = { back: 0, paused: 0 }; view = asked = null; traced.clear();
    text('bands', { bands: BANDS.map(describe) });
    text('band_changed', { band: to, epoch: newEpoch(), by: 'You' });
    activity(); before();
  }
  function activity(): void {
    const from = live() - HISTORY_S * 1000, voices = band[4].filter((s) => /usb|lsb|fm/.test(s[1]));
    text('activity', { from: at(from), step_samples: RATE * 10, levels: Array.from({ length: 60 }, (_, i) => Math.round(255 * Math.min(1, voices.filter((s) => speaking(s[0], from + i * 10_000)).length / voices.length * (.5 + .5 * hash(i, 3))))) });
  }
  /** What the station read by itself between two moments. */
  const read = (from: SignalMs, to: SignalMs): Decoded[] => band[4].flatMap((s) => { const words = letters(s, from, to), decoder = saidBy.get(s)?.decoder; return words && decoder ? [{ decoder, at: at(from), freq_hz: s[0] * 1000, snr_db: Math.round(s[2] * 30 - 10), topic: 'ham_contact', payload: { type: 'stream', text: words } }] : []; });
  /** And what it had read before somebody came. */
  function before(): void { const now = Math.floor(live() / 500) * 500; text('earlier', { items: Array.from({ length: 60 }, (_, i) => now - (60 - i) * 1000).flatMap((ms) => read(ms, ms + 1000)) }); }
  const playhead = (): void => text('playhead', { at: at(now()), live: !head.back && !head.paused, paused: !!head.paused });
  const requests: { [K in ClientMsg['type']]?: (m: ClientOf<K>) => void } = {
    hello() {
      const epoch = newEpoch();
      text('welcome', { protocol: 11, page: 'demo', role: 'owner', station: 'A made-up radio', bands: BANDS.map(describe), band: band[0], epoch, max_receivers: 6, history_s: HISTORY_S, listeners: 4, features: ['world', 'captions'], decoders: ['morse', 'psk31', 'rtty', 'ft8', 'js8'].map((id) => ({ id, name: id, about: '', usual: [], unavailable: null })) });
      activity(); signals(); before();
      // Where the aircraft were a moment ago.
      const now = Math.floor(live() / 1000);
      const above = edge() * 1000;
      text('earlier', { items: Array.from({ length: 90 }, (_, i) => now - 90 + i).flatMap((s) => moving(s).map(([decoder, name, words, position]): Decoded => ({ decoder, at: at(s * 1000), freq_hz: above, snr_db: null, topic: 'aircraft', payload: { type: 'message', text: words, from: name, to: null, position } }))) });
    },
    open({ id, spec, decoder }) {
      if (receivers.size >= 6) return text('error', { about: id, message: 'Too many receivers are running.' });
      receivers.set(id, { id, stream: 100 + id, spec, decoder, phase: 0, loud: 0, sent: now(), back: 0, written: -Infinity });
      text('opened', { id, audio: 100 + id, audio_rate: AUDIO_RATE });
    },
    change({ id, spec }) { const r = receivers.get(id); if (r) { r.spec = spec; r.back = 0; r.sent = now(); } },
    close({ id }) { if (receivers.delete(id)) text('closed', { id, why: 'You closed it.' }); },
    view(m) { view = m; rows(45); },
    traces(m) {
      asked = m.spots.length ? m : null;
      // Of a place that is new here the last while comes at once.
      const fresh = m.spots.filter(({ freq_hz }) => !traced.has(freq_hz));
      for (const { freq_hz } of fresh) traced.add(freq_hz);
      if (fresh.length) for (let ms = Math.floor(now() / 125) * 125 - 45_000; ms < now(); ms += 125) traces(ms);
    },
    seek({ seconds_ago }) { head = { back: seconds_ago * 1000, paused: 0 }; for (const r of receivers.values()) { r.back = 0; r.sent = now(); } playhead(); rows(45); },
    pause({ on }) { head = on ? { back: 0, paused: now() } : { back: live() - now(), paused: 0 }; playhead(); },
    again({ id, seconds }) { const r = receivers.get(id); if (r) { r.back = seconds * 1000; r.sent = now() - r.back; } },
    ask_band({ band: b }) { move(b); },
    vote() {}, search() {},
  };
  function signals(): void {
    const there = band[4].filter(([f, kind]) => kind !== 'olivia').filter(([f, kind]) => !/usb|lsb|fm/.test(kind) || speaking(f, now()) || speaking(f, now() - 4000));
    text('signals', { at: at(now()), signals: there.map(([f, kind, strength, name = null]) => {
      const [low, high, mode, decoder] = SHAPE[kind];
      return { freq_hz: f * 1000, low_hz: low * 1000, high_hz: high * 1000, snr_db: strength * 35 + (/usb|lsb/.test(kind) ? 1.5 * Math.sin(now() / 700 + f) : 0), mode, decoder, name, why: [WHY[kind] ?? ''] };
    }) });
  }

  setInterval(() => { if (epoch) text('history', { seconds: HISTORY_S }); }, 1000);
  let drawn = 0, fine = 0, traceAt = 0, half = 0, second = 0, beat = 0, ticked = 0;
  setInterval(() => {
    if (!epoch || head.paused) return;
    const ms = now(), slot = Math.floor(ms / ROW_MS);
    if (view && slot !== drawn) { drawn = slot; row(slot * ROW_MS, view); }
    if (asked && Math.floor(ms / 125) !== traceAt) { traceAt = Math.floor(ms / 125); traces(traceAt * 125); }
    if (!head.back && Math.floor(ms / 500) !== half) { half = Math.floor(ms / 500); for (const item of read(half * 500 - 500, half * 500)) text('decoded', { id: null, item }); }
    if (Math.floor(ms / 50) !== fine) { fine = Math.floor(ms / 50); for (const r of receivers.values()) closeUp(r, fine * 50); }
    for (const r of receivers.values()) {
      while (r.sent < ms - r.back) { sound(r, r.sent); r.sent += FRAME / AUDIO_RATE * 1000 * (r.back ? 1.25 : 1); }
      if (r.back) r.back = Math.max(0, r.back - (ms - ticked) * .25); // a replay runs a little fast until it has caught up
    }
    ticked = ms;
    if (Math.floor(ms / 250) !== beat) {
      beat = Math.floor(ms / 250);
      for (const r of receivers.values()) {
        const f = r.spec.freq_hz / 1000, s = band[4].find((q) => Math.abs(q[0] - f) < .06);
        if (s && r.decoder && ['morse', 'psk31', 'rtty'].includes(r.decoder)) { const words = letters(s, beat * 250 - 250, beat * 250); if (words) decoded(r.id, r.decoder, f, ms, { type: 'stream', text: words }); }
        if (r.decoder === 'captions' && s && beat % 4 === 0) {
          const since = r.written > ms - 3000 && r.written < ms ? r.written : ms - 1000;
          r.written = ms;
          for (const { words, till } of [...overAt(f, since, r.id), ...overAt(f, ms, r.id)].filter((p, i, all) => all.findIndex((q) => q.till === p.till) === i)) {
            const said = words.filter((w) => w.ms + SPOKEN * 1000 <= ms).map(({ ms: when, ...w }) => ({ at: at(when), ...w })), draft = till > ms;
            if (said.length && till > since) decoded(r.id, 'captions', f, words[0]!.ms, { type: 'words', words: said, draft });
          }
        }
      }
    }
    if (Math.floor(ms / 1000) !== second) {
      second = Math.floor(ms / 1000);
      signals();
      if (second % 5 === 0) text('tuned', { spots: band[4].filter((s) => /usb|lsb|ft8/.test(s[1])).slice(0, 3).map(([f, kind], i) => ({ freq_hz: f * 1000, mode: SHAPE[kind][2], decoder: SHAPE[kind][3], count: 1 + (i + Math.floor(second / 20)) % 3 })) });
      const ft8 = band[4].find((s) => s[1] === 'ft8');
      if (second % 3 === 0 && ft8) { const [words, from, lat, lon] = MESSAGES[second / 3 % MESSAGES.length]!; decoded([...receivers.values()].find((r) => r.decoder === 'ft8')?.id ?? null, 'ft8', ft8[0] + placeIn(second / 3 % MESSAGES.length), ms, { type: 'message', text: words, from, to: null, position: { lat, lon, radius_km: 60, altitude_ft: null } }); }
      const js8 = band[4].find((s) => s[1] === 'js8'), olivia = band[4].find((s) => s[1] === 'olivia');
      if (js8 && second % 15 === 0) decoded(null, 'js8', js8[0] + JS8_AT, ms - 15_000, { type: 'message', text: JS8[second / 15 % JS8.length]!, from: 'Q8JSC', to: null, position: null });
      if (olivia && second % 30 === 0) decoded(null, 'rsid', olivia[0], ms, { type: 'message', text: 'Olivia 8/500', from: null, to: null, position: null });
      for (const [decoder, name, words, position] of moving(second)) decoded(null, decoder, edge(), ms, { type: 'message', text: words, from: name, to: null, position }, 'aircraft');
      if (second % 10 === 0) activity();
    }
  }, 20);
  setTimeout(() => socket.onopen?.());
  return socket;
}
