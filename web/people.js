// Who may do what here, and who may come in: a page of the settings, for the owner. Changes are saved at once.
import { el, text, toast } from './util.js';

const RANKS = { helper: 'Helper', owner: 'Owner' };
const TIMES = [[0, 'As long as they like'], [1800, '30 minutes'], [3600, 'One hour'], [7200, '2 hours'], [10800, '3 hours'], [21600, '6 hours']];
const PAUSES = [[300, '5 minutes'], [900, '15 minutes'], [1800, '30 minutes'], [3600, 'One hour'], [21600, '6 hours']];
const QUIET = [[0, 'For ever'], [1800, '30 minutes'], [3600, 'One hour'], [7200, '2 hours'], [14400, '4 hours']];
const WHICH = { everyone: 'All countries', except: 'All but those I choose', only: 'Only those I choose' };
let team = null, door = null, made = null;

const names = new Intl.DisplayNames(['en'], { type: 'region' });
export function countryName(code) { try { return names.of(code) ?? code; } catch { return code; } }

async function ask(method, path, body) {
  try {
    const plain = body && !(body instanceof Blob), reply = await fetch(path, { method, ...(plain && { headers: { 'Content-Type': 'application/json' } }), body: plain ? JSON.stringify(body) : body });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'That did not work. Try again.');
  } catch { toast('The server can\'t be reached. Nothing was changed.'); }
  return null;
}

/** A number that isn't on the list was written into the file by hand. It stays until another is chosen. */
function pick(options, value, set) {
  const s = el('select'), known = options.some(([v]) => String(v) === String(value));
  s.append(...(known ? options : [...options, [value, `${Math.round(value / 60)} minutes`]]).map(([v, name]) => Object.assign(text('option', name), { value: v })));
  s.value = value;
  s.onchange = () => set(s.value);
  return s;
}
function labeled(e, name) { e.setAttribute('aria-label', name); return e; }

