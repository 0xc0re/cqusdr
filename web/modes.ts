// Every way to listen, and what the server is told for each.
import { station, theBand } from './state.js';
import type { Mode } from './protocol-types.js';
import { keysOf } from './util.js';

// Widths are in kilohertz. `see` is the width of the close-up for narrow modes, `waits` is
// what the window says until something comes.
export type ModeInfo = {
  /** What the server calls the sound. Many modes have the same. */
  mode: Mode,
  /** Width of the filter and the most it can be, how far the arrows go, and the width of the close-up. */
  bw: Khz, max: Khz, step: Khz, see?: Khz,
  about: string, kind: string,
  decoder?: string, digital?: true,
  /** It can be listened to also where its decoder doesn't run, or besides reading it. */
  always?: true, heard?: true,
  /** How much of the band it takes, if that is more than `bw`. */
  wide?: Khz,
  /** Below this frequency it is on the lower sideband. */
  lower?: Khz,
  waits?: string,
};
const TABLE = {
  USB: { mode: 'usb', bw: 2.8, step: .1, max: 6, about: 'Voice, upper sideband', kind: 'voice' },
  LSB: { mode: 'lsb', bw: 2.8, step: .1, max: 6, about: 'Voice, lower sideband', kind: 'voice' },
  AM: { mode: 'am', bw: 9, step: 1, max: 12, about: 'Broadcast and older voice', kind: 'AM broadcast or voice' },
  SAM: { mode: 'sam', bw: 9, step: 1, max: 12, about: 'AM that holds steady when it fades', kind: 'AM broadcast or voice' },
  FM: { mode: 'fm', bw: 12, step: 5, max: 25, about: 'Repeaters and local voice', kind: 'FM voice' },
  WFM: { mode: 'wfm', bw: 180, step: 100, max: 220, about: 'Broadcast FM', kind: 'FM broadcast' },
  DMR: { mode: 'dmr', bw: 12.5, step: 2.5, max: 12.5, digital: true, about: 'The most common on repeaters', kind: 'DMR voice' },
  'D-Star': { mode: 'dstar', bw: 6.25, step: 2.5, max: 12.5, digital: true, about: 'Amateurs with Icom radios', kind: 'D-Star voice' },
  Fusion: { mode: 'ysf', bw: 12.5, step: 2.5, max: 12.5, digital: true, about: 'Amateurs with Yaesu radios', kind: 'Fusion voice' },
  NXDN: { mode: 'nxdn', bw: 12.5, step: 2.5, max: 12.5, digital: true, about: 'Businesses and a few amateurs', kind: 'NXDN voice' },
  P25: { mode: 'p25', bw: 12.5, step: 2.5, max: 12.5, digital: true, about: 'Police, fire and city services', kind: 'P25 voice' },
  M17: { mode: 'm17', bw: 9, step: 2.5, max: 12.5, digital: true, about: 'Open system made by amateurs', kind: 'M17 voice' },
  FreeDV: { mode: 'freedv', bw: 2.8, step: .1, max: 6, digital: true, about: 'Amateurs on shortwave', kind: 'FreeDV voice' },
  RADE: { mode: 'rade', bw: 2.8, step: .1, max: 6, digital: true, about: 'FreeDV 3 and 2: clear voice on shortwave, by AI', kind: 'RADE voice' },
  'NORA V2': { mode: 'nora', bw: 2.8, step: .1, max: 6, digital: true, about: 'Voice on shortwave from very weak signals, by AI', kind: 'NORA V2 voice' },
  'NORA V1': { mode: 'nora1', bw: 2.8, step: .1, max: 6, digital: true, about: 'The first NORA, wider. Neither hears the other', kind: 'NORA V1 voice' },
  Mondrian: { mode: 'mondrian', bw: 2.8, step: .1, max: 6, digital: true, about: 'By the same author, better sound from good signals', kind: 'Mondrian voice' },
  TETRA: { mode: 'tetra', bw: 25, step: 12.5, max: 25, digital: true, about: 'City services outside the US', kind: 'TETRA voice' },
  'HD Radio': { mode: 'hd1', bw: 400, step: 200, max: 400, digital: true, wide: 1200, about: 'FM stations in better sound', kind: 'HD Radio' },
  'HD Radio 2': { mode: 'hd2', bw: 400, step: 200, max: 400, digital: true, wide: 1200, about: 'The second program of a station', kind: 'HD Radio' },
  'HD Radio 3': { mode: 'hd3', bw: 400, step: 200, max: 400, digital: true, wide: 1200, about: 'The third, where there is one', kind: 'HD Radio' },
  'HD Radio 4': { mode: 'hd4', bw: 400, step: 200, max: 400, digital: true, wide: 1200, about: 'The fourth, where there is one', kind: 'HD Radio' },
  DRM: { mode: 'drm', bw: 10, step: 5, max: 20, digital: true, about: 'Shortwave stations in digital sound', kind: 'DRM broadcast' },
  DAB: { mode: 'dab', bw: 24, step: 24, max: 24, digital: true, wide: 1536, about: 'Each step is another program. Not sent in the United States', kind: 'digital radio' },
  CW: { mode: 'cw', bw: .4, step: .02, max: 2, see: 1.6, decoder: 'morse', always: true, about: 'Morse', kind: 'Morse' },
  PSK31: { mode: 'cw', bw: .1, step: .01, max: .3, see: 2.2, decoder: 'psk31', about: 'Keyboard chat, very narrow', kind: 'PSK31 text' },
  RTTY: { mode: 'cw', bw: .4, step: .02, max: 1, see: 3, decoder: 'rtty', about: 'Teletype', kind: 'RTTY teletype' },
  PSK63: { mode: 'cw', bw: .2, step: .01, max: .5, see: 2.2, decoder: 'psk63', about: 'Keyboard chat, twice as fast', kind: 'PSK63 text' },
  PSK125: { mode: 'cw', bw: .3, step: .01, max: .6, see: 2.2, decoder: 'psk125', about: 'Keyboard chat, four times as fast', kind: 'PSK125 text' },
  'RTTY 450': { mode: 'cw', bw: .7, step: .02, max: 1.5, see: 3, decoder: 'rtty450', about: 'Teletype with wide tones', kind: 'RTTY teletype' },
  'RTTY 85': { mode: 'cw', bw: .3, step: .02, max: 1, see: 3, decoder: 'rtty85', about: 'Teletype with narrow tones', kind: 'RTTY teletype' },
  'Olivia 8/250': { mode: 'cw', bw: 0.35, step: .01, max: 0.75, see: 3, decoder: 'olivia8_250', about: 'Keyboard chat below the noise: 8 tones in 250 Hz', kind: 'Olivia text' },
  'Olivia 8/500': { mode: 'cw', bw: 0.6, step: .01, max: 1, see: 3, decoder: 'olivia8_500', about: 'Keyboard chat below the noise: 8 tones in 500 Hz', kind: 'Olivia text' },
  'Olivia 16/500': { mode: 'cw', bw: 0.6, step: .01, max: 1, see: 3, decoder: 'olivia16_500', about: 'Keyboard chat below the noise: 16 tones in 500 Hz', kind: 'Olivia text' },
  'Olivia 16/1000': { mode: 'cw', bw: 1.1, step: .01, max: 1.5, see: 3, decoder: 'olivia16_1000', about: 'Keyboard chat below the noise: 16 tones in 1000 Hz', kind: 'Olivia text' },
  'Olivia 32/1000': { mode: 'cw', bw: 1.1, step: .01, max: 1.5, see: 3, decoder: 'olivia32_1000', about: 'Keyboard chat below the noise: 32 tones in 1000 Hz', kind: 'Olivia text' },
  'Contestia 8/250': { mode: 'cw', bw: 0.35, step: .01, max: 0.75, see: 3, decoder: 'contestia8_250', about: 'Like Olivia, twice as fast: 8 tones in 250 Hz', kind: 'Contestia text' },
  'Contestia 8/500': { mode: 'cw', bw: 0.6, step: .01, max: 1, see: 3, decoder: 'contestia8_500', about: 'Like Olivia, twice as fast: 8 tones in 500 Hz', kind: 'Contestia text' },
  'Contestia 16/500': { mode: 'cw', bw: 0.6, step: .01, max: 1, see: 3, decoder: 'contestia16_500', about: 'Like Olivia, twice as fast: 16 tones in 500 Hz', kind: 'Contestia text' },
  'Contestia 16/1000': { mode: 'cw', bw: 1.1, step: .01, max: 1.5, see: 3, decoder: 'contestia16_1000', about: 'Like Olivia, twice as fast: 16 tones in 1000 Hz', kind: 'Contestia text' },
  'Contestia 32/1000': { mode: 'cw', bw: 1.1, step: .01, max: 1.5, see: 3, decoder: 'contestia32_1000', about: 'Like Olivia, twice as fast: 32 tones in 1000 Hz', kind: 'Contestia text' },
  RSID: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'rsid', about: 'Short bursts that say which mode follows, and where', kind: 'mode announcements' },
  MFSK16: { mode: 'cw', bw: .35, step: .01, max: 1, see: 3, decoder: 'mfsk16', about: 'Keyboard chat over long distances, with error correction', kind: 'MFSK text' },
  MFSK32: { mode: 'cw', bw: .6, step: .01, max: 1, see: 3, decoder: 'mfsk32', about: 'The same, twice as fast. Also Shortwave Radiogram', kind: 'MFSK text' },
  'DominoEX 8': { mode: 'cw', bw: .4, step: .01, max: 1, see: 3, decoder: 'dominoex8', about: 'Keyboard chat that forgives drift, slow', kind: 'DominoEX text' },
  'DominoEX 11': { mode: 'cw', bw: .3, step: .01, max: 1, see: 3, decoder: 'dominoex11', about: 'Keyboard chat that forgives drift', kind: 'DominoEX text' },
  'DominoEX 16': { mode: 'cw', bw: .4, step: .01, max: 1, see: 3, decoder: 'dominoex16', about: 'The same, faster', kind: 'DominoEX text' },
  'DominoEX 22': { mode: 'cw', bw: .5, step: .01, max: 1, see: 3, decoder: 'dominoex22', about: 'The same, twice as fast as 11', kind: 'DominoEX text' },
  'THOR 16': { mode: 'cw', bw: .4, step: .01, max: 1, see: 3, decoder: 'thor16', about: 'DominoEX with error correction', kind: 'THOR text' },
  QPSK31: { mode: 'cw', bw: .1, step: .01, max: .3, see: 2.2, decoder: 'qpsk31', about: 'PSK31 with error correction', kind: 'QPSK31 text' },
  QPSK63: { mode: 'cw', bw: .2, step: .01, max: .5, see: 2.2, decoder: 'qpsk63', about: 'PSK63 with error correction', kind: 'QPSK63 text' },
  QPSK125: { mode: 'cw', bw: .3, step: .01, max: .6, see: 2.2, decoder: 'qpsk125', about: 'PSK125 with error correction', kind: 'QPSK125 text' },
  'MT63-500': { mode: 'cw', bw: .6, step: .01, max: 1, see: 3, decoder: 'mt63_500', about: '64 carriers side by side, for messages through fading', kind: 'MT63 text' },
  'MT63-1000': { mode: 'cw', bw: 1.1, step: .01, max: 1.5, see: 3, decoder: 'mt63_1000', about: 'The same, twice as fast', kind: 'MT63 text' },
  'MT63-2000': { mode: 'cw', bw: 2.1, step: .01, max: 2.5, see: 4, decoder: 'mt63_2000', about: 'The same, four times as fast', kind: 'MT63 text' },
  'Throb 1': { mode: 'cw', bw: .12, step: .01, max: 1, see: 2.2, decoder: 'throb1', about: 'Tones that swell and fade, one character a second', kind: 'Throb text' },
  'Throb 2': { mode: 'cw', bw: .12, step: .01, max: 1, see: 2.2, decoder: 'throb2', about: 'Tones that swell and fade, two characters a second', kind: 'Throb text' },
  'Throb 4': { mode: 'cw', bw: .2, step: .01, max: 1, see: 2.2, decoder: 'throb4', about: 'Tones that swell and fade, four characters a second', kind: 'Throb text' },
  'ThrobX 1': { mode: 'cw', bw: .12, step: .01, max: 1, see: 2.2, decoder: 'throbx1', about: 'Throb with more characters, one character a second', kind: 'ThrobX text' },
  'ThrobX 2': { mode: 'cw', bw: .12, step: .01, max: 1, see: 2.2, decoder: 'throbx2', about: 'Throb with more characters, two characters a second', kind: 'ThrobX text' },
  'ThrobX 4': { mode: 'cw', bw: .2, step: .01, max: 1, see: 2.2, decoder: 'throbx4', about: 'Throb with more characters, four characters a second', kind: 'ThrobX text' },
  'Feld Hell': { mode: 'cw', bw: .4, step: .01, max: 1, see: 3, decoder: 'hellfeld', about: 'Letters sent as a picture, to read by eye', kind: 'Hellschreiber' },
  'FM Hell 105': { mode: 'cw', bw: .2, step: .01, max: 1, see: 3, decoder: 'hellfm105', about: 'The same in two tones, narrow', kind: 'Hellschreiber' },
  'FM Hell 245': { mode: 'cw', bw: .4, step: .01, max: 1, see: 3, decoder: 'hellfm245', about: 'The same in two tones', kind: 'Hellschreiber' },
  'Hell 80': { mode: 'cw', bw: .8, step: .01, max: 1, see: 3, decoder: 'hell80', about: 'The same in two tones, twice as fast', kind: 'Hellschreiber' },
  FT8: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'ft8', about: 'Short contacts worldwide', kind: 'FT8 data' },
  FT4: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'ft4', about: 'Like FT8, twice as fast', kind: 'FT4 data' },
  WSPR: { mode: 'usb', bw: 1.8, step: .1, max: 3, see: 3, decoder: 'wspr', about: 'Tiny beacons, every two minutes', kind: 'WSPR beacons' },
  JT65: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'jt65', about: 'Slow, over the longest distances', kind: 'JT65 data' },
  JT9: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'jt9', about: 'Like JT65 in a tenth of the space', kind: 'JT9 data' },
  FST4: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'fst4', about: 'Slow contacts on the lowest bands', kind: 'FST4 data' },
  FST4W: { mode: 'usb', bw: 1.8, step: .1, max: 3, see: 3, decoder: 'fst4w', about: 'Beacons on the lowest bands', kind: 'FST4W beacons' },
  Q65: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'q65', about: 'By way of the moon', kind: 'Q65 data' },
  MSK144: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'msk144', about: 'Off the trails of meteors', kind: 'MSK144 data' },
  'Morse, all': { mode: 'cw', bw: 1, step: 1, max: 2, see: 24, decoder: 'cwskim', about: 'Every Morse signal in 20 kHz', kind: 'Morse', wide: 20 },
  'RTTY, all': { mode: 'cw', bw: 1, step: 1, max: 2, see: 24, decoder: 'rttyskim', about: 'Every teletype signal in 20 kHz', kind: 'RTTY teletype', wide: 20 },
  'PSK31, all': { mode: 'cw', bw: 1, step: .5, max: 2, see: 5, decoder: 'pskskim', about: 'Every PSK31 signal in 4 kHz', kind: 'PSK31 text', wide: 4 },
  'PSK63, all': { mode: 'cw', bw: 1, step: .5, max: 2, see: 5, decoder: 'psk63skim', about: 'Every PSK63 signal in 4 kHz', kind: 'PSK63 text', wide: 4 },
  'Station names': { mode: 'wfm', bw: 180, step: 100, max: 220, decoder: 'rds', heard: true, about: 'Broadcast FM with its name and songs', kind: 'FM broadcast' },
  SSTV: { mode: 'usb', lower: 10_000, bw: 2.8, step: .1, max: 3, see: 3.4, decoder: 'sstv', about: 'Photos from other amateurs', kind: 'SSTV picture' },
  'Weather fax': { mode: 'usb', bw: 2.8, step: .1, max: 3, see: 3.4, decoder: 'fax', about: 'Weather charts for ships', kind: 'weather fax' },
  Meteor: { mode: 'fm', bw: 25, step: 100, max: 25, see: 150, decoder: 'meteor', about: 'Clouds from a satellite passing over', kind: 'weather satellite', wide: 120, waits: 'No picture yet. It begins about a minute after the satellite is heard well, and grows until it is gone.' },
  Elektro: { mode: 'fm', bw: 25, step: 100, max: 25, see: 600, decoder: 'elektro', about: 'The whole Earth, from far out', kind: 'weather satellite', wide: 480, waits: 'No picture yet. Each shows when all of it has arrived, which can take several minutes.' },
  JS8: { mode: 'usb', bw: 3, step: .5, max: 4, see: 4, decoder: 'js8', about: 'Typed conversations, robust like FT8', kind: 'JS8 text' },
  NAVTEX: { mode: 'cw', bw: .4, step: .5, max: 1, see: 3, decoder: 'navtex', about: 'Warnings for ships near the coast', kind: 'NAVTEX' },
  'SITOR-B': { mode: 'cw', bw: .4, step: .5, max: 1, see: 3, decoder: 'sitorb', about: 'The same teletype elsewhere', kind: 'SITOR teletype' },
  DSC: { mode: 'cw', bw: .4, step: .5, max: 1, see: 3, decoder: 'dsc', about: 'Ships calling each other', kind: 'DSC calls' },
  Meshtastic: { mode: 'fm', bw: 25, step: 125, max: 25, see: 520, decoder: 'meshtastic', about: 'Texting without a phone network', kind: 'Meshtastic', wide: 460 },
  MeshCore: { mode: 'fm', bw: 25, step: 12.5, max: 25, see: 160, decoder: 'meshcore', about: 'A similar network with repeaters', kind: 'MeshCore', wide: 220 },
  LoRaWAN: { mode: 'fm', bw: 25, step: 100, max: 25, see: 260, decoder: 'lorawan', about: 'Meters and sensors', kind: 'LoRaWAN', wide: 220 },
  'LoRa APRS': { mode: 'fm', bw: 25, step: 25, max: 25, see: 260, decoder: 'loraaprs', about: 'Amateurs over long distances', kind: 'LoRa APRS', wide: 220 },
  MeshCom: { mode: 'fm', bw: 25, step: 12.5, max: 25, see: 520, decoder: 'meshcom', about: 'Amateurs texting, mostly in Europe', kind: 'MeshCom', wide: 460 },
  FANET: { mode: 'fm', bw: 25, step: 100, max: 25, see: 520, decoder: 'fanet', about: 'Paragliders', kind: 'FANET', wide: 460 },
  Meters: { mode: 'fm', bw: 25, step: 50, max: 25, see: 1200, decoder: 'wmbus', about: 'Water, heat and gas meters', kind: 'meters', wide: 1000 },
  'Balloon MTS01': { mode: 'fm', bw: 12, step: 10, max: 20, decoder: 'mts01', about: 'Weather balloons by Meteosis', kind: 'weather balloon' },
  'Tone calls': { mode: 'fm', bw: 12, step: 5, max: 16, decoder: 'tones', heard: true, about: 'Tones that call one radio', kind: 'FM voice' },
  HFDL: { mode: 'usb', bw: 2.8, step: 1, max: 3, see: 5, decoder: 'hfdl', about: 'Airliners over the ocean', kind: 'HFDL aircraft data' },
  ACARS: { mode: 'am', bw: 9, step: 25, max: 12, decoder: 'acars', about: 'Messages from airliners', kind: 'ACARS aircraft data' },
  VDL2: { mode: 'fm', bw: 16, step: 25, max: 25, see: 60, decoder: 'vdl2', about: 'The same, faster, near airports', kind: 'VDL2 aircraft data' },
  'ADS-B': { mode: 'fm', bw: 25, step: 1000, max: 25, see: 2000, decoder: 'adsb', about: 'Where aircraft are, on 1090 MHz', kind: 'aircraft positions', wide: 1900 },
  UAT: { mode: 'fm', bw: 25, step: 1000, max: 25, see: 1700, decoder: 'uat', about: 'Small aircraft, on 978 MHz', kind: 'aircraft positions', wide: 1600 },
  Alerts: { mode: 'fm', bw: 12, step: 25, max: 16, decoder: 'alerts', heard: true, about: 'Storm warnings from weather radio', kind: 'weather radio' },
  Ships: { mode: 'fm', bw: 20, step: 25, max: 25, see: 48, decoder: 'ais', about: 'Where ships are and where to', kind: 'ship positions' },
  APRS: { mode: 'fm', bw: 12, step: 5, max: 16, decoder: 'aprs', about: 'Places and messages from amateurs', kind: 'APRS packets' },
  Packet: { mode: 'usb', bw: 2.6, step: .1, max: 3, see: 4, decoder: 'packet', about: 'APRS on shortwave', kind: 'packets' },
  Sensors: { mode: 'fm', bw: 25, step: 25, max: 25, see: 260, decoder: 'ism', about: 'Thermometers and tires nearby', kind: 'sensors', wide: 200 },
  'Balloon RS41': { mode: 'fm', bw: 12, step: 10, max: 20, decoder: 'rs41', about: 'Weather balloons by Vaisala', kind: 'weather balloon' },
  'Balloon DFM': { mode: 'fm', bw: 12, step: 10, max: 20, decoder: 'dfm', about: 'Weather balloons by Graw', kind: 'weather balloon' },
  'Balloon M10': { mode: 'fm', bw: 20, step: 10, max: 25, decoder: 'm10', about: 'Weather balloons by Meteomodem', kind: 'weather balloon' },
  'Balloon M20': { mode: 'fm', bw: 20, step: 10, max: 25, decoder: 'm20', about: 'Newer ones by Meteomodem', kind: 'weather balloon' },
} satisfies Record<string, ModeInfo>;
/** A mode as people know it: 'USB', 'FT8', 'D-Star'. The server's own word for a sound is `Mode`. */
export type ModeName = keyof typeof TABLE;
export const MODES: Record<ModeName, ModeInfo> = TABLE;
/** Their names, in the order of the table. */
export const modeNames = keysOf(TABLE);
/** For names that come from a link, a file or what the browser kept. */
export const isMode = (name: unknown): name is ModeName => typeof name === 'string' && Object.hasOwn(MODES, name);

