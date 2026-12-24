// A member call whose receiver and member are proven has no by-name arm:
// Array, Set, Map and string built-ins, class-set receivers, and the same
// receivers beside null / undefined. The nullish TypeError comes before the
// arguments (13.3.6.1); each refused receiver runs the member it holds.
import { Base, Far, pick } from "./fixtures/proven_member_call_lib.ts";

const out: string[] = [];
const log = (s: any) => { out.push(String(s)); return s; };
function attempt(name: string, f: () => any) {
  let r: string;
  try { r = JSON.stringify(f()) ?? "undefined"; } catch (e: any) { r = e.constructor.name + ": " + e.message; }
  console.log(name, r, out.splice(0, out.length).join(","));
}
const maybe = <T>(v: T, i: number): T | undefined => (i % 3 === 2 ? undefined : v);
const churn = (n: number) => { let s: any[] = []; for (let i = 0; i < n; i++) s = [s.length, { i }]; return n; };

// Arrays: every arity of push, a field receiver, a local receiver.
class Rec { children: any = []; tags: any = null; }
const rec: any = new Rec();
attempt("push0", () => rec.children.push());
attempt("push1", () => [rec.children.push(log(1)), rec.children.length]);
attempt("push3", () => [rec.children.push(log("a"), { b: 1 }, churn(50)), rec.children]);
attempt("push spread", () => [rec.children.push(0, ...[7, 8], "z", ...new Set([9])), rec.children.length]);
attempt("push many", () => { const v: any = []; for (let i = 0; i < 300; i++) v.push(i, { i }, "s" + i); return [v.length, v[899], v[1].i, v[898].i]; });
attempt("push reassigned", () => { let v: any = [1]; const w = v; const n = v.push((v = [5, 6, 7], 2), 3); return [n, v, w]; });
attempt("unshift reassigned", () => { let v: any = [1]; const w = v; const n = v.unshift((v = [5, 6, 7], 2), 3); return [n, v, w]; });
attempt("splice reassigned", () => { let v: any = [1, 2, 3]; const w = v; const n = v.splice((v = [5], 1), 1, 8, 9); return [n, v, w]; });
attempt("push closure", () => { let v: any = []; const f = (i: number) => v.push(i, -i); for (let i = 0; i < 40; i++) f(i); return [v.length, v[79]]; });
for (const n of ["frozen", "sealed", "noext"]) {
  attempt("push " + n, () => {
    const v: any = [1, 2];
    if (n === "frozen") Object.freeze(v); else if (n === "sealed") Object.seal(v); else Object.preventExtensions(v);
    try { v.push(log("x"), log("y")); } catch (e: any) { return [e.constructor.name, v]; }
    return v;
  });
}
attempt("push readonly length", () => {
  const v: any = [1]; Object.defineProperty(v, "length", { writable: false });
  try { v.push(2, 3); } catch (e: any) { return [e.constructor.name, v.length]; }
  return v;
});
attempt("push holes", () => { const v: any = [1, , 3]; v.length = 5; return [v.push(6, 7), 1 in v, 4 in v, v[5]]; });
attempt("push index setter", () => {
  const v: any = [];
  Object.defineProperty(v, "1", { set(x) { log("set" + x + ":" + v.length); }, get() { return "g"; }, configurable: true });
  v.length = 1;
  return [v.length, v.push("p", "q")];
});

// `push(a, b)` on a receiver whose static type is an array.
attempt("typed push", () => { const v = [1]; return [v.push(log(2), 3), v]; });
attempt("typed push grows", () => { const v: any[] = []; for (let i = 0; i < 200; i++) v.push(i, { i, c: churn(3) }); return [v.length, v[398], v[399].i]; });
attempt("typed push reassigned", () => { let v = [1]; const w = v; const n = v.push((v = [5, 6, 7], 2), 3); return [n, v, w]; });
attempt("typed push closure", () => { let v: number[] = []; const f = (i: number) => v.push(i, -i); for (let i = 0; i < 40; i++) f(i); return [v.length, v[79]]; });
attempt("typed push field", () => { const o = { v: [1] as any[] }; for (let i = 0; i < 40; i++) o.v.push(i, "s" + i); return [o.v.length, o.v[80]]; });
attempt("typed push nested", () => { const v: number[][] = [[], []]; return [v[1].push(1, 2), v[1].push(v[1].push(3, 4), 5), v]; });
attempt("typed push frozen", () => { const v: number[] = [1]; Object.freeze(v); try { v.push(log(2), 3); } catch (e: any) { return [e.constructor.name, v]; } return v; });
attempt("typed own push", () => { const v: number[] = [1]; (v as any).push = (...a: any[]) => "own" + a.length; return [v.push(log(2), 3), v.length]; });
attempt("typed getter push", () => { const v: number[] = [1]; Object.defineProperty(v, "push", { get() { log("get"); return () => "got"; } }); return [v.push(2, 3), v.length]; });
attempt("computed getter push", () => { const v: any = [1]; Object.defineProperty(v, ["pu", "sh"].join(""), { get() { log("get"); return () => "got"; } }); return [v.push(2, 3), v.length]; });
attempt("getter slice", () => { const v: any = [1, 2]; v.__defineGetter__("slice", () => { log("get"); return () => "got"; }); return v.slice(1); });
attempt("typed relinked push", () => { const v: number[] = [1]; Object.setPrototypeOf(v, { push(...a: any[]) { return "proto" + a.length; } }); return [v.push(log(2), 3), v.length]; });

