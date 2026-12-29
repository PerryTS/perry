// The root class has fields, no constructor and a builtin or computed parent.
// Below it, constructors call each other in place: every initializer runs once.
const log: string[] = [];
const t = (n: string, v: any = n) => { log.push(n); return v; };
class AppError extends Error { #code = t("#code", 7); extra = t("extra"); code() { return this.#code; } }
class HttpError extends AppError { status = t("status", 500); constructor(m: string) { t("preHttp"); super(m); t("Http"); } }
class NotFound extends HttpError { #path = t("#path", "/"); constructor(m: string) { t("preNotFound"); super(m); t("NotFound"); } path() { return this.#path; } }
class Gone extends NotFound { constructor(m: string) { super(m); } }
class Leaf extends Gone { leaf = t("leaf"); }
class List extends Array { f = t("f"); } class List1 extends List { constructor(n: any) { super(n); } } class List2 extends List1 { g = t("g"); constructor(n: any) { super(n); } } class List3 extends List2 { constructor(n: any) { super(n); } }
class Bag extends Set<number> { s = t("s"); } class Bag1 extends Bag { constructor(v: any) { super(v); } } class Bag2 extends Bag1 { constructor(v: any) { super(v); } }
class Dict extends Map { d = t("d"); } class Dict1 extends Dict { constructor(v?: any) { super(v); } } class Dict2 extends Dict1 { constructor() { super(); } }
class Bus extends (EventTarget as any) { ev = t("ev"); } class Bus1 extends Bus { constructor() { super(); } } class Bus2 extends Bus1 { constructor() { super(); } }
class Base { base: any; constructor(v: any) { this.base = v; } }
const mixin = (B: any) => class extends B { #m = t("#m", 1); m() { return this.#m; } } as any;
class Mixed extends mixin(Base) { q = t("q"); } class Mixed1 extends Mixed { constructor(v: any) { super(v); } } class Mixed2 extends Mixed1 { r = t("r"); constructor(v: any) { super(v); } }
class Plain { #p = t("#p", 3); p() { return this.#p; } } class Plain1 extends Plain { constructor() { super(); } } class Plain2 extends Plain1 { constructor() { super(); } }
// The names sorted: how often each ran.
const go = (n: string, f: () => any) => { log.length = 0; try { console.log(n, f(), log.slice().sort().join()); } catch (e: any) { console.log(n, e.name, e.message, log.slice().sort().join()); } };
for (let i = 0; i < 2; i++) {
  go("HttpError", () => { const e = new HttpError("a"); return [e.message, e.code(), e.status, e.extra].join(); });
  go("NotFound", () => { const e = new NotFound("b"); return [e.message, e.code(), e.path(), e instanceof AppError].join(); });
  go("Gone", () => { const e = new Gone("c"); return [e.message, e.code(), e.path()].join(); });
  go("Leaf", () => { const e = new Leaf("d"); return [e.message, e.code(), e.leaf].join(); });
  go("List1", () => new List1(2).f); go("List2", () => new List2(2).g); go("List3", () => new List3(2).length);
  go("Bag1", () => new Bag1([1]).size); go("Bag2", () => new Bag2([1, 2]).size);
  go("Dict1", () => new Dict1().d); go("Dict2", () => new Dict2().size);
  go("Bus1", () => new Bus1().ev); go("Bus2", () => new Bus2().ev);
  go("Mixed1", () => { const o = new Mixed1(1); return [o.base, o.m(), o.q].join(); }); go("Mixed2", () => { const o = new Mixed2(2); return [o.base, o.m(), o.r].join(); });
  go("Plain1", () => new Plain1().p()); go("Plain2", () => new Plain2().p());
}
