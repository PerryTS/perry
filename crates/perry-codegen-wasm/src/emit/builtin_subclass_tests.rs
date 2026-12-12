//! A user class extending a built-in whose instances hold internal state, on the web
//! target.

use super::run_web_source;

// An instance of a class extending Map, Set, WeakMap, WeakSet, Array or Date is that
// built-in object, initialized by `super(...)` or the implicit constructor, so the
// built-in's methods and getters work on it and its initial entries pass through an
// overridden `add`. Expected output is Node's.
#[test]
fn a_subclass_of_a_stateful_builtin_is_that_builtin() {
    assert_eq!(
        run_web_source(
            r#"
class M extends Map<string, number> {}
class S extends Set<number> {}
class Doubled extends Set<number> { add(v: number) { return super.add(v * 2); } }
class Counted extends Map<string, number> { constructor() { super([["init", 1]]); this.set("x", 5); } extra() { return this.size * 10; } }
class Deeper extends M {}
class A extends Array<number> {}
class D extends Date {}
class W extends WeakMap<object, number> {}
class WS extends WeakSet<object> {}
const m = new M([["p", 1]]); m.set("a", 2);
const s = new S([1, 2]); s.add(2); s.add(3);
const c = new Counted();
const d = new Deeper([["q", 9]]);
const a = new A(); a.push(4); a.push(5);
const k = {}; const w = new W([[k, 7]]);
console.log(m.size + " " + m.get("a") + " " + m.has("p") + " " + Array.from(m.keys()).join(",") + " " + (m instanceof M) + " " + (m instanceof Map));
console.log(Array.from(new Doubled([1, 2])).join(","));
console.log(s.size + " " + s.has(3) + " " + c.size + " " + c.extra() + " " + c.get("init") + " " + d.size + " " + d.get("q") + " " + (d instanceof M));
console.log(a.length + " " + a.join("-") + " " + Array.isArray(a) + " " + new D(0).getUTCFullYear() + " " + w.get(k) + " " + w.has({}) + " " + new WS([k]).has(k));
"#
        ),
        "2 2 true p,a true true\n2,4\n3 true 2 20 1 1 9 true\n2 4-5 true 1970 7 false true"
    );
}

// A built-in subclass's own methods win over the built-in's, and `super(...)` builds
// the built-in's state as its constructor does: the adder is read once, a Map entry is
// any object with keys 0 and 1, Array elements are own data properties past an
// inherited setter, and a Date's time value is set without its `setTime` override.
// Expected output is Node's.
#[test]
fn a_builtin_subclass_keeps_its_overrides_and_the_builtins_construction() {
    assert_eq!(
        run_web_source(
            r#"
class A extends Array<number> { at(i: number) { return "mine" + i; } findLast() { return "fl"; } }
const a: any = new A(); a.push(1);
console.log(a.at(0) + " " + a.findLast() + " " + a.includes(1));
class M extends Map<string, number> {}
console.log(new M([{0: "key", 1: 7}] as any).get("key"));
try { new M([1] as any); } catch (e) { console.log((e as Error).constructor.name); }
class Once extends Map<string, number> { set(k: string, v: number) { (this as any).set = null; return super.set(k, v); } }
console.log(new Once([["p", 1], ["q", 2]]).size);
class D extends Date { setTime(v: number) { return 0; } }
console.log(new D(0).getTime());
class B extends Array<string> {}
Object.defineProperty(B.prototype, "0", { set(v) { console.log("setter"); }, configurable: true });
const b = new B("x", "y");
console.log(b.length + " " + Object.prototype.hasOwnProperty.call(b, "0"));
"#
        ),
        "mine0 fl true\n7\nTypeError\n2\n0\n2 true"
    );
}

// A class with field initializers but no declared constructor, or one below it, still
// forwards `new`'s arguments to the built-in's constructor before its fields run.
// Expected output is Node's.
#[test]
fn a_field_only_builtin_subclass_forwards_its_arguments() {
    assert_eq!(
        run_web_source(
            r#"
class F extends Map<string, number> { label = "m"; }
class G extends F { extra = 2; }
const f = new F([["k", 1]]);
const g = new G([["a", 1], ["b", 2]]);
console.log(f.size + " " + f.get("k") + " " + f.label + " " + g.size + " " + g.label + g.extra);
"#
        ),
        "1 1 m 2 m2"
    );
}

