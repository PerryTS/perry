// A closure in a parameter default reads or writes a parameter that has no value yet: a ReferenceError
// while the defaults run, the parameter's value afterwards.
const t = (name: string, f: () => any) => {
  try { console.log(name, JSON.stringify(f())); } catch (e: any) { console.log(name, String(e)); }
};

function called(a: any = (() => b + 1)(), b: any = 3) { return [a, b]; }
t("called", () => called());
t("called, later argument passed", () => called(undefined, 5));
t("called, default not taken", () => called(1));
t("called, both passed", () => called(1, 2));
function sum(a: any = (() => { let s = 0; for (let i = 0; i < list.length; i++) s += list[i]; return s; })(), list: any = [1, 2, 3]) { return [a, list]; }
t("loop", () => sum());
t("loop, default not taken", () => sum(0));
function own(a: any = (() => a)()) { return a; }
t("own", () => own());
t("own, passed", () => own(4));
function direct(a: any = a) { return a; }
try { direct(); } catch (e: any) { console.log("own, no closure", e.name); }
function plain(a: any = (() => b)(), b: any) { return [a, b]; }
t("no default of its own", () => (plain as any)(undefined, 7));
t("no default of its own, passed", () => plain(6, 7));
function rest(a: any = (() => r.length)(), ...r: any[]) { return [a, r]; }
t("rest", () => rest(undefined, 1, 2));
t("rest, default not taken", () => rest(0, 1, 2));
function nested(a: any = (() => (() => b)())(), b: any = 3) { return a; }
t("nested", () => nested());
function callback(a: any = [1, 2].map((x) => x + b), b: any = 3) { return a; }
t("callback", () => callback());
function object(a: any = { m() { return b; } }.m(), b: any = 3) { return a; }
t("object method", () => object());
function getter(a: any = { get v() { return b; } }.v, b: any = 3) { return a; }
t("object getter", () => getter());

function kept(a: any = () => b, b: any = 3) { return a(); }
t("after the defaults", () => [kept(), kept(undefined, 5)]);
function handed(a: any = [() => b].concat([]), b: any = 3) { b++; return [a[0](), b]; }
t("after the defaults, code ran", () => [handed(), handed(undefined, 5)]);
function through(a: any = () => b, c: any = a(), b: any = 3) { return [a(), c, b]; }
t("called by another default", () => through());
t("called by another default, not taken", () => through(undefined, 1));
function bound(b: any = 3, a: any = (() => b + 1)()) { return a; }
t("earlier parameter", () => [bound(), bound(5)]);
function caught(a: any = (() => { try { return b; } catch (e: any) { return e.name; } })(), b: any = 3) { return [a, b]; }
t("caught inside", () => caught());
function tried(get: any = () => b, first: any = (() => { try { return get(); } catch (e: any) { return e.name; } })(), b: any = 3, last: any = get()) { return [first, last, get()]; }
t("before and after", () => tried());
function pattern(get: any = () => b, [x = get()]: any = [], b: any = 3) { return x; }
t("called by a pattern", () => pattern());
t("called by a pattern, not taken", () => pattern(undefined, [1]));

function plus(get: any = () => b, a: any = +get, b: any = 3) { return a; }
function minus(get: any = () => b, a: any = -get, b: any = 3) { return a; }
function tilde(get: any = () => b, a: any = ~get, b: any = 3) { return a; }
function kinds(get: any = () => b, a: any = [!get, typeof get, -1], b: any = 3) { return [a, get()]; }
const valueOf = Function.prototype.valueOf;
(Function.prototype as any).valueOf = function (this: any) { return this(); };
t("called by a conversion, +", () => plus());
t("called by a conversion, -", () => minus());
t("called by a conversion, ~", () => tilde());
t("called by a conversion, not taken", () => [plus(undefined, 1), minus(undefined, 1), tilde(undefined, 1)]);
t("no conversion", () => kinds());
Function.prototype.valueOf = valueOf;

function store(a: any = (() => { b = 1; return 0; })(), b: any = 3) { return [a, b]; }
t("store", () => store());
function storeNow(a: any = (b = 1, (() => b)()), b: any = 3) { return [a, b]; }
t("store by the default", () => storeNow());
function update(a: any = (() => b++)(), b: any = 3) { return [a, b]; }
t("update", () => update());
function storeKept(set: any = [(v: any) => { b = v; }].slice(), b: any = 3) { set[0](9); return b; }
t("store after the defaults", () => storeKept());
function storePattern(a: any = (() => { x = 1; return 0; })(), [x]: any = [3]) { return [a, x]; }
t("store to a pattern name", () => storePattern());
t("store to a pattern name, default not taken", () => storePattern(2));
function typed(a: number = (() => b * 2)(), b: number = 3, c: string = "s"): string { b += 1; return c + a + b; }
t("typed", () => typed());
t("typed, default not taken", () => [typed(1), typed(1, 5), typed(1, 5, "x")]);
t("kind", () => { const f = (a: any = (() => typeof b)(), b: any = 1) => a; return f(); });

function redeclared(a: any = [() => b].slice(), b: any = 3) { const before = b; var b: any; const same = b; var b: any = 4; function read() { return b; } return [before, same, read()]; }
t("var of the same name", () => redeclared());
function redeclaredPattern(a: any = [() => x].slice(), [x]: any = [3]) { var x: any; const before = x; x = 4; function read() { return x; } return [before, read()]; }
t("var of the same pattern name", () => redeclaredPattern());
function counted(a: any = (() => b)(), b: any = 3) { return [arguments.length, arguments[1], a, b]; }
t("arguments", () => counted(1));
t("arguments, thrown", () => counted());
function closures(a: any = (() => b)(), b: any = 0) { return [() => ++b, () => b]; }
t("body closures", () => { const [up, get] = closures(1); up(); up(); return [get(), closures(1, 5)[1]()]; });

