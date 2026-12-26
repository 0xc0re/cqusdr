// Time. The server counts samples; here everything is in milliseconds since 1970
// by the server's clock, so rows, words and sound from any band line up.
import { longestQuiet, send } from './connection.js';
import { station } from './state.js';
import { clamp } from './util.js';

const epochs = new Map();
const MOST = 16; // what comes late is from the band before, not from one of yesterday
let current = null;
let ahead = Date.now() - performance.now(), known = false;
let skew = 0; // the server's clock against this computer's, which also runs while it sleeps
let head = { live: true, paused: false, ms: 0, since: 0 };
let seekTimer = 0, seekWaiting = false, answer = null;
// Rows of now: when the last one came and what moment it shows, how far ahead of this
// computer's clock the promptest was, and how much later than that the last one came.
let rowAt = performance.now(), rowMs = null, prompt = null, promptAt = 0, late = 0;
let agreed = true; // the server has answered our last jump
let cut = null;    // where we were in the past when the connection was lost
const DRIFT = 1e-4; // the radio's clock and this computer's may part by this much

export function resetEpochs() { epochs.clear(); known = false; }
export function setEpoch(e) {
  if (e.id !== current?.id || e.started_ms !== current.started_ms) { prompt = rowMs = null; late = 0; }
  epochs.delete(e.id); // the latest is last
  epochs.set(e.id, e);
  if (epochs.size > MOST) epochs.delete(epochs.keys().next().value);
  current = e;
  known = false;
}
export const epoch = () => current;
export const rateOf = (id) => epochs.get(id)?.rate ?? 0;
/** Milliseconds for a position in the signal, or null when its band is unknown. */
export function timeOf(at) {
  const e = epochs.get(at.epoch);
  return e ? e.started_ms + at.sample * 1000 / e.rate : null;
}

/** Learn what "now" means from a row that just arrived. */
export function sawRow(ms) {
  const quiet = longestQuiet();
  if (!head.live || !agreed) return;
  const now = performance.now(), offset = ms - now;
  if (prompt != null) {
    prompt -= (now - promptAt) * DRIFT;
    // The server went on talking while no row came: the radio paused, and what it missed isn't lateness.
    const paused = now - rowAt;
    if (rowMs != null && paused - quiet > 800) prompt -= Math.max(0, paused - (ms - rowMs));
  }
  prompt = Math.max(prompt ?? offset, offset);
  promptAt = rowAt = now;
  rowMs = ms;
  late = prompt - offset;
  if (!known || Math.abs(offset - ahead) > 3000) { ahead = offset; known = true; } else ahead += (offset - ahead) * .1;
  skew = live() - Date.now();
}

/** Seconds the waterfall is behind the radio, as far as the rows tell. */
export const behind = () => late / 1000;
/** Milliseconds since a row of now came, or since one could be expected. */
export const sinceRow = () => performance.now() - rowAt;
/** The moment the last one shows, or null. */
export const lastRow = () => rowMs;
/** As clocks on the wall here show it. */
export const clockTime = (ms) => new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });

export const live = () => performance.now() + ahead;
export function playhead() {
  if (head.live) return live();
  return head.paused ? head.ms : Math.min(live(), head.ms + performance.now() - head.since);
}
export const isLive = () => head.live;
export const isPaused = () => head.paused;
export const secondsAgo = () => head.live ? 0 : Math.max(0, (live() - playhead()) / 1000);

/** The timeline is ten minutes wide, or longer if the server keeps more. */
export const span = () => Math.max(600, station.historySeconds);
/** How far back there is anything to hear on this band. */
export function reach() {
  const kept = station.historySeconds + (performance.now() - station.historyAt) / 1000;
  const onBand = current ? (live() - current.started_ms) / 1000 : 0;
  return clamp(Math.min(kept, onBand), 0, span());
}
/** Whether a moment can still be heard on this band. */
export const keeps = (ms) => (live() - ms) / 1000 < reach() - 1;
/** Until its memory is full a station drops nothing, and how much fits is not known yet. */
const isFilling = () => !!current && station.historySeconds > (live() - performance.now() + station.historyAt - current.started_ms) / 1000 - 5;
/** For how many seconds from now the station keeps it. Without end while its memory still fills. */
export const keptFor = (ms) => isFilling() ? Infinity : station.historySeconds + (performance.now() - station.historyAt - live() + ms) / 1000;

/** Go to a moment. Near zero means live. */
export function seek(seconds) {
  seconds = clamp(seconds, 0, reach());
  if (seconds < 1) seconds = 0;
  if (head.paused) send('pause', { on: false });
  head = { live: !seconds, paused: false, ms: live() - seconds * 1000, since: performance.now() };
  // While dragging, tell the server at most a few times a second.
  if (seekTimer) { seekWaiting = true; return; }
  sendSeek();
}
function sendSeek() {
  seekWaiting = false;
  answer = null;
  agreed = false;
  send('seek', { seconds_ago: secondsAgo() });
  holdAnswers();
}
function holdAnswers() {
  clearTimeout(seekTimer);
  seekTimer = setTimeout(() => { seekTimer = 0; if (seekWaiting) sendSeek(); else if (answer) onPlayhead(answer); }, 200);
}

export function pause(on) {
  if (on === head.paused) return;
  head = { live: false, paused: on, ms: playhead(), since: performance.now() };
  send('pause', { on });
}

/** The server's word on where we are. */
export function onPlayhead(m) {
  // Not while dragging, or the hand and the server would pull at the line together.
  if (seekTimer) { answer = { ...m, since: m.since ?? performance.now() }; return; }
  answer = null;
  expectRows();
  const ms = timeOf(m.at);
  if (ms != null) head = { live: m.live && !m.paused, paused: m.paused, ms, since: m.since ?? performance.now() };
}

/** After reconnecting, or on another band, everyone starts at live again. */
export function goLive() { answer = null; expectRows(); head = { live: true, paused: false, ms: 0, since: 0 }; }
function expectRows() { agreed = true; rowAt = performance.now(); }

/** The connection is lost: remember the moment being played. */
export function keepPlace() { if (!head.live) cut ??= { head, ms: playhead() }; }
/** That moment, or wherever the hand has gone since. Null for live. */
export function placeKept() {
  const place = head.live ? null : { ms: cut?.head === head ? cut.ms : playhead(), paused: head.paused, band: station.band?.id };
  cut = null;
  return place;
}
/** Go back there. False when the station doesn't have it any more. */
export function returnTo({ ms, paused }) {
  ahead = Date.now() + skew - performance.now(); // which may have stood still while the computer slept
  const ago = (live() - ms) / 1000;
  if (!current || ms < current.started_ms || ago > station.historySeconds - 1) return false;
  head = { live: false, paused, ms, since: performance.now() };
  if (paused) send('pause', { on: true });
  send('seek', { seconds_ago: Math.max(0, ago) });
  holdAnswers(); // the one to the pause says another moment
  return true;
}
