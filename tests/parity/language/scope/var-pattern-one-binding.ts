// A `var` in a destructuring pattern names the function's one binding of that
// name, whatever block, loop head or pattern the declarator stands in.
const obj: any = { p: 7, q: { p: 8 }, a: 9, z: 1 };
const show = (label: string, ...v: any[]) => console.log(label, ...v.map((x) => JSON.stringify(x)));

function shorthand(c: boolean) { var p: any = 1; if (c) { var { p } = obj; } return p; }
function shorthandDefault(c: boolean) { var p: any = 1; if (c) { var { p = 5 } = {} as any; } return p; }
function rename(c: boolean) { var p: any = 1; if (c) { var { a: p } = obj; } return p; }
function nested(c: boolean) { var p: any = 1; if (c) { var { q: { p } } = obj; } return p; }
function arrayLeaf(c: boolean) { var p: any = 1; if (c) { var [, p] = [3, 4] as any[]; } return p; }
function arrayNested(c: boolean) { var p: any = 1; if (c) { var [[{ p }]] = [[obj]] as any[]; } return p; }
function objectRest(c: boolean) { var p: any = 1; if (c) { var { p: _x, q: _y, ...p } = obj; } return p; }
function arrayRest(c: boolean) { var p: any = 1; if (c) { var [, ...p] = [3, 4, 5] as any[]; } return p; }
function computed(c: boolean) { var p: any = 1; if (c) { var { ["a"]: p } = obj; } return p; }
function forOf(c: boolean) { var p: any = 1; if (c) { for (var { p } of [obj, { p: 11 }]) show("  in", p); } return p; }
function forOfMap(m: Map<any, any>) { var k: any = 0, v: any = 0; for (var [k, v] of m) show("  in", k, v); return [k, v]; }
function forInit(c: boolean) { var p: any = 1; if (c) { for (var { p } = obj, i = 0; i < 1; i++) show("  in", p); } return p; }
function param(p: any, c: boolean) { if (c) { var { p } = obj; } return p; }
function paramDefault(p: any = 2, c: boolean) { if (c) { var { p } = obj; } return p; }
function reversed(c: boolean) { if (c) { var { p } = obj; } var p: any; return p; }
function reversedInit(c: boolean) { if (c) { var { p } = obj; show("  in", p); } var p: any = 1; return p; }
function readBefore(c: boolean) { const before = p; if (c) { var { p } = obj; } return [before === undefined, p]; }
function twice(c: boolean) { var { p } = { p: 1 } as any; if (c) { var { p } = obj; } return p; }
function sameList() { var p: any = 1; var { p } = obj; return p; }
function selfDefault() { var p: any = 1; { var { p = p + 1 } = {} as any; } return p; }
function sourceReads() { var p: any = { p: 3 }; { var { p } = p; } return p; }
function captureBefore(c: boolean) { var p: any = 1; const get = () => p; if (c) { var { p } = obj; } return [get(), p]; }
function captureInside(c: boolean) { var p: any = 1; let get: any; if (c) { var { p } = obj; get = () => p; } p = 20; return get(); }
function captureWrite(c: boolean) { var p: any = 1; if (c) { var { p } = obj; } (() => { p = 30; })(); return p; }
function loop() { var p: any = 0; for (let i = 0; i < 4; i++) { if (i % 2) { var { p } = { p: p + i } as any; } else { p++; } } return p; }
function tryCatch() { var p: any = 1; try { var { p } = obj; throw 0; } catch { p += 1; } finally { var { a } = obj; } return [p, a]; }
function switchCase(n: number) { var p: any = 1; switch (n) { case 1: var { p } = obj; break; default: var [p] = ["d"] as any[]; } return p; }
function* gen(c: boolean): any { var p: any = 1; if (c) { var { p } = obj; yield p; } yield p; if (c) { var { p = yield "ask" } = {} as any; } yield p; }
async function asy(c: boolean) { var p: any = 1; if (c) { var { p } = await Promise.resolve(obj); } await 0; return p; }
async function asyLoop() { var p: any = 1; for await (var { p } of [obj, Promise.resolve({ p: 12 })]) show("  in", p); return p; }
class C { m(c: boolean) { var p: any = 1; if (c) { var { p } = obj; } return p; } static s = (c: boolean) => { var p: any = 1; if (c) { var { p } = obj; } return p; }; }
// A lexical declaration of the same name is a binding of its own.
function shadow() { var p: any = 1; { const { p } = obj; show("  in", p); } { let { p = 4 } = {} as any; p++; show("  in", p); } return p; }
function inner() { var p: any = 1; (() => { var { p } = obj; show("  in", p); })(); return p; }

