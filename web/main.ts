// Starts everything, answers the server's station-wide messages and runs the drawing loop.
import { connect, on } from './connection.js';
import { goLive, isPaused, keepPlace, live, playhead, onPlayhead, pause, placeKept, resetEpochs, returnTo, sawRow, secondsAgo, seek, setEpoch, span, timeOf } from './clock.js';
import { isHelper, isOwner, isTeam, listRights, mayDo, readBand, save, station, store, theBand } from './state.js';
import { farewell, hideNotice, notice } from './stay.js';
import { addRow } from './history.js';
import { drawWaterfall, forgetFloor } from './waterfall.js';
import { names } from './ramps.js';
import { drawDial } from './dial.js';
import { agoAt, lean, pick, setupRelief, tickRelief } from './relief.js';
import { PER_PIXEL, afterTap, isWaiting, setupFingers } from './fingers.js';
import { describe, forgetSignals, onSignals, under } from './signals.js';
import { setTop, askServer, freqAt, goal, land, shareAt, TOP, look, redraw, glideBy, isGliding, showAll, slideBy, stopGlide, takeChanged, takeStale, tickGlide, view, wholeBand, width, zoom } from './view.js';
import { onAudio, setupAudio } from './audio.js';
import { onCloseUp } from './close-up.js';
import { relink, retune } from './link.js';
import { catchUp, loadLinks } from './link-out.js';
import { clearReceivers, drawTags, findVoice, isOpenAt, landing, openAt, openFirst, openSignal, receivers, redrawWindows, rememberLayout, restoreLayout, selected, tickCloseUps, tickScan, tickStatus, tidyWindows, isScanning, setScan } from './receivers.js';
import { drawStage } from './receiver-window.js';
import { bandChanged, hangWindows, opens, opensAgain, placeAll, refit, wires } from './windows.js';
import { reopenDocked } from './dock.js';
import { loadThemes } from './themes.js';
import { setupQuickLook } from './quick-look.js';
import { drawTime, forgetActivity, onActivity, setupTimeline } from './timeline.js';
import { drawWords, forgetWords, tidyWords } from './words.js';
import { announce, comeBack, drawBands, drawRule, hideVote, rememberBand } from './bands.js';
import { closeClips, isGrabbing, lasso, setGrab, tickClips } from './grab.js';
import { drawMarks, forgetMarks, markAt, tickMarks } from './labels.js';
import { drawOthers, forgetOthers } from './others.js';
import { peeking, pointAt, setupPeek } from './peek.js';
import { aimedAt, dropAim, hideTip, highlight, lit, showAimed, showTip, step } from './scope.js';
import { dropOwn, offered, takeLink, writeAddress } from './share.js';
import { closeWelcome, drawWelcome, linkArrives, isAjar, linkWaits, openWelcome, stopReading, tellPrivacy } from './welcome.js';
import { toggleKit } from './kit.js';
import { bookmarksHere, loadBookmarks, redrawBookmarks, toggleBookmarks } from './bookmarks.js';
import { openActivity, toggleActivity } from './activity.js';
import { drawCaptions, showCC, tidyCaptions, toggleCC } from './captions.js';
import { tidyDay } from './day.js';
import { modeFor, pass } from './modes.js';
import { forgetPrivate } from './forget.js';
import { rollOff } from './heard.js';
import { tidyItems } from './map-items.js';
import { openPictures, tidyPictures } from './pictures.js';
import { redrawChat, showChat, toggleChat } from './chat.js';
import { toggleGallery } from './gallery.js';
import { openGoTo } from './go-to.js';
import { leaveWhole } from './whole.js';
import { helpNews, openHelpFor, openHelpForMode, toggleHelp } from './help.js';
import { askHelp, setupHelp } from './ask-help.js';
import { setupLockScreen } from './lock-screen.js';
import { toggleLogbook } from './logbook.js';
import { watchMarks } from './notify.js';
import { openSearch, toggleSearch } from './search.js';
import { tend } from './overview.js';
import { escape, fetchSettings, isOpen, news, openSettings, settingsPlaces, setupSettings, shut as shutSettings } from './open-settings.js';
import { endsSession, openSignIn, signOut, tellEnded, tellRights, whyLost } from './sign-in.js';
import { drawSilent } from './silent.js';
import { setupVolume } from './sound-page.js';
import { drawWorld, forgetPlaces, setupWorld } from './world.js';
import { drawTalk, forgetTalk, setupTalk } from './talk.js';
import { askTracesAgain, forgetTraces, onTrace, tidyTraces } from './traces.js';
import { choose, setupViews, showView } from './views.js';
import { drawFirst, setupFirst } from './first.js';
import { drawLine, sawSound, setupLine } from './line.js';
import { paintLevel } from './levels.js';
import { $, calm, canUndo, clamp, coarse, drag, hit, lying, readTab, small, tap, toast, typing, writeTab } from './util.js';
import type { Place } from './clock.js';
import type { Signal } from './signals.js';
import type { Station } from './state.js';

