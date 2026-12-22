// A module-level `let` that starts as an integer, changed by a body other than
// the top level: a copy of it holds what was written. (No top-level await here:
// it compiles the top level as a state machine, which never had the bug.)
const log = (name: string, v: any) =>
  console.log(name, typeof v, Object.is(v, -0) ? "-0" : typeof v === "bigint" ? `${v}n` : String(v));

let a = 0;
function setA() { a = 1.5; }
setA();
const a1 = a;
log("function", a1);
log("function + 1", a1 + 1);

let b: any = 1;
const item = { go(l: any) { b = l; return "t"; } };
item.go("de");
const b1 = b;
log("object method", b1);
log("read without a copy", b + 1);
log("argument", ((x: any) => typeof x)(b));
function kind(x: any) { return typeof x; }
log("function argument", kind(b));

let c: any = 1, d: any = 1, e: any = 1, f: any = 1, g: any = 1, h: any = 1, i: any = 1;
class K {
  field = (f = "field");
  constructor() { c = { ctor: 1 }; }
  method() { d = true; }
  static method() { e = 2 ** 40; }
  get getter() { g = null; return 1; }
  set setter(v: any) { h = v; }
  ["computed" + 1]() { i = -0; }
}
const k: any = new K();
k.method();
K.method();
k.getter;
k.setter = undefined;
k.computed1();
const c1 = c, d1 = d, e1 = e, f1 = f, g1 = g, h1 = h, i1 = i;
log("constructor", c1.ctor);
log("method", d1);
log("static method", e1);
log("field initialiser", f1);
log("getter", g1);
log("setter", h1);
log("computed member", i1);

let j: any = 1;
class S { static { j = "static block"; } }
const j1 = j;
log("static block", j1);

let m = 2147483647;
function inc() { m++; }
inc();
const m1 = m;
log("increment past int32", m1);

let n = 0;
function add(x: number) { n += x; }
for (let q = 0; q < 2; q++) {
  add(0.25);
  const n1 = n;
  log("compound in a loop", n1);
}

let o: any = 1, p: any = 1, r: any = 1;
function destructure(v: any) { [o, { p }] = [v, { p: v }]; ({ r = v } = {} as any); }
destructure(0.5);
const o1 = o, p1 = p, r1 = r;
log("array pattern", o1);
log("object pattern", p1);
log("pattern default", r1);

let s: any = 1;
function callback(v: any) { s = v; }
[0.5].forEach(callback);
const s1 = s;
log("callback", s1);

let t: any = 1;
function big() { t = 5n; }
big();
const t1 = t;
log("bigint", t1);
log("bigint | 2n", t1 | 2n);

let u: any = 1;
function* gen() { u = 0.5; yield 1; }
gen().next();
const u1 = u;
log("generator", u1);

let w: any = 3;
function shrink() { w = 1.5; }
let turns = 0;
for (let x = 0; x < w; x++) { turns++; if (x === 0) shrink(); }
log("loop bound", turns);

let y: any = 0;
function half() { y += 0.5; }
const seen: any[] = [];
for (y = 0; y < 3; y++) { half(); const y1 = y; seen.push(y1); }
log("loop counter", seen.join());

let z: any = 1;
function nested() { const inner = () => { z = "inner"; }; inner(); }
nested();
const z1 = z, z2 = z1, z3 = z2;
log("copy of a copy", z3);

export let live: any = 1;
export function setLive(v: any) { live = v; }
setLive(0.5);
const live1 = live;
log("exported", live1);

async function later() { a = 2.5; await null; }
later();
const a2 = a;
log("async function", a2);

// A binding only integers are written to keeps its value too.
let cnt = 0;
function tick() { cnt = (cnt + 7) & 255; }
for (let v = 0; v < 100; v++) tick();
const cnt1 = cnt;
log("integers only", cnt1);

// Reads of the binding itself, when the write changes its type.
let str: any = "abc", num: any = 1.5;
function swap() { str = 0.5; num = ["x"]; }
swap();
log("was a string: + 1", str + 1);
log("was a string: .length", str.length);
log("was a string: truthy", str ? "yes" : "no");
log("was a number: + 1", num + 1);
log("was a number: * 2", num * 2);
log("was a number: .length", num.length);

let key: any = 0;
const byKey = key;
function rename() { key = "length"; }
rename();
const items: any = [4, 5];
const key2 = key;
log("element by a first key", items[byKey]);
log("element by a changed key", items[key2]);

