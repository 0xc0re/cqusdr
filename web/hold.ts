// What Help took the place of, lowest first. It comes back when Help is closed, and is closed for good when
// something else is opened instead.
/** What it is, such as a window or 'door', and what does either. `end` is told what was opened, if that is a `receiver`. */
export type Held = { of: unknown, back: () => void, end: (opened?: string) => void };
let held: Held[] = [];
export function hold(list: Held[]): void { held.push(...list); }
export const isHeld = (of: unknown): boolean => held.some((h) => h.of === of);
/** It was closed for a reason of its own. */
export function forgetHeld(of: unknown): void { held = held.filter((h) => h.of !== of); }
/** Something else was opened. What is `but` stays held. */
export function endHold(opened?: string, but?: unknown): void { for (const h of held.splice(0)) if (h.of === but) held.push(h); else h.end(opened); }
/** The same for one of them. */
export function endHeld(of: unknown, opened?: string): void { const h = held.find((q) => q.of === of); forgetHeld(of); h?.end(opened); }
/** Help is closing: whoever takes them brings them back. */
export const takeHeld = (): Held[] => held.splice(0);
