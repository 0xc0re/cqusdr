// Help: its window with the contents, a topic or what was found. The topics, and what reads them, come when it is first opened.
import { showFilm } from './first.js';
import { hold, takeHeld } from './hold.js';
import { available } from './modes.js';
import { openSettings, setSettingsAside } from './open-settings.js';
import { isHelper, isOwner, station } from './state.js';
import { offWayBack, onWayBack } from './way-back.js';
import { setWholeAside } from './whole.js';
import { openSide, setSidesAside, shutSide, side } from './windows.js';
import { coarse, el, say, small, text } from './util.js';
import type * as Reader from './help-text.js';
import type { Help, Topic } from './help-text.js';
import type { Held } from './hold.js';
import type { ModeName } from './modes.js';

/** What to show: a topic by its file, or the first that is meant for one of the `places` or lists the `mode`. */
type Wish = { file?: string, places?: string[], mode?: ModeName };

const win = side('help', 'Help', 70, 380, 480, close);
const ask = el('div', 'ask'), find = el('input'), view = el('div', 'topics');
let reader: typeof Reader | null = null, help: Help | null = null, coming = false; // help-text.ts, and what it read
let failed = '';           // why nothing came
let wish: Wish | null = null;           // what to show once it is there: a `file`, `places` or a `mode`
let open: string | null = null;           // the file of the topic that is shown, or null for the contents
const scrolled = { contents: 0, topic: 0 };
let shown: keyof typeof scrolled | null = null, drawn = ''; // whether a `topic` or the `contents` can be seen, and for whom and for what it was drawn
Object.assign(find, { type: 'search', placeholder: 'Find in Help', autocomplete: 'off', spellcheck: false, maxLength: 60 });
find.setAttribute('aria-label', 'Find in Help');
ask.append(find);
win.body.append(ask, view);

const seek = () => { keepPlace(); open = wish = null; draw(); view.scrollTop = typed() ? 0 : scrolled.contents; };
find.oninput = seek;
find.onkeydown = (e) => {
  if (e.key === 'Enter' && typed()) view.querySelector<HTMLElement>('.found')?.click();
  if (e.key !== 'Escape' || !find.value) return;
  e.preventDefault();
  e.stopPropagation(); // or the window would close
  find.value = '';
  seek();
};
for (const kind of [coarse, small]) kind.addEventListener('change', helpNews); // each has tables of its own
const typed = (): string => find.value.trim();

// ---------- ways in ----------
export function toggleHelp(): void { if (win.on) win.close(); else openHelp(); }
/** Open a topic by its file, or without one what was shown last, at first the contents. */
export function openHelp(file?: string): void { show(file ? { file } : null); }
/** Open the topic for a side window, a view or a page of the settings, or the contents if there is none. */
export function openHelpFor(place: string | string[]): void { show({ places: [place].flat() }); }
/** Open the topic that lists a mode. */
export function openHelpForMode(mode: ModeName): void { show({ mode }); }
/** A topic by itself, to be shown elsewhere. Links to others are only words in it. */
export async function drawAlone(file: string): Promise<HTMLElement[]> {
  const all = await fetchHelp(), topic = all.topic(file);
  if (!topic) throw new Error(`this station has no ${file}`);
  return (await fetchReader()).draw(topic);
}
/** Who is signed in or what the station has changed. */
export function helpNews(): void {
  if (!win.on || !help || stateOf(help) === drawn) return;
  const held = document.activeElement, had = held instanceof HTMLElement && view.contains(held) ? held : null, was = open, at = view.scrollTop;
  draw();
  view.scrollTop = was === open ? at : scrolled.contents;
  if (had) (view.querySelector<HTMLElement>('h3[tabindex]') ?? wayTo(had.dataset.file) ?? win.el).focus({ preventScroll: true, focusVisible: false });
}

