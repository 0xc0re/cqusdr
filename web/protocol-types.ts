// Made from the types of the server by crates/server/src/page_types.rs. Don't change it by hand:
// CQ_WRITE_TYPES=1 tools/capped.sh cargo test -p cq-server --lib page_types
//
// Frequencies are in hertz here, and the page counts in kilohertz. Times that end with _ms are
// milliseconds since 1970, and those with _s seconds.

/** Numbers the page has to share with the server, as types: `const HEADER: FrameHeaderBytes = 20`. */
export type ProtocolVersion = 11;
export type FrameHeaderBytes = 20;
export type TraceColumns = 24;
export type MostTraces = 32;
export type DbFloor = -140;
export type DbScale = 1.7;
/** The station itself among the places a receiver is heard from. */
export type Ours = 'ours';
/** The first byte of a binary frame, by what the page calls it. */
export type FrameKinds = { spectrum: 1; audio: 2; closeUp: 3; trace: 4; };

/** What each route takes and gives if all goes well: `Api['GET /api/map']['answer']`. Null is a request
 *  without a body, or an answer without one. What goes wrong is told in plain words. */
export type Api = {
  'GET /api/always': { body: null; answer: Array<AlwaysOn> };
  'GET /api/map': { body: null; answer: MapAnswer };
  'GET /api/markers': { body: null; answer: Array<Marker> };
  'POST /api/markers': { body: MarkersChange; answer: Array<Marker> };
  'POST /api/markers/import': { body: Upload; answer: MarkersImported };
  'GET /api/guide': { body: null; answer: Array<GuideProgram> };
  'POST /api/guide': { body: Upload; answer: GuideImported };
  'GET /api/bookmarks': { body: null; answer: Array<Bookmark> };
  'POST /api/bookmarks': { body: BookmarksChange; answer: Array<Bookmark> };
  'POST /api/bookmarks/import': { body: Upload; answer: BookmarksImported };
  'POST /api/bookmarks/repeaters': { body: Upload; answer: RepeatersPreview };
  'GET /api/gallery': { body: null; answer: GalleryAnswer };
  'POST /api/gallery': { body: GalleryChange; answer: null };
  'GET /api/heard': { body: null; answer: HeardAnswer };
  'POST /api/heard': { body: HeardChange; answer: HeardForgotten };
  'GET /api/elsewhere': { body: null; answer: ElsewhereAnswer };
  'PUT /api/elsewhere': { body: ElsewhereChange; answer: ElsewhereAnswer };
  'POST /api/elsewhere/map': { body: MapBand; answer: MapReceivers };
  'GET /api/elsewhere/visitors': { body: null; answer: ElsewhereGuests };
  'PUT /api/elsewhere/visitors': { body: ElsewhereGuests; answer: ElsewhereGuests };
  'GET /api/elsewhere/never': { body: null; answer: ElsewhereNever };
  'PUT /api/elsewhere/never': { body: ElsewhereNever; answer: ElsewhereNever };
  'POST /api/sign-in': { body: SignIn; answer: null };
  'POST /api/sign-out': { body: null; answer: null };
  'GET /api/radios': { body: null; answer: RadiosAnswer };
  'PUT /api/radios': { body: RadiosChange; answer: RadiosAnswer };
  'POST /api/radios/import': { body: Upload; answer: RadiosImport };
  'GET /api/radios/find': { body: null; answer: RadioSearch };
  'POST /api/radios/find': { body: RadioLook; answer: RadioSearch };
  'GET /api/radios/program': { body: null; answer: { [key in string]: ProgramSeen } };
  'POST /api/radios/program': { body: ProgramRestart; answer: { [key in string]: ProgramSeen } };
  'GET /api/overview': { body: null; answer: OverviewAnswer };
  'GET /api/changes': { body: null; answer: Changes };
  'POST /api/check': { body: { [key in string]: null }; answer: CheckReport };
  'GET /api/station': { body: null; answer: StationAnswer };
  'PATCH /api/station': { body: PartChange; answer: StationAnswer };
  'PUT /api/station/secrets': { body: NewSecrets; answer: StationAnswer };
  'GET /api/options': { body: null; answer: OptionsAnswer };
  'PUT /api/options': { body: OptionsChange; answer: OptionsAnswer };
  'GET /api/kept': { body: null; answer: KeptAnswer };
  'PUT /api/kept': { body: KeptChange; answer: KeptAnswer };
  'POST /api/kept': { body: KeptClear; answer: KeptAnswer };
  'GET /api/listeners': { body: null; answer: ListenersAnswer };
  'POST /api/listeners': { body: ListenersChange; answer: ListenersAnswer };
  'GET /api/people': { body: null; answer: PeopleAnswer };
  'POST /api/people': { body: PeopleChange; answer: PeopleAnswer };
  'GET /api/deeds': { body: null; answer: DeedsAnswer };
  'GET /api/door': { body: null; answer: DoorAnswer };
  'PATCH /api/door': { body: PartChange; answer: DoorAnswer };
  'POST /api/door/countries': { body: Upload; answer: DoorAnswer };
  'GET /api/links': { body: null; answer: LinksAnswer };
  'POST /api/links': { body: LinksChange; answer: LinksAnswer };
  'GET /api/links/follow': { body: null; answer: LinksState };
  'GET /api/themes': { body: null; answer: Array<ThemeOffer> };
  'POST /api/themes': { body: Upload; answer: ThemeUploaded };
  'DELETE /api/themes/{slug}': { body: null; answer: Array<ThemeOffer> };
};

