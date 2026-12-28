import { attempt, isList } from "./second.ts";

const keys = Object.keys;
export function countKeys(o: object) { return keys(o).length; }
export function askSecond(v: unknown) { return isList(v); }
console.log("first", attempt(() => countKeys({ a: 1 })), attempt(() => askSecond([1])));
