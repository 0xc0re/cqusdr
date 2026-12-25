// Whether all is well: the first page of the settings, and a dot on the menu when something needs the owner.
// The server decides what does, and only tells what has lasted.
import { isOwner, station } from './state.js';
import { $, el, text } from './util.js';

const PAGE_EVERY = 10_000, DOT_EVERY = 60_000;
let now = null, askedAt = -Infinity, asking = null, tending = false, timer = 0;

/** The newest answer, or null when there is none to be had. Several who want it at once share one. */
async function ask() {
  if (asking) return asking;
  asking = (async () => {
    try {
      const reply = await fetch('/api/overview');
      now = reply.ok ? await reply.json() : null;
    } catch { now = null; }
    askedAt = performance.now();
    asking = null;
    drawDot();
    return now;
  })();
  return asking;
}

/** Calls `draw` with the newest answer, now and every ten seconds, for as long as `box` is on the page. */
function follow(box, draw) {
  if (now) draw(now);
  const look = async () => {
    const fresh = now && performance.now() - askedAt < PAGE_EVERY / 2 ? now : await ask();
    if (box.isConnected) draw(fresh);
  };
  look();
  const again = setInterval(() => { if (!box.isConnected) clearInterval(again); else if (!document.hidden) ask().then((fresh) => { if (box.isConnected) draw(fresh); }); }, PAGE_EVERY);
}

// ---------- the dot ----------
/** Whether to look after the station while the owner does something else. */
export function tend(on) {
  if (!on) now = null;
  if (on !== tending) {
    tending = on;
    clearInterval(timer);
    if (on) { timer = setInterval(() => { if (!document.hidden) ask(); }, DOT_EVERY); ask(); }
  }
  drawDot();
}
document.addEventListener('visibilitychange', () => { if (tending && !document.hidden && performance.now() - askedAt > DOT_EVERY) ask(); });
function drawDot() {
  const count = tending && isOwner() && now ? known(now).length : 0;
  for (const e of [$('more'), $('setb')]) e.toggleAttribute('data-needs', count > 0);
  $('more').querySelector('summary').setAttribute('aria-label', count ? `More. ${needYou(count)}` : 'More');
}