// Writes from closures and other statements to a `var` a loop head pattern binds.
const pairs = () => new Map<any, any>([[1, "a"], [2, "b"]]);
function headMapWrite() { for (var [k, v] of pairs()); k = "w"; const f = () => { v = "c"; }; f(); return [k, v]; }
function headArrayWrite() { for (var [p, ...r] of [[1, 2, 3]] as any[]); const f = () => { p = "w"; r = "x"; }; f(); return [p, r]; }
function headObjectWrite() { for (var { p, ...r } of [obj]); p = "w"; const f = () => { r = "x"; }; f(); return [p, r]; }
function headBodyWrite() { for (var [p] of [[1], [2]] as any[]) { p = p + "!"; } return p; }
function headForInWrite() { for (var [a, b] in { xy: 1 } as any); a = a + "!"; return [a, b]; }
function* pairsGen(): any { yield [1, 2]; }
function headGeneratorWrite() { for (var [p] of pairsGen()) { p = p + "!"; } p = p + "?"; return p; }
function headInitWrite() { const f = () => { p = "w"; return p; }; for (var { p }: any = obj, i = 0; i < 1; i++); f(); return p; }
show("heads", headMapWrite(), headArrayWrite(), headObjectWrite(), headBodyWrite(), headForInWrite(), headGeneratorWrite(), headInitWrite());

// A closure writes its function's binding, not a module `var` of the same name
// declared further down.
function sameNameA() { const f = () => { sa = 9; return sa; }; if (f) { var { sa }: any = { sa: 1 }; } return [f(), sa]; }
function sameNameB() { const f = () => { sb = 9; return sb; }; { var sb: any = 1; } return [f(), sb]; }
function sameNameC() { let sc: any = 1; const f = () => { sc = 9; return sc; }; return [f(), sc]; }
function sameNameD(sd: any) { const f = () => { [sd] = [9]; return sd; }; return [f(), sd]; }
{ let se: any = 5; const before = [se, se = 2]; show("same name", before, se); }
show("same name", sameNameA(), sameNameB(), sameNameC(), sameNameD(1));
var sa: any = "a", sb: any = "b", sc: any = "c", sd: any = "d", se: any;
show("same name", sa, sb, sc, sd, se === undefined);

// A `var` with a literal re-declares a parameter: up to it, the parameter keeps
// its argument or its default.
function defaulted(p: any = 77): any { const before = p; var p: any = 1; return [before, p]; }
function defaultedString(p: any = 77): any { const before = p; { var p: any = "s"; } return [before, p]; }
function defaultedCapture(p: any = 77, get = () => p): any { const before = [p, get()]; var p: any = 1; return [before, p]; }
const defaultedArrow = (p: any = 77) => { const before = p; var p: any = null; return [before, p]; };
class Defaulted { m(p: any = 77) { const before = p; var p: any = 1; return [before, p]; } }
const redeclared: any = {
  fn: function (p: any) { const before = p; var p: any = 1; return [before, p]; },
  set(p: any) { if (p === undefined) p = 5; const before = p; var p: any = 1; return [before, p]; },
  text(p: any) { if (p === undefined) p = "k"; const before = p; var p: any = 1.5; p += 1; return [before, p]; },
  loop(p: any) { const before = p; for (var p: any = 0; p < 3; p++); return [before, p]; },
  of(p: any) { const before = p; for (var p of [1, 2] as any[]); return [before, p]; },
  bare(p: any) { const before = p; var p: any; return [before, p]; },
};
for (const name in redeclared) for (const v of [undefined, 7, 1.5, "s", null, true]) show(name, redeclared[name](v));
function guardedByHand(p: any): any { if (p === undefined) p = 5; const before = p; var p: any = 1; return [before, p]; }
function guardAfterTwo(): any { var p: any = 1; const before = p; var p: any = undefined; if (p === undefined) p = 5; return [before, p]; }
function guardAfterClosure(): any { const clear = () => { p = undefined; }; { var p: any = 1; clear(); if (p === undefined) p = 2; } return p; }
show("defaults", defaulted(), defaulted(5), defaultedString(), defaultedCapture(), defaultedArrow(), new Defaulted().m(), guardedByHand(undefined), guardAfterTwo(), guardAfterClosure());

