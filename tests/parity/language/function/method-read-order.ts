// The member is read once, before the arguments: a getter, a trap and the error
// of a nullish receiver come first.
const log: string[] = []; const L = (s: string, v: any = 1) => (log.push(s), v);
const t = async (n: string, f: () => any) => { log.length = 0; let r; try { r = await f(); } catch (e: any) { r = e.name + ": " + e.message; } console.log(n, r, log.join(",")); };
const g = (v: any) => ({ get slice() { L("get"); return v; } });
(async () => {
  for (const v of [null, undefined] as any[]) {
    for (const [n, f] of Object.entries({
      slice: () => v.slice(L("arg")), foo: () => v.foo(L("arg")), push: () => v.push(L("arg")), toString: () => v.toString(L("arg")),
      getInt8: () => v.getInt8(L("arg")), spread: () => v.slice(...L("arg", [1])), spreadfoo: () => v.foo(...L("arg", [1])), key: () => v[L("key", "k")](L("arg")),
      opt: () => v?.slice(L("arg")), opt2: () => v?.slice?.(...L("arg", [])),
    })) await t(v + " " + n, f as any);
  }
  await t("getter", () => (g((a: any) => "r" + a) as any).slice(L("arg")));
  await t("getter spread", () => (g((a: any) => "r" + a) as any).slice(...L("arg", [1])));
  await t("getter undefined", () => (g(undefined) as any).slice(L("arg")));
  await t("getter 5", () => (g(5) as any).slice(L("arg")));
  await t("getter opt", () => (g(undefined) as any).slice?.(L("arg")));
  await t("getter await", async () => (g((a: any) => "r" + a) as any).slice(await L("arg", Promise.resolve(3))));
  await t("blob getter", () => { const a: any = new Blob([]); Object.defineProperty(a, "slice", { get() { L("get"); return () => "own"; } }); return a.slice(L("arg")); });
  await t("weakmap own", () => { const a: any = new WeakMap(); a.get = () => "own"; return a.get(L("arg")); });
  await t("weakmap own replaced", () => { const a: any = new WeakMap(); a.get = () => "own"; return a.get((a.get = () => "later", 1)); });
  await t("blob own replaced", () => { const a: any = new Blob([]); a.slice = () => "own"; return a.slice((a.slice = () => "later", 1)); });
  await t("own number", () => { const a: any = new WeakMap(); a.get = 5; return a.get((a.get = () => "later", 1)); });
  await t("own deleted", () => { const a: any = new Map([[1, 2]]); a.get = () => "own"; return a.get((delete a.get, 1)); });
  await t("blob deleted", () => { const a: any = new Blob([]); a.slice = () => "own"; return a.slice((delete a.slice, 1)); });
  await t("throwing arg", () => { const a: any = [1]; return a.slice((() => { throw new Error("x"); })()); });
  await t("await arg", async () => { const a: any = [1, 2, 3]; return a.slice(await (async () => { a.slice = () => "later"; return 1; })()).length; });
  await t("await arg map", async () => { const a: any = new Map([[1, 2]]); return a.get(await (async () => { a.get = () => "later"; return 1; })()); });
  await t("yield", () => { const a: any = [1, 2, 3]; const i: any = (function* (): any { return a.slice(yield 1).length; })(); i.next(); a.slice = () => "later"; return i.next(1).value; });
  class A { m(a: any) { return "A" + a; } slice(a: any) { return "As" + a; } }
  class B extends A { #p(a: any) { return "p" + a; } m(a: any) { return "B" + a; }
    s(f: any) { return super.m(f()); } ss(f: any) { return super.slice(f()); } p(f: any) { return this.#p(f()); } sp(f: any) { return super.m(...f()); } }
  await t("super", () => new B().s(() => ((A.prototype as any).m = () => "later", 1)));
  await t("super slice", () => new B().ss(() => ((A.prototype as any).slice = () => "later", 1)));
  await t("private", () => new B().p(() => L("arg")));
  await t("super spread", () => new B().sp(() => [7]));
  await t("super null", () => { class C extends A { z(f: any) { return (super.m as any)(f()); } } return new C().z(() => L("arg")); });
  await t("instance spread", () => { const o: any = new B(); return o.m(...[(o.m = () => "later", 1)]); });
  await t("instance missing", () => { const o: any = new B(); return o.zz((o.zz = () => "later", 1)); });
  await t("instance missing spread", () => { const o: any = new B(); return o.zz(...[(o.zz = () => "later", 1)]); });
  await t("array missing spread", () => { const o: any = [1]; return o.zz(...[(o.zz = () => "later", 1)]); });
  const h = { get(o: any, k: any, r: any) { L("trap " + String(k)); const v = Reflect.get(o, k); return typeof v === "function" ? v.bind(o) : v; } };
  await t("proxy slice", () => (new Proxy([1, 2, 3], h) as any).slice(L("arg")).length);
  await t("proxy foo", () => (new Proxy({ foo: (a: any) => a } as any, h) as any).foo(L("arg")));
  await t("proxy spread", () => (new Proxy([1, 2, 3], h) as any).slice(...[L("arg")]).length);
  await t("proxy missing", () => (new Proxy({} as any, h) as any).foo(L("arg")));
  await t("class static", () => { class S { static slice(a: any) { return "S" + a; } } return (S as any).slice(((S as any).slice = () => "later", 1)); });
  await t("number toString", () => (255 as any).toString(L("arg", 16)));
  await t("number toFixed", () => { const n: any = 1.5; return n.toFixed(L("arg", 2)); });
  await t("bigint toString", () => { const n: any = 255n; return n.toString(L("arg", 16)); });
  await t("buffer toString", () => { const n: any = Buffer.from("a"); return n.toString(L("arg", "hex")); });
  await t("date toString", () => { const n: any = new Date(NaN); return n.toString(L("arg", "hex")); });
  await t("string", () => { const n: any = "abc"; return n.slice(L("arg")) + n.at(...[L("arg")]) + n.toString(L("arg")); });
  await t("string missing", () => { const n: any = "abc"; return n.foo(L("arg")); });
  await t("view", () => { const n: any = new DataView(new ArrayBuffer(2)); n.setInt8(L("a"), L("b", 7)); return n.getInt8(L("c")); });
  await t("view typed", () => { const n = new DataView(new ArrayBuffer(2)); n.setInt8(L("a"), L("b", 7)); return n.getInt8(L("c")); });
  await t("view range", () => { const n = new DataView(new ArrayBuffer(2)); return n.getInt8(L("c", 9)); });
  await t("view own", () => { const n: any = new DataView(new ArrayBuffer(2)); n.getInt8 = () => "own"; return n.getInt8((n.getInt8 = () => "later", 1)); });
})();
