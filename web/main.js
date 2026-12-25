// Starts everything, answers the server's station-wide messages and runs the drawing loop.
import { connect, on } from './connection.js';
import { goLive, isPaused, keepPlace, onPlayhead, pause, placeKept, resetEpochs, returnTo, sawRow, secondsAgo, seek, setEpoch, span, timeOf } from './clock.js';
import { isHelper, isOwner, mayTidy, readBand, save, station, store } from './state.js';
import { farewell, hideNotice, notice } from './stay.js';
import { addRow } from './history.js';
import { drawWaterfall, forgetFloor, useRamp } from './waterfall.js';
import { about, names, strip } from './ramps.js';
import { drawDial } from './dial.js';
import { afterTap, isWaiting, setupFingers } from './fingers.js';
import { describe, forgetSignals, onSignals, under } from './signals.js';
import { setTop, askServer, freqAt, goal, TOP, look, redraw, glideBy, isGliding, showAll, slideBy, stopGlide, takeChanged, takeStale, tickGlide, view, wholeBand, width, zoom } from './view.js';
import { onAudio, setVolume, setupAudio } from './audio.js';
import { onCloseUp } from './close-up.js';
import { relink } from './link.js';
import { catchUp, loadLinks } from './link-out.js';
import { clearReceivers, drawTags, findVoice, isOpenAt, landing, openAt, openFirst, openSignal, receivers, redrawWindows, rememberLayout, restoreLayout, selected, tickCloseUps, tickScan, tickStatus, tidyWindows, isScanning, setScan } from './receivers.js';
import { drawStage } from './receiver-window.js';
import { opens, placeAll, refit, wires } from './windows.js';
import { loadThemes, refreshThemes, setTheme } from './themes.js';
import { drawTime, forgetActivity, onActivity, setupTimeline } from './timeline.js';
import { drawWords, forgetWords } from './words.js';
import { announce, comeBack, drawBands, hideVote, rememberBand } from './bands.js';
import { closeClips, isGrabbing, lasso, setGrab, tickClips } from './grab.js';
import { drawMarks, forgetMarks, markAt, tickMarks } from './labels.js';
import { drawOthers, forgetOthers, setupOthers } from './others.js';
import { peeking, pointAt, setupPeek } from './peek.js';
import { aimedAt, dropAim, hideTip, highlight, showAimed, showTip, step } from './scope.js';
import { dropOwn, offered, takeLink, writeAddress } from './share.js';
import { closeWelcome, drawWelcome, linkArrives, linkWaits, openWelcome } from './welcome.js';
import { toggleKit } from './kit.js';
import { bookmarksHere, loadBookmarks, toggleBookmarks } from './bookmarks.js';
import { toggleActivity } from './activity.js';
import { drawCaptions, showCC, toggleCC } from './captions.js';
import { showChat, toggleChat } from './chat.js';
import { toggleGallery } from './gallery.js';
import { openGoTo } from './go-to.js';
import { setupLockScreen } from './lock-screen.js';
import { toggleLogbook } from './logbook.js';
import { toggleNotify, watchMarks } from './notify.js';
import { openSearch, toggleSearch } from './search.js';
import { tend } from './overview.js';
import { openSettings } from './settings.js';
import { openSignIn, signOut, tellEnded, whyLost } from './sign-in.js';
import { drawSilent } from './silent.js';
import { drawWorld, forgetPlaces, setupWorld, showWorld } from './world.js';
import { drawLine, sawSound, setupLine } from './line.js';
import { levelBar, paintLevel } from './levels.js';
import { $, calm, clamp, coarse, drag, el, lying, small, text, toast, typing } from './util.js';

const scope = $('scope'), demo = new URLSearchParams(location.search).has('demo');
const RELOAD = ['Reload', () => location.reload()];
let firstVisit = false; // waiting for the first signals, to open something on a new band