/** The page's contents. `row`, `section` and `act` build things the way all settings do. */
export function peoplePage({ row, section, act }) {
  const people = el('div'), visits = el('div');
  made = null; // it was shown, and isn't again
  /** Say it again before it happens, for what can't be undone. */
  const sure = (name, words, go) => {
    const b = act(name, () => { if (b.dataset.sure) return go(); b.dataset.sure = 'yes'; b.textContent = words; });
    b.onblur = () => { delete b.dataset.sure; b.textContent = name; };
    return b;
  };
  /** Draw a part anew, and leave the keyboard where it was. */
  const fill = (box, rows) => {
    const all = () => [...box.querySelectorAll('button,input,select')], at = all().indexOf(document.activeElement);
    box.replaceChildren(...rows);
    if (at > -1) (all()[at] ?? all().at(-1))?.focus({ preventScroll: true });
  };

  const change = async (body, words) => {
    const now = await ask('POST', '/api/people', body);
    if (now) { team = now.people; made = now.made; toast(words); }
    drawPeople();
    return !!now;
  };
  const drawPeople = () => {
    if (!team) return fill(people, [text('p', 'One moment…', 'why')]);
    const out = [];
    if (made) {
      const note = el('div', 'keep'), copy = act('Copy', async () => { try { await navigator.clipboard.writeText(made.key); toast('Copied.'); } catch { toast('Select it and copy it by hand.'); } });
      const words = text('p', made.key, 'key');
      note.append(text('b', `The pass-phrase of ${made.name}`), words, text('p', 'It is shown only now. Give it to them in a safe way, together with their name.'), copy);
      out.push(note);
    }
    for (const p of team) {
      const rank = labeled(pick(Object.entries(RANKS), p.rank, (v) => change({ do: 'set_rank', id: p.id, rank: v }, `${p.name} is ${v === 'owner' ? 'an owner' : 'a helper'} now, and has to sign in again.`)), `What ${p.name} may do`);
      out.push(row(p.name, p.here ? 'Signed in now' : `Since ${new Date(p.since_ms).toLocaleDateString()}`, rank,
        labeled(sure('New pass-phrase', 'The old one stops working', () => change({ do: 'new_key', id: p.id, key: null }, `${p.name} has a new pass-phrase.`)), `New pass-phrase for ${p.name}`),
        labeled(sure('Remove', 'Remove for good', () => change({ do: 'remove', id: p.id }, `${p.name} can no longer sign in.`)), `Remove ${p.name}`)));
    }
    const name = labeled(el('input'), 'Name'), key = labeled(el('input'), 'Pass-phrase'), rank = labeled(pick(Object.entries(RANKS), 'helper', () => {}), 'What they may do');
    Object.assign(name, { placeholder: 'Name', maxLength: 30, autocomplete: 'off', spellcheck: false });
    Object.assign(key, { type: 'password', placeholder: 'Made up for them', maxLength: 128, autocomplete: 'new-password' });
    const add = act('Add', async () => {
      if (!name.value.trim()) { toast('Say who it is first.'); return name.focus(); }
      const who = name.value.trim(), kept = [who, key.value, rank.value];
      if (!await change({ do: 'add', name: who, rank: rank.value, key: key.value || null }, `${who} can sign in now.`)) {
        const [a, c, b] = people.querySelectorAll('.new input, .new select');
        [a.value, c.value, b.value] = [kept[0], kept[1], kept[2]];
      }
    });
    const fresh = row('Add someone', 'With a pass-phrase of at least 12 letters, or leave it empty and get one to give them', name, key, rank, add);
    fresh.classList.add('new');
    out.push(fresh);
    fill(people, out);
  };

  const set = async (rules) => {
    const now = await ask('PUT', '/api/door', { ...door.rules, ...rules });
    if (now) { door = now; toast('Saved.'); }
    drawVisits();
  };
  const flip = (on, go) => { const b = el('button', 'sw'); b.setAttribute('role', 'switch'); b.setAttribute('aria-checked', !!on); b.onclick = go; return b; };
  const drawVisits = () => {
    if (!door) return fill(visits, []);
    const { rules, list, you } = door, out = section('How long visitors stay', 'Those who sign in stay as long as they like.');
    out.push(row('Listening in one go', 'They are told five minutes before it ends.', pick(TIMES, rules.listen_s, (v) => set({ listen_s: +v }))));
    if (rules.listen_s) out.push(row('Then a pause of', 'Before they can come back. Someone else who shares their address may have to wait too.', pick(PAUSES, rules.pause_s, (v) => set({ pause_s: +v }))));
    out.push(row('A page nobody touches stays connected', 'Two minutes before the end it asks whether somebody is there. After it, one click brings the page back.', pick(QUIET, rules.idle_s, (v) => set({ idle_s: +v }))));
    out.push(...section('Programs', 'Search engines are asked to show the front page only.'),
      row('Turn programs away', 'What never loads the page, or doesn\'t behave like it. Browsers and screen readers come in, and so does everything on your own network.', flip(rules.robots, () => set({ robots: !rules.robots }))));
    out.push(...section('Countries', 'By where an address was registered, which is not always where someone is. You, those you added and your own network always come in.'), ...countryRows(rules, list, you));
    fill(visits, out);
  };
  const countryRows = (rules, list, you) => {
    const file = el('input'), out = [];
    Object.assign(file, { type: 'file', accept: '.bin', hidden: true });
    file.onchange = async () => {
      const [chosen] = file.files;
      file.value = '';
      if (!chosen) return;
      if (chosen.size > 16 * 2 ** 20) return toast('That file is too big to be the list.');
      const now = await ask('POST', '/api/door/countries', chosen);
      if (now) { door = now; toast('The list is in use.'); drawVisits(); }
    };
    const day = String(list?.day ?? '').replace(/^(\d{4})(\d\d)(\d\d)$/, '$1-$2-$3');
    out.push(row('The list of addresses', list ? `From ${day}, with ${list.codes.length} countries. Addresses move, so renew it now and then.` : 'None yet, so all countries are let in. Run tools/countries.py on your computer and choose the file it makes.', act('Choose a file', () => file.click()), labeled(file, 'List of addresses')));
    if (!list && rules.which === 'everyone') return out;
    const chosen = rules.countries, more = (list?.codes ?? []).filter((c) => !chosen.includes(c)).map((c) => [c, countryName(c)]).sort((a, b) => a[1].localeCompare(b[1]));
    const which = pick(Object.entries(WHICH), rules.which, (v) => {
      if (v === 'only' && !chosen.length) { toast('Choose the countries to let in first.'); return drawVisits(); }
      set({ which: v });
    });
    const who = you.near ? 'You are on the station\'s own network now.' : `You come from ${you.country ? countryName(you.country) : 'a place the list doesn\'t know'} now.`;
    out.push(row('Let in', `${rules.which === 'only' ? 'Addresses that aren\'t on the list are kept out too. ' : ''}${who}`, which));
    if (more.length) out.push(row('Choose a country', rules.which === 'only' ? 'It is let in.' : rules.which === 'except' ? 'It is kept out.' : 'Nothing changes until you say above what the choice means.', pick([['', 'Choose'], ...more], '', (c) => c && set({ countries: [...chosen, c].sort() }))));
    for (const c of chosen) out.push(row(countryName(c), rules.which === 'only' ? 'Let in' : rules.which === 'except' ? 'Kept out' : 'Chosen', labeled(act('Remove', () => set({ countries: chosen.filter((o) => o !== c) }), rules.which === 'only' && chosen.length === 1), `Remove ${countryName(c)}`)));
    const home = rules.always.includes(you.network);
    if (rules.which !== 'everyone') {
      for (const n of rules.always) out.push(row(n, n === you.network ? 'Always let in. You are there now.' : 'Always let in', labeled(act('Remove', () => set({ always: rules.always.filter((o) => o !== n) })), `Remove ${n}`)));
      if (!you.near && !home) out.push(row('The network you are on now', 'Always let in whoever is there, wherever the list says it is', act('Let it in', () => set({ always: [...rules.always, you.network] }))));
    }
    return out;
  };

  drawPeople();
  drawVisits();
  Promise.all([ask('GET', '/api/people'), ask('GET', '/api/door')]).then(([all, rules]) => {
    if (!people.isConnected) return;
    if (all) { team = all.people; drawPeople(); }
    if (rules) { door = rules; drawVisits(); }
  });
  return [text('h3', 'People'), text('p', 'Your key opens everything. Give others a name and a pass-phrase of their own instead. A helper changes the band at once, ends connections, tidies the chat and looks after everyone\'s bookmarks, but sees nothing that is private and none of your settings. An owner can do all that you can.', 'why'), people, visits];
}
