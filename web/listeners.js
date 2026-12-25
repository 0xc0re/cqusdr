// Who is listening, for the owner and helpers: a page of the settings.
import { countryName } from './people.js';
import { isOwner } from './state.js';
import { el, text, toast } from './util.js';

let state = null, timer = 0;

async function ask(method, body) {
  try {
    const reply = await fetch('/api/listeners', { method, headers: { 'Content-Type': 'application/json' }, body: body && JSON.stringify(body) });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'That did not work. Try again.');
  } catch { toast('The server can\'t be reached.'); }
  return null;
}
const since = (ms) => { const min = Math.max(0, Math.round((Date.now() - ms) / 60_000)); return min < 1 ? 'just now' : min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${min % 60} min`; };
const until = (ms) => ms == null ? 'for good' : `until ${new Date(ms).toLocaleString([], { weekday: 'short', hour: '2-digit', minute: '2-digit' })}`;

/** The page's contents. `row` and `act` build a line and a button the way all settings do. */
export function listenersPage(row, act) {
  const box = el('div'), draw = () => {
    if (!state) return box.replaceChildren(text('p', 'One moment…', 'why'));
    const change = async (body) => { const now = await ask('POST', body); if (now) { state = now; draw(); } };
    const { here, blocked } = state, visitors = here.filter((p) => !p.owner);
    const out = [text('p', `${visitors.length === 1 ? '1 visitor' : `${visitors.length || 'No'} visitors`} now. ${isOwner() ? 'Addresses are shown to you only and are not kept, except for those you block.' : 'You see only the beginning of each address.'}`, 'why')];
    for (const p of here) {
      const from = p.country ? `${p.address}, ${countryName(p.country)}` : p.address;
      out.push(p.owner ? row(from, `${p.name ?? (isOwner() ? 'You' : 'The owner')}, ${since(p.since_ms)}`) : row(from, `Here for ${since(p.since_ms)}`,
        act('End', () => change({ do: 'send_away', id: p.id })), act('Block for a day', () => change({ do: 'send_away', id: p.id, hours: 24 })), act('Block', () => change({ do: 'send_away', id: p.id, hours: 0 }))));
    }
    if (blocked.length) out.push(text('h4', 'Blocked'));
    for (const [network, { until_ms, by, id }] of blocked) {
      const back = act('Let in again', () => change(isOwner() ? { do: 'allow', network } : { do: 'let_in', id }));
      out.push(row(network, `Kept out ${until(until_ms)}, with everyone from the same home. ${by ? `By ${by}.` : isOwner() ? '' : 'By the owner.'}`, ...(isOwner() || id ? [back] : [])));
    }
    box.replaceChildren(...out);
  };
  const look = async () => { const now = await ask('GET'); if (now) { state = now; if (box.isConnected || !timer) draw(); } };
  draw();
  look();
  clearInterval(timer);
  timer = setInterval(() => { if (box.isConnected) look(); else { clearInterval(timer); timer = 0; } }, 5000);
  return [text('h3', 'Listeners'), box];
}