export type AlwaysOn = { decoder: string, freq_hz: Hz };

/** A place in the raw signal, counted in samples since its [`Epoch`] began. This
 *  is the only clock the parts share: spectrum, audio, text and the time machine
 *  all refer to it. */
export type At = {
  /** A new, higher number each time the band (center or sample rate) changes. No
   *  two radios share one. */
  epoch: number;
  sample: number;
};

export type Band = {
  id: string;
  name: string;
  low_hz: Hz;
  high_hz: Hz;
  center_hz: Hz;
  rate: number;
  /** Named parts of the band, such as "Morse", by their lower edge. */
  segments: Array<[Hz, string]>;
  /** What to open on a first visit. Up to the browser when empty. */
  opens_with: [Hz, Mode] | null;
  /** Visitors can't ask for it. */
  owner_only: boolean;
  /** A radio is there now, so whoever picks it gets it at once and moves nobody. */
  on: boolean;
};

/** A band a radio can be put on, and what the server does there. */
export type BandProfile = {
  id: string;
  name: string;
  low_hz: Hz;
  high_hz: Hz;
  center_hz: Hz;
  rate: number;
  /** Only the owner may put the radio here, and only the owner sees the button. */
  owner_only: boolean;
  /** What a first-time listener hears. The strongest signals when left out. */
  opens_with?: [Hz, Mode];
  /** When it has to differ from the radio's own. */
  gain?: number;
  /** Where each named part begins. When left out they come from the band plan; an empty list
   *  stays empty. */
  segments?: Array<[Hz, string]>;
  /** Text decoders that always run while the radio is here, with the
   *  frequency to tune each to. */
  background: Array<[string, Hz]>;
  /** Where each transmission is recorded for the owner, and in which mode. */
  recorders?: Array<[Hz, Mode]>;
};

export type Bookmark = {
  name: string;
  freq_hz: Hz;
  /** As the page calls it: "LSB", "FT8". */
  mode: string;
  /** How far from the station it is sent, for repeaters. */
  km?: number;
  folder?: string;
  note?: string;
};

export type BookmarkEdit = { was: Bookmark, now: Bookmark };

/** What one page wants changed. It says so for each, so that two open pages can't undo each other's work. */
export type BookmarksChange = { add?: Array<Bookmark>, remove?: Array<Bookmark>, edit?: Array<BookmarkEdit> };

export type BookmarksImported = { bookmarks: Array<Bookmark>, new: number, left_out: number };

/** What the programs here can look for. */
export type CanLook = {
  /** RTL-SDR. */
  sticks: boolean;
  others: boolean;
};

export type Changes = { version: string, parts: Array<ChangesPart> };

/** A paragraph, or one entry of a list. */
export type ChangesPart = { entry: boolean, text: string };

export type ChatLine = {
  id: number;
  name: string;
  text: string;
  at_ms: number;
  /** Really written by the owner, whatever the name says. */
  owner: boolean;
};

export type CheckLine = { state: CheckState, what: string, why: string, todo?: string };

export type CheckReport = { lines: Array<CheckLine> };

export type CheckState = "ok" | "missing" | "wrong" | "skipped";

/** How much help the listener wants. Percentages, 0 to 100. All zero with
 *  `whistle` off is exactly what was received. */
export type Clarity = { noise: number, tone: number, level: number, whistle: boolean };

export type ClientMsg =
  | { "type": "hello", protocol: number }
  | { "type": "open", id: number, spec: RxSpec, decoder?: string | null }
  | { "type": "change", id: number, spec: RxSpec }
  | { "type": "close", id: number }
  | { "type": "view", low_hz: Hz, high_hz: Hz, columns: number }
  | {
      "type": "traces";
      serial: number;
      /** At most [`MOST_TRACES`]. */
      spots: Array<TraceSpot>;
    }
  | { "type": "seek", seconds_ago: number }
  | { "type": "pause", on: boolean }
  | { "type": "again", id: number, seconds: number }
  | { "type": "ask_band", band: string }
  | { "type": "vote", ask: number, yes: boolean }
  | { "type": "search", query: string }
  | { "type": "say", name: string, text: string }
  | { "type": "unsay", line: number }
  | {
      "type": "elsewhere";
      id: number;
      /** Ids from the owner's list, never addresses. None ends it. */
      places: Array<string>;
      play: Play;
      /** Hear just this one for now, [`OURS`] or one of `places`, whatever `play` says. */
      only?: string | null;
      /** Someone pressed "Still listening", so the time until it ends by itself starts
       *  again. A page never says this on its own. */
      still_here?: boolean;
    };

/** Some minutes after sunrise or sunset where the station is, or before. */
export type Daylight = { sun: SunEdge, offset: number };

/** One result. `at` is when it was sent, so it can be placed on the waterfall
 *  and found again in the time machine. */
export type Decoded = {
  decoder: string;
  at: At;
  freq_hz: Hz;
  snr_db: number | null;
  /** How far its frequency moved while it was sent, in hertz, if measured. */
  drift?: Hz;
  topic: Topic;
  payload: Payload;
};

