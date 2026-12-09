// A method call on a missing property names the callee as written in "X is not a function".
const t = (name: string, f: () => any) => {
  try { f(); console.log(name, "no throw"); } catch (e: any) { console.log(name, "|", e.message); }
};
const o: any = { a: { b: {} }, g() { return {}; } };
const s: any = "str";
const k = "x";
t("method", () => o.foo());
t("nested", () => o.a.b.c());
t("string key", () => o["foo"]());
t("variable key", () => o[k]());
// @ts-ignore
t("namespace", () => Math.parseInt("1"));
t("cast", () => (o.foo as any)(1));
t("non-null", () => o.foo!());
t("spread", () => o.foo(...[1]));
t("optional", () => o?.foo());
t("call result", () => o.g().foo());
t("string receiver", () => s.lengt());
class A { m() { return (this as any).nope(); } }
t("this", () => new A().m());
function f(x: any) { return x.foo(); }
t("parameter", () => f({}));
async function g() { await 0; return o.bar(); }
g().catch((e: any) => console.log("async |", e.message));
