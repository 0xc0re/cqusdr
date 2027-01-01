// Other words that people would look for in the settings, by the name of a row or a page, and the pictures of the pages.
export const ALSO: Record<string, string> = {
  'Sign in': 'log login password key account', 'Sign out': 'log logout account',
  Look: 'appearance dark light mode color theme display style', Colors: 'waterfall palette dark ramp mode', Windows: 'theme frame skin dark mode enlightenment border',
  'Brightness and contrast': 'dark light gamma levels', 'Quiet background': 'noise static level floor dark auto', 'Fade steady lines': 'noise reduction hum interference birdies', 'Words on the waterfall': 'text labels messages', 'Signal line in color': 'spectrum', 'Waterfall in 3D': 'landscape relief three dimensions webgl', 'Where others listen': 'people markers',
  'Sound and captions': 'audio mute subtitles', Volume: 'sound loud quiet mute audio', 'Even loudness': 'agc level volume sound', 'Save mobile data': 'bandwidth internet slow traffic', 'Show captions': 'subtitles text speech closed cc', 'Several lines instead of one': 'subtitles transcript',
  Notifications: 'alerts tell me push', 'A bookmark is on the air': 'net notify', 'My call sign is heard': 'callsign notify', 'A call sign I watch for is heard': 'callsign watchlist dx notify', 'Weather and emergency alerts': 'storm notify',
  'What is new': 'version changelog release update about', Station: 'title name', Name: 'title rename', 'Call sign': 'callsign license', 'Grid square': 'location position locator maidenhead', 'Part of the world': 'region country itu', 'Bookmarks for everyone': 'import repeaters', Repeaters: 'import csv chirp', 'Shortwave guide': 'import eibi schedule',
  Listeners: 'users visitors', 'Anyone can change the band': 'vote permission', Chat: 'messages talk', 'Captions and nets': 'speech whisper transcription', 'Captions of amateurs for everyone': 'privacy speech', 'Write captions': 'speech whisper transcription', 'Listening now': 'users visitors block kick ban', 'Owners and helpers': 'password users accounts admin key login', 'Pass-phrase': 'password key', 'What helpers did': 'audit moderator actions',
  'Listeners at once': 'limit maximum users', 'Receivers for each': 'limit maximum', 'How long visitors stay': 'limit time', 'Robots and countries': 'bots country block ban crawler', 'Turn programs away': 'bots crawler',
  'Radios and bands': 'sdr receiver frequency', 'In use': 'radio switch off on', 'Gain, antenna and filters': 'rf agc', 'When nobody listens': 'schedule plan idle', 'Add a band': 'frequency new', 'Find radios': 'usb scan sdr', 'Bring in bands from OpenWebRX': 'import', Kind: 'airspy hackrf rtl sdrplay stick model', 'Its program': 'soapy driver rtl_tcp serial number start', 'Below 24 MHz': 'shortwave hf direct sampling upconverter v3 v4 blog stick rtl-sdr', 'Bias tee': 'voltage amplifier lna preamp power antenna bias-t', 'Only for me': 'private hide band',
  'Opens with': 'default frequency start', 'Record what is said': 'recorder recording voice', 'Weather balloons': 'radiosonde sonde', 'Sample rate, center and gain': 'bandwidth', 'Sample rate': 'bandwidth width', 'Frequency correction': 'ppm offset calibration', 'Block FM and AM broadcast': 'filter notch',
  'Always decode': 'decoder ft8 background modes digital', Connections: 'integration', PSKReporter: 'spots report upload', WSPRnet: 'spots report upload', 'APRS-IS': 'igate gateway report upload', SondeHub: 'balloon report upload', 'HamDV map': 'nora mondrian freedv reporter report upload',
  'WSJT-X, loggers and other programs': 'hamlib rigctl cat fldigi rtl_tcp', 'Tune a receiver': 'hamlib rigctl cat', 'Raw signal': 'rtl_tcp iq', 'Live sound': 'stream vlc audio', 'Home automation by MQTT': 'home assistant broker', Password: 'pass-phrase mqtt', 'Listen from elsewhere': 'openwebrx kiwisdr kiwi websdr sdr remote receivers diversity another station places beside best blend map never use block https', 'Address and proxy': 'domain url web https caddy nginx reverse',
  'What is kept': 'disk space storage history cache retention privacy delete', 'Time machine': 'history buffer memory rewind', Messages: 'history log decoded', 'Who was heard': 'history log heard', 'Pictures and charts': 'gallery images sstv', Recordings: 'audio voice', 'Clear now': 'delete forget erase history cache', 'All of it': 'clear delete everything', 'Settings in one file': 'backup export restore copy download save move keys',
};
const PLAIN = (words: string): string => words.toLowerCase().replaceAll('colour', 'color').replace(/(\d)\s+(?=(m|cm|mhz|gb)\b)/g, '$1');
// People write whole wishes, such as "turn off the chat".
const FILLERS = new Set('a an the my of to in on off turn switch set change enable disable how do i is'.split(' '));
/** Tells whether a text has all of what was typed, at the beginnings of its words. Longer ones may also be inside a word, or a plural. */
export function matcher(typed: string): (words: string) => boolean {
  const all = PLAIN(typed).split(/[\s,.?]+/).filter(Boolean), few = all.filter((w) => !FILLERS.has(w));
  return (words) => {
    const text = ` ${PLAIN(words).replace(/[^\p{L}\p{N}]+/gu, ' ')} ${PLAIN(words)}`;
    return (few.length ? few : all).every((w) => text.includes(` ${w}`) || w.length > 3 && (text.includes(w) || text.includes(` ${w.replace(/s$/, '')}`)));
  };
}
export const ICONS: Record<string, string> = {
  overview: '<path d="M2.500 10.500H6l2-5.500 4 10 2-4.500h3.500"/>', station: '<path d="M10 8v9M6.500 17h7M6.500 10.500a5 5 0 010-6M13.500 10.500a5 5 0 000-6"/><circle cx="10" cy="7.500" r="1"/>',
  listeners: '<circle cx="7.500" cy="7" r="2.700"/><path d="M2.500 16c.5-3 2.500-4.500 5-4.500s4.500 1.500 5 4.500M13 4.800a2.700 2.700 0 010 4.600M14.500 11.800c1.600.6 2.700 2 3 4.200"/>',
  radios: '<rect x="3" y="7" width="14" height="9" rx="1.500"/><path d="M5 7l9-4M6 10.500h4M6 13h4"/><circle cx="13.500" cy="11.700" r="1.500"/>', decode: '<path d="M4 5.500h12M4 10h8M4 14.500h10"/>',
  links: '<path d="M7 3v4M13 3v4M5 7h10v3a5 5 0 01-10 0zM10 15v3"/>', kept: '<path d="M3.500 6.500h13V16h-13zM2.500 3.500h15v3h-15zM8 10h4"/>',
  look: '<circle cx="10" cy="10" r="7"/><path d="M10 3v14M10 6.500h5.800M10 10h7M10 13.500h5.800"/>', sound: '<path d="M4 8v4h3l4 3V5L7 8zM14 7.500c1.200 1.500 1.200 3.500 0 5"/>',
  notify: '<path d="M5.500 14V9a4.500 4.500 0 019 0v5l1.500 1.500H4zM8.500 17.500h3"/>', out: '<path d="M8 3h8v14H8M3 10h8M8 7l3 3-3 3"/>', eye: '<path d="M2.500 10s3-5 7.500-5 7.500 5 7.500 5-3 5-7.500 5-7.500-5-7.500-5z"/><circle cx="10" cy="10" r="2"/>',
};