// The collection constructor reads its adder through a compiled getter too: a getter
// that throws stops construction, and one that returns a non-callable is a TypeError.
// Expected output is Node's.
#[test]
fn a_builtin_subclass_reads_its_adder_through_a_getter() {
    assert_eq!(
        run_web_source(
            r#"
class Blocked extends Map<string, number> { get set(): any { throw new Error("blocked"); } }
class NotFn extends Set<number> { get add(): any { return 5; } }
try { new Blocked([]); console.log("built"); } catch (e) { console.log((e as Error).message); }
try { new NotFn([1]); console.log("built"); } catch (e) { console.log((e as Error).constructor.name); }
"#
        ),
        "blocked\nTypeError"
    );
}

// A declared constructor's `super(...)` through field-only parents reaches the
// built-in's constructor once, and the parents' implicit `super()` does not reset it.
// Expected output is Node's.
#[test]
fn super_through_a_field_only_parent_reaches_the_builtin() {
    assert_eq!(
        run_web_source(
            r#"
class B extends Map<string, number> { label = "b"; }
class B2 extends B { more = 1; }
class C extends B2 { constructor(e: any) { super(e); } }
class L extends Array<number> { tag = "l"; }
class L2 extends L { constructor() { super(1, 2, 3); } }
const c = new C([["k", 1]]);
const l = new L2();
console.log(c.size + " " + c.get("k") + " " + c.label + c.more + " " + l.length + " " + l.join("-") + " " + l.tag);
"#
        ),
        "1 1 b1 3 1-2-3 l"
    );
}

// The adder is the nearest definition of `set`/`add`: a subclass method hides an
// ancestor's getter, and a getter may return a closure, which is called with the
// instance as `this`. Expected output is Node's.
#[test]
fn the_adder_is_the_nearest_definition_and_may_be_a_closure() {
    assert_eq!(
        run_web_source(
            r#"
class Guarded extends Map<string, number> { get set(): any { throw new Error("blocked"); } }
class Open extends Guarded { set(k: string, v: number): any { return Map.prototype.set.call(this, k, v); } }
const seen: string[] = [];
class Via extends Map<string, number> { get set(): any { return (k: string, v: number) => { seen.push(k + v); }; } }
console.log(new Open([["k", 1]]).size + " " + new Via([["a", 1], ["b", 2]]).size + " " + seen.join(","));
"#
        ),
        "1 0 a1,b2"
    );
}

// A Map or WeakMap entry's keys 0 and 1 are read as property gets, so compiled getters
// run, on the plain constructors and a subclass's super(...). Expected output is Node's.
#[test]
fn map_entries_read_keys_through_getters() {
    assert_eq!(
        run_web_source(
            r#"
class Entry { get 0() { return "k"; } get 1() { return 7; } }
const key = {};
class WeakEntry { get 0() { return key; } get 1() { return 9; } }
class M extends Map<string, number> {}
const m = new Map([new Entry() as any]);
console.log(m.size + " " + m.get("k"));
console.log(new WeakMap([new WeakEntry() as any]).get(key));
console.log(new M([new Entry() as any]).get("k"));
"#
        ),
        "1 7\n9\n7"
    );
}

// `new` of a class extending a built-in builds the built-in in an async body as it does
// in a sync one, and `instanceof` a user class names no JS binding there. Expected
// output is Node's.
#[test]
fn an_async_body_makes_the_builtin_a_subclass_extends() {
    assert_eq!(
        run_web_source(
            r#"
class A extends Array<number> { twice() { return this.length * 2; } }
class Deeper extends A {}
class Tagged extends Array<number> { tag = "t"; }
class M extends Map<string, number> { constructor(...more: [string, number][]) { super([["p", 1], ...more]); } }
class S extends Set<number> {}
class D extends Date {}
class E extends TypeError {}
class P { constructor(public y: number) {} }
class Q extends P {}
async function build(three: Promise<number>): Promise<string> {
  const a: any = new A(); a.push(1); a[2] = 5;
  const d = new Deeper(7, 8), t: any = new Tagged(4, await three);
  return [a.length, a.join("-"), a.twice(), new A(3).length, d.twice(), d.join(), t.tag, t.join(),
    new M(["q", 2]).size, new S([1, 1, 2]).has(2), new D(0).getTime(), new E("boom").message, new E().message === "",
    JSON.stringify(new A(1, 2)), new Q(6).y].join(" ");
}
async function instances(q: any): Promise<string> {
  const a: any = new A(), e: any = new E("x");
  return [a instanceof A, a instanceof Deeper, a instanceof Array, new Deeper() instanceof A, e instanceof E, e instanceof P,
    q instanceof P, q instanceof Q, null instanceof (A as any), a instanceof Map].join(" ");
}
async function main() {
  console.log(await build(Promise.resolve(3)));
  console.log(await instances(new Q(1)));
}
main();
"#
        ),
        "3 1--5 6 3 4 7,8 t 4,3 2 true 0 boom true [1,2] 6\ntrue false true true true false true true false false"
    );
}

