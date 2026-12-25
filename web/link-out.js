// Other programs on the owner's network: which receiver they steer and hear, and what they did to it.
import { specOf } from './link.js';
import { isOwner } from './state.js';
import { el, text, toast } from './util.js';

const NONE = { control: null, raw: null, sound: null, state: { chosen: null, steered: 0 } };
let now = NONE, news = null, chose = null; // `chose` is the receiver this page chose since it was opened
let apply = () => {}, redraw = () => {};

/** `applied` takes over what a program did: an id and a spec. `drawn` shows which receiver is chosen. */
export function connectLinks(applied, drawn) { apply = applied; redraw = drawn; }

/** Whether there is anything to choose a receiver for. */
export const canLink = () => isOwner() && !!(now.control || now.sound);
export const isLinked = (r) => !!r.linked && r.linked === now.state.chosen?.id;

async function ask(body) {
  try {
    const reply = await fetch('/api/links', body && { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
    // 409 says that a program was faster, and what it did.
    if (reply.ok || reply.status === 409) return await reply.json();
    if (body) toast(await reply.text() || 'That did not work. Try again.');
  } catch { if (body) toast('The server can\'t be reached.'); }
  return null;
}

function take(state) {
  const before = now.state;
  now = { ...now, state };
  if (state.chosen && state.steered > before.steered) apply(state.chosen);
  if (state.chosen?.id !== before.chosen?.id) redraw();
}
function stop() { news?.close(); news = null; }

/** The windows of another band are back: take over what a program did to one of them meanwhile. */
export const catchUp = () => { if (canLink() && now.state.chosen) apply(now.state.chosen); };

/** After every welcome: is anything switched on, and what happened meanwhile? */
export async function loadLinks() {
  stop();
  const reply = isOwner() ? await ask() : null, before = chose;
  now = reply ?? NONE;
  redraw();
  if (!canLink()) return;
  if (now.state.chosen) apply(now.state.chosen); else if (before?.el.isConnected) choose(before); // the server was restarted
  stop();
  news = new EventSource('/api/links/follow');
  news.onmessage = ({ data }) => { try { take(JSON.parse(data)); } catch { /* not for us */ } };
}

async function choose(r) {
  r.linked ??= `rx-${crypto.getRandomValues(new Uint32Array(2)).join('-')}`;
  const reply = await ask({ do: 'choose', id: r.linked, seen: now.state.steered, spec: specOf(r) });
  if (!reply) return false;
  chose = r;
  const { state, ...rest } = reply;
  now = { ...rest, state: now.state };
  take(state);
  return true;
}
export async function toggleLink(r) {
  if (isLinked(r)) return unlink(r);
  if (await choose(r)) toast(now.control ? `Other programs can tune receiver ${r.id} now.` : `The live sound comes from receiver ${r.id} now.`);
}
/** Let go of a receiver, also because its window closes. */
export async function unlink(r) {
  if (!isLinked(r)) return;
  chose = null;
  clearTimeout(r.tellingOut);
  const reply = await ask({ do: 'release', id: r.linked });
  if (reply) take(reply.state);
}
/** Changed by hand: a program that asks gets the new frequency. */
export function tellLink(r) {
  if (!isLinked(r) || r.tellingOut) return;
  r.tellingOut = setTimeout(() => { r.tellingOut = 0; if (isLinked(r)) choose(r); }, 80);
}

const used = (n) => n ? ` ${n === 1 ? 'One program is' : `${n} programs are`} connected.` : '';
const place = (link, words) => !link ? 'Off' : link.trouble ? `It could not start: ${link.trouble}.` : `At ${link.at}. ${words}${used(link.used)}`;
/** Part of the station's page. `row`, `section` and `act` build things the way all settings do. */
export function linksPart(row, section, act) {
  const box = el('div'), draw = () => {
    const rows = [row('Tune a receiver', place(now.control, 'Choose the receiver with “Control” among its controls. The band stays as it is.')), row('Raw signal', place(now.raw, 'Programs see a radio stick there. It hears what your radios hear, and can\'t move them.'))];
    if (now.sound) {
      const link = new URL(`/api/sound.wav?token=${encodeURIComponent(now.sound.token)}`, location.href).href, field = el('input');
      Object.assign(field, { value: link, readOnly: true });
      field.onfocus = () => field.select();
      rows.push(row('Live sound', `Whoever has this address hears the receiver you chose, so keep it to yourself.${used(now.sound.used)}`, field,
        act('Copy', async () => { try { await navigator.clipboard.writeText(link); toast('Copied.'); } catch { field.focus(); toast('Copy it from the field.'); } }),
        act('New address', async () => { const reply = await ask({ do: 'new_token' }); if (reply) { now = { ...now, sound: reply.sound }; draw(); toast('The old address no longer works.'); } })));
      for (const b of rows.at(-1).querySelectorAll('button')) b.setAttribute('aria-label', b.textContent);
      field.setAttribute('aria-label', 'Address of the live sound');
    } else rows.push(row('Live sound', 'Off'));
    box.replaceChildren(...rows);
  };
  draw();
  ask().then((reply) => { if (reply && box.isConnected) { now = { ...reply, state: now.state }; draw(); } });
  return [...section('Other programs on your network', 'Such as WSJT-X, fldigi and loggers. You switch these on in config.toml, which also says what to mind.'), box];
}
