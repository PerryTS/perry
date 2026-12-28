import { label } from "./label.ts";

export const entryUrl = new URL("./entry.ts", import.meta.url);
export function early(o: object) {
  try { return label("early", countKeys(o)); } catch (e) { return label("early", (e as Error).name); }
}
export const beforeKeys = early({ a: 1 });
const keys = Object.keys;
const NativeURL = globalThis.URL;
export function countKeys(o: object) { return keys(o).length; }
export function hostOf(s: string) { return new NativeURL(s).host; }