// The implicit constructor of an Error subclass that declares fields passes its message on,
// once. Expected output is Node's.
#[test]
fn a_field_only_error_subclass_hands_its_arguments_to_the_error() {
    assert_eq!(
        run_web_source(
            r#"
class E extends TypeError { code = 1; }
class F extends E { more = "m"; }
class G extends E { constructor(m: string) { super(m + "!"); } }
class H extends E { constructor(...m: string[]) { super(...(m as [string])); } }
class V extends G { z = 3; }
class Own extends Error { code = 1; constructor() { super("own"); } }
class O extends Error { code = 1; get shout() { return this.message + "!"; } }
let calls = 0;
function text() { calls++; return "t" + calls; }
function evaluated(k: string): any { return class extends Error { code = k; }; }
function sync(): string {
  const C = evaluated("k"), c: any = new C("ev");
  return [new E("e").message, new E("e").code, new F("f").message, new F("f").code, new F("f").more, new G("g").message, new H("h").message,
    new V("v").message, new Own().message, new O("o").shout, new E().message === "", new E(text()).message, calls, c.message, c.code].join(" ");
}
async function inAsync(): Promise<string> {
  const C = evaluated("k"), c: any = new C("ev");
  return [new E("e").message, new E("e").code, new F("f").message, new F("f").code, new F("f").more, new G("g").message, new H("h").message,
    new V("v").message, new Own().message, new O("o").shout, new E().message === "", new E(text()).message, calls, c.message, c.code].join(" ");
}
console.log(sync());
inAsync().then((line) => console.log(line));
"#
        ),
        "e 1 f 1 m g! h v! own o! true t1 1 ev k\ne 1 f 1 m g! h v! own o! true t2 2 ev k"
    );
}

// `instanceof` a parameter, a property or any other value asks that value, in a sync and in
// an async body alike. Expected output is Node's.
#[test]
fn instanceof_a_value_asks_that_value() {
    assert_eq!(
        run_web_source(
            r#"
class P { y = 1; }
class Q extends P {}
class A extends Array<number> {}
class Other {}
const Named = class {};
const mk = (): any => class extends P {};
const Made = mk(), Made2 = mk();
const box: any = { C: P, D: Date, nothing: undefined, five: 5, inner: { Q } };
const even: any = { [Symbol.hasInstance]: (v: any) => v % 2 === 0 };
function answer(f: () => boolean): string {
  try { return String(f()); } catch (e) { return e instanceof TypeError ? "TypeError" : "other"; }
}
function inSync(): string {
  const at = (x: any, c: any) => answer(() => x instanceof c);
  const of = (x: any, b: any) => answer(() => x instanceof b.C);
  return [at(new P(), P), at(new Q(), P), at(new P(), Q), at(new A(), A), at(new A(), Array), at([], A), at(new Date(), Date), at(new Date(), Map),
    at(new Made(), P), at(new Made(), Made), at(new Made(), Made2), at(new P(), Made), at(new Named(), Named), at(new P(), Named), at(5, P), at(4, even), at(3, even),
    at({}, undefined), at({}, null), at({}, 5), at({}, {}), at(5, undefined), of(new Q(), box), of(new Other(), box), of({}, { C: 5 }), of({}, {})].join(" ");
}
async function at(x: any, c: any): Promise<boolean> { return x instanceof c; }
async function ofC(x: any, b: any): Promise<boolean> { return x instanceof b.C; }
async function settled(p: Promise<boolean>): Promise<string> {
  try { return String(await p); } catch (e) { return e instanceof TypeError ? "TypeError" : "other"; }
}
async function inAsync(): Promise<string> {
  const ps = [at(new P(), P), at(new Q(), P), at(new P(), Q), at(new A(), A), at(new A(), Array), at([], A), at(new Date(), Date), at(new Date(), Map),
    at(new Made(), P), at(new Made(), Made), at(new Made(), Made2), at(new P(), Made), at(new Named(), Named), at(new P(), Named), at(5, P), at(4, even), at(3, even),
    at({}, undefined), at({}, null), at({}, 5), at({}, {}), at(5, undefined), ofC(new Q(), box), ofC(new Other(), box), ofC({}, { C: 5 }), ofC({}, {})];
  const out: string[] = [];
  for (let i = 0; i < ps.length; i++) out.push(await settled(ps[i]));
  return out.join(" ");
}
async function members(d: any, b: any): Promise<string> {
  const local: any = P, q = new b.inner.Q();
  return [d instanceof b.D, q instanceof b.inner.Q, q instanceof local, d instanceof Date, d instanceof (globalThis as any).Date,
    new Intl.NumberFormat() instanceof Intl.NumberFormat, d instanceof Intl.NumberFormat, new TypeError("x") instanceof Error].join(" ");
}
console.log(inSync());
inAsync().then((line) => { console.log(line); return members(new Date(), box); }).then((line) => console.log(line));
"#
        ),
        "true true false true true false true false true true false false true false false true false TypeError TypeError TypeError TypeError TypeError true false TypeError TypeError\ntrue true false true true false true false true true false false true false false true false TypeError TypeError TypeError TypeError TypeError true false TypeError TypeError\ntrue true true true true true false true"
    );
}

