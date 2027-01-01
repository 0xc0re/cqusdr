// Signing in: the owner with the station's key alone, everyone they added with a name and pass-phrase.
// The server keeps the session in a cookie this page can't read.
import { askHelp } from './ask-help.js';
import { reconnect } from './connection.js';
import { isHelper, listRights, mayDo, save, station, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { el, text, toast } from './util.js';
import type { SideWindow } from './windows.js';

const win: SideWindow = side('own', 'Sign in', 100, 330, 220, () => shutSide(win));
const form = el('form', 'ask'), name = el('input'), key = el('input');
Object.assign(name, { autocomplete: 'username', placeholder: 'Name', maxLength: 60, autocapitalize: 'off', spellcheck: false });
Object.assign(key, { type: 'password', autocomplete: 'current-password', placeholder: 'Pass-phrase or owner\'s key', required: true });
name.setAttribute('aria-label', 'Name. Leave it empty with the owner\'s key.');
key.setAttribute('aria-label', 'Pass-phrase or owner\'s key');
form.append(name, key, text('button', 'Sign in'));
win.body.append(form, text('p', 'With the owner\'s key, leave the name empty.'));

export function openSignIn(): void { openSide(win); name.focus(); }

form.onsubmit = async (e) => {
  e.preventDefault();
  const who = name.value.trim(), reply = await post('/api/sign-in', { ...(who && { name: who }), key: key.value });
  if (!reply?.ok) return toast(reply && [401, 429, 503].includes(reply.status) ? await reply.text() : 'Signing in is not possible right now.');
  name.value = key.value = '';
  shutSide(win);
  leaveVisitorView();
  toast('Signed in.');
  entering = true;
  reconnect(); // the new connection carries the session
};
/** Whoever signs in gets everything they may do, whatever they last looked at. */
function leaveVisitorView(): void { store.visitorView = false; save(); }

let entering = false, leaving = false, ended = false;
/** True once it is done. */
export async function signOut(): Promise<true | void> {
  leaving = true;
  const reply = await post('/api/sign-out');
  if (!reply?.ok) { leaving = false; return toast('Signing out did not work. Try again.'); }
  leaveVisitorView();
  toast('Signed out.');
  reconnect();
  return true;
}
async function post(path: string, body?: object): Promise<Response | null> {
  try {
    return await fetch(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: body ? JSON.stringify(body) : null });
  } catch { return null; }
}

const SIGNED_OUT = 'You signed out.', ENDED = 'You are no longer signed in.';
/** Whether a connection ended because its session did. */
export const endsSession = (reason: string | undefined): boolean => reason === SIGNED_OUT || reason === ENDED;
/** The server can't always tell who ended a session: this page, another tab, the owner or time. */
export function whyLost(reason: string | undefined): string | undefined {
  if (reason !== SIGNED_OUT && reason !== ENDED) return reason;
  leaveVisitorView();
  if (leaving) return SIGNED_OUT;
  ended = true;
  return ENDED;
}
/** What a helper may do, after `words`, with the way to the topic about it. */
export function tellRights(words: string): void {
  const all = listRights(mayDo);
  toast(`${words} ${all ? `You may: ${all}.` : 'Your owner has given you no rights beyond those of visitors.'}`, () => askHelp('settings:listeners'), 15_000, 'Help');
}
/** Connected again: who has just signed in as a helper is told what they may do, and who no longer is what they
 *  were hears it once more, or nobody would know why the page has changed. */
export function tellEnded(): void {
  if (entering && isHelper()) tellRights('Signed in as a helper.');
  if (ended && station.role !== 'owner' && !isHelper()) toast(`${ENDED} Sign in again if you need to.`);
  entering = leaving = ended = false;
}