// The other Array members, with and without a nullish receiver.
function arr(i: number): any { return maybe([3, 1, 2], i); }
for (let i = 0; i < 3; i++) {
  attempt("arr push " + i, () => { const a = arr(i); return [a.push(log("n"), log("m")), a]; });
  attempt("arr push1 " + i, () => { const a = arr(i); return [a.push(log("n")), a]; });
  attempt("arr forEach " + i, () => { let s = 0; arr(i).forEach((x: number) => { s += x; }); return s; });
  attempt("arr map " + i, () => arr(i).map(log("f") && ((x: number) => x * 2)));
  attempt("arr filter " + i, () => arr(i).filter((x: number) => x > 1));
  if (i < 2) attempt("arr slice " + i, () => arr(i).slice(log(1)));
  attempt("arr unshift " + i, () => { const a = arr(i); return [a.unshift(log("u")), a]; });
  attempt("arr splice " + i, () => { const a = arr(i); return [a.splice(1, log(1), "x", "y"), a]; });
  attempt("arr join " + i, () => arr(i).join(log("-")));
  if (i < 2) attempt("arr surplus " + i, () => arr(i).at(1, log("extra")));
  attempt("arr reverse " + i, () => arr(i).reverse(log("extra")));
  attempt("arr thisArg " + i, () => arr(i).map(function (this: any, x: number) { return this.k + x; }, { k: 10 }));
  attempt("arr missing " + i, () => arr(i).nope(log("arg")));
}
attempt("null receiver", () => rec.tags.push(log("no")));

// Receivers that are refused: an own member, a relinked chain, a Proxy, an
// Array subclass, an object under an array's name.
const own: any = [1]; own.push = function (...a: any[]) { return "own" + a.length + (this === own); };
attempt("own push", () => own.push(log(1), 2));
const relinked: any = [1]; Object.setPrototypeOf(relinked, { push(...a: any[]) { return "proto" + a.length; } });
attempt("relinked", () => relinked.push(log(1), 2));
attempt("own push spread", () => own.push(...[log(1), 2], 3));
attempt("relinked spread", () => relinked.push(...[log(1), 2], 3));
attempt("frozen spread", () => { const v: any = Object.freeze([1]); try { v.push(...[log(2)]); } catch (e: any) { return [e.constructor.name, v]; } return v; });
attempt("spread of itself", () => { const v: any = [1, 2]; return [v.push(...v, ...v), v]; });
attempt("spread reassigned", () => { let v: any = [1]; const w = v; const n = v.push(...(v = [5, 6], [2, 3])); return [n, v, w]; });
const prox: any = new Proxy([1] as any[], { get(t: any, k, r) { log("get " + String(k)); return Reflect.get(t, k, r); }, set(t: any, k, v, r) { log("set " + String(k)); return Reflect.set(t, k, v, r); } });
attempt("proxy", () => prox.push("a", "b"));
class Sub extends Array<any> { push(...a: any[]) { log("sub"); return super.push(...a); } }
const sub: any = new Sub();
attempt("subclass", () => [sub.push(1, 2), sub.length]);
const plain: any = { length: 4, push(...a: any[]) { return a.length; } };
attempt("object push", () => plain.push(log(1), 2));
const species: any = [1, 2]; species.constructor = { [Symbol.species]: function (n: number) { log("species"); return { length: n }; } };
attempt("species", () => { const r = species.map((x: number) => x); return Array.isArray(r); });

// Set and Map receivers.
function set(i: number): any { return maybe(new Set([1, "k"]), i); }
function map(i: number): any { return maybe(new Map<any, any>([["k", 1]]), i); }
for (let i = 0; i < 3; i++) {
  attempt("set " + i, () => [set(i).has(log("k")), 0]);
  attempt("set add " + i, () => { const s = set(i); return [s.add({ x: churn(20) }) === s, s.size, s.delete(1), s.delete(9)]; });
  attempt("map " + i, () => { const m = map(i); return [m.get(log("k")), m.has("z"), m.set("z", 2) === m, m.delete("k"), m.size]; });
}

// Strings: arguments that coerce, a nullish receiver.
function str(i: number): any { return maybe("héllo wörld" + i, i); }
for (let i = 0; i < 3; i++) {
  attempt("str " + i, () => [str(i).startsWith("hé"), str(i).endsWith(String(i)), str(i).charCodeAt(1), str(i).toLowerCase()]);
  if (i < 2) attempt("str coerce " + i, () => str(i).substring({ valueOf() { return log(2); } }, log("4")));
  if (i < 2) attempt("str arg " + i, () => str(i).indexOf(log("w")));
  if (i < 2) attempt("str index " + i, () => [str(i).charCodeAt({ valueOf() { return log(1); } }), str(i).charAt(log("1")), str(i).charAt(log(99)), str(i).charCodeAt(log(NaN)), str(i).indexOf(churn(20))]);
  attempt("str regexp " + i, () => str(i).startsWith(/x/));
}

// Class sets: from another module, inherited, with rest and `arguments`, nullish.
class Near extends Base { who(a: any) { return "near" + a; } many(...r: any[]) { return ["near", r.length]; } }
class Third extends Near { args(this: any) { return arguments.length + 10; } }
for (let i = 0; i < 6; i++) {
  const objs: any[] = [new Near(), new Far(), new Third(), pick(0), pick(1), undefined];
  attempt("class who " + i, () => objs[i].who(log("w" + i)));
  attempt("class many " + i, () => objs[i].many(log(1), 2, churn(10)));
  attempt("class args " + i, () => objs[i].args(1, 2));
  attempt("class missing " + i, () => objs[i].absent(log("arg")));
}
class Holder { it: any = null; run(x: any) { return this.it.who(log(x)); } }
const h = new Holder();
attempt("holder null", () => h.run(1));
h.it = pick(1); attempt("holder far", () => h.run(2));
h.it = new Third(); attempt("holder third", () => h.run(3));
