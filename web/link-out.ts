// Other programs on the owner's network: which receiver they steer and hear, and what they did to it.
import { specOf } from './link.js';
import { isOwner, store } from './state.js';
import { act, labeled, presently, redraw as redrawPage, row, tell } from './settings-kit.js';
import { el, toast } from './util.js';
import type { Listener } from './link.js';
import type { LinksAnswer, LinksChange, LinksChosen, LinksPort, LinksState } from './protocol-types.js';

/** A receiver that other programs can have. `linked` is what this page calls it to the server, once it was chosen. */
export type Linkable = Listener & {
  id: string, el: HTMLElement, linked?: string,
  /** Whether it was changed and the server doesn't know yet, and the timer until it is told, or 0. */
  untold?: boolean, tellingOut?: number,
};
/** What switches one of them on, for the settings. */
export type Choice = (one: 'control' | 'raw' | 'sound', name: string) => HTMLElement[];

const NONE: LinksAnswer = { control: null, raw: null, sound: null, state: { chosen: null, steered: 0 } };
const PATIENCE = 10_000; // milliseconds for an answer
let now = NONE, news: EventSource | null = null, chose: Linkable | null = null; // `chose` is the receiver this page chose since it was opened
let apply: (chosen: LinksChosen) => void = () => {}, redraw: () => void = () => {};

/** `applied` takes over what a program did: an id and a spec. `drawn` shows which receiver is chosen. */
export function connectLinks(applied: (chosen: LinksChosen) => void, drawn: () => void): void { apply = applied; redraw = drawn; }

/** Whether there is anything to choose a receiver for. */
export const canLink = (): boolean => isOwner() && !!(now.control || now.sound);
export const isLinked = (r: Pick<Linkable, 'linked'>): boolean => !!r.linked && r.linked === now.state.chosen?.id;

async function ask(body?: LinksChange): Promise<LinksAnswer | null> {
  try {
    const reply = await fetch('/api/links', body && { signal: AbortSignal.timeout(PATIENCE), method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
    // 409 says that a program was faster, and what it did.
    if (reply.ok || reply.status === 409) return await reply.json() as LinksAnswer; // the types are made from the server's own
    if (body) toast(await reply.text() || 'That did not work. Try again.');
  } catch { if (body) toast('The server can\'t be reached.'); }
  return null;
}

function take(state: LinksState): void {
  const before = now.state;
  now = { ...now, state };
  if (state.chosen && state.steered > before.steered) apply(state.chosen);
  if (state.chosen?.id !== before.chosen?.id) redraw();
}
function stop(): void { news?.close(); news = null; }
/** Somebody else could be reading now. While the owner looks as a visitor does, programs go on as before. */
export function forgetLinks(): void { if (!store.visitorView) { stop(); now = NONE; } }

/** The windows of another band are back: take over what a program did to one of them meanwhile. */
export const catchUp = (): void => { if (canLink() && now.state.chosen) apply(now.state.chosen); };

/** After every welcome: is anything switched on, and what happened meanwhile? */
export async function loadLinks(): Promise<void> {
  stop();
  const reply = isOwner() ? await ask() : null, before = chose;
  now = isOwner() && reply || NONE;
  redraw();
  redrawPage();
  if (!canLink()) return;
  if (now.state.chosen) apply(now.state.chosen); else if (before?.el.isConnected) choose(before); // the server was restarted
  stop();
  news = new EventSource('/api/links/follow');
  news.onmessage = ({ data }: MessageEvent<string>) => { try { take(JSON.parse(data) as LinksState); /* as above */ } catch { /* not for us */ } };
}

async function choose(r: Linkable): Promise<boolean> {
  r.linked ??= `rx-${crypto.getRandomValues(new Uint32Array(2)).join('-')}`;
  const reply = await ask({ do: 'choose', id: r.linked, seen: now.state.steered, spec: specOf(r) });
  if (!reply) return false;
  chose = r;
  const { state, ...rest } = reply;
  now = { ...rest, state: now.state };
  take(state);
  return true;
}
export async function toggleLink(r: Linkable): Promise<void> {
  if (isLinked(r)) return unlink(r);
  if (await choose(r)) toast(now.control ? `Other programs can tune receiver ${r.id} now.` : `The live sound comes from receiver ${r.id} now.`);
}
/** Let go of a receiver, also because its window closes. */
export async function unlink(r: Linkable): Promise<void> {
  if (!isLinked(r) || !r.linked) return;
  chose = null;
  r.untold = false;
  const reply = await ask({ do: 'release', id: r.linked });
  if (reply) take(reply.state);
}
/** Changed by hand: a program that asks gets the new frequency. */
export function tellLink(r: Linkable): void {
  if (!isLinked(r)) return;
  r.untold = true;
  // One after the other, or on a slow line an older one could arrive last and stay.
  r.tellingOut ||= setTimeout(async () => {
    while (r.untold && isLinked(r)) { r.untold = false; await choose(r); }
    r.tellingOut = 0;
  }, 80);
}

const used = (n: number | undefined): string => n ? ` ${n === 1 ? 'One program is' : `${n} programs are`} connected.` : '';
const place = (link: LinksPort | null, words: string): string => !link ? words : 'trouble' in link ? `It could not start: ${link.trouble}.` : `At ${link.at.replace(/^(0\.0\.0\.0|\[::\]):(\d+)$/, 'port $2 of this computer')}. ${words}${used(link.used)}`;
const isOpen = (link: LinksPort | null): string => link && 'at' in link && !/^(127\.|\[::1\])/.test(link.at) ? ' Everyone on your network can use it, without a password.' : '';
/** Rows of the settings about them. `choice` gives what switches each of them on. */
export function linkRows(choice: Choice): HTMLElement[] {
  const { control, raw, sound } = now, rows = [
    row('Tune a receiver', place(control, 'Choose the receiver with “Control” among its controls. The band stays as it is.') + isOpen(control), ...choice('control', 'Tune a receiver')),
    row('Raw signal', place(raw, 'Programs see a radio stick there. It hears what your radios hear, and can\'t move them.') + isOpen(raw), ...choice('raw', 'Raw signal')),
    row('Live sound', `Players such as VLC hear the receiver you chose.${used(sound?.used)}`, ...choice('sound', 'Live sound'))];
  if (!sound) return rows;
  const link = new URL(`/api/sound.wav?token=${encodeURIComponent(sound.token)}`, location.href).href, field = labeled(el('input'), 'Address of the live sound');
  field.readOnly = true;
  field.defaultValue = link;
  field.onfocus = ({ currentTarget: me }) => { if (me instanceof HTMLInputElement) me.select(); };
  rows.push(row('Its address', 'Whoever has it can listen, so keep it to yourself.', field,
    labeled(act('Copy', async () => { try { await navigator.clipboard.writeText(link); toast('Copied.'); } catch { document.querySelector<HTMLElement>('#set [aria-label="Address of the live sound"]')?.focus(); toast('Copy it from the field.'); } }), 'Copy'),
    labeled(act('New address', () => presently('Making a new address. The old one will stop working.', async () => { const reply = await ask({ do: 'new_token' }); if (reply) { now = { ...now, sound: reply.sound }; redrawPage(); tell('The old address no longer works.'); } })), 'New address')));
  return rows;
}
/** For the settings: how the links are now. */
export async function lookAtLinks(): Promise<void> {
  const reply = isOwner() ? await ask() : null;
  if (reply && isOwner()) { now = { ...reply, state: now.state }; redrawPage(); }
}