/** Grouped by what someone is after, for the Modes window and a receiver's list. */
export const GROUPS: [string, ModeName[]][] = [
  ['Voice and music', ['USB', 'LSB', 'AM', 'SAM', 'FM', 'WFM', 'Station names']],
  ['Digital voice', ['DMR', 'D-Star', 'Fusion', 'NXDN', 'P25', 'M17', 'FreeDV', 'RADE', 'NORA V2', 'NORA V1', 'Mondrian', 'TETRA']],
  ['Digital broadcasts', ['HD Radio', 'HD Radio 2', 'HD Radio 3', 'HD Radio 4', 'DRM', 'DAB']],
  ['Text by ear and keyboard', ['CW', 'Morse, all', 'PSK31', 'PSK31, all', 'PSK63', 'PSK63, all', 'PSK125', 'QPSK31', 'QPSK63', 'QPSK125', 'RTTY', 'RTTY 450', 'RTTY 85', 'RTTY, all', 'MFSK16', 'MFSK32', 'DominoEX 8', 'DominoEX 11', 'DominoEX 16', 'DominoEX 22', 'THOR 16', 'MT63-500', 'MT63-1000', 'MT63-2000', 'Throb 1', 'Throb 2', 'Throb 4', 'ThrobX 1', 'ThrobX 2', 'ThrobX 4', 'Feld Hell', 'FM Hell 105', 'FM Hell 245', 'Hell 80', 'Olivia 8/250', 'Olivia 8/500', 'Olivia 16/500', 'Olivia 16/1000', 'Olivia 32/1000', 'Contestia 8/250', 'Contestia 8/500', 'Contestia 16/500', 'Contestia 16/1000', 'Contestia 32/1000', 'RSID', 'JS8', 'NAVTEX', 'SITOR-B', 'DSC']],
  ['Weak signals', ['FT8', 'FT4', 'WSPR', 'JT65', 'JT9', 'FST4', 'FST4W', 'Q65', 'MSK144']],
  ['Pictures', ['SSTV', 'Weather fax', 'Meteor', 'Elektro']],
  ['Aircraft', ['HFDL', 'ACARS', 'VDL2', 'ADS-B', 'UAT']],
  ['Places and things', ['Alerts', 'Ships', 'APRS', 'Packet', 'Sensors', 'Balloon RS41', 'Balloon DFM', 'Balloon M10', 'Balloon M20', 'Balloon MTS01', 'Tone calls', 'Meters']],
  ['Small networks', ['Meshtastic', 'MeshCore', 'LoRaWAN', 'LoRa APRS', 'MeshCom', 'FANET']],
];