const scope = $('scope'), demo = new URLSearchParams(location.search).has('demo');
const RELOAD = ['Reload', () => location.reload()] as const;
let firstVisit = false; // waiting for the first signals, to open something on a new band

// ---------- messages about the station ----------
on('welcome', (m) => {
  const again = !!station.band, old = station.band?.id, place = placeKept();
  Object.assign(station, {
    name: m.station, role: m.role, listeners: m.listeners, maxReceivers: m.max_receivers, bands: m.bands.map(readBand),
    features: new Set(m.features),
    decoders: new Set(m.decoders.filter((d) => !d.unavailable).map((d) => d.id)),
    usual: new Map(m.decoders.map((d) => [d.id, d.usual.map((hz) => hz / 1000)])),
    missing: new Map(m.decoders.flatMap((d) => d.unavailable ? [[d.id, d.unavailable] satisfies [string, string]] : [])),
    historySeconds: m.history_s, historyAt: performance.now(),
  } satisfies Partial<Station>);
  document.title = m.station;
  resetEpochs();
  setEpoch(m.epoch);
  goLive();
  found();
  // Before the receivers open, so that they start at that moment. Our own band may be on another
  // radio, and is on its way then.
  if (place && place.band !== m.band && station.bands.find((b) => b.id === place.band)?.on) goingBack = place; else goBack(place, m.band);
  tellEnded();
  $('memb').hidden = !station.features.has('search');
  showChat(station.features.has('chat'));
  showCC();
  $('galb').hidden = !station.features.has('gallery');
  if (!demo) { loadBookmarks(); loadLinks(); }
  showRole();
  showView();
  if (old !== m.band) moveTo(m.band); else {
    station.band = station.bands.find((b) => b.id === old) ?? null;
    drawBands();
    askServer(true);
    askTracesAgain();
    relink();
  }
  reopenDocked();
  comeBack();
  rememberBand();
  if (isTeam()) $('hello').hidden = true;
  // Whoever has windows here gets what was shared with them on a small card instead.
  const gift = offered(), card = receivers.length && gift && gift.kind !== 'none';
  if (!again && !isTeam() && !card) openWelcome(() => { openSomething(); showSilent(); }, () => { firstVisit = false; });
  drawWelcome();
  showSilent();
});
/** Without a radio that works, the owner's next step is its page in the settings. */
function showSilent(): void { if (!demo) drawSilent(() => { leaveWhole(); openSettings(true); }, openSignIn); }
/** The owner switched the chat or captions on or off, or gave a helper other rights. */
on('features', (m) => {
  const [chat, captions] = ['chat', 'captions'].map((f) => station.features.has(f)), helped = isHelper(), rights = listRights(mayDo);
  station.features = new Set(m.features);
  if (helped && isHelper() && listRights(mayDo) !== rights) {
    tellRights('Your owner changed what you may do.');
    redrawChat();
    redrawBookmarks();
  }
  if (station.features.has('chat') !== chat) showChat(!chat);
  redrawWindows();
  showCC();
  // Voices that are open get theirs now. Where they end, the server has stopped them already.
  if (station.features.has('captions') && !captions) for (const r of receivers) if (r.rid != null) retune(r);
  reopenDocked();
  if (!demo) loadLinks();
  news();
  helpNews();
  drawRule();
});
on('band_changed', (m) => {
  const was = station.band?.id;
  setEpoch(m.epoch);
  goLive();
  moveTo(m.band);
  rememberBand();
  announce(m.by, theBand(), was);
  drawWelcome();
  goBack(goingBack);
});
on('bands', (m) => {
  station.bands = m.bands.map(readBand);
  const old = station.band, now = station.bands.find((b) => b.id === old?.id);
  if (now) station.band = now;
  drawBands();
  drawWelcome();
  showSilent();
  news();
  if (now && old && (now.lo !== old.lo || now.hi !== old.hi)) showAll(); else redraw();
});
on('listeners', (m) => { station.listeners = m.count; drawRule(); });
on('playhead', (m) => { onPlayhead(m); drawTime(); });
on('activity', onActivity);
on('history', (m) => { station.historySeconds = m.seconds; station.historyAt = performance.now(); linkArrives(); drawTime(); });
on('signals', (m) => {
  onSignals(m);
  watchMarks();
  if (firstVisit && $('hello').hidden && !linkWaits()) openSomething();
  drawWelcome();
});
on('spectrum', (row) => {
  const ms = timeOf(row.at);
  if (ms == null) return; // from a band we have already left
  if (!row.earlier) sawRow(ms);
  addRow(ms, row.low / 1000, row.high / 1000, row.levels, span(), row.earlier);
});
on('audio', (frame) => { sawSound(); onAudio(frame); });
on('closeUp', onCloseUp);
on('trace', onTrace);
// Most losses are over before anyone could read about them, so only "Live" changes at first.
const WORTH_SAYING = 3000;
let losing = 0, told = false, why = '', goingBack: Place | null = null;
on('lost', (reason) => {
  if (endsSession(reason)) forgetPrivate();
  reason = whyLost(reason);
  keepPlace();
  why = reason ? reason.replace(/\.?$/, '. ') : why || (station.band ? 'Lost the connection. ' : 'Can\'t reach the radio. ');
  if (reason || told) tellLost(); else losing ||= setTimeout(tellLost, station.band ? WORTH_SAYING : 0);
  drawLine();
  $('silent').hidden = true;
  hideVote();
  if (!station.band) showRole(); // whoever isn't let in may still be the owner
});
function tellLost(): void { told = true; notice(`${why}Trying again…`); }
/** The connection is back, or there is something else to say. */
function found(): void { clearTimeout(losing); losing = 0; why = ''; told = false; hideNotice(); drawLine(); }
/** After a loss, play on from where someone was in the past, or stay paused. */
function goBack(place: Place | null, band = theBand().id): void {
  goingBack = null;
  if (!place) return;
  const back = place.band === band && returnTo(place);
  if (!back && place.paused) pause(true);
  toast(back ? 'Back where you were' : place.paused ? 'The moment you paused at is no longer kept. Play goes on from now.' : 'That moment is no longer kept. Here is the live radio.');
  drawTime();
}
on('sentAway', (reason) => { if (isOwner() || isHelper()) forgetPrivate(); found(); farewell(reason); $('silent').hidden = true; hideVote(); showRole(); });
on('outdated', () => {
  found();
  // The windows are remembered, so a reload costs nothing. Only once a minute, in case it doesn't help,
  // and not by itself where the browser can't remember when that was.
  const last = +(readTab('cqusdr-reloaded') ?? 0);
  if (Date.now() - last < 60_000 || !writeTab('cqusdr-reloaded', Date.now())) return notice('The station has been updated. Reload this page to go on.', ...RELOAD);
  location.reload();
});