// ---------- words ----------
export const capital = (words) => words[0].toUpperCase() + words.slice(1);
const needYou = (n) => `${n === 1 ? '1 thing needs' : `${n} things need`} you.`;
const some = (n, one, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;
export function lasted(seconds) {
  const minutes = Math.round(seconds / 60), hours = Math.round(minutes / 60);
  return minutes < 2 ? 'a minute' : minutes < 90 ? `${minutes} minutes` : hours < 36 ? `${hours} hours` : `${Math.round(hours / 24)} days`;
}
const since = (ms, at) => `${lasted(Math.max(0, at - ms) / 1000)} ago`;
export const joined = (names) => names.length < 2 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
const size = (bytes) => bytes >= 995e6 ? `${+(bytes / 1e9).toFixed(bytes < 1e10 ? 1 : 0)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;
export const SITES = { pskreporter: 'PSKReporter', wsprnet: 'WSPRnet', aprs: 'APRS-IS', sondehub: 'SondeHub', mqtt: 'Your MQTT broker' };

/** One plain sentence for each, and what its button leads to. Those without a place in the settings say what to do. */
const NEEDS = {
  radio: ({ name, for_s }) => [`${name} has sent nothing for ${lasted(for_s)}.`, 'Look at the radio', 'radio'],
  program: ({ decoders }, name) => [`${capital(joined(decoders.map(name)))} ${decoders.length === 1 ? 'is switched on, but its program isn\'t' : 'are switched on, but their programs aren\'t'} on this computer.`, 'Show me', 'program'],
  captions: () => ['Captions don\'t answer, so nobody can read what is said.', 'What to do', null,
    ['Start the speech recognition again. If you use the one that comes with cqusdr:', 'scripts/speech.sh start', 'Captions come back by themselves.']],
  report: ({ site }) => [`${SITES[site]} has taken nothing for a day.`, 'Look at the reports', 'report'],
  gallery: () => ['The gallery is nearly full. When it is, the oldest go by themselves.', 'Open the gallery', 'gallery'],
  busy: ({ name, lost_s }) => [`The computer was too busy and left out ${some(lost_s, 'second')} of ${name} in the last ten minutes.`, 'Look at its band', 'busy'],
  proxy: () => ['Everyone seems to come from one address, because your proxy isn\'t listed. They all share one person\'s limits.', 'How to list it', null,
    ['Say in config.toml where the proxy\'s connections come from, and restart cqusdr. For a proxy on this computer:', 'trusted_proxies = ["127.0.0.1"]', 'With Docker it is usually 172.18.0.1.']],
};

/** What to type, below a few words. Hidden until it is asked for. */
export function steps([before, line, after]) {
  const e = el('div', 'steps');
  e.append(text('p', before), ...(line ? [text('code', line), text('p', after)] : []));
  return e;
}
/** A button that shows and hides what is below it. */
export function unfold(button, more, open = false) {
  const set = (on) => { more.hidden = !on; button.setAttribute('aria-expanded', on); };
  set(open);
  button.addEventListener('click', () => set(more.hidden));
}

/** Those this page has words for. */
const known = (state) => state.needs.filter((n) => NEEDS[n.kind]);
function headline(state) {
  if (!state) return ['', 'The station doesn\'t answer.', 'This page looks again by itself.'];
  const { radios, visitors, since_ms, now_ms } = state, needs = known(state);
  if (needs.length) return ['needs', needYou(needs.length), ''];
  const down = radios.filter((r) => !r.ok);
  if (down.length) return ['', `${joined(down.map((r) => r.name))} ${down.length === 1 ? 'isn\'t' : 'aren\'t'} answering right now.`, 'It may come back by itself.'];
  return ['well', 'All is well.', `${joined(radios.map((r) => r.band))}, ${visitors ? some(visitors, 'person', 'people') : 'nobody'} listening, running for ${lasted((now_ms - since_ms) / 1000)}.`];
}
/** At most six, and none that has nothing to say. */
function facts({ now_ms, radios, visitors, at_work, found, on_air, reports, gallery, disk_free, busy, memory, captions }, name) {
  const counts = Object.values(found).flatMap(Object.values), total = counts.reduce((sum, [n]) => sum + n, 0), last = Math.max(...counts.map(([, ms]) => ms));
  const one = (r) => `${r.name} ${r.ok ? `on ${r.band}` : 'isn\'t answering'}`;
  const sent = reports.reduce((sum, r) => sum + r.sent, 0), told = Math.max(0, ...reports.map((r) => r.last_ms ?? 0));
  return [
    [radios.length === 1 ? 'Radio' : 'Radios', `${joined(radios.map(one))}.${radios.length === 1 && radios[0].ok && radios[0].history_s >= 60 ? ` The time machine reaches back ${lasted(radios[0].history_s)}.` : ''}`],
    ['Listeners', visitors ? `${some(visitors, 'visitor')} right now.` : 'No visitors right now.'],
    ['Decoders', `${at_work.length ? `${capital(joined(at_work.map(name)))} ${at_work.length === 1 ? 'runs' : 'run'} all the time.` : 'None runs all the time.'}${total ? ` ${total.toLocaleString()} heard since the start, the last ${since(last, now_ms)}.` : ''}${captions ? ' Captions work.' : ''}`],
    ['Reports', !on_air ? 'None while a recording is playing.' : !reports.length ? 'None is switched on.' : `${joined(reports.map((r) => SITES[r.id]))}. ${sent ? `${sent.toLocaleString()} sent, the last ${since(told, now_ms)}.` : 'Nothing sent yet.'}`],
    ['Disk', [gallery.limit ? gallery.used ? `The gallery uses ${size(gallery.used)} of ${size(gallery.limit)}.` : 'The gallery is empty.' : '', disk_free == null ? '' : `${size(disk_free)} are free on the disk.`].filter(Boolean).join(' ')],
    ['Computer', `${radios.length === 1 ? 'The radio keeps' : 'The radios keep'} ${Math.round(busy * 100)}% of one processor core busy.${memory ? ` cqusdr uses ${size(memory)} of memory.` : ''}`],
  ].filter(([, words]) => words);
}

/** The page's contents. `go` leads to where a need is solved, and `name` says what a decoder is called. */
export function overviewPage(act, go, name) {
  const top = el('h3', 'well'), dot = el('i'), first = el('span'), rest = el('span'), needs = el('div', 'needs'), calm = el('dl', 'calm');
  let shown = '';
  top.append(dot, first, rest);
  top.setAttribute('aria-live', 'polite');
  const need = (one) => {
    const [words, button, where, how] = NEEDS[one.kind](one, name), e = el('div', 'need'), b = act(button, () => where && go(where, one));
    e.append(text('p', words), b);
    if (how) { const more = steps(how); unfold(b, more); e.append(more); }
    return e;
  };
  const draw = (state) => {
    const [kind, one, two] = headline(state), mine = state ? known(state) : [], key = JSON.stringify(mine.map(({ kind: k, for_s, ...n }) => [k, n, k === 'radio' && lasted(for_s)]));
    top.dataset.is = kind;
    if (first.textContent !== one) first.textContent = one;
    if (rest.textContent !== two) rest.textContent = two;
    // What is open, or has the keyboard, stays so while nothing changes.
    if (key !== shown) needs.replaceChildren(...mine.map(need));
    shown = key;
    needs.hidden = !mine.length;
    calm.replaceChildren(...(state ? facts(state, name) : []).flatMap(([what, words]) => [text('dt', what), text('dd', words)]));
  };
  follow(top, draw);
  if (!now) first.textContent = 'One moment…';
  return [top, needs, calm];
}

// ---------- one decoder ----------
/** Whether its program isn't here, as the server said when this page connected or since. */
export const isMissing = (id) => station.missing.has(id) || !!now?.needs.some((n) => n.kind === 'program' && n.decoders.includes(id));
/** Writes after `words` what this decoder has heard on this band, and keeps it up to date. */
export function heardOn(e, words, band, id) {
  e.textContent = words;
  follow(e, (state) => {
    const [count, last] = state?.found[band]?.[id] ?? [0];
    e.textContent = !state ? words : `${words} ${count ? `${count.toLocaleString()} heard since the start, the last ${since(last, state.now_ms)}.` : 'Nothing yet.'}`;
  });
}
const DEBIAN = { jt9: 'wsjtx', wsprd: 'wsjtx', direwolf: 'direwolf', rtl_433: 'rtl-433' };
/** Its program and how to add it, as docs/install.md has it. */
export function howToAdd(id, name) {
  const why = station.missing.get(id) ?? '', program = why.match(/program (\S+) is not installed/)?.[1], known = DEBIAN[program];
  if (!program) return steps([why ? `${name} can't run here: ${why}.` : `The program for ${name} was here when this page was opened. Reload the page to see which one it is.`]);
  return steps([`${name} needs the program ${program}. ${known ? 'On Debian and Ubuntu:' : program === 'satellite-pictures' ? 'In the folder cqusdr was built in, with a folder of your PATH:' : 'Debian doesn\'t have it. This takes it from an OpenWebRX+ image, if you have one, into a folder of your PATH:'}`,
    known ? `sudo apt install --no-install-recommends ${known}` : program === 'satellite-pictures' ? 'tools/satellites.sh FOLDER' : 'tools/programs.sh FOLDER', 'Then restart cqusdr.']);
}
