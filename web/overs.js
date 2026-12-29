// Divides what is said into overs, and those into lines, by the pauses between the words. The captions
// and whatever else shows talk do it here, so that they agree. Knows nothing of the page.
// An over is what is said until a long pause. Nobody can tell from it who is speaking.

/** Pauses in seconds. */
export const NEW_LINE = .7; // begins a new line; half of it is enough after a sentence
export const NEW_OVER = 2;  // begins a new over
/** Seconds without any words after which there is a gap. */
export const SILENCE = 30;
const UNMEASURED = 12; // seconds between the first words of two pieces, when the server measured no pause
// Letters: after so many the end of a sentence is enough for a new line,
const LONG_LINE = 110;
// after so many the next line begins a new over, and after so many the longest pause does, however short.
const LONG_OVER = 420, TOO_LONG = 640;
const BESIDE = 2; // words that a measured pause may lie beside its true place
// What one message may bring at most.
const MOST_WORDS = 1000, MOST_LETTERS = 200, MOST_PAUSE = 3600;

/** Groups the talk of one receiver. `timeOf` turns a position in the signal into milliseconds, or null.
 *
 *  An over is { run, f, ms, last, words, draft }: when its first and its last word began, its final words, and the
 *  words of a draft that go on from them, or null. A word is { text, sure, pause, ms }. Overs with the same `run`
 *  follow one another on one frequency without going back in time or a long break. linesOf() gives the lines.
 *
 *  An over stays the same object for as long as it is there. Whoever shows it may add fields of their own. */
export function grouper(timeOf, now = Date.now) {
  let run = null;           // { f, who, last }
  let base = null;          // the over that the next words belong to
  let fresh = [];           // those that only a draft has made
  const settle = (over) => { const w = over.draft?.at(-1) ?? over.words.at(-1); if (w) over.last = w.ms; return over; };
  /** Forget the words that were only a draft. */
  function drop() {
    const gone = fresh, changed = base?.draft ? [base] : [];
    fresh = [];
    if (base) { base.draft = null; settle(base); }
    return { made: [], changed, gone };
  }
  return {
    drop,
    /** Takes a decoded item with words. `f` is its frequency in kHz, and `who` the one who talks, where a digital mode says so.
     *  Returns the overs that are new, all that changed, the new among them, and those that are no more. */
    take(item, f = item.freq_hz / 1000, who = null) {
      const at = timeOf(item.at), ms = Number.isFinite(at) && Math.abs(at) < 8e15 ? at : now(), draft = !!item.payload.draft;
      const words = clean(item.payload.words, ms, timeOf);
      if (!words.length) return drop();
      let gone = [], changed = [];
      if (!run || Math.abs(run.f - f) > .05 || run.who !== who || ms < run.last - 3000 || ms - run.last > UNMEASURED * 1000) {
        ({ gone, changed } = drop());
        run = { f, who, last: ms };
        base = null;
      }
      run.last = Math.max(run.last, ms);
      straighten(words, base?.words.at(-1));
      const [more, ...rest] = divide(base?.words ?? [], words), made = [];
      const say = (over, said) => {
        if (draft) over.draft = said.length ? said : null; else { over.words.push(...said); over.draft = null; }
        changed.push(settle(over));
      };
      if (base) { if (more.length || base.draft) say(base, more); } else rest.unshift(more);
      // Those of a draft are kept for what replaces it, so that nothing jumps.
      const overs = rest.map((said, i) => {
        const over = fresh[i] ?? { run, f, ms: 0, last: 0, words: [], draft: null };
        if (!fresh[i]) made.push(over);
        over.ms = said[0].ms;
        say(over, said);
        return over;
      });
      gone.push(...fresh.slice(overs.length));
      fresh = draft ? overs : [];
      if (!draft) base = overs.at(-1) ?? base;
      return { made, changed, gone };
    },
    /** Whoever keeps the overs has let go of this one, so nothing is added to it any more. */
    forget(over) {
      fresh = fresh.filter((o) => o !== over);
      if (base === over) base = null;
    },
  };
}

