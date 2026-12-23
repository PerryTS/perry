// The object, key and callee of a reference are evaluated before an operand
// that suspends, and the object is the one read then.
const log: string[] = [];
const step = (n: string, v: any = n) => { log.push(n); return v; };
const show = (n: string, ...v: any[]) => { console.log(n, JSON.stringify(v), log.join(",")); log.length = 0; };
const w = async (n: string, v: any = n) => { log.push(n); return v; };
class K { n = "K"; get f() { log.push("get f"); return (...a: any[]) => a.join(); } m(...a: any[]) { return this.n + a.join(); } }
const mk = (n: string): any => { log.push("mk " + n); return { n, get f() { log.push("get f"); return function (this: any, ...a: any[]) { return this.n + ":" + a.join(); }; }, m(...a: any[]) { return this.n + "!" + a.join(); } }; };
async function main() {
  const m = mk("m"); log.length = 0;
  show("getter", m.f(step("a"), await w("b")));
  show("receiver", mk("r").f(step("a"), await w("b")));
  show("receiver m", mk("r").m(await w("b")));
  const k = new K(); show("class getter", k.f(step("a"), await w("b")));
  let o = mk("old"); log.length = 0;
  show("reassigned", o.m(await (async () => { o = mk("new"); return 1; })()));
  show("index", m[step("f")](step("a"), await w("b")));
  show("nullish", await (async () => { try { return (undefined as any).f(await w("b")); } catch (e: any) { return e.constructor.name; } })());
  show("missing", await (async () => { try { return (m as any).nope(step("a"), await w("b")); } catch (e: any) { return e.message; } })());
  const t: any = {}; const u = (n: string) => { log.push("t" + n); return t; };
  t[step("k")] = await w("v"); show("key", t.k);
  u("1")[step("k2")] = await w("v"); show("obj+key", t.k2);
  u("1").p = await w("v"); show("obj", t.p);
  t[step("k")] += await w("v"); show("compound key", t.k);
  t.p += await w("v"); show("compound", t.p);
  let i = 0; const arr: any[] = []; arr[i++] = await w("v"); arr[i++] = await w("v" + i); show("i++", arr);
  let z: any = { n: 1 }; const z0 = z; z.v = await (async () => { z = { n: 2 }; return 9; })(); show("target reassigned", z0, z);
  t[{ toString() { log.push("tostr"); return "ts"; } } as any] = await w("v"); show("key object", t.ts);
  let fn: any = () => "f1"; show("local callee", fn(await (async () => { fn = () => "f2"; return 1; })()));
  show("get value", mk("g")[step("n")], (await w("x")));
  show("index value", [m.n, await w("x")], m[step("n")] + (await w("y")));
  const { [step("n")]: dn = await w("dflt") } = m; show("pattern", dn);
  const t2: any = {}; (await w("o", t2)).p = 1; (await w("o", t2))[await w("k")] = await w("v"); show("awaited target", t2);
  t2.n = {}; t2[await w("n")][await w("deep")] = 4; show("awaited keys", t2.n);
  show("new", new (step("ctor", K) as any)(await w("arg")).n);
  show("tag", ((s: any, ...v: any[]) => v.join())`${step("a")}${await w("b")}`, `${step("a")}${await w("b")}`);
  delete t[step("k")]; show("in", step("k2") in (await w("o", t)));
  show("cond", (step("c", 0) || (await w("d"))), step("e", null) ?? (await w("f")));
  show("map get", new Map([["a", 1]]).get(await w("a")), "abc".charAt(await w("i", 1)), [1, 2, 3].indexOf(await w("i", 2)), Math.max(1, await w("i", 5)));
}
main();
