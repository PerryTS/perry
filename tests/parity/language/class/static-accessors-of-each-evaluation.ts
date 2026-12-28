function t(n: string, f: () => any) { let r: any; try { r = f(); } catch (e: any) { r = "throws " + e.name + ": " + e.message; } console.log(n, r); }
const S = Symbol("s");
function mk(v: any) { return class { static get [S]() { return v; } static get p() { return v; } static ["c" + v]() { return v; } static set q(x: any) { (globalThis as any).last = v + x; } static m() { return v; } static get self() { return (this as any).tag + v; } }; }
const M1: any = mk("a"), M2: any = mk("b"), M3: any = mk("c");
t("sym", () => [M1[S], M2[S], M3[S]].join());
t("str", () => [M1.p, M2.p, M3.p].join());
t("desc p", () => [M1, M2, M3].map((M) => Object.getOwnPropertyDescriptor(M, "p")!.get!.call(M)).join());
t("desc p none", () => [M1, M2, M3].map((M) => { const g = Object.getOwnPropertyDescriptor(M, "p")!.get!; return g.call(null); }).join());
t("desc S", () => [M1, M2, M3].map((M) => Object.getOwnPropertyDescriptor(M, S)!.get!.call(M)).join());
t("desc ne", () => Object.getOwnPropertyDescriptor(M1, "p")!.get === Object.getOwnPropertyDescriptor(M2, "p")!.get);
t("desc eq", () => Object.getOwnPropertyDescriptor(M2, "p")!.get === Object.getOwnPropertyDescriptor(M2, "p")!.get);
t("desc q", () => [M1, M2, M3].map((M) => { Object.getOwnPropertyDescriptor(M, "q")!.set!.call(M, 1); return (globalThis as any).last; }).join());
t("set q", () => [M1, M2, M3].map((M) => { M.q = 2; return (globalThis as any).last; }).join());
t("m", () => [M1.m(), M2.m(), M3.m()].join());
t("reflect", () => [Reflect.get(M2, "p", M3), Reflect.get(M1, "p", M2), Reflect.get(M2, S, M3), Reflect.get(M3, "p", {})].join());
t("reflect set", () => { Reflect.set(M2, "q", 5, M3); return (globalThis as any).last; });
M2.tag = "T2"; M3.tag = "T3";
t("reflect self", () => Reflect.get(M2, "self", M3) + Reflect.get(M3, "self", M2));
t("del", () => [delete M2.p, M2.p, "p" in M2, Object.hasOwn(M2, "p"), M1.p, M3.p, Object.getOwnPropertyNames(M2).includes("p"), Object.getOwnPropertyDescriptor(M2, "p")].join());
t("del sym", () => [delete M3[S], M3[S], S in M3, Object.hasOwn(M3, S), M1[S], M2[S], Object.getOwnPropertySymbols(M3).length].join());
t("del m", () => [delete M3.m, typeof M3.m, "m" in M3, typeof M1.m, typeof M2.m, Object.hasOwn(M2, "m")].join());
t("del first", () => [delete M1.p, M1.p, "p" in M1, M3.p].join());
class Sub extends M3 { } class Sub2 extends mk("d") { }
t("inherit", () => [(Sub as any).p, (Sub2 as any).p, (Sub2 as any)[S], (Sub as any).m, (Sub2 as any).m()].join());
t("redefine", () => { Object.defineProperty(M2, "p", { get() { return "re"; }, configurable: true }); return [M2.p, M1.p, M3.p].join(); });

function mkb(v: any) { return class { static get p() { return v; } static get [S]() { return v; } static m() { return v; } static f = v; }; }
const N1: any = mkb("a"), N2: any = mkb("b");
const show = (M: any) => console.log(Object.hasOwn(M, "p"), M.hasOwnProperty("p"), "p" in M, Object.getOwnPropertyNames(M).join(), Reflect.ownKeys(M).length, Object.hasOwn(M, S), typeof Object.getOwnPropertyDescriptor(M, "p")?.get, M.p, M.f, M[S]);
show(N1); show(N2); delete N2.p; show(N2); show(N1); N2.p2 = 1; delete N2.f; show(N2); delete N2.m; show(N2); show(N1);
Object.defineProperty(N2, "p", { value: 5, configurable: true }); show(N2); delete N2.p; show(N2);
Object.defineProperty(N2, "p", { get() { return "g"; }, configurable: true }); show(N2); delete N2.p; show(N2); show(N1);
delete N2[S]; show(N2); show(N1);
// Names a class body computes, setters, inheritance and private members.
const made = (n: string) => class {
  static #hidden = n;
  static get ["get" + n]() { return n + this.#hidden; }
  static get both() { return "g" + n; }
  static set both(v: any) { (globalThis as any).last = n + v; }
  static get fn() { return (x: any) => n + x; }
};
const P1: any = made("1"), P2: any = made("2");
t("computed", () => [P1.get1, P2.get2, P2.get1, P1.get2, "get1" in P2, Object.getOwnPropertyNames(P2).sort()].join());
t("both", () => { const d = Object.getOwnPropertyDescriptor(P2, "both")!; d.set!.call(P1, 7); return d.get!.call(P1) + (globalThis as any).last + d.get!.name + d.set!.length; });
t("called", () => [P1.fn("a"), P2.fn("b"), P2["fn"]("c")].join());
t("deleted then written", () => { delete P2.both; P2.both = 3; return [P2.both, P1.both].join(); });
class Heir extends P2 { static get own() { return super.fn("s"); } }
t("inherited", () => [(Heir as any).get2 === undefined, (Heir as any).fn("h"), (Heir as any).own, (Heir as any).both].join());
t("getter only", () => { "use strict"; try { P2.fn = 1; } catch (e: any) { return e.constructor.name; } return "stored"; });
t("frozen", () => { Object.freeze(P1); return [delete (P1 as any).nothing, P1.both, Object.isFrozen(P1)].join(); });
const kept: any[] = [];
for (let i = 0; i < 40; i++) kept.push(made(String(i)));
t("many", () => kept.map((K, i) => K.both + K["get" + i === "x" ? "" : "both"].length + Object.keys(K).length).join());
// A static method of one evaluation called on another, and an accessor `name`.
const G = (n: number) => class {
  static get size() { return n; }
  static of() { return this.size; }
  static nested() { return (() => this.size)(); }
  static get name() { return "N" + n; }
};
const G1: any = G(1), G2: any = G(2);
t("borrowed", () => [G1.of.call(G2), G2.of.call(G1), G1.nested.call(G2), G1.of.call({ size: 7 })].join());
t("name", () => [G1.name, G2.name, G2["na" + "me"], delete G2.name, G2.name, G1.name].join());
