'use strict';
// #15161: a function constructor another module constructs writes its run of
// `this` stores in place, as one its own module constructs does, and only while
// nothing on the chain or the receiver intercepts a key.
import Def, { Far, Expr, ns, reset } from "./fixtures/15161_cross_module_ctor_run_helper.ts";
import lib from "./fixtures/ctor_run/lib.cjs";
import One from "./fixtures/ctor_run/one.cjs";
const log: string[] = [];
const F: any = Far, E: any = Expr, X: any = Def;
const keys = (o: any) => JSON.stringify(o) + Object.keys(o);
log.push(keys(new F(1, 2)), keys(new E({ v: 2 })), keys(new X(() => 2)), keys(new ns.Member(4)));
log.push(keys(new F(...[1, 2])));
Object.defineProperty(F.prototype, "z", { set(v) { log.push("set z " + v); }, get() { return "gz"; }, configurable: true });
const f2 = new F(3, 4);
log.push(keys(f2) + f2.z + Object.hasOwn(f2, "z"));
delete F.prototype.z;
Object.defineProperty(F.prototype, "w", { value: 9, writable: false, configurable: true });
try { new F(5, 6); log.push("no throw"); } catch (e: any) { log.push(e.constructor.name); }
delete F.prototype.w;
const o: any = { q: 1 };
F.call(o, 7, 8);
log.push(keys(o));
const f1 = new F(1, 2);
F.call(f1, 10, 11);
log.push(keys(f1), keys(reset.call(f1)), keys(reset.call({} as any)));
for (const stop of [Object.preventExtensions, Object.freeze]) {
  try { F.call(stop({}), 1, 2); log.push("ok"); } catch (e: any) { log.push(e.constructor.name); }
}
F.prototype = { get y() { return "gy"; }, set y(v) { log.push("set y " + v); } };
const f3 = new F(1, 2);
log.push(keys(f3) + f3.y + Object.hasOwn(f3, "y"));
// A value of the run installs a setter for a later key.
const e1 = new E({ get v() { Object.defineProperty(E.prototype, "r", { set(v) { log.push("set r " + v); }, configurable: true }); return 2; } });
log.push(keys(e1));
delete E.prototype.r;
try { new X(() => { throw new Error("boom"); }); } catch (e: any) { log.push(e.message); }
class Sub extends F { s = 1; }
log.push(keys(new Sub(1, 2)));
function P() {}
P.prototype.marker = 1;
const r: any = Reflect.construct(F, [1, 2], P);
log.push(keys(r) + r.marker);
const p = new Proxy(E, { construct(t, a) { log.push("trap"); return Reflect.construct(t, a); } });
log.push(keys(new p({ v: 1 })));
// CommonJS constructors: `exports.F = F`, `module.exports = function`.
const L: any = lib, O: any = One;
const l = new L.Far(1, 2);
log.push(keys(l), keys(L.make(3)), keys(new O(4)));
l.reset(5);
log.push(keys(l) + (l instanceof L.Far) + L.Far.name + L.Far.length);
Object.defineProperty(L.Far.prototype, "y", { set(v) { log.push("set y " + v); }, configurable: true });
log.push(keys(new L.Far(6, 7)));
let s = 0;
const keep: any[] = [];
for (let i = 0; i < 100000; i++) { const k = new E({ v: i }); keep[i & 63] = k; s += k.q + new ns.Member(i).n; }
log.push(String(s) + keep.map((k) => k.p.v).join());
console.log(log.join("\n"));
