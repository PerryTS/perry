// A plain call or a `new` on a non-callable value names the callee as written.
import * as path from "node:path";
const t = (name: string, f: () => any) => {
  try { const r = f(); console.log(name, "ok", typeof r); } catch (e: any) { console.log(name, "|", e.constructor.name, e.message); }
};
let n: any = 5;
let u: any = undefined;
let s: any = "str";
const o: any = { a: { b: 1 }, C: class { x = 1; } };
function getNull(): any { return null; }
function param(x: any) { return x(); }
t("local", () => n());
t("undefined local", () => u());
t("string local", () => s(1));
t("call result", () => getNull()());
t("literal", () => (1 as any)());
t("conditional", () => (n ? n : u)());
t("parameter", () => param(7));
t("spread", () => n(...[1]));
t("optional", () => n?.());
t("new member", () => new o.a());
t("new local", () => new n());
t("new missing", () => new o.zz());
t("new nested", () => new o.a.b());
t("new string", () => new s());
t("new conditional", () => new (n ? o.a : u)());
t("new spread", () => new o.a(...[1, 2]));
t("new class member", () => new o.C().x);
function F(this: any) { this.v = 1; }
t("new function", () => new (F as any)().v);
const emptyObj: any = {};
t("object local", () => emptyObj());
const wide: any = {};
t("wide object", () => wide(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0));
function invoke(f: any) { return f(...[]); }
t("object spread param", () => invoke({}));
const BoundC: any = (path as any).toNamespacedPath.bind(null);
t("new bound native", () => new BoundC());
