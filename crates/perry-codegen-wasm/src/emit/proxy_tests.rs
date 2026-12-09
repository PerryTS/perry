//! `Proxy` on the web target. Expected output is Node's for a module.

use super::run_web_source;

#[test]
fn a_proxied_array_is_an_array() {
    assert_eq!(
        run_web_source(
            r#"
const p: any = new Proxy([1, 2, 3], {});
const q: any = new Proxy(p, {});
function local(): string { const r: any = new Proxy([4], {}); return [Array.isArray(r), r.length, r[0]].join(); }
console.log(Array.isArray(p), Array.isArray(q), Array.isArray(new Proxy({}, {})), local());
console.log(p.length, p[1], p.map((x: number) => x * 2).join(), [...p].join(), q.includes(3));
p.push(4);
console.log(p.length, q[3]);
async function inAsync(): Promise<void> {
  const a: any = new Proxy([5, 6], {});
  const check = (v: any) => Array.isArray(v);
  a.push(7);
  console.log("async", check(a), a.length, a[2]);
}
inAsync();
"#
        ),
        "true true false true,1,4\n3 2 2,4,6 1,2,3 true\n4 4\nasync true 3 7"
    );
}

#[test]
fn a_revoked_proxy_throws() {
    assert_eq!(
        run_web_source(
            r#"
const { proxy, revoke } = Proxy.revocable({ a: 1 } as any, {});
console.log(typeof Proxy, typeof Proxy.revocable, proxy.a);
revoke();
try { console.log(proxy.a); } catch (e: any) { console.log(e instanceof TypeError); }
function local(): void {
  const r: any = Proxy.revocable([] as any, { get: (t: any, k: any) => k === "z" ? "trap" : t[k] });
  console.log(Array.isArray(r.proxy), r.proxy.z, r.proxy.length, typeof r.revoke, Object.keys(r).join());
  console.log(r.revoke(), r.revoke());
  try { console.log(Array.isArray(r.proxy)); } catch (e: any) { console.log(e instanceof TypeError); }
}
local();
async function inAsync(): Promise<void> {
  const r: any = Proxy.revocable({ b: 2 }, {});
  console.log("async", r.proxy.b);
  r.revoke();
  try { console.log(r.proxy.b); } catch (e: any) { console.log(e instanceof TypeError); }
}
inAsync();
"#
        ),
        "function function 1\ntrue\ntrue trap 0 function proxy,revoke\nundefined undefined\ntrue\nasync 2\ntrue"
    );
}

// The program's traps run with the handler as `this` and see the program's keys only; a
// trap added or removed later counts, and one that throws throws from the operation.
#[test]
fn a_proxy_runs_its_handler_traps() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
const target: any = { a: 1, m(this: any) { return this === p; } };
const h: any = {
  get(this: any, t: any, k: any, r: any) { log.push("get " + String(k)); return k === "self" ? this === h : k === "rcv" ? r === p : t[k]; },
  set(t: any, k: any, v: any) { log.push("set " + String(k)); t[k] = v; return true; },
  has(t: any, k: any) { log.push("has " + String(k)); return k in t; },
  deleteProperty(t: any, k: any) { log.push("delete " + String(k)); return delete t[k]; },
  ownKeys(t: any) { log.push("ownKeys"); return Object.getOwnPropertyNames(t); },
};
const p: any = new Proxy(target, h);
console.log(p.a, p.self, p.rcv, p.m());
p.b = 5;
console.log(target.b, "b" in p, delete p.b, "b" in target, Object.keys(p).join());
console.log(log.join("|"));
h.get = () => "later";
console.log(p.a);
h.get = undefined;
console.log(p.a);
h.get = () => { throw new Error("trap"); };
try { console.log(p.a); } catch (e: any) { console.log(e.message); }
h.get = 5;
try { console.log(p.a); } catch (e: any) { console.log(e instanceof TypeError); }
h.deleteProperty = () => false;
try { console.log(delete p.a); } catch (e: any) { console.log(e instanceof TypeError); }
for (const bad of [[1, {}], [{}, null]] as any[]) {
  try { new Proxy(bad[0], bad[1]); console.log("made"); } catch (e: any) { console.log(e instanceof TypeError); }
}
const d: any = new Proxy({}, { ownKeys: () => ["k"], getOwnPropertyDescriptor: () => ({ get: () => 9, enumerable: true, configurable: true }) });
console.log(Object.keys(d).join(), (Object.getOwnPropertyDescriptor(d, "k") as any).get());
async function inAsync(): Promise<void> {
  const q: any = new Proxy({ f(this: any) { return this === q; } } as any, { get: (t: any, k: any) => k === "x" ? 1 : t[k], has: () => true });
  q.y = 3;
  console.log("async", q.x, q.f(), q.y, "none" in q, delete q.y, q.y);
}
inAsync();
"#
        ),
        "1 true true true\n5 true true false a,m\nget a|get self|get rcv|get m|set b|has b|delete b|ownKeys\nlater\n1\ntrap\ntrue\ntrue\ntrue\ntrue\nk 9\nasync 1 true 3 true true undefined"
    );
}