/** A text decoder for the Modes window. */
export type DecoderOffer = {
  id: string;
  name: string;
  about: string;
  /** Where it is commonly used, as dial frequencies in hertz. */
  usual: Array<Hz>;
  /** Why it can't be used on this station, if it can't. */
  unavailable: string | null;
};

export type Deed = {
  /** The last time, if it was more than once. */
  at_ms: number;
  who: string;
  kind: DeedKind;
  what: string;
  times: number;
};

export type DeedKind = "ended" | "blocked" | "unsaid" | "let_in" | "band" | "bookmarks" | "other";

export type DeedsAnswer = {
  /** The newest first. */
  deeds: Array<Deed>;
  /** How long they are kept. */
  days: number;
  /** And how many at most. */
  most: number;
};

/** What the settings page is told. */
export type DoorAnswer = { rules: DoorRules, list: DoorCountries | null, you: DoorYou, now_ms: number };

/** The list of countries that is in use. */
export type DoorCountries = {
  /** Written like 20260131. */
  day: number;
  entries: number;
  codes: Array<string>;
};

export type DoorRules = {
  /** How long a visitor may listen in one go. 0 is as long as they like. */
  listen_s: number;
  /** Before they can come back after that. */
  pause_s: number;
  /** How long a page stays connected that nobody touches. 0 is for ever. */
  idle_s: number;
  /** Turn away what never loads the page or doesn't behave like it. */
  robots: boolean;
  which: DoorWhich;
  countries: Array<string>;
  /** Networks no country rule is about. */
  always: Array<string>;
};

export type DoorWhich = "everyone" | "except" | "only";

/** Where whoever asks comes from. */
export type DoorYou = {
  network: string;
  /** On this computer or in a network at home, so no country rule is about them. */
  near: boolean;
  country: string | null;
};

export type ElsewhereAbout = {
  /** From and to of everything it can be set to. Null if it isn't known. */
  hears: Array<[Hz, Hz]> | null;
  seen: ElsewhereSeen | null;
  /** It is in use, left alone now, or never to be used. */
  taken: boolean;
};

export type ElsewhereAnswer = {
  revision: number;
  /** As many places as the list can hold. */
  most: number;
  /** As many as one receiver can be heard from at once. */
  most_at_once: number;
  /** Whether this station could connect to any. */
  there: boolean;
  places: Array<ElsewherePlace>;
  /** What is known of some of them, by their id. */
  bands: { [key in string]: ElsewhereAbout };
  /** One of them is being asked right now. */
  asking: boolean;
};

export type ElsewhereChange = { revision: number, places: Array<ElsewherePlaceWritten> };

/** As the page has it. */
export type ElsewhereGuests = { revision: number, open: boolean, shared: Array<string> };

/** As the page has it. */
export type ElsewhereNever = { revision: number, hosts: Array<string> };

export type ElsewherePlace = {
  /** Small letters, digits and hyphens, given once and kept when the name changes. Never
   *  [`OURS`]. Empty from the page for a new one. */
  id: string;
  /** What the owner calls it. */
  name: string;
  kind: ReceiverKind;
  /** See [`Address`]. Until [`List::check`] it may also be a whole address as a browser
   *  shows it, and a port in there counts more than the one below. */
  host: string;
  port: number;
  /** Over https. */
  secure?: boolean;
};

/** A [`Place`] as the page or a person writes it. What is usual may be left out. */
export type ElsewherePlaceWritten = { id?: string, name: string, kind?: ReceiverKind, host: string, port?: number | null, secure?: boolean };

/** What it received when we were last there. */
export type ElsewhereSeen = { low_hz: Hz, high_hz: Hz, ago_s: number };

/** A stretch of time in which center frequency and sample rate stay the same. */
export type Epoch = {
  id: number;
  center_hz: Hz;
  rate: number;
  /** Milliseconds since 1970 at sample zero. */
  started_ms: number;
};

export type FrameHeader = { kind: FrameKind, codec: number, count: number, stream: number, at: At };

export type FrameKind = FrameKinds[keyof FrameKinds];

export type GalleryAnswer = {
  items: Array<GalleryItem>;
  /** Whether there are older ones. */
  more: boolean;
  /** Only for the owner. */
  room: GalleryRoom | null;
};

export type GalleryChange = { remove: Array<number> };

/** What everyone who may see an [`Item`] is told of it. */
export type GalleryItem = {
  id: number;
  kind: GalleryKind;
  decoder: string;
  freq_hz: Hz;
  mode: Mode | null;
  at_ms: number;
  seconds: number;
  /** Of a picture, or 0. */
  width: number;
  height: number;
  bytes: number;
};

export type GalleryKind = "picture" | "recording";

/** In bytes. */
export type GalleryRoom = {
  used: number;
  limit: number;
  /** How long everything stays, if one number says it. */
  days: number | null;
};

/** What the owner sees of someone who is here, and with a shorter address a helper. */
export type Guest = {
  id: number;
  address: string;
  since_ms: number;
  /** Someone who signed in, whom nobody can send away. */
  owner: boolean;
  /** Who that is, for someone the owner added. */
  name: string | null;
  rank: Rank;
  /** Only for the owner, and only if the list of countries knows it. */
  country?: string;
};