/** These send letters as a picture, column after column. */
export const isHell = (mode: ModeName): boolean => MODES[mode]?.kind === 'Hellschreiber';
/** Does this mode write text here? Morse can also just be listened to. */
export const reads = (mode: ModeName): boolean => station.decoders.has(MODES[mode].decoder ?? '');
const hears = (mode: ModeName): boolean => station.features.has('digital') && !station.features.has(`without:${MODES[mode].mode}`);
/** Why a mode can't be used here, or undefined. */
export const missing = (mode: ModeName): string | undefined => MODES[mode].digital ? (hears(mode) ? undefined : 'its program is not installed') : MODES[mode].always ? undefined : station.missing.get(MODES[mode].decoder ?? '');
/** Some modes spread over more than a narrow band shows. */
export const tooWide = (mode: ModeName): boolean => (MODES[mode].wide ?? 0) > theBand().hi - theBand().lo;
/** Where a mode is commonly used on this band. */
export const usual = (mode: ModeName): Khz[] => (station.usual.get(MODES[mode].decoder ?? '') ?? []).filter((f) => f >= theBand().lo && f <= theBand().hi);
/** Modes this server can really do. */
export const available = (): ModeName[] => modeNames.filter((m) => MODES[m].digital ? hears(m) : !MODES[m].decoder || MODES[m].always || reads(m));
export const isVoice = (mode: ModeName): boolean => MODES[mode].kind === 'voice' || mode === 'FM' || !!MODES[mode].digital;

