// parity-env: PERRY_GC_FORCE_EVACUATE=1 PERRY_GC_VERIFY_EVACUATION=1 PERRY_GC_PROTECT_FROMSPACE=1
// #17631: after a call that gives undefined the runtime asks for the method by
// its name. The name can be a string built at run time, and the method can run
// code that collects: the question is still about the same name.
import assert from "node:assert";
declare function gc(): void;
const id = (x: any) => x, one = process.argv.length > 0 ? "" : "x";
const collect = () => { if (typeof gc === "function") gc(); let a: any[] = []; for (let i = 0; i < 2000; i++) a.push({ i, s: "str" + i }); return a.length; };
const t = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, "threw", e.name, e.message); } };
const fd = id(new FormData()); fd.append("a", "1"); fd.append("b", "2");
class Sub extends FormData {} const sub = id(new Sub()); sub.append("a", "1");
for (let i = 0; i < 3; i++) {
  let seen = "";
  t("handle", () => fd["for" + one + "Each"]((v: string) => { collect(); seen += v; })); console.log(seen);
  t("subclass", () => sub["for" + one + "Each"]((v: string) => { collect(); seen += v; })); console.log(seen);
  t("module", () => id(assert)["doesNot" + one + "Throw"](() => { collect(); }));
  t("missing", () => fd["missing" + one + "MethodName"](collect()));
  t("missing module", () => id(assert)["missing" + one + "MethodName"](collect()));
}
process.exit(0);