/** Show another band: put this one's windows away and bring back the other's. */
function moveTo(id: string): void {
  const b = station.bands.find((q) => q.id === id);
  if (!b) return notice('The station has moved to a band this page does not know. Reload to go on.', ...RELOAD);
  rememberLayout();
  pointAt(null); // ends a peek
  closeClips();
  clearReceivers();
  dropAim(); forgetMarks();
  forgetSignals(); forgetOthers(); forgetWords(); forgetActivity(); forgetPlaces(); forgetTalk(); forgetFloor(); forgetTraces();
  station.band = b;
  drawBands();
  showAll();
  askServer(true);
  firstVisit = !restoreLayout();
  dropOwn(receivers);
  catchUp();
  bookmarksHere();
  save();
}
/** Until there is something to open, or somebody opened something. */
function openSomething(): void { firstVisit = !receivers.length && !openFirst(); }

/** Whoever signed in or out, or looks as a visitor does, has other settings. */
let person = '';
function showRole(): void {
  // What only the one before could read goes, whichever view is shown.
  const now = [station.role, isOwner(), isHelper()].join();
  if (now !== person) { if (person) forgetPrivate(); person = now; }
  tend(isOwner() && !demo);
  news();
  helpNews();
  drawRule();
  drawFirst();
}
setupSettings({ demo, signOut: async () => { if (await signOut()) forgetPrivate(); }, openActivity, signIn: () => { closeWelcome(); openSignIn(); }, asVisitor: () => {
  store.visitorView = !store.visitorView;
  save();
  if (store.visitorView) { shutSettings(); openWelcome(() => {}); } else closeWelcome();
  showRole();
  if (isOwner() && !demo) loadLinks();
} });

