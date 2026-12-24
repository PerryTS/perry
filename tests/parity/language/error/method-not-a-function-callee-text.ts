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
const v: any = { n: 5, s: "x", z: null };
const arr: any = [1, 2];
t("numeric key", () => o[1]());
t("own number", () => v.n());
t("own string", () => v.s());
t("own null", () => v.z());
t("builtin name", () => o.push(1));
t("builtin name callback", () => o.map((x: any) => x));
t("number method name", () => o.toFixed(2));
t("array missing", () => arr.nope());
t("array index", () => arr[5]());
t("array string key", () => arr["x"]());
async function g() { await 0; return o.bar(); }
g().catch((e: any) => console.log("async |", e.message));
