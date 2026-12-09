//! A function declaration's `this` and `new` on its value, on the web target.

use super::{run_web_modules, run_web_source};

// A declaration that reads `this` takes the receiver of a method call, `call`, `apply`
// or `bind`; a plain call has none. Expected output is Node's for a module.
#[test]
fn a_function_declaration_takes_its_call_receiver() {
    assert_eq!(
        run_web_source(
            r#"
function decl(this: any) { return this === undefined ? "none" : this.x; }
function add(this: any, a: number, b: number, c: number, d: number) { return this.x + a + b + c + d; }
function rest(this: any, ...r: number[]) { return this.x + ":" + r.length; }
function viaArrow(this: any) { const f = () => this.x; return f(); }
function* gen(this: any) { yield this.x; yield this.x + 1; }
function set(this: any, v: number) { this.x = v; }
function inner(this: any) { return this === undefined; }
function callsPlain(this: any) { return [inner(), decl(), this.x].join(); }
function boxed(this: any, v: number) { const bump = () => { v++; }; bump(); return this.x + v; }
const o: any = { x: 1, f: decl };
o.add = add; o.rest = rest; o.viaArrow = viaArrow; o.gen = gen; o.set = set; o.callsPlain = callsPlain; o.boxed = boxed;
console.log(o.f(), o["f"](), o?.f(), decl(), [o.f][0] === decl);
console.log(o.add(1, 2, 3, 4), o.rest(1, 2), o.viaArrow(), [...o.gen()].join(), o.boxed(5));
o.set(7);
console.log(o.x, o.callsPlain(), decl.call({ x: 2 }), decl.apply({ x: 3 }), decl.bind({ x: 4 })());
const detached = o.f;
console.log(detached(), Object.create({ m: decl, x: 9 }).m());
async function inAsync(): Promise<void> { console.log("async", o.f(), o.add(1, 1, 1, 1), decl()); }
inAsync();
"#
        ),
        "1 1 1 none true\n11 1:2 1 1,2 7\n7 true,none,7 2 3 4\nnone 9\nasync 7 11 none"
    );
}

#[test]
fn an_imported_function_declaration_takes_its_call_receiver() {
    assert_eq!(
        run_web_modules(&[
            (
                "lib",
                "export function who(this: any) { return this ? this.n : 'none'; }\nexport function Pt(this: any, x: number) { this.x = x; }\n"
            ),
            (
                "main",
                "import { who, Pt } from './lib';\nconst o: any = { n: 'o', who };\nconst Ctor: any = Pt;\nconst p: any = new Ctor(3);\nconsole.log(o.who(), who.call({ n: 'c' }), who(), p.x);\n"
            ),
        ]),
        "o c none 3"
    );
}

// `new` on a function value makes an object on its `prototype` and runs the function
// with it as `this`; an object the function returns replaces it, and an arrow, async or
// generator function is no constructor. Expected output is Node's.
#[test]
fn new_on_a_function_value_constructs() {
    assert_eq!(
        run_web_source(
            r#"
function P(this: any, x: number, y?: number) { this.x = x; this.y = y; }
P.prototype.get = function (this: any) { return this.x; };
function R(this: any) { this.a = 1; return { b: 2 }; }
function Prim(this: any) { this.a = 1; return 5; }
function boom() { throw new Error("boom"); }
function make(C: any, ...a: any[]) { return new C(a[0]); }
const p: any = new (P as any)(4);
const Q: any = P;
console.log(p.x, p.y, p.get(), p.constructor === P, Object.getPrototypeOf(p) === P.prototype, Object.keys(p).join());
console.log(new Q(5).x, make(P, 6).x, new ({ P } as any).P(7).get(), new (R as any)().b, new (Prim as any)().a);
P.prototype = { tag: "new" } as any;
console.log((new (P as any)(1) as any).tag, p.tag);
const E: any = function (this: any, x: number) { this.x = x; };
console.log(new E(8).x);
for (const f of [() => 1, async function () {}, function* () {}] as any[]) {
  try { new f(); console.log("constructed"); } catch (e: any) { console.log(e instanceof TypeError); }
}
try { new (boom as any)(); } catch (e: any) { console.log(e.message); }
async function inAsync(): Promise<void> {
  const a: any = new (P as any)(9);
  console.log("async", a.x, a.tag);
  try { new (boom as any)(); } catch (e: any) { console.log(e.message); }
}
inAsync();
"#
        ),
        "4 undefined 4 true true x,y\n5 6 7 2 1\nnew undefined\n8\ntrue\ntrue\ntrue\nboom\nasync 9 new\nboom"
    );
}

