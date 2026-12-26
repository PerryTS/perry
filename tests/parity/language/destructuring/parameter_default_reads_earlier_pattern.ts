// Defaults and patterns of a parameter list are evaluated in one left-to-right order.
const log: any[] = [];
const L = (x: any) => (log.push(x), x);
const show = (name: string, fn: () => any) => {
  try { console.log(name, JSON.stringify(fn())); } catch (e: any) { console.log(name, e.name); }
};
function decl({ a, ...rest }: any, b = a + 1, c = [a, b], d: any = { a, b }) { return [a, rest, b, c, d]; }
show("decl", () => decl({ a: 1, z: 2 }));
const arrow = ([a = 5]: any, get = () => a, n = 3) => { a++; return [get(), n]; };
show("arrow", () => arrow([]));
const expr = function ([a, [b]]: any = [1, [2]], e = a * b, ...r: any[]) { return [e, r.length]; };
show("expr", () => expr());
show("exprRest", () => (expr as any)([3, [4]], undefined, 1, 2));
class K {
  e: any; q: any;
  static s([a]: any, e = a) { return e; }
  #p([a]: any, e = a) { return e; }
  constructor({ a }: any, q = a, e = q + a) { this.e = e; this.q = q; }
  m([a]: any, e = a) { return e; }
  callP() { return this.#p([8]); }
  set v({ x, y = x }: any) { this.e = [x, y]; }
  set #w([x, y = x]: any) { this.e = [x, y]; }
  setW(z: any) { this.#w = z; return this.e; }
  set d(x = 4 as any) { this.e = x; }
  set #dd(x = 6 as any) { this.e = x; }
  setDD() { this.#dd = undefined; return this.e; }
}
const k: any = new K({ a: 2 });
show("ctor", () => [k.q, k.e]);
show("method", () => k.m([7]));
show("static", () => K.s([9]));
show("private", () => k.callP());
show("setter", () => { k.v = { x: 1 }; return k.e; });
show("privateSetter", () => k.setW([3]));
show("setterDefault", () => { k.d = undefined; return k.e; });
show("privateSetterDefault", () => k.setDD());
const o: any = {
  m([a]: any, e = a) { return e; },
  set v({ x }: any) { this.r = x; },
  set w([x, y = x]: any) { this.r = [x, y]; },
};
show("objMethod", () => o.m([6]));
show("objSetter", () => { o.v = { x: 5 }; return o.r; });
show("objSetterDefault", () => { o.w = [5]; return o.r; });
function* gen([a]: any, e = a, { h } = { h: e + 1 }) { yield [a, e, h]; }
show("generator", () => [...gen([1])]);
async function asy([a]: any, e = a) { await null; return e; }
asy([4]).then((v) => console.log("async", v));
async function* ag([a]: any, e = a) { yield e; }
(async () => { for await (const v of ag([5])) console.log("asyncGen", v); })();
// One order for all parameters.
function order({ a = L("a") }: any = (L("p1"), {}), b = L("b"), [c = L("c")]: any = (L("p3"), []), d = L("d")) { return a + b + c + d; }
show("order", () => [order(), log.splice(0)]);
function early([a]: any, b = L("b")) { return b; }
show("throwsFirst", () => early(null));
show("noDefaultAfterThrow", () => log.splice(0));
function shadow(a: any) { return (function ([a]: any, e = a) { return e; })([a + 1]); }
show("shadow", () => shadow(1));
let outer = "outer";
function tdz(x = outer, [y]: any = [outer]) { return x + y; }
show("outerRead", () => tdz());
function nested([a]: any, f = ([b]: any, c = a + b) => c) { return f([10]); }
show("nested", () => nested([1]));
console.log(decl.length, arrow.length, expr.length, K.length);
class Cap { constructor([a]: any, f = class { v() { return a; } }) { return new f() as any; } v() { return 0; } }
show("classDefault", () => new Cap([3]).v());
function args([a]: any, e = arguments.length + a) { return e; }
show("arguments", () => args([1]));
function rec([a]: any, e = a > 0 ? rec([a - 1]) : "end"): any { return e; }
show("recursive", () => rec([3]));
let total = 0;
function hot({ a }: any, b = a, c = 1) { return a + b + c; }
for (let i = 0; i < 1e5; i++) total += hot({ a: i });
console.log(total);