export type GuideImported = {
  /** How many. */
  programs: number;
};

/** One program: who sends when, for whom. */
export type GuideProgram = {
  name: string;
  freq_hz: Hz;
  /** Minutes after midnight UTC. Ends before it starts when it goes on past midnight. */
  from: number;
  to: number;
  /** Bit 0 for Monday. */
  days: number;
  mode: string;
  language: string;
  target: string;
};

/** See [`read`] for what the fields mean. */
export type HeardAnswer = {
  volume: number;
  now: number;
  since: number;
  bands: Array<[string, string]>;
  decoders: Array<string>;
  heard: Array<[after: number, during: number, band: number, decoder: number, hz: Hz, who: string, times: number, best_db: number | null, place: [lat: number, lon: number, radius_km: number] | null]>;
  on: Array<[from: number, to: number, radio: number, band: number]>;
};

export type HeardChange = { "do": "forget" };

export type HeardForgotten = { forgotten: boolean };

/** How TypeScript names a frequency, or a part of the spectrum, in hertz. Any plain number can
 *  become one, but none in kilohertz that is marked as such. */
export type Hz = number & { readonly unit?: 'Hz' };

/** What the station keeps, as the page shows it. */
export type KeptAnswer = {
  kinds: Array<KeptItem>;
  /** Bytes. */
  disk_free: number | null;
};

export type KeptChange = { id: KeptKind, was: string, now: string };

export type KeptChoice = { value: string, name: string };

export type KeptClear = { clear: Array<KeptKind> };

export type KeptItem = {
  id: KeptKind;
  keep: string;
  choices: Array<KeptChoice>;
  items: number | null;
  bytes: number | null;
  /** How far back someone can go now. */
  reaches_s: number | null;
  /** Whether another choice only counts after a restart. */
  restart: boolean;
};

export type KeptKind = "history" | "messages" | "heard" | "pictures" | "recordings";

/** A [`Block`] as the page is told of it. */
export type KeptOut = {
  /** Null for good. */
  until_ms: number | null;
  /** The helper who did it. */
  by?: string;
  /** For a helper, who can take this one back: what to call it. */
  id?: string;
};

export type KnownSecrets = { aprs_passcode: boolean, mqtt_password: boolean };

export type Lasting = { for_s: number } & ({ "kind": "radio", radio: string, name: string } | { "kind": "program", radio: string, band: string, decoders: Array<string> } | { "kind": "failing", radio: string, band: string, decoders: Array<string> } | { "kind": "captions" } | { "kind": "report", site: string } | { "kind": "gallery" } | { "kind": "disk", free: number } | { "kind": "busy", radio: string, name: string, band: string, lost_s: number } | { "kind": "proxy" });

export type Level = {
  id: number;
  /** Strength in the passband above the noise, in dB. */
  snr_db: number;
  /** Someone is transmitting, by the same measure that silences quiet gaps. */
  active: boolean;
};

/** What is null is switched off. */
export type LinksAnswer = { control: LinksPort | null, raw: LinksPort | null, sound: LinksSound | null, state: LinksState };

export type LinksChange =
  | { "do": "choose", id: string, seen: number, spec: RxSpec }
  | { "do": "release", id: string }
  | { "do": "new_token" };

/** The receiver that other programs steer and hear. */
export type LinksChosen = {
  /** Made up by the page that has the receiver. */
  id: string;
  spec: RxSpec;
};

export type LinksPort = { at: string, used: number } | { trouble: string };

/** The part of `config.toml` about this. */
export type LinksSettings = { control: string | null, raw: string | null, sound: boolean };

export type LinksSound = { token: string, used: number };

export type LinksState = {
  chosen: LinksChosen | null;
  /** Goes up when a program changes something, so that a page can't undo it
   *  with settings from before. */
  steered: number;
};

export type ListenersAnswer = {
  here: Array<Guest>;
  /** Each with its network, or for a helper the beginning of that. */
  blocked: Array<[string, KeptOut]>;
};

export type ListenersChange =
  | { "do": "send_away", id: number, hours?: number | null }
  | { "do": "allow", network: string }
  | { "do": "let_in", id: string };

export type MadeKey = { name: string, key: string };

/** What there is to draw besides the world. */
export type MapAnswer = {
  /** The big square the station is in. */
  grid: string | null;
  /** The version of each square there is a finer map of, by its name. */
  detail: { [key in string]: string };
  /** The version of the markers. Null while there are none. */
  markers: string | null;
};

export type MapBand = { low_hz: Hz, high_hz: Hz };

export type MapList = {
  id: MapSource;
  name: string;
  link: string;
  /** Null if there is no copy. */
  at_ms: number | null;
  state: MapListState;
  /** What came of the last request, if that failed. */
  why?: string;
  /** When the site may be asked again, if not now. */
  again_ms?: number;
};

/** How it is with one list. */
export type MapListState = "good" | "old" | "missing" | "later" | "never";

export type MapReceiver = {
  id: string;
  name: string;
  kind: ReceiverKind;
  lat: number;
  lon: number;
  host: string;
  port: number;
  secure: boolean;
  link: string;
  free: number | null;
  most: number | null;
  note: string;
  /** It is on the owner's list, and has its name from there. */
  kept: boolean;
  /** Whether it receives this band now, as far as that is known without asking it. */
  on_band?: boolean;
};