// A function expression's `prototype` is made on its first read and is not enumerable; an
// arrow or async function has none. Expected output is Node's.
#[test]
fn a_function_expression_has_a_prototype_its_instances_inherit() {
    assert_eq!(
        run_web_source(
            r#"
const E: any = function (this: any, x: number) { this.x = x; };
E.prototype.get = function (this: any) { return this.x; };
const e: any = new E(8);
console.log(e.get(), e.constructor === E, Object.getPrototypeOf(e) === E.prototype, E.prototype.constructor === E);
console.log(Object.keys(E).length, Object.keys(E.prototype).join(" "), Object.hasOwn(E, "prototype"), Object.create(E).prototype === E.prototype);
const make = () => { let n = 0; return function () { n++; }; };
const A: any = make(), B: any = make();
const fresh = new A();
console.log(fresh.constructor === A, A.prototype === B.prototype, Object.getPrototypeOf(A) === Function.prototype);
B.prototype = { tag: "B" };
console.log(new B().tag, Object.keys(B).length);
const kid: any = Object.create(A);
kid.prototype = 3;
console.log(kid.prototype, Object.keys(kid).join(" "), A.prototype.constructor === A);
const fns: any[] = [() => 1, async () => 1, async function () {}];
console.log(fns.map((f) => typeof f.prototype + " " + ("prototype" in f)).join(" | "));
async function inAsync(): Promise<void> {
  const F: any = function (this: any) { this.k = 1; };
  F.prototype.tag = "async";
  const f: any = new F();
  console.log(f.tag, f.k, f.constructor === F);
}
inAsync();
"#
        ),
        "8 true true true\n0 get true true\ntrue false true\nB 0\n3 prototype true\nundefined false | undefined false | undefined false\nasync 1 true"
    );
}

// A function expression's `prototype` is an own non-enumerable, non-configurable,
// writable data property before it is ever read, including when the closure is made
// non-extensible before its first read. Expected output is Node's.
#[test]
fn a_function_expression_prototype_is_own_before_first_read() {
    assert_eq!(
        run_web_source(
            r#"
const E: any = function () {};
const hasBefore = Object.hasOwn(E, "prototype");
const ownPropBefore = E.hasOwnProperty("prototype");
const namesBefore = Object.getOwnPropertyNames(E).includes("prototype");
const keysBefore = Reflect.ownKeys(E).includes("prototype");
const descBefore: any = Object.getOwnPropertyDescriptor(E, "prototype");
const refDescBefore: any = Reflect.getOwnPropertyDescriptor(E, "prototype");
console.log(
  hasBefore, ownPropBefore, namesBefore, keysBefore,
  descBefore !== undefined, descBefore?.writable, descBefore?.enumerable, descBefore?.configurable,
  descBefore?.value === E.prototype, refDescBefore?.value === E.prototype,
  Reflect.defineProperty(E, "prototype", { configurable: true })
);
const N: any = function () {};
Reflect.preventExtensions(N);
const p1 = N.prototype;
p1.tag = 1;
const inst: any = new N();
console.log(p1 === N.prototype, inst.tag, Object.getPrototypeOf(inst) === p1, Object.getPrototypeOf(inst) === N.prototype);
const R: any = function (this: any, x: number) { this.x = x; };
Reflect.preventExtensions(R);
R.prototype.get = function (this: any) { return this.x; };
const r: any = new R(7);
console.log(r.get(), Object.getPrototypeOf(r) === R.prototype, Object.hasOwn(R, "prototype"));
"#
        ),
        "true true true true true true false false true true false\ntrue 1 true true\n7 true true"
    );
}

// Any object is a constructor's prototype, a function included; a primitive is not.
// Expected output is Node's.
#[test]
fn a_function_is_a_constructor_prototype() {
    assert_eq!(
        run_web_source(
            r#"
function base() { return 1; }
for (const proto of [Object, base, () => 1, null, 5] as any[]) {
  function P() {}
  (P as any).prototype = proto;
  const C: any = P;
  const made = Object.getPrototypeOf(new C());
  const bound = Object.getPrototypeOf(new (C.bind(null))());
  console.log(made === proto, made === Object.prototype, bound === made);
}
"#
        ),
        "true false true\ntrue false true\ntrue false true\nfalse true true\nfalse true true"
    );
}