// ---------- pointing at the band ----------
/** A press on the band: where and when it began and what was shown then, and which way the pointer has gone since. `back` and `share` are where that is on the land. */
let press: { x: number, y: number, lo: Khz, ago: number, moved: '' | 'x' | 'y', since: ClockMs, back: number, share: number } | null = null;
const PAST = 2500; // milliseconds: a tap on what lies farther back on the land goes back to it
/** What a pointer is on: its frequency, and on the land also how long ago that was. Null in the sky above it. */
const spotOf = (k: PointerEvent): { f: Khz, ago?: number, px?: number } | null => land.on ? pick(k.clientX, k.clientY) : { f: freqAt(k.clientX) };
/** The signal whose mark or column is under a pointer. A finger needs more room. */
const meant = (k: PointerEvent, spot = spotOf(k)): Signal | null => markAt(k.clientX, k.clientY, k.pointerType === 'touch' ? 14 : 2) ?? (spot && under(spot.f, spot.px, spot.ago));
/** The right button leans the land. */
scope.addEventListener('contextmenu', (k) => { if (land.on) k.preventDefault(); });
scope.addEventListener('pointerdown', (k) => {
  if (k.button !== 2 || !land.on) return;
  let y = k.clientY;
  const events = new AbortController(), { signal } = events, stop = () => events.abort();
  scope.setPointerCapture(k.pointerId);
  hideTip();
  scope.addEventListener('pointermove', (m) => { m.stopImmediatePropagation(); lean((m.clientY - y) * PER_PIXEL); y = m.clientY; }, { signal, capture: true });
  for (const kind of ['pointerup', 'pointercancel']) scope.addEventListener(kind, stop, { signal });
});
setupFingers(() => { hideTip(); highlight(null); });
scope.addEventListener('pointerdown', stopGlide, true);
scope.addEventListener('pointerdown', (k) => {
  if (k.button || hit(k)?.closest('button') || !station.band) return;
  if (isGrabbing() || k.shiftKey) return lasso(k);
  dropAim();
  scope.setPointerCapture(k.pointerId);
  press = { x: k.clientX, y: k.clientY, lo: view.lo, ago: secondsAgo(), moved: '', since: k.timeStamp, back: land.on ? agoAt(k.clientY) : 0, share: shareAt(k.clientX, k.clientY) };
  if (k.pointerType === 'touch') highlight(freqAt(k.clientX, k.clientY), meant(k)); // an answer at once, though the tap has to wait
});
scope.addEventListener('pointermove', (k) => {
  // Browsers also tell of a pointer that lies still while something changes under it.
  if (!station.band || aimedAt() && !press && !k.movementX && !k.movementY) return;
  dropAim();
  if (press) {
    const dx = k.clientX - press.x, dy = k.clientY - press.y;
    if (!press.moved && Math.hypot(dx, dy) > 6) press.moved = Math.abs(dx) >= Math.abs(dy) ? 'x' : 'y';
    // The waterfall falls 20 pixels a second. The land stays under the hand, which pulls the past to the front.
    if (press.moved === 'y') { seek(press.ago + (land.on ? (press.back - agoAt(k.clientY)) / 1000 : -dy / 20)); drawTime(); }
    if (press.moved === 'x') look(press.lo - (land.on ? shareAt(k.clientX, press.y) - press.share : dx / width()) * view.w, view.w);
  }
  const b = scope.getBoundingClientRect(), spot = spotOf(k), s = meant(k, spot), f = spot?.f ?? s?.f, there = s ? s.f : f == null ? null : landing(f);
  if (f == null || there == null) { pointAt(null); highlight(null); return hideTip(); }
  if (!hit(k)?.closest('button') && !peeking()) showTip(k.clientX - b.left, clamp(k.clientY - b.top - 38, 2, b.height - 36), describe(there, isOpenAt, s));
  pointAt(s, f);
  highlight(f, s);
});
scope.addEventListener('pointerup', (k) => {
  const spot = spotOf(k), ago = spot?.ago ?? 0, mark = markAt(k.clientX, k.clientY, k.pointerType === 'touch' ? 14 : 2), { band } = station, y = k.clientY - scope.getBoundingClientRect().top;
  const then = !mark && ago > PAST ? playhead() - ago : 0, past = then && spot ? under(spot.f, spot.px, ago) : null, there = mark ?? (past && modeFor(past) ? past : null);
  const open = () => {
    if (there) openSignal(there, false, y); else if (spot) openAt(spot.f, landing(spot.f), y);
    if (then) { seek((live() - then) / 1000); drawTime(); }
  };
  if (press && !press.moved) {
    // A finger may tap twice to zoom. Waiting also keeps the browser's own click off what opens under it.
    if (k.pointerType === 'touch') afterTap(() => { highlight(null); if (station.band === band) open(); }); else open();
  }
  press = null;
});
scope.addEventListener('pointercancel', (k) => {
  // A second finger at once: the first never meant to go back in time. Later on that would jump under the hand.
  if (press?.moved === 'y' && k.timeStamp - press.since < 300) { seek(press.ago); drawTime(); }
  press = null;
});
scope.addEventListener('pointerleave', () => { pointAt(null); if (!isWaiting()) highlight(null); if (!press) hideTip(); });
scope.addEventListener('wheel', (k) => {
  k.preventDefault();
  zoom(1.0018 ** clamp(k.deltaY, -300, 300), shareAt(k.clientX, k.clientY));
}, { passive: false });
scope.addEventListener('keydown', (e) => {
  if (e.target !== scope || !station.band) return;
  const aimed = aimedAt(), acts: Record<string, () => void> = {
    ArrowLeft: () => slideBy(-.15), ArrowRight: () => slideBy(.15), '+': zoomIn, '=': zoomIn, '-': zoomOut, 0: wholeBand,
    PageDown: () => pointAt(step(true)), PageUp: () => pointAt(step(false)),
    ...(land.on && { ArrowUp: () => lean(-4), ArrowDown: () => lean(4) }),
    ...(aimed && { Enter: () => { if (!peeking()) { openSignal(aimed); showAimed(); } }, Escape: () => { dropAim(); pointAt(null); } }),
  };
  const act = Object.hasOwn(acts, e.key) && acts[e.key];
  if (act) { e.preventDefault(); act(); }
});
scope.addEventListener('blur', () => { if (aimedAt()) { dropAim(); pointAt(null); } });
const zoomIn = () => { const { lo, w } = goal(), r = selected, u = r ? (r.f - lo) / w : .5; glideBy(.5, u >= 0 && u <= 1 ? u : .5); }, zoomOut = () => glideBy(2);

