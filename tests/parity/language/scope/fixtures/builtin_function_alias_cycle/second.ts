import { askSecond, countKeys } from "./first.ts";

export function attempt(f: () => unknown): string {
  try { return String(f()); } catch (e) { return (e as Error).name + ": " + (e as Error).message; }
}
console.log("second, before", attempt(() => countKeys({ a: 1 })), attempt(() => askSecond([1])));
const isArray = Array.isArray;
export function isList(v: unknown) { return isArray(v); }
console.log("second, after", attempt(() => countKeys({ a: 1 })), attempt(() => askSecond([1])));