export type MapReceivers = { low_hz: Hz, high_hz: Hz, now_ms: number, lists: Array<MapList>, places: Array<MapReceiver> };

/** Who publishes a list. */
export type MapSource = "receiverbook" | "linkfanel";

export type Marker = {
  /** Never used again for another one. The page leaves it out for a new one. */
  id: number;
  name: string;
  kind: MarkerKind;
  lat: number;
  lon: number;
  note?: string;
  /** Its own page. Nothing is loaded from there until somebody opens it. */
  link?: string;
  /** When a file last named it. The owner's own have none and stay. */
  from_file_ms?: number;
};

export type MarkerKind = "repeater" | "club" | "tower" | "home" | "receiver" | "place";

export type MarkersChange = {
  /** Without an id they are new. */
  put?: Array<Omit<Marker, 'id'> & Partial<Pick<Marker, 'id'>>>;
  remove?: Array<number>;
  /** All that came from files. */
  remove_from_files?: boolean;
};

export type MarkersImported = {
  new: number;
  /** Those there already. */
  known: number;
  /** Those without a name or a place. */
  left_out: number;
  /** More than there is room for. */
  too_many: number;
};

export type Mode =
  | "usb"
  | "lsb"
  | "cw"
  | "am"
  | "sam"
  | "fm"
  | "wfm"
  | "dmr"
  | "dstar"
  | "ysf"
  | "nxdn"
  | "p25"
  | "m17"
  | "freedv"
  | "rade"
  | "nora"
  | "nora1"
  | "mondrian"
  | "tetra"
  | "hd1"
  | "hd2"
  | "hd3"
  | "hd4"
  | "drm"
  | "dab";

/** How much visitors may have at once. What else limits them stays in the file. */
export type MostAtOnce = {
  listeners: number;
  /** For each of them. */
  receivers: number;
};

/** A net everyone may read along with. Without a time it is always public. */
export type Net = {
  name: string;
  freq_hz: Hz;
  /** Nets move a little when someone else is on their frequency. */
  within_hz: Hz;
  /** Without one, what amateurs use at that frequency. */
  mode: Mode | null;
  /** Start in minutes after midnight UTC, and how long it lasts. */
  starts_min: number | null;
  minutes: number;
  /** Days of the week in UTC, 1 for Monday. Empty means every day. */
  days: Array<number>;
};

/** New secrets. What is left out stays, and what is empty is forgotten. */
export type NewSecrets = { aprs_passcode?: string | null, mqtt_password?: string | null };

export type Options = {
  /** Whether listeners can write to each other. */
  chat: boolean;
  /** Where a whisper.cpp server listens, for captions. */
  speech: string | null;
  nets: Array<Net>;
  links: LinksSettings;
  trusted_proxies: Array<string>;
  origins: Array<string>;
  limits: MostAtOnce;
};

export type OptionsAnswer = {
  options: Options;
  /** What is wrong in the file. */
  mistake: string | null;
  /** Whether the file says something else than what counts now. */
  restart: boolean;
  /** Whether captions work. Null where nobody set them up. */
  captions: boolean | null;
  /** Whoever started the server chose this one, so the page can only show it. */
  speech_given: string | null;
  /** The proxy on the list that this request came through. */
  through: string | null;
  /** A proxy that isn't on the list and seems to be one. */
  unlisted: string | null;
};

/** One setting: what it was on the page that changes it, and what it is to be. */
export type OptionsChange =
  | { "set": "chat", was: boolean, now: boolean }
  | { "set": "speech", was: string | null, now: string | null }
  | { "set": "control", was: string | null, now: string | null }
  | { "set": "raw", was: string | null, now: string | null }
  | { "set": "sound", was: boolean, now: boolean }
  | {
      "set": "net";
      was: (Pick<Net, 'name' | 'freq_hz'> & Partial<Net>) | null;
      now: (Pick<Net, 'name' | 'freq_hz'> & Partial<Net>) | null;
      /** Where one that comes goes in the list. Left out, it is the last. */
      at?: number | null;
    }
  | { "set": "trusted_proxies", was: Array<string>, now: Array<string> }
  | { "set": "origins", was: Array<string>, now: Array<string> }
  | { "set": "limits", was: MostAtOnce, now: MostAtOnce };

/** All there is to tell. Sizes are in bytes. */
export type OverviewAnswer = {
  version: string;
  commit: string | null;
  built_ms: number | null;
  /** Whether it is the published Docker image, which has few programs. */
  ready_made: boolean;
  now_ms: number;
  /** When the server was started. */
  since_ms: number;
  needs: Array<Lasting>;
  radios: Array<RadioNow>;
  visitors: number;
  /** Decoders that run all the time, on the bands that are on. */
  at_work: Array<string>;
  /** What was decoded, by band and decoder: how often, and when last. */
  found: { [band in string]: { [decoder in string]: [count: number, last_ms: number] } };
  /** Whether they work. Null where nobody set them up. */
  captions: boolean | null;
  /** False for recordings. */
  on_air: boolean;
  reports: Array<ReportSite>;
  gallery: OverviewGallery;
  disk_free: number | null;
  /** How many processor cores the radios keep busy, all together. */
  busy: number;
  memory: number | null;
};

