// util.promisify(original) returns a wrapper that takes the original's
// [[Prototype]], names itself as util.promisify.custom, and copies every own
// property descriptor of the original (length, name, prototype, own keys).
import * as util from "node:util";
import * as fs from "node:fs";
const show = (v: any) => (typeof v === "symbol" ? v.toString() : v);
function f(a: number, b: number, cb: (e: any, v?: any) => void) { cb(null, a + b); }
(f as any).extra = 7;
const p: any = util.promisify(f);
console.log(p.length, JSON.stringify(p.name), p.extra, Object.hasOwn(p, "prototype"), p.prototype === f.prototype);
console.log(JSON.stringify(Reflect.ownKeys(p).map(show)));
console.log(JSON.stringify(Object.getOwnPropertyDescriptor(p, "length")), JSON.stringify(Object.getOwnPropertyDescriptor(p, "name")));
console.log(p[util.promisify.custom] === p, util.promisify(p) === p);
const custom = Object.getOwnPropertyDescriptor(p, util.promisify.custom)!;
console.log(custom.writable, custom.enumerable, custom.configurable);
function zero(cb: any) { cb(null, 1); }
console.log(util.promisify(zero).length, util.promisify(zero).name);
const arrow = (x: any, y: any, z: any, w: any, cb: any) => cb(null, x);
const pa: any = util.promisify(arrow);
console.log(pa.length, pa.name, Object.hasOwn(pa, "prototype"));
const proto = { tag: 1, __proto__: Function.prototype };
function relinked(cb: any) { cb(null, 1); }
Object.setPrototypeOf(relinked, proto);
const pr: any = util.promisify(relinked);
console.log(pr.tag, Object.getPrototypeOf(pr) === proto, Object.getPrototypeOf(p) === Function.prototype);
function getterLen(cb: any) {}
Object.defineProperty(getterLen, "length", { get() { return 4; } });
const pg: any = util.promisify(getterLen);
console.log(pg.length, typeof Object.getOwnPropertyDescriptor(pg, "length")!.get);
const bound = f.bind(null, 1);
console.log(util.promisify(bound).length, util.promisify(bound).name);
console.log(util.promisify(fs.readFile).name);
class K { constructor(a: any, b: any) {} static m(x: any, cb: any) { cb(null, x * 2); } }
console.log(util.promisify(K.m).length, util.promisify(K.m).name);
p(1, 2).then((v: any) => console.log("resolved", v));
util.promisify(K.m)(21).then((v: any) => console.log("static", v));