// ---------- messages about the station ----------
on('welcome', (m) => {
  const again = !!station.band, old = station.band?.id, place = placeKept();
  Object.assign(station, {
    name: m.station, role: m.role, listeners: m.listeners, maxReceivers: m.max_receivers, bands: m.bands.map(readBand),
    features: new Set(m.features),
    decoders: new Set(m.decoders.filter((d) => !d.unavailable).map((d) => d.id)),
    usual: new Map(m.decoders.map((d) => [d.id, d.usual.map((hz) => hz / 1000)])),
    missing: new Map(m.decoders.filter((d) => d.unavailable).map((d) => [d.id, d.unavailable])),
    historySeconds: m.history_s, historyAt: performance.now(),
  });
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
  for (const e of document.querySelectorAll('.find-key')) e.hidden = $('memb').hidden;
  showRole();
  showWorld(store.world);
  if (old !== m.band) moveTo(m.band); else {
    station.band = station.bands.find((b) => b.id === old);
    drawBands();
    askServer(true);
    relink();
  }
  comeBack();
  rememberBand();
  if (mayTidy()) $('hello').hidden = true;
  // Whoever has windows here gets what was shared with them on a small card instead.
  const card = receivers.length && offered() && offered().kind !== 'none';
  if (!again && !mayTidy() && !card) openWelcome(() => { if (firstVisit) openSomething(); showSilent(); }, () => { firstVisit = false; });
  drawWelcome();
  showSilent();
});
/** Without a radio that works, the owner's next step is its page in the settings. */
function showSilent() { if (!demo) drawSilent(() => openSettings(true), openSignIn); }
on('band_changed', (m) => {
  const was = station.band?.id;
  setEpoch(m.epoch);
  goLive();
  moveTo(m.band);
  rememberBand();
  announce(m.by, station.band, was);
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
  if (now && (now.lo !== old.lo || now.hi !== old.hi)) showAll(); else redraw();
});
on('listeners', (m) => { station.listeners = m.count; });
on('playhead', (m) => { onPlayhead(m); drawTime(); });
on('activity', onActivity);
on('history', (m) => { station.historySeconds = m.seconds; station.historyAt = performance.now(); linkArrives(); });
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
// Most losses are over before anyone could read about them, so only "Live" changes at first.
const WORTH_SAYING = 3000;
let losing = 0, told = false, why = '', goingBack = null;
on('lost', (reason) => {
  reason = whyLost(reason);
  keepPlace();
  why = reason ? reason.replace(/\.?$/, '. ') : why || (station.band ? 'Lost the connection. ' : 'Can\'t reach the radio. ');
  if (reason || told) tellLost(); else losing ||= setTimeout(tellLost, station.band ? WORTH_SAYING : 0);
  drawLine();
  $('silent').hidden = true;
  hideVote();
  if (!station.band) showRole(); // whoever isn't let in may still be the owner
});
function tellLost() { told = true; notice(`${why}Trying again…`); }
/** The connection is back, or there is something else to say. */
function found() { clearTimeout(losing); losing = 0; why = ''; told = false; hideNotice(); drawLine(); }
/** After a loss, play on from where someone was in the past, or stay paused. */
function goBack(place, band = station.band.id) {
  goingBack = null;
  if (!place) return;
  const back = place.band === band && returnTo(place);
  if (!back && place.paused) pause(true);
  toast(back ? 'Back where you were' : place.paused ? 'The moment you paused at is no longer kept. Play goes on from now.' : 'That moment is no longer kept. Here is the live radio.');
  drawTime();
}
on('sentAway', (reason) => { found(); farewell(reason); $('silent').hidden = true; hideVote(); showRole(); });
on('outdated', () => {
  found();
  // The windows are remembered, so a reload costs nothing. Only once a minute, in case it doesn't help.
  const last = +(sessionStorage.getItem('cqusdr-reloaded') ?? 0);
  if (Date.now() - last < 60_000) return notice('The station has been updated. Reload this page to go on.', ...RELOAD);
  sessionStorage.setItem('cqusdr-reloaded', Date.now());
  location.reload();
});

