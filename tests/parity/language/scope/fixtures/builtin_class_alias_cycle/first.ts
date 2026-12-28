import { attempt, byteLength } from "./second.ts";

const NativeURL = globalThis.URL;
export function hostOf(s: string) { return new NativeURL(s).host; }
export function askSecond(s: string) { return byteLength(s); }
console.log("first", attempt(() => hostOf("http://a.b/")), attempt(() => askSecond("abc")));
