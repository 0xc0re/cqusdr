// What a number counts. A plain number, and so whatever was calculated, fits each of these, but none of them fits
// another: what is in hertz has to be divided by 1000 before it is taken for kilohertz.

/** A frequency or a width as the server has it. */
type Hz = import('../protocol-types.js').Hz;
/** A frequency or a width as the page has it. */
type Khz = number & { readonly unit?: 'kHz' };
/** A moment of the signal: milliseconds since 1970 by the server's clock, as playhead(), live() and everything the
 *  server dates with `_ms` have it. */
type SignalMs = number & { readonly unit?: 'ms of the signal' };
/** A moment of this computer's clock, as performance.now() has it: milliseconds since the page was opened. */
type ClockMs = number & { readonly unit?: 'ms of the clock' };
