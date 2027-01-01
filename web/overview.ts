// Whether all is well: a page of the settings, and a dot on the menu when something needs the owner.
// The server decides what does, and only tells what has lasted.
import { act, ask as get, labeled, lead, openPage, redraw, row, way } from './settings-kit.js';
import { isOwner, station } from './state.js';
import { $, el, text } from './util.js';
import type { Changes, CheckReport, CheckState, Lasting, OverviewAnswer } from './protocol-types.js';

const DOT_EVERY = 60_000;
let now: OverviewAnswer | null = null, askedAt: ClockMs = -Infinity, asking: Promise<OverviewAnswer | null> | null = null, tending = false, timer = 0;
let person = 0; // grows when what is on its way is for nobody any more
/** Somebody else could be reading now. */
export function forgetOverview(): void { now = asking = report = null; checking = false; person++; drawDot(); }

/** The newest answer, or null when there is none to be had. Several who want it at once share one. */
async function ask(): Promise<OverviewAnswer | null> {
  if (asking) return asking;
  const mine = person;
  asking = (async () => {
    let answer: OverviewAnswer | null = null;
    try {
      const reply = await fetch('/api/overview');
      if (reply.ok) answer = await reply.json() as OverviewAnswer; // the types are made from the server's own
    } catch { /* then there is none */ }
    if (mine !== person) return now;
    now = answer;
    askedAt = performance.now();
    asking = null;
    drawDot();
    return now;
  })();
  return asking;
}

/** The newest answer, at most a few seconds old. */
export async function loadOverview(): Promise<void> { if (!now || performance.now() - askedAt > PAGE_EVERY / 2) await ask(); redraw(); }
export const overview = (): OverviewAnswer | null => now;
export const PAGE_EVERY = 10_000;

// ---------- the dot ----------
/** Whether to look after the station while the owner does something else. */
export function tend(on: boolean): void {
  if (!on) now = null;
  if (on !== tending) {
    tending = on;
    clearInterval(timer);
    if (on) { timer = setInterval(() => { if (!document.hidden) ask(); }, DOT_EVERY); ask(); }
  }
  drawDot();
}
document.addEventListener('visibilitychange', () => { if (tending && !document.hidden && performance.now() - askedAt > DOT_EVERY) ask(); });
export const needsNow = (): number => tending && isOwner() && now ? known(now).length : 0;
function drawDot(): void {
  const count = needsNow();
  for (const e of [$('more'), $('setb')]) e.toggleAttribute('data-needs', count > 0);
  $('more').querySelector('summary')! /* index.html has it there */.setAttribute('aria-label', count ? `More. ${needYou(count)}` : 'More');
}