// A proxy of a function is a function: it calls, constructs, and serves as a callback.
#[test]
fn a_proxied_function_or_class_calls_and_constructs() {
    assert_eq!(
        run_web_source(
            r#"
class C { static s = 9; z: number; constructor(z: number) { this.z = z; } get() { return this.z; } }
const f: any = new Proxy(function (this: any, x: number) { return (this ? this.k : 0) + x; }, {});
const t: any = new Proxy((x: number) => x + 1, { apply: (fn: any, self: any, args: any[]) => fn(...args) * 10 });
console.log(typeof f, f(1), f.call({ k: 5 }, 1), f.apply({ k: 6 }, [1]), f.bind({ k: 7 })(1), f.length, [1, 2].map(f).join());
console.log(typeof t, t(1), [1, 2].map(t).join());
const o: any = { k: 8, f };
console.log(o.f(1));
const K: any = new Proxy(C, {});
const D: any = new Proxy(C, { construct: (T: any, args: any[]) => new T(args[0] * 2) });
console.log(typeof K, new K(3).get(), new D(3).z, K.s);
const i: any = new Proxy(new C(4), {});
console.log(i.get(), i.z, i instanceof C);
function cls(): any { return C; }
async function inAsync(): Promise<void> {
  const g: any = new Proxy((x: number) => x + 1, {});
  const J: any = new Proxy(cls(), {});
  console.log("async", g(1), new J(2).get());
}
inAsync();
"#
        ),
        "function 1 6 7 8 1 1,2\nfunction 20 20,30\n9\nfunction 3 6 9\n4 4 true\nasync 2 2"
    );
}

// The names a closure keeps its bookkeeping under are ordinary keys to a proxy's traps, and
// stay hidden behind the proxy of a function.
#[test]
fn a_proxy_sees_the_runtime_bookkeeping_names() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
const all: any = new Proxy({} as any, { has: (_t: any, k: any) => { log.push(String(k)); return true; }, get: (_t: any, k: any) => "got " + String(k) });
console.log("funcIdx" in all, Reflect.has(all, "captures"), Reflect.get(all, "funcIdx"), log.join(" "));
const child: any = Object.create(all);
console.log(Reflect.has(child, "captures"), Reflect.get(child, "funcIdx"));
const fn: any = new Proxy(function () {}, {});
class C { m() {} }
const method: any = new Proxy((C.prototype as any).m, {});
console.log("funcIdx" in fn, Reflect.get(fn, "captures"), Reflect.has(method, "funcIdx"), Reflect.get(method, "funcIdx"));
"#
        ),
        "true true got funcIdx funcIdx captures\ntrue got funcIdx\nfalse undefined false undefined"
    );
}

