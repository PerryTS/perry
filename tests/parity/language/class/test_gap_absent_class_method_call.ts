// A method call whose receiver is one of several program classes, some of which lack the method: the lacking ones throw
// node's TypeError after the arguments ran, and every way such a class can gain the member keeps the full lookup.
const t = (f: () => unknown) => { try { console.log(f()); } catch (e) { console.log((e as Error).name + ": " + (e as Error).message); } };
const log: string[] = []; const arg = (x: number) => { log.push("arg" + x); return x; };
{ console.log("== take_plain");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_guard");
class S { n = 0; addS(x: number) { this.n += x; } }
class W { n = 0; wr(x: number) { this.n -= x; } }
function f(b: S | W, x: number) { if (b instanceof S) { b.addS(x); return; } b.wr(x); }
const s = new S(), w = new W(); for (let i = 0; i < 5; i++) { f(s, i); f(w, i); } console.log(s.n, w.n);
}
{ console.log("== take_two");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }

class S2 { addS(x: number) { return "S2" + x; } } class W { wr() {} } class W2 { q = 1; wr() { return this.q; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new S2(), arg(1))); t(() => f(new W(), arg(2))); t(() => f(new W2(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_static");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { static addS(x: number) { return "static" + x; } wr() {} }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
console.log(W.addS(4));
}
{ console.log("== take_nullish");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); t(() => f(null, arg(3))); t(() => f(undefined, arg(4)));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_subhas");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { wr() {} } class V extends W { addS(x: number) { return "V" + x; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); t(() => f(new V(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_inherit");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { wr() {} } class S3 extends S { } class W3 extends W { k = 2; }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); t(() => f(new S3(), arg(3))); t(() => f(new W3(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_argthrows");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const boom = (): number => { log.push("boom"); throw new RangeError("from the argument"); };
t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); t(() => { const b: any = log.length > 90 ? new S() : new W(); return b.addS(boom()); });
console.log(log.join()); log.length = 0;
}
{ console.log("== take_expr");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const os: any[] = [new S(), new W()]; const box = { v: os[0] };
t(() => f(os[0], arg(1))); t(() => f(os[1], arg(2))); t(() => os[1].addS(arg(3))); box.v = os[1]; t(() => box.v.addS(arg(4))); t(() => (log.length ? box.v : os[0]).addS(arg(5)));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_rest");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { wr() {} } function r(b: any, x: number) { return b.addS(x, arg(9), "s"); } function sp(b: any) { return b.addS(...more); } function o(b: any) { return b?.addS(arg(6)); }
function f(b: any, x: number) { return b.addS(x); }
const more = [7, 8];
t(() => r(new S(), arg(1))); t(() => r(new W(), arg(2))); t(() => sp(new S())); t(() => sp(new W())); t(() => o(new S())); t(() => o(new W())); t(() => o(null));
console.log(log.join()); log.length = 0;
}
{ console.log("== take_catchreuse");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }

let hits = 0; for (let i = 0; i < 4; i++) { const b: any = i % 2 ? new W() : new S(); try { b.addS(arg(i)); hits += 1; } catch (e) { hits += e instanceof TypeError ? 10 : 100; } finally { hits += 1000; } } console.log(hits); t(() => f(new S(), 1)); t(() => f(new W(), 1));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_own");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const w: any = new W(); w.addS = (x: number) => "own" + x;
t(() => f(new S(), arg(1))); t(() => f(w, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_ownctor");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { [k: string]: any; constructor(y: boolean) { if (y) this.addS = (x: number) => "ctor" + x; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(true), arg(2))); t(() => f(new W(false), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_computed");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const k = ["add", "S"].join(""); const w: any = new W(); w[k] = (x: number) => "comp" + x;
t(() => f(new S(), arg(1))); t(() => f(w, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_proto");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
(W.prototype as any).addS = function (x: number) { return "proto" + x; };
t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_protolate");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); (W.prototype as any).addS = function (x: number) { return "late" + x; }; t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_protocomp");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const k = ["add", "S"].join(""); (W.prototype as any)[k] = function (x: number) { return "protok" + x; };
t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_getter");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
Object.defineProperty(W.prototype, "addS", { get() { log.push("get"); return (x: number) => "getter" + x; }, configurable: true });
t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_owngetter");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const w = new W(); Object.defineProperty(w, "addS", { get() { log.push("get"); return (x: number) => "owng" + x; } });
t(() => f(new S(), arg(1))); t(() => f(w, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_assign");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const w = Object.assign(new W(), { addS(x: number) { return "assign" + x; } });
t(() => f(new S(), arg(1))); t(() => f(w, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_setproto");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const w = new W(); Object.setPrototypeOf(w, S.prototype);
t(() => f(new S(), arg(1))); t(() => f(w, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_dunder");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const w: any = new W(); w.__proto__ = { addS(x: number) { return "dunder" + x; } };
t(() => f(new S(), arg(1))); t(() => f(w, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_protorelink");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
Object.setPrototypeOf(W.prototype, S.prototype);
t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_proxy");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }
const p = new Proxy(new W() as any, { get(o, k) { return k === "addS" ? (x: number) => "proxy" + x : o[k]; } });
t(() => f(new S(), arg(1))); t(() => f(p, arg(2))); t(() => f(new W(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_literal");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); t(() => f({ addS: (x: number) => "lit" + x }, arg(3))); t(() => f({}, arg(4))); t(() => f("str", arg(5))); t(() => f(7, arg(6)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_subproto");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class B { } class W extends B { wr() {} } class V extends W { } (B.prototype as any).addS = function (x: number) { return "base" + x; };
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2))); t(() => f(new V(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_evaltwice");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { n = 0; wr(x: number) { this.n -= x; return "W" + this.n; } }
function f(b: any, x: number) { return b.addS(x); }

const M = (y: boolean): any => class { k = y; }; const A = M(true), D = M(false); (D.prototype as any).addS = (x: number) => "D" + x; t(() => f(new S(), arg(1))); t(() => f(new A(), arg(2))); t(() => f(new D(), arg(3)));
console.log(log.join()); log.length = 0;
}
{ console.log("== no_plainobjects");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { wr() { return 1; } }
function f(b: any, x: number) { return b.addS(x); }
function g(b: any, x: number) { return b.addS(x); }
function h(b: any, x: number) { return b.addS(x); }
const e: any = {}, q: any = { q: 1 }, grown: any = { a: 1 }; grown.z = 2; grown.y = 3; delete grown.a;
const mk = (i: number) => ({ i, two: i * 2 });
for (const o of [new S(), new W(), e, q, grown, mk(1), mk(2)]) t(() => f(o, 1));
for (const o of [new S(), {}]) t(() => g(o, 2));
const parsed = Object.create({ p: 1 }), sp = { ...q, r: 2 }, frozen = Object.freeze({ k: 1 });
for (const o of [new S(), sp, frozen, parsed]) t(() => h(o, 3));
}
{ console.log("== no_reshaped");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { a = 1; b = 2; wr() { return this.a; } }
function f(b: any, x: number) { return b.addS(x); }
function g(b: any, x: number) { return b.addS(x); }
const w1: any = new W(); w1.c = 3; w1.d = 4; w1.e = 5; const w2 = Object.freeze(new W()), w3 = Object.seal(new W()), w4 = Object.preventExtensions(new W());
for (const o of [new S(), new W(), w1, w2, w3, w4]) t(() => f(o, 1));
const w5: any = new W(); delete w5.a; const w6: any = new W(); for (let i = 0; i < 40; i++) w6["k" + i] = i; const w7 = Object.assign(new W(), { zz: 1 }); const w8 = new W(); Object.defineProperty(w8, "hid", { value: 1 });
for (const o of [new S(), new W(), w5, w6, w7, w8]) t(() => g(o, 2));
}
{ console.log("== no_field");
class S { n = 0; addS(x: number) { this.n += x; return "S" + this.n; } }
class W { addS = (x: number) => "field" + x; }
function f(b: any, x: number) { return b.addS(x); }

t(() => f(new S(), arg(1))); t(() => f(new W(), arg(2)));
console.log(log.join()); log.length = 0;
}
export {};