/** What a server says was said, made safe: [{ text, sure, pause, ms }]. `began` is when it began, and `timeOf` tells when a word was said. */
function clean(words, began, timeOf) {
  if (!Array.isArray(words)) return [];
  let ms = began;
  return words.slice(0, MOST_WORDS).flatMap((w) => {
    const text = typeof w?.text === 'string' ? w.text.trim().slice(0, MOST_LETTERS) : '';
    if (!text) return [];
    const at = w.at ? timeOf(w.at) : null;
    // Words follow one another, and no piece lasts for minutes.
    if (Number.isFinite(at) && at > ms && at < began + 120_000) ms = at;
    return [{ text, sure: Number.isFinite(w.sure) ? w.sure : 0, pause: Number.isFinite(w.pause) ? Math.min(MOST_PAUSE, Math.max(0, w.pause)) : 0, ms }];
  });
}

const letters = (words) => words.reduce((n, w) => n + w.text.length + 1, 0);
// "Mr." and the letters of "U.S." end no sentence, and neither does what goes on in small letters.
const SHORT = /^(\p{L}\.)+$|^(mr|mrs|ms|dr|st|vs|no|approx)\.$/iu;
const ended = (word, next) => /[.?!…]["'”’)\]]*$/.test(word.text) && !SHORT.test(word.text) && !/^\p{Ll}/u.test(next.text);
const newLine = (last, word, long) => word.pause >= NEW_LINE || ended(last, word) && (word.pause >= NEW_LINE / 2 || long > LONG_LINE);

/** Moves middling pauses that lie a word or two beside the end of a sentence to that end. `last` is the word before these. */
function straighten(words, last) {
  const ends = words.map((w, i) => { const before = words[i - 1] ?? last; return !!before && ended(before, w); });
  words.forEach((w, i) => {
    if (w.pause < NEW_LINE || w.pause >= NEW_OVER || ends[i]) return;
    for (let far = 1; far <= BESIDE; far++) {
      const to = [i - far, i + far].find((n) => ends[n]);
      if (to === undefined) continue;
      words[to].pause = Math.max(words[to].pause, w.pause);
      w.pause = 0;
      return;
    }
  });
}

/** The lines of one entry, each a list of its words. */
export function linesOf(words) {
  const lines = [];
  let long = 0;
  words.forEach((w, i) => {
    if (!i || newLine(words[i - 1], w, long)) { lines.push([]); long = 0; }
    lines.at(-1).push(w);
    long += w.text.length + 1;
  });
  return lines;
}

/** Divides the words of a piece. The first list goes on with the entry that has the words `before`
 *  and may be empty, and each further one is an entry of its own. What was there before is never divided again. */
function divide(before, words) {
  const out = [[]];
  let long = letters(before), line = letters(linesOf(before).at(-1) ?? []), last = before.at(-1);
  words.forEach((w, i) => {
    const starts = last && newLine(last, w, line);
    if (last && (w.pause >= NEW_OVER || starts && long > LONG_OVER)) { out.push([]); long = line = 0; } else if (starts) line = 0;
    out.at(-1).push(w);
    long += w.text.length + 1;
    line += w.text.length + 1;
    last = w;
    if (long <= TOO_LONG) return;
    // The server cuts pieces where it is quiet, so a new piece counts as a very short pause.
    const now = out.at(-1), start = i + 1 - now.length;
    let head = long - letters(now), at = -1, longest = 0;
    now.forEach((x, k) => {
      const pause = Math.max(x.pause, start + k === 0 ? .01 : 0);
      if (head >= LONG_OVER / 2 && pause > longest) { longest = pause; at = k; }
      head += x.text.length + 1;
    });
    if (at < 0) return;
    out.push(now.splice(at));
    long = letters(out.at(-1));
    line = letters(linesOf(out.at(-1)).at(-1));
  });
  return out;
}