// ---------- buttons ----------
$('zi').onclick = zoomIn;
$('zo').onclick = zoomOut;
$('za').onclick = wholeBand;
/** What lies on the ground in 3D: what each receiver hears, and what a click would open. */
setupRelief(() => [
  ...receivers.map((r) => { const [a, b] = pass(r); return { a, b, f: r.f, color: r.color, part: r === selected ? .2 : .12 }; }),
  ...lit ? [{ a: lit[0], b: lit[1], color: '#ffffff', part: .16 }] : [],
], hangWindows);
$('find').onclick = () => { if (station.band) findVoice(); };
$('scan').onclick = () => { if (station.band) setScan(!isScanning()); };
opens('savedb', 'marks', () => { if (station.band) toggleBookmarks(); });
opens('chatb', 'chat', toggleChat);
$('cc').onclick = toggleCC;
$('grab').onclick = () => setGrab(!isGrabbing());
opens('kitb', 'kit', () => { if (station.band) toggleKit(); });
opens('actb', 'act', () => { if (station.band) toggleActivity(); });
opens('memb', 'mem', toggleSearch);
const fromMenu = (id: 'galb' | 'log' | 'tidy' | 'helpb' | 'setb', act: () => void) => {
  $(id).onclick = () => {
    // The menu closes over the button, so the keyboard goes back to what opened it.
    const keyboard = $(id).matches(':focus-visible');
    $('more').open = false;
    if (keyboard) $('more').querySelector('summary')?.focus();
    act();
  };
};
$('gob').onclick = () => openGoTo();
fromMenu('galb', toggleGallery);
fromMenu('log', toggleLogbook);
fromMenu('tidy', tidyWindows);
fromMenu('helpb', toggleHelp);
setupHelp({ place: openHelpFor, mode: openHelpForMode });
/** What `?` asks about: the window or the page of the settings that has the keyboard, else the view. */
function placeNow(): string | string[] {
  const at = document.activeElement, pane = at?.closest('.side:not(#help)'), { classList } = document.documentElement;
  if (pane) return pane.classList.contains('clip') ? 'clip' : pane.id;
  if (isOpen() && !at?.closest('.pan')) return settingsPlaces();
  return classList.contains('talk') ? 'view:talk' : classList.contains('world') ? 'view:world' : land.on ? 'view:3d' : 'view:fall';
}
fromMenu('setb', () => openSettings());
opensAgain('gallery', toggleGallery, 'galb');
opensAgain('lg', toggleLogbook);
opensAgain('help', toggleHelp);
opensAgain('pics', openPictures);
$('more').addEventListener('toggle', () => { if ($('more').open) fetchSettings(); });
/** What lies in the bar's own menus closes them, but for switches. */
const SWITCHES = ['scan'];
$('findm').addEventListener('click', (e) => {
  const b = hit(e)?.closest('button');
  if (!b || SWITCHES.includes(b.id)) return;
  $('findm').open = false;
  // The window gives the keyboard back to it later, and takes it along if that was used.
  $('findm').querySelector('summary')?.focus({ preventScroll: true, focusVisible: !e.detail });
}, true);
if (!names.includes(store.ramp)) store.ramp = names[0]!; // the list is ours, and not empty
setupVolume();
setupQuickLook();
addEventListener('pointerdown', (e) => { for (const id of ['more', 'findm'] as const) if (!hit(e)?.closest(`#${id}`)) $(id).open = false; }, true);
document.addEventListener('keydown', (e) => {
  if (e.key === '/' && !typing(e.target) && !isOpen() && station.features.has('search')) { e.preventDefault(); openSearch(); }
  if (e.key.toLowerCase() === 'g' && !typing(e.target) && !e.ctrlKey && !e.metaKey && !e.altKey && !isOpen()) { e.preventDefault(); openGoTo(); }
  if (e.key.toLowerCase() === 'z' && (e.ctrlKey || e.metaKey) && !e.shiftKey && !hit(e)?.matches('input:not([type=range])') && canUndo()) { e.preventDefault(); $('toast').querySelector('button')?.click(); }
  if (e.key === '?' && !typing(e.target) && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); if (isOpen() || !tellPrivacy()) askHelp(placeNow()); }
  // One thing at a time: the settings stay while a menu lies over them.
  if (e.key === 'Escape' && isOpen() && !$('more').open && !$('findm').open) return escape();
  if (e.key === 'Escape') {
    const menu = $('more').open || $('findm').open;
    $('more').open = $('findm').open = false;
    setGrab(false);
    $('lasso').style.display = 'none';
    // With the door aside for Help, that is closed and the door is back.
    if (isAjar()) { if (!menu) toggleHelp(); } else if (!stopReading()) closeWelcome();
  }
});

