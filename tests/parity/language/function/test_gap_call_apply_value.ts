// `.call` / `.apply` sites: the member is read once, before the arguments
// (ECMA-262 13.3.6.1), and the value read is called; the receiver is called
// through its own [[Call]] (bound, Proxy, class constructor, builtin).
const log: string[] = [];
function out(...xs: unknown[]) { console.log(xs.map((x) => String(x)).join(" ")); }
function err(fn: () => unknown) {
  try { out("ok", fn()); } catch (e: any) { out(e && e.constructor && e.constructor.name, e && e.message); }
}

// 1. argc 0..6 on function, arrow, method using `this`
function sum(this: any, ...a: number[]) { return (this && this.k || 0) + a.reduce((x, y) => x + y, 0); }
const o = { k: 100 };
out("c0", sum.call(o), "c1", sum.call(o, 1), "c2", sum.call(o, 1, 2), "c3", sum.call(o, 1, 2, 3));
out("c4", sum.call(o, 1, 2, 3, 4), "c5", sum.call(o, 1, 2, 3, 4, 5), "c6", sum.call(o, 1, 2, 3, 4, 5, 6));
const arrow = (a?: number, b?: number) => "arrow " + a + " " + b;
out(arrow.call(o, 1, 2), arrow.apply(o, [3, 4]), arrow.call(o), arrow.apply(o));
const holder = { k: 7, m(x: number) { return this.k + x; } };
out(holder.m.call({ k: 1 }, 2), holder.m.apply({ k: 3 }, [4]), holder.m.call(holder, 5));

// 2. apply lists
function show(...a: unknown[]) { return a.length + ":" + a.map(String).join(","); }
out(show.apply(null, [1, 2, 3]), show.apply(null, [1, , 3]), show.apply(null, null as any), show.apply(null, undefined));
function viaArgs(..._a: unknown[]) { return show.apply(null, arguments as any); }
out(viaArgs(9, 8));
out(show.apply(null, { length: "2.7", 0: "a", 1: "b", 2: "c" } as any));
const getterList = { length: 2, get 0() { log.push("g0"); return "x"; }, get 1() { log.push("g1"); return "y"; } };
out(show.apply(null, getterList as any), log.join(">"));
log.length = 0;
out(show.apply(null, { length: -1 } as any), show.apply(null, { length: 0, 0: 1 } as any));
err(() => show.apply(null, 5 as any));
err(() => show.apply(null, "ab" as any));
out(show.apply(null, [1, 2], 99 as any));

// 3. bound targets
const bound = sum.bind({ k: 1000 }, 1);
out(bound.call(o, 2), bound.apply(o, [3, 4]));
const bound2 = show.bind(null, "p");
out(bound2.call(null, "q"), bound2.apply(null, ["r", "s"]));

// 4. Proxy of a function: apply trap, get trap replacing call
const px = new Proxy(sum, { apply(t, th, args) { return "trap:" + (th && th.k) + ":" + args.join("|"); } });
out(px.call(o, 1, 2), px.apply(o, [3]));
const px2 = new Proxy(sum, { get(t, k) { if (k === "call") return function (this: any, ...a: unknown[]) { return "fake-call " + a.join(","); }; return (t as any)[k]; } });
out(px2.call(o, 1, 2), px2.apply(o, [5]));

// 5. class constructors through .call / .apply
class C { static s() { return "s"; } }
class D extends C {}
const E = class {};
err(() => (C as any).call({}));
err(() => (C as any).apply({}, []));
err(() => (D as any).call({}));
err(() => (E as any).call({}));
class WithCall { static call(...a: unknown[]) { return "static call " + a.join(","); } static apply(...a: unknown[]) { return "static apply " + a.length; } }
class SubWithCall extends WithCall {}
out(WithCall.call(1, 2), WithCall.apply(1, 2, 3), SubWithCall.call(3), SubWithCall.apply());

// 6. accessor `call` on a function: runs once, before the arguments
function acc() { return "acc"; }
Object.defineProperty(acc, "call", { get() { log.push("get call"); return function (this: any, a: unknown) { return "got " + a; }; }, configurable: true });
out((acc as any).call(null, (log.push("arg"), "A")), log.join(">"));
log.length = 0;
Object.defineProperty(acc, "apply", { get() { log.push("get apply"); return function (this: any, a: unknown) { return "gota " + a; }; }, configurable: true });
out((acc as any).apply(null, (log.push("arg"), "B")), log.join(">"));
log.length = 0;

