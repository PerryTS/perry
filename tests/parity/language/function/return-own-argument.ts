// Rule R-RET-OWN: a function that returns its parameter from some of its
// returns: every call's result is its own argument or the other result.
class A { k = "n"; name() { return "A"; } }
class B { k = "n"; name() { return "B"; } }
class C { k = "c"; name() { return "C"; } }
class D { k = "d"; name() { return "D"; } }
const show = (v: any): string => v === undefined ? "undefined" : v === null ? "null" : typeof v === "object" && typeof v.name === "function" ? v.name() : String(v);
const kind = (x: any): any => x === undefined || x === null ? "nil" : typeof x === "number" ? "num" : x.k;

var wrap = function (obj: any, alt: any = null): any {
  const type = kind(obj);
  if (type === "n") {
    return obj;
  } else if (alt === null && type === "num") {
    return node(new C(), alt);
  } else if (type === "d") {
    return obj.isFn ? obj : new B();
  }
  return obj;
};
var node = (val: any, alt: any = null): any => (/* new */ wrap(val, alt));

const w: any = wrap, n: any = node;
for (const v of [new A(), new B(), new C(), new D(), 5, "s", undefined, null] as any[]) console.log("loop", show(n(v)));
console.log(show(node(new A())), show(node(new B())), show(node(new D())), show(node(7)), show(node(7, 1)), show(node("q")));
console.log("missing", show(n()), show(w()));
console.log("spread", show(n(...[new A()])), show(n(...([] as any[]))), show(n(...[7, 1])));
console.log("apply", show(n.apply(null, [new B()])), show(n.call(null, new A())), show(n.bind(null, new B())()), show(Reflect.apply(n, null, [new A()])));
console.log("map", [new A(), 3, new B()].map((x: any, i: number) => show(n(x))).join(), [new A(), new B()].map(n as any).map(show).join());

function F(this: any, x: any): any { this.t = 1; if (kind(x) === "n") return x; return 4; }
console.log("new", show(new (F as any)(new A())), new (F as any)(3).t, new (F as any)(undefined).t);

const cond = (x: any): any => kind(x) === "n" ? x : new C();
const or = (c: any, x: any): any => c || x;
const nn = (c: any, x: any): any => c ?? x;
const and = (c: any, x: any): any => c && x;
const comma = (x: any): any => (kind(x), x);
console.log("arms", show(cond(new A())), show(cond(new D())), show(or(0, new B())), show(or(new A(), 1)), show(nn(null, new B())), show(nn(0, 1)), show(and(0, new A())), show(and(1, new A())), show(comma(new B())));

function mapped(x: any): any { arguments[0] = new C(); return x; }
function written(x: any, y: any = (x = new C())): any { return x; }
function closed(x: any): any { [1].forEach(() => { x = new D(); }); return x; }
function guarded(x: any): any { if (x === undefined) return x; if (typeof x === "string") return x; return new C(); }
function fin(x: any): any { try { return x; } finally { if (kind(x) === "d") return new B(); } }
function fall(x: any): any { if (kind(x) === "n") return x; }
const strict = (() => { "use strict"; return function (x: any): any { return x; }; })();
console.log("out", show(written(new A())), show(written(new A(), 1)), show(closed(new A())), show(guarded(undefined)), show(guarded("g")), show(guarded(1)));
console.log("fin", show(fin(new A())), show(fin(new D())), show(fall(new B())), show(fall(1)), show(strict(new A())), show(typeof mapped(new A())));

async function later(x: any): Promise<any> { if (kind(x) === "n") return x; return new C(); }
function* gen(x: any): any { yield 1; return x; }
class M { pick(x: any): any { return kind(x) === "n" ? x : this; } name() { return "M"; } }
const it = gen(new A()); it.next();
console.log("gen", show(it.next().value), show(new M().pick(new B())), show(new M().pick(1)));
let deep = (x: any, d: number): any => d === 0 ? x : deep(x, d - 1);
console.log("deep", show(deep(new A(), 3)), show(deep(new B(), 0)), deep(41, 5) + 1, deep("s", 2) + "t");
let chosen: any = process.argv.length > 99 ? cond : comma;
console.log("late", show(chosen(new D()))); chosen = cond; console.log(show(chosen(new D())));
later(new A()).then((r) => { console.log("async", show(r)); return later(2); }).then((r) => console.log(show(r)));

// A narrowed read of the parameter, and a returned call of a call.
class N { isNode = true; k = "n"; name() { return "N"; } }
class O { isNode = true; k = "d"; name() { return "O"; } }
const isNode = (v: any): any => { if (v && v.isNode === true) return v; if (typeof v === "number") return new C(); return "none"; };
const obj = (v: any): any => typeof v === "object" && v !== null ? v : new D();
const text = (v: any): any => { if (typeof v === "string") return v; if (["a", "b"].includes(v)) return v; return 0; };
const known = (v: any): any => ["a", "b"].indexOf(v) >= 0 ? v : "?";
const pos = (v: any): any => { if (typeof v === "number" && v >= 0) return v; return -1; };
const truthy = (v: any): any => { if (v) return v; return "falsy"; };
const id = (x: any): any => x;
const two = (y: any, x: any): any => kind(y) === "n" ? x : y;
const o1 = (p: any): any => id(isNode(p));
const o2 = (p: any): any => obj(id(isNode(p)));
const o3 = (p: any): any => two(p, obj(p));
const o4 = (p: any): any => id(kind(p) === "n" ? isNode(p) : obj(id(p)));
const o5 = (p: any): any => { if (p instanceof Array) return id(p); return truthy(p); };
const vals: any[] = [new N(), new O(), new A(), 7, -3, 0, -0, NaN, "a", "x", "", null, undefined, true, false, [1, 2], Symbol.iterator.toString()];
for (const [name, g] of Object.entries({ isNode, obj, text, known, pos, truthy, o1, o2, o3, o4, o5 } as any) as any) {
  console.log(name, vals.map((v) => show((g as any)(v))).join());
}
console.log("direct", show(isNode(new N())), show(isNode(new O())), show(isNode(new A())), show(o1(new N())), show(o1(new O())), show(o1(4)), show(o2(new O())), show(o2(1)), show(o3(new N())), show(o3(new O())), show(o4(new N())), show(o4(new B())));
console.log("prims", pos(5) + 1, pos(-5) + 1, Object.is(pos(-0), -0), Object.is(truthy(-0), "falsy"), text("a") + "!", known("b") + "!", known("z") + "!", isNode(undefined).length, o5([1, 2, 3]).length, truthy(NaN));
const parsed: any = JSON.parse('{"isNode":true,"q":4}');
console.log("json", isNode(parsed).q, o1(parsed).q, o2(parsed).q, obj(parsed) === parsed, o4(parsed).isNode);
const px: any = new Proxy(new N(), {});
console.log("proxy", isNode(px) === px, o1(px) === px, isNode(Object.prototype), obj(Math) === Math, o1(Math));
let seen = 0; const flip: any = { get isNode() { seen++; return seen % 2 === 1; } };
console.log("getter", isNode(flip) === flip, isNode(flip), o1(flip) === flip, seen);
