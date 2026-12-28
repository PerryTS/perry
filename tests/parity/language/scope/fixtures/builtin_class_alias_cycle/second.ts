import { askSecond, hostOf } from "./first.ts";

export function attempt(f: () => unknown): string {
  try { return String(f()); } catch (e) { return (e as Error).name + ": " + (e as Error).message; }
}
console.log("second, before", attempt(() => hostOf("http://a.b/")), attempt(() => askSecond("abc")));
const Encoder = globalThis.TextEncoder;
export function byteLength(s: string) { return new Encoder().encode(s).length; }
console.log("second, after", attempt(() => hostOf("http://a.b/")), attempt(() => askSecond("abc")));
