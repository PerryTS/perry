// A plain store under an unknown key, a `typeof` of a read and a strict
// compare of a read hand on no value: none of them can yield a function's
// `constructor` (Function) or the global `eval`, so the program links no
// interpreter and still runs (debug, jose, jsonpath-plus, otel shapes).
function createDebug(ns: string): string {
  return "debug:" + ns;
}
const env: Record<string, unknown> = { coerce: 1, humanize: "h" };
Object.keys(env).forEach((key) => {
  (createDebug as any)[key] = env[key];
});
console.log((createDebug as any).coerce, (createDebug as any).humanize, createDebug("x"));

function supported(name: string): boolean {
  return typeof (globalThis as any)[name] !== "undefined";
}
console.log(supported("Map"), supported("NoSuchParityApi"));

const jsep: any = (e: string) => e;
const probe = ["length", "name", "parse", "plugins"];
console.log(probe.filter((p) => jsep[p] === undefined).join(","));

function Options(this: any, opts: any) {
  this.eval = opts.mode === undefined ? "safe" : "native";
}
const o = new (Options as any)({});
console.log(o.eval === "safe", typeof o.eval);

class Calc {
  eval(s: string): number {
    return s.length;
  }
}
const calc = new Calc();
console.log(calc.eval("abc"));
