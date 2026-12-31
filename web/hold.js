// What Help took the place of, lowest first. It comes back when Help is closed, and is closed for good when
// something else is opened instead. Each is `{ of, back, end }`: what it is, and what does
// either. `end` is told what was opened, if that is a `receiver`.
let held = [];
export function hold(list) { held.push(...list); }
export const isHeld = (of) => held.some((h) => h.of === of);
/** It was closed for a reason of its own. */
export function forgetHeld(of) { held = held.filter((h) => h.of !== of); }
/** Something else was opened. What is `but` stays held. */
export function endHold(opened, but) { for (const h of held.splice(0)) if (h.of === but) held.push(h); else h.end(opened); }
/** The same for one of them. */
export function endHeld(of, opened) { const h = held.find((q) => q.of === of); forgetHeld(of); h?.end(opened); }
/** Help is closing: whoever takes them brings them back. */
export const takeHeld = () => held.splice(0);
