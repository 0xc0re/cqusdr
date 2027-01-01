// The station itself: what visitors see first, whose it is, where it stands, and the bookmarks it gives to all.
import { importBookmarks, importGuide, importRepeaters } from './bookmarks.js';
import { aboutFile, setStation, stationNow, stationReply } from './station-store.js';
import { choose, field, lead, note, openPage, pick, redraw, row, tell, way } from './settings-kit.js';
import { el, keysOf, text } from './util.js';
import type { Region } from './protocol-types.js';
import type { Field } from './settings-kit.js';

const REGIONS: Record<Region, string> = { americas: 'The Americas', europe_africa: 'Europe, Africa, north of Asia', asia_oceania: 'Rest of Asia, Oceania' };

export function stationPage(): HTMLElement[] {
  const s = stationNow(), all = stationReply();
  if (!all) return [text('p', 'One moment…', 'why')];
  const door = el('div', 'door'), title = text('b', s.name || all.usual_name), words = text('p', s.about || all.usual_about);
  door.setAttribute('role', 'group');
  door.setAttribute('aria-label', 'What visitors see first');
  door.append(title, words);
  const name = field(s.name, (v) => void setStation({ name: v }, v ? `The station is called ${v} now.` : 'It has its usual name again.'), { placeholder: all.usual_name, autocapitalize: 'words' });
  const about = field(s.about, (v) => void setStation({ about: v }, 'The sentence for visitors is changed.'), { maxLength: 140, placeholder: all.usual_about, autocapitalize: 'sentences' });
  // As it is typed, wherever the page stands by then.
  const show = (i: Field, tag: string, usual: string) => { i.oninput = ({ currentTarget: me }) => { const e = document.querySelector(`#set .door ${tag}`); if (e && me instanceof HTMLInputElement) e.textContent = me.value.trim() || usual; }; };
  show(name, 'b', all.usual_name);
  show(about, 'p', all.usual_about);
  const mark = (value: string | undefined, key: 'call' | 'grid', most: number, title: string) => field(value, (v) => void setStation({ [key]: v }, v ? `${title}: ${v.toUpperCase()}` : `${title}: none`), { maxLength: most, autocapitalize: 'characters', className: 'short' });
  const file = aboutFile();
  return [...(file ? [note(...file)] : []), door, row('Name', '', name), row('A sentence for visitors', '', about),
    row('Call sign', 'As the holder of the license', mark(s.call, 'call', 12, 'Call sign')),
    row('Grid square', 'Where the antenna is, such as FN42. Six characters are more exact.', mark(s.grid, 'grid', 6, 'Grid square')),
    row('Part of the world', `For the parts of new bands and their digital modes.${s.region ? '' : ` Now: ${REGIONS[all.region_guess] ?? REGIONS.americas}.`}`, pick([['', 'By the grid square'], ...Object.entries(REGIONS)], s.region ?? '', (v) => { const to = keysOf(REGIONS).find((r) => r === v); setStation({ region: to ?? null }, `Part of the world: ${to ? REGIONS[to] : 'by the grid square'}`); })),
    way('Bookmarks for everyone', 'Bring in repeaters, bookmarks or a shortwave guide from a file', '', () => openPage('files'))];
}

let offer: HTMLElement | null = null; // repeaters from a file, until they are added or not
export function filesPage(): HTMLElement[] {
  if (offer) return [offer];
  const show = (e: HTMLElement) => { offer = e; redraw(); }, done = () => { offer = null; redraw(); };
  return [lead('Everyone sees them in Bookmarks.'),
    row('Repeaters', 'A CSV file from CHIRP or a repeater directory', ...choose('Choose a file', '.csv,.txt,text/csv', (f) => importRepeaters(f, show, done, tell), 'List of repeaters')),
    row('Bookmarks from OpenWebRX', 'Its bookmarks.json', ...choose('Choose a file', '.json', (f) => importBookmarks(f, tell), 'Bookmarks of OpenWebRX')),
    row('Shortwave guide', 'The eibi.json of OpenWebRX+, to name stations on the waterfall', ...choose('Choose a file', '.json', (f) => importGuide(f, tell), 'Shortwave guide'))];
}
export const forgetOffer = (): void => { offer = null; };
