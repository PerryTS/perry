// R-TA-STORE-LANE: a key that may be a string or a symbol at run time keeps
// the Number store. Its exit stores an ordinary property, which gets the value
// itself (not ToInt32 of it, and not 0 for an undefined read).
const u = new Uint8Array(4);
const s = new Uint8Array(4);
for (let q = 0; q < 4; q++) s[q] = 10 + q;
const sym = Symbol("k");

function put(u: any, k: any, a: number, b: number): void { u[k] = (a | 0) + (b | 0); }
function copy(u: any, k: any, s: any, i: number): void { u[k] = s[i]; }
function bits(u: any, k: any, a: number): void { u[k] = a >>> 1; }

put(u, 1, 3, 4);
put(u, "foo", 2147483647, 2147483647);
put(u, sym, 2147483647, 1);
copy(u, 0, s, 1);
copy(u, "bar", s, 9999);
copy(u, sym, s, 2);
bits(u, 2, -1);
bits(u, "baz", -1);
bits(u, 1.5, -1);
bits(u, -0, 9);
bits(u, "2", 15);
console.log(Array.from(u).join(","));
console.log(u.foo, u.bar, "bar" in u, u.baz, (u as any)[sym]);
console.log(Object.keys(u).join(","));
import { run } from "./fixtures/ta_store_lane_keys.js";
console.log(run());