/** Show another band: put this one's windows away and bring back the other's. */
function moveTo(id) {
  const b = station.bands.find((q) => q.id === id);
  if (!b) return notice('The station has moved to a band this page does not know. Reload to go on.', ...RELOAD);
  rememberLayout();
  pointAt(null); // ends a peek
  closeClips();
  clearReceivers();
  dropAim(); forgetMarks();
  forgetSignals(); forgetOthers(); forgetWords(); forgetActivity(); forgetPlaces(); forgetFloor();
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
function openSomething() { firstVisit = !receivers.length && !openFirst(); }

function showRole() {
  const owner = station.role === 'owner';
  $('role').textContent = !owner ? 'Sign in' : store.visitorView ? 'Back to the owner view' : 'See it as a visitor';
  tend(isOwner() && !demo);
  $('role').hidden = demo || isHelper();
  $('out').hidden = !(owner || isHelper()) || demo;
  $('setb').hidden = !mayTidy() || demo;
  $('setb').textContent = isHelper() ? 'Who is listening' : 'Station and radios';
}

// ---------- pointing at the band ----------
let press = null;
/** The signal whose mark or column is under a pointer. A finger needs more room. */
const meant = (k) => markAt(k.clientX, k.clientY, k.pointerType === 'touch' ? 14 : 2) ?? under(freqAt(k.clientX));
setupFingers(() => { hideTip(); highlight(null); });
scope.addEventListener('pointerdown', stopGlide, true);
scope.addEventListener('pointerdown', (k) => {
  if (k.button || k.target.closest('button') || !station.band) return;
  if (isGrabbing() || k.shiftKey) return lasso(k);
  dropAim();
  scope.setPointerCapture(k.pointerId);
  press = { x: k.clientX, y: k.clientY, lo: view.lo, ago: secondsAgo(), moved: '', since: k.timeStamp };
  if (k.pointerType === 'touch') highlight(freqAt(k.clientX), meant(k)); // an answer at once, though the tap has to wait
});
scope.addEventListener('pointermove', (k) => {
  // Browsers also tell of a pointer that lies still while something changes under it.
  if (!station.band || aimedAt() && !press && !k.movementX && !k.movementY) return;
  dropAim();
  if (press) {
    const dx = k.clientX - press.x, dy = k.clientY - press.y;
    if (!press.moved && Math.hypot(dx, dy) > 6) press.moved = Math.abs(dx) >= Math.abs(dy) ? 'x' : 'y';
    if (press.moved === 'y') { seek(press.ago - dy / 20); drawTime(); } // the waterfall falls 20 pixels a second
    if (press.moved === 'x') look(press.lo - dx / width() * view.w, view.w);
  }
  const b = scope.getBoundingClientRect(), f = freqAt(k.clientX), s = meant(k);
  if (!k.target.closest('button') && !peeking()) showTip(k.clientX - b.left, clamp(k.clientY - b.top - 38, 2, b.height - 36), describe(s ? f : landing(f), isOpenAt, s));
  pointAt(s, f);
  highlight(f, s);
});
scope.addEventListener('pointerup', (k) => {
  const f = freqAt(k.clientX), mark = markAt(k.clientX, k.clientY, k.pointerType === 'touch' ? 14 : 2), { band } = station, y = k.clientY - scope.getBoundingClientRect().top, open = () => mark ? openSignal(mark, false, y) : openAt(f, landing(f), y);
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
  const b = scope.getBoundingClientRect();
  zoom(1.0018 ** clamp(k.deltaY, -300, 300), (k.clientX - b.left) / b.width);
}, { passive: false });
scope.addEventListener('keydown', (e) => {
  if (e.target !== scope || !station.band) return;
  const acts = {
    ArrowLeft: () => slideBy(-.15), ArrowRight: () => slideBy(.15), '+': zoomIn, '=': zoomIn, '-': zoomOut, 0: wholeBand,
    PageDown: () => pointAt(step(true)), PageUp: () => pointAt(step(false)),
    ...(aimedAt() && { Enter: () => { if (!peeking()) { openSignal(aimedAt()); showAimed(); } }, Escape: () => { dropAim(); pointAt(null); } }),
  };
  if (acts[e.key]) { e.preventDefault(); acts[e.key](); }
});
scope.addEventListener('blur', () => { if (aimedAt()) { dropAim(); pointAt(null); } });
const zoomIn = () => { const { lo, w } = goal(), u = selected ? (selected.f - lo) / w : .5; glideBy(.5, u >= 0 && u <= 1 ? u : .5); }, zoomOut = () => glideBy(2);

// ---------- buttons ----------
$('zi').onclick = zoomIn;
$('zo').onclick = zoomOut;
$('za').onclick = wholeBand;
$('find').onclick = () => { if (station.band) findVoice(); };
$('scan').onclick = () => { if (station.band) setScan(!isScanning()); };
opens('savedb', 'marks', () => { if (station.band) toggleBookmarks(); });
opens('chatb', 'chat', toggleChat);
$('cc').onclick = toggleCC;
$('grab').onclick = () => setGrab(!isGrabbing());
opens('kitb', 'kit', () => { if (station.band) toggleKit(); });
opens('actb', 'act', () => { if (station.band) toggleActivity(); });
opens('memb', 'mem', toggleSearch);
const fromMenu = (id, act) => {
  $(id).onclick = () => {
    // The menu closes over the button, so the keyboard goes back to what opened it.
    const keyboard = $(id).matches(':focus-visible');
    $('more').open = false;
    if (keyboard) $('more').querySelector('summary').focus();
    act();
  };
};
fromMenu('gob', openGoTo);
fromMenu('galb', toggleGallery);
fromMenu('notb', toggleNotify);
fromMenu('log', toggleLogbook);
fromMenu('tidy', tidyWindows);
fromMenu('out', signOut);
fromMenu('setb', openSettings);
fromMenu('role', () => {
  if (station.role !== 'owner') { closeWelcome(); return openSignIn(); }
  store.visitorView = !store.visitorView;
  showRole(); save();
  if (store.visitorView) openWelcome(() => {}); else closeWelcome();
});
/** A phone has room for the six actions that are used most. The others go to the top of the menu. */
const RARER = ['memb', 'grab', 'cc'], follows = new Map(RARER.map((id) => [id, $(id).nextElementSibling]));
function seatActions() {
  if (small.matches) $('more').querySelector('div').prepend(...RARER.map($));
  else for (const id of RARER.toReversed()) $('dock').insertBefore($(id), follows.get(id));
}
seatActions();
$('more').addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (!RARER.includes(b?.id) || b.id === 'cc') return; // captions are a switch, like others in the menu
  $('more').open = false;
  $('more').querySelector('summary').focus(); // the button is hidden now, and the window gives the keyboard back later
}, true);
$('words').onclick = () => { store.words = !store.words; $('words').setAttribute('aria-pressed', store.words); drawWords(); drawMarks(); save(); };
$('calm').onclick = () => { store.calm = !store.calm; $('calm').setAttribute('aria-pressed', store.calm); redraw(); save(); };
$('tint').onclick = () => { store.tint = !store.tint; $('tint').setAttribute('aria-pressed', store.tint); redraw(); save(); };
$('theme').onchange = (e) => { store.theme = e.target.value; setTheme(store.theme); save(); };
// The owner may have added one since.
$('more').addEventListener('toggle', () => { if ($('more').open) refreshThemes(); });
if (!names.includes(store.ramp)) store.ramp = names[0];
$('ramps').append(...names.map((id) => {
  const { name, why } = about(id), b = text('button', name), colors = el('i');
  colors.style.background = strip(id);
  b.prepend(colors);
  b.title = why;
  b.dataset.ramp = id;
  b.onclick = () => { store.ramp = id; useRamp(); showRamp(); redraw(); save(); };
  return b;
}));
function showRamp() { for (const b of $('ramps').children) b.setAttribute('aria-pressed', b.dataset.ramp === store.ramp); }
showRamp();
for (const [key, name] of [['bright', 'Brightness'], ['contrast', 'Contrast']]) {
  const bar = levelBar(name, key, -100), input = bar.querySelector('input');
  const set = (v) => { input.value = store[key] = v; paintLevel(input); useRamp(); for (const r of receivers) r.drawing = null; redraw(); save(); };
  input.addEventListener('input', () => set(+input.value));
  input.ondblclick = () => set(0);
  $('tone').append(bar);
  set(store[key]);
}
$('vol').addEventListener('input', (e) => { store.volume = +e.target.value; setVolume(store.volume); save(); });
addEventListener('pointerdown', (e) => { if (!e.target.closest('#more')) $('more').open = false; }, true);
document.addEventListener('keydown', (e) => {
  if (e.key === '/' && !typing(e.target) && $('set').hidden && station.features.has('search')) { e.preventDefault(); openSearch(); }
  if (e.key.toLowerCase() === 'g' && !typing(e.target) && !e.ctrlKey && !e.metaKey && !e.altKey && $('set').hidden) { e.preventDefault(); openGoTo(); }
  if (e.key === 'Escape') { $('more').open = false; setGrab(false); closeWelcome(); $('lasso').style.display = 'none'; }
});

