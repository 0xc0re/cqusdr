// The topics of Help: fetching them, reading their format, drawing them and searching them. It comes with
// them when Help is first opened. What the format allows is in crates/web/src/help.rs, which refuses the rest.
// The station may be newer than this page, so what isn't known here is left out.
import { MODES, available, isMode, missing } from './modes.js';
import { mayOpen } from './open-settings.js';
import { canRelief } from './relief.js';
import { matcher } from './settings-words.js';
import { hasElsewhere, isHelper, isOwner, station } from './state.js';
import { coarse, el, isThing, small, tap, text } from './util.js';
import type { ModeName } from './modes.js';

/** A line, a heading, a list or a table, with their words as they were written. */
type Block = { p: string, h?: undefined, items?: undefined, head?: undefined } | { h: string, p?: undefined, items?: undefined, head?: undefined } | List | Table;
type List = { items: string[], p?: undefined, h?: undefined, head?: undefined };
type Table = { head: string[], rows: string[][], p?: undefined, h?: undefined, items?: undefined };
/** What web/help has in one file. */
export type Topic = {
  file: string, title: string, blocks: Block[],
  /** Other words to find it by. */
  also: string,
  /** Whom it is for, or nobody if it is for all, and how many of them there are; and what the station needs for it. */
  roles: string[], count: number, needs: string | undefined,
  /** The modes it explains, and the windows, views and pages of the settings. */
  modes: ModeName[], explains: string[],
};
/** All topics that this visitor may read, always as of now. */
export type Help = {
  readonly groups: { name: string, topics: Topic[] }[],
  topic: (file: string) => Topic | null, ofMode: (mode: ModeName) => Topic | null, claims: (place: string) => Topic | null,
};
/** What follows a link. Without one of them such links are only words. */
export type Go = { topic?: (file: string) => void, settings?: (page: string) => void };