// Every place a write can stand, each with its own variable. The copy is made at
// the top level, where the write does not show.
// top closure
let form1: any = 0;
const write1 = () => { form1 = 1.5; }; write1();
const copy1 = form1;
log("top closure", `${typeof copy1} ${String(copy1)} ${String(form1)}`);
// top closure destructuring
let form2: any = 0;
const write2 = () => { [form2] = [1.5]; }; write2();
const copy2 = form2;
log("top closure destructuring", `${typeof copy2} ${String(copy2)} ${String(form2)}`);
// static block destructuring
let form3: any = 0;
class Form3 { static { [form3] = [1.5]; } }
const copy3 = form3;
log("static block destructuring", `${typeof copy3} ${String(copy3)} ${String(form3)}`);
// getter destructuring
let form4: any = 0;
class Form4 { get g() { ({ form4 } = { form4: 1.5 }); return 1; } } new Form4().g;
const copy4 = form4;
log("getter destructuring", `${typeof copy4} ${String(copy4)} ${String(form4)}`);
// field destructuring
let form5: any = 0;
class Form5 { f = ([form5] = [1.5]); } new Form5();
const copy5 = form5;
log("field destructuring", `${typeof copy5} ${String(copy5)} ${String(form5)}`);
// static field
let form6: any = 0;
class Form6 { static f = (form6 = 1.5); }
const copy6 = form6;
log("static field", `${typeof copy6} ${String(copy6)} ${String(form6)}`);
// static field closure
let form7: any = 0;
class Form7 { static f = () => { form7 = 1.5; }; } Form7.f();
const copy7 = form7;
log("static field closure", `${typeof copy7} ${String(copy7)} ${String(form7)}`);
// field closure
let form8: any = 0;
class Form8 { f = () => { form8 = 1.5; }; } new Form8().f();
const copy8 = form8;
log("field closure", `${typeof copy8} ${String(copy8)} ${String(form8)}`);
// computed key
let form9: any = 0;
class Form9 { [(form9 = 1.5, "k")]() {} }
const copy9 = form9;
log("computed key", `${typeof copy9} ${String(copy9)} ${String(form9)}`);
// default param
let form10: any = 0;
function write10(a = (form10 = 1.5)) {} write10();
const copy10 = form10;
log("default param", `${typeof copy10} ${String(copy10)} ${String(form10)}`);
// method default param
let form11: any = 0;
class Form11 { m(a = (form11 = 1.5)) {} } new Form11().m();
const copy11 = form11;
log("method default param", `${typeof copy11} ${String(copy11)} ${String(form11)}`);
// ctor default param
let form12: any = 0;
class Form12 { constructor(a = (form12 = 1.5)) {} } new Form12();
const copy12 = form12;
log("ctor default param", `${typeof copy12} ${String(copy12)} ${String(form12)}`);
// destructured param default
let form13: any = 0;
function write13({ a = (form13 = 1.5) } = {} as any) {} write13();
const copy13 = form13;
log("destructured param default", `${typeof copy13} ${String(copy13)} ${String(form13)}`);
// for-of target
let form14: any = 0;
function write14() { for (form14 of [1.5]) {} } write14();
const copy14 = form14;
log("for-of target", `${typeof copy14} ${String(copy14)} ${String(form14)}`);
// for-in target
let form15: any = 0;
function write15() { for (form15 in { a: 1 }) {} } write15();
const copy15 = form15;
log("for-in target", `${typeof copy15} ${String(copy15)} ${String(form15)}`);
// logical assign
let form16: any = 0;
function write16() { form16 ||= 1.5; form16 &&= 2.5; } write16();
const copy16 = form16;
log("logical assign", `${typeof copy16} ${String(copy16)} ${String(form16)}`);
// nullish
let form17: any = 0;
function write17() { form17 = null; form17 ??= 2.5; } write17();
const copy17 = form17;
log("nullish", `${typeof copy17} ${String(copy17)} ${String(form17)}`);
// class expression
let form18: any = 0;
const Form18 = class { m() { form18 = 1.5; } }; new Form18().m();
const copy18 = form18;
log("class expression", `${typeof copy18} ${String(copy18)} ${String(form18)}`);
// nested class
let form19: any = 0;
function write19() { class Form19 { m() { form19 = 1.5; } } new Form19().m(); } write19();
const copy19 = form19;
log("nested class", `${typeof copy19} ${String(copy19)} ${String(form19)}`);
// tagged default in arrow
let form20: any = 0;
const write20 = (a = (form20 = 1.5)) => a; write20();
const copy20 = form20;
log("tagged default in arrow", `${typeof copy20} ${String(copy20)} ${String(form20)}`);
// heritage
let form21: any = 0;
class Form21 extends (form21 = 1.5, Object) {}
const copy21 = form21;
log("heritage", `${typeof copy21} ${String(copy21)} ${String(form21)}`);
// decrement
let form22: any = 0;
let low22 = -2147483648; function write22() { low22--; form22 = low22; } write22();
const copy22 = form22;
log("decrement", `${typeof copy22} ${String(copy22)} ${String(form22)}`);

// object-literal methods as writers: a computed-key call, a direct call, a literal returned from a function
let form23: any = 1;
const item23 = { go(l: any) { form23 = l; return "t"; } };
const key23: any = process.argv.length > 0 ? "go" : "x";
(item23 as any)[key23]("de");
const copy23 = form23;
log("literal method, computed key", `${typeof copy23} ${String(copy23)} ${String(copy23 + 1)}`);
let form24: any = 1;
const item24 = { go(v: any) { form24 = v; } };
item24.go("de");
const copy24 = form24;
log("literal method, direct", `${typeof copy24} ${String(copy24)} ${String(copy24 + 1)}`);
let form25: any = 1;
function make25() { return { go(v: any) { form25 = v; } }; }
make25().go("o");
const copy25 = form25;
log("literal method, returned literal", `${typeof copy25} ${String(copy25)} ${String(copy25 + 1)}`);
let form26: any = 1;
const item26 = { set v(x: any) { form26 = x; }, get w() { form26 = "g"; return 0; } };
item26.v = "s";
const copy26 = form26;
log("literal setter", `${typeof copy26} ${String(copy26)} ${String(copy26 + 1)}`);
item26.w;
const copy26b = form26;
log("literal getter", `${typeof copy26b} ${String(copy26b)} ${String(copy26b + 1)}`);
let form27: any = 1;
const item27: any = { f: (v: any) => { form27 = v; }, ["c" + "k"](v: any) { form27 = v + "c"; } };
item27["f"]("ar");
const copy27 = form27;
log("literal arrow field by string key", `${typeof copy27} ${String(copy27)} ${String(copy27 + 1)}`);
item27.ck("x");
const copy27b = form27;
log("literal computed-key method", `${typeof copy27b} ${String(copy27b)} ${String(copy27b + 1)}`);
