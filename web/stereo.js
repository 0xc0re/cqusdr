// Who gets both channels of broadcast FM. It takes twice the line, so phones on mobile data don't.
import { MODES } from './modes.js';
import { coarse, small } from './util.js';

const line = navigator.connection;
/** This phone uses mobile data, or was told to save it. */
export const onMobileData = () => line?.type === 'cellular' || !!line?.saveData;
/** Many phones don't say how they are connected. Those begin in mono, and whoever wants more asks for it. */
const mayBe = () => small.matches && coarse.matches && !['wifi', 'ethernet'].includes(line?.type);

export const canStereo = (r) => MODES[r.mode].mode === 'wfm';
/** Only for the windows, not for a quick peek or a grabbed piece. */
export const wantsStereo = (r) => canStereo(r) && !!r.el && !onMobileData() && (r.stereo ?? !mayBe());
/** `fn` is called when the phone changes to another kind of line. */
export function onOtherLine(fn) { line?.addEventListener?.('change', fn); }
