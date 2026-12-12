//! Private names (`#x`) on the web target.

use super::run_web_source;

// Calling through a private getter (`this.#f(a)`, `this.#f(...xs)`, static or async)
// runs the getter once before evaluating the arguments and invokes its return value
// with the guarded receiver as `this`. Expected output is Node's.
#[test]
fn calls_through_a_private_getter_invoke_its_result() {
    assert_eq!(
        run_web_source(
            r#"
const log: string[] = [];
class C {
  v = 10;
  get #f() {
    log.push("get:" + this.v);
    return function (this: any, a: number, b: number) {
      log.push("call:" + this.v + ":" + a + ":" + b);
      return this.v + a + b;
    };
  }
  get #notFn(): any { return 42; }
  static sv = 100;
  static get #sf() {
    log.push("sget:" + this.sv);
    return function (this: any, a: number) {
      log.push("scall:" + this.sv + ":" + a);
      return this.sv + a;
    };
  }
  run(c: C) {
    const pick = () => { log.push("pick"); return c; };
    const arg = () => { log.push("arg"); return 2; };
    const r1 = pick().#f(arg(), 3);
    const r2 = pick().#f(...[arg(), 4]);
    const r3 = C.#sf(arg());
    const r4 = C.#sf(...[arg()]);
    return [r1, r2, r3, r4].join(" ");
  }
  async runAsync(c: C) {
    const pick = () => { log.push("apick"); return c; };
    const arg = async () => { await null; log.push("aarg"); return 5; };
    const r1 = pick().#f(await arg(), 6);
    const r2 = pick().#f(...[await arg(), 7]);
    const r3 = C.#sf(await arg());
    console.log("async", r1, r2, r3, log.join(","));
  }
  bad() { try { this.#notFn(); } catch (e: any) { return e instanceof TypeError; } return false; }
  static wrong(o: any) {
    let ran = 0;
    try { o.#f(++ran); } catch (e: any) { return (e instanceof TypeError) + ":" + ran; }
    return "no";
  }
}
const c = new C();
console.log(c.run(c), c.bad(), C.wrong({}));
c.runAsync(c);
"#
        ),
        "15 16 102 102 true true:0\n\
async 21 22 105 pick,get:10,arg,call:10:2:3,pick,get:10,arg,call:10:2:4,sget:100,arg,scall:100:2,sget:100,arg,scall:100:2,apick,get:10,aarg,call:10:5:6,apick,get:10,aarg,call:10:5:7,sget:100,aarg,scall:100:5"
    );
}

// Private fields, methods, accessors and statics read and write through their guards in a
// synchronous and an async body, including a destructuring target, `#x in` checks the
// brand, a receiver without the element throws Node's TypeError, and the program's
// enumeration does not list a private field. Expected output is Node's.
#[test]
fn private_members_read_write_and_check_their_brand() {
    assert_eq!(
        run_web_source(
            r#"
class Counter {
  #n = 1;
  #step: number;
  static #made = 0;
  constructor(step: number) { this.#step = step; Counter.#made++; }
  #bump() { this.#n += this.#step; return this.#n; }
  get #twice() { return this.#n * 2; }
  set #value(v: number) { this.#n = v; }
  static get #count() { return Counter.#made; }
  next() { return this.#bump(); }
  reset(v: number) { this.#value = v; this.#n++; return this.#twice; }
  take() { [this.#n, this.#value] = [8, 9]; return this.#n; }
  async log() { await null; this.#n *= 10; console.log("async", this.#n, this.#twice, #n in this); }
  static made() { return Counter.#count; }
  static has(o: any) { return #n in o; }
  static read(o: any) { return o.#n; }
  static call(o: any) { return o.#bump(); }
}
class Sub extends Counter { more() { return this.next() + 100; } }
const c = new Counter(2);
console.log(c.next(), c.next(), c.reset(5), new Sub(3).more(), Counter.made(), c.take());
console.log(Counter.has(c), Counter.has({}), Counter.has(new Sub(1)), Object.keys(c).length, JSON.stringify(c));
for (const f of [() => Counter.read({}), () => Counter.call({}), () => Counter.has(1)]) {
  try { f(); } catch (e: any) { console.log(e.constructor.name, e.message); }
}
c.log();
"#
        ),
        "3 5 12 104 2 9\ntrue false true 0 {}\n\
TypeError Cannot read private member #n from an object whose class did not declare it\n\
TypeError Receiver must be an instance of class Counter\n\
TypeError Cannot use 'in' operator to search for '#n' in 1\nasync 90 180 true"
    );
}

// A static private field is installed when its initializer finishes: before that,
// `#x in C` is false and a read throws, while a static private method is already held.
// A class expression's static field follows the same rule. Expected output is Node's.
#[test]
fn a_static_private_field_is_not_held_before_it_is_installed() {
    assert_eq!(
        run_web_source(
            r#"
class C {
  static before = #x in C;
  static early = (() => { try { return C.#x; } catch (e: any) { return e.constructor.name + " " + e.message; } })();
  static m = #m in C;
  static #x = 1;
  static after = #x in C;
  static #m() { return 2; }
  static has(o: any) { return #x in o; }
}
const K = class { static seen = #y in this; static #y = 3; static has(o: any) { return #y in o; } };
console.log(C.before, C.early, C.m, C.after, C.has(C), C.has({}), K.seen, K.has(K));
"#
        ),
        "false TypeError Cannot read private member #x from an object whose class did not declare it true true true false false true"
    );
}

// A private field with no initializer is installed as `undefined` on every instance,
// also of a class with no constructor of its own, including one that extends a
// built-in (whose arguments still reach the built-in) or another such class.
// Expected output is Node's.
#[test]
fn a_private_field_without_initializer_is_installed_without_a_constructor() {
    assert_eq!(
        run_web_source(
            r#"
class C { #x: any; has() { return #x in this; } set(v: any) { this.#x = v; return this.#x; } get() { return this.#x; } }
const c = new C();
console.log(c.has(), c.get(), c.set(4), Object.keys(c).length);
class E extends Error { #y: any; hasY() { return #y in this; } }
const e = new E("m");
class F extends Error { code = 5; }
console.log(e.message, e.hasY(), e instanceof E, new F("f").message);
class A extends Array { #z: any; hasZ() { return #z in this; } }
const a = new A(3);
console.log(a.length, a.hasZ());
class P { #p: any; static has(o: any) { return #p in o; } }
class Q extends P { #q: any; static hasQ(o: any) { return #q in o; } }
const q = new Q();
console.log(P.has(q), Q.hasQ(q));
"#
        ),
        "true undefined 4 0\nm true true f\n3 true\ntrue true"
    );
}

// `++`, `--` and `+=` on a private accessor read it once through its getter and write
// the stepped value through its setter, for an instance and a static accessor; a
// getter-only accessor throws Node's TypeError. Expected output is Node's.
#[test]
fn private_accessor_updates_run_the_getter_and_setter() {
    assert_eq!(
        run_web_source(
            r#"
class C {
  #v = 1;
  static #s = 10;
  get #g() { return this.#v; }
  set #g(v: number) { this.#v = v; }
  static get #sg() { return C.#s; }
  static set #sg(v: number) { C.#s = v; }
  get #ro() { return 0; }
  post() { const r = this.#g++; return [r, this.#v].join(","); }
  pre() { const r = ++this.#g; return [r, this.#v].join(","); }
  down() { const a = this.#g--; const b = --this.#g; return [a, b, this.#v].join(","); }
  add() { const r = (this.#g += 5); return [r, this.#v].join(","); }
  stat() { const a = C.#sg++; const b = --C.#sg; return [a, b, C.#s].join(","); }
  ro() { try { this.#ro++; } catch (e: any) { return e.constructor.name + " " + e.message; } }
}
const c = new C();
console.log(c.post(), c.pre(), c.down(), c.add(), c.stat(), c.ro());
"#
        ),
        "1,2 3,3 3,1,1 6,6 10,10,10 TypeError '#ro' was defined without a setter"
    );
}

// `++` / `--` on a private accessor applies ToNumeric to the getter's value once, as
// the host's own update does: an object's `valueOf` closure runs once and its result is
// stepped, and a string steps as a number. Expected output is Node's.
#[test]
fn private_accessor_updates_apply_to_numeric_once() {
    assert_eq!(
        run_web_source(
            r#"
let reads = 0;
class C {
  #v: any = "7";
  get #g(): any { return this.#v; }
  set #g(v: any) { this.#v = v; }
  #w: any = { valueOf() { reads++; return 4; } };
  get #h(): any { return this.#w; }
  set #h(v: any) { this.#w = v; }
  run() {
    const d = this.#g--;
    const e = this.#h++;
    const f = --this.#h;
    return [typeof d, d, this.#v, e, f, this.#w, reads].join(",");
  }
}
console.log(new C().run());
"#
        ),
        "number,7,6,4,4,4,1"
    );
}

// A subclass that declares a private name its parent also declares has its own element:
// the parent's methods read the parent's field and call the parent's private method, and
// `#x in` answers for the class that names it. Expected output is Node's.
#[test]
fn a_subclass_private_name_is_its_own_element() {
    assert_eq!(
        run_web_source(
            r#"
class A { #x = 1; ax() { return this.#x; } setA(v: number) { this.#x = v; } static has(o: any) { return #x in o; } }
class B extends A { #x = "b"; bx() { return this.#x; } static has(o: any) { return #x in o; } }
const b = new B();
b.setA(5);
console.log(b.ax(), b.bx(), A.has(b), B.has(b), B.has(new A()), Object.keys(b).length);
class P { #m() { return "P"; } callP() { return this.#m(); } name() { return this.#m.name; } }
class Q extends P { #m() { return "Q"; } callQ() { return this.#m(); } }
const q = new Q();
console.log(q.callP(), q.callQ(), q.name());
"#
        ),
        "5 b true true false 0\nP Q #m"
    );
}

// An Error subclass whose constructor is synthesized for its fields (a private one, a
// public one, one without initializer) forwards `new`'s arguments to Error, each
// evaluated once, in a sync and an async body. Expected output is Node 26.12.1's.
#[test]
fn an_error_subclass_with_fields_evaluates_new_arguments_once() {
    assert_eq!(
        run_web_source(
            r#"
let n = 0;
class E extends Error { #x = 1; }
class F extends Error { code = 5; }
class G extends Error { #y; }
const e = new E("m" + ++n);
const f = new F("f" + ++n);
const g = new G("g" + ++n);
console.log([n, e.message, f.message, f.code, g.message].join(","));
async function main() {
  await null;
  let m = 0;
  const e2 = new E("a" + ++m);
  const f2 = new F("b" + ++m);
  console.log([m, e2.message, f2.message].join(","));
}
main();
"#
        ),
        "3,m1,f2,5,g3\n2,a1,b2"
    );
}

// A public method whose computed key starts with `#` but is no private name keeps its
// key and its name; a private method's name is its source name. Expected output is
// Node 26.12.1's.
#[test]
fn a_public_hash_computed_method_keeps_its_key_and_name() {
    assert_eq!(
        run_web_source(
            r##"
class C { ["#x@y"]() { return 1; } static ["#s@t"]() { return 2; } #p() { return 3; } q() { return this.#p.name + this.#p(); } }
const c: any = new C();
console.log([c["#x@y"].name, (C as any)["#s@t"].name, c.q(), c["#x@y"](), (C as any)["#s@t"]()].join(","));
"##
        ),
        "#x@y,#s@t,#p3,1,2"
    );
}