// `instanceof` reads the right-hand side's `[Symbol.hasInstance]` once, then calls it or runs
// the ordinary check, in a sync and in an async body alike. Expected output is Node's.
#[test]
fn instanceof_reads_symbol_has_instance_once() {
    assert_eq!(
        run_web_source(
            r#"
let reads = 0;
const none: any = { get [Symbol.hasInstance]() { reads++; return undefined; } };
const inherited: any = Object.create(none);
const intrinsic = (Function.prototype as any)[Symbol.hasInstance];
const host: any = { get [Symbol.hasInstance]() { reads++; return intrinsic; } };
const notCallable: any = { get [Symbol.hasInstance]() { reads++; return 1; } };
function answer(f: () => boolean): string {
  const before = reads;
  let out: string;
  try { out = String(f()); } catch (e) { out = e instanceof TypeError ? "TypeError" : "other"; }
  return out + "/" + (reads - before);
}
function inSync(): string {
  const at = (x: any, c: any) => answer(() => x instanceof c);
  return [at({}, none), at({}, inherited), at({}, host), at(5, host), at({}, notCallable)].join(" ");
}
async function at(x: any, c: any): Promise<boolean> { return x instanceof c; }
async function settled(p: () => Promise<boolean>): Promise<string> {
  const before = reads;
  let out: string;
  try { out = String(await p()); } catch (e) { out = e instanceof TypeError ? "TypeError" : "other"; }
  return out + "/" + (reads - before);
}
async function inAsync(): Promise<string> {
  const out: string[] = [];
  const xs: any[] = [{}, {}, {}, 5, {}], cs: any[] = [none, inherited, host, host, notCallable];
  for (let i = 0; i < xs.length; i++) out.push(await settled(() => at(xs[i], cs[i])));
  return out.join(" ");
}
console.log(inSync());
inAsync().then((line) => console.log(line));
"#
        ),
        "TypeError/1 TypeError/1 false/1 false/1 TypeError/1\nTypeError/1 TypeError/1 false/1 false/1 TypeError/1"
    );
}

// An Error subclass is made from the Error it was defined with, even after
// `globalThis.Error` is replaced. Expected output is Node's.
#[test]
fn an_error_subclass_keeps_the_error_it_was_defined_with() {
    assert_eq!(
        run_web_source(
            r#"
class E extends Error {}
Object.getPrototypeOf(E);
const Orig = Error;
(globalThis as any).Error = {};
let r: any;
try { const e = new E("x"); r = [e instanceof Orig, e.message].join(" "); } catch (x: any) { r = "threw " + x.message; }
(globalThis as any).Error = Orig;
console.log(r);
"#
        ),
        "true x"
    );
}

// A `[Symbol.hasInstance]` that throws inside an async body is caught by that body's own
// `try`, also when the body starts under a caller's `try`. Expected output is Node's.
#[test]
fn a_throwing_has_instance_is_caught_in_its_async_body() {
    assert_eq!(
        run_web_source(
            r#"
const H: any = { [Symbol.hasInstance]: (o: any) => { throw new Error("hi"); } };
async function g() {
  let after = "no";
  try { const r = ({}) instanceof H; after = "continued " + r; } catch (e: any) { return "caught " + e.message; }
  return after;
}
function outer(): any { try { return g(); } catch (e: any) { return Promise.resolve("outer caught " + e.message); } }
outer().then((v: any) => console.log(v), (e: any) => console.log("rejected", e.message));
"#
        ),
        "caught hi"
    );
}

// A false `instanceof` reads only the constructor's `prototype` (OrdinaryHasInstance),
// never its `name`, in a sync and in an async body. Expected output is Node's.
#[test]
fn a_false_instanceof_does_not_read_the_constructor_name() {
    assert_eq!(
        run_web_source(
            r#"
Object.defineProperty(Map, "name", { get() { throw new Error("name read"); }, configurable: true });
function chk(C: any, o: any) { try { return o instanceof C; } catch (e: any) { return "threw " + e.message; } }
console.log(chk(Map, {}));
async function a(C: any) { await 0; try { return ({}) instanceof C; } catch (e: any) { return "threw " + e.message; } }
a(Map).then((v) => console.log(v));
"#
        ),
        "false\nfalse"
    );
}