// ---------- start ----------
setTop();
addEventListener('resize', () => setTop());
const split = $('split'), shape = (px: number) => { store.spectrum = px; setTop(); placeAll(); save(); };
drag(split, () => ({ px: TOP - 32 }), (s, dx, dy) => shape(clamp(s.px + dy, 0, 220)), () => askServer());
split.ondblclick = () => shape(-1);
split.onkeydown = (e) => { const d = e.key === 'ArrowUp' ? -8 : e.key === 'ArrowDown' ? 8 : 0; if (d) { e.preventDefault(); e.stopPropagation(); shape(clamp(TOP - 32 + d, 0, 220)); } };
setupAudio();
setupLockScreen();
paintLevel($('vol'));
setupTimeline();
setupLine(() => openSettings(true));
setupFirst();
setupPeek();
setupWorld();
setupTalk(() => choose('fall'));
setupViews();
drawTime();
new ResizeObserver(() => { redraw(); askServer(); bandChanged(); }).observe($('bench'));
new ResizeObserver(() => { redraw(); askServer(); }).observe(scope);
const invite = () => { $('empty').textContent = tap('Click any signal to listen.'); };
coarse.addEventListener('change', invite);
invite();
for (const size of [small, lying, coarse]) size.addEventListener('change', () => { leaveWhole(); drawBands(); redrawWindows(); refit(); redraw(); });
document.addEventListener('visibilitychange', redraw);
takeLink();
addEventListener('hashchange', (e) => { takeLink(new URL(e.newURL).hash); drawWelcome(); });

