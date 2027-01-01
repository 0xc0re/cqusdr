// The websocket: says hello, passes messages on, and comes back by itself after a loss.
import { PROTOCOL_VERSION, readFrame, type AudioFrame, type RowFrame, type TraceFrame } from './protocol.js';
import type { ClientMsg, ServerMsg } from './protocol-types.js';

/** What the server says in a message of one kind: `ServerOf<'signals'>`. */
export type ServerOf<K extends ServerMsg['type']> = Extract<ServerMsg, { type: K }>;
/** What goes into a message of one kind to the server. */
export type ClientOf<K extends ClientMsg['type']> = K extends unknown ? Omit<Extract<ClientMsg, { type: K }>, 'type'> : never;
/** All that on() can wait for, with what its handler gets. */
export type Incoming = { [M in ServerMsg as M['type']]: M } & {
  spectrum: RowFrame, closeUp: RowFrame, trace: TraceFrame, audio: AudioFrame,
  /** The connection is gone, with what the server said last, if it did. */
  lost: string | undefined,
  /** For good, with the reason. */
  sentAway: string,
  outdated: void,
};
/** As much of a WebSocket as is used here. demo.ts has one of its own. */
export type Socket = {
  onopen: (() => void) | null, onmessage: ((e: { data: string | ArrayBuffer }) => void) | null, onclose: ((e?: { reason?: string }) => void) | null,
  send(words: string): void, close(): void,
};

const FIRST_WAIT = 500, LONGEST_WAIT = 10_000;
// The server says something every second, whatever the radio does. Without a word for this
// long the line is dead; the first words may take longer.
const SILENCE = 6000, FIRST_WORDS = 12_000, LOOK_EVERY = 500;
const HUSH = 2000; // long enough to doubt it, when there is a reason to
/** How the server's last words begin when coming back at once would be no use. */
const FAREWELLS = ['The owner of this station', 'A helper of this station', 'This station isn\'t open', 'Your time here is up', 'Nobody has touched this page'];
const handlers: { [K in keyof Incoming]?: (message: never) => void } = {};
let socket: Socket | null = null, open = false, wait = FIRST_WAIT, makeSocket: (() => Socket) | undefined, stopped = false;
let heard = 0, looked = 0, quiet = 0, tried = 0, again = 0, page: string | null = null;

/** One handler per server message type, plus `spectrum`, `audio`, `closeUp`, `trace`, `lost`, `sentAway` and `outdated`. */
export function on<K extends keyof Incoming>(type: K, handler: (message: Incoming[K]) => void): void { handlers[type] = handler; }
function tell<K extends keyof Incoming>(type: K, message: Incoming[K]): void {
  if (!Object.hasOwn(handlers, type)) return; // a name that every object has is no kind of message
  const handler = handlers[type] as ((message: Incoming[K]) => void) | undefined; // on() put it there for this kind
  handler?.(message);
}

/** False while there is no connection. */
export function send<K extends ClientMsg['type']>(type: K, fields: ClientOf<K>): boolean {
  if (open) socket?.send(JSON.stringify({ type, ...fields }));
  return open;
}
export const isOpen = () => open;
/** Nothing will bring this page back but a reload. */
export const isStopped = () => stopped;
/** Milliseconds since the server said anything. */
export const heardAgo = () => Date.now() - heard;
/** The longest time between two messages since this was asked last. */
export function longestQuiet() { const q = quiet; quiet = 0; return q; }

function serverSocket(): Socket {
  const url = new URL('/ws', location.href);
  url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
  const s = new WebSocket(url);
  s.binaryType = 'arraybuffer';
  return s as Socket; // the browser calls the handlers with more than they ask for, and `binaryType` says what `data` is
}

export function connect(make: () => Socket = serverSocket): void {
  makeSocket = make;
  clearTimeout(again);
  tried = Date.now();
  const s = socket = makeSocket();
  heard = Date.now();
  s.onopen = () => s.send(JSON.stringify({ type: 'hello', protocol: PROTOCOL_VERSION }));
  s.onmessage = ({ data }) => { quiet = Math.max(quiet, heardAgo()); heard = Date.now(); receive(data); };
  s.onclose = ({ reason } = {}) => {
    open = false;
    s.onclose = null;
    if (stopped) return;
    if (reason?.startsWith('This page is out of date')) { stopped = true; return tell('outdated', undefined); }
    // Someone who was sent away has to come back on purpose.
    if (reason != null && FAREWELLS.some((words) => reason.startsWith(words))) { stopped = true; return tell('sentAway', reason); }
    tell('lost', reason);
    // Spread the returns out, so a restarted server isn't met by everyone at once.
    again = setTimeout(() => connect(makeSocket), wait * (.7 + Math.random() * .6));
    wait = Math.min(LONGEST_WAIT, wait * 1.7);
  };
}

// A connection can die without a word, after a change of network or a night's
// sleep, and the browser may take minutes to notice.
setInterval(() => {
  const now = Date.now(), slept = now - looked > 5000;
  looked = now;
  if (slept) heard = Math.max(heard, now - SILENCE / 2); // what arrived meanwhile may still be waiting to be read
  if (open ? now - heard >= SILENCE : now - tried >= FIRST_WORDS) giveUp();
}, LOOK_EVERY);

/** Take a silent connection for lost. */
function giveUp(): void {
  const s = socket;
  if (!s?.onclose) return;
  const lost = s.onclose;
  s.onopen = s.onmessage = s.onclose = null;
  s.close();
  lost();
}

/** There is a network again, or someone is looking again: don't let them wait. */
function hurry(): void {
  if (!socket || stopped) return;
  if (open && heardAgo() > HUSH) giveUp();
  if (open || socket.onclose) return;
  wait = FIRST_WAIT;
  clearTimeout(again);
  again = setTimeout(() => connect(makeSocket), Math.max(0, tried + 1000 - Date.now()));
}
addEventListener('online', hurry);
document.addEventListener('visibilitychange', () => { if (!document.hidden) hurry(); });

/** Start a new connection, for example after signing in. */
export function reconnect(): void {
  wait = 100;
  if (!stopped) return socket?.close();
  stopped = false;
  connect(makeSocket);
}

function receive(data: string | ArrayBuffer): void {
  if (typeof data !== 'string') {
    const frame = readFrame(data);
    if (frame) tell(frame.kind, frame);
    return;
  }
  let message: ServerMsg;
  try { message = JSON.parse(data) as ServerMsg; /* the types are made from the server's own */ } catch { return; }
  if (message.type === 'welcome') {
    page ??= message.page;
    if (message.protocol !== PROTOCOL_VERSION || message.page !== page) {
      stopped = true;
      socket?.close();
      return tell('outdated', undefined);
    }
    open = true;
    wait = FIRST_WAIT;
  }
  tell(message.type, message);
}