// ---------- words ----------
const capital = (words: string): string => words.charAt(0).toUpperCase() + words.slice(1);
const needYou = (n: number): string => `${n === 1 ? '1 thing needs' : `${n} things need`} you.`;
export const some = (n: number, one: string, many = `${one}s`): string => `${n.toLocaleString()} ${n === 1 ? one : many}`;
export function lasted(seconds: number): string {
  const minutes = Math.round(seconds / 60), hours = Math.round(minutes / 60);
  return minutes < 2 ? 'a minute' : minutes < 90 ? `${minutes} minutes` : hours < 36 ? `${hours} hours` : `${Math.round(hours / 24)} days`;
}
const since = (ms: number, at: number): string => `${lasted(Math.max(0, at - ms) / 1000)} ago`;
export const joined = (names: string[]): string => names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
export const size = (bytes: number): string => bytes >= 995e6 ? `${+(bytes / 1e9).toFixed(bytes < 1e10 ? 1 : 0)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;
const SITES: Record<string, string> = { pskreporter: 'PSKReporter', wsprnet: 'WSPRnet', aprs: 'APRS-IS', sondehub: 'SondeHub', hamdv: 'HamDV map', mqtt: 'Your MQTT broker' };

/** A sentence, what to type, and what comes after that. */
type Steps = [before: string, line?: string, after?: string];
/** What a need is called by the server. */
type Kind = Lasting['kind'];
/** What a decoder is called, by its id. */
type NameOf = (id: string) => string;
/** One plain sentence for each, and what its button leads to. Those without a place in the settings say what to do. */
const NEEDS: { [K in Kind]: (need: Extract<Lasting, { kind: K }>, name: NameOf) => [words: string, button: string, where: string | null, how?: Steps] } = {
  radio: ({ name, for_s }) => [`${name} has sent nothing for ${lasted(for_s)}.`, 'Look at the radio', 'radio'],
  program: ({ decoders }, name) => [`${capital(joined(decoders.map(name)))} ${decoders.length === 1 ? 'is switched on, but its program isn\'t' : 'are switched on, but their programs aren\'t'} on this computer.`, 'Show me', 'program'],
  captions: () => ['Captions don\'t answer, so nobody can read what is said.', 'What to do', null,
    ['Start the speech recognition again. If you use the one that comes with cqusdr:', 'scripts/speech.sh start', 'With Docker Compose it is docker compose --profile captions up --detach. Captions come back by themselves.']],
  failing: ({ decoders }, name) => [`${capital(joined(decoders.map(name)))} ${decoders.length === 1 ? 'is switched on, but its program fails' : 'are switched on, but their programs fail'} every time.`, 'What to do', null,
    ['The server\'s log says why. If the programs run in Docker, see whether it still has them:', 'docker image ls cqusdr-decoders', 'If they are gone, docs/decoders.md says how to make them again. It goes on by itself then.']],
  report: ({ site }) => [`${SITES[site]} has taken nothing for a day.`, 'Look at the reports', 'report'],
  gallery: () => ['The gallery is nearly full. When it is, the oldest go by themselves.', 'Open the gallery', 'gallery'],
  disk: ({ free }) => [`The disk is nearly full: ${size(free)} left. Without room the station can't keep its settings, pictures and recordings.`, 'See what is kept', 'disk'],
  busy: ({ name, lost_s }) => [`The computer was too busy and left out ${some(lost_s, 'second')} of ${name} in the last ten minutes.`, 'Look at its band', 'busy'],
  proxy: () => ['Everyone seems to come from one address, because your proxy isn\'t listed. They all share one person\'s limits.', 'Look at it', 'proxy'],
};