// ---------- start ----------
setTop();
addEventListener('resize', setTop);
const split = $('split'), shape = (px) => { store.spectrum = px; setTop(); placeAll(); save(); };
drag(split, () => ({ px: TOP - 32 }), (s, dx, dy) => shape(clamp(s.px + dy, 0, 220)), () => askServer());
split.ondblclick = () => shape(-1);
split.onkeydown = (e) => { const d = { ArrowUp: -8, ArrowDown: 8 }[e.key]; if (d) { e.preventDefault(); e.stopPropagation(); shape(clamp(TOP - 32 + d, 0, 220)); } };
setupAudio();
setupLockScreen();
paintLevel($('vol'));
setupTimeline();
setupLine(() => openSettings(true));
setupPeek();
setupOthers();
setupWorld();
$('words').setAttribute('aria-pressed', store.words);
$('tint').setAttribute('aria-pressed', store.tint);
$('calm').setAttribute('aria-pressed', store.calm);
drawTime();
new ResizeObserver(() => { redraw(); askServer(); placeAll(); }).observe($('bench'));
new ResizeObserver(() => { redraw(); askServer(); }).observe(scope);
for (const size of [small, lying, coarse]) size.addEventListener('change', () => { seatActions(); drawBands(); redrawWindows(); refit(); redraw(); });
document.addEventListener('visibilitychange', redraw);
takeLink();
addEventListener('hashchange', (e) => { takeLink(new URL(e.newURL).hash); drawWelcome(); });