// A proxy calls and constructs only if its target does, whatever traps its handler has.
#[test]
fn calling_a_proxy_of_a_plain_object_throws() {
    assert_eq!(
        run_web_source(
            r#"
const p: any = new Proxy({} as any, { apply: () => 1, construct: () => ({}) });
const f: any = new Proxy((x: number) => x, {});
const attempts: any[] = [() => p(), () => p(1, 2, 3, 4), () => new p(), () => new f(1)];
for (const run of attempts) {
  try { run(); console.log("no throw"); } catch (e: any) { console.log(e instanceof TypeError); }
}
async function inAsync(): Promise<void> {
  const q: any = new Proxy({} as any, {});
  try { q(); console.log("no throw"); } catch (e: any) { console.log("async", e instanceof TypeError); }
}
inAsync();
"#
        ),
        "true\ntrue\ntrue\ntrue\nasync true"
    );
}

// Construction without a trap reads the instance's prototype through the proxy.
#[test]
fn a_proxy_constructs_with_itself_as_new_target() {
    assert_eq!(
        run_web_source(
            r#"
const other = { tag: "other" };
const over = (t: any, proto: any): any => new Proxy(t, { get: (x: any, k: any) => k === "prototype" ? proto : x[k] });
function F() {}
F.prototype.tag = "F";
const FP: any = new Proxy(F as any, {});
const Over = over(F, other);
const Nested = over(FP, other);
const Bound = over((F as any).bind(null), other);
const Prim = over(F, 5);
console.log(new FP().tag, new Over().tag, new Nested().tag, new Bound().tag, Object.getPrototypeOf(new Prim()) === Object.prototype);
const D = over(Date, other);
try { new D(0); console.log("no throw"); } catch (e: any) { console.log(e instanceof TypeError); }
class C { z = 7; }
const K: any = new Proxy(C, {});
const M: any = new Proxy(Map, {});
console.log(new K().z, new K() instanceof C, new M([[1, 2]]).get(1));
"#
        ),
        "F other other other true\ntrue\n7 true 2"
    );
}

// An accessor of the function runs with the receiver of the read or write as `this`.
#[test]
fn a_function_proxy_passes_its_receiver_on() {
    assert_eq!(
        run_web_source(
            r#"
const fn: any = function (x: number) { return x; };
let setter: any;
Object.defineProperty(fn, "self", { get(this: any) { return this; }, configurable: true });
Object.defineProperty(fn, "store", { set(this: any, _v: any) { setter = this; }, configurable: true });
const p: any = new Proxy(fn, {});
const child: any = Object.create(p);
p.store = 1;
console.log(p.self === p, child.self === child, setter === p, Reflect.get(p, "self", child) === child);
child.own = 1;
p.mine = 2;
console.log(Object.hasOwn(child, "own"), Object.hasOwn(fn, "own"), fn.mine, p.mine);
console.log(Reflect.set(p, "via", 3, child), Object.hasOwn(child, "via"), Object.hasOwn(fn, "via"));
console.log(p.name, p.length, p.call(null, 4));
"#
        ),
        "true true true true\ntrue false 2 2\ntrue true false\nfn 1 4"
    );
}

// A non-configurable property of a proxied closure is defined and reported as one.
#[test]
fn a_function_proxy_has_non_configurable_properties() {
    assert_eq!(
        run_web_source(
            r#"
const fn: any = function () {};
const p: any = new Proxy(fn, {});
Object.defineProperty(p, "x", { value: 1, configurable: false });
Object.defineProperty(p, "acc", { get: () => 8, configurable: false });
Object.defineProperty(fn, "y", { value: 2, writable: true, configurable: false });
console.log(p.x, fn.x, p.acc, JSON.stringify(Object.getOwnPropertyDescriptor(p, "x")));
p.y = 3;
fn.y = 4;
console.log(p.y, JSON.stringify(Object.getOwnPropertyDescriptor(p, "y")));
Object.defineProperty(fn, "y", { writable: false });
console.log(Reflect.set(p, "y", 5), Reflect.defineProperty(p, "x", { value: 9 }), Reflect.deleteProperty(p, "x"), p.y, p.x);
console.log(Reflect.ownKeys(p).filter((k: any) => ["x", "acc", "y"].includes(k)).join(" "));
const t: any = new Proxy(function () {}, {
  defineProperty: (f: any, k: any, d: any) => Reflect.defineProperty(f, k, d),
  getOwnPropertyDescriptor: (f: any, k: any) => Reflect.getOwnPropertyDescriptor(f, k),
});
Object.defineProperty(t, "z", { value: 6, configurable: false });
console.log(t.z, JSON.stringify(Object.getOwnPropertyDescriptor(t, "z")));
"#
        ),
        "1 1 8 {\"value\":1,\"writable\":false,\"enumerable\":false,\"configurable\":false}\n4 {\"value\":4,\"writable\":true,\"enumerable\":false,\"configurable\":false}\nfalse false false 4 1\nx acc y\n6 {\"value\":6,\"writable\":false,\"enumerable\":false,\"configurable\":false}"
    );
}