/** What the server is told. Amateurs send pictures, like voices, on the lower sideband below 10 MHz. */
export const kindOf = ({ mode, f }: { mode: ModeName, f: Khz }): Mode => f < (MODES[mode].lower ?? 0) ? 'lsb' : MODES[mode].mode;
/** Amateurs talk on the lower side below 10 MHz, but not around 5.3 MHz. */
const isLowerSide = (f: Khz): boolean => f < 10000 && !(f >= 5300 && f < 5410);
/** Digital voice that is sent through the sideband of a radio. */
const BESIDE = new Set<Mode>(['freedv', 'rade', 'nora', 'nora1', 'mondrian']);
/** Edges of what is heard, in kilohertz on the band. */
export function pass({ mode, f, bw }: { mode: ModeName, f: Khz, bw: Khz }): [Khz, Khz] {
  const kind = kindOf({ mode, f });
  if (kind === 'lsb') return [f - bw, f - .1];
  // RADE is on the upper side everywhere since FreeDV 3, and so are those by N4IP.
  if (BESIDE.has(kind)) return kind === 'freedv' && isLowerSide(f) ? [f - bw, f - .2] : [f + .2, f + bw];
  if (kind === 'usb') return [f + .1, f + bw];
  return [f - bw / 2, f + bw / 2];
}
export const oneSided = (mode: ModeName): boolean => MODES[mode].mode === 'usb' || MODES[mode].mode === 'lsb' || BESIDE.has(MODES[mode].mode);
/** The narrowest filter the server accepts is 50 Hz. */
export const narrowest = (mode: ModeName): Khz => Math.max(oneSided(mode) ? .3 : .06, MODES[mode].max * .1);

/** The mode a signal should open in, or null when nobody knows. */
export function modeFor(signal: { mode?: string | null, decoder?: string | null }): ModeName | null {
  const byDecoder = modeNames.find((m) => signal.decoder && MODES[m].decoder === signal.decoder);
  if (byDecoder) return byDecoder;
  const name = signal.mode?.toUpperCase();
  return isMode(name) ? name : modeNames.find((m) => MODES[m].digital && MODES[m].mode === signal.mode) ?? null;
}