// ---------- its place ----------
let doorAside: () => Held | null = () => null;
/** `aside` puts the front door aside, if it is open. */
export function connectDoor(aside: () => Held | null): void { doorAside = aside; }
let cameFrom: HTMLElement | null = null; // what had the keyboard in what Help took the place of
/** Help never lies behind or over what it was opened from, but takes its place. */
function show(wanted: Wish | null): void {
  const was = win.on, from = document.activeElement, whole = setWholeAside();
  const aside: Held[] = [doorAside(), whole, ...setSidesAside(), setSettingsAside()].filter((h) => !!h);
  openSide(win);
  if (aside.length) { hold(aside); cameFrom = from instanceof HTMLElement ? from : null; }
  if (small.matches || whole) onWayBack('help', win.close);
  wish = wanted ?? wish;
  if (!help) return void openWhenHere();
  if (!wish && was) return;
  follow();
}
function close(): void {
  // First, as the keyboard may go to a receiver now, which would end the hold.
  const back = takeHeld(), at = document.activeElement, free = at === document.body || win.el.contains(at);
  keepPlace();
  wish = null;
  shutSide(win);
  offWayBack('help');
  for (const h of back) h.back();
  if (back.length && free && cameFrom?.checkVisibility()) cameFrom.focus({ preventScroll: true, focusVisible: false });
  cameFrom = null;
}
/** Somebody may have gone on elsewhere while it was coming, and keeps the keyboard then. */
async function openWhenHere(): Promise<void> {
  if (coming) return;
  coming = true;
  failed = '';
  const from = document.activeElement;
  draw();
  if (!from?.isConnected) win.el.focus({ preventScroll: true });
  const before = document.activeElement;
  try { await fetchHelp(); } catch (e) { failed = `Help could not be loaded: ${e instanceof Error ? e.message : String(e)}.`; }
  coming = false;
  if (!win.on) return;
  // What had it may have been hidden with what Help took the place of, and then nobody has it.
  const at = document.activeElement, free = at === before || at === document.body || win.el.contains(at) && at !== find;
  if (help) return follow(free);
  draw();
  say(failed);
  if (free && (at === document.body || win.el.contains(before))) view.querySelector('button')?.focus({ preventScroll: true });
}
const PATIENCE = 15_000; // milliseconds for each answer
const inTime = <T>(promise: Promise<T>): Promise<T> => Promise.race([promise, new Promise<never>((done, fail) => setTimeout(fail, PATIENCE, new DOMException('', 'TimeoutError')))]);
async function fetchHelp(): Promise<Help> {
  try { return help ??= await (await fetchReader()).load(AbortSignal.timeout(PATIENCE)); } catch (e) {
    throw e instanceof Error && e.name === 'TimeoutError' ? new Error(`the station didn't answer within ${PATIENCE / 1000} s`) : e;
  }
}
let tries = 0;
/** An import that failed doesn't say why, and some browsers give the same answer for good. So it is asked for by another name. */
async function fetchReader(): Promise<typeof Reader> {
  if (reader) return reader;
  try { return reader = await inTime(import(tries++ ? `./help-text.js?again=${tries}` : './help-text.js') as Promise<typeof Reader> /* that file, by whichever name */); } catch (e) {
    if (e instanceof Error && e.name === 'TimeoutError') throw e;
    for (const file of ['help-text.js', 'settings-words.js']) {
      const reply = await fetch(new URL(file, import.meta.url), { cache: 'no-store', signal: AbortSignal.timeout(PATIENCE) }).catch((why: unknown) => why instanceof Error ? why : new Error(String(why)));
      if (reply instanceof Error) throw reply.name === 'TimeoutError' ? reply : new Error('no connection to the station');
      if (!reply.ok) throw new Error(`HTTP ${reply.status}`);
    }
    throw new Error('this page and the station have different versions. Reload the page');
  }
}

// ---------- drawing ----------
/** Show what was wished for, or what was there before. */
function follow(focus = true): void {
  if (!help) return;
  const all = help, { file, places, mode } = wish ?? {}, wanted = file ?? (mode ? all.ofMode(mode) : places?.map((p) => all.claims(p)).find(Boolean))?.file;
  if (!wish) { draw(); view.scrollTop = open ? scrolled.topic : scrolled.contents; return; }
  wish = null;
  if (wanted) return openTopic(wanted, focus);
  if (open) allTopics(focus);
  else { find.value = ''; draw(); }
}
function keepPlace(): void { if (shown) scrolled[shown] = view.scrollTop; }
function openTopic(file: string, focus = true): void {
  keepPlace();
  find.value = '';
  open = file;
  scrolled.topic = 0;
  draw();
  view.scrollTop = 0;
  if (focus) view.querySelector<HTMLElement>(open ? 'h3' : 'button')?.focus({ preventScroll: true, focusVisible: false });
}
/** Back to the contents, where they were left. */
function allTopics(focus = true): void {
  const from = open;
  open = null;
  draw();
  view.scrollTop = scrolled.contents;
  if (focus) (wayTo(from) ?? win.el).focus({ focusVisible: false });
}
const wayTo = (file: string | null | undefined): HTMLElement | undefined => file ? [...view.querySelectorAll('button')].find((b) => b.dataset.file === file) : undefined;
/** All that what is shown depends on. */
const stateOf = (all: Help): string => {
  const topics = all.groups.map((g) => [g.name, ...g.topics.map((t) => t.file)]);
  return JSON.stringify([open, typed(), coarse.matches, small.matches, station.role, isOwner(), isHelper(), topics, ...open ? available() : [], ...open ? [...station.missing] : []]);
};
function draw(): void {
  shown = null;
  if (!help || !reader) {
    const again = text('button', 'Try again', 'again');
    again.onclick = openWhenHere;
    return view.replaceChildren(...failed ? [text('p', failed), again] : [text('p', 'One moment…')]);
  }
  const topic = open && help.topic(open);
  if (!topic) open = null; // it is for somebody else
  view.replaceChildren(...topic ? [back(), ...reader.draw(topic, { topic: openTopic, settings: openSettings })] : typed() ? found(help, reader) : contents(help));
  shown = topic ? 'topic' : typed() ? null : 'contents';
  drawn = stateOf(help);
}
function back(): HTMLElement {
  const b = el('button', 'back', '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M12 4l-6 6 6 6"/></svg>');
  b.append(text('span', 'All topics'));
  b.onclick = () => allTopics();
  return b;
}
function way({ file, title }: Topic, line?: string): HTMLElement {
  const b = text('button', title);
  b.dataset.file = file;
  if (line) b.append(text('small', line));
  b.onclick = () => openTopic(file);
  return b;
}
function listed(buttons: HTMLElement[]): HTMLElement { const e = el('ul', 'ways'); e.append(...buttons.map((b) => { const i = el('li'); i.append(b); return i; })); return e; }
function contents(all: Help): HTMLElement[] {
  const film = text('button', 'See how it works', 'film');
  film.onclick = showFilm;
  return [film, ...all.groups.flatMap(({ name, topics }) => [text('h3', name), listed(topics.map((t) => way(t)))])];
}
function found(all: Help, { search }: typeof Reader): HTMLElement[] {
  const hits = search(all, typed()), none = 'No topic has all of these words.';
  say(!hits.length ? none : hits.length === 1 ? '1 topic' : `${hits.length} topics`);
  if (!hits.length) return [text('p', none)];
  return [listed(hits.map(({ topic, line }) => { const b = way(topic, line); b.classList.add('found'); return b; }))];
}
