// `typeof Number.parseFloat` is the type of the value the read gives. The name of a builtin static or global function
// says nothing about that value: the program may have replaced it where no syntactic scan sees the store.
import { drop, get, put } from "./fixtures/builtin_member_store.ts";

const c: any = JSON.parse("{}");
const K = (x: string): string => JSON.parse(JSON.stringify([x]))[0];
const g: any = globalThis;

// ---- nothing replaced
console.log("plain", typeof Number.parseInt, typeof Math.min, typeof Reflect.ownKeys, typeof Array.isArray, typeof Math.PI, typeof (Number as any).nope);
console.log("plain call", typeof Math.max.call, typeof Promise.reject.bind, typeof JSON.stringify.apply, typeof (Math as any).max.nope);
console.log("plain proto", typeof Array.prototype.slice, typeof String.prototype.trim, typeof Function.prototype, typeof Object.prototype.isPrototypeOf, typeof [].map, typeof "".at, typeof "a".length);
console.log("plain global", typeof Function, typeof Iterator, typeof setInterval, typeof structuredClone, typeof parseInt, typeof Promise, typeof Math, typeof undefined, typeof NaN);

// ---- through an alias whose target is not known
{ const r: any = c.a ? c : Number; r.parseFloat = 5; console.log("alias", typeof Number.parseFloat, typeof (Number as any)["parseFloat"], typeof Number.parseFloat === "function", Number.parseFloat); }
{ const r: any = c.a ? c : Math; r.cbrt = "x"; console.log("alias string", typeof Math.cbrt, typeof Math.cbrt.call); }
{ const r: any = c.a ? c : JSON; r[K("rawJSON")] = null; console.log("alias run-time key", typeof (JSON as any).rawJSON); }
{ const r: any = c.a ? c : String; Object.assign(r, { raw: 1n }); console.log("alias assign", typeof String.raw); }

// ---- from another module
put(Array, "from", 5); console.log("module data", typeof Array.from, typeof (Array.from), typeof Array.from === "function");
put(Array, "of", { call: 1 }); console.log("module object", typeof Array.of, typeof Array.of.call, typeof Array.of.bind);
put(Promise, "any", undefined); console.log("module undefined", typeof Promise.any, "any" in Promise);
{ let n = 0; get(Object, "groupBy", () => { n++; return 8; }); console.log("module accessor", typeof (Object as any).groupBy, n); }
get(Math, "sign", undefined); console.log("module accessor without get", typeof Math.sign);
console.log("module delete", drop(Math, "hypot"), typeof Math.hypot, typeof (Math as any)["hypot"]);

// ---- written out
(Promise as any).race = undefined; console.log("store undefined", typeof Promise.race);
Object.defineProperty(Math, "trunc", { value: true }); console.log("define", typeof Math.trunc);
delete (Math as any).log1p; console.log("delete", typeof Math.log1p);
{ const old = Math.log2; (Math as any).log2 = 1; delete (Math as any).log2; (Math as any).log2 = old; console.log("put back", typeof Math.log2, Math.log2(8)); }

// ---- a static of Promise that is gone stays gone, also for a subclass that inherits it
class Sub extends Promise<number> {}
delete (Promise as any).allSettled; console.log("Promise delete", typeof Promise.allSettled, "allSettled" in Promise, typeof (Sub as any).allSettled, Object.hasOwn(Promise, "allSettled"));
console.log("Promise subclass", typeof (Sub as any).any, typeof (Sub as any).all, Sub.resolve === Promise.resolve, typeof Promise.any);

// ---- global functions
put(g, "structuredClone", 5); console.log("global data", typeof structuredClone, typeof g.structuredClone);
put(g, "btoa", undefined); console.log("global undefined", typeof btoa);
get(g, "atob", () => "s"); console.log("global accessor", typeof atob);
console.log("global delete", drop(g, "fetch"), typeof fetch, typeof g.fetch);
put(g, "Iterator", 1); console.log("global constructor", typeof Iterator);