/** What to type, below a few words. Hidden until it is asked for. */
export function steps([before, line, after = '']: Steps): HTMLDivElement {
  const e = el('div', 'steps');
  e.append(text('p', before), ...(line ? [text('code', line), text('p', after)] : []));
  return e;
}
/** Those this page has words for. */
const known = (state: OverviewAnswer): Lasting[] => state.needs.filter((n) => NEEDS[n.kind]);
function headline(state: OverviewAnswer | null): [kind: string, one: string, two: string] {
  if (!state) return ['', askedAt < 0 ? 'One moment…' : 'The station doesn\'t answer.', askedAt < 0 ? '' : 'This page looks again by itself.'];
  const { radios, since_ms, now_ms } = state, needs = known(state);
  if (needs.length) return ['needs', needYou(needs.length), ''];
  const down = radios.filter((r) => !r.ok);
  if (down.length) return ['', `${joined(down.map((r) => r.name))} ${down.length === 1 ? 'isn\'t' : 'aren\'t'} answering right now.`, 'It may come back by itself.'];
  return ['well', 'All is well.', `Running for ${lasted((now_ms - since_ms) / 1000)}.`];
}
const open = new Set<Kind>(); // needs whose steps are shown
/** `solve` leads to where a need is solved, `name` says what a decoder is called, `last` opens the Activity window, and `more` goes first. */
export function overviewPage(solve: (where: string, need: Lasting) => void, name: NameOf, last: () => void, more: HTMLElement[] = []): HTMLElement[] {
  const state = now, [kind, one, two] = headline(state), top = el('div', 'state'), out: HTMLElement[] = [top];
  top.append(text('p', one), ...(two ? [text('small', two)] : []));
  top.dataset.is = kind;
  if (!state) return out;
  out.push(...more);
  for (const need of known(state)) {
    const say = NEEDS[need.kind] as (need: Lasting, name: NameOf) => ReturnType<typeof NEEDS[Kind]>, /* the one for its kind */ [words, button, where, how] = say(need, name), e = el('div', 'need'), b = text('button', button, 'btn'), key = need.kind;
    b.onclick = () => { if (where) return solve(where, need); if (!open.delete(key)) open.add(key); redraw(); };
    e.append(text('p', words), b);
    if (how) { b.setAttribute('aria-expanded', open.has(key)); if (open.has(key)) e.append(steps(how)); }
    out.push(e);
  }
  const { now_ms, radios, visitors, at_work, found, on_air, reports, gallery, disk_free, busy, memory, captions } = state;
  const all = Object.entries(found).flatMap(([band, by]) => Object.entries(by).map(([id, [n, ms]]) => ({ band, id, n, ms }))), total = all.reduce((sum, f) => sum + f.n, 0), newest = all.reduce<typeof all[number] | null>((a, b) => !a || b.ms > a.ms ? b : a, null);
  const well = el('div', 'well'), tile = (value: string, words: string, title?: string): void => { const e = el('div'); e.append(text('b', value), text('span', words)); if (title) e.title = title; well.append(e); };
  tile(joined([...new Set(radios.filter((r) => r.ok).map((r) => r.band))]) || 'Nothing', radios.length > 1 ? 'on the radios' : 'on the radio', radios.map((r) => `${r.name}: ${r.ok ? r.band : 'not answering'}`).join('\n'));
  tile(visitors.toLocaleString(), visitors === 1 ? 'listener' : 'listeners');
  tile(total.toLocaleString(), 'heard so far');
  tile(`${Math.round(busy * 100)}%`, 'of one core');
  out.push(well);
  const bandName = newest && (station.bands.find((b) => b.id === newest.band)?.name ?? newest.band);
  if (newest) out.push(way('Last heard', `${name(newest.id)} on ${bandName}, ${since(newest.ms, now_ms)}`, '', last));
  out.push(way('Always decoding', at_work.length ? `${joined(at_work.map(name))}${captions ? '. Captions work.' : ''}` : captions ? 'Nothing. Captions work.' : 'Nothing', '', () => openPage('decode')));
  const sent = reports.reduce((sum, r) => sum + r.sent, 0), told = Math.max(0, ...reports.map((r) => r.last_ms ?? 0));
  out.push(way('Reports to others', !on_air ? 'None while a recording is playing' : !reports.length ? 'None' : `${joined(reports.map((r) => SITES[r.id] ?? r.id))}: ${sent ? `${sent.toLocaleString()} sent, the last ${since(told, now_ms)}` : 'nothing sent yet'}`, '', () => openPage('links')));
  const room = [memory && `${size(memory)} of memory`, gallery.limit && gallery.used && `${size(gallery.used)} in the gallery`, disk_free != null && `${size(disk_free)} free on the disk`].filter((words) => typeof words === 'string');
  if (room.length) out.push(way('Memory and disk', capital(room.join(', ')), '', () => openPage('kept')));
  out.push(way('Check this station', 'Folder, settings, radios, programs, captions and proxy, one by one', '', () => { openPage('check'); check(); }));
  const which = row('Version', versionWords(state), labeled(act('What is new', () => openPage('changes')), 'What is new in this version'), releases());
  which.classList.add('many'); // two buttons leave the words no room on a phone
  out.push(which);
  return out;
}

// ---------- a check of everything ----------
let report: CheckReport | null = null, checking = false; // the lines of the last check, as `cqusdr --check` prints them
async function check(): Promise<void> {
  if (checking) return;
  const mine = person;
  checking = true;
  redraw();
  const reply = await get('POST', '/api/check', {});
  if (mine !== person) return;
  checking = false;
  if (reply.failed == null) report = reply;
  redraw();
}
const FOUND: Record<CheckState, string> = { ok: 'OK', missing: 'Missing', wrong: 'Wrong', skipped: 'Skipped' };
/** What stands between two backticks is to be typed. */
function withCode(words: string): HTMLParagraphElement { const p = el('p', 'todo'); p.append(...words.split('`').map((part, i) => text(i % 2 ? 'code' : 'span', part))); return p; }
export function checkPage(): HTMLElement[] {
  const out: HTMLElement[] = [lead('A radio is not measured while the station has it. To measure one, stop the server and run cqusdr --check with the same options.')];
  const again = act(checking ? 'Checking…' : report ? 'Check again' : 'Check now', check, checking);
  if (report) {
    const { lines } = report, count = (state: CheckState): number => lines.filter((l) => l.state === state).length, wrong = count('wrong'), missing = count('missing'), skipped = count('skipped'), top = el('div', 'state');
    top.dataset.is = wrong ? 'needs' : 'well';
    top.append(text('p', wrong ? `${some(wrong, 'thing is', 'things are')} wrong.` : skipped ? 'Nothing that was looked at is wrong.' : 'Nothing is wrong.'),
      ...(missing ? [text('small', `${some(missing, 'thing is', 'things are')} missing.`)] : []),
      ...(skipped ? [text('small', `${some(skipped, 'thing was', 'things were')} not looked at. Below is why.`)] : []));
    out.push(top);
  }
  out.push(row('', '', again));
  for (const { state, what, why, todo } of report?.lines ?? []) {
    const e = el('div', 'found');
    e.dataset.is = state;
    e.dataset.name = what;
    e.append(text('b', what), text('em', FOUND[state] ?? state), text('p', why), ...(todo ? [withCode(todo)] : []));
    out.push(e);
  }
  return out;
}