export type OverviewGallery = { used: number, limit: number };

/** Some fields of the station, by what they were on the page that changes them and what
 *  they are to be. */
export type PartChange = { was: Record<string, unknown>, now: Record<string, unknown> };

export type Payload =
  | { "type": "stream", text: string }
  | {
      "type": "message";
      text: string;
      from: string | null;
      to: string | null;
      /** Only a position that was really received or a grid square. */
      position: Position | null;
    }
  | { "type": "words", words: Array<Word>, draft?: boolean }
  | { "type": "picture", id: number, width: number, line: number, rgb: Array<number> };

export type PeopleAnswer = {
  people: Array<Person>;
  /** A new pass-phrase the server made up, which is shown this once. */
  made: MadeKey | null;
};

/** What the owner's page can ask for. Without a `key` the server makes one up. */
export type PeopleChange =
  | { "do": "add", name: string, rank: Rank, key?: string | null }
  | { "do": "new_key", id: number, key?: string | null }
  | { "do": "set_rank", id: number, rank: Rank }
  | { "do": "set_right", id: number, right: Right, may: boolean }
  | { "do": "remove", id: number };

/** A [`Person`] without what is secret. */
export type Person = {
  id: number;
  name: string;
  rank: Rank;
  since_ms: number;
  /** Signed in and connected now. */
  here: boolean;
  /** What a helper may not do. */
  without: Array<Right>;
};

/** One place in [`ServerMsg::Elsewhere`]. */
export type PlaceNow = {
  /** [`OURS`], or its id on the owner's list. */
  id: string;
  /** What the owner calls it. */
  name: string;
  state: PlaceState;
  /** More about the state, in words for the listener. May quote the other site. */
  why: string | null;
  /** How far speech stands above the noise, in dB, by the same measure for all places.
   *  None until somebody spoke. */
  clear_db: number | null;
  /** Its part of what is heard now, from 0 to 1. */
  share: number;
};

export type PlaceState =
  | "connecting"
  | "lining_up"
  | "ready"
  | "other_band"
  | "busy"
  | "refused"
  | "waiting"
  | "gone";

/** What to make of a receiver's sound from several places. */
export type Play = "beside" | "best" | "blend";

export type Position = {
  lat: number;
  lon: number;
  /** Rough size of the area it stands for, in kilometers (0 for exact). */
  radius_km: number;
  altitude_ft: number | null;
};

export type ProgramLine = { at_ms: number, text: string };

export type ProgramRestart = { restart: string };

/** What the owner sees of it. */
export type ProgramSeen = {
  program: RadioProgram;
  /** Since when it runs, if it does. */
  since_ms: number | null;
  starts: number;
  trouble: string | null;
  log: Array<ProgramLine>;
};

/** A radio and the bands it is used for. */
export type Radio = {
  id: string;
  name: string;
  kind: RadioKind;
  on: boolean;
  /** As the driver calls it. Its own choice when left out. */
  antenna?: string;
  /** 0 to 100. Automatic when left out. */
  gain?: number;
  /** How far off its clock is, in parts per million. */
  ppm: number;
  /** Keep strong FM stations out. Only the SDRplay has these two. */
  block_fm: boolean;
  block_dab: boolean;
  /** Voltage on the antenna socket for an amplifier there. Only RTL-SDR sticks have this and the next. */
  bias_tee?: boolean;
  /** How it gets below 24 MHz. When left out it doesn't. */
  stick?: Stick;
  /** How the server gets at it. When left out, the command line says, for the
   *  first radio that is on without it. */
  runs?: RadioRuns;
  /** Where it goes when nobody listens: a time of day, and the band from then
   *  on. The last one of a day goes on past midnight. */
  rest?: Array<[RestTime, string]>;
  bands: Array<BandProfile>;
};

/** A radio that was found. */
export type RadioFound = {
  kind: RadioKind;
  name: string;
  serial: string | null;
  /** The name of a radio in the settings that is this one. */
  there: string | null;
  /** The name of one that could be. */
  perhaps: string | null;
  /** How it would be added. */
  device: Radio;
};

export type RadioInUse = { id: string, name: string };

/** Only the SDRplay has been tried with a real radio. The others are set up as
 *  their makers and drivers describe them. */
export type RadioKind =
  | "sdrplay"
  | "rtl_sdr"
  | "airspy"
  | "airspy_hf"
  | "hack_rf"
  | "lime_sdr"
  | "pluto_sdr"
  | "other";

export type RadioLook = {
  /** The ids of the radios the owner agreed to interrupt. */
  interrupt?: Array<string>;
};

export type RadioNow = {
  id: string;
  name: string;
  /** What the band is called. */
  band: string;
  ok: boolean;
  /** How far back someone can go. */
  history_s: number;
};

export type RadioProgram = "soapy_connector" | "rtl_connector" | "rtl_tcp";

/** How a radio is doing, for the owner and for `/healthz`. */
export type RadioReport = {
  id: string;
  trouble: string | null;
  /** Nobody has said yet how to get at it, as with the example on the first start. */
  not_set_up?: boolean;
  /** Left out when that is nobody's business. */
  band?: string;
  center_hz?: Hz;
  rate: number;
  epoch: number;
  silent_s: number;
  history_s: number;
  skipped_samples: number;
  /** Times its engine crashed and was started again. */
  crashes: number;
  busy: number;
};