// `instanceof` and a class's `Symbol.hasInstance` run the `getPrototypeOf` trap, and no `get`.
#[test]
fn instanceof_starts_at_the_prototype_of_a_proxy() {
    assert_eq!(
        run_web_source(
            r#"
class C {}
class D extends C {}
class O {}
const p: any = new Proxy(new D(), {});
const H = (K: any, v: any) => K[Symbol.hasInstance](v);
console.log(p instanceof D, p instanceof C, p instanceof O, H(C, p), H(D, p), H(O, p), H(C, new Proxy(p, {})));
function make() { class L {} return { make: () => new L() as any, is: (v: any) => v instanceof L, L: L as any }; }
const a = make(), b = make();
const l: any = new Proxy(a.make(), {});
console.log(a.is(l), b.is(l), H(a.L, l), H(b.L, l));
const lie: any = new Proxy(new C(), { getPrototypeOf: () => O.prototype });
console.log(lie instanceof C, lie instanceof O, H(C, lie), H(O, lie));
const log: string[] = [];
const t: any = new Proxy(a.make(), { get: () => { log.push("get"); return 1; }, getPrototypeOf: (x: any) => { log.push("proto"); return Reflect.getPrototypeOf(x); } });
console.log(a.is(t), H(a.L, t), b.is(t), log.join(" "));
console.log(new Proxy(Object.create(null), {}) instanceof C, new Proxy([], {}) instanceof Array);
"#
        ),
        "true true false true true false true\ntrue false true false\nfalse true false true\ntrue true false proto proto proto\nfalse true"
    );
}

// `p.m(args)` reads `m`, then evaluates the arguments, then calls it.
#[test]
fn a_proxy_method_is_read_before_its_arguments() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
const t: any = { m(this: any, v: any) { log.push("call"); return this === p ? "old" + v : "?"; } };
const p: any = new Proxy(t, { get: (x: any, k: any) => { log.push("get " + String(k)); return x[k]; } });
const swap = (): number => { log.push("arg"); t.m = () => "new"; return 1; };
console.log(p.m(swap()), log.join(" "));
const { proxy, revoke } = Proxy.revocable({ m: (v: any) => "ran" + v } as any, {});
const cut = (): number => { revoke(); return 2; };
console.log(proxy.m(cut()));
const args: string[] = [];
const boom: any = new Proxy({} as any, { get: () => { throw new Error("get"); } });
try { boom.m(args.push("arg")); } catch (e: any) { console.log(e.message, args.length); }
try { p.none(1); } catch (e: any) { console.log(e instanceof TypeError); }
"#
        ),
        "old1 get m arg call\nran2\nget 0\ntrue"
    );
}

// `p.m(...args)` reads `m` before evaluating its spread arguments, as `p.m(args)` does.
#[test]
fn a_proxy_spread_method_is_read_before_its_arguments() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
const t: any = { m(this: any, a: any, b: any) { log.push("call"); return this === p ? "old" + a + b : "?"; } };
const p: any = new Proxy(t, { get: (x: any, k: any) => { log.push("get " + String(k)); return x[k]; } });
const swap = (): number[] => { log.push("arg"); t.m = () => "new"; return [1, 2]; };
console.log(p.m(...swap()), log.join(" "));
const { proxy, revoke } = Proxy.revocable({ m: (a: any, b: any) => "ran" + a + b } as any, {});
const cut = (): number[] => { revoke(); return [3, 4]; };
console.log(proxy.m(...cut()));
"#
        ),
        "old12 get m arg call\nran34"
    );
}