// The captured parameter keeps one cell across a generator's or async body's steps,
// and the block's `const` keeps its own.
function* generatorParam(c: any, p: any): any {
  const fns: any[] = [];
  if (c) { var p: any = 1; var { q }: any = { q: 2 }; }
  { const { q }: any = { q: "in" }; fns.push(() => q); yield q; }
  function get() { return p; }
  yield fns.map((f) => f());
  p = p + "!";
  yield [get(), q];
}
async function asyncParam(c: any, p: any) {
  const fns: any[] = [];
  if (c) { await 0; var p: any = 1; var { q }: any = { q: 2 }; }
  { const { q }: any = { q: "in" }; fns.push(() => q); await q; }
  const get = () => p;
  p = p + "!";
  return [get(), q, ...fns.map((f) => f())];
}
show("generator parameter", [...generatorParam(true, "a")], [...generatorParam(false, "a")]);
Promise.all([asyncParam(true, "a"), asyncParam(false, "a")]).then((r) => show("async parameter", r));

const cases: [string, (c: boolean) => any][] = [
  ["shorthand", shorthand], ["shorthandDefault", shorthandDefault], ["rename", rename], ["nested", nested],
  ["arrayLeaf", arrayLeaf], ["arrayNested", arrayNested], ["objectRest", objectRest], ["arrayRest", arrayRest],
  ["computed", computed], ["forOf", forOf], ["forInit", forInit], ["param", (c) => param(2, c)],
  ["paramDefault", (c) => paramDefault(undefined, c)], ["reversed", reversed], ["reversedInit", reversedInit],
  ["readBefore", readBefore], ["twice", twice], ["captureBefore", captureBefore],
  ["captureWrite", captureWrite], ["method", (c) => new C().m(c)], ["static", C.s],
];
for (const [name, f] of cases) { show(name, f(true)); show(name, f(false)); }
show("forOfMap", forOfMap(new Map<any, any>([[1, "a"], [2, "b"]])), forOfMap(new Map()));
show("sameList", sameList(), selfDefault(), sourceReads(), captureInside(true), loop(), tryCatch());
show("switchCase", switchCase(1), switchCase(2));
show("shadow", shadow(), inner());
for (const c of [true, false]) { const g = gen(c); let r = g.next(); while (!r.done) { show("gen", r.value); r = g.next("sent"); } }

// Module top level.
var mp: any = 1;
const early = () => mp;
if (obj.z) { var { mp } = { mp: 2 } as any; show("module", mp, early()); }
show("module", mp, early());
const earlyMr = () => [mr, ms];
{ var { mr } = { mr: 3 } as any; var ms: any = 4; }
var mr: any, ms: any;
show("module", mr, ms, earlyMr(), readMr());
function readMr() { return mr; }
for (var { mp } of [{ mp: 5 }, { mp: 6 }] as any[]);
for (var [mk, mv] of new Map<any, any>([["k", 1]]));
var mk: any, mv: any;
show("module", mp, early(), mk, mv);
try { throw 0; } catch { var { mt = 4 } = {} as any; }
var mt: any;
show("module", mt);

(async () => { show("async", await asy(true), await asy(false), await asyLoop()); })();