/** How the server gets at a radio. */
export type RadioRuns =
  | {
      "where": "here";
      program: RadioProgram;
      /** SoapySDR's name for the driver, for a radio of another kind. */
      driver?: string;
      /** Which one, when there are several. */
      serial?: string;
    }
  | {
      "where": "there";
      program: RadioProgram;
      host: string;
      port: number;
      /** The next port when left out. `rtl_tcp` has none. */
      control?: number;
    };

/** The search for radios that are plugged in, as the page shows it. */
export type RadioSearch = {
  running: boolean;
  /** When it ended. */
  at_ms: number | null;
  found: Array<RadioFound>;
  notes: Array<string>;
  in_use: Array<RadioInUse>;
  can_look: CanLook;
};

export type Radios = { radios: Array<Radio> };

export type RadiosAnswer = {
  revision: number;
  radios: Radios;
  running: Array<RadioReport>;
  /** Every decoder that can always run, with each frequency it is used on. */
  dials: Array<[string, Hz]>;
  history_bytes: number;
  /** Which programs could be started here. */
  installed: { [key in RadioProgram]?: boolean };
  /** By the id of the radio. */
  programs: { [key in string]: ProgramSeen };
  /** Null while nobody said where the station is. */
  sun: SunToday | null;
};

export type RadiosChange = { revision: number, radios: Radios };

/** Radios as they would be after the import, and what to tell the owner about it. */
export type RadiosImport = { radios: Radios, notes: Array<string> };

export type Rank = "visitor" | "helper" | "owner";

export type ReceiverKind = "openwebrx" | "kiwisdr";

/** The three regions of the Radio Regulations. */
export type Region = "americas" | "europe_africa" | "asia_oceania";

/** What a file would add. */
export type RepeatersPreview = {
  /** The nearest first, or by frequency when no places are known. */
  found: Array<Bookmark>;
  /** Lines with no usable frequency or mode. */
  left_out: number;
  /** Those there already. */
  known: number;
  /** More than there is room for among the bookmarks. */
  too_many: number;
  /** Whether the file says where they are, but the station's own place is not known. */
  needs_grid: boolean;
};

/** How reporting to one site is going. */
export type ReportProgress = { sent: number, last_ms: number | null, trouble: string | null };

/** One that is switched on, and how it goes. */
export type ReportSite = { id: string, sent: number, last_ms: number | null };

/** A time of day. */
export type RestTime = number | Daylight;

/** What takes more than being a visitor. The names are those in the file and on the page. */
export type Right = "band" | "chat" | "bookmarks" | "listeners";

export type Role = "visitor" | "owner";

/** Everything that decides what a receiver sounds like. Two listeners with
 *  equal specs at the same playhead share one receiver. */
export type RxSpec = {
  freq_hz: Hz;
  mode: Mode;
  /** Passband edges as offsets from `freq_hz`; `low < high`. */
  low_hz: Hz;
  high_hz: Hz;
  /** Silence the gaps between transmissions. */
  quiet_gaps: boolean;
  clarity: Clarity;
  /** Both channels of broadcast FM, while the station has them and the line carries
   *  them. Pages from before there were two don't say it and get one. */
  stereo: boolean;
};

export type ServerMsg =
  | {
      "type": "welcome";
      protocol: number;
      /** Which build of the page this server carries. A page that sees it change is old. */
      page: string;
      role: Role;
      station: string;
      bands: Array<Band>;
      band: string;
      epoch: Epoch;
      max_receivers: number;
      /** How far back the time machine reaches right now. */
      history_s: number;
      listeners: number;
      /** Parts of the page to show that not every station has: "search", "world",
       *  "captions", "digital", "chat", "gallery", "open_bands", "helper" for a
       *  helper, "may:band", "may:chat", "may:bookmarks" and "may:listeners" for what a
       *  helper may do, "elsewhere" on a station that can listen from other places, for the owner
       *  and for visitors if the owner lets them, and "without:KIND" for each kind of digital voice that can't be
       *  heard here. */
      features: Array<string>;
      /** Text decoders this listener may open, including those that can't run here. */
      decoders: Array<DecoderOffer>;
    }
  | { "type": "features", features: Array<string> }
  | { "type": "bands", bands: Array<Band> }
  | { "type": "band_changed", band: string, epoch: Epoch, by: string }
  | { "type": "opened", id: number, audio: number, audio_rate: number }
  | { "type": "closed", id: number, why: string }
  | { "type": "tuned", spots: Array<TunedSpot> }
  | { "type": "levels", levels: Array<Level> }
  | { "type": "signals", at: At, signals: Array<Signal> }
  | { "type": "decoded", id: number | null, item: Decoded }
  | { "type": "earlier", items: Array<Decoded> }
  | { "type": "no_captions", id: number, why: string }
  | { "type": "activity", from: At, step_samples: number, levels: Array<number> }
  | { "type": "history", seconds: number }
  | { "type": "results", query: string, hits: Array<Decoded> }
  | { "type": "band_asked", ask: number, band: string, by: string, seconds: number }
  | { "type": "band_answer", ask: number, moved: boolean, yes: number, no: number }
  | { "type": "listeners", count: number }
  | { "type": "said", lines: Array<ChatLine> }
  | { "type": "unsaid", line: number }
  | { "type": "playhead", at: At, live: boolean, paused: boolean }
  | {
      "type": "elsewhere";
      id: number;
      /** None when it is off, or has just ended. */
      play: Play | null;
      /** The one place that is heard for now, as asked for. */
      only: string | null;
      /** Why it ended, or why something else is heard than was asked for. */
      why: string | null;
      /** How long the sound is held back so that all places can be lined up. It is this
       *  much behind the playhead without being a replay. */
      late_ms: number;
      /** It ends in this many seconds unless someone says that they are still there.
       *  None while that is a long time off. */
      ends_in_s: number | null;
      /** Ours first, then in the order they were asked for. Empty when it is off. */
      places: Array<PlaceNow>;
    }
  | { "type": "error", about: number | null, message: string };