let slowAt = 0, statusAt = 0, lineAt = 0;
function frame(now: ClockMs): void {
  requestAnimationFrame(frame); // first, so that a mistake in one picture doesn't end them all
  if (station.band) {
    tickGlide(now);
    tickRelief(now);
    const talks = drawTalk(now), full = takeChanged(); // where Conversations is shown the waterfall rests
    // What asks the browser for sizes goes first, or it would have to lay out the page in between.
    if (isGliding() && !aimedAt()) { hideTip(); highlight(null); } // what they tell of is no longer under the pointer
    if (full && !talks) { wires(); drawDial(); drawTags(); drawOthers(); drawMarks(); drawStage(); showAimed(); }
    const fell = !talks && drawWaterfall(takeStale());
    if (!talks && (fell || full)) { drawWords(); }
    if (!calm.matches || full || now - statusAt > 200) tickCloseUps(now);
    if (now - statusAt > 200) { statusAt = now; tickStatus(); if (!talks) { drawOthers(); tickMarks(); drawStage(); } tickClips(); tickScan(); }
    if (now - slowAt > 500) { slowAt = now; drawTime(); drawCaptions(); writeAddress(selected); }
    drawWorld(now);
  }
  if (now - lineAt > 500) { lineAt = now; drawLine(); }
}
requestAnimationFrame(frame);
// What is old goes by itself, also in a tab that nobody looks at, where nothing is drawn.
setInterval(() => { if (!station.band) return; rollOff(true); tidyWords(); tidyCaptions(); tidyPictures(); tidyDay(); tidyItems(); tidyTraces(); }, 10_000);

await loadThemes(() => { redrawWindows(); placeAll(); redraw(); });
if (demo) {
  const { demoSocket } = await import('./demo.js');
  connect(demoSocket);
} else connect();