const REPOSITORY = 'https://github.com/0xc0re/cqusdr';
/** The only other site a topic may lead to, and what is below it. */
const isRepository = (target: string): boolean => target === REPOSITORY || target.startsWith(`${REPOSITORY}/`) && /^[\w\-./#]*$/.test(target.slice(REPOSITORY.length)) && !target.includes('..');

// ---------- fetching ----------
let topics = new Map<string, Topic>(), groups: { name: string, files: string[] }[] = [], coming: Promise<Help> | null = null; // file -> topic, and the contents
/** What this visitor may read, always as of now. It rejects with an `Error` that tells the status or the reason, or
 *  as `signal` does, which says how long to wait. */
export function load(signal: AbortSignal): Promise<Help> {
  coming ??= fetchAll(signal).catch((e: unknown) => { coming = null; throw e; });
  return coming;
}
async function fetchAll(signal: AbortSignal): Promise<Help> {
  let answered = false;
  try {
    // Files are in a folder named by the version, and this one is among them.
    const reply = await fetch(new URL('help.json', import.meta.url), { signal });
    if (!reply.ok) throw new Error(`HTTP ${reply.status}`);
    answered = true;
    const files = readFiles(await reply.json()), contents = files['README.md'];
    if (contents == null) throw new Error('it has no contents');
    topics = new Map(Object.entries(files).filter(([file]) => file !== 'README.md').map(([file, words]) => [file, readTopic(file, words)]));
    groups = readContents(contents);
  } catch (e) {
    const name = e instanceof Error ? e.name : '';
    if (name === 'TimeoutError' || e instanceof Error && e.message.startsWith('HTTP ')) throw e;
    throw new Error(answered && name !== 'AbortError' ? 'the station\'s answer can\'t be read' : 'no connection to the station');
  }
  const help: Help = {
    get groups() { return groups.map(({ name, files: all }) => ({ name, topics: all.map(topicFor).filter((t) => !!t) })).filter((g) => g.topics.length); },
    topic: topicFor,
    /** The topic that lists a mode. */
    ofMode(mode) { return this.groups.flatMap((g) => g.topics).find((t) => t.modes.includes(mode)) ?? null; },
    /** The topic for a window, a view or a page of the settings. The one meant for fewer people goes first. */
    claims(place) {
      const all = this.groups.flatMap((g) => g.topics).filter((t) => t.explains.includes(place));
      return all.sort((a, b) => a.count - b.count)[0] ?? null;
    },
  };
  return help;
}
/** The words of each file, if the answer is made so. */
function readFiles(told: unknown): Record<string, string> {
  const files: Record<string, string> = {};
  for (const [file, words] of Object.entries(isThing(told) ? told : {})) { if (typeof words !== 'string') throw new Error(`${file} isn't text`); files[file] = words; }
  return files;
}
const NEEDS: Record<string, () => boolean> = { '3d': canRelief, elsewhere: hasElsewhere };
function mayRead({ roles, needs }: Topic): boolean {
  if (roles.length && !(isOwner() && roles.includes('owner') || isHelper() && roles.includes('helper'))) return false;
  return !needs || (NEEDS[needs]?.() ?? station.features.has(needs));
}
const topicFor = (file: string): Topic | null => { const t = topics.get(file); return t && mayRead(t) ? t : null; };

// ---------- reading ----------
function readContents(words: string): typeof groups {
  const out: typeof groups = [];
  for (const line of words.split('\n')) {
    const [, file] = /^- \[.+\]\((.+)\)$/.exec(line) ?? [];
    if (line.startsWith('## ')) out.push({ name: line.slice(3), files: [] });
    else if (file) out.at(-1)?.files.push(file);
  }
  return out;
}
const cells = (line: string): string[] => line.slice(1, -1).split('|').map((c) => c.trim());
function readTopic(file: string, words: string): Topic {
  const [first = '', ...lines] = words.split('\n'), notes: Record<string, string | undefined> = {}, blocks: Block[] = [];
  let open: List | Table | null = null; // the list or the table that goes on
  for (const line of lines) {
    const note = /^<!-- (\w+): (.*) -->$/.exec(line);
    if (note?.[1]) notes[note[1]] = note[2];
    if (!line || line.startsWith('<!--')) open = null;
    else if (line.startsWith('- ')) {
      if (!open?.items) blocks.push(open = { items: [] });
      open.items.push(line.slice(2));
    } else if (line.startsWith('|')) {
      if (!open?.head) blocks.push(open = { head: cells(line), rows: [] });
      else if (!line.startsWith('| --- |')) open.rows.push(cells(line));
    } else blocks.push(line.startsWith('## ') ? { h: line.slice(3) } : { p: line });
  }
  const list = (key: string, by = ' '): string[] => (notes[key] ?? '').split(by).map((w) => w.trim()).filter(Boolean), roles = list('for');
  return { file, title: first.replace(/^# /, ''), blocks, also: notes.also ?? '', roles, count: roles.length || 9, needs: notes.needs, modes: list('modes', ';').filter(isMode), explains: list('explains') };
}
/** Whether a table is for how this device is used. */
const FITS: Record<string, () => boolean> = { Mouse: () => !coarse.matches, Touch: () => coarse.matches, Keys: () => !small.matches };
const shown = (topic: Topic): Block[] => topic.blocks.filter(({ head }) => FITS[head?.[0] ?? '']?.() ?? true);

// ---------- drawing ----------
const INLINE = /`([^`]+)`|\[([^\]]+)\]\(([^)]*)\)|\*\*((?:`[^`]*`|[^`])+?)\*\*/g;
/** One line as elements and text. */
function inline(words: string, go: Go): (string | Node)[] {
  const out: (string | Node)[] = [];
  let end = 0;
  for (const m of words.matchAll(INLINE)) {
    const [all, code, label, target, bold] = m;
    out.push(tap(words.slice(end, m.index)));
    end = m.index + all.length;
    if (code) out.push(text('code', code));
    else if (bold) out.push(filled('b', bold, go));
    else if (label != null && target != null) out.push(link(label, target, go));
  }
  out.push(tap(words.slice(end)));
  return out.filter(Boolean);
}
function filled<K extends keyof HTMLElementTagNameMap>(tag: K, words: string, go: Go, cls?: string): HTMLElementTagNameMap[K] { const e = el(tag, cls); e.append(...inline(words, go)); return e; }
/** A link that leads somewhere in the page. A button would not break across lines as the words around it do. */
function way(label: string, go: Go, press: () => void): HTMLElement {
  const e = filled('span', label, go, 'to');
  e.setAttribute('role', 'link');
  e.tabIndex = 0;
  e.onclick = press;
  e.onkeydown = (k) => { if (k.key === 'Enter') { k.preventDefault(); press(); } };
  return e;
}
/** What leads nowhere for this visitor is only words. */
function link(label: string, target: string, go: Go): HTMLElement {
  const plain = filled('span', label, go), { topic, settings } = go;
  if (isRepository(target)) {
    const a = filled('a', label, go);
    return Object.assign(a, { href: target, target: '_blank', rel: 'noopener noreferrer' });
  }
  if (target.startsWith('settings:')) {
    const page = target.slice(9);
    // The settings may have to be fetched to know.
    if (settings) mayOpen(page).then((may) => { if (may) plain.replaceWith(way(label, go, () => settings(page))); });
    return plain;
  }
  return topic && topicFor(target) ? way(label, go, () => topic(target)) : plain;
}
function table({ head, rows }: Table, go: Go): HTMLElement {
  const e = el('table'), row = (tag: 'th' | 'td', all: string[]): HTMLElement => { const r = el('tr'); r.append(...all.map((c) => filled(tag, c, go))); return r; }, top = el('thead'), rest = el('tbody');
  top.append(row('th', head));
  rest.append(...rows.map((r) => row('td', r)));
  e.append(top, rest);
  return e;
}
function list(rows: HTMLElement[]): HTMLElement { const e = el('ul'); e.append(...rows); return e; }
/** Modes with what they are for, and why one can't be used here. */
function modeList(modes: ModeName[]): HTMLElement {
  const here = available(), e = list(modes.map((mode) => {
    const row = el('li'), why = missing(mode);
    row.append(text('b', mode), text('span', MODES[mode].about));
    if (why || !here.includes(mode)) row.append(text('small', `Not on this station${why ? `: ${why}` : ''}`));
    return row;
  }));
  e.className = 'modelist';
  return e;
}
/** A topic, its title first, which can take the focus. `go` has what follows a link: `topic(file)` and
 *  `settings(page)`. Without one of them such links are only words. */
export function draw(topic: Topic, go: Go = {}): HTMLElement[] {
  const title = filled('h3', topic.title, go);
  title.tabIndex = -1;
  const blocks = shown(topic).map((b) => b.p != null ? filled('p', b.p, go) : b.h != null ? filled('h4', b.h, go) : b.items ? list(b.items.map((i) => filled('li', i, go))) : table(b, go));
  return [title, ...blocks, ...topic.modes.length ? [text('h4', 'Modes'), modeList(topic.modes)] : []];
}

// ---------- searching ----------
const plain = (words: string): string => words.replace(INLINE, (all: string, code?: string, label?: string, target?: string, bold?: string) => code ?? label ?? plain(bold ?? '')).trim();
const sentences = (words: string): string[] => tap(plain(words)).replace(/([.?!]) +/g, '$1\n').split('\n');
/** Every sentence, item and row as this device shows it. */
const linesOf = (topic: Topic): string[] => shown(topic).flatMap((b) => b.p != null ? sentences(b.p) : b.h != null ? sentences(b.h) : b.items ? b.items.flatMap(sentences) : b.rows.map((r) => tap(r.map(plain).join(': '))));
type Hit = { topic: Topic, line: string };
/** Titles first, then other words and modes, then the text, with the `line` that fits, if any. */
export function search(help: Help, typed: string): Hit[] {
  if (!/[^\s,.?]/.test(typed)) return [];
  const fits = matcher(typed), words = typed.split(/[\s,.?]+/).filter(Boolean).map((w) => ({ fits: matcher(w), size: w.length }));
  const titles: Hit[] = [], others: Hit[] = [], texts: Hit[] = [];
  for (const topic of help.groups.flatMap((g) => g.topics)) {
    const { title, also, modes } = topic;
    if (fits(title)) titles.push({ topic, line: '' });
    else if (fits(`${title} ${also} ${modes.join(' ')}`)) others.push({ topic, line: modes.filter((m) => fits(m)).join(', ') });
    else {
      const lines = linesOf(topic);
      if (!fits(`${title} ${also} ${modes.join(' ')} ${lines.join(' ')}`)) continue;
      // Where no sentence has all of it, the one with the most of it.
      const much = (l: string): number => words.reduce((sum, w) => sum + (w.fits(l) ? w.size : 0), 0);
      texts.push({ topic, line: lines.find((l) => fits(l)) ?? lines.reduce((best, l) => much(l) > much(best) ? l : best, '') });
    }
  }
  return [...titles, ...others, ...texts];
}