export type SignIn = {
  /** Of someone the owner added. The owner's key goes without one. */
  name?: string | null;
  key: string;
};

/** What the server thinks a signal on the waterfall is. */
export type Signal = {
  freq_hz: Hz;
  low_hz: Hz;
  high_hz: Hz;
  /** Strength above the noise, in dB. */
  snr_db: number;
  mode: Mode | null;
  /** Decoder to open with it, if any ("ft8", "psk31"). */
  decoder: string | null;
  /** A known name, such as a net or broadcaster. */
  name: string | null;
  /** Short reasons, shown to the listener ("in the voice section"). */
  why: Array<string>;
};

export type StationAnswer = {
  usual_name: string;
  usual_about: string;
  station: StationSettings;
  /** Which band plan applies where the grid square is. */
  region_guess: Region;
  /** False for recordings, of which nothing is reported. */
  on_air: boolean;
  pskreporter: ReportProgress;
  wsprnet: ReportProgress;
  aprs: ReportProgress;
  sondehub: ReportProgress;
  hamdv: ReportProgress;
  mqtt: ReportProgress;
  /** Which ones there are. */
  secrets: KnownSecrets;
};

export type StationSettings = {
  /** What visitors see it called. Empty for the name in `config.toml`. */
  name?: string;
  /** A sentence for visitors, below that. Empty for the usual one. */
  about?: string;
  /** The owner's call sign, or empty. */
  call: string;
  /** Where the station is, as a grid square of four or six characters. */
  grid: string;
  /** Tell pskreporter.info which stations are heard. */
  pskreporter: boolean;
  /** Tell wsprnet.org which beacons are heard. */
  wsprnet: boolean;
  /** Pass APRS packets that are heard on to the APRS-IS network. */
  aprs: boolean;
  /** Tell sondehub.org where weather balloons are. */
  sondehub: boolean;
  /** Show at hamdv.rfcake.com where the owner listens to NORA and Mondrian, and whom they hear. */
  hamdv?: boolean;
  /** Send what is decoded to a broker of the owner's own. */
  mqtt: boolean;
  mqtt_host: string;
  mqtt_port: number;
  mqtt_user: string;
  /** Every message's name there begins with this. */
  mqtt_prefix: string;
  /** The kinds of messages that go there. */
  mqtt_topics: Array<Topic>;
  /** Captions of amateurs and CB only for the owner. */
  keep_captions: boolean;
  /** Keep nothing of who was heard in the last day. */
  forget_heard?: boolean;
  /** Visitors change the band at once instead of asking the others. */
  open_bands: boolean;
  /** Which band plan applies. Guessed from the grid square when left out. */
  region?: Region;
};

/** How an RTL-SDR stick gets below 24 MHz, where its tuner ends. The usual stick doesn't. */
export type Stick = "v4" | "direct" | { "upconverter": Hz };

export type SunEdge = "rise" | "set";

/** The sun on one day: minutes after midnight UTC. */
export type SunToday =
  | { "day": "usual", rise: number, set: number }
  | { "day": "always_light" }
  | { "day": "always_dark" };

/** A line of the menu. */
export type ThemeOffer = { slug: string, name: string, version: string };

export type ThemeUploaded = {
  slug: string;
  /** What could not be taken over. */
  notes: Array<string>;
  themes: Array<ThemeOffer>;
};

/** What kind of information an item holds, which decides its default visibility. */
export type Topic =
  | "ham_contact"
  | "public_speech"
  | "amateur_speech"
  | "private_speech"
  | "aircraft"
  | "position_report"
  | "pager"
  | "public_service"
  | "neighborhood";

/** One place to draw a trace of. */
export type TraceSpot = {
  /** The middle of it. */
  freq_hz: Hz;
  /** All of it, from edge to edge: 50 to 4000. */
  width_hz: Hz;
};

/** People listening to the same thing. Says nothing about who they are. */
export type TunedSpot = {
  freq_hz: Hz;
  mode: Mode;
  /** The text decoder they opened, if any. */
  decoder: string | null;
  count: number;
};

/** The content of a file. */
export type Upload = string | Blob;

export type Word = {
  at: At;
  text: string;
  sure: number;
  /** Seconds without speech right before it, as measured in the sound, or 0
   *  where no pause was noticed. */
  pause?: number;
};