const arrow = (a: any = (() => b + 1)(), b: any = 3) => [a, b];
t("arrow", () => arrow());
t("arrow, default not taken", () => arrow(1));
const expression = function (a: any = (() => b + 1)(), b: any = 3) { return [a, b]; };
t("function expression", () => expression());
t("function expression, default not taken", () => expression(1));
class K {
  v: any;
  constructor(a: any = (() => b + 1)(), b: any = 3) { this.v = [a, b]; }
  m(a: any = (() => b + 1)(), b: any = 3) { return [a, b]; }
  static s(a: any = (() => b + 1)(), b: any = 3) { return [a, b]; }
  #p(a: any = (() => b + 1)(), b: any = 3) { return [a, b]; }
  p(...x: any[]) { return this.#p(...x); }
  set w(x: any) { this.v = x; }
  set d(a: any = (() => a)()) { this.v = a; }
}
class L extends K { constructor(a: any = (() => b)(), b: any = 3) { super(a, b); } }
t("constructor", () => new K());
t("constructor, default not taken", () => [new K(1), new K(1, 2)]);
t("derived constructor", () => new L());
t("derived constructor, default not taken", () => new L(1));
const k = new K(0);
t("method", () => k.m());
t("method, default not taken", () => k.m(1));
t("static", () => K.s());
t("static, default not taken", () => K.s(1));
t("private", () => k.p());
t("private, default not taken", () => k.p(1));
t("setter", () => { k.d = undefined; });
t("setter, default not taken", () => { k.d = 2; return k.v; });
const o = { m(a: any = (() => b + 1)(), b: any = 3) { return [a, b]; }, *g(a: any = (() => b + 1)(), b: any = 3) { yield a; yield b; } };
t("object literal", () => o.m());
t("object literal, default not taken", () => o.m(1));
t("object literal generator", () => [...o.g()]);
t("object literal generator, default not taken", () => [...o.g(1)]);

function* gen(a: any = (() => b + 1)(), b: any = 3) { yield a; b++; yield b; }
t("generator, at the call", () => { gen(); return "no error"; });
t("generator, default not taken", () => [[...gen(1)], [...gen(1, 5)]]);
function* genKept(a: any = [() => b].slice(), b: any = 3) { yield a[0](); b++; yield a[0](); }
t("generator, after the defaults", () => [...genKept()]);

function outer(b: any) { function inner(a: any = (() => b)(), b: any = 3) { return a; } return inner(); }
t("shadows an outer name", () => outer("outer"));
function hidden(a: any = ((b: any) => b)(1), b: any = 3) { return [a, b]; }
t("name of its own", () => hidden());

// The members of a class in a default read it as a closure does.
function lateClass(C: any = class { m() { return b; } }, b: any = 3) { return new C().m(); }
t("class method, after the defaults", () => [lateClass(), lateClass(undefined, 5)]);
const name = (f: () => any) => { try { return f(); } catch (e: any) { return e.name; } };
function classMethod(a: any = new (class { m() { return b; } })().m(), b: any = 3) { return a; }
function classField(a: any = new (class { x = b; })().x, b: any = 3) { return a; }
function classStatic(a: any = (class { static x = b; }).x, b: any = 3) { return a; }
function classHeritage(a: any = class extends B {}, B: any = Object) { return typeof a; }
function classInClosure(a: any = (() => { class C { m() { return b; } } return new C().m(); })(), b: any = 3) { return a; }
function classKept(a: any = [() => { class C { m() { return b; } } return new C().m(); }].slice(), b: any = 3) { return a[0](); }
function classInBody(a: any = (() => b)(), b: any = 3) { class C { m() { return b; } } b++; return new C().m(); }
t("classes", () => [classMethod, classField, classStatic, classHeritage, classInClosure, classKept].map((f) => name(f)));
t("classes, default not taken", () => [classMethod(1), classField(1), classStatic(1), classHeritage(1), classInClosure(1), classInBody(1)]);

const report = (name: string, p: () => Promise<any>) => {
  try { return p().then((v) => console.log(name, JSON.stringify(v)), (e) => console.log(name, String(e))); } catch (e: any) { console.log(name, "thrown at the call", String(e)); }
};
async function waits(a: any = (() => b + 1)(), b: any = 3) { await null; b++; return [a, b]; }
const waitsArrow = async (a: any = (() => b + 1)(), b: any = 3) => { await null; return [a, b]; };
async function waitsKept(a: any = [() => b].slice(), b: any = 3) { await null; b++; return a[0](); }
async function* asyncGen(a: any = (() => b + 1)(), b: any = 3) { yield a; await null; yield b; }
(async () => {
  await report("async", () => waits());
  await report("async, default not taken", () => waits(1));
  await report("async arrow", () => waitsArrow());
  await report("async arrow, default not taken", () => waitsArrow(1));
  await report("async, after the defaults", () => waitsKept());
  t("async generator, at the call", () => { asyncGen(); return "no error"; });
  await report("async generator, default not taken", async () => { const r: any[] = []; for await (const v of asyncGen(1)) r.push(v); return r; });
  let hot = 0;
  for (let i = 0; i < 20000; i++) hot += called(i)[1] + (kept(undefined, i) as number) + handed(undefined, { i }.i)[1];
  console.log("many calls", hot);
})();