// A callable proxy (`typeof p === "function"`) participates in `instanceof` and
// `Symbol.hasInstance` for both declared and evaluated classes.
#[test]
fn callable_proxy_works_with_instanceof_and_has_instance() {
    assert_eq!(
        run_web_source(
            r#"
class C {}
class D extends C {}
class O {}
const H = (K: any, v: any) => K[Symbol.hasInstance](v);
const p: any = new Proxy(() => {}, { getPrototypeOf: () => D.prototype });
console.log(p instanceof D, p instanceof C, p instanceof O, H(D, p), H(C, p), H(O, p));
function make() { class L {} return { is: (v: any) => v instanceof L, L: L as any }; }
const a = make(), b = make();
const pe: any = new Proxy(() => {}, { getPrototypeOf: () => a.L.prototype });
console.log(a.is(pe), b.is(pe), H(a.L, pe), H(b.L, pe));
const pn: any = new Proxy(() => {}, { getPrototypeOf: () => null });
console.log(pn instanceof C, H(C, pn), H(a.L, pn));
"#
        ),
        "true true false true true false\ntrue false true false\nfalse false false"
    );
}

// A function-valued `newTarget.prototype` is kept as the constructed instance's prototype.
#[test]
fn proxy_new_target_accepts_function_valued_prototype() {
    assert_eq!(
        run_web_source(
            r#"
function F() {}
const base: any = () => 1;
const over = (t: any, proto: any): any => new Proxy(t, { get: (x: any, k: any) => k === "prototype" ? proto : x[k] });
const M = over(F, Map);
const B = over(F, base);
const N = over(F, null);
const P = over(F, 5);
console.log(
  Object.getPrototypeOf(new M()) === Map,
  Object.getPrototypeOf(new B()) === base,
  Object.getPrototypeOf(new N()) === Object.prototype,
  Object.getPrototypeOf(new P()) === Object.prototype
);
"#
        ),
        "true true true true"
    );
}

// A function proxy's trap answers are checked against the function's properties as
// they are when the trap returns: `ownKeys` must list a declaration's non-configurable
// `prototype` and a non-configurable key added after the proxy was made. Expected
// output is Node's.
#[test]
fn a_function_proxy_checks_own_keys_against_the_function() {
    assert_eq!(
        run_web_source(
            r#"
function f() {}
const g: any = () => 1;
const show = (fn: () => any) => { try { return String(fn()); } catch (e: any) { return e.constructor.name + ": " + e.message; } };
const pf: any = new Proxy(f, { ownKeys() { return []; } });
const pg: any = new Proxy(g, { ownKeys() { return []; } });
Object.defineProperty(g, "k", { value: 1, configurable: false });
console.log(show(() => Reflect.ownKeys(pf)));
console.log(show(() => Reflect.ownKeys(pg)));
"#
        ),
        "TypeError: 'ownKeys' on proxy: trap result did not include 'prototype'\n\
TypeError: 'ownKeys' on proxy: trap result did not include 'k'"
    );
}

// Reading a key through a function proxy runs a getter the program put on
// `Function.prototype` once, and `instanceof` asks a proxy's `getPrototypeOf` trap once
// even when the answer is a host prototype. Expected output is Node's.
#[test]
fn a_proxy_read_and_instanceof_ask_once() {
    assert_eq!(
        run_web_source(
            r#"
function f() {}
let n = 0;
Object.defineProperty(Function.prototype, "pick", { get() { n++; return Math.max; }, configurable: true });
const v = (new Proxy(f, {}) as any).pick;
console.log(n, v === Math.max, (new Proxy(f, {}) as any).call === Function.prototype.call);
let calls = 0;
const p: any = new Proxy([], { getPrototypeOf() { calls++; return calls === 1 ? Array.prototype : Object.prototype; } });
console.log(p instanceof Array, calls);
"#
        ),
        "1 true true\ntrue 1"
    );
}