let slowAt = 0, statusAt = 0, lineAt = 0;
function frame(now) {
  if (station.band) {
    tickGlide(now);
    const full = takeChanged();
    // What asks the browser for sizes goes first, or it would have to lay out the page in between.
    if (isGliding() && !aimedAt()) { hideTip(); highlight(null); } // what they tell of is no longer under the pointer
    if (full) { wires(); drawDial(); drawTags(); drawOthers(); drawMarks(); drawStage(); showAimed(); }
    const fell = drawWaterfall(takeStale());
    if (fell || full) { drawWords(); }
    if (!calm.matches || full || now - statusAt > 200) tickCloseUps(now);
    if (now - statusAt > 200) { statusAt = now; tickStatus(); drawOthers(); tickMarks(); drawStage(); tickClips(); tickScan(); }
    if (now - slowAt > 500) { slowAt = now; drawTime(); drawCaptions(); writeAddress(selected); }
    drawWorld(now);
  }
  if (now - lineAt > 500) { lineAt = now; drawLine(); }
  requestAnimationFrame(frame);
}
requestAnimationFrame(frame);

await loadThemes(() => { redrawWindows(); placeAll(); redraw(); });
if (demo) {
  const { demoSocket } = await import('./demo.js');
  connect(demoSocket);
} else connect();