// 7. own call set to undefined / 5 / g
function f7() { return "f7"; }
(f7 as any).call = undefined;
err(() => f7.call(null));
(f7 as any).call = 5;
err(() => f7.call(null));
(f7 as any).call = function (this: any, x: unknown) { return "g this=" + (this === f7) + " x=" + x; };
out(f7.call(null, 1));
function f7a() { return "f7a"; }
(f7a as any).apply = undefined;
err(() => f7a.apply(null, []));

// CWN: an argument that replaces f.call: the old value runs (replacing
// Function.prototype.call is DEC 250's TypeError: test_gap_call_apply_value_locked.ts)
function f14() { return "f14 " + this; }
function g14() { return "g14"; }
out((f14 as any).call("T", ((f14 as any).call = g14, 1)));
out((f14 as any).call("T"));
delete (f14 as any).call;

// 9. async, generator, re-prototyped function
async function af(this: any, x: number) { return x + 1; }
af.call(null, 1).then((v: number) => out("async", v));
function* gen(this: any, n: number) { yield n; yield this.k; }
out([...gen.call(o, 5)].join(","));
function rp() { return "rp"; }
Object.setPrototypeOf(rp, { call() { return "proto call"; }, apply() { return "proto apply"; } });
out((rp as any).call(), (rp as any).apply());

// 10. builtins
const arr: number[] = [];
out(Array.prototype.push.call(arr, 1, 2), arr.join(","));
out(Object.prototype.hasOwnProperty.call({ a: 1 }, "a"), Object.prototype.hasOwnProperty.call({ a: 1 }, "b"));
out(Object.prototype.toString.call([]), Object.prototype.toString.call(null));
out(Math.max.apply(null, [3, 9, 2]), Math.min.apply(Math, [3, 9, 2]));
out(String.prototype.slice.call("abc", 1), String.prototype.toUpperCase.apply("xy"));
err(() => Object.prototype.hasOwnProperty.call(null, "a"));

// 11. this boxing, strict
function strictThis(this: any) { "use strict"; return typeof this + ":" + this; }
out(strictThis.call(5), strictThis.call(null), strictThis.apply(undefined), strictThis.apply("s", []));

// 12. ordinary object with own call; non-function receivers
const objCall = { call(a: unknown) { return "obj call " + a; }, apply(a: unknown) { return "obj apply " + a; } };
out(objCall.call(1), objCall.apply(2));
const plain: any = {};
err(() => plain.call());
err(() => plain.apply());
const fakeFn = Object.setPrototypeOf({}, Function.prototype);
err(() => fakeFn.call());
err(() => fakeFn.apply());

// 13. optional forms
const maybe: any = undefined;
out(sum.call?.(o, 1), (maybe as any)?.call(o), sum?.call(o, 2), sum.apply?.(o, [3]));

// 15. spread
const xs = [1, 2, 3];
out(sum.call(o, ...xs), sum.apply(...([o, xs] as [any, number[]])));

// value forms of the intrinsics
out(Function.prototype.call.call(sum, o, 1), Reflect.apply(sum.call, sum, [o, 2]), Function.prototype.apply.call(sum, o, [3]));
const callOf = sum.call;
out(callOf.call(sum, o, 4));
err(() => callOf(o));
// The direct entry: a sloppy body boxes a primitive `this`, a rest parameter
// collects, a list longer than the parameters still fills `arguments`.
function sloppyThis(this: any) { return typeof this; }
function restP(a: number, ...r: number[]) { return a + ":" + r.length; }
function many(a: unknown, b: unknown) { return [a, b, arguments.length].join("/"); }
out(sloppyThis.call(5), sloppyThis.apply("s", []), restP.apply(null, [1, 2, 3]), restP.call(null, 1, 2));
out(many.apply(null, [1, 2, 3, 4, 5, 6, 7, 8]), many.call(null, 1, 2, 3, 4, 5, 6, 7), many.apply(null, [1, , 3] as any));
