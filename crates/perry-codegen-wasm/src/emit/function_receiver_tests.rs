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
