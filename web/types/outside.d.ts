// What comes from outside is unknown until it was looked at. TypeScript's own words for these say `any`,
// which would switch the checks off for all that is made of it.
interface JSON { parse(text: string, reviver?: (this: unknown, key: string, value: unknown) => unknown): unknown }
interface Body { json(): Promise<unknown> }
interface ArrayConstructor { isArray(v: unknown): v is unknown[] }
// What is made with something behind it has all that has.
interface ObjectConstructor { create<T extends object>(behind: T): T }
interface WebGL2RenderingContext {
  getParameter(name: WebGL2RenderingContext['MAX_TEXTURE_SIZE']): number;
  getProgramParameter(program: WebGLProgram, name: WebGL2RenderingContext['LINK_STATUS']): boolean;
}

// Made to words by the browser, whatever it is.
interface Element { setAttribute(name: string, value: string | number | boolean): void }
// See units.d.ts.
interface Performance { now(): ClockMs }

// What only some browsers have.
interface Navigator {
  /** Chrome: how a phone is connected. */
  readonly connection?: EventTarget & { readonly type?: string; readonly saveData?: boolean };
  /** Safari: how our sound gets along with that of other apps. */
  readonly audioSession?: { type: string };
}