// ---------- which version, and what is new ----------
/** Its age is told, but nobody is asked whether there is a newer one. */
function versionWords({ version, commit, built_ms, now_ms }: OverviewAnswer): string {
  const built = built_ms && `built ${new Date(built_ms).toISOString().slice(0, 10)}, ${since(built_ms, now_ms)}`;
  return [version, commit && `commit ${commit}`, built].filter(Boolean).join(', ');
}
/** Opened by the owner's browser. The station itself never looks there. */
function releases(): HTMLAnchorElement {
  const a = text('a', 'Releases', 'btn');
  return labeled(Object.assign(a, { href: 'https://github.com/0xc0re/cqusdr/releases', target: '_blank', rel: 'noopener noreferrer' }), 'Releases on GitHub, in a new tab');
}
let changes: Changes | null = null; // the newest part of CHANGELOG.md, which stays the same while the server runs
export async function loadChanges(): Promise<void> { if (changes) return; const reply = await get('GET', '/api/changes'); if (reply.failed == null) { changes = reply; redraw(); } }
export function changesPage(): HTMLElement[] {
  if (!changes) return [text('p', 'One moment…', 'why')];
  const out: HTMLElement[] = [lead(`Version ${changes.version}`)];
  for (const { entry, text: words } of changes.parts) {
    if (!entry) { out.push(text('p', words, 'why')); continue; }
    if (!out.at(-1)?.matches('ul')) out.push(el('ul', 'changes'));
    out.at(-1)?.append(text('li', words));
  }
  return out;
}

// ---------- one decoder ----------
/** Whether its program isn't here, as the server said when this page connected or since. */
export const isMissing = (id: string): boolean => station.missing.has(id) || !!now?.needs.some((n) => n.kind === 'program' && n.decoders.includes(id));
/** How much each decoder heard on a band since the server started, and when the last. */
export const foundOn = (band: string): OverviewAnswer['found'][string] => now?.found[band] ?? {};
export function heardOn(band: string, id: string): string {
  const [count, last] = foundOn(band)[id] ?? [0, 0];
  return count && now ? `${count.toLocaleString()} heard since the start, the last ${since(last, now.now_ms)}` : '';
}
const DEBIAN: Record<string, string> = { jt9: 'wsjtx', wsprd: 'wsjtx', rtl_433: 'rtl-433' };
/** Its program and how to add it, as docs/install.md has it. */
export function howToAdd(id: string, name: string): HTMLDivElement {
  const why = station.missing.get(id) ?? '', program = why.match(/program (\S+) is not installed/)?.[1], known = DEBIAN[program ?? ''];
  if (!program) return steps([why ? `${name} can't run here: ${why}.` : `The program for ${name} was here when this page was opened. Reload the page to see which one it is.`]);
  if (now?.ready_made && program !== 'satellite-pictures') return steps([`${name} needs the program ${program}, which the ready-made image doesn't have. One that is built on the station's computer has it. That takes 10 to 30 minutes. In the folder of the repository:`,
    'echo CQ_IMAGE=cqusdr >>.env && docker compose up --detach --build', 'The settings stay as they are.']);
  return steps([`${name} needs the program ${program}. ${known ? 'On Debian and Ubuntu:' : program === 'satellite-pictures' ? 'In the folder cqusdr was built in, with a folder of your PATH:' : 'Debian doesn\'t have it. This takes it from an OpenWebRX+ image, if you have one, into a folder of your PATH:'}`,
    known ? `sudo apt install --no-install-recommends ${known}` : program === 'satellite-pictures' ? 'tools/satellites.sh FOLDER' : 'tools/programs.sh FOLDER', 'Then restart cqusdr.']);
}
